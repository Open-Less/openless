import AVFoundation
import Foundation
import OpenLessShared
import os

/// Owns on-demand microphone capture and delivery of 16 kHz mono PCM.
/// All `AVAudioSession` configuration, activation, deactivation, interruption,
/// phone-call arbitration, and media-services reset handling are delegated exclusively
/// to `AudioSessionCoordinator`.
@MainActor
final class OnDemandAudioController {
  /// The 1.8s first-frame watchdog accommodates Bluetooth HFP SCO negotiation on AirPods.
  static let firstFrameWatchdogMilliseconds = 1_800

  var onActiveCaptureInterrupted: ((String) -> Void)?
  var noiseReductionEnabled: Bool = true

  private(set) var isCapturing = false
  private(set) var lastError: String?

  var diagnosticSummary: String {
    "audio(capturing=\(isCapturing), role=\(audioSession.activeRole?.rawValue ?? "idle"), "
      + "error=\(lastError ?? "none"))"
  }

  private let audioControlQueue: DispatchQueue
  private let hardware = CaptureHardware()
  private let permissions: any PermissionPort
  private let audioSession: AudioSessionCoordinator
  private var isStarting = false
  private var isDraining = false
  private var startRevision: UInt64 = 0
  private var revokedStartupError: (revision: UInt64, error: Error)?
  private var activeLease: AudioSessionLease?
  private var acquireTask: Task<AudioSessionLease, Error>?
  private var pendingTeardownTask: Task<Void, Never>?
  private var notificationTokens: [NSObjectProtocol] = []

  // Thread-safe generation lock so real-time audio tap closures never retain `self`
  // and stale tap callbacks drop instantly upon stop/rebuild.
  private let captureGenerationLock = OSAllocatedUnfairLock<UInt64>(initialState: 0)
  private var pcmQueueTask: Task<Void, Never>?
  private var packetContinuation: AsyncStream<AudioPacket>.Continuation?
  private var firstTapSignal: AsyncStream<Bool>.Continuation?
  private var activeTap: CaptureTap?

  private nonisolated static let logger = Logger(subsystem: "app.openless.ios", category: "audio-capture")

  init(permissions: any PermissionPort, audioSession: AudioSessionCoordinator) {
    self.permissions = permissions
    self.audioSession = audioSession
    audioControlQueue = audioSession.audioQueue
    observeAudioEngineNotifications()
  }

  isolated deinit {
    for token in notificationTokens {
      NotificationCenter.default.removeObserver(token)
    }
    pcmQueueTask?.cancel()
    packetContinuation?.finish()
    firstTapSignal?.finish()
    if let lease = activeLease {
      let session = audioSession
      let hardware = self.hardware
      let queue = audioControlQueue
      queue.async {
        hardware.stop(matchingGeneration: nil, rebuild: false)
        Task { await session.release(lease) }
      }
    }
  }

  // MARK: - Microphone Authorization

  /// True strictly when the unified permission coordinator reports explicit `.granted` authorization.
  /// Pending (`.notDetermined`), `.denied`, `.restricted`, and `.unavailable` never pretend granted.
  var isMicrophoneAuthorized: Bool {
    permissions.snapshot.isMicrophoneGranted
  }

  // MARK: - On-Demand Capture

