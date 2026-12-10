import AVFoundation
import CallKit
import Foundation
import OpenLessShared
import UIKit
import os

/// Hardware `AVAudioEngine` capture controller coordinated cleanly with PiP keep-alive.
///
/// Key guarantees:
/// - ZERO standby silent audio playback and ZERO idle `.playAndRecord` session:
///   the microphone and `AVAudioSession` are ONLY activated while actively recording and
///   are deactivated immediately on stop/cancel (`.notifyOthersOnDeactivation`), so iOS never
///   shows an idle orange mic indicator or Control Center "Now Playing" banner.
/// - Validates `hwFormat.sampleRate > 0 && hwFormat.channelCount > 0` before mounting the tap.
/// - Runs a strict **1.2s first-frame PCM watchdog** with exactly 1 bounded engine rebuild retry.
/// - Immediately removes the input tap and releases the microphone upon `stopCapture()` or `cancelCapture()`
///   before waiting for resampler tail drain.
/// - Outputs canonical 16 kHz / Int16 / Mono PCM alongside real-time RMS audio levels.
@MainActor
final class OnDemandAudioController {
  static let firstFrameWatchdogMilliseconds = 1_200

  var onMediaServicesReset: (() -> Void)?
  var onActiveCaptureInterrupted: ((String) -> Void)?

  private(set) var isCapturing = false
  private(set) var isStandbyKeepAliveRunning = false
  private(set) var isInterrupted = false
  private(set) var lastError: String?

  var diagnosticSummary: String {
    let session = AVAudioSession.sharedInstance()
    return "audio(capturing=\(isCapturing), standby=\(isStandbyKeepAliveRunning), "
      + "interrupted=\(isInterrupted), category=\(session.category.rawValue), "
      + "error=\(lastError ?? "none"))"
  }

  private var engine = AVAudioEngine()
  private var inputTapInstalled = false
  private let callObserver = CXCallObserver()
  private var keepStandbyArmed = false
  private var isStarting = false
  private var isDraining = false
  private var startRevision: UInt64 = 0
  private nonisolated(unsafe) var notificationTokens: [NSObjectProtocol] = []

  // Thread-safe generation lock so real-time audio tap closures never retain `self`
  // and stale tap callbacks drop instantly upon stop/rebuild.
  private let captureGenerationLock = OSAllocatedUnfairLock<UInt64>(initialState: 0)
  private var pcmWorker: PCMWorker?
  private var pcmQueueTask: Task<Void, Never>?
  private var packetContinuation: AsyncStream<AudioPacket>.Continuation?

  init() {
    observeAudioNotifications()
  }

  deinit {
    for token in notificationTokens {
      NotificationCenter.default.removeObserver(token)
    }
  }

  // MARK: - Microphone Permission

