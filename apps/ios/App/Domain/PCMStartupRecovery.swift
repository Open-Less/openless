import Foundation

/// Bounded single-retry startup policy around audio format validation,
/// AVAudioEngine start, and first-PCM watchdog arrival.
/// Cleanup is guaranteed on every failure path including Task cancellation.
@MainActor
enum PCMStartupRecovery {
  static func run(
    operation: @MainActor () async throws -> Void,
    cleanup: @MainActor () async -> Void,
    rebuild: @MainActor () throws -> Void
  ) async throws {
    for attempt in 0..<2 {
      do {
        try await operation()
        return
      } catch {
        await cleanup()
        try Task.checkCancellation()
        if attempt == 1 { throw error }
        try rebuild()
      }
    }
  }
}
