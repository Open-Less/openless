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
/// - Validates the input format before connecting the capture node.
/// - Runs a strict first-frame PCM watchdog with exactly 1 bounded engine rebuild retry.
/// - Stops the input graph and releases the microphone upon `stopCapture()` or `cancelCapture()`
///   before waiting for resampler tail drain.
/// - Outputs canonical 16 kHz / Int16 / Mono PCM alongside real-time RMS audio levels.
@MainActor
final class OnDemandAudioController {
  /// The 1.8s first-frame watchdog accommodates Bluetooth HFP SCO negotiation on AirPods.
  static let firstFrameWatchdogMilliseconds = 1_800

  var onMediaServicesReset: (() -> Void)?
  var onActiveCaptureInterrupted: ((String) -> Void)?
  var onStateChanged: (() -> Void)?
  var noiseReductionEnabled: Bool = true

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

  /// Dedicated `.userInteractive` serial queue for all blocking CoreAudio / AVAudioSession
  /// operations (`setActive`, `prepare`, `start`, `stop`, `deactivate`) so `@MainActor`
  /// NEVER stalls for 50–700ms during AirPods HFP negotiation or session teardown.
  private nonisolated let audioControlQueue = DispatchQueue(
    label: "app.openless.ios.audio-control",
    qos: .userInteractive
  )
  private let hardware = CaptureHardware()
  private let callObserver = CXCallObserver()
  private var isStarting = false
  private var isDraining = false
  private var startRevision: UInt64 = 0
  private nonisolated(unsafe) var notificationTokens: [NSObjectProtocol] = []

  // Thread-safe generation lock so real-time audio tap closures never retain `self`
  // and stale tap callbacks drop instantly upon stop/rebuild.
  private let captureGenerationLock = OSAllocatedUnfairLock<UInt64>(initialState: 0)
  private var pcmQueueTask: Task<Void, Never>?
  private var packetContinuation: AsyncStream<AudioPacket>.Continuation?
  private var firstTapSignal: AsyncStream<Bool>.Continuation?
  private var activeTap: CaptureTap?

  init() {
    observeAudioNotifications()
    // Allocate the reusable graph off the main thread without opening the input node
    // or activating the audio session.
    let hardware = self.hardware
    audioControlQueue.async { hardware.allocateGraph() }
  }

  deinit {
    for token in notificationTokens {
      NotificationCenter.default.removeObserver(token)
    }
  }

  // MARK: - Microphone Permission