  static func hasMicrophonePermission() -> Bool {
    if #available(iOS 17.0, *) {
      return AVAudioApplication.shared.recordPermission == .granted
    }
    return AVAudioSession.sharedInstance().recordPermission == .granted
  }

  static func requestMicrophonePermissionIfNeeded() async -> Bool {
    if #available(iOS 17.0, *) {
      switch AVAudioApplication.shared.recordPermission {
      case .granted:
        return true
      case .denied:
        return false
      case .undetermined:
        return await AVAudioApplication.requestRecordPermission()
      @unknown default:
        return false
      }
    } else {
      let session = AVAudioSession.sharedInstance()
      switch session.recordPermission {
      case .granted:
        return true
      case .denied:
        return false
      case .undetermined:
        return await withCheckedContinuation { continuation in
          session.requestRecordPermission { granted in
            continuation.resume(returning: granted)
          }
        }
      @unknown default:
        return false
      }
    }
  }

  // MARK: - Standby Keep-Alive (Zero Idle Audio Session / Zero Silent Playback)

  func setStandbyKeepAliveArmed(_ armed: Bool) {
    keepStandbyArmed = armed
    // Never play silent audio or hold `.playAndRecord` while idle — VideoCall PiP keeps the host alive
    // without touching the microphone, Bluetooth HFP route, or Control Center Now Playing.
    isStandbyKeepAliveRunning = false
    if !armed && !isCapturing && !isStarting && !isDraining {
      deactivateAudioSessionSafely()
    }
  }

  private func deactivateAudioSessionSafely() {
    isStandbyKeepAliveRunning = false
    try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
  }

  // MARK: - On-Demand Capture with 1.2s First-PCM Watchdog & 1 Bounded Retry

  func startCapture(
    onPCM: @escaping @Sendable (Data) -> Void,
    onLevel: (@Sendable (Float) -> Void)? = nil
  ) async throws {
    guard !isCapturing, !isStarting, !isDraining else {
      throw ContractError.invalidTransition
    }
    if isPhoneCallActive() {
      throw VoiceFailure.recognition("当前正在通话中，请挂断后再录音。")
    }
    // Clear any stale background interruption flag (e.g. from prior keyboard WebView capture)
    // before explicitly starting a new user-initiated capture session.
    isInterrupted = false

    isStarting = true
    startRevision &+= 1
    let revision = startRevision
    defer {
      if startRevision == revision {
        isStarting = false
      }
    }

    guard await Self.requestMicrophonePermissionIfNeeded() else {
      throw VoiceFailure.permission
    }
    guard isStarting, startRevision == revision, !Task.isCancelled, !isInterrupted, !isPhoneCallActive() else {
      throw VoiceFailure.cancelled
    }

    // Bounded startup policy: attempt up to 2 times (initial + 1 engine rebuild on format/watchdog failure).
    for attempt in 0..<2 {
      do {
        try await startCaptureAttempt(onPCM: onPCM, onLevel: onLevel)
        guard startRevision == revision, !Task.isCancelled else {
          throw VoiceFailure.cancelled
        }
        return
      } catch {
        if startRevision == revision {
          await cleanupFailedStart()
        }
        try Task.checkCancellation()
        if attempt == 1 {
          throw error
        }
        guard startRevision == revision, isStarting else {
          throw VoiceFailure.cancelled
        }
        rebuildEngine()
      }
    }
  }

  private func configureCompatibleSession(_ session: AVAudioSession) throws {
    let options: AVAudioSession.CategoryOptions = [
      .mixWithOthers,
      .defaultToSpeaker,
      .allowBluetooth,
      .allowBluetoothA2DP,
    ]
    if session.category != .playAndRecord || session.mode != .default || session.categoryOptions != options {
      try session.setCategory(.playAndRecord, mode: .default, options: options)
    }
  }

  private func startCaptureAttempt(
    onPCM: @escaping @Sendable (Data) -> Void,
    onLevel: (@Sendable (Float) -> Void)?
  ) async throws {
    let session = AVAudioSession.sharedInstance()
    do {
      try configureCompatibleSession(session)
      try? session.setPreferredIOBufferDuration(0.010)
      try? session.setAllowHapticsAndSystemSoundsDuringRecording(true)
      try session.setActive(true)
    } catch {
      lastError = error.localizedDescription
      restorePostCaptureSession()
      throw VoiceFailure.recognition("麦克风会话启动失败，请重试。")
    }

    let inputNode = engine.inputNode
    let hwFormat = inputNode.outputFormat(forBus: 0)
    guard hwFormat.sampleRate > 0, hwFormat.channelCount > 0 else {
      restorePostCaptureSession()
      throw VoiceFailure.format
    }

    let worker = PCMWorker()
    pcmWorker = worker

    var continuationRef: AsyncStream<AudioPacket>.Continuation?
    let stream = AsyncStream<AudioPacket>(bufferingPolicy: .bufferingNewest(32)) { continuation in
      continuationRef = continuation
    }
    packetContinuation = continuationRef

    var firstFrameContinuation: AsyncStream<Bool>.Continuation?
    let firstFrames = AsyncStream<Bool>(bufferingPolicy: .bufferingNewest(1)) { continuation in
      firstFrameContinuation = continuation
    }
    let firstFrameSignal = firstFrameContinuation

    pcmQueueTask = Task.detached(priority: .userInitiated) {
      for await packet in stream {
        if Task.isCancelled { break }
        if let pcm = try? await worker.convert(packet), !pcm.isEmpty {
          onPCM(pcm)
          if let onLevel {
            onLevel(AudioPCM.rmsLevel(pcm16kMono: pcm))
          }
          firstFrameSignal?.yield(true)
          firstFrameSignal?.finish()
        }
      }
      if !Task.isCancelled, let tail = try? await worker.finish() {
        for chunk in tail where !chunk.isEmpty {
          onPCM(chunk)
        }
      }
    }

    if inputTapInstalled {
      inputNode.removeTap(onBus: 0)
      inputTapInstalled = false
    }
    let activeGen = captureGenerationLock.withLock { value -> UInt64 in
      value &+= 1
      return value
    }
    var tapError: NSError?
    let tapInstalled = Self.installCaptureTap(
      on: inputNode,
      generationLock: captureGenerationLock,
      activeGeneration: activeGen,
      continuation: continuationRef,
      errorOut: &tapError
    )

    guard tapInstalled else {
      await cleanupFailedStart()
      lastError = tapError?.localizedDescription
      throw VoiceFailure.recognition("无法挂载麦克风采集通道，请重试。")
    }
    inputTapInstalled = true

    var startObjCError: NSError?
    var startSwiftError: Error?
    let started = OLCatchObjCException({
      do {
        self.engine.prepare()
        try self.engine.start()
      } catch {
        startSwiftError = error
      }
    }, &startObjCError)

    if !started || startSwiftError != nil {
      await cleanupFailedStart()
      lastError = startObjCError?.localizedDescription ?? startSwiftError?.localizedDescription ?? "unknown"
      throw VoiceFailure.recognition("无法启动麦克风采集，请重试。")
    }

    isCapturing = true
    isInterrupted = false
    lastError = nil
    defer { firstFrameSignal?.finish() }

    // 1.2s first-frame PCM watchdog prevents silent 0:00 locked-mic recordings
    let watchdogMs = Self.firstFrameWatchdogMilliseconds
    let receivedPCM = await withTaskGroup(of: Bool.self) { group in
      group.addTask {
        for await frame in firstFrames { return frame }
        return false
      }
      group.addTask {
        do { try await Task.sleep(for: .milliseconds(watchdogMs)) } catch { return false }
        return false
      }
      let result = await group.next() ?? false
      group.cancelAll()
      return result
    }

    guard receivedPCM else {
      throw VoiceFailure.recognition("麦克风未返回音频，已释放录音通道，请重试。")
    }
  }

  /// Installs the CoreAudio tap from a `nonisolated` context so Swift 6 NEVER injects
  /// a `@MainActor` runtime isolation assertion (`_swift_task_checkIsolatedSwift`) into
  /// the background `RealtimeMessenger.mServiceQueue` audio callback.
  private nonisolated static func installCaptureTap(
    on inputNode: AVAudioInputNode,
    generationLock: OSAllocatedUnfairLock<UInt64>,
    activeGeneration: UInt64,
    continuation: AsyncStream<AudioPacket>.Continuation?,
    errorOut: inout NSError?
  ) -> Bool {
    OLCatchObjCException({
      inputNode.installTap(onBus: 0, bufferSize: 512, format: nil) { buffer, _ in
        let matches = generationLock.withLock { $0 == activeGeneration }
        guard matches else { return }
        if let packet = try? AudioPacket(copying: buffer) {
          continuation?.yield(packet)
        }
      }
    }, &errorOut)
  }

  /// Immediately removes input tap & releases hardware microphone, then drains trailing PCM.
  func stopCapture() async {
    guard !isDraining else { return }
    isStarting = false
    startRevision &+= 1
    guard isCapturing else {
      restorePostCaptureSession()
      return
    }
    isCapturing = false
    isDraining = true
    defer { isDraining = false }

    // Release microphone hardware instantaneously BEFORE awaiting resampler drain
    releaseMicrophoneHardwareImmediately()

    packetContinuation?.finish()
    packetContinuation = nil
    await pcmQueueTask?.value
    pcmQueueTask = nil
    pcmWorker = nil

    restorePostCaptureSession()
  }

  /// Immediately aborts capture, discards queued packets, and releases hardware microphone.
  func cancelCapture() async {
    isStarting = false
    startRevision &+= 1
    isCapturing = false
    releaseMicrophoneHardwareImmediately()

    pcmQueueTask?.cancel()
    packetContinuation?.finish()
    packetContinuation = nil
    pcmQueueTask = nil
    pcmWorker = nil

    restorePostCaptureSession()
  }

  // MARK: - Internal Helpers

  private func releaseMicrophoneHardwareImmediately() {
    captureGenerationLock.withLock { $0 &+= 1 }
    if inputTapInstalled {
      engine.inputNode.removeTap(onBus: 0)
      inputTapInstalled = false
    }
    engine.stop()
    engine = AVAudioEngine()
  }

  private func cleanupFailedStart() async {
    isCapturing = false
    releaseMicrophoneHardwareImmediately()
    pcmQueueTask?.cancel()
    packetContinuation?.finish()
    packetContinuation = nil
    pcmQueueTask = nil
    pcmWorker = nil
    restorePostCaptureSession()
  }

  private func restorePostCaptureSession() {
    guard !isInterrupted else { return }
    // Always release the audio session immediately once recording ends so the orange microphone
    // dot vanishes and AirPods/media playback return to normal immediately.
    deactivateAudioSessionSafely()
  }

  private func rebuildEngine() {
    releaseMicrophoneHardwareImmediately()
  }

  private func isPhoneCallActive() -> Bool {
    callObserver.calls.contains { !$0.hasEnded }
  }

  private func observeAudioNotifications() {
    let center = NotificationCenter.default
    let session = AVAudioSession.sharedInstance()

    notificationTokens.append(
      center.addObserver(forName: AVAudioSession.interruptionNotification, object: session, queue: .main) {
        [weak self] notification in
        let typeRaw = notification.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt
        let optionsRaw = notification.userInfo?[AVAudioSessionInterruptionOptionKey] as? UInt ?? 0
        Task { @MainActor [weak self] in
          guard let self, let typeRaw, let type = AVAudioSession.InterruptionType(rawValue: typeRaw) else { return }
          self.handleInterruption(type: type, options: AVAudioSession.InterruptionOptions(rawValue: optionsRaw))
        }
      }
    )

    notificationTokens.append(
      center.addObserver(forName: AVAudioSession.mediaServicesWereResetNotification, object: session, queue: .main) {
        [weak self] _ in
        Task { @MainActor [weak self] in
          guard let self else { return }
          await self.handleMediaServicesReset()
        }
      }
    )
  }

  private func handleInterruption(
    type: AVAudioSession.InterruptionType,
    options: AVAudioSession.InterruptionOptions
  ) {
    switch type {
    case .began:
      isInterrupted = true
      if isCapturing {
        Task { @MainActor [weak self] in
          guard let self else { return }
          await self.cancelCapture()
          self.onActiveCaptureInterrupted?("录音被系统音频打断。")
        }
      } else {
        engine.stop()
        isStandbyKeepAliveRunning = false
      }
    case .ended:
      isInterrupted = false
    @unknown default:
      break
    }
  }

  private func handleMediaServicesReset() async {
    let wasCapturing = isCapturing
    await cancelCapture()
    isInterrupted = false
    rebuildEngine()
    onMediaServicesReset?()
    if wasCapturing {
      onActiveCaptureInterrupted?("系统音频服务已重置，请重新开始录音。")
    }
  }
}

