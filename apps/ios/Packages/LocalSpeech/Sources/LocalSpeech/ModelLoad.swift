import Foundation

/// Exactly one actor installs or discards the native handle. Waiters only
/// observe its outcome, even if they subscribe after installation.
final class ModelLoad: @unchecked Sendable {
  enum Outcome: Sendable {
    case completed(Result<Void, Error>)
    case timedOut
    case cancelled
  }

  let id = UUID()
  let generation: UInt64
  let cancellation = LocalSpeechCancellation()

  private let lock = NSLock()
  private var terminal: Outcome?
  private var nextWaiterID: UInt64 = 0
  private var waiters: [UInt64: CheckedContinuation<Outcome, Never>] = [:]

  init(generation: UInt64) {
    self.generation = generation
  }

  func cancel() {
    cancellation.cancel()
    resolve(.cancelled)
  }

  func complete(_ result: Result<Void, Error>) {
    resolve(.completed(result))
  }

  private func resolve(_ outcome: Outcome) {
    lock.lock()
    guard terminal == nil else {
      lock.unlock()
      return
    }
    terminal = outcome
    let pending = waiters.values
    waiters = [:]
    lock.unlock()
    for continuation in pending {
      continuation.resume(returning: outcome)
    }
  }

  /// Waits for completion, an optional bounded timeout, caller task cancellation, or an external
  /// `LocalSpeechCancellation`. Timing out or cancelling a waiter never cancels the shared work.
  func wait(
    timeout: Duration?,
    cancellation externalCancellation: LocalSpeechCancellation? = nil
  ) async -> Outcome {
    if Task.isCancelled || cancellation.isExplicitlyCancelled || (externalCancellation?.isCancelled == true) {
      return .cancelled
    }

    let waiterID: UInt64 = {
      lock.lock()
      nextWaiterID &+= 1
      let id = nextWaiterID
      lock.unlock()
      return id
    }()

    let cancelHandlerID = externalCancellation?.addCancelHandler { [weak self] in
      self?.resolveWaiter(id: waiterID, with: .cancelled)
    }
    defer {
      if let cancelHandlerID {
        externalCancellation?.removeCancelHandler(cancelHandlerID)
      }
    }

    return await withTaskCancellationHandler {
      var timeoutTask: Task<Void, Never>?
      defer { timeoutTask?.cancel() }
      return await withCheckedContinuation { continuation in
        lock.lock()
        if cancellation.isExplicitlyCancelled || Task.isCancelled || (externalCancellation?.isCancelled == true) {
          lock.unlock()
          continuation.resume(returning: .cancelled)
          return
        }
        if let terminal {
          lock.unlock()
          continuation.resume(returning: terminal)
          return
        }
        waiters[waiterID] = continuation
        lock.unlock()

        if let timeout {
          timeoutTask = Task { [weak self] in
            do {
              try await Task.sleep(for: timeout)
            } catch {
              return
            }
            self?.resolveWaiter(id: waiterID, with: .timedOut)
          }
        }
      }
    } onCancel: {
      self.resolveWaiter(id: waiterID, with: .cancelled)
    }
  }

  private func resolveWaiter(id: UInt64, with outcome: Outcome) {
    lock.lock()
    let continuation = waiters.removeValue(forKey: id)
    lock.unlock()
    continuation?.resume(returning: outcome)
  }
}
