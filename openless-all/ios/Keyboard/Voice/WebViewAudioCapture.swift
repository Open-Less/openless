import Foundation
import OpenLessShared
import UIKit
import WebKit

/// Mode B (default): on-demand microphone capture inside the keyboard extension via
/// WebKit's isolated media-capture process (`getUserMedia`).
///
/// Design constraints:
/// - Zero jump: does not launch or depend on the containing app being alive.
/// - Zero lingering Dynamic Island / Now Playing artifacts:
///   * Disables PiP and AirPlay media playback on `WKWebViewConfiguration`.
///   * Never touches `AudioContext` or `getUserMedia` until capture is explicitly started.
///   * Keeps Safari's render graph active through a zeroed worklet output and zero-gain
///     destination connection; microphone audio is never played through the speaker.
///     Falls back to `ScriptProcessorNode` if `AudioWorklet` is unavailable.
///   * Clears `navigator.mediaSession` metadata/playbackState and resets
///     `navigator.audioSession.type = 'ambient'` immediately on stop/cancel, then suspends
///     all WebKit media playback.
///   * Tears down `WKWebView` cleanly when the keyboard disappears or receives a memory warning.
@MainActor
final class WebViewAudioCapture: NSObject {
  static let sampleRate: Double = 16_000
  private static let secureOrigin = URL(string: "https://voice.openless.invalid/")!
  private static let handlerName = "olVoiceCapture"

  var onStarted: (() -> Void)?
  var onAudioChunk: ((Data, Float, UInt64) -> Void)?
  var onFailure: ((String) -> Void)?

  private(set) var isReady = false
  private(set) var isCapturing = false
  private var isDraining = false

  private var webView: WKWebView?
  private weak var hostView: UIView?
  private var messageProxy: WeakVoiceScriptHandler?
  private var activeCaptureID: UUID?
  private var pendingStart = false
  private var receivedFirstFrame = false
  private var heartbeatTask: Task<Void, Never>?
  private var loadTimeoutTask: Task<Void, Never>?
  private var firstFrameTimeoutTask: Task<Void, Never>?
  private var drainWaiters: [CheckedContinuation<Void, Never>] = []
  private var stagedURL: URL?
  private var stagedFile: FileHandle?
  private var stagedBytes: UInt64 = 0
  // Disk staging does not retain recording-sized buffers in the extension. Leave
  // one packet's timing margin around the shared recording duration ceiling.
  private static let maxStagedBytes = UInt64(32_000 * (SharedContract.maxRecordingSeconds + 1))

