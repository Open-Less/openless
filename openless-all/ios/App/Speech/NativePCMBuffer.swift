import Foundation
import OpenLessShared

nonisolated enum NativeAudioDisposition: Sendable, Equatable {
  case consumed
  case forwardToMain
  case overflow
}

/// Thread-safe bounded accumulator for 16 kHz Int16 Mono PCM fed from native audio or FFI callbacks.
/// Enforces a hard byte ceiling (`maxRecordingSeconds * 32_000`) so runaway sessions can never OOM.
nonisolated final class NativePCMBuffer: @unchecked Sendable {
  enum Failure: Error, Equatable, Sendable {
    case activeSession
    case inactiveSession
    case capacityExceeded
  }

  private struct Recording {
    let id: String
    let forwardsToMain: Bool
    var pcm = Data()
    var overflowed = false
  }

  private let lock = NSLock()
  private let capacity: Int
  private var recording: Recording?

  init(capacity: Int = AudioPCM.bytesPerSecond * SharedContract.maxRecordingSeconds) {
    precondition(capacity > 0)
    self.capacity = capacity
  }

  func begin(id: String, forwardsToMain: Bool = false) throws {
    lock.lock()
    defer { lock.unlock() }
    guard recording == nil else { throw Failure.activeSession }
    recording = Recording(id: id, forwardsToMain: forwardsToMain)
  }

  func append(_ pcm: Data, id: String) -> NativeAudioDisposition {
    lock.lock()
    defer { lock.unlock() }
    guard var active = recording, active.id == id else { return .consumed }
    if active.forwardsToMain { return .forwardToMain }
    guard !active.overflowed else { return .consumed }
    guard pcm.count <= capacity - active.pcm.count else {
      active.overflowed = true
      active.pcm.removeAll(keepingCapacity: false)
      recording = active
      return .overflow
    }
    active.pcm.append(pcm)
    recording = active
    return .consumed
  }

  func finish(id: String) throws -> Data {
    lock.lock()
    defer { lock.unlock() }
    guard let current = recording, current.id == id else { throw Failure.inactiveSession }
    recording = nil
    guard !current.overflowed else { throw Failure.capacityExceeded }
    return current.pcm
  }

  func cancel(id: String? = nil) {
    lock.lock()
    defer { lock.unlock() }
    guard id == nil || recording?.id == id else { return }
    recording = nil
  }
}