  var canRequestCapture: Bool {
    // iOS may omit the end of an interruption when the app was suspended.
    // Capture reactivates the session and checks for live interruptions on each request.
    if #available(iOS 17.0, *) {
      return AVAudioApplication.shared.recordPermission != .denied
    }
    return AVAudioSession.sharedInstance().recordPermission != .denied
  }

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
    // Never play silent audio or hold `.playAndRecord` while idle — VideoCall PiP keeps the host alive
    // without touching the microphone, Bluetooth HFP route, or Control Center Now Playing.
    isStandbyKeepAliveRunning = false
    if !armed && !isCapturing && !isStarting && !isDraining {
      deactivateAudioSessionSafely()
    }
  }

  private func deactivateAudioSessionSafely() {
    let generation = captureGenerationLock.withLock { $0 }
    scheduleDeactivation(for: generation)
  }

  private func scheduleDeactivation(for generation: UInt64) {
    let lock = captureGenerationLock
    let queue = audioControlQueue
    queue.async {
      guard lock.withLock({ $0 == generation }) else { return }
      do {
        try AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
      } catch let error as NSError where error.code == AVAudioSession.ErrorCode.isBusy.rawValue {
        // Older systems can report busy while the I/O teardown settles.
        queue.asyncAfter(deadline: .now() + .milliseconds(100)) {
          guard lock.withLock({ $0 == generation }) else { return }
          try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        }
      } catch {
        Self.logger.warning("Audio session deactivation failed: \(error.localizedDescription)")
      }
    }
  }

  private nonisolated static let logger = Logger(subsystem: "app.openless.ios", category: "audio-capture")

  // MARK: - On-Demand Capture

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
          isCapturing = false
          releaseHardware(rebuild: true)
          discardPCM()
        }
        try Task.checkCancellation()
        if attempt == 1 {
          throw error
        }
        guard startRevision == revision, isStarting else {
          throw VoiceFailure.cancelled
        }
      }
    }
  }

  private func startCaptureAttempt(
    onPCM: @escaping @Sendable (Data) -> Void,
    onLevel: (@Sendable (Float) -> Void)?
  ) async throws {
    let generation = captureGenerationLock.withLock { value -> UInt64 in
      value &+= 1
      return value
    }
    let (packets, packetContinuation) = AsyncStream<AudioPacket>.makeStream(
      bufferingPolicy: .bufferingOldest(256)
    )
    let (firstFrames, firstTapSignal) = AsyncStream<Bool>.makeStream(bufferingPolicy: .bufferingNewest(1))
    self.packetContinuation = packetContinuation
    self.firstTapSignal = firstTapSignal
    let tap = CaptureTap(
      generation: generation,
      generationLock: captureGenerationLock,
      packets: packetContinuation,
      firstFrame: firstTapSignal,
      onOverflow: { [weak self] in
        Task { @MainActor [weak self] in
          guard let self, self.activeTap?.generation == generation else { return }
          self.abortCapture(rebuild: true)
          self.onActiveCaptureInterrupted?(VoiceFailure.bufferOverflow.localizedDescription)
        }
      }
    )
    activeTap = tap

    let worker = PCMWorker()
    pcmQueueTask = Task.detached(priority: .userInitiated) {
      for await packet in packets {
        if Task.isCancelled { break }
        if let result = try? await worker.convertWithLevel(packet), !result.pcm.isEmpty {
          guard !Task.isCancelled else { break }
          onPCM(result.pcm)
          onLevel?(result.level)
        }
      }
      if !Task.isCancelled, let tail = try? await worker.finish() {
        for chunk in tail where !chunk.isEmpty {
          guard !Task.isCancelled else { break }
          onPCM(chunk)
        }
      }
    }

    let hardware = self.hardware
    let queue = audioControlQueue
    let startTime = ContinuousClock.now
    do {
      try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
        queue.async {
          continuation.resume(with: Result { try hardware.start(tap: tap, queue: queue) })
        }
      }
    } catch {
      if tap.isCurrent { lastError = error.localizedDescription }
      throw error
    }

    guard tap.isCurrent, !Task.isCancelled, !isInterrupted else { throw VoiceFailure.cancelled }
    let watchdogMs = Self.firstFrameWatchdogMilliseconds
    let receivedTap = await withTaskGroup(of: Bool.self) { group in
      group.addTask {
        for await ok in firstFrames { return ok }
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

    guard tap.isCurrent, !Task.isCancelled, !isInterrupted else { throw VoiceFailure.cancelled }
    guard receivedTap else {
      let message = "麦克风未返回音频，已释放录音通道，请重试。"
      lastError = message
      throw VoiceFailure.recognition(message)
    }
    Self.logger.info("Hardware start to first PCM: \(String(describing: startTime.duration(to: .now)), privacy: .public)")
    isCapturing = true
    lastError = nil
  }

  /// Schedules hardware release before waiting for buffered PCM.
  func stopCapture() async {
    guard !isDraining else { return }
    guard isCapturing else {
      abortCapture()
      return
    }
    isStarting = false
    startRevision &+= 1
    isCapturing = false
    isDraining = true
    defer { isDraining = false }

    let hardware = self.hardware
    await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
      audioControlQueue.async {
        hardware.stop(rebuild: false, drain: true)
        continuation.resume()
      }
    }
    releaseHardware(stopGraph: false)
    packetContinuation?.finish()
    packetContinuation = nil
    await pcmQueueTask?.value
    pcmQueueTask = nil
  }

  func cancelCapture() async {
    abortCapture()
  }

  private func abortCapture(rebuild: Bool = false) {
    isStarting = false
    startRevision &+= 1
    isCapturing = false
    releaseHardware(rebuild: rebuild)
    discardPCM()
  }

  private func discardPCM() {
    pcmQueueTask?.cancel()
    packetContinuation?.finish()
    packetContinuation = nil
    pcmQueueTask = nil
  }

  private func releaseHardware(rebuild: Bool = false, stopGraph: Bool = true) {
    let generation = captureGenerationLock.withLock { value -> UInt64 in
      value &+= 1
      return value
    }
    firstTapSignal?.finish()
    firstTapSignal = nil
    activeTap = nil
    let hardware = self.hardware
    if stopGraph { audioControlQueue.async { hardware.stop(rebuild: rebuild) } }
    if !isInterrupted {
      scheduleDeactivation(for: generation)
    }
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
          self.handleMediaServicesReset()
        }
      }
    )

    // Binding to the posting engine's identity avoids handling notifications
    // already queued for a graph replaced after a reset or startup failure.
    notificationTokens.append(
      center.addObserver(forName: .AVAudioEngineConfigurationChange, object: nil, queue: nil) {
        [weak self] notification in
        guard let engine = notification.object as? AVAudioEngine else { return }
        let identity = ObjectIdentifier(engine)
        Task { @MainActor [weak self] in
          await self?.handleEngineConfigurationChange(identity: identity)
        }
      }
    )
  }

  private func handleEngineConfigurationChange(identity: ObjectIdentifier) async {
    guard isCapturing, let tap = activeTap else { return }
    let hardware = self.hardware
    let queue = audioControlQueue
    do {
      try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
        queue.async {
          continuation.resume(with: Result { try hardware.recover(identity: identity, tap: tap, queue: queue) })
        }
      }
    } catch {
      guard tap.isCurrent, isCapturing else { return }
      lastError = error.localizedDescription
      abortCapture(rebuild: true)
      onActiveCaptureInterrupted?("音频设备配置已变更，请重试。")
    }
  }

  private func handleInterruption(
    type: AVAudioSession.InterruptionType,
    options: AVAudioSession.InterruptionOptions
  ) {
    switch type {
    case .began:
      isInterrupted = true
      onStateChanged?()
      if isCapturing || isStarting {
        abortCapture()
        onActiveCaptureInterrupted?("录音被系统音频打断。")
      }
    case .ended:
      isInterrupted = false
      if !isCapturing && !isStarting && !isDraining {
        deactivateAudioSessionSafely()
      }
      onStateChanged?()
    @unknown default:
      break
    }
  }

  private func handleMediaServicesReset() {
    let wasCapturing = isCapturing || isStarting
    isInterrupted = false
    abortCapture(rebuild: true)
    onMediaServicesReset?()
    if wasCapturing {
      onActiveCaptureInterrupted?("系统音频服务已重置，请重新开始录音。")
    }
  }
}

