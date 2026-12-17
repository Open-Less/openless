import Foundation

/// Outbound port for capturing standardized 16 kHz / 16-bit signed little-endian Mono PCM.
/// Implementations include Keyboard's WebView capture adapter, Host App's `AVAudioEngine`
/// on-demand capture, and deterministic unit-test mocks.
public protocol AudioCapturePort: Sendable {
  var isAvailable: Bool { get async }

  func start(
    sessionID: UUID,
    onPCM: @escaping @Sendable (Data) -> Void,
    onLevel: @escaping @Sendable (Float) -> Void,
    onElapsed: @escaping @Sendable (TimeInterval) -> Void,
    onFailure: @escaping @Sendable (String) -> Void
  ) async throws

  /// Stops capture, drains any trailing PCM chunks, and returns the staged audio file URL if produced.
  func stopAndDrain() async -> URL?

  /// Aborts capture immediately and discards any uncommitted buffers.
  func cancel() async

  /// Cancels a specific capture without interrupting a replacement session.
  func cancel(sessionID: UUID) async
}

public extension AudioCapturePort {
  func cancel(sessionID: UUID) async {
    await cancel()
  }
}
