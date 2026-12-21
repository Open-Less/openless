import Combine
import Foundation
import OpenLessShared

/// Single-responsibility UseCase managing ASR, LLM (incl. OpenAI Fast), and Multimodal/Realtime Omni
/// providers. Every committed mutation immediately re-projects `KeyboardVoiceCapabilities` +
/// `ProviderRuntimeSummary` into the App Group Mailbox and posts a Darwin notification so
/// both WebView and PiP capture paths hit the newly selected provider on the very next session.
@MainActor
final class ProviderConfigUseCase: ObservableObject {
  @Published private(set) var configuration: DeveloperConfiguration = .fallbackDefault
  @Published private(set) var capabilities: KeyboardVoiceCapabilities = .defaultLocal
  @Published private(set) var runtimeSummary: ProviderRuntimeSummary?
  @Published private(set) var isLoading = false
  @Published private(set) var isMutating = false
  @Published private(set) var isTestingChannel = false
  @Published private(set) var error: String?
  @Published private(set) var lastTestResult: ChannelTestResult?
  @Published private(set) var fetchedModels: [String] = []

  var onAutoPolishMutated: (@MainActor () async -> Void)?
  var onConfigurationRefreshed: (@MainActor (DeveloperConfiguration) -> Void)?

  private let core: any CoreControlPort
  private let mailbox: any VoiceMailboxPort
  private let speech: any NativeSpeechPort

  private var cachedStyles: [KeyboardCapabilityProjection.StyleEntry] = [
    .init(id: "builtin.raw", name: "原文", enabled: true),
  ]
  private var cachedActiveStyleID: String? = "builtin.raw"
  private var cachedTranslationTargets: [String] = ["English", "简体中文", "日本語"]
  private var cachedDefaultTranslation: String? = "English"
  private var wireCanPolish: Bool?
  private var wireCanTranslate: Bool?
  private var loadRevision: UInt64 = 0
  private var hasPublishedProjection = false
  private var hasLoadedConfiguration = false

  init(
    core: any CoreControlPort,
    mailbox: any VoiceMailboxPort,
    speech: any NativeSpeechPort
  ) {
    self.core = core
    self.mailbox = mailbox
    self.speech = speech
    if let existing = try? mailbox.currentCapabilities() {
      self.capabilities = existing
      cachedStyles = existing.availableStyles.map { .init(id: $0.id, name: $0.title, enabled: true) }
      cachedActiveStyleID = existing.activeStyleID
      cachedTranslationTargets = existing.translationTargets
      cachedDefaultTranslation = existing.defaultTranslationLanguage
    }
  }

  // MARK: - Refresh & Projection

  func refresh() async {
    loadRevision &+= 1
    let revision = loadRevision
    isLoading = true
    defer { if loadRevision == revision { isLoading = false } }

    do {
      let data = try await core.send(action: "listProviders", payload: [:])
      guard loadRevision == revision else { return }
      let decoded = try decodeConfiguration(from: data)
      configuration = decoded
      hasLoadedConfiguration = true
      error = nil
      onConfigurationRefreshed?(decoded)
      try publishProjection(for: decoded)
    } catch is CancellationError {
      return
    } catch {
      guard loadRevision == revision else { return }
      self.error = error.localizedDescription
    }
  }

  /// Called by `ContentLibraryUseCase` whenever active style or translation target list changes
  /// so the Keyboard toolbar reflects style/translation availability immediately.
  func updateLibraryContext(
    styles: [InstalledStyle]?,
    activeStylePackID: String?,
    translationTargets: [String]?,
    defaultTranslationLanguage: String?
  ) {
    if let styles {
      cachedStyles = styles.map {
        KeyboardCapabilityProjection.StyleEntry(id: $0.id, name: $0.name, enabled: $0.enabled)
      }
      cachedActiveStyleID = activeStylePackID
    }
    if let translationTargets {
      cachedTranslationTargets = translationTargets
      cachedDefaultTranslation = defaultTranslationLanguage ?? translationTargets.first
    }
    guard hasLoadedConfiguration else { return }
    try? publishProjection(for: configuration)
  }

  // MARK: - Active Provider & Pipeline Mutations