  func startCapture(
    onPCM: @escaping @Sendable (Data) -> Void,
    onLevel: (@Sendable (Float) -> Void)? = nil
  ) async throws {
    guard !isCapturing, !isStarting, !isDraining else {
      throw ContractError.invalidTransition
    }

    isStarting = true
    startRevision &+= 1
    let revision = startRevision
    revokedStartupError = nil
    defer {
      if startRevision == revision {
        isStarting = false
      }
      if revokedStartupError?.revision == revision {
        revokedStartupError = nil
      }
    }

    // Keyboard IPC must never hold the command queue behind a system sheet or touch AVAudioSession
    // while microphone permission is undetermined, denied, or restricted.
    let micStatus = await permissions.queryMicrophoneStatus()
    guard !Task.isCancelled, startRevision == revision else { throw VoiceFailure.cancelled }
    try micStatus.requireMicrophone()

    // Wait for any previous asynchronous overflow/revocation teardown before starting a new session.
    if let pending = pendingTeardownTask {
      await pending.value
    }
    guard isStarting, startRevision == revision, !Task.isCancelled else {
      throw VoiceFailure.cancelled
    }

    // Bounded startup policy: attempt up to 2 times (initial + 1 engine rebuild on transient failure).
    for attempt in 0..<2 {
      do {
        try await startCaptureAttempt(revision: revision, onPCM: onPCM, onLevel: onLevel)
        guard startRevision == revision else { throw VoiceFailure.cancelled }
        if Task.isCancelled {
          await cancelCapture()
          throw VoiceFailure.cancelled
        }
        return
      } catch {
        if let revoked = revokedStartupError, revoked.revision == revision {
          revokedStartupError = nil
          throw revoked.error
        }
        if Task.isCancelled || startRevision != revision || error is CancellationError {
          throw VoiceFailure.cancelled
        }
        if Self.isNonRetryableError(error) || attempt == 1 {
          throw error
        }
        guard startRevision == revision, isStarting else {
          throw VoiceFailure.cancelled
        }
      }
    }
  }