/// Clean `AudioCapturePort` adapter wrapping `OnDemandAudioController` so application use cases
/// can orchestrate hardware capture through the same domain port as Keyboard WebView capture.
@MainActor
final class OnDemandAudioCapturePort: AudioCapturePort {
  private let controller: OnDemandAudioController
  private var elapsedTimerTask: Task<Void, Never>?

  init(controller: OnDemandAudioController) {
    self.controller = controller
  }

  var isAvailable: Bool {
    get async {
      !controller.isInterrupted
    }
  }

  func start(
    sessionID: UUID,
    onPCM: @escaping @Sendable (Data) -> Void,
    onLevel: @escaping @Sendable (Float) -> Void,
    onElapsed: @escaping @Sendable (TimeInterval) -> Void,
    onFailure: @escaping @Sendable (String) -> Void
  ) async throws {
    controller.onActiveCaptureInterrupted = { message in
      onFailure(message)
    }
    try await controller.startCapture(onPCM: onPCM, onLevel: onLevel)
    let startedAt = Date()
    elapsedTimerTask?.cancel()
    elapsedTimerTask = Task {
      while !Task.isCancelled {
        try? await Task.sleep(for: .milliseconds(200))
        guard !Task.isCancelled else { break }
        onElapsed(Date().timeIntervalSince(startedAt))
      }
    }
  }

  func stopAndDrain() async -> URL? {
    elapsedTimerTask?.cancel()
    elapsedTimerTask = nil
    await controller.stopCapture()
    return nil
  }

  func cancel() async {
    elapsedTimerTask?.cancel()
    elapsedTimerTask = nil
    await controller.cancelCapture()
  }
}