  func setActiveProvider(kind: ProviderKind, channelID: String) async throws {
    let previousASR = configuration.active.asr
    try await performMutation {
      _ = try await self.core.send(action: "setActiveProvider", payload: [
        "kind": kind.rawValue,
        "channelId": channelID,
      ])
    }
    if kind == .asr, previousASR != channelID {
      await speech.invalidatePreparation()
    }
  }

  func setPipelineMode(_ mode: PipelineMode) async throws {
    try await performMutation {
      _ = try await self.core.send(action: "setPipelineMode", payload: [
        "mode": mode.rawValue,
      ])
    }
  }

  func setAutoPolish(enabled: Bool) async throws {
    try await performMutation {
      _ = try await self.core.send(action: "setAutoPolish", payload: [
        "enabled": enabled,
      ])
    }
    await onAutoPolishMutated?()
  }

  // MARK: - Channel CRUD, Credentials, Model Fetch & Connectivity Test

  func upsertChannel(
    id: String? = nil,
    kind: ProviderKind,
    providerType: String,
    name: String,
    endpoint: String,
    model: String,
    apiKey: String? = nil,
    extraCredentials: [String: String] = [:],
    activate: Bool = false
  ) async throws {
    let cleanEndpoint = endpoint.trimmingCharacters(in: .whitespacesAndNewlines)
    let cleanModel = model.trimmingCharacters(in: .whitespacesAndNewlines)
    let cleanName = name.trimmingCharacters(in: .whitespacesAndNewlines)
    let isEditingExisting = id?.isEmpty == false

    var credentialsMap: [String: String] = [:]
    let keys = Self.credentialKeys(for: kind)
    // When editing an existing channel, always send endpoint/model (including "" to clear)
    // so CoreHost deletes stale Keychain values instead of keeping them forever.
    if isEditingExisting || !cleanEndpoint.isEmpty {
      credentialsMap[keys.endpoint] = cleanEndpoint
    }
    if isEditingExisting || !cleanModel.isEmpty {
      credentialsMap[keys.model] = cleanModel
    }
    if let apiKey {
      let trimmedKey = apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
      if !trimmedKey.isEmpty {
        credentialsMap[keys.apiKey] = trimmedKey
      }
    }
    for (account, rawValue) in extraCredentials {
      let trimmed = rawValue.trimmingCharacters(in: .whitespacesAndNewlines)
      if isEditingExisting || !trimmed.isEmpty {
        credentialsMap[account] = trimmed
      }
    }

    var payload: [String: Any] = [
      "kind": kind.rawValue,
      "providerType": providerType,
      "name": cleanName.isEmpty ? DeveloperProvider.displayTitle(for: providerType) : cleanName,
      "activate": activate,
    ]
    if let id, !id.isEmpty {
      payload["id"] = id
      payload["channelId"] = id
    }
    if !credentialsMap.isEmpty {
      payload["credentials"] = credentialsMap
    }

    try await performMutation {
      _ = try await self.core.send(action: "upsertChannel", payload: payload)
    }
  }

  func deleteChannel(kind: ProviderKind, id: String) async throws {
    try await performMutation {
      _ = try await self.core.send(action: "deleteChannel", payload: [
        "kind": kind.rawValue,
        "channelId": id,
      ])
    }
  }

  func setChannelCredential(kind: ProviderKind, channelID: String, apiKey: String) async throws {
    let keys = Self.credentialKeys(for: kind)
    try await performMutation {
      _ = try await self.core.send(action: "setChannelCredential", payload: [
        "kind": kind.rawValue,
        "channelId": channelID,
        "account": keys.apiKey,
        "value": apiKey.trimmingCharacters(in: .whitespacesAndNewlines),
      ])
    }
  }

  func deleteChannelCredential(kind: ProviderKind, channelID: String) async throws {
    let keys = Self.credentialKeys(for: kind)
    try await performMutation {
      _ = try await self.core.send(action: "deleteChannelCredential", payload: [
        "kind": kind.rawValue,
        "channelId": channelID,
        "account": keys.apiKey,
      ])
    }
  }

