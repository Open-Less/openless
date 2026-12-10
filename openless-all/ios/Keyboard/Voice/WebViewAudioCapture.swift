import Foundation
import OpenLessShared
import UIKit
import WebKit

/// On-demand microphone capture inside the keyboard extension via WebKit's isolated
/// media-capture process (`getUserMedia`).
///
/// Anti-JetSam & Zero-Leakage Guarantees:
/// 1. NEVER pre-warms or allocates `WKWebView` during normal typing; mounts a 1×1pt
///    non-persistent `WKWebView` ONLY inside `start(...)` when voice capture begins.
/// 2. Streams 16 kHz Int16 Mono PCM chunks incrementally via `StreamingStagedAudioWriter`
///    into App Group `voice-audio/<sessionID>.pcm` (<= 16 KiB RAM buffer, zero whole-file copy).
/// 3. Immediately executes full `teardown()` inside BOTH `stopAndDrain()` (after tail flush)
///    and `cancel()`, releasing the WebContent process BEFORE recognition/IPC begins.
/// 4. Exposes synchronous `teardown()` for `viewWillDisappear` and `didReceiveMemoryWarning`.
@MainActor
final class WebViewAudioCapture: NSObject, AudioCapturePort {
  static let sampleRate: Double = 16_000
  private static let secureOrigin = URL(string: "https://voice.openless.invalid/")!
  private static let handlerName = "olVoiceCapture"
  private static let maxDrainWaitNanoseconds: UInt64 = 130_000_000

  private let containerURLProvider: @MainActor () -> URL?
  private let hostViewProvider: @MainActor () -> UIView?

  private var webView: WKWebView?
  private var messageProxy: WeakVoiceScriptHandler?
  private var writer: StreamingStagedAudioWriter?

  private var activeSessionID: UUID?
  private var isReady = false
  private var isCapturing = false
  private var isDraining = false
  private var receivedFirstFrame = false
  private var captureStartedUptime: TimeInterval = 0

  private var onPCMCallback: (@Sendable (Data) -> Void)?
  private var onLevelCallback: (@Sendable (Float) -> Void)?
  private var onElapsedCallback: (@Sendable (TimeInterval) -> Void)?
  private var onFailureCallback: (@Sendable (String) -> Void)?

  private var startContinuation: CheckedContinuation<Void, Error>?
  private var drainWaiters: [CheckedContinuation<Void, Never>] = []

  private var loadTimeoutTask: Task<Void, Never>?
  private var firstFrameTimeoutTask: Task<Void, Never>?
  private var heartbeatTask: Task<Void, Never>?
  private var drainTimeoutTask: Task<Void, Never>?

  init(
    containerURLProvider: @escaping @MainActor () -> URL?,
    hostViewProvider: @escaping @MainActor () -> UIView?
  ) {
    self.containerURLProvider = containerURLProvider
    self.hostViewProvider = hostViewProvider
    super.init()
  }

  var isAvailable: Bool {
    get async {
      hostViewProvider() != nil && containerURLProvider() != nil
    }
  }

