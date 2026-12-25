import Foundation
import OpenLessShared

nonisolated enum PipelineMode: String, Codable, CaseIterable, Sendable {
  case traditional
  case multimodal

  var title: String {
    switch self {
    case .traditional: "传统处理"
    case .multimodal: "全模态"
    }
  }
}

nonisolated enum ProviderKind: String, Codable, CaseIterable, Sendable {
  case asr
  case llm
  case omni
}

nonisolated enum PolishContextWindowPolicy {
  static let account = "ark.polish_context_window_minutes"
  static let range: ClosedRange<Int> = 0...60

  static func parseStoredValue(_ raw: String?) -> Int? {
    guard let trimmed = raw?.trimmingCharacters(in: .whitespacesAndNewlines),
          !trimmed.isEmpty,
          trimmed.utf8.allSatisfy({ (48...57).contains($0) }),
          let value = Int(trimmed),
          range.contains(value) else {
      return nil
    }
    return value
  }

  static func validateInput(_ raw: String) -> Result<Int?, ValidationError> {
    let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
    if trimmed.isEmpty {
      return .success(nil)
    }
    guard trimmed.utf8.allSatisfy({ (48...57).contains($0) }),
          let value = Int(trimmed),
          range.contains(value) else {
      return .failure(.invalidRange)
    }
    return .success(value)
  }

  static func effectiveMinutes(global: Int?, channel: Int?) -> Int? {
    switch (global, channel) {
    case let (.some(g), .some(c)): return min(max(g, 0), max(c, 0))
    case let (.some(g), .none): return max(g, 0)
    case let (.none, .some(c)): return max(c, 0)
    case (.none, .none): return nil
    }
  }

  nonisolated enum ValidationError: Error, LocalizedError, Equatable, Sendable {
    case invalidRange

    var errorDescription: String? {
      switch self {
      case .invalidRange:
        NSLocalizedString("请输入 0 到 60 之间的整数（留空继承全局）", comment: "")
      }
    }
  }
}

/// Tri-state override for LLM `ark.polish_context_window_minutes`.
/// - `.unchanged`: omit the key (preserves Core default on creation, keeps stored value on edit).
/// - `.inheritGlobal`: send `""` (clears stored value, including Core's default on creation).
/// - `.minutes(Int)`: validate `0...60` and send canonical decimal string.
nonisolated enum PolishContextWindowOverride: Equatable, Sendable {
  case unchanged
  case inheritGlobal
  case minutes(Int)
}

