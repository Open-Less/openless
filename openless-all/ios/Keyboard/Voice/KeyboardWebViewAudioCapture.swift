import AVFoundation
import OpenLessShared
import UIKit
import WebKit

@MainActor
final class KeyboardWebViewAudioCapture: NSObject, WKNavigationDelegate, WKUIDelegate {
  private static let hostname = "capture.openless.local"
  private static let handlerName = "openlessAudio"
  private let firstFrameTimeout: TimeInterval
  private var webView: WKWebView?
  private var pageLoaded = false
  private var session: UUID?
  private var deadline: Task<Void, Never>?
  private var stopCompletion: CheckedContinuation<Void, Never>?
  private var receivedAudio = false
  private var stopping = false
  private var elapsedMs: UInt64 = 0
  private var isCaptureAuthorized: Bool { session != nil && !stopping }

  var onReady: (() -> Void)?
  var onAudioChunk: ((Data, Float, UInt64) -> Void)?
  var onFailure: ((VoiceCaptureFailureKind, String) -> Void)?

  init(firstFrameTimeoutSeconds: TimeInterval = 4.0) {
    firstFrameTimeout = firstFrameTimeoutSeconds
    super.init()
  }

  func start(in hostView: UIView) {
    if let existing = webView, pageLoaded, existing.superview === hostView {
      if session != nil { cancelSession() }
      let next = UUID()
      session = next
      receivedAudio = false
      stopping = false
      elapsedMs = 0
      startCaptureInPage(webView: existing, session: next)
      return
    }
    teardown()
    let next = UUID()
    session = next
    receivedAudio = false
    stopping = false
    elapsedMs = 0
    let config = WKWebViewConfiguration()
    config.websiteDataStore = .nonPersistent()
    config.allowsInlineMediaPlayback = true
    config.mediaTypesRequiringUserActionForPlayback = []
    config.userContentController.add(WeakScriptMessageHandler(capture: self), name: Self.handlerName)
    let view = WKWebView(frame: CGRect(x: 0, y: 0, width: 1, height: 1), configuration: config)
    view.alpha = 0.01
    view.isUserInteractionEnabled = false
    view.accessibilityElementsHidden = true
    view.navigationDelegate = self
    view.uiDelegate = self
    webView = view
    pageLoaded = false
    hostView.insertSubview(view, at: 0)
    view.loadHTMLString(Self.captureHTML, baseURL: URL(string: "https://capture.openless.local/"))
    setDeadline(seconds: 3, kind: .bridgeLoadFailed)
  }

  func stop() {
    guard let session, !stopping else { return }
    guard let view = webView, pageLoaded else {
      teardown()
      return
    }
    stopping = true
    deadline?.cancel()
    view.evaluateJavaScript("window.__olStopCapture?.()") { [weak self] _, error in
      if let self, self.session == session, error != nil { self.teardown() }
    }
    setDeadline(seconds: 0.3, kind: nil)
  }

  func stopAndDrain() async {
    guard session != nil else { return }
    await withCheckedContinuation { continuation in
      guard stopCompletion == nil else { continuation.resume(); return }
      stopCompletion = continuation
      if receivedAudio { stop() }
      else if webView != nil && pageLoaded { finishSession(sendStopToJS: true) }
      else { teardown() }
    }
  }

  /// Stops the active JS capture (tracks + AudioContext) immediately while
  /// keeping a loaded idle WKWebView warm for fast subsequent starts.
  func cancelSession() {
    guard session != nil else { return }
    if webView != nil && pageLoaded {
      finishSession(sendStopToJS: true)
    } else {
      teardown()
    }
  }

  /// Fully destroys the WKWebView (used on disappear, memory warning, process
  /// termination, navigation failure, or fatal capture error).
  func teardown() {
    deadline?.cancel()
    deadline = nil
    session = nil
    pageLoaded = false
    receivedAudio = false
    if let view = webView {
      if !stopping { view.evaluateJavaScript("window.__olStopCapture?.()", completionHandler: nil) }
      view.configuration.userContentController.removeScriptMessageHandler(forName: Self.handlerName)
      view.stopLoading()
      view.navigationDelegate = nil
      view.uiDelegate = nil
      view.removeFromSuperview()
    }
    webView = nil
    stopping = false
    let completion = stopCompletion
    stopCompletion = nil
    completion?.resume()
  }

