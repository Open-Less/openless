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
  private struct InFlightRefresh {
    let id: UUID
    let revision: UInt64
    let task: Task<Void, Never>
  }

  private struct ChannelModelCacheKey: Hashable, Sendable {
    let kind: ProviderKind
    let channelID: String
  }

  private struct CachedChannelModels {
    let models: [String]
    let fingerprint: String
  }

  private struct InFlightModelFetch {
    let id: UUID
    let fingerprint: String
    let generation: UInt64
    let task: Task<[String], Error>
  }

  private var loadRevision: UInt64 = 0
  private var inFlightRefresh: InFlightRefresh?
  private var channelModelsCache: [ChannelModelCacheKey: CachedChannelModels] = [:]
  private var inFlightModelFetches: [ChannelModelCacheKey: InFlightModelFetch] = [:]
  private var modelCacheGeneration: [ChannelModelCacheKey: UInt64] = [:]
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
    if let existing = inFlightRefresh, existing.revision == loadRevision, !isMutating {
      await existing.task.value
      return
    }
    loadRevision &+= 1
    let revision = loadRevision
    let refreshID = UUID()
    isLoading = true
    let task = Task { @MainActor [weak self] in
      guard let self else { return }
      defer {
        if self.inFlightRefresh?.id == refreshID {
          self.inFlightRefresh = nil
        }
        if self.loadRevision == revision {
          self.isLoading = false
        }
      }
      do {
        let data = try await self.core.send(action: "listProviders", payload: [:])
        guard self.loadRevision == revision else { return }
        let decoded = try self.decodeConfiguration(from: data)
        self.configuration = decoded
        self.hasLoadedConfiguration = true
        self.error = nil
        self.invalidateStaleModelCache(against: decoded)
        self.onConfigurationRefreshed?(decoded)
        try self.publishProjection(for: decoded)
      } catch is CancellationError {
        return
      } catch {
        guard self.loadRevision == revision else { return }
        self.error = error.localizedDescription
      }
    }
    inFlightRefresh = InFlightRefresh(id: refreshID, revision: revision, task: task)
    await task.value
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
    polishContextWindow: PolishContextWindowOverride = .unchanged,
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
      if account == PolishContextWindowPolicy.account {
        guard kind == .llm else { throw PolishContextWindowPolicy.ValidationError.invalidRange }
        let parsed = try PolishContextWindowPolicy.validateInput(trimmed).get()
        credentialsMap[account] = parsed.map(String.init) ?? ""
      } else if isEditingExisting || !trimmed.isEmpty {
        credentialsMap[account] = trimmed
      }
    }
    switch polishContextWindow {
    case .unchanged:
      break
    case .inheritGlobal:
      guard kind == .llm else { throw PolishContextWindowPolicy.ValidationError.invalidRange }
      credentialsMap[PolishContextWindowPolicy.account] = ""
    case .minutes(let minutes):
      guard kind == .llm, PolishContextWindowPolicy.range.contains(minutes) else {
        throw PolishContextWindowPolicy.ValidationError.invalidRange
      }
      credentialsMap[PolishContextWindowPolicy.account] = String(minutes)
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
    if let id, !id.isEmpty {
      invalidateModelCache(kind: kind, id: id)
    }
  }

  func deleteChannel(kind: ProviderKind, id: String) async throws {
    try await performMutation {
      _ = try await self.core.send(action: "deleteChannel", payload: [
        "kind": kind.rawValue,
        "channelId": id,
      ])
    }
    invalidateModelCache(kind: kind, id: id)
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
    invalidateModelCache(kind: kind, id: channelID)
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
    invalidateModelCache(kind: kind, id: channelID)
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

  func cachedModels(for kind: ProviderKind, id: String) -> [String]? {
    let key = ChannelModelCacheKey(kind: kind, channelID: id)
    guard let cached = channelModelsCache[key] else { return nil }
    guard cached.fingerprint == channelFingerprint(kind: kind, id: id) else { return nil }
    return cached.models
  }

  /// Loads models for a saved channel with per-channel caching and in-flight deduplication.
  /// Failures are never cached so subsequent retries always re-run cleanly.
  @discardableResult
  func loadChannelModels(kind: ProviderKind, id: String, force: Bool = false) async throws -> [String] {
    let key = ChannelModelCacheKey(kind: kind, channelID: id)
    let fingerprint = channelFingerprint(kind: kind, id: id)
    if !force, let cached = channelModelsCache[key], cached.fingerprint == fingerprint {
      fetchedModels = cached.models
      return cached.models
    }
    if let existing = inFlightModelFetches[key], existing.fingerprint == fingerprint {
      return try await existing.task.value
    }

    let fetchID = UUID()
    let generation = modelCacheGeneration[key, default: 0]
    let task = Task<[String], Error> { @MainActor [weak self] in
      guard let self else { throw CancellationError() }
      defer {
        if self.inFlightModelFetches[key]?.id == fetchID {
          self.inFlightModelFetches.removeValue(forKey: key)
        }
      }
      let data = try await self.core.send(action: "fetchChannelModels", payload: [
        "kind": kind.rawValue,
        "channelId": id,
      ])
      let models: [String]
      if let decoded = try? JSONDecoder().decode(ChannelModelsResult.self, from: data) {
        models = decoded.models
      } else if let rawArray = try? JSONDecoder().decode([String].self, from: data) {
        models = rawArray
      } else {
        models = []
      }
      if self.modelCacheGeneration[key, default: 0] == generation {
        self.channelModelsCache[key] = CachedChannelModels(models: models, fingerprint: fingerprint)
        self.fetchedModels = models
      }
      return models
    }
    inFlightModelFetches[key] = InFlightModelFetch(
      id: fetchID,
      fingerprint: fingerprint,
      generation: generation,
      task: task
    )
    return try await task.value
  }

  @discardableResult
  func fetchChannelModels(kind: ProviderKind, id: String) async throws -> [String] {
    try await loadChannelModels(kind: kind, id: id, force: true)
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
      invalidateStaleModelCache(against: refreshed)
      onConfigurationRefreshed?(refreshed)
      try publishProjection(for: refreshed)
    } catch {
      self.error = error.localizedDescription
      throw error
    }
  }

  private func channel(kind: ProviderKind, id: String) -> DeveloperChannel? {
    switch kind {
    case .asr: configuration.channels.asr.first { $0.id == id }
    case .llm: configuration.channels.llm.first { $0.id == id }
    case .omni: configuration.omniConfigurations.first { $0.id == id }
    }
  }

  private func channelFingerprint(kind: ProviderKind, id: String) -> String {
    guard let ch = channel(kind: kind, id: id) else { return "unknown" }
    return "\(ch.providerType)|\(ch.endpoint)|\(ch.hasAPIKey)"
  }

  private func invalidateModelCache(kind: ProviderKind, id: String) {
    let key = ChannelModelCacheKey(kind: kind, channelID: id)
    modelCacheGeneration[key, default: 0] &+= 1
    channelModelsCache.removeValue(forKey: key)
    inFlightModelFetches.removeValue(forKey: key)
  }

  private func invalidateStaleModelCache(against config: DeveloperConfiguration) {
    var valid: [ChannelModelCacheKey: String] = [:]
    for ch in config.channels.asr {
      valid[.init(kind: .asr, channelID: ch.id)] = "\(ch.providerType)|\(ch.endpoint)|\(ch.hasAPIKey)"
    }
    for ch in config.channels.llm {
      valid[.init(kind: .llm, channelID: ch.id)] = "\(ch.providerType)|\(ch.endpoint)|\(ch.hasAPIKey)"
    }
    for ch in config.omniConfigurations {
      valid[.init(kind: .omni, channelID: ch.id)] = "\(ch.providerType)|\(ch.endpoint)|\(ch.hasAPIKey)"
    }
    for (key, cached) in channelModelsCache where valid[key] != cached.fingerprint {
      modelCacheGeneration[key, default: 0] &+= 1
      channelModelsCache.removeValue(forKey: key)
    }
    for (key, inFlight) in inFlightModelFetches where valid[key] != inFlight.fingerprint {
      modelCacheGeneration[key, default: 0] &+= 1
      inFlightModelFetches.removeValue(forKey: key)
    }
  }

  private func publishProjection(for config: DeveloperConfiguration) throws {
    let activeProvider = config.effectiveActiveProvider
    let activeID: String
    let activeTitle: String
    let isLocal: Bool
    if let activeProvider {
      activeID = activeProvider.id
      activeTitle = activeProvider.title
      isLocal = !config.isOmni && activeProvider.isLocalEngine
    } else if let legacyProtocol = config.activeASRProviderType {
      // Legacy payload with no channel records at all.
      activeID = config.active.asr.trimmingCharacters(in: .whitespacesAndNewlines)
      activeTitle = DeveloperProvider.displayTitle(for: legacyProtocol)
      isLocal = LocalSpeechEngineKind.from(providerID: legacyProtocol) != nil
    } else {
      activeID = ""
      activeTitle = ""
      isLocal = false
    }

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

    guard let projectedCapabilities = projection.project() else { return }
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
      let providerType: String?
      let enabled: Bool?
      let isLocal: Bool?
      let configured: Bool?
      let hasSecret: Bool?
      let configuration: [String: String]?

      func toDeveloperChannel(fallbackKind: ProviderKind) -> DeveloperChannel {
        let resolvedKind = kind.flatMap(ProviderKind.init(rawValue:)) ?? fallbackKind
        let keys = ProviderConfigUseCase.credentialKeys(for: resolvedKind)
        let endpoint = configuration?[keys.endpoint] ?? ""
        let model = configuration?[keys.model] ?? ""
        let rawType = providerType?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        // Legacy fallback: only use channel ID when protocol metadata is missing or blank.
        let resolvedType = rawType.isEmpty ? id : rawType
        let contextWindowMinutes = resolvedKind == .llm
          ? PolishContextWindowPolicy.parseStoredValue(configuration?[PolishContextWindowPolicy.account])
          : nil
        return DeveloperChannel(
          id: id,
          kind: resolvedKind,
          providerType: resolvedType,
          name: name,
          endpoint: endpoint,
          model: model,
          hasAPIKey: hasSecret ?? (isLocal == true),
          supported: true,
          isLocal: isLocal,
          enabled: enabled,
          polishContextWindowMinutes: contextWindowMinutes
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
      let polishContextWindowMinutes: Int?
      let llmDefaultContextWindowMinutes: [String: Int]?
    }

    if let wire = try? JSONDecoder().decode(CoreWireProviders.self, from: data) {
      wireCanPolish = wire.canPolish
      wireCanTranslate = wire.canTranslate
      let asrChannels = wire.asr.map { $0.toDeveloperChannel(fallbackKind: .asr) }
      let llmChannels = wire.llm.map { $0.toDeveloperChannel(fallbackKind: .llm) }
      let omniChannels = wire.omni.map { $0.toDeveloperChannel(fallbackKind: .omni) }
      let activeAsrConfigured = wire.asr.first(where: { $0.id == wire.activeAsrProvider && ($0.enabled ?? true) })?.configured ?? false
      let activeLlmConfigured = wire.llm.first(where: { $0.id == wire.activeLlmProvider && ($0.enabled ?? true) })?.configured ?? false
      let activeOmniConfigured = wire.omni.first(where: { $0.id == wire.activeOmniProvider && ($0.enabled ?? true) })?.configured ?? false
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
        ),
        polishContextWindowMinutes: wire.polishContextWindowMinutes,
        llmDefaultContextWindowMinutes: wire.llmDefaultContextWindowMinutes ?? [:]
      )
    }

    if let direct = try? JSONDecoder().decode(DeveloperConfiguration.self, from: data) {
      wireCanPolish = nil
      wireCanTranslate = nil
      return direct
    }
    struct Wrapped: Decodable { let configuration: DeveloperConfiguration }
    if let wrapped = try? JSONDecoder().decode(Wrapped.self, from: data) {
      wireCanPolish = nil
      wireCanTranslate = nil
      return wrapped.configuration
    }
    throw CoreBridgeError(code: "invalid_response", message: "无法读取语音服务配置")
  }
}
