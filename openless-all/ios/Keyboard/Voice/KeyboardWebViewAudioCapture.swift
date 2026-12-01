// Rewritten from stephancill/ios-keyboard-dictation (MIT License):
// Sources/KeyboardDictationDemoKeyboard/WebAudioCapture.swift
import Foundation
import OpenLessShared
import UIKit
import WebKit

/// Captures microphone audio from inside a keyboard extension by running `getUserMedia`
/// in a hidden 1x1 `WKWebView`. WebKit runs the capture in its own processes, avoiding
/// the keyboard-extension process audio restrictions that block direct extension audio capture.
///
/// Emits 16 kHz mono Int16 PCM chunks + RMS + elapsed ms through `onAudioChunk`.
@MainActor final class KeyboardWebViewAudioCapture: NSObject {
  static let sampleRate: Double = 16_000
  private static let bridgeOrigin = URL(string: "https://capture.openless.local/")!
  private static let handlerName = "capture"

  var onReady: (() -> Void)?
  var onStarted: (() -> Void)?
  var onAudioChunk: ((Data, Float, UInt64) -> Void)?
  var onFailure: ((VoiceCaptureFailureKind, String) -> Void)?

  private(set) var isReady = false
  private(set) var isCapturing = false

  private var webView: WKWebView?
  private var messageHandler: WeakCaptureMessageHandler?
  private weak var hostView: UIView?
  private var heartbeat: Timer?
  private var firstFrameDeadline: Task<Void, Never>?
  private var loadDeadline: Task<Void, Never>?
  private var pendingStart = false
  private var captureID: UUID?
  private var receivedFirstFrame = false
  private var captureStartedAt: TimeInterval = 0
  private var drainWaiters: [CheckedContinuation<Void, Never>] = []

  /// Pre-attaches the hidden 1x1 WKWebView to the keyboard's view hierarchy so the
  /// secure context page is ready before the user taps or holds the mic button.
  func attach(to view: UIView) {
    hostView = view
    if let existing = webView {
      if existing.superview !== view {
        view.addSubview(existing)
        view.sendSubviewToBack(existing)
      }
      return
    }
    let configuration = WKWebViewConfiguration()
    configuration.allowsInlineMediaPlayback = true
    configuration.mediaTypesRequiringUserActionForPlayback = []
    configuration.websiteDataStore = .nonPersistent()

    let proxy = WeakCaptureMessageHandler(self)
    messageHandler = proxy
    configuration.userContentController.add(proxy, name: Self.handlerName)

    let created = WKWebView(frame: CGRect(x: 0, y: 0, width: 1, height: 1), configuration: configuration)
    created.uiDelegate = self
    created.navigationDelegate = self
    created.alpha = 0.01
    created.isUserInteractionEnabled = false
    created.accessibilityElementsHidden = true

    view.addSubview(created)
    view.sendSubviewToBack(created)
    webView = created
    isReady = false
    created.loadHTMLString(Self.page, baseURL: Self.bridgeOrigin)
  }

  func start(in view: UIView) {
    attach(to: view)
    pendingStart = true
    receivedFirstFrame = false
    if isReady {
      beginCaptureInWebView()
    } else {
      scheduleLoadDeadline()
    }
  }