  private func finishSession(sendStopToJS: Bool = false) {
    deadline?.cancel()
    deadline = nil
    session = nil
    let wasStopping = stopping
    stopping = false
    receivedAudio = false
    if sendStopToJS, !wasStopping, let view = webView, pageLoaded {
      view.evaluateJavaScript("window.__olStopCapture?.()", completionHandler: nil)
    }
    let completion = stopCompletion
    stopCompletion = nil
    completion?.resume()
  }

  private func startCaptureInPage(webView: WKWebView, session: UUID) {
    setDeadline(seconds: firstFrameTimeout, kind: .firstFrameTimeout)
    webView.evaluateJavaScript("window.__olStartCapture('\(session.uuidString)')") { [weak self] _, error in
      guard let self, self.session == session, let error, !self.stopping else { return }
      self.fail(.bridgeLoadFailed, error.localizedDescription)
    }
  }

  private func setDeadline(seconds: TimeInterval, kind: VoiceCaptureFailureKind?) {
    deadline?.cancel()
    let id = session
    deadline = Task { [weak self] in
      do { try await Task.sleep(for: .seconds(seconds)) } catch { return }
      guard let self, self.session == id else { return }
      if let kind { self.fail(kind, kind.diagnosticCode) }
      else if self.pageLoaded && self.webView != nil { self.finishSession() }
      else { self.teardown() }
    }
  }

  private func fail(_ kind: VoiceCaptureFailureKind, _ detail: String) {
    guard session != nil else { return }
    teardown()
    onFailure?(kind, detail)
  }

  nonisolated static func classifyJSError(name: String, message: String) -> VoiceCaptureFailureKind {
    VoiceCaptureErrorClassifier.classifyJSError(name: name, message: message)
  }

  func webView(_ webView: WKWebView,
    decidePolicyFor navigationAction: WKNavigationAction,
    decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void) {
    let url = navigationAction.request.url
    decisionHandler(url?.absoluteString == "about:blank" ||
      (url?.scheme == "https" && url?.host == Self.hostname) ? .allow : .cancel)
  }

