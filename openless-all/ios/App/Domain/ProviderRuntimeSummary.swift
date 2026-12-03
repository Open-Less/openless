import Foundation

/// Temporary value-only companion to the shared capability snapshot. It contains no
/// endpoint, API key or prompt and is replaced by Track A's enriched capability DTO.
nonisolated struct ProviderRuntimeSummary: Codable, Sendable {
  static let mailboxKey = "voice.provider.runtime.v1"
  nonisolated struct Provider: Codable, Sendable {
    let channelID: String
    let providerType: String
    let model: String
  }
  let revision: UUID
  let activeASR: Provider?
  let activeLLM: Provider?
  let activeOmni: Provider?
  let usesOmni: Bool
  let requiresHostProcessing: Bool
}