  /// Transfers a bounded, already-drained PCM file without retaining an audio-sized Data.
  func exportStagedAudio(to directory: URL, sessionID: UUID) throws -> URL {
    guard !isCapturing, !isDraining, stagedBytes > 0, let stagedURL else {
      throw ContractError.invalidTransition
    }
    try stagedFile?.close(); stagedFile = nil
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true,
      attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication])
    let destination = directory.appendingPathComponent(sessionID.uuidString + ".pcm")
    guard !FileManager.default.fileExists(atPath: destination.path) else { throw ContractError.invalidTransition }
    try FileManager.default.copyItem(at: stagedURL, to: destination)
    discardStagedAudio()
    return destination
  }
  private func discardStagedAudio() {
    try? stagedFile?.close(); stagedFile = nil
    if let stagedURL { try? FileManager.default.removeItem(at: stagedURL) }
    stagedURL = nil; stagedBytes = 0
  }

  /// Pre-warms only the empty HTML/JS shell (no `AudioContext`, no `getUserMedia`) while the
  /// keyboard is visible in Mode B so tapping the mic starts capture immediately.
  func prepareShell(in view: UIView) {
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
    configuration.allowsPictureInPictureMediaPlayback = false
    configuration.allowsAirPlayForMediaPlayback = false
    configuration.mediaTypesRequiringUserActionForPlayback = []
    configuration.websiteDataStore = .nonPersistent()

    let proxy = WeakVoiceScriptHandler(self)
    messageProxy = proxy
    configuration.userContentController.add(proxy, name: Self.handlerName)

    let created = WKWebView(frame: CGRect(x: 0, y: 0, width: 1, height: 1), configuration: configuration)
    created.uiDelegate = self
    created.navigationDelegate = self
    created.isOpaque = false
    created.backgroundColor = .clear
    created.alpha = 0.005
    created.isUserInteractionEnabled = false
    created.accessibilityElementsHidden = true

    view.addSubview(created)
    view.sendSubviewToBack(created)
    webView = created
    isReady = false
    created.loadHTMLString(Self.capturePageHTML, baseURL: Self.secureOrigin)
  }

  func start(in view: UIView) {
    prepareShell(in: view)
    pendingStart = true
    receivedFirstFrame = false
    if isReady {
      beginCapture()
    } else {
      scheduleLoadTimeout()
    }
  }

  /// Stops capture, drains the final JS audio frame (bounded at 280 ms), releases all
  /// WebKit media tracks/sessions, and suspends media playback immediately.
  func stopAndDrain() async {
    pendingStart = false
    loadTimeoutTask?.cancel(); loadTimeoutTask = nil
    firstFrameTimeoutTask?.cancel(); firstFrameTimeoutTask = nil
    heartbeatTask?.cancel(); heartbeatTask = nil

    guard isCapturing, let captureID = activeCaptureID else {
      isDraining = false
      suspendWebKitMedia()
      return
    }
    isCapturing = false
    isDraining = true

    guard let webView else {
      activeCaptureID = nil
      isDraining = false
      return
    }

    await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
      drainWaiters.append(continuation)
      webView.evaluateJavaScript("window.olStopCapture('\(captureID.uuidString)'); 0", completionHandler: nil)
      Task { @MainActor [weak self] in
        try? await Task.sleep(for: .milliseconds(280))
        guard let self, self.activeCaptureID == captureID else { return }
        self.activeCaptureID = nil
        self.isDraining = false
        self.suspendWebKitMedia()
        self.resumeDrainWaiters()
      }
    }
  }

  func cancel() {
    pendingStart = false
    loadTimeoutTask?.cancel(); loadTimeoutTask = nil
    firstFrameTimeoutTask?.cancel(); firstFrameTimeoutTask = nil
    heartbeatTask?.cancel(); heartbeatTask = nil

    let endedID = activeCaptureID
    activeCaptureID = nil
    isCapturing = false
    isDraining = false
    receivedFirstFrame = false
    resumeDrainWaiters()

    if let endedID {
      webView?.evaluateJavaScript("window.olStopCapture('\(endedID.uuidString)'); 0", completionHandler: nil)
    }
    suspendWebKitMedia()
    discardStagedAudio()
  }

  /// Releases the entire `WKWebView` (call on `viewWillDisappear` / `didReceiveMemoryWarning`).
  func teardown() {
    cancel()
    isReady = false
    if let webView {
      webView.stopLoading()
      webView.uiDelegate = nil
      webView.navigationDelegate = nil
      webView.configuration.userContentController.removeScriptMessageHandler(forName: Self.handlerName)
      webView.removeFromSuperview()
    }
    webView = nil
    messageProxy = nil
  }

  // MARK: - Internal Capture Lifecycle

  private func beginCapture() {
    guard pendingStart, !isCapturing, let webView else { return }
    pendingStart = false
    loadTimeoutTask?.cancel(); loadTimeoutTask = nil
    isCapturing = true
    receivedFirstFrame = false

    let id = UUID()
    discardStagedAudio()
    let url = FileManager.default.temporaryDirectory.appendingPathComponent("openless-voice-\(id.uuidString).pcm")
    do {
      guard FileManager.default.createFile(atPath: url.path, contents: nil,
        attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication]) else {
        throw ContractError.unavailable
      }
      stagedURL = url
      stagedFile = try FileHandle(forWritingTo: url)
    } catch { failCapture("无法暂存录音，请重试。"); return }
    activeCaptureID = id

    webView.setAllMediaPlaybackSuspended(false, completionHandler: nil)

    heartbeatTask?.cancel()
    heartbeatTask = Task { @MainActor [weak self] in
      while !Task.isCancelled {
        do { try await Task.sleep(for: .seconds(1)) } catch { return }
        guard let self, self.isCapturing, self.activeCaptureID == id else { return }
        _ = try? await self.webView?.evaluateJavaScript("window.olHeartbeat('\(id.uuidString)'); 0")
      }
    }

    scheduleFirstFrameTimeout(for: id)

    webView.evaluateJavaScript("window.olStartCapture('\(id.uuidString)'); 0") { [weak self] _, error in
      if let error {
        Task { @MainActor [weak self] in
          guard let self, self.activeCaptureID == id else { return }
          self.failCapture("麦克风采集启动失败：\(error.localizedDescription)")
        }
      }
    }
  }

  private func scheduleLoadTimeout() {
    loadTimeoutTask?.cancel()
    loadTimeoutTask = Task { @MainActor [weak self] in
      do { try await Task.sleep(for: .seconds(4)) } catch { return }
      guard let self, self.pendingStart, !self.isReady else { return }
      self.pendingStart = false
      self.failCapture("语音采集引擎准备超时，请重试。")
    }
  }

  private func scheduleFirstFrameTimeout(for id: UUID, milliseconds: Int = 10_000) {
    firstFrameTimeoutTask?.cancel()
    firstFrameTimeoutTask = Task { @MainActor [weak self] in
      do { try await Task.sleep(for: .milliseconds(milliseconds)) } catch { return }
      guard let self, self.isCapturing, self.activeCaptureID == id, !self.receivedFirstFrame else { return }
      self.failCapture("未能获取到麦克风声音，请检查麦克风权限后重试。")
    }
  }

  private func suspendWebKitMedia() {
    guard let webView else { return }
    webView.setAllMediaPlaybackSuspended(true, completionHandler: nil)
    webView.closeAllMediaPresentations(completionHandler: nil)
  }

  private func resumeDrainWaiters() {
    let waiters = drainWaiters
    drainWaiters.removeAll()
    for waiter in waiters { waiter.resume() }
  }

  private func failCapture(_ message: String) {
    cancel()
    onFailure?(message)
  }

  fileprivate func handleMessage(_ body: Any) {
    guard let payload = body as? [String: Any], let type = payload["type"] as? String else { return }
    switch type {
    case "ready":
      isReady = true
      loadTimeoutTask?.cancel(); loadTimeoutTask = nil
      if pendingStart {
        beginCapture()
      }
    case "started":
      guard let idString = payload["id"] as? String, idString == activeCaptureID?.uuidString else { return }
      if !receivedFirstFrame, let id = activeCaptureID { scheduleFirstFrameTimeout(for: id, milliseconds: 1200) }
      onStarted?()
    case "audio":
      guard (isCapturing || isDraining),
        let idString = payload["id"] as? String, idString == activeCaptureID?.uuidString,
        let base64 = payload["data"] as? String,
        let pcm = Data(base64Encoded: base64),
        !pcm.isEmpty, pcm.count.isMultiple(of: 2), pcm.count <= 64 * 1024
      else { return }
      guard stagedBytes + UInt64(pcm.count) <= Self.maxStagedBytes, let stagedFile else {
        failCapture("录音已达到容量限制，请分段录音。"); return
      }
      do { try stagedFile.write(contentsOf: pcm) }
      catch { failCapture("录音暂存失败，请重试。"); return }
      stagedBytes += UInt64(pcm.count)
      if !receivedFirstFrame {
        receivedFirstFrame = true
        firstFrameTimeoutTask?.cancel(); firstFrameTimeoutTask = nil
      }
      let rawRMS = (payload["rms"] as? NSNumber)?.floatValue ?? 0
      let rms = rawRMS.isFinite ? max(0, min(1, rawRMS)) : 0
      let elapsedMs = stagedBytes * 1000 / 32_000
      onAudioChunk?(pcm, rms, elapsedMs)
    case "stopped":
      guard let idString = payload["id"] as? String, idString == activeCaptureID?.uuidString else { return }
      activeCaptureID = nil
      isDraining = false
      suspendWebKitMedia()
      resumeDrainWaiters()
    case "interrupted", "failed":
      guard let idString = payload["id"] as? String, idString == activeCaptureID?.uuidString else { return }
      let reason = (payload["reason"] as? String) ?? "unknown"
      if reason.contains("NotAllowedError") || reason.contains("Permission") {
        failCapture("请在系统设置中允许 OpenLess 使用麦克风。")
      } else {
        failCapture("录音已中断，请重试。")
      }
    default:
      break
    }
  }

  // MARK: - Embedded Capture Page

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
          this.step = sampleRate / this.targetRate;
          this.pos = 0;
          this.sum = 0;
          this.count = 0;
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
          for (let i = 0; i < channel.length; i++) {
            const s = channel[i];
            this.energy += s * s;
            this.energySamples += 1;
            this.sum += s;
            this.count += 1;
            this.pos += 1;
            if (this.pos >= this.step) {
              this.pos -= this.step;
              const avg = this.sum / this.count;
              this.acc[this.accLen++] = Math.max(-1, Math.min(1, avg)) * 32767;
              this.sum = 0;
              this.count = 0;
              if (this.accLen >= this.acc.length) {
                this.flush();
              }
            }
          }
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
        try { if (context) context.onstatechange = null; } catch (_) {}
        try { if (audioSession) audioSession.onstatechange = null; } catch (_) {}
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
          setTimeout(() => finalizeCleanup(false), 60);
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
        try { if (audioSession) audioSession.type = 'play-and-record'; } catch (_) {}
        stream = await navigator.mediaDevices.getUserMedia({
          audio: {
            echoCancellation: true,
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
        context = new AudioCtx({ latencyHint: 'interactive' });
        await context.resume();
        if (stopped) { finalizeCleanup(true); return; }

        source = context.createMediaStreamSource(stream);

        let attachedWorklet = false;
        if (context.audioWorklet && typeof AudioWorkletNode !== 'undefined') {
          try {
            const blob = new Blob([workletCode], { type: 'application/javascript' });
            workletURL = URL.createObjectURL(blob);
            await context.audioWorklet.addModule(workletURL);
            if (!stopped) {
              const worklet = new AudioWorkletNode(context, 'ol-pcm-processor', {
                numberOfInputs: 1,
                numberOfOutputs: 1,
                outputChannelCount: [1],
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
              // Safari may never pull a disconnected zero-output worklet. The
              // processor leaves its output zero-filled; this sink stays silent.
              sink = context.createGain();
              sink.gain.value = 0;
              source.connect(worklet);
              worklet.connect(sink);
              sink.connect(context.destination);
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
    isReady = false
    let wasActive = isCapturing || pendingStart
    teardown()
    if wasActive {
      onFailure?("语音采集进程已重置，请重试。")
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

/// This temporary envelope is intentionally value-only and separate from the shared
/// package, so Track A can replace it with its staged-audio contract without changing UI.
private struct KeyboardStagedAudioEnvelope: Codable {
  static let mailboxKey = "voice.audio.staged.v1"
  let sessionID: UUID
  let fileName: String
  let byteCount: UInt64
  let sampleRate: Int
  let createdAt: Date
}

@MainActor final class KeyboardVoiceRuntimeAdapter: KeyboardVoiceRuntimePort {
  var onHostSnapshot: ((VoiceHostSnapshot) -> Void)?
  var onCapabilities: ((KeyboardVoiceCapabilities?) -> Void)?
  private let capture = WebViewAudioCapture()
  private weak var controller: UIInputViewController?
  private var mailbox: Mailbox?
  private var observer: MailboxObserver?
  var canCaptureWebAudio: Bool { capture.isReady }

  func attach(controller: UIInputViewController, mailbox: Mailbox?) {
    self.controller = controller
    updateMailbox(mailbox)
  }
  func updateMailbox(_ mailbox: Mailbox?) {
    self.mailbox = mailbox
    observer = mailbox == nil ? nil : MailboxObserver(name: SharedContainer.voiceStateNotification) { [weak self] in
      self?.refresh()
    }
    refresh()
  }
  func prepare(in view: UIView) { capture.prepareShell(in: view); pruneExpiredStaging() }
  func teardown() { capture.teardown() }
  func startWeb(in view: UIView, onPCM: @escaping (Float, UInt64) -> Void,
    onFailure: @escaping (String) -> Void) {
    capture.onAudioChunk = { _, level, elapsed in onPCM(level, elapsed) }
    capture.onFailure = onFailure
    capture.start(in: view)
  }
  func stopWebAndStage(sessionID: UUID) async throws {
    await capture.stopAndDrain()
    try Task.checkCancellation()
    guard let mailbox else { throw ContractError.unavailable }
    let directory = mailbox.databaseURL.deletingLastPathComponent().appendingPathComponent("staged-audio", isDirectory: true)
    let url = try capture.exportStagedAudio(to: directory, sessionID: sessionID)
    do {
      let attributes = try FileManager.default.attributesOfItem(atPath: url.path)
      let count = (attributes[.size] as? NSNumber)?.uint64Value ?? 0
      let value = KeyboardStagedAudioEnvelope(sessionID: sessionID, fileName: url.lastPathComponent,
        byteCount: count, sampleRate: 16_000, createdAt: Date())
      try mailbox.set(value, for: KeyboardStagedAudioEnvelope.mailboxKey)
    } catch {
      try? FileManager.default.removeItem(at: url)
      throw error
    }
  }
  func cancelWeb() { capture.cancel() }
  func send(_ command: VoiceIPCCommand) throws {
    guard let mailbox else { throw ContractError.unavailable }
    try mailbox.set(command, for: VoiceIPCCommand.mailboxKey)
  }
  func notifyHost() { SharedContainer.post(SharedContainer.voiceCommandNotification) }
  func refresh() {
    guard let mailbox else { return }
    if let capabilities = try? mailbox.value(KeyboardVoiceCapabilities.self, for: VoiceHostSnapshot.capabilitiesMailboxKey),
      capabilities.isValid { onCapabilities?(capabilities) }
    if let snapshot = try? mailbox.value(VoiceHostSnapshot.self, for: VoiceHostSnapshot.mailboxKey) {
      onHostSnapshot?(snapshot)
    }
  }
  func openHost(sessionID: UUID, intent: KeyboardVoiceIntent, processingStagedAudio: Bool,
    completion: @escaping @MainActor (Bool) -> Void) {
    guard let controller else { completion(false); return }
    let hostID = HostAppResolver.resolveCurrentHostBundleID(for: controller)
    guard let baseURL = VoiceStartDeepLink(sessionID: sessionID, hostBundleID: hostID,
      intent: intent, mode: .pipOnDemand).makeURL(),
      var components = URLComponents(url: baseURL, resolvingAgainstBaseURL: false) else { completion(false); return }
    if processingStagedAudio { components.queryItems?.append(URLQueryItem(name: "stagedAudio", value: "1")) }
    guard let url = components.url else { completion(false); return }
    KeyboardOpenURLBridge.open(url, from: controller, completion: completion)
  }
  func claimInsertion(_ id: UUID, sessionID: UUID, target: InputTarget) throws -> InsertionRequest? {
    guard let mailbox, let value = try mailbox.insertion(id), value.sessionID == sessionID,
      value.target == target else { return nil }
    return try mailbox.claimInsertion(id, target: target)
  }
  func acknowledgeInsertion(_ id: UUID) throws {
    guard let mailbox else { throw ContractError.unavailable }
    try mailbox.acknowledgeInsertion(id)
  }
  func rejectInsertion(_ id: UUID) { try? mailbox?.revokeInsertion(id) }
  func releaseStagedAudio(sessionID: UUID) {
    guard let mailbox else { return }
    let url = mailbox.databaseURL.deletingLastPathComponent().appendingPathComponent("staged-audio", isDirectory: true)
      .appendingPathComponent(sessionID.uuidString + ".pcm")
    try? FileManager.default.removeItem(at: url)
  }
  private func pruneExpiredStaging() {
    guard let mailbox else { return }
    let directory = mailbox.databaseURL.deletingLastPathComponent().appendingPathComponent("staged-audio", isDirectory: true)
    guard let urls = try? FileManager.default.contentsOfDirectory(at: directory,
      includingPropertiesForKeys: [.contentModificationDateKey]) else { return }
    for url in urls where url.pathExtension == "pcm" && UUID(uuidString: url.deletingPathExtension().lastPathComponent) != nil {
      if let date = try? url.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate,
        Date().timeIntervalSince(date) > 300 { try? FileManager.default.removeItem(at: url) }
    }
  }
}
