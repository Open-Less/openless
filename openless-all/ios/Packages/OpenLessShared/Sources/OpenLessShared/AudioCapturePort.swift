import Foundation

public struct AudioCaptureChunk: Equatable, Sendable {
  public let pcm16kMono: Data
  public let rmsLevel: Float
  public let elapsedMs: UInt64

  public init(pcm16kMono: Data, rmsLevel: Float, elapsedMs: UInt64) {
    self.pcm16kMono = pcm16kMono
    self.rmsLevel = rmsLevel
    self.elapsedMs = elapsedMs
  }
}

public enum AudioCaptureRoute: String, Codable, Sendable {
  case webView, pipHost
}

/// Adapters deliver signed 16-bit little-endian PCM. UI-bound adapters and
/// callbacks share the main actor, including failure and drain delivery.
@MainActor
public protocol AudioCapturePort: Sendable {
  var isAvailable: Bool { get }

  func start(
    sessionID: UUID,
    onPCM: @escaping @MainActor @Sendable (AudioCaptureChunk) -> Void,
    onLevel: @escaping @MainActor @Sendable (Float) -> Void,
    onElapsed: @escaping @MainActor @Sendable (UInt64) -> Void,
    onFailure: @escaping @MainActor @Sendable (any Error) -> Void
  ) async throws

  /// Completes after all pending capture callbacks have been delivered.
  func stopAndDrain() async
  func cancel() async
}