  @discardableResult
  func testChannel(kind: ProviderKind, id: String) async throws -> ChannelTestResult {
    guard !isTestingChannel else { throw ApplicationFailure.busy }
    isTestingChannel = true
    error = nil
    defer { isTestingChannel = false }
    let data = try await core.send(action: "testChannel", payload: [
      "kind": kind.rawValue,
      "channelId": id,
    ])
    let result = try JSONDecoder().decode(ChannelTestResult.self, from: data)
    lastTestResult = result
    return result
  }

  @discardableResult
  func fetchChannelModels(kind: ProviderKind, id: String) async throws -> [String] {
    guard !isTestingChannel else { throw ApplicationFailure.busy }
    isTestingChannel = true
    error = nil
    defer { isTestingChannel = false }
    let data = try await core.send(action: "fetchChannelModels", payload: [
      "kind": kind.rawValue,
      "channelId": id,
    ])
    if let decoded = try? JSONDecoder().decode(ChannelModelsResult.self, from: data) {
      fetchedModels = decoded.models
      return decoded.models
    }
    if let rawArray = try? JSONDecoder().decode([String].self, from: data) {
      fetchedModels = rawArray
      return rawArray
    }
    fetchedModels = []
    return []
  }

  // MARK: - Internal Helpers

  private static func credentialKeys(for kind: ProviderKind) -> (endpoint: String, model: String, apiKey: String) {
    switch kind {
    case .asr: ("asr.endpoint", "asr.model", "asr.api_key")
    case .llm: ("ark.endpoint", "ark.model_id", "ark.api_key")
    case .omni: ("omni.endpoint", "omni.model", "omni.api_key")
    }
  }

  private func performMutation(_ work: @MainActor () async throws -> Void) async throws {
    guard !isMutating else { throw ApplicationFailure.busy }
    isMutating = true
    error = nil
    loadRevision &+= 1
    let revision = loadRevision
    defer { isMutating = false }

    do {
      try await work()
      let data = try await core.send(action: "listProviders", payload: [:])
      guard loadRevision == revision else { return }
      let refreshed = try decodeConfiguration(from: data)
      configuration = refreshed
      hasLoadedConfiguration = true
      onConfigurationRefreshed?(refreshed)
      try publishProjection(for: refreshed)
    } catch {
      self.error = error.localizedDescription
      throw error
    }
  }

  private func publishProjection(for config: DeveloperConfiguration) throws {
    let activeProvider = config.effectiveActiveProvider
    let activeID = activeProvider?.id ?? config.active.asr
    let activeTitle = activeProvider?.title ?? DeveloperProvider.displayTitle(for: activeID)
    let isLocal = !config.isOmni && (activeProvider?.isLocalEngine ?? (activeID == "ios-sensevoice" || activeID == "apple-speech"))

    let resolvedCanPolish = wireCanPolish ?? config.canPolish
    let resolvedCanTranslate = wireCanTranslate ?? config.canTranslate

    let projection = KeyboardCapabilityProjection(
      activeProviderID: activeID,
      activeProviderTitle: activeTitle,
      isLocalProvider: isLocal,
      canPolish: resolvedCanPolish,
      canTranslate: resolvedCanTranslate,
      autoPolishEnabled: config.polishEnabled,
      activeStylePackID: cachedActiveStyleID,
      styles: cachedStyles,
      translationTargets: cachedTranslationTargets,
      defaultTranslationLanguage: cachedDefaultTranslation
    )

    let projectedCapabilities = projection.project() ?? .defaultLocal
    let capabilitiesChanged = !hasPublishedProjection || projectedCapabilities != capabilities
    if capabilitiesChanged {
      try mailbox.publishCapabilities(projectedCapabilities)
      capabilities = projectedCapabilities
    }

    let runtime = ProviderRuntimeSummary(
      revision: UUID(),
      activeASR: config.activeASR.map { .init(channelID: $0.id, providerType: $0.providerType, model: $0.model) },
      activeLLM: config.activeLLM.map { .init(channelID: $0.id, providerType: $0.providerType, model: $0.model) },
      activeOmni: config.activeOmni.map { .init(channelID: $0.id, providerType: $0.providerType, model: $0.model) },
      usesOmni: config.isOmni,
      requiresHostProcessing: !isLocal || resolvedCanPolish || config.polishEnabled
    )
    let runtimeChanged = !hasPublishedProjection
      || runtimeSummary?.activeASR != runtime.activeASR
      || runtimeSummary?.activeLLM != runtime.activeLLM
      || runtimeSummary?.activeOmni != runtime.activeOmni
      || runtimeSummary?.usesOmni != runtime.usesOmni
      || runtimeSummary?.requiresHostProcessing != runtime.requiresHostProcessing
    if runtimeChanged || capabilitiesChanged {
      try mailbox.publishProviderRuntime(runtime)
      runtimeSummary = runtime
    }
    hasPublishedProjection = true
  }