  func stopAndDrain() async {
    pendingStart = false
    loadDeadline?.cancel(); loadDeadline = nil
    firstFrameDeadline?.cancel(); firstFrameDeadline = nil
    guard isCapturing, let captureID else { return }
    heartbeat?.invalidate(); heartbeat = nil
    isCapturing = false
    guard let webView else { return }
    await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
      drainWaiters.append(continuation)
      webView.evaluateJavaScript("stopCapture('\(captureID.uuidString)'); 0", completionHandler: nil)
      Task { @MainActor [weak self] in
        try? await Task.sleep(for: .milliseconds(350))
        guard let self, self.captureID == captureID else { return }
        self.teardown()
      }
    }
  }

  func cancelSession() {
    pendingStart = false
    loadDeadline?.cancel(); loadDeadline = nil
    firstFrameDeadline?.cancel(); firstFrameDeadline = nil
    heartbeat?.invalidate(); heartbeat = nil
    let endedID = captureID
    captureID = nil
    isCapturing = false
    receivedFirstFrame = false
    resumeDrainWaiters()
    if let endedID {
      webView?.evaluateJavaScript("stopCapture('\(endedID.uuidString)'); 0", completionHandler: nil)
    }
  }

  func teardown() {
    cancelSession()
    isReady = false
    if let webView {
      webView.stopLoading()
      webView.uiDelegate = nil
      webView.navigationDelegate = nil
      webView.configuration.userContentController.removeScriptMessageHandler(forName: Self.handlerName)
      webView.removeFromSuperview()
    }
    webView = nil
    messageHandler = nil
  }

  private func beginCaptureInWebView() {
    guard pendingStart, !isCapturing, let webView else { return }
    pendingStart = false
    loadDeadline?.cancel(); loadDeadline = nil
    isCapturing = true
    let id = UUID()
    captureID = id
    receivedFirstFrame = false
    captureStartedAt = ProcessInfo.processInfo.systemUptime

    heartbeat?.invalidate()
    heartbeat = Timer.scheduledTimer(withTimeInterval: 1.0, repeats: true) { [weak self] _ in
      Task { @MainActor [weak self] in
        guard let self, self.isCapturing, self.captureID == id else { return }
        _ = try? await self.webView?.evaluateJavaScript("captureHeartbeat('\(id.uuidString)')")
      }
    }
    scheduleFirstFrameDeadline()
    webView.evaluateJavaScript("startCapture('\(id.uuidString)'); 0") { [weak self] _, error in
      if let error {
        Task { @MainActor [weak self] in
          guard let self, self.captureID == id else { return }
          self.reportFailure(.bridgeLoadFailed, "start failed: \(error.localizedDescription)")
        }
      }
    }
  }

  private func scheduleLoadDeadline() {
    loadDeadline?.cancel()
    loadDeadline = Task { [weak self] in
      do { try await Task.sleep(for: .seconds(3)) } catch { return }
      guard let self, self.pendingStart, !self.isReady else { return }
      self.reportFailure(.bridgeLoadFailed, "WKWebView capture page load timed out")
    }
  }

  private func scheduleFirstFrameDeadline() {
    firstFrameDeadline?.cancel()
    firstFrameDeadline = Task { [weak self] in
      do { try await Task.sleep(for: .seconds(4)) } catch { return }
      guard let self, self.isCapturing, !self.receivedFirstFrame else { return }
      self.reportFailure(.firstFrameTimeout, "No PCM audio frame arrived from WKWebView")
    }
  }

  private func resumeDrainWaiters() {
    guard !drainWaiters.isEmpty else { return }
    let waiters = drainWaiters
    drainWaiters.removeAll()
    for waiter in waiters { waiter.resume() }
  }

  private func reportFailure(_ kind: VoiceCaptureFailureKind, _ detail: String) {
    let active = isCapturing || pendingStart
    cancelSession()
    guard active else { return }
    onFailure?(kind, detail)
  }

  fileprivate func handle(_ body: Any, from sender: WKWebView?) {
    guard let sender, sender === webView else { return }
    guard let message = body as? [String: Any], let type = message["type"] as? String else { return }
    if type != "ready" {
      guard let captureID, message["session"] as? String == captureID.uuidString else { return }
    }
    switch type {
    case "ready":
      isReady = true
      loadDeadline?.cancel(); loadDeadline = nil
      onReady?()
      if pendingStart { beginCaptureInWebView() }
    case "started":
      guard isCapturing else { return }
      onStarted?()
    case "audio":
      guard isCapturing,
        let base64 = message["data"] as? String,
        let data = Data(base64Encoded: base64),
        !data.isEmpty,
        data.count.isMultiple(of: 2) else { return }
      if !receivedFirstFrame {
        receivedFirstFrame = true
        firstFrameDeadline?.cancel(); firstFrameDeadline = nil
      }
      let rms = (message["rms"] as? NSNumber)?.floatValue ?? 0
      let elapsedMs = UInt64(max(0, (ProcessInfo.processInfo.systemUptime - captureStartedAt) * 1000))
      onAudioChunk?(data, rms, elapsedMs)
    case "stopped":
      captureID = nil
      resumeDrainWaiters()
    case "interrupted":
      let reason = message["reason"] as? String ?? "interrupted"
      reportFailure(.aborted, reason)
    case "failed":
      let name = message["name"] as? String ?? ""
      let detail = message["message"] as? String ?? (message["reason"] as? String ?? "unknown")
      let kind = name.isEmpty ? VoiceCaptureFailureKind.bridgeLoadFailed : VoiceCaptureErrorClassifier.classifyJSError(name: name, message: detail)
      reportFailure(kind, name.isEmpty ? detail : "\(name): \(detail)")
    default:
      break
    }
  }

  private static let page = """
  <!doctype html><html><body><script>
  const targetRate = \(Int(sampleRate));
  const post = message => window.webkit.messageHandlers.capture.postMessage(message);
  const encode = samples => {
    const bytes = new Uint8Array(samples.buffer, 0, samples.length * 2);
    let binary = '';
    for (let i = 0; i < bytes.length; i += 0x8000) {
      binary += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
    }
    return btoa(binary);
  };
  let active = null;
  window.captureHeartbeat = session => active?.session === session && active.heartbeat();
  window.stopCapture = session => active?.session === session && active.stop();
  window.startCapture = async session => {
    active?.stop();
    let lastHeartbeat = performance.now();
    const emit = message => post({ ...message, session });
    let stopping = false, stream, context, source, processor, sink, watchdog;
    const audioSession = navigator.audioSession;
    const previousType = audioSession?.type ?? 'auto';
    const cleanup = (notifyStopped) => {
      if (stopping) return;
      stopping = true;
      clearInterval(watchdog);
      if (context) context.onstatechange = null;
      if (audioSession) audioSession.onstatechange = null;
      if (processor) { processor.onaudioprocess = null; processor.disconnect(); }
      source?.disconnect();
      sink?.disconnect();
      stream?.getTracks().forEach(track => track.stop());
      context?.close().catch(() => {});
      try { if (audioSession) audioSession.type = previousType; } catch (_) {}
      if (active?.session === session) active = null;
      if (notifyStopped) emit({ type: 'stopped' });
    };
    const interrupted = reason => {
      if (!stopping) {
        cleanup(false);
        emit({ type: 'interrupted', reason });
      }
    };
    active = { session, heartbeat: () => { lastHeartbeat = performance.now(); }, stop: () => cleanup(true) };
    try {
      if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) {
        throw Object.assign(new Error('mediaDevices.getUserMedia unavailable'), { name: 'NotSupportedError' });
      }
      try { if (audioSession) audioSession.type = 'play-and-record'; } catch (_) {}
      stream = await navigator.mediaDevices.getUserMedia({
        audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true },
      });
      if (stopping) { stream.getTracks().forEach(track => track.stop()); return; }
      const track = stream.getAudioTracks()[0];
      if (track) track.onended = () => interrupted('track-ended');
      // Defer AudioContext creation until capture starts so idle keyboard never takes audio focus.
      context = new AudioContext({ latencyHint: 'interactive' });
      await context.resume();
      if (stopping) return;
      processor = context.createScriptProcessor(1024, 1, 1);
      sink = context.createGain();
      sink.gain.value = 0;
      processor.connect(sink);
      sink.connect(context.destination);
      source = context.createMediaStreamSource(stream);
      source.connect(processor);
      // A silent GainNode wired to destination (below) keeps the AudioContext alive on iOS,
      // but WebKit still treats any AudioContext with audio reaching its destination as a
      // media session and shows a Now Playing control (Dynamic Island / Lock Screen) with
      // no title, since nothing here is actual media. Tell it explicitly this is not
      // playback, so it never registers that control.
      if (navigator.mediaSession) {
        try { navigator.mediaSession.playbackState = 'none'; navigator.mediaSession.metadata = null; } catch (_) {}
      }
      context.onstatechange = () => { if (context.state !== 'running') interrupted('context-' + context.state); };
      if (audioSession) {
        audioSession.onstatechange = () => {
          if (audioSession.state === 'interrupted') interrupted('audio-session-interrupted');
        };
      }
      lastHeartbeat = performance.now();
      watchdog = setInterval(() => {
        if (performance.now() - lastHeartbeat > 3000) interrupted('native-heartbeat-expired');
      }, 500);
      const step = context.sampleRate / targetRate;
      let position = 0, sum = 0, count = 0;
      processor.onaudioprocess = event => {
        if (stopping) return;
        const input = event.inputBuffer.getChannelData(0);
        const output = new Int16Array(Math.ceil(input.length / step) + 1);
        let written = 0, energy = 0;
        for (let i = 0; i < input.length; i++) {
          const sample = input[i];
          energy += sample * sample;
          sum += sample;
          count += 1;
          position += 1;
          if (position >= step) {
            position -= step;
            output[written++] = Math.max(-1, Math.min(1, sum / count)) * 32767;
            sum = 0;
            count = 0;
          }
        }
        if (written > 0) {
          emit({
            type: 'audio',
            data: encode(output.subarray(0, written)),
            rms: Math.sqrt(energy / input.length),
          });
        }
      };
      emit({ type: 'started', sampleRate: context.sampleRate });
    } catch (error) {
      if (stopping) return;
      cleanup(false);
      emit({
        type: 'failed',
        name: error?.name || 'Error',
        message: error?.message || String(error),
      });
    }
  };
  post({ type: 'ready' });
  </script></body></html>
  """
}

