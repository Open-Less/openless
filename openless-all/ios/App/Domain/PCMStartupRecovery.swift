import Foundation

/// The hardware adapter uses this bounded policy around format/engine/first-PCM startup.
/// Cleanup runs on every failure, including the final failure and Task cancellation.
@MainActor enum PCMStartupRecovery {
  static func run(operation: @MainActor () async throws -> Void,
    cleanup: @MainActor () async -> Void, rebuild: @MainActor () throws -> Void) async throws {
    for attempt in 0..<2 {
      do { try await operation(); return }
      catch {
        await cleanup()
        try Task.checkCancellation()
        if attempt == 1 { throw error }
        try rebuild()
      }
    }
  }
}
