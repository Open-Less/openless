import Foundation

/// Value-only provider runtime snapshot safe to cross into the App Group mailbox.
/// Never stores API keys, custom endpoints, or runtime prompts.
nonisolated struct ProviderRuntimeSummary: Codable, Equatable, Sendable {
  static let mailboxKey = "voice.provider.runtime.v1"

  nonisolated struct Provider: Codable, Equatable, Sendable {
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