nonisolated struct DeveloperChannel: Codable, Identifiable, Equatable, Hashable, Sendable {
  let id: String
  let kind: ProviderKind?
  let providerType: String
  let name: String?
  let endpoint: String
  let model: String
  let hasAPIKey: Bool
  let supported: Bool?
  let isLocal: Bool?
  let isRealtime: Bool?
  let enabled: Bool?
  let polishContextWindowMinutes: Int?

  private enum CodingKeys: String, CodingKey {
    case id, kind, providerType, name, endpoint, model, hasAPIKey, supported, isLocal, isRealtime, enabled
    case polishContextWindowMinutes
  }

  init(
    id: String,
    kind: ProviderKind? = nil,
    providerType: String,
    name: String? = nil,
    endpoint: String = "",
    model: String = "",
    hasAPIKey: Bool = false,
    supported: Bool? = true,
    isLocal: Bool? = nil,
    isRealtime: Bool? = nil,
    enabled: Bool? = nil,
    polishContextWindowMinutes: Int? = nil
  ) {
    self.id = id
    self.kind = kind
    self.providerType = providerType
    self.name = name
    self.endpoint = endpoint
    self.model = model
    self.hasAPIKey = hasAPIKey
    self.supported = supported
    self.isLocal = isLocal
    self.isRealtime = isRealtime
    self.enabled = enabled
    self.polishContextWindowMinutes = polishContextWindowMinutes
  }

  init(from decoder: Decoder) throws {
    let c = try decoder.container(keyedBy: CodingKeys.self)
    let id = try c.decode(String.self, forKey: .id)
    self.id = id
    kind = try c.decodeIfPresent(ProviderKind.self, forKey: .kind)
    let rawType = try c.decodeIfPresent(String.self, forKey: .providerType)?
      .trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    // Legacy fallback: only use channel ID when protocol metadata is missing or blank.
    providerType = rawType.isEmpty ? id : rawType
    name = try c.decodeIfPresent(String.self, forKey: .name)
    endpoint = try c.decodeIfPresent(String.self, forKey: .endpoint) ?? ""
    model = try c.decodeIfPresent(String.self, forKey: .model) ?? ""
    hasAPIKey = try c.decodeIfPresent(Bool.self, forKey: .hasAPIKey) ?? false
    supported = try c.decodeIfPresent(Bool.self, forKey: .supported)
    isLocal = try c.decodeIfPresent(Bool.self, forKey: .isLocal)
    isRealtime = try c.decodeIfPresent(Bool.self, forKey: .isRealtime)
    enabled = try c.decodeIfPresent(Bool.self, forKey: .enabled)
    polishContextWindowMinutes = try c.decodeIfPresent(Int.self, forKey: .polishContextWindowMinutes)
  }

  var isEnabled: Bool {
    enabled ?? true
  }

  var localSpeechEngine: LocalSpeechEngineKind? {
    let protocolName = providerType.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !protocolName.isEmpty else { return nil }
    return LocalSpeechEngineKind.from(providerID: protocolName)
  }

  var title: String {
    if let name, !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
      return name
    }
    return DeveloperProvider.displayTitle(for: providerType)
  }

  var isLocalEngine: Bool {
    isLocal ?? (localSpeechEngine != nil)
  }

  var isRealtimeProtocol: Bool {
    isRealtime ?? DeveloperProvider.isRealtimeProviderType(providerType)
  }
}

nonisolated struct DeveloperProvider: Codable, Identifiable, Equatable, Hashable, Sendable {
  let kind: String
  let providerType: String
  let labelKey: String?
  let defaultEndpoint: String?
  let defaultModel: String?
  let staticModels: [String]?
  let supported: Bool

  var id: String { kind + ":" + providerType }
  var title: String { Self.displayTitle(for: providerType) }

  static func isRealtimeProviderType(_ providerType: String) -> Bool {
    [
      "openai-realtime",
      "dashscope-realtime",
      "dashscope-realtime-legacy",
      "bailian-qwen3-realtime",
      "stepfun-realtime",
    ].contains(providerType)
  }

  static func displayTitle(for providerType: String) -> String {
    switch providerType {
    case "ios-sensevoice", "sherpa-onnx-local": "SenseVoice Small · 本地"
    case "apple-speech": "Apple Speech · 系统"
    case "openai": "OpenAI"
    case "whisper": "OpenAI Whisper"
    case "openai-fast": "OpenAI Fast"
    case "openai-realtime": "OpenAI Realtime"
    case "dashscope-realtime": "通义千问 Realtime"
    case "dashscope-realtime-legacy": "通义千问 Realtime Legacy"
    case "bailian-qwen3-realtime": "阿里云百炼 Qwen3 Realtime"
    case "dashscope-omni", "bailian", "alibabaCoding": "阿里云百炼"
    case "anthropic": "Anthropic"
    case "stepfun-realtime": "阶跃星辰 Realtime"
    case "volcengine": "火山引擎"
    case "gemini": "Google Gemini"
    case "deepseek": "DeepSeek"
    case "custom", "openai-compatible": "自定义兼容 API"
    case "custom_responses": "自定义 Responses API"
    case "custom_messages": "自定义 Messages API"
    default: providerType
    }
  }
}

