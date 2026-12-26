import Foundation

public enum LocalSpeechError: Error, LocalizedError, Equatable, Sendable {
  case modelMissing
  case initializationFailed
  case invalidAudio
  case cancelled
  case resultTooLarge
  case runtimeUnavailable

  public var errorDescription: String? {
    switch self {
    case .modelMissing:
      return "SenseVoice model files (model.int8.onnx / tokens.txt) were not found."
    case .initializationFailed:
      return "Failed to initialize SenseVoice ONNX recognizer."
    case .invalidAudio:
      return "PCM audio format is invalid or exceeds maximum recording duration."
    case .cancelled:
      return "Speech recognition was cancelled."
    case .resultTooLarge:
      return "Transcript exceeded maximum safe length."
    case .runtimeUnavailable:
      return "SherpaOnnxC native runtime is unavailable on this platform."
    }
  }
}

/// Thread-safe cooperative cancellation token visible immediately inside the native decode queue.
public final class LocalSpeechCancellation: @unchecked Sendable {
  private let lock = NSLock()
  private var cancelled = false
  private var nextHandlerID: UInt64 = 0
  private var handlers: [UInt64: @Sendable () -> Void] = [:]

  public init() {}

  public func cancel() {
    lock.lock()
    if cancelled {
      lock.unlock()
      return
    }
    cancelled = true
    let callbacks = Array(handlers.values)
    handlers.removeAll(keepingCapacity: false)
    lock.unlock()
    for callback in callbacks {
      callback()
    }
  }

  public var isCancelled: Bool {
    isExplicitlyCancelled || Task.isCancelled
  }

  var isExplicitlyCancelled: Bool {
    lock.lock()
    let flag = cancelled
    lock.unlock()
    return flag
  }

  public func check() throws {
    if isCancelled {
      throw LocalSpeechError.cancelled
    }
  }

  func addCancelHandler(_ handler: @escaping @Sendable () -> Void) -> UInt64? {
    lock.lock()
    if cancelled {
      lock.unlock()
      handler()
      return nil
    }
    nextHandlerID &+= 1
    let id = nextHandlerID
    handlers[id] = handler
    lock.unlock()
    return id
  }

  func removeCancelHandler(_ id: UInt64) {
    lock.lock()
    handlers.removeValue(forKey: id)
    lock.unlock()
  }
}