  private func startCaptureAttempt(
    revision: UInt64,
    onPCM: @escaping @Sendable (Data) -> Void,
    onLevel: (@Sendable (Float) -> Void)?
  ) async throws {
    let lease = try await acquireRecordingLease(revision: revision)
    guard startRevision == revision, !Task.isCancelled else {
      await audioSession.release(lease)
      throw VoiceFailure.cancelled
    }
    let generation = captureGenerationLock.withLock { value -> UInt64 in
      value &+= 1
      return value
    }

    do {
      activeLease = lease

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
            self.enqueueAbortCapture(rebuild: true)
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
      try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
        queue.async {
          continuation.resume(with: Result {
            try hardware.start(generation: generation, tap: tap, queue: queue)
          })
        }
      }

      guard tap.isCurrent,
            startRevision == revision,
            activeLease == lease,
            !Task.isCancelled
      else {
        throw VoiceFailure.cancelled
      }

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

      guard tap.isCurrent,
            startRevision == revision,
            activeLease == lease,
            !Task.isCancelled
      else {
        throw VoiceFailure.cancelled
      }

      guard receivedTap else {
        throw VoiceFailure.recognition("麦克风未返回音频，已释放录音通道，请重试。")
      }

      Self.logger.info(
        "Hardware start to first PCM: \(String(describing: startTime.duration(to: .now)), privacy: .public)"
      )
      isCapturing = true
      lastError = nil
    } catch {
      if startRevision == revision, activeTap?.generation == generation {
        lastError = error.localizedDescription
      }
      await rollbackFailedAttempt(revision: revision, generation: generation, lease: lease)
      throw error
    }
  }

  private func acquireRecordingLease(revision: UInt64) async throws -> AudioSessionLease {
    let task = Task { [weak self, audioSession] in
      try await audioSession.acquire(.recording) { [weak self] reason in
        await self?.handleSessionRevoked(revision: revision, reason: reason)
      }
    }
    acquireTask = task
    defer {
      if acquireTask == task {
        acquireTask = nil
      }
    }
    do {
      return try await withTaskCancellationHandler {
        try await task.value
      } onCancel: {
        task.cancel()
      }
    } catch is CancellationError {
      throw VoiceFailure.cancelled
    } catch let error as AudioSessionCoordinatorError {
      if startRevision == revision {
        lastError = error.localizedDescription
      }
      if error == .closed { throw VoiceFailure.cancelled }
      throw error
    }
  }

  private func rollbackFailedAttempt(
    revision: UInt64,
    generation: UInt64,
    lease: AudioSessionLease
  ) async {
    if startRevision == revision {
      isCapturing = false
      if activeLease == lease {
        activeLease = nil
      }
      if activeTap?.generation == generation {
        invalidateTap()
        discardPCM()
      }
    }
    // Publish rollback before the first suspension. An immediate cancel or
    // replacement must wait until this attempt releases its recording lease.
    await enqueueTeardown(generation: generation, rebuild: true, lease: lease).value
  }

  /// Stops capture hardware and drains buffered PCM before releasing `AVAudioSession`.
  func stopCapture() async {
    guard !isDraining else { return }
    guard isCapturing else {
      await cancelCapture()
      return
    }
    isStarting = false
    startRevision &+= 1
    isCapturing = false
    isDraining = true
    defer { isDraining = false }

    let lease = activeLease
    activeLease = nil
    let generation = activeTap?.generation

    // Keep the tap current until the engine stops and flushes the final buffered samples.
    await stopEngineOffMain(matchingGeneration: generation, rebuild: false, drain: true)
    invalidateTap()

    // Finish packet stream so software PCMWorker finishes converting concurrently with deactivation.
    packetContinuation?.finish()
    packetContinuation = nil

    if let lease {
      await audioSession.release(lease)
    }

    await pcmQueueTask?.value
    pcmQueueTask = nil
  }

  func cancelCapture() async {
    let task = enqueueAbortCapture(rebuild: false)
    await task.value
  }

  @discardableResult
  private func enqueueAbortCapture(rebuild: Bool) -> Task<Void, Never> {
    isStarting = false
    startRevision &+= 1
    isCapturing = false

    let inFlightAcquire = acquireTask
    acquireTask = nil
    inFlightAcquire?.cancel()

    let lease = activeLease
    activeLease = nil
    let generation = activeTap?.generation
    invalidateTap()
    discardPCM()

    return enqueueTeardown(
      generation: generation, rebuild: rebuild, lease: lease, inFlightAcquire: inFlightAcquire
    )
  }

  private func enqueueTeardown(
    generation: UInt64?,
    rebuild: Bool,
    lease: AudioSessionLease?,
    inFlightAcquire: Task<AudioSessionLease, Error>? = nil
  ) -> Task<Void, Never> {
    let previousTeardown = pendingTeardownTask
    let teardown = Task { @MainActor [weak self, audioSession] in
      await previousTeardown?.value
      let lateLease: AudioSessionLease?
      if let inFlightAcquire {
        lateLease = try? await inFlightAcquire.value
      } else {
        lateLease = nil
      }
      if let self {
        await self.stopEngineOffMain(matchingGeneration: generation, rebuild: rebuild, drain: false)
      }
      if let lease {
        await audioSession.release(lease)
      }
      if let lateLease, lateLease != lease {
        await audioSession.release(lateLease)
      }
    }
    pendingTeardownTask = teardown
    return teardown
  }

  private func discardPCM() {
    pcmQueueTask?.cancel()
    packetContinuation?.finish()
    packetContinuation = nil
    pcmQueueTask = nil
  }

  private func invalidateTap() {
    captureGenerationLock.withLock { $0 &+= 1 }
    firstTapSignal?.finish()
    firstTapSignal = nil
    activeTap = nil
  }

  private func stopEngineOffMain(
    matchingGeneration: UInt64?,
    rebuild: Bool,
    drain: Bool
  ) async {
    let hardware = self.hardware
    await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
      audioControlQueue.async {
        hardware.stop(matchingGeneration: matchingGeneration, rebuild: rebuild, drain: drain)
        continuation.resume()
      }
    }
  }

  private static func isNonRetryableError(_ error: Error) -> Bool {
    if error is CancellationError { return true }
    if let error = error as? AudioSessionCoordinatorError { return error != .activationFailed }
    if let failure = error as? VoiceFailure, case .cancelled = failure { return true }
    return false
  }

  // MARK: - Audio Session Revocation & Engine Configuration Recovery

  private func handleSessionRevoked(
    revision: UInt64,
    reason: AudioSessionRevocationReason
  ) async {
    guard startRevision == revision else { return }
    let wasCapturing = isCapturing
    let wasStarting = isStarting
    isStarting = false
    startRevision &+= 1
    isCapturing = false
    activeLease = nil
    let generation = activeTap?.generation
    invalidateTap()

    let message: String?
    switch reason {
    case .interrupted:
      message = "录音被系统音频打断。"
    case .mediaServicesReset:
      message = "系统音频服务已重置，请重新开始录音。"
    case .closed:
      message = VoiceFailure.cancelled.localizedDescription
    case .preempted, .routeUnavailable:
      message = nil
    }
    if wasStarting, !wasCapturing, let message {
      lastError = message
      revokedStartupError = (revision: revision, error: VoiceFailure.recognition(message))
    }

    discardPCM()

    let rebuild = (reason == .mediaServicesReset)
    await stopEngineOffMain(matchingGeneration: generation, rebuild: rebuild, drain: false)

    if wasCapturing, let message {
      onActiveCaptureInterrupted?(message)
    }
  }

  func handleMediaServicesReset() {
    let hardware = self.hardware
    audioControlQueue.async {
      hardware.stop(matchingGeneration: nil, rebuild: true, drain: false)
    }
  }

  private func observeAudioEngineNotifications() {
    let center = NotificationCenter.default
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
      enqueueAbortCapture(rebuild: true)
      onActiveCaptureInterrupted?("音频设备配置已变更，请重试。")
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

/// Pure `AVAudioEngine` graph management executed strictly on `OnDemandAudioController`'s
/// serial control queue. Never touches `AVAudioSession` directly.
private nonisolated final class CaptureHardware: @unchecked Sendable {
  private var engine: AVAudioEngine?
  private var sink: AVAudioSinkNode?
  private var drainTimer: DispatchSourceTimer?
  private var drainInput: (() -> Void)?
  private var activeGeneration: UInt64 = 0
  private var didRecover = false

  func start(generation: UInt64, tap: CaptureTap, queue: DispatchQueue) throws {
    guard tap.isCurrent else { throw VoiceFailure.cancelled }
    let graphStartedAt = ContinuousClock.now
    didRecover = false
    activeGeneration = generation
    let graph = engine ?? AVAudioEngine()
    engine = graph
    try installAndStart(graph, tap: tap, queue: queue)
    Logger(subsystem: "app.openless.ios", category: "audio-capture").info(
      "Graph start: \(String(describing: graphStartedAt.duration(to: .now)), privacy: .public)"
    )
  }

  func recover(identity: ObjectIdentifier, tap: CaptureTap, queue: DispatchQueue) throws {
    guard tap.isCurrent,
          activeGeneration == tap.generation,
          let engine,
          ObjectIdentifier(engine) == identity,
          !engine.isRunning
    else { return }
    guard !didRecover else { throw VoiceFailure.format }
    didRecover = true
    drainInput?()
    disconnectInput(from: engine)
    try installAndStart(engine, tap: tap, queue: queue)
  }

  func stop(matchingGeneration: UInt64?, rebuild: Bool, drain: Bool = false) {
    if let matchingGeneration, activeGeneration != matchingGeneration {
      return
    }
    activeGeneration = 0
    guard let engine else { return }
    var error: NSError?
    _ = OLCatchObjCException({ engine.stop() }, &error)
    if drain { drainInput?() }
    disconnectInput(from: engine)
    if rebuild {
      _ = OLCatchObjCException({ engine.reset() }, &error)
      self.engine = nil
    }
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
        let failure = error as NSError
        Logger(subsystem: "app.openless.ios", category: "audio-capture").error(
          "Engine start failed: \(failure.domain, privacy: .public) code=\(failure.code)"
        )
        underlyingError = (error as? VoiceFailure) ?? VoiceFailure.recognition("无法启动麦克风采集，请重试。")
      }
    }, &exception)
    if let underlyingError { throw underlyingError }
    guard started else {
      throw VoiceFailure.recognition(exception?.localizedDescription ?? "无法启动麦克风采集，请重试。")
    }
  }
}
