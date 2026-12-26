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
    guard recording == nil else { throw ContractError.invalidTransition }
    recording = Recording(id: id, forwardsToMain: forwardsToMain)
  }

  func append(_ pcm: Data, id: String) -> NativeAudioDisposition {
    lock.lock()
    defer { lock.unlock() }
    guard recording?.id == id else { return .consumed }
    if recording?.forwardsToMain == true { return .forwardToMain }
    guard recording?.overflowed == false else { return .consumed }
    guard pcm.count <= capacity - (recording?.pcm.count ?? 0) else {
      recording?.overflowed = true
      recording?.pcm = Data()
      return .overflow
    }
    // Mutate in place. Copying the Recording value before each append causes
    // Data to copy the entire accumulated utterance for every PCM callback.
    recording?.pcm.append(pcm)
    return .consumed
  }

  func finish(id: String) throws -> Data {
    lock.lock()
    defer { lock.unlock() }
    guard let current = recording, current.id == id else { throw VoiceFailure.cancelled }
    recording = nil
    guard !current.overflowed else { throw VoiceFailure.bufferOverflow }
    return current.pcm
  }

  func cancel(id: String? = nil) {
    lock.lock()
    defer { lock.unlock() }
    guard id == nil || recording?.id == id else { return }
    recording = nil
  }
}