  /// Decodes BOTH `platforms/ios-host/src/providers.rs`'s live `listProviders` wire JSON
  /// AND direct `DeveloperConfiguration` payloads used in unit tests.
  private func decodeConfiguration(from data: Data) throws -> DeveloperConfiguration {
    struct CoreWireChannel: Decodable {
      let id: String
      let kind: String?
      let name: String?
      let providerType: String
      let isLocal: Bool?
      let configured: Bool?
      let hasSecret: Bool?
      let configuration: [String: String]?

      func toDeveloperChannel(fallbackKind: ProviderKind) -> DeveloperChannel {
        let resolvedKind = kind.flatMap(ProviderKind.init(rawValue:)) ?? fallbackKind
        let keys = ProviderConfigUseCase.credentialKeys(for: resolvedKind)
        let endpoint = configuration?[keys.endpoint] ?? ""
        let model = configuration?[keys.model] ?? ""
        return DeveloperChannel(
          id: id,
          kind: resolvedKind,
          providerType: providerType,
          name: name,
          endpoint: endpoint,
          model: model,
          hasAPIKey: hasSecret ?? (isLocal == true),
          supported: true,
          isLocal: isLocal
        )
      }
    }

    struct CoreWireProviders: Decodable {
      let asr: [CoreWireChannel]
      let llm: [CoreWireChannel]
      let omni: [CoreWireChannel]
      let activeAsrProvider: String
      let activeLlmProvider: String
      let activeOmniProvider: String
      let pipelineMode: String
      let autoPolishEnabled: Bool
      let canPolish: Bool
      let canTranslate: Bool
    }

    if let wire = try? JSONDecoder().decode(CoreWireProviders.self, from: data) {
      wireCanPolish = wire.canPolish
      wireCanTranslate = wire.canTranslate
      let asrChannels = wire.asr.map { $0.toDeveloperChannel(fallbackKind: .asr) }
      let llmChannels = wire.llm.map { $0.toDeveloperChannel(fallbackKind: .llm) }
      let omniChannels = wire.omni.map { $0.toDeveloperChannel(fallbackKind: .omni) }
      let activeAsrConfigured = wire.asr.first(where: { $0.id == wire.activeAsrProvider })?.configured ?? true
      let activeLlmConfigured = wire.llm.first(where: { $0.id == wire.activeLlmProvider })?.configured ?? false
      let activeOmniConfigured = wire.omni.first(where: { $0.id == wire.activeOmniProvider })?.configured ?? false
      let isMulti = wire.pipelineMode == "multimodal"
      return DeveloperConfiguration(
        developerMode: configuration.developerMode,
        preferences: .init(pipelineMode: wire.pipelineMode, multimodalPipelineEnabled: isMulti),
        polishEnabled: wire.autoPolishEnabled,
        channels: .init(asr: asrChannels, llm: llmChannels),
        active: .init(asr: wire.activeAsrProvider, llm: wire.activeLlmProvider, omni: wire.activeOmniProvider),
        providerDescriptors: DeveloperConfiguration.fallbackDefault.providerDescriptors,
        omniConfigurations: omniChannels,
        credentialsStatus: .init(
          asrConfigured: activeAsrConfigured,
          llmConfigured: activeLlmConfigured || (!isMulti && wire.canPolish),
          omniConfigured: activeOmniConfigured || (isMulti && wire.canPolish)
        )
      )
    }

    if let direct = try? JSONDecoder().decode(DeveloperConfiguration.self, from: data) {
      return direct
    }
    struct Wrapped: Decodable { let configuration: DeveloperConfiguration }
    if let wrapped = try? JSONDecoder().decode(Wrapped.self, from: data) {
      return wrapped.configuration
    }
    throw CoreBridgeError(code: "invalid_response", message: "无法读取语音服务配置")
  }
}