  func start(
    sessionID: UUID,
    onPCM: @escaping @Sendable (Data) -> Void,
    onLevel: @escaping @Sendable (Float) -> Void,
    onElapsed: @escaping @Sendable (TimeInterval) -> Void,
    onFailure: @escaping @Sendable (String) -> Void
  ) async throws {
    // Always start from a clean slate so no residual WebKit instance lingers.
    teardownInternal(abortWriter: true)

    guard let hostView = hostViewProvider() else {
      throw CaptureError.hostViewUnavailable
    }
    guard let containerURL = containerURLProvider() else {
      throw ContractError.unavailable
    }

    let stagedWriter = try StreamingStagedAudio.makeWriter(in: containerURL, sessionID: sessionID)

    self.writer = stagedWriter
    self.activeSessionID = sessionID
    self.onPCMCallback = onPCM
    self.onLevelCallback = onLevel
    self.onElapsedCallback = onElapsed
    self.onFailureCallback = onFailure
    self.isReady = false
    self.isCapturing = false
    self.isDraining = false
    self.receivedFirstFrame = false

    mountOnDemandWebView(in: hostView)

    do {
      try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
        self.startContinuation = continuation
        self.scheduleLoadTimeout(for: sessionID)
      }
    } catch {
      teardownInternal(abortWriter: true)
      throw error
    }
  }

  /// Stops JS capture, waits up to 240 ms for the tail AudioWorklet frame, finalizes the
  /// App Group staged PCM file, and IMMEDIATELY tears down `WKWebView` to reclaim memory
  /// before transcription or host handoff begins.
  func stopAndDrain() async -> URL? {
    cancelScheduledTasks()

    let sessionID = activeSessionID
    let wasCapturing = isCapturing
    isCapturing = false

    if wasCapturing, let sessionID, let webView {
      isDraining = true
      await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
        drainWaiters.append(continuation)
        drainTimeoutTask?.cancel()
        drainTimeoutTask = Task { @MainActor [weak self] in
          do { try await Task.sleep(nanoseconds: Self.maxDrainWaitNanoseconds) } catch { return }
          guard let self, self.activeSessionID == sessionID, self.isDraining else { return }
          self.resumeDrainWaiters()
        }
        webView.evaluateJavaScript("window.olStopCapture('\(sessionID.uuidString)'); 0", completionHandler: nil)
      }
    }

    let stagedURL = finalizeStagedAudio()
    // Critical JetSam defense: destroy WebView synchronously before returning.
    teardownInternal(abortWriter: false)
    return stagedURL
  }

  func cancel() async {
    teardown()
  }

  /// Immediate synchronous teardown for `viewWillDisappear` and `didReceiveMemoryWarning`.
  func teardown() {
    if let sessionID = activeSessionID, let webView {
      webView.evaluateJavaScript("window.olStopCapture('\(sessionID.uuidString)'); 0", completionHandler: nil)
    }
    teardownInternal(abortWriter: true)
  }

  // MARK: - On-Demand WebView Mounting & Immediate Teardown

  private func mountOnDemandWebView(in hostView: UIView) {
    let configuration = WKWebViewConfiguration()
    configuration.allowsInlineMediaPlayback = true
    configuration.allowsPictureInPictureMediaPlayback = false
    configuration.allowsAirPlayForMediaPlayback = false
    configuration.mediaTypesRequiringUserActionForPlayback = []
    configuration.websiteDataStore = .nonPersistent()

    let proxy = WeakVoiceScriptHandler(self)
    messageProxy = proxy
    configuration.userContentController.add(proxy, name: Self.handlerName)

    let created = WKWebView(frame: CGRect(x: 0, y: 0, width: 2, height: 2), configuration: configuration)
    created.uiDelegate = self
    created.navigationDelegate = self
    created.isOpaque = false
    created.backgroundColor = .clear
    created.alpha = 0.01
    created.isUserInteractionEnabled = false
    created.accessibilityElementsHidden = true

    hostView.addSubview(created)
    hostView.sendSubviewToBack(created)
    webView = created
    created.loadHTMLString(Self.capturePageHTML, baseURL: Self.secureOrigin)
  }

  private func teardownInternal(abortWriter: Bool) {
    cancelScheduledTasks()

    if let pendingStart = startContinuation {
      startContinuation = nil
      pendingStart.resume(throwing: CancellationError())
    }
    resumeDrainWaiters()

    isReady = false
    isCapturing = false
    isDraining = false
    receivedFirstFrame = false
    activeSessionID = nil

    if abortWriter {
      writer?.abort()
    }
    writer = nil

    onPCMCallback = nil
    onLevelCallback = nil
    onElapsedCallback = nil
    onFailureCallback = nil

    if let existing = webView {
      // Immediately sever WebKit microphone capture & media playback so iOS extinguishes the
      // orange mic dot and never leaves "OpenLess Keyboard" playing in Control Center.
      existing.setMicrophoneCaptureState(.none)
      existing.pauseAllMediaPlayback(completionHandler: nil)
      existing.setAllMediaPlaybackSuspended(true, completionHandler: nil)
      existing.closeAllMediaPresentations(completionHandler: nil)
      existing.stopLoading()
      existing.loadHTMLString("", baseURL: nil)
      existing.uiDelegate = nil
      existing.navigationDelegate = nil
      existing.configuration.userContentController.removeScriptMessageHandler(forName: Self.handlerName)
      existing.removeFromSuperview()
    }
    webView = nil
    messageProxy = nil
  }

  private func finalizeStagedAudio() -> URL? {
    guard let activeWriter = writer else { return nil }
    writer = nil
    do {
      let descriptor = try activeWriter.finish()
      guard descriptor.byteCount >= StreamingStagedAudio.minimumBytes else {
        StreamingStagedAudio.remove(at: descriptor.fileURL)
        return nil
      }
      return descriptor.fileURL
    } catch {
      activeWriter.abort()
      return nil
    }
  }

  private func cancelScheduledTasks() {
    loadTimeoutTask?.cancel()
    loadTimeoutTask = nil
    firstFrameTimeoutTask?.cancel()
    firstFrameTimeoutTask = nil
    heartbeatTask?.cancel()
    heartbeatTask = nil
    drainTimeoutTask?.cancel()
    drainTimeoutTask = nil
  }

  private func resumeDrainWaiters() {
    isDraining = false
    drainTimeoutTask?.cancel()
    drainTimeoutTask = nil
    guard !drainWaiters.isEmpty else { return }
    let waiters = drainWaiters
    drainWaiters.removeAll()
    for waiter in waiters {
      waiter.resume()
    }
  }

  // MARK: - Capture Lifecycle

  private func beginJSCapture() {
    guard let sessionID = activeSessionID, let webView, !isCapturing else { return }
    // Keep `loadTimeoutTask` running until JS actually emits `"started"` so a stalled
    // `getUserMedia` or `AudioContext` never leaves the keyboard stuck in "准备中…".
    isCapturing = true
    receivedFirstFrame = false
    captureStartedUptime = ProcessInfo.processInfo.systemUptime

    webView.setAllMediaPlaybackSuspended(false, completionHandler: nil)

    heartbeatTask?.cancel()
    heartbeatTask = Task { @MainActor [weak self] in
      while !Task.isCancelled {
        do { try await Task.sleep(nanoseconds: 1_000_000_000) } catch { return }
        guard let self, self.isCapturing, self.activeSessionID == sessionID else { return }
        _ = try? await self.webView?.evaluateJavaScript("window.olHeartbeat('\(sessionID.uuidString)'); 0")
      }
    }

    scheduleFirstFrameTimeout(for: sessionID)

    webView.evaluateJavaScript("window.olStartCapture('\(sessionID.uuidString)'); 0") { [weak self] _, error in
      if let error {
        Task { @MainActor [weak self] in
          guard let self, self.activeSessionID == sessionID else { return }
          self.handleCaptureFailure("麦克风采集启动失败：\(error.localizedDescription)")
        }
      }
    }
  }

  private func scheduleLoadTimeout(for sessionID: UUID) {
    loadTimeoutTask?.cancel()
    loadTimeoutTask = Task { @MainActor [weak self] in
      do { try await Task.sleep(nanoseconds: 3_800_000_000) } catch { return }
      guard let self, self.activeSessionID == sessionID, self.startContinuation != nil else { return }
      self.handleCaptureFailure("语音采集引擎准备超时，请重试。")
    }
  }

  private func scheduleFirstFrameTimeout(for sessionID: UUID) {
    firstFrameTimeoutTask?.cancel()
    firstFrameTimeoutTask = Task { @MainActor [weak self] in
      do { try await Task.sleep(nanoseconds: 3_500_000_000) } catch { return }
      guard let self, self.isCapturing, self.activeSessionID == sessionID, !self.receivedFirstFrame else { return }
      self.handleCaptureFailure("未能获取到麦克风声音，请检查麦克风权限后重试。")
    }
  }

  private func handleCaptureFailure(_ message: String) {
    if let pending = startContinuation {
      startContinuation = nil
      teardownInternal(abortWriter: true)
      pending.resume(throwing: CaptureError.runtime(message))
      return
    }
    let failureCallback = onFailureCallback
    teardownInternal(abortWriter: true)
    failureCallback?(message)
  }

  fileprivate func handleMessage(_ body: Any) {
    guard let payload = body as? [String: Any], let type = payload["type"] as? String else { return }
    switch type {
    case "ready":
      isReady = true
      if activeSessionID != nil && !isCapturing {
        beginJSCapture()
      }

    case "started":
      guard let idString = payload["id"] as? String, idString == activeSessionID?.uuidString else { return }
      loadTimeoutTask?.cancel()
      loadTimeoutTask = nil
      captureStartedUptime = ProcessInfo.processInfo.systemUptime
      if let pending = startContinuation {
        startContinuation = nil
        pending.resume()
      }

    case "audio":
      guard (isCapturing || isDraining),
            let idString = payload["id"] as? String,
            idString == activeSessionID?.uuidString,
            let base64 = payload["data"] as? String,
            let pcm = Data(base64Encoded: base64),
            !pcm.isEmpty
      else { return }

      if !receivedFirstFrame {
        receivedFirstFrame = true
        firstFrameTimeoutTask?.cancel()
        firstFrameTimeoutTask = nil
      }

      if let writer {
        do {
          try writer.append(pcm)
        } catch StagedAudioError.exceedsMaxSize {
          handleCaptureFailure("录音已达到最长时长限制。")
          return
        } catch {
          handleCaptureFailure("音频写入失败，请重试。")
          return
        }
      }

      let rawRMS = (payload["rms"] as? NSNumber)?.floatValue ?? 0
      let clampedRMS = rawRMS.isFinite ? min(1.0, max(0.0, rawRMS)) : 0
      let elapsed = max(0, ProcessInfo.processInfo.systemUptime - captureStartedUptime)
      onPCMCallback?(pcm)
      onLevelCallback?(clampedRMS)
      onElapsedCallback?(elapsed)

    case "stopped":
      guard let idString = payload["id"] as? String, idString == activeSessionID?.uuidString else { return }
      resumeDrainWaiters()

    case "interrupted", "failed":
      guard let idString = payload["id"] as? String, idString == activeSessionID?.uuidString else { return }
      let reason = (payload["reason"] as? String) ?? "unknown"
      if reason.contains("NotAllowedError") || reason.contains("Permission") {
        handleCaptureFailure("请在系统设置中允许 OpenLess 使用麦克风。")
      } else {
        handleCaptureFailure("录音已中断，请重试。")
      }

    default:
      break
    }
  }

  // MARK: - Error Type

  enum CaptureError: Error, LocalizedError, Sendable {
    case hostViewUnavailable
    case runtime(String)

    var errorDescription: String? {
      switch self {
      case .hostViewUnavailable:
        return "键盘视图尚未就绪，请重试。"
      case .runtime(let message):
        return message
      }
    }
  }

  // MARK: - Embedded Capture Page (AudioWorklet with ScriptProcessor fallback)

  private static let capturePageHTML = """
  <!doctype html><html><head><meta charset="utf-8"></head><body><script>
  (function() {
    const TARGET_RATE = \(Int(sampleRate));
    const post = (msg) => {
      try { window.webkit.messageHandlers.\(handlerName).postMessage(msg); } catch (_) {}
    };
    const encodePCM = (int16) => {
      const bytes = new Uint8Array(int16.buffer, int16.byteOffset, int16.byteLength);
      let bin = '';
      for (let i = 0; i < bytes.length; i += 0x8000) {
        bin += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
      }
      return btoa(bin);
    };
    const clearMediaSession = () => {
      try {
        if ('mediaSession' in navigator) {
          navigator.mediaSession.metadata = null;
          navigator.mediaSession.playbackState = 'none';
        }
      } catch (_) {}
    };

    let activeSession = null;

    window.olHeartbeat = (id) => {
      if (activeSession && activeSession.id === id) {
        activeSession.lastHeartbeat = performance.now();
      }
    };

    window.olStopCapture = (id) => {
      if (!activeSession || (id && activeSession.id !== id)) return;
      activeSession.stop(false);
    };

    const workletCode = `
      class OLPCMProcessor extends AudioWorkletProcessor {
        constructor(options) {
          super();
          this.targetRate = (options.processorOptions && options.processorOptions.targetRate) || 16000;
          this.ratio = sampleRate / this.targetRate;
          this.phase = 0;
          this.prevSample = 0;
          this.hasPrev = false;
          this.acc = new Int16Array(1024);
          this.accLen = 0;
          this.energy = 0;
          this.energySamples = 0;
          this.port.onmessage = (event) => {
            if (event && event.data === 'flush') {
              this.flush();
            }
          };
        }
        process(inputs) {
          const channel = inputs[0] && inputs[0][0];
          if (!channel || channel.length === 0) return true;
          if (Math.abs(this.ratio - 1.0) < 0.001) {
            for (let i = 0; i < channel.length; i++) {
              const s = channel[i];
              this.energy += s * s;
              this.energySamples += 1;
              const clamped = Math.max(-1, Math.min(1, s));
              this.acc[this.accLen++] = Math.round(clamped * 32767);
              if (this.accLen >= this.acc.length) {
                this.flush();
              }
            }
            return true;
          }
          // Anti-aliased linear interpolation across continuous fractional sample phase
          const n = channel.length;
          while (this.phase < n) {
            const idx = Math.floor(this.phase);
            const frac = this.phase - idx;
            const s0 = idx === 0 ? (this.hasPrev ? this.prevSample : channel[0]) : channel[idx - 1];
            const s1 = channel[idx];
            const val = s0 + (s1 - s0) * frac;
            this.energy += val * val;
            this.energySamples += 1;
            const clamped = Math.max(-1, Math.min(1, val));
            this.acc[this.accLen++] = Math.round(clamped * 32767);
            if (this.accLen >= this.acc.length) {
              this.flush();
            }
            this.phase += this.ratio;
          }
          this.phase -= n;
          this.prevSample = channel[n - 1];
          this.hasPrev = true;
          return true;
        }
        flush() {
          if (this.accLen === 0) return;
          const out = this.acc.slice(0, this.accLen);
          const rms = this.energySamples > 0 ? Math.sqrt(this.energy / this.energySamples) : 0;
          this.accLen = 0;
          this.energy = 0;
          this.energySamples = 0;
          this.port.postMessage({ buffer: out.buffer, rms }, [out.buffer]);
        }
      }
      registerProcessor('ol-pcm-processor', OLPCMProcessor);
    `;

    window.olStartCapture = async (id) => {
      if (activeSession) { activeSession.stop(true); }
      clearMediaSession();

      let stopped = false;
      let stream = null;
      let context = null;
      let source = null;
      let node = null;
      let sink = null;
      let watchdog = null;
      let workletURL = null;

      const audioSession = navigator.audioSession;

      const finalizeCleanup = (silent) => {
        if (watchdog) { clearInterval(watchdog); watchdog = null; }
        try {
          if (node) {
            if (node.port) node.port.onmessage = null;
            if ('onaudioprocess' in node) node.onaudioprocess = null;
            node.disconnect();
          }
        } catch (_) {}
        try { source && source.disconnect(); } catch (_) {}
        try { sink && sink.disconnect(); } catch (_) {}
        try { stream && stream.getTracks().forEach(t => { t.onended = null; t.stop(); }); } catch (_) {}
        try { context && context.close().catch(() => {}); } catch (_) {}
        try { if (workletURL) URL.revokeObjectURL(workletURL); } catch (_) {}
        try { if (audioSession) audioSession.type = 'ambient'; } catch (_) {}
        clearMediaSession();
        if (!silent) post({ type: 'stopped', id });
      };

      const cleanup = (silent) => {
        if (stopped) return;
        stopped = true;
        if (activeSession && activeSession.id === id) activeSession = null;
        if (!silent && node && node.port) {
          try { node.port.postMessage('flush'); } catch (_) {}
          setTimeout(() => finalizeCleanup(false), 20);
          return;
        }
        finalizeCleanup(silent);
      };

      const session = {
        id,
        lastHeartbeat: performance.now(),
        stop: cleanup
      };
      activeSession = session;

      const fail = (type, reason) => {
        if (stopped) return;
        cleanup(true);
        post({ type, id, reason: String(reason || 'unknown') });
      };

      try {
        // Disable echoCancellation so iOS VoiceProcessingIO does not distort speech harmonics
        // or switch to low-bandwidth telephony audio routes.
        stream = await navigator.mediaDevices.getUserMedia({
          audio: {
            echoCancellation: false,
            noiseSuppression: true,
            autoGainControl: true,
            channelCount: 1
          },
          video: false
        });
        if (stopped) {
          stream.getTracks().forEach(t => t.stop());
          try { if (audioSession) audioSession.type = 'ambient'; } catch (_) {}
          clearMediaSession();
          return;
        }
        clearMediaSession();
        const track = stream.getAudioTracks()[0];
        if (!track) { fail('failed', 'NoAudioTrack'); return; }
        track.onended = () => fail('interrupted', 'track-ended');

        const AudioCtx = window.AudioContext || window.webkitAudioContext;
        // Prefer native 16 kHz CoreAudio resampling first; fall back to hardware rate if unsupported.
        try {
          context = new AudioCtx({ sampleRate: TARGET_RATE, latencyHint: 'interactive' });
        } catch (_) {
          context = new AudioCtx({ latencyHint: 'interactive' });
        }
        await context.resume();
        if (stopped) { cleanup(true); return; }

        source = context.createMediaStreamSource(stream);

        let attachedWorklet = false;
        if (context.audioWorklet && typeof AudioWorkletNode !== 'undefined') {
          try {
            const blob = new Blob([workletCode], { type: 'application/javascript' });
            workletURL = URL.createObjectURL(blob);
            // Guard against AudioWorklet module loading hanging inside keyboard extension WebKit:
            // allow 1600ms so AudioWorklet (numberOfOutputs: 0, zero Control Center playback) succeeds cleanly.
            await Promise.race([
              context.audioWorklet.addModule(workletURL),
              new Promise((_, reject) => setTimeout(() => reject(new Error('worklet-timeout')), 1600))
            ]);
            if (!stopped) {
              const worklet = new AudioWorkletNode(context, 'ol-pcm-processor', {
                numberOfInputs: 1,
                numberOfOutputs: 0,
                channelCount: 1,
                processorOptions: { targetRate: TARGET_RATE }
              });
              worklet.port.onmessage = (event) => {
                const data = event.data;
                if (!data || !data.buffer) return;
                const int16 = new Int16Array(data.buffer);
                if (int16.length > 0) {
                  post({ type: 'audio', id, data: encodePCM(int16), rms: data.rms || 0 });
                }
              };
              source.connect(worklet);
              node = worklet;
              attachedWorklet = true;
            }
          } catch (_) {
            attachedWorklet = false;
          }
        }

        if (!attachedWorklet && !stopped) {
          const processor = context.createScriptProcessor(1024, 1, 1);
          sink = context.createGain();
          sink.gain.value = 0;
          const step = context.sampleRate / TARGET_RATE;
          let pos = 0, sum = 0, count = 0;
          processor.onaudioprocess = (event) => {
            if (stopped) return;
            const input = event.inputBuffer.getChannelData(0);
            const out = new Int16Array(Math.ceil(input.length / step) + 1);
            let written = 0, energy = 0;
            for (let i = 0; i < input.length; i++) {
              const s = input[i];
              energy += s * s; sum += s; count += 1; pos += 1;
              if (pos >= step) {
                pos -= step;
                out[written++] = Math.max(-1, Math.min(1, sum / count)) * 32767;
                sum = 0; count = 0;
              }
            }
            if (written > 0) {
              post({ type: 'audio', id, data: encodePCM(out.subarray(0, written)), rms: Math.sqrt(energy / input.length) });
            }
          };
          source.connect(processor);
          processor.connect(sink);
          sink.connect(context.destination);
          node = processor;
        }

        context.onstatechange = () => {
          if (!stopped && context && context.state !== 'running') {
            fail('interrupted', 'context-' + context.state);
          }
        };
        if (audioSession) {
          audioSession.onstatechange = () => {
            if (!stopped && audioSession.state === 'interrupted') {
              fail('interrupted', 'audio-session-interrupted');
            }
          };
        }

        session.lastHeartbeat = performance.now();
        watchdog = setInterval(() => {
          if (!stopped && performance.now() - session.lastHeartbeat > 3200) {
            fail('interrupted', 'heartbeat-expired');
          }
        }, 500);

        clearMediaSession();
        post({ type: 'started', id, sampleRate: context.sampleRate });
      } catch (error) {
        fail('failed', (error && error.name ? error.name + ': ' : '') + (error && error.message ? error.message : error));
      }
    };

    clearMediaSession();
    post({ type: 'ready' });
  })();
  </script></body></html>
  """
}

extension WebViewAudioCapture: WKUIDelegate, WKNavigationDelegate {
  func webView(
    _ webView: WKWebView,
    decideMediaCapturePermissionsFor origin: WKSecurityOrigin,
    initiatedBy frame: WKFrameInfo,
    type: WKMediaCaptureType
  ) async -> WKPermissionDecision {
    type == .microphone ? .grant : .deny
  }

  func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
    guard self.webView === webView else { return }
    let wasActive = isCapturing || startContinuation != nil
    if wasActive {
      handleCaptureFailure("语音采集进程已重置，请重试。")
    } else {
      teardownInternal(abortWriter: true)
    }
  }
}

private final class WeakVoiceScriptHandler: NSObject, WKScriptMessageHandler {
  private weak var owner: WebViewAudioCapture?
  init(_ owner: WebViewAudioCapture) { self.owner = owner }

  func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
    MainActor.assumeIsolated { [weak owner] in
      owner?.handleMessage(message.body)
    }
  }
}
