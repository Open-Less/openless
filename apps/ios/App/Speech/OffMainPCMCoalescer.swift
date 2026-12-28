import Foundation
import OpenLessShared

/// Batches PCM callbacks for Apple Speech. Only sessions admitted by the
/// dispatcher can own a buffer. The lock covers the buffer and scheduling bit
/// together so a concurrent append cannot lose the last wakeup.
nonisolated final class OffMainPCMCoalescer: @unchecked Sendable {
  private nonisolated final class Buffer {
    var pcm = Data()
    var totalBytes = 0
    var overflowed = false
  }

  private let lock = NSLock()
  private let thresholdBytes: Int
  private let maxTotalBytes: Int
  private var buffers: [UUID: Buffer] = [:]
  private var flushScheduled = false

  init(thresholdBytes: Int, maxTotalBytes: Int) {
    precondition(thresholdBytes > 0 && maxTotalBytes > 0)
    self.thresholdBytes = thresholdBytes
    self.maxTotalBytes = maxTotalBytes
  }

  func begin(_ id: UUID) {
    lock.withLock { buffers[id] = Buffer() }
  }

  func append(sessionID: String, pcm: Data) -> Bool {
    guard !pcm.isEmpty, let id = UUID(uuidString: sessionID) else { return false }
    return lock.withLock {
      guard let buffer = buffers[id], !buffer.overflowed else { return false }
      guard pcm.count <= maxTotalBytes - buffer.totalBytes else {
        buffer.overflowed = true
        buffer.pcm = Data()
        return false
      }
      buffer.pcm.append(pcm)
      buffer.totalBytes += pcm.count
      guard !flushScheduled, buffer.pcm.count >= thresholdBytes else { return false }
      flushScheduled = true
      return true
    }
  }

  func takeReady(excluding skipped: Set<UUID>) -> (UUID, Data)? {
    lock.withLock {
      for (id, buffer) in buffers where !skipped.contains(id) && buffer.pcm.count >= thresholdBytes {
        let pcm = buffer.pcm
        buffer.pcm = Data()
        return (id, pcm)
      }
      flushScheduled = false
      return nil
    }
  }

  func drain(_ id: UUID) throws -> Data? {
    try lock.withLock {
      guard let buffer = buffers.removeValue(forKey: id) else { throw VoiceFailure.cancelled }
      guard !buffer.overflowed else { throw VoiceFailure.bufferOverflow }
      return buffer.pcm.isEmpty ? nil : buffer.pcm
    }
  }

  func discard(_ id: UUID) {
    _ = lock.withLock { buffers.removeValue(forKey: id) }
  }
}
