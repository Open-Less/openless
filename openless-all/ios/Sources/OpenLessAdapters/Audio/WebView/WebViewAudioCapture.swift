import Foundation
import OpenLessDomain
import WebKit
import UIKit

/// Lightweight WebKit audio capture adapter for zero-jump recording inside the Keyboard Extension.
/// Enforces strict JetSam memory hygiene:
/// - Bounds PCM buffer to <= 2 MB (~64s of 16 kHz Int16 mono)
/// - Tears down the `WKWebView` immediately on stop, cancel, disappear, or memory warning.
@MainActor
public final class WebViewAudioCapture: NSObject, AudioCapturePort, WKScriptMessageHandler {
    public static let maxExtensionBufferBytes = 16_000 * 2 * 64 // ~2 MB

    private var webView: WKWebView?
    private var accumulatedPCM = Data()
    private var isRecording = false
    private var currentSessionID: String?
    private var startedAt: Date?
    private var onPCMCallback: (@Sendable (Data) -> Void)?
    private var onLevelCallback: (@Sendable (Float) -> Void)?
    private var onElapsedCallback: (@Sendable (TimeInterval) -> Void)?
    private var onFailureCallback: (@Sendable (AudioCaptureError) -> Void)?
    private var elapsedTask: Task<Void, Never>?

    public weak var hostingView: UIView?
    public var hasFullAccess: Bool

    public init(hasFullAccess: Bool = true) {
        self.hasFullAccess = hasFullAccess
        super.init()
    }

    public var isAvailable: Bool {
        hasFullAccess && hostingView?.window != nil
    }

    public func start(
        sessionID: String,
        onPCM: @escaping @Sendable (Data) -> Void,
        onLevel: @escaping @Sendable (Float) -> Void,
        onElapsed: @escaping @Sendable (TimeInterval) -> Void,
        onFailure: @escaping @Sendable (AudioCaptureError) -> Void
    ) throws {
        guard isAvailable else { throw AudioCaptureError.permissionDenied }
        guard !isRecording else { throw AudioCaptureError.alreadyRecording }

        accumulatedPCM.removeAll(keepingCapacity: false)
        currentSessionID = sessionID
        startedAt = Date()
        onPCMCallback = onPCM
        onLevelCallback = onLevel
        onElapsedCallback = onElapsed
        onFailureCallback = onFailure
        isRecording = true

        let config = WKWebViewConfiguration()
        config.allowsInlineMediaPlayback = true
        config.mediaTypesRequiringUserActionForPlayback = []
        config.websiteDataStore = .nonPersistent()
        config.userContentController.add(self, name: "pcm")
        config.userContentController.add(self, name: "err")

        let view = WKWebView(frame: CGRect(x: 0, y: 0, width: 1, height: 1), configuration: config)
        view.alpha = 0.01
        view.isUserInteractionEnabled = false
        hostingView?.insertSubview(view, at: 0)
        webView = view
        view.loadHTMLString(Self.captureHTML, baseURL: URL(string: "https://capture.openless.local"))

        elapsedTask?.cancel()
        elapsedTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(250))
                guard let self, self.isRecording, self.currentSessionID == sessionID, let startedAt = self.startedAt else { return }
                onElapsed(Date().timeIntervalSince(startedAt))
            }
        }
    }

    public func stopAndDrain() async throws -> Data {
        guard isRecording else { throw AudioCaptureError.notRecording }
        if let webView {
            _ = try? await webView.evaluateJavaScript("window.__olStop && window.__olStop();")
        }
        let pcm = accumulatedPCM
        teardown()
        return pcm
    }

    public func cancel() {
        teardown()
    }

    /// Immediately releases all WebKit resources and PCM buffers (called on disappear / memory warning).
    public func releaseMemory() {
        teardown()
    }

    private func teardown() {
        elapsedTask?.cancel()
        elapsedTask = nil
        if let webView {
            webView.stopLoading()
            webView.configuration.userContentController.removeScriptMessageHandler(forName: "pcm")
            webView.configuration.userContentController.removeScriptMessageHandler(forName: "err")
            webView.removeFromSuperview()
        }
        webView = nil
        accumulatedPCM.removeAll(keepingCapacity: false)
        isRecording = false
        currentSessionID = nil
        startedAt = nil
        onPCMCallback = nil
        onLevelCallback = nil
        onElapsedCallback = nil
        onFailureCallback = nil
    }

    // MARK: - WKScriptMessageHandler

    public func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
        guard isRecording, message.frameInfo.isMainFrame, message.webView === webView else { return }
        if message.name == "err", let text = message.body as? String {
            let failure = onFailureCallback
            teardown()
            failure?(.engineFailed(text))
            return
        }
        if message.name == "pcm", let dict = message.body as? [String: Any] {
            if let b64 = dict["b64"] as? String, let chunk = Data(base64Encoded: b64) {
                if accumulatedPCM.count + chunk.count <= Self.maxExtensionBufferBytes {
                    accumulatedPCM.append(chunk)
                }
                onPCMCallback?(chunk)
            }
            if let level = dict["rms"] as? Double {
                onLevelCallback?(Float(min(1, max(0, level))))
            }
        }
    }

    private static let captureHTML = """
    <!doctype html><html><head><meta charset="utf-8"></head><body><script>
    (async () => {
      try {
        const stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1, sampleRate: 16000 } });
        const ctx = new (window.AudioContext || window.webkitAudioContext)({ sampleRate: 16000 });
        const src = ctx.createMediaStreamSource(stream);
        const proc = ctx.createScriptProcessor(2048, 1, 1);
        window.__olStop = () => {
          try { proc.disconnect(); src.disconnect(); stream.getTracks().forEach(t => t.stop()); ctx.close(); } catch (_) {}
        };
        proc.onaudioprocess = (e) => {
          const f32 = e.inputBuffer.getChannelData(0);
          const i16 = new Int16Array(f32.length);
          let sum = 0;
          for (let i = 0; i < f32.length; i++) {
            const s = Math.max(-1, Math.min(1, f32[i]));
            sum += s * s;
            i16[i] = s < 0 ? s * 0x8000 : s * 0x7fff;
          }
          const rms = Math.min(1, Math.sqrt(sum / f32.length) * 4.5);
          const bytes = new Uint8Array(i16.buffer);
          let bin = '';
          for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
          window.webkit.messageHandlers.pcm.postMessage({ b64: btoa(bin), rms });
        };
        src.connect(proc);
        proc.connect(ctx.destination);
      } catch (err) {
        window.webkit.messageHandlers.err.postMessage(String(err));
      }
    })();
    </script></body></html>
    """
}
