import AVFoundation
import CallKit
import Foundation
import OpenLessShared
import UIKit
import os

/// PiP playback and capture share a stable session category/mode. Stopping input I/O
/// releases capture before conversion drains; it never pauses the PiP playback owner.
/// Startup succeeds only after real converted PCM arrives, with one bounded engine rebuild.
@MainActor
final class OnDemandAudioController {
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
  private var silentPlayer: AVAudioPlayer?
  private let callObserver = CXCallObserver()
  private var keepStandbyArmed = false
  private var isStarting = false
  private var isDraining = false
  private var startRevision: UInt64 = 0
  private nonisolated(unsafe) var notificationTokens: [NSObjectProtocol] = []

  // Thread-safe generation counter so stale audio tap callbacks never race after stop/rebuild
  // and real-time audio threads never capture `self` strongly or weakly.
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
      case .granted: return true
      case .denied: return false
      case .undetermined:
        return await AVAudioApplication.requestRecordPermission()
      @unknown default: return false
      }
    } else {
      let session = AVAudioSession.sharedInstance()
      switch session.recordPermission {
      case .granted: return true
      case .denied: return false
      case .undetermined:
        return await withCheckedContinuation { continuation in
          session.requestRecordPermission { granted in
            continuation.resume(returning: granted)
          }
        }
      @unknown default: return false
      }
    }
  }

  // MARK: - Standby Keep-Alive (Mic 100% Released)

  func setStandbyKeepAliveArmed(_ armed: Bool) {
    keepStandbyArmed = armed
    if armed {
      if !isCapturing, !isStarting, !isDraining {
        enterStandbyPlaybackSession()
      }
    } else if !isCapturing, !isStarting, !isDraining {
      stopStandbyPlaybackSession(deactivateAudioSession: true)
    }
  }

  private func enterStandbyPlaybackSession() {
    guard keepStandbyArmed, !isCapturing else { return }
    let session = AVAudioSession.sharedInstance()
    do {
      try configureCompatibleSession(session)
      try session.setActive(true)
      startSilentLoopIfNeeded()
      isStandbyKeepAliveRunning = true
      lastError = nil
    } catch {
      lastError = error.localizedDescription
      isStandbyKeepAliveRunning = false
    }
  }

  private func stopStandbyPlaybackSession(deactivateAudioSession: Bool) {
    silentPlayer?.stop()
    isStandbyKeepAliveRunning = false
    if deactivateAudioSession {
      try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }
  }

  private func startSilentLoopIfNeeded() {
    if silentPlayer == nil {
      let wavData = Self.makeSilentWAVData(durationSeconds: 1, sampleRate: 8_000)
      if let player = try? AVAudioPlayer(data: wavData, fileTypeHint: AVFileType.wav.rawValue) {
        player.numberOfLoops = -1
        player.volume = 0.0
        player.prepareToPlay()
        silentPlayer = player
      }
    }
    if silentPlayer?.isPlaying != true {
      silentPlayer?.play()
    }
  }

  // MARK: - On-Demand Recording Capture

  func startCapture(
    onPCM: @escaping @Sendable (Data) -> Void
  ) async throws {
    guard !isCapturing, !isStarting, !isDraining else { throw ContractError.invalidTransition }

    if isPhoneCallActive() {
      throw VoiceFailure.recognition("当前正在通话中，请挂断后再录音。")
    }

    isStarting = true
    startRevision &+= 1
    let revision = startRevision
    defer { if startRevision == revision { isStarting = false } }

    guard await Self.requestMicrophonePermissionIfNeeded() else {
      throw VoiceFailure.permission
    }
    guard isStarting, startRevision == revision, !Task.isCancelled, !isInterrupted, !isPhoneCallActive() else {
      throw VoiceFailure.cancelled
    }
    try await PCMStartupRecovery.run(operation: {
      try await self.startCaptureAttempt(onPCM: onPCM)
      guard self.startRevision == revision, !Task.isCancelled else { throw VoiceFailure.cancelled }
    }, cleanup: {
      // Never stop a newer recording after an old permission/watchdog wait resumes.
      if self.startRevision == revision { await self.cleanupFailedStart() }
    }, rebuild: {
      guard self.startRevision == revision, self.isStarting else { throw VoiceFailure.cancelled }
      self.rebuildEngine()
    })
  }

  private func configureCompatibleSession(_ session: AVAudioSession) throws {
    let options: AVAudioSession.CategoryOptions = [.mixWithOthers, .defaultToSpeaker, .allowBluetoothA2DP]
    if session.category != .playAndRecord || session.mode != .default || session.categoryOptions != options {
      try session.setCategory(.playAndRecord, mode: .default, options: options)
    }
  }

  private func startCaptureAttempt(onPCM: @escaping @Sendable (Data) -> Void) async throws {
    let session = AVAudioSession.sharedInstance()
    do {
      try configureCompatibleSession(session)
      try? session.setAllowHapticsAndSystemSoundsDuringRecording(true)
      try session.setActive(true)
    } catch {
      lastError = error.localizedDescription
      restorePostCaptureSession()
      throw VoiceFailure.recognition("麦克风会话启动失败，请重试。")
    }

    // The outer startup policy rebuilds once for an invalid format or missing PCM.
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
    let firstFrames = AsyncStream<Bool>(bufferingPolicy: .bufferingNewest(1)) {
      firstFrameContinuation = $0
    }
    let firstFrameSignal = firstFrameContinuation

    pcmQueueTask = Task.detached(priority: .userInitiated) {
      for await packet in stream {
        if Task.isCancelled { break }
        if let pcm = try? await worker.convert(packet), !pcm.isEmpty {
          onPCM(pcm)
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

    if inputTapInstalled { inputNode.removeTap(onBus: 0); inputTapInstalled = false }
    let activeGen = captureGenerationLock.withLock { value -> UInt64 in
      value &+= 1
      return value
    }
    let genLock = captureGenerationLock
    let continuation = continuationRef

    var tapError: NSError?
    let tapInstalled = OLCatchObjCException({
      inputNode.installTap(onBus: 0, bufferSize: 4096, format: nil) { buffer, _ in
        let matches = genLock.withLock { $0 == activeGen }
        guard matches else { return }
        if let packet = try? AudioPacket(copying: buffer) {
          continuation?.yield(packet)
        }
      }
    }, &tapError)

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
        try self.engine.start()
      } catch {
        startSwiftError = error
      }
    }, &startObjCError)

    if !started || startSwiftError != nil {
      await cleanupFailedStart()
      let detail = startObjCError?.localizedDescription ?? startSwiftError?.localizedDescription ?? "unknown"
      lastError = detail
      throw VoiceFailure.recognition("无法启动麦克风采集，请重试。")
    }

    isCapturing = true
    isInterrupted = false
    lastError = nil
    defer { firstFrameSignal?.finish() }
    let receivedPCM = await withTaskGroup(of: Bool.self) { group in
      group.addTask {
        for await frame in firstFrames { return frame }
        return false
      }
      group.addTask {
        do { try await Task.sleep(for: .milliseconds(1200)) } catch { return false }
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

  /// Stops capture, drains trailing resampled PCM, and IMMEDIATELY releases the microphone
  /// while preserving the compatible PiP playback session, or deactivating when unarmed.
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
    captureGenerationLock.withLock { $0 &+= 1 }
    if inputTapInstalled { engine.inputNode.removeTap(onBus: 0); inputTapInstalled = false }
    engine.stop()
    // Drop the input node/engine before waiting for the resampler or Core.
    engine = AVAudioEngine()
    restorePostCaptureSession()

    packetContinuation?.finish()
    packetContinuation = nil
    await pcmQueueTask?.value
    pcmQueueTask = nil
    pcmWorker = nil

    restorePostCaptureSession()
  }

  func cancelCapture() async {
    isStarting = false
    startRevision &+= 1
    isCapturing = false
    captureGenerationLock.withLock { $0 &+= 1 }
    if inputTapInstalled { engine.inputNode.removeTap(onBus: 0); inputTapInstalled = false }
    engine.stop()
    engine = AVAudioEngine()

    pcmQueueTask?.cancel()
    packetContinuation?.finish()
    packetContinuation = nil
    pcmQueueTask = nil
    pcmWorker = nil

    restorePostCaptureSession()
  }

  // MARK: - Internal Helpers

  private func cleanupFailedStart() async {
    isCapturing = false
    captureGenerationLock.withLock { $0 &+= 1 }
    if inputTapInstalled { engine.inputNode.removeTap(onBus: 0); inputTapInstalled = false }
    engine.stop()
    engine = AVAudioEngine()
    pcmQueueTask?.cancel()
    packetContinuation?.finish()
    packetContinuation = nil
    pcmQueueTask = nil
    pcmWorker = nil
    restorePostCaptureSession()
  }

  private func restorePostCaptureSession() {
    guard !isInterrupted else { return }
    if keepStandbyArmed {
      enterStandbyPlaybackSession()
    } else {
      stopStandbyPlaybackSession(deactivateAudioSession: true)
    }
  }

  private func rebuildEngine() {
    captureGenerationLock.withLock { $0 &+= 1 }
    if inputTapInstalled { engine.inputNode.removeTap(onBus: 0); inputTapInstalled = false }
    engine.stop()
    engine = AVAudioEngine()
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
      silentPlayer?.pause()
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
      if keepStandbyArmed, !isCapturing {
        enterStandbyPlaybackSession()
      }
    @unknown default:
      break
    }
  }

  private func handleMediaServicesReset() async {
    let wasCapturing = isCapturing
    await cancelCapture()
    isInterrupted = false
    rebuildEngine()
    silentPlayer = nil
    if keepStandbyArmed {
      enterStandbyPlaybackSession()
    }
    onMediaServicesReset?()
    if wasCapturing {
      onActiveCaptureInterrupted?("系统音频服务已重置，请重新开始录音。")
    }
  }

  /// Generates a valid 16-bit mono PCM WAV filled with zeros in memory (no bundled asset needed).
  private static func makeSilentWAVData(durationSeconds: Int, sampleRate: Int) -> Data {
    let numChannels: UInt16 = 1
    let bitsPerSample: UInt16 = 16
    let bytesPerSample = Int(bitsPerSample / 8)
    let dataSize = durationSeconds * sampleRate * Int(numChannels) * bytesPerSample
    let byteRate = UInt32(sampleRate * Int(numChannels) * bytesPerSample)
    let blockAlign = UInt16(Int(numChannels) * bytesPerSample)
    let chunkSize = UInt32(36 + dataSize)

    var wav = Data(capacity: 44 + dataSize)
    wav.append(contentsOf: "RIFF".utf8)
    wav.append(contentsOf: withUnsafeBytes(of: chunkSize.littleEndian, Array.init))
    wav.append(contentsOf: "WAVE".utf8)
    wav.append(contentsOf: "fmt ".utf8)
    wav.append(contentsOf: withUnsafeBytes(of: UInt32(16).littleEndian, Array.init))
    wav.append(contentsOf: withUnsafeBytes(of: UInt16(1).littleEndian, Array.init)) // PCM
    wav.append(contentsOf: withUnsafeBytes(of: numChannels.littleEndian, Array.init))
    wav.append(contentsOf: withUnsafeBytes(of: UInt32(sampleRate).littleEndian, Array.init))
    wav.append(contentsOf: withUnsafeBytes(of: byteRate.littleEndian, Array.init))
    wav.append(contentsOf: withUnsafeBytes(of: blockAlign.littleEndian, Array.init))
    wav.append(contentsOf: withUnsafeBytes(of: bitsPerSample.littleEndian, Array.init))
    wav.append(contentsOf: "data".utf8)
    wav.append(contentsOf: withUnsafeBytes(of: UInt32(dataSize).littleEndian, Array.init))
    wav.append(Data(count: dataSize))
    return wav
  }
}