nonisolated struct DeveloperConfiguration: Codable, Equatable, Sendable {
  nonisolated struct Preferences: Codable, Equatable, Sendable {
    let pipelineMode: String
    let multimodalPipelineEnabled: Bool

    init(pipelineMode: String = "traditional", multimodalPipelineEnabled: Bool = false) {
      self.pipelineMode = pipelineMode
      self.multimodalPipelineEnabled = multimodalPipelineEnabled
    }
  }

  nonisolated struct Channels: Codable, Equatable, Sendable {
    let asr: [DeveloperChannel]
    let llm: [DeveloperChannel]

    init(asr: [DeveloperChannel] = [], llm: [DeveloperChannel] = []) {
      self.asr = asr
      self.llm = llm
    }
  }

  nonisolated struct Active: Codable, Equatable, Sendable {
    let asr: String
    let llm: String
    let omni: String

    init(asr: String = "apple-speech", llm: String = "", omni: String = "") {
      self.asr = asr
      self.llm = llm
      self.omni = omni
    }
  }

  nonisolated struct Credentials: Codable, Equatable, Sendable {
    let asrConfigured: Bool
    let llmConfigured: Bool
    let omniConfigured: Bool

    init(asrConfigured: Bool = true, llmConfigured: Bool = false, omniConfigured: Bool = false) {
      self.asrConfigured = asrConfigured
      self.llmConfigured = llmConfigured
      self.omniConfigured = omniConfigured
    }
  }

  let developerMode: Bool
  let preferences: Preferences
  let polishEnabled: Bool
  let channels: Channels
  let active: Active
  let providerDescriptors: [DeveloperProvider]
  let omniConfigurations: [DeveloperChannel]
  let credentialsStatus: Credentials
  let polishContextWindowMinutes: Int?
  let llmDefaultContextWindowMinutes: [String: Int]

  private enum CodingKeys: String, CodingKey {
    case developerMode, preferences, polishEnabled, channels, active
    case providerDescriptors, omniConfigurations, credentialsStatus
    case polishContextWindowMinutes, llmDefaultContextWindowMinutes
  }

  init(
    developerMode: Bool,
    preferences: Preferences,
    polishEnabled: Bool,
    channels: Channels,
    active: Active,
    providerDescriptors: [DeveloperProvider],
    omniConfigurations: [DeveloperChannel],
    credentialsStatus: Credentials,
    polishContextWindowMinutes: Int? = nil,
    llmDefaultContextWindowMinutes: [String: Int] = [:]
  ) {
    self.developerMode = developerMode
    self.preferences = preferences
    self.polishEnabled = polishEnabled
    self.channels = channels
    self.active = active
    self.providerDescriptors = providerDescriptors
    self.omniConfigurations = omniConfigurations
    self.credentialsStatus = credentialsStatus
    self.polishContextWindowMinutes = polishContextWindowMinutes
    self.llmDefaultContextWindowMinutes = llmDefaultContextWindowMinutes
  }

  init(from decoder: Decoder) throws {
    let c = try decoder.container(keyedBy: CodingKeys.self)
    developerMode = try c.decode(Bool.self, forKey: .developerMode)
    preferences = try c.decode(Preferences.self, forKey: .preferences)
    polishEnabled = try c.decode(Bool.self, forKey: .polishEnabled)
    channels = try c.decode(Channels.self, forKey: .channels)
    active = try c.decode(Active.self, forKey: .active)
    providerDescriptors = try c.decode([DeveloperProvider].self, forKey: .providerDescriptors)
    omniConfigurations = try c.decode([DeveloperChannel].self, forKey: .omniConfigurations)
    credentialsStatus = try c.decode(Credentials.self, forKey: .credentialsStatus)
    polishContextWindowMinutes = try c.decodeIfPresent(Int.self, forKey: .polishContextWindowMinutes)
    llmDefaultContextWindowMinutes = try c.decodeIfPresent([String: Int].self, forKey: .llmDefaultContextWindowMinutes) ?? [:]
  }

  func defaultPolishContextWindowMinutes(for providerType: String) -> Int? {
    llmDefaultContextWindowMinutes[providerType.trimmingCharacters(in: .whitespacesAndNewlines)]
  }

  var isOmni: Bool {
    preferences.multimodalPipelineEnabled || preferences.pipelineMode == "multimodal"
  }

  var activeASR: DeveloperChannel? {
    let id = active.asr.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !id.isEmpty else { return nil }
    return channels.asr.first { $0.id == id && $0.isEnabled }
  }

  var activeLLM: DeveloperChannel? {
    let id = active.llm.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !id.isEmpty else { return nil }
    return channels.llm.first { $0.id == id && $0.isEnabled }
  }

  var activeOmni: DeveloperChannel? {
    let id = active.omni.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !id.isEmpty else { return nil }
    return omniConfigurations.first { $0.id == id && $0.isEnabled }
  }

  /// Protocol of the active ASR channel. Falls back to `active.asr` only when no channel
  /// rows exist at all (legacy payload without channel metadata).
  var activeASRProviderType: String? {
    guard !isOmni else { return nil }
    let id = active.asr.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !id.isEmpty else { return nil }
    if let channel = channels.asr.first(where: { $0.id == id }) {
      return channel.isEnabled ? channel.providerType : nil
    }
    return channels.asr.isEmpty ? id : nil
  }

  var activeLocalSpeechEngine: LocalSpeechEngineKind? {
    guard let providerType = activeASRProviderType?.trimmingCharacters(in: .whitespacesAndNewlines),
          !providerType.isEmpty else {
      return nil
    }
    return LocalSpeechEngineKind.from(providerID: providerType)
  }

  func asrChannelID(for localEngine: LocalSpeechEngineKind) -> String {
    if let enabled = channels.asr.first(where: { $0.isEnabled && $0.localSpeechEngine == localEngine }) {
      return enabled.id
    }
    if let any = channels.asr.first(where: { $0.localSpeechEngine == localEngine }) {
      return any.id
    }
    return localEngine.providerID
  }

  var effectiveActiveProvider: DeveloperChannel? {
    isOmni ? activeOmni : activeASR
  }

  var canPolish: Bool {
    if isOmni {
      return activeOmni != nil && credentialsStatus.omniConfigured
    }
    return activeLLM != nil && credentialsStatus.llmConfigured
  }

  var canTranslate: Bool {
    canPolish
  }

  static let fallbackDefault = DeveloperConfiguration(
    developerMode: false,
    preferences: Preferences(pipelineMode: "traditional", multimodalPipelineEnabled: false),
    polishEnabled: false,
    channels: Channels(
      asr: [
        DeveloperChannel(id: "apple-speech", kind: .asr, providerType: "apple-speech", name: "Apple Speech · 系统", model: "speech-analyzer", hasAPIKey: true, supported: true, isLocal: true),
        DeveloperChannel(id: "ios-sensevoice", kind: .asr, providerType: "ios-sensevoice", name: "SenseVoice Small · 本地", model: "sensevoice-small-int8", hasAPIKey: true, supported: true, isLocal: true),
      ],
      llm: []
    ),
    active: Active(asr: "apple-speech", llm: "", omni: ""),
    providerDescriptors: [
      DeveloperProvider(kind: "asr", providerType: "apple-speech", labelKey: nil, defaultEndpoint: nil, defaultModel: "speech-analyzer", staticModels: ["speech-analyzer"], supported: true),
      DeveloperProvider(kind: "asr", providerType: "ios-sensevoice", labelKey: nil, defaultEndpoint: nil, defaultModel: "sensevoice-small-int8", staticModels: ["sensevoice-small-int8"], supported: true),
      DeveloperProvider(kind: "asr", providerType: "whisper", labelKey: nil, defaultEndpoint: "https://api.openai.com/v1", defaultModel: "gpt-4o-mini-transcribe", staticModels: ["gpt-4o-mini-transcribe", "gpt-4o-transcribe", "whisper-1"], supported: true),
      DeveloperProvider(kind: "asr", providerType: "bailian-qwen3-realtime", labelKey: nil, defaultEndpoint: "wss://dashscope.aliyuncs.com/api-ws/v1/realtime", defaultModel: "qwen3-asr-flash-realtime", staticModels: ["qwen3-asr-flash-realtime", "fun-asr-realtime"], supported: true),
      DeveloperProvider(kind: "asr", providerType: "volcengine", labelKey: nil, defaultEndpoint: "https://openspeech.bytedance.com", defaultModel: "bigmodel", staticModels: ["bigmodel"], supported: true),
      DeveloperProvider(kind: "asr", providerType: "openai-compatible", labelKey: nil, defaultEndpoint: "https://api.openai.com/v1", defaultModel: "whisper-1", staticModels: nil, supported: true),
      DeveloperProvider(kind: "llm", providerType: "openai", labelKey: nil, defaultEndpoint: "https://api.openai.com/v1", defaultModel: "gpt-4o", staticModels: ["gpt-4o", "gpt-4o-mini", "gpt-4.1-nano"], supported: true),
      DeveloperProvider(kind: "llm", providerType: "deepseek", labelKey: nil, defaultEndpoint: "https://api.deepseek.com/v1", defaultModel: "deepseek-chat", staticModels: ["deepseek-chat", "deepseek-flash"], supported: true),
      DeveloperProvider(kind: "llm", providerType: "gemini", labelKey: nil, defaultEndpoint: "https://generativelanguage.googleapis.com/v1beta", defaultModel: "gemini-2.5-flash", staticModels: ["gemini-2.5-flash", "gemini-2.5-flash-lite"], supported: true),
      DeveloperProvider(kind: "llm", providerType: "alibabaCoding", labelKey: nil, defaultEndpoint: "https://dashscope.aliyuncs.com/compatible-mode/v1", defaultModel: "qwen-turbo", staticModels: ["qwen-turbo", "qwen-plus", "qwen3-32b"], supported: true),
      DeveloperProvider(kind: "llm", providerType: "custom", labelKey: nil, defaultEndpoint: "https://api.openai.com/v1", defaultModel: "", staticModels: nil, supported: true),
      DeveloperProvider(kind: "llm", providerType: "custom_responses", labelKey: nil, defaultEndpoint: "https://api.openai.com/v1", defaultModel: "", staticModels: nil, supported: true),
      DeveloperProvider(kind: "llm", providerType: "custom_messages", labelKey: nil, defaultEndpoint: "https://api.anthropic.com/v1", defaultModel: "", staticModels: nil, supported: true),
      DeveloperProvider(kind: "omni", providerType: "openai-realtime", labelKey: nil, defaultEndpoint: "wss://api.openai.com/v1/realtime", defaultModel: "gpt-realtime-2.1-mini", staticModels: ["gpt-realtime-2.1-mini", "gpt-realtime-2.1"], supported: true),
      DeveloperProvider(kind: "omni", providerType: "dashscope-realtime", labelKey: nil, defaultEndpoint: "wss://dashscope.aliyuncs.com/api-ws/v1/realtime", defaultModel: "qwen3.5-omni-flash-realtime", staticModels: ["qwen3.5-omni-flash-realtime", "qwen3.5-omni-plus-realtime", "qwen3.8-omni-flash-realtime"], supported: true),
      DeveloperProvider(kind: "omni", providerType: "dashscope-omni", labelKey: nil, defaultEndpoint: "https://dashscope.aliyuncs.com/compatible-mode/v1", defaultModel: "qwen3-omni-flash", staticModels: ["qwen3-omni-flash", "qwen-omni-turbo"], supported: true),
      DeveloperProvider(kind: "omni", providerType: "gemini", labelKey: nil, defaultEndpoint: "https://generativelanguage.googleapis.com/v1beta", defaultModel: "gemini-2.5-flash", staticModels: ["gemini-2.5-flash"], supported: true),
      DeveloperProvider(kind: "omni", providerType: "custom", labelKey: nil, defaultEndpoint: "https://api.openai.com/v1", defaultModel: "", staticModels: nil, supported: true),
    ],
    omniConfigurations: [],
    credentialsStatus: Credentials(asrConfigured: true, llmConfigured: false, omniConfigured: false)
  )
}

nonisolated struct ChannelTestResult: Codable, Equatable, Sendable {
  let ok: Bool
  let latencyMs: UInt64?
  let message: String?
  let detail: String?

  var summary: String {
    if ok {
      if let latencyMs {
        return "连接成功 (\(latencyMs) ms)"
      }
      return message ?? "连接成功"
    }
    return message ?? detail ?? "连接失败"
  }
}

nonisolated struct ChannelModelsResult: Codable, Equatable, Sendable {
  let models: [String]
}