extension KeyboardWebViewAudioCapture: WKUIDelegate, WKNavigationDelegate {
  func webView(
    _ webView: WKWebView,
    requestMediaCapturePermissionFor origin: WKSecurityOrigin,
    initiatedByFrame frame: WKFrameInfo,
    type: WKMediaCaptureType,
    decisionHandler: @escaping @MainActor @Sendable (WKPermissionDecision) -> Void
  ) {
    decisionHandler(type == .microphone ? .grant : .deny)
  }

  func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
    guard self.webView === webView else { return }
    isReady = false
    reportFailure(.bridgeLoadFailed, error.localizedDescription)
  }

  func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
    guard self.webView === webView else { return }
    isReady = false
    reportFailure(.bridgeLoadFailed, error.localizedDescription)
  }

  func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
    guard self.webView === webView else { return }
    isReady = false
    reportFailure(.webContentTerminated, "web content process terminated")
    if self.webView === webView { webView.loadHTMLString(Self.page, baseURL: Self.bridgeOrigin) }
  }
}

/// Breaks the retain cycle between `WKUserContentController` and `KeyboardWebViewAudioCapture`.
private final class WeakCaptureMessageHandler: NSObject, WKScriptMessageHandler {
  weak var target: KeyboardWebViewAudioCapture?
  init(_ target: KeyboardWebViewAudioCapture) { self.target = target }

  func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
    MainActor.assumeIsolated { target?.handle(message.body, from: message.webView) }
  }
}
