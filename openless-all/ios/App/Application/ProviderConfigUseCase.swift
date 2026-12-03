import Combine
import Foundation
import OpenLessShared

@MainActor final class ProviderConfigUseCase: ObservableObject {
  enum Kind: String { case asr, llm, omni }
  @Published private(set) var configuration: DeveloperConfiguration?
  @Published private(set) var capabilities: KeyboardVoiceCapabilities?
  @Published private(set) var busy = false
  @Published private(set) var error: String?
  private let core: any CoreControlPort
  private let mailbox: any VoiceMailboxPort
  private let speech: any SpeechPreparationPort
  private var publicationID = UUID()
  private var isClosed = false

  init(core: any CoreControlPort, mailbox: any VoiceMailboxPort, speech: any SpeechPreparationPort) {
    self.core = core; self.mailbox = mailbox; self.speech = speech
  }

  func refresh() async throws {
    guard !isClosed else { throw CancellationError() }
    configuration = try JSONDecoder().decode(DeveloperConfiguration.self,
      from: await core.control(["action": "snapshot"]))
  }

  /// Completion means both Core and the keyboard have the committed configuration.
  /// Publication failure is visible and retryable; it never masquerades as a successful switch.
  func mutate(_ payload: [String: Any]) async throws -> Data {
    guard !isClosed else { throw CancellationError() }
    guard !busy else { throw ApplicationFailure.busy }
    busy = true; error = nil
    defer { busy = false }
    do {
      let data = try await core.control(payload)
      await speech.invalidatePreparation() // LLM and Omni changes invalidate too.
      try await republishCapabilities()
      return data
    } catch {
      self.error = error.localizedDescription
      throw error
    }
  }

  func switchProvider(_ kind: Kind, channelID: String) async throws {
    _ = try await mutate(["action": "setActive", "kind": kind.rawValue, "channelID": channelID])
  }
  func reconcileRuntime() async throws {
    await speech.invalidatePreparation()
    try await republishCapabilities()
  }
  func saveProvider(_ kind: Kind, fields: [String: Any]) async throws -> Data {
    var payload = fields
    payload["action"] = "saveChannel"; payload["kind"] = kind.rawValue
    return try await mutate(payload)
  }
  func deleteProvider(_ kind: Kind, channelID: String) async throws {
    _ = try await mutate(["action": "deleteChannel", "kind": kind.rawValue, "channelID": channelID])
  }
  func setAutoPolish(_ enabled: Bool) async throws {
    if configuration == nil { try await refresh() }
    guard let configuration else { throw DeveloperError.unavailable }
    _ = try await mutate(["action": "updateSettings", "polishEnabled": enabled,
      "pipelineMode": configuration.preferences.pipelineMode,
      "multimodalPipelineEnabled": configuration.preferences.multimodalPipelineEnabled])
  }
  func models(_ kind: Kind, fields: [String: Any]) async throws -> [String] {
    struct Models: Decodable { let models: [String] }
    var payload = fields; payload["action"] = "listModels"; payload["kind"] = kind.rawValue
    return try JSONDecoder().decode(Models.self, from: await core.control(payload)).models
  }
  func validate(_ kind: Kind, fields: [String: Any]) async throws -> Bool {
    struct Check: Decodable { let ok: Bool }
    var payload = fields; payload["action"] = "validate"; payload["kind"] = kind.rawValue
    return try JSONDecoder().decode(Check.self, from: await core.control(payload)).ok
  }

  func republishCapabilities() async throws {
    guard !isClosed else { throw CancellationError() }
    let id = UUID(); publicationID = id
    let configuration = try JSONDecoder().decode(DeveloperConfiguration.self,
      from: await core.control(["action": "snapshot"]))
    let projection = try JSONDecoder().decode(KeyboardCapabilityProjection.self,
      from: await core.control(["action": "capabilitySnapshot"]))
    let styles = try JSONDecoder().decode(KeyboardCapabilityProjection.Library.self,
      from: await core.control(["action": "styleLibrary"]))
    let targets = projection.translation.effectiveTargetLanguages.map { KeyboardVoiceOption(id: $0, title: $0) }
    let catalog = styles.packs.filter(\.enabled).map { KeyboardVoiceOption(id: $0.id, title: $0.name) }
    let choices = catalog.filter { $0.id == "builtin.raw" || projection.llm.canAttemptPolish }
    let activeProviderType: String? = configuration.isOmni ? "omni" : configuration.activeASR?.providerType
    let activeProviderTitle: String? = {
      if configuration.isOmni {
        let model = configuration.activeOmni?.model.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return model.isEmpty ? "全模态" : "全模态 · \(model)"
      }
      guard let asr = configuration.activeASR else { return nil }
      let model = asr.model.trimmingCharacters(in: .whitespacesAndNewlines)
      return model.isEmpty ? asr.title : "\(asr.title) · \(model)"
    }()
    let supportsCloudDirect = configuration.isOmni
      || (activeProviderType != nil && activeProviderType != "ios-sensevoice" && activeProviderType != "apple-speech")
    var value = KeyboardVoiceCapabilities(revision: UUID(),
      sourceLanguage: SpeechRecognitionDefaults.automaticMixedLanguage,
      translationTargets: targets, styles: choices,
      canTranslate: projection.llm.canAttemptTranslation && !targets.isEmpty,
      canHelpWrite: projection.developerMode && projection.llm.canAttemptHelpWrite,
      styleCatalog: catalog,
      activeStyleID: choices.first(where: { $0.id == styles.activeStylePackId })?.id
        ?? choices.first(where: { $0.id == "builtin.raw" })?.id,
      activeProviderType: activeProviderType,
      activeProviderTitle: activeProviderTitle,
      supportsCloudDirect: supportsCloudDirect,
      canPolish: projection.llm.canAttemptPolish)
    value.supportsSpaceVoice = true
    guard value.isValid else { throw ApplicationFailure.emptyResult }
    try Task.checkCancellation()
    guard publicationID == id else { throw CancellationError() }
    func provider(_ channel: DeveloperChannel?) -> ProviderRuntimeSummary.Provider? {
      channel.map { ProviderRuntimeSummary.Provider(channelID: $0.id, providerType: $0.providerType, model: $0.model) }
    }
    try mailbox.publishProviderRuntime(ProviderRuntimeSummary(revision: value.revision,
      activeASR: provider(configuration.activeASR), activeLLM: provider(configuration.activeLLM),
      activeOmni: provider(configuration.activeOmni), usesOmni: configuration.isOmni, requiresHostProcessing: true))
    try mailbox.publishCapabilities(value)
    self.configuration = configuration
    capabilities = value
  }
  func invalidateConnection() { isClosed = true; publicationID = UUID() }
}