  func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
    guard webView === self.webView else { return }
    pageLoaded = true
    guard let session, !stopping else { return }
    startCaptureInPage(webView: webView, session: session)
  }

  func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
    guard webView === self.webView else { return }
    if session != nil { fail(.webContentTerminated, "WebKit content process terminated") }
    else { teardown() }
  }

  func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
    guard webView === self.webView else { return }
    if session != nil { fail(.bridgeLoadFailed, error.localizedDescription) }
    else { teardown() }
  }

  func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
    guard webView === self.webView else { return }
    if session != nil { fail(.bridgeLoadFailed, error.localizedDescription) }
    else { teardown() }
  }

  func webView(_ webView: WKWebView, requestMediaCapturePermissionFor origin: WKSecurityOrigin,
    initiatedByFrame frame: WKFrameInfo, type: WKMediaCaptureType,
    decisionHandler: @escaping @MainActor @Sendable (WKPermissionDecision) -> Void) {
    let allowed = webView === self.webView && frame.isMainFrame && type == .microphone
      && origin.host == Self.hostname && origin.`protocol` == "https" && isCaptureAuthorized
    decisionHandler(allowed ? .grant : .deny)
  }

  private func receive(_ message: WKScriptMessage) {
    guard let session, message.webView === webView, message.frameInfo.isMainFrame,
      message.frameInfo.securityOrigin.host == Self.hostname,
      let body = message.body as? [String: Any], body["id"] as? String == session.uuidString,
      let type = body["type"] as? String else { return }
    switch type {
    case "pcm":
      guard let encoded = body["pcm"] as? String, encoded.utf8.count <= 4_268,
        let pcm = Data(base64Encoded: encoded), !pcm.isEmpty, pcm.count <= 3_200, pcm.count.isMultiple(of: 2),
        let rms = body["rms"] as? Double, rms.isFinite, (0...1).contains(rms) else {
        fail(.invalidAudio, "Invalid PCM frame"); return
      }
      if !receivedAudio {
        guard !stopping else { return }
        receivedAudio = true
        deadline?.cancel()
        deadline = nil
        onReady?()
        guard self.session == session else { return }
      }
      if !stopping {
        // Post-first-frame stall watchdog: fail boundedly if WebKit stops delivering audio.
        setDeadline(seconds: 4.0, kind: .aborted)
      }
      elapsedMs += UInt64(pcm.count * 1_000 / 32_000)
      onAudioChunk?(pcm, Float(rms), elapsedMs)
    case "error":
      guard !stopping else { return }
      let name = body["name"] as? String ?? "Error"
      let detail = body["message"] as? String ?? ""
      var kind = Self.classifyJSError(name: name, message: detail)
      if kind == .notAllowedByWebKit && Self.microphonePermissionDenied { kind = .userDeniedPermission }
      fail(kind, detail.isEmpty ? name : detail)
    case "stopped":
      if stopping { finishSession() }
    default: break
    }
  }

  private static var microphonePermissionDenied: Bool {
    if #available(iOS 17.0, *) { return AVAudioApplication.shared.recordPermission == .denied }
    return AVAudioSession.sharedInstance().recordPermission == .denied
  }

  @MainActor private final class WeakScriptMessageHandler: NSObject, WKScriptMessageHandler {
    weak var capture: KeyboardWebViewAudioCapture?
    init(capture: KeyboardWebViewAudioCapture) { self.capture = capture }
    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
      capture?.receive(message)
    }
  }

  private static let captureHTML = #"""
  <!doctype html><meta name="viewport" content="width=device-width, initial-scale=1">
  <script>
    let session = null, stream = null, context = null, source = null, node = null, silent = null;
    let workletURL = null, flushResolver = null, flushTimer = null;
    let stopped = false, stopping = false, chunk = new Int16Array(1600), count = 0, squares = 0;
    let sum = 0, weight = 0;
    const post = (type, data = {}, targetSession = session) => {
      if (!targetSession) return;
      window.webkit.messageHandlers.openlessAudio.postMessage({type, id: targetSession, ...data});
    };
    function flush(targetSession = session) {
      if (!count) return;
      let bytes = '';
      for (let i = 0; i < count; i++) bytes += String.fromCharCode(chunk[i] & 255, (chunk[i] >>> 8) & 255);
      post('pcm', {pcm: btoa(bytes), rms: Math.min(1, Math.sqrt(squares / count))}, targetSession);
      count = squares = 0;
    }
    function consume(samples, rate) {
      const period = rate / 16000;
      for (const sample of samples) {
        let remaining = 1;
        while (remaining > 1e-9) {
          const portion = Math.min(remaining, period - weight);
          sum += sample * portion;
          weight += portion;
          remaining -= portion;
          if (weight >= period - 1e-9) {
            const value = Math.max(-1, Math.min(1, sum / weight));
            chunk[count++] = value < 0 ? value * 32768 : value * 32767;
            squares += value * value;
            sum = weight = 0;
            if (count === chunk.length) flush();
          }
        }
      }
    }
    function releaseResources() {
      if (flushTimer) { clearTimeout(flushTimer); flushTimer = null; }
      flushResolver = null;
      stream?.getTracks().forEach(track => track.stop());
      if (node?.port) node.port.onmessage = null;
      if (node && 'onaudioprocess' in node) node.onaudioprocess = null;
      try { node?.disconnect(); } catch {}
      try { source?.disconnect(); } catch {}
      try { silent?.disconnect(); } catch {}
      context?.close().catch(() => {});
      if (workletURL) URL.revokeObjectURL(workletURL);
      stream = null;
      context = null;
      source = null;
      node = null;
      silent = null;
      workletURL = null;
    }
    function finalizeStop(targetSession = session) {
      if (session !== targetSession || stopped) return;
      stopped = true;
      releaseResources();
      flush(targetSession);
      post('stopped', {}, targetSession);
    }
    window.__olStopCapture = () => {
      const targetSession = session;
      if (!targetSession || stopped || stopping) return;
      stopping = true;
      stream?.getTracks().forEach(track => track.stop());
      if (node?.port) {
        let done = false;
        const finish = () => {
          if (!done) {
            done = true;
            if (flushTimer) { clearTimeout(flushTimer); flushTimer = null; }
            flushResolver = null;
            finalizeStop(targetSession);
          }
        };
        flushResolver = finish;
        flushTimer = setTimeout(finish, 120);
        try { node.port.postMessage('flush'); } catch { finish(); }
      } else {
        finalizeStop(targetSession);
      }
    };
    window.__olStartCapture = id => {
      releaseResources();
      session = id;
      stopped = false;
      stopping = false;
      count = 0;
      squares = 0;
      sum = 0;
      weight = 0;
      const activeSession = id;
      void (async () => {
        let localStream = null, localContext = null, localWorkletURL = null;
        const cleanupLocal = () => {
          localStream?.getTracks().forEach(track => track.stop());
          localContext?.close().catch(() => {});
          if (localWorkletURL) URL.revokeObjectURL(localWorkletURL);
        };
        try {
          if (!navigator.mediaDevices?.getUserMedia) throw new DOMException('Microphone API unavailable', 'NotSupportedError');
          localStream = await navigator.mediaDevices.getUserMedia({audio: {
            echoCancellation: true, noiseSuppression: true, autoGainControl: true, channelCount: 1
          }});
          if (session !== activeSession || stopped || stopping) {
            cleanupLocal();
            if (session === activeSession) finalizeStop(activeSession);
            return;
          }
          stream = localStream;
          const Context = window.AudioContext || window.webkitAudioContext;
          if (!Context) throw new DOMException('AudioContext unavailable', 'NotSupportedError');
          try { localContext = new Context({sampleRate: 16000}); }
          catch { localContext = new Context(); }
          context = localContext;
          source = localContext.createMediaStreamSource(localStream);
          const rate = localContext.sampleRate;
          if (localContext.audioWorklet) {
            try {
              const processor = `class OpenLessPCM extends AudioWorkletProcessor {
                constructor() {
                  super();
                  this.batch = new Float32Array(1024);
                  this.count = 0;
                  this.port.onmessage = event => {
                    if (event.data === 'flush') {
                      if (this.count > 0) {
                        this.port.postMessage(this.batch.slice(0, this.count));
                        this.count = 0;
                      }
                      this.port.postMessage({flushed: true});
                    }
                  };
                }
                process(inputs) {
                  if (!inputs[0]?.[0]) return true;
                  for (const value of inputs[0][0]) {
                    this.batch[this.count++] = value;
                    if (this.count === this.batch.length) {
                      this.port.postMessage(this.batch.slice());
                      this.count = 0;
                    }
                  }
                  return true;
                }
              }; registerProcessor('openless-pcm', OpenLessPCM);`;
              localWorkletURL = URL.createObjectURL(new Blob([processor], {type: 'text/javascript'}));
              workletURL = localWorkletURL;
              await localContext.audioWorklet.addModule(localWorkletURL);
              if (session !== activeSession || stopped || stopping) {
                if (session === activeSession) finalizeStop(activeSession);
                else cleanupLocal();
                return;
              }
              node = new AudioWorkletNode(localContext, 'openless-pcm');
              node.port.onmessage = event => {
                if (session !== activeSession || stopped) return;
                if (event.data && event.data.flushed) {
                  if (flushResolver) flushResolver();
                  return;
                }
                consume(event.data, rate);
              };
            } catch {
              if (session !== activeSession || stopped || stopping) {
                if (session === activeSession) finalizeStop(activeSession);
                else cleanupLocal();
                return;
              }
            }
          }
          if (!node) {
            node = localContext.createScriptProcessor(1024, 1, 1);
            node.onaudioprocess = event => {
              if (session === activeSession && !stopped && !stopping) consume(event.inputBuffer.getChannelData(0), rate);
            };
          }
          silent = localContext.createGain();
          silent.gain.value = 0;
          source.connect(node); node.connect(silent); silent.connect(localContext.destination);
          await localContext.resume();
          if (session !== activeSession || stopped || stopping) {
            if (session === activeSession) finalizeStop(activeSession);
            else cleanupLocal();
          }
        } catch (error) {
          if (session === activeSession && !stopped && !stopping) {
            releaseResources();
            post('error', {name: error.name, message: error.message}, activeSession);
          } else {
            cleanupLocal();
          }
        }
      })();
    };
  </script>
  """#
}
