import Foundation
import OpenLessShared

/// Buffers and drains a single stream off the main actor. The lock protects
/// both pending PCM and the choice of the worker that will consume it.
nonisolated final class LiveSenseVoiceStream: @unchecked Sendable {
  static let defaultBatchThresholdBytes = 8_000
  static let defaultMaxBytes = AudioPCM.bytesPerSecond * SharedContract.maxRecordingSeconds

  nonisolated struct DrainResult: Sendable {
    let usedChunked: Bool
    let remaining: Data
    let worker: Task<Void, Never>?
    let cleanup: Task<Void, Never>?
  }

  let id: String
  let streamUUID: UUID
  let language: String
  let batchThresholdBytes: Int
  let maxTotalBytes: Int
  let maxPendingBytes: Int
  let onPartial: @MainActor @Sendable (String) -> Void

  private let lock = NSLock()
  private var pendingBatch = Data()
  private var totalFedBytes = 0
  private var didStartChunked = false
  private var worker: Task<Void, Never>?
  private var workerToken: UUID?
  private var cleanupTask: Task<Void, Never>?
  private var runtime: (any SenseVoiceRuntimeClient)?
  private var firstError: (any Error)?
  private var finishing = false
  private var cancelled = false

  init(
    id: String,
    streamUUID: UUID,
    language: String,
    batchThresholdBytes: Int = LiveSenseVoiceStream.defaultBatchThresholdBytes,
    maxTotalBytes: Int = LiveSenseVoiceStream.defaultMaxBytes,
    maxPendingBytes: Int = LiveSenseVoiceStream.defaultMaxBytes,
    onPartial: @escaping @MainActor @Sendable (String) -> Void
  ) {
    precondition(batchThresholdBytes > 0)
    precondition(maxTotalBytes > 0)
    precondition(maxPendingBytes > 0)
    self.id = id
    self.streamUUID = streamUUID
    self.language = language
    self.batchThresholdBytes = batchThresholdBytes
    self.maxTotalBytes = maxTotalBytes
    self.maxPendingBytes = min(maxPendingBytes, maxTotalBytes)
    self.onPartial = onPartial
  }

  var isCancelled: Bool {
    lock.lock()
    defer { lock.unlock() }
    return cancelled
  }

  var failure: (any Error)? {
    lock.lock()
    defer { lock.unlock() }
    return firstError
  }

  private var canEmitPartial: Bool {
    lock.lock()
    defer { lock.unlock() }
    return !cancelled && firstError == nil
  }

  @discardableResult
  func cancel() -> (worker: Task<Void, Never>?, cleanup: Task<Void, Never>?) {
    lock.lock()
    cancelled = true
    pendingBatch.removeAll(keepingCapacity: false)
    let activeWorker = worker
    let cleanup: Task<Void, Never>?
    if let runtime, didStartChunked || activeWorker != nil {
      cleanup = scheduleCleanupLocked(runtime: runtime)
    } else {
      cleanup = cleanupTask
    }
    lock.unlock()
    activeWorker?.cancel()
    return (activeWorker, cleanup)
  }

  func append(_ pcm: Data, runtime: any SenseVoiceRuntimeClient) -> NativeAudioDisposition {
    lock.lock()
    guard !cancelled, !finishing, firstError == nil else {
      lock.unlock()
      return .consumed
    }
    self.runtime = runtime
    guard pcm.count <= maxTotalBytes - totalFedBytes,
          pcm.count <= maxPendingBytes - pendingBatch.count
    else {
      firstError = VoiceFailure.bufferOverflow
      pendingBatch.removeAll(keepingCapacity: false)
      let activeWorker = worker
      if didStartChunked || activeWorker != nil {
        _ = scheduleCleanupLocked(runtime: runtime)
      }
      lock.unlock()
      activeWorker?.cancel()
      return .overflow
    }

    pendingBatch.append(pcm)
    totalFedBytes += pcm.count
    // Coalesce incoming PCM while the single decoder is busy, preserving sample order.
    guard worker == nil, pendingBatch.count >= batchThresholdBytes else {
      lock.unlock()
      return .consumed
    }

    let token = UUID()
    workerToken = token
    let task = Task(priority: .userInitiated) { [weak self] in
      guard let self else { return }
      defer { self.clearWorker(token: token) }
      while !Task.isCancelled, let batch = self.nextBatch(expectedToken: token) {
        do {
          let partial = try await runtime.transcribeChunkedStream(
            sessionID: self.streamUUID,
            appendPCM: batch,
            isFinal: false,
            language: self.language
          )
          if !partial.isEmpty, !Task.isCancelled, self.canEmitPartial {
            await MainActor.run {
              if !Task.isCancelled, self.canEmitPartial {
                self.onPartial(partial)
              }
            }
          }
        } catch {
          let shouldCancelRuntime = self.recordWorkerFailure(error)
          if shouldCancelRuntime {
            await runtime.cancelChunkedStream(sessionID: self.streamUUID)
          }
          return
        }
      }
    }
    worker = task
    lock.unlock()
    return .consumed
  }

  private func nextBatch(expectedToken: UUID) -> Data? {
    lock.lock()
    defer { lock.unlock() }
    guard !cancelled, !finishing, firstError == nil, pendingBatch.count >= batchThresholdBytes else {
      if workerToken == expectedToken {
        worker = nil
        workerToken = nil
      }
      return nil
    }
    didStartChunked = true
    let batch = pendingBatch
    pendingBatch = Data()
    return batch
  }

  private func clearWorker(token: UUID) {
    lock.lock()
    if workerToken == token {
      worker = nil
      workerToken = nil
    }
    lock.unlock()
  }

  private func recordWorkerFailure(_ error: any Error) -> Bool {
    lock.lock()
    defer { lock.unlock() }
    if firstError == nil && !cancelled {
      firstError = error
    }
    pendingBatch.removeAll(keepingCapacity: false)
    return didStartChunked
  }

  private func scheduleCleanupLocked(runtime: any SenseVoiceRuntimeClient) -> Task<Void, Never> {
    if let existing = cleanupTask {
      return existing
    }
    let streamUUID = self.streamUUID
    let task = Task(priority: .userInitiated) {
      await runtime.cancelChunkedStream(sessionID: streamUUID)
    }
    cleanupTask = task
    return task
  }

  func drainForFinish() -> DrainResult {
    lock.lock()
    defer { lock.unlock() }
    finishing = true
    let result = DrainResult(
      usedChunked: didStartChunked,
      remaining: pendingBatch,
      worker: worker,
      cleanup: cleanupTask
    )
    pendingBatch = Data()
    return result
  }
}