/// Sends buffers already copied out of the real-time capture ring to the PCM worker.
private nonisolated struct CaptureTap: Sendable {
  let generation: UInt64
  let generationLock: OSAllocatedUnfairLock<UInt64>
  let packets: AsyncStream<AudioPacket>.Continuation
  let firstFrame: AsyncStream<Bool>.Continuation
  let onOverflow: @Sendable () -> Void

  var isCurrent: Bool { generationLock.withLock { $0 == generation } }

  func receive(_ buffer: AVAudioPCMBuffer) {
    guard isCurrent else { return }
    if case .dropped = packets.yield(AudioPacket(ownedBuffer: buffer)) {
      packets.finish()
      onOverflow()
      return
    }
    firstFrame.yield(true)
    firstFrame.finish()
  }
}

/// All graph operations run synchronously on OnDemandAudioController's serial control queue.
private nonisolated final class CaptureHardware: @unchecked Sendable {
  private var engine: AVAudioEngine?
  private var sink: AVAudioSinkNode?
  private var drainTimer: DispatchSourceTimer?
  private var drainInput: (() -> Void)?
  private var didRecover = false

  func allocateGraph() {
    if engine == nil { engine = AVAudioEngine() }
  }

  func start(tap: CaptureTap, queue: DispatchQueue) throws {
    guard tap.isCurrent else { throw VoiceFailure.cancelled }
    let session = AVAudioSession.sharedInstance()
    let options: AVAudioSession.CategoryOptions = [
      .mixWithOthers,
      .defaultToSpeaker,
      .allowBluetoothHFP,
      .allowBluetoothA2DP,
    ]
    let activatedAt = ContinuousClock.now
    do {
      if session.category != .playAndRecord || session.mode != .default || session.categoryOptions != options {
        try session.setCategory(.playAndRecord, mode: .default, options: options)
        try? session.setPreferredIOBufferDuration(0.010)
        try? session.setAllowHapticsAndSystemSoundsDuringRecording(true)
      }
      try session.setActive(true)
    } catch {
      throw VoiceFailure.recognition("麦克风会话启动失败，请重试。")
    }
    let graphStartedAt = ContinuousClock.now

    didRecover = false
    let graph = engine ?? AVAudioEngine()
    engine = graph
    try installAndStart(graph, tap: tap, queue: queue)
    Logger(subsystem: "app.openless.ios", category: "audio-capture").info(
      "Session: \(String(describing: activatedAt.duration(to: graphStartedAt)), privacy: .public); graph: \(String(describing: graphStartedAt.duration(to: .now)), privacy: .public)"
    )
  }

  func recover(identity: ObjectIdentifier, tap: CaptureTap, queue: DispatchQueue) throws {
    guard tap.isCurrent, let engine, ObjectIdentifier(engine) == identity, !engine.isRunning else { return }
    guard !didRecover else { throw VoiceFailure.format }
    didRecover = true
    drainInput?()
    disconnectInput(from: engine)
    try installAndStart(engine, tap: tap, queue: queue)
  }

  func stop(rebuild: Bool, drain: Bool = false) {
    guard let engine else { return }
    var error: NSError?
    _ = OLCatchObjCException({ engine.stop() }, &error)
    if drain { drainInput?() }
    disconnectInput(from: engine)
    if rebuild { _ = OLCatchObjCException({ engine.reset() }, &error) }
    if rebuild { self.engine = nil }
  }

  private func disconnectInput(from engine: AVAudioEngine) {
    drainTimer?.cancel()
    drainTimer = nil
    drainInput = nil
    guard let sink else { return }
    self.sink = nil
    var error: NSError?
    _ = OLCatchObjCException({ engine.detach(sink) }, &error)
  }

  private func installAndStart(_ engine: AVAudioEngine, tap: CaptureTap, queue: DispatchQueue) throws {
    guard tap.isCurrent else { throw VoiceFailure.cancelled }
    var underlyingError: Error?
    var exception: NSError?
    let started = OLCatchObjCException({
      let input = engine.inputNode
      let format = input.outputFormat(forBus: 0)
      guard format.sampleRate > 0, format.channelCount > 0, let ring = OLAudioInputRing(format: format) else {
        underlyingError = VoiceFailure.format
        return
      }
      let sink = ring.makeSinkNode()
      engine.attach(sink)
      self.sink = sink
      engine.connect(input, to: sink, format: format)
      let drain = {
        if ring.overflowed {
          tap.onOverflow()
          return
        }
        while let buffer = ring.takeAvailableFrames() {
          tap.receive(buffer)
        }
      }
      self.drainInput = drain
      do {
        guard tap.isCurrent else { throw VoiceFailure.cancelled }
        try engine.start()
        let timer = DispatchSource.makeTimerSource(queue: queue)
        timer.schedule(deadline: .now(), repeating: .milliseconds(5), leeway: .milliseconds(1))
        timer.setEventHandler(handler: drain)
        self.drainTimer = timer
        timer.resume()
      } catch {
        underlyingError = error
      }
    }, &exception)
    if let underlyingError { throw underlyingError }
    guard started else {
      throw VoiceFailure.recognition(exception?.localizedDescription ?? "无法启动麦克风采集，请重试。")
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
