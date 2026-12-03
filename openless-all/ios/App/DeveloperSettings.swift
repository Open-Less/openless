import Combine
import Foundation

struct DeveloperConfiguration: Decodable {
  struct Preferences: Decodable { let pipelineMode: String; let multimodalPipelineEnabled: Bool }
  struct Channels: Decodable { let asr: [DeveloperChannel]; let llm: [DeveloperChannel] }
  struct Active: Decodable { let asr: String; let llm: String; let omni: String }
  struct Credentials: Decodable { let asrConfigured: Bool; let llmConfigured: Bool; let omniConfigured: Bool }
  let developerMode: Bool
  let preferences: Preferences
  let polishEnabled: Bool
  let channels: Channels
  let active: Active
  let providerDescriptors: [DeveloperProvider]
  let omniConfigurations: [DeveloperChannel]
  let credentialsStatus: Credentials
  var isOmni: Bool { preferences.multimodalPipelineEnabled && preferences.pipelineMode == "multimodal" }
  var activeASR: DeveloperChannel? { channels.asr.first { $0.id == active.asr } }
  var activeLLM: DeveloperChannel? { channels.llm.first { $0.id == active.llm } }
  var activeOmni: DeveloperChannel? { omniConfigurations.first { $0.id == active.omni } }
}
struct DeveloperProvider: Decodable, Identifiable, Hashable {
  let kind: String
  let providerType: String
  let labelKey: String
  let defaultEndpoint: String?
  let defaultModel: String?
  let staticModels: [String]?
  let supported: Bool
  var id: String { kind + ":" + providerType }
  var title: String {
    switch providerType {
    case "ios-sensevoice": "SenseVoice Small · 本地"
    case "apple-speech": "Apple Speech · 系统"
    case "custom", "openai-compatible": "自定义兼容 API"
    case "custom_responses": "自定义 Responses API"
    case "custom_messages": "自定义 Messages API"
    case "volcengine": "火山引擎"
    case "bailian", "dashscope-omni": "阿里云百炼"
    case "openai": "OpenAI"
    case "gemini": "Google Gemini"
    case "deepseek": "DeepSeek"
    default: providerType
    }
  }
}
struct DeveloperChannel: Decodable, Identifiable {
  let id: String
  let providerType: String
  let name: String?
  let endpoint: String
  let model: String
  let hasAPIKey: Bool
  let supported: Bool?
  var title: String { name.flatMap { $0.isEmpty ? nil : $0 } ?? providerType }
}

@MainActor final class DeveloperSettings: ObservableObject {
  private weak var core: CoreBridge?
  private var refreshRevision = 0
  private var refreshing = false
  @Published var configuration: DeveloperConfiguration?
  @Published var busy = false
  @Published var error: String?
  var onConfigurationChange: ((Bool) -> Void)?
  func connect(_ core: CoreBridge?) {
    guard self.core !== core else { return }
    self.core = core
    refreshRevision &+= 1
    refreshing = false
    configuration = nil
    error = nil
  }
  func refresh(afterMutation: Bool = false) async {
    guard core != nil else { return }
    guard afterMutation || (!refreshing && !busy) else { return }
    refreshRevision &+= 1
    let revision = refreshRevision
    refreshing = true
    defer { if refreshRevision == revision { refreshing = false } }
    do {
      let next: DeveloperConfiguration = try await request(["action": "snapshot"])
      guard refreshRevision == revision else { return }
      configuration = next
      error = nil
    } catch is CancellationError {
    } catch {
      guard refreshRevision == revision else { return }
      self.error = error.localizedDescription
    }
  }
  private func request<T: Decodable>(_ action: [String: Any]) async throws -> T {
    guard let core else { throw DeveloperError.unavailable }
    let data = try await core.control(action)
    guard self.core === core else { throw CancellationError() }
    return try JSONDecoder().decode(T.self, from: data)
  }
  @discardableResult
  func perform(_ action: [String: Any], changesRuntime: Bool = true) async -> Bool {
    await performReturningData(action, changesRuntime: changesRuntime) != nil
  }

  func performReturningData(_ action: [String: Any], changesRuntime: Bool = true) async -> Data? {
    guard !busy else { return nil }
    let affectsSpeech = changesRuntime && Self.affectsSpeechPreparation(action, currentPipeline: configuration?.preferences.pipelineMode)
    busy = true; error = nil
    defer { busy = false }
    let resultData: Data
    do {
      guard let core else { throw DeveloperError.unavailable }
      resultData = try await core.control(action)
    } catch {
      let message = error.localizedDescription
      await refresh(afterMutation: true)
      if changesRuntime { onConfigurationChange?(affectsSpeech) }
      self.error = "配置可能部分保存，请核对刷新后的状态。\n" + message
      return nil
    }
    await refresh(afterMutation: true)
    if changesRuntime { onConfigurationChange?(affectsSpeech) }
    return resultData
  }
  nonisolated static func affectsSpeechPreparation(_ action: [String: Any], currentPipeline: String?) -> Bool {
    if let kind = action["kind"] as? String { return kind != "llm" }
    if action["action"] as? String == "updateSettings" {
      return action["pipelineMode"] as? String != currentPipeline
    }
    return true
  }
  func models(
    kind: String,
    channelID: String?,
    providerType: String? = nil,
    endpoint: String? = nil,
    model: String? = nil,
    apiKey: String? = nil
  ) async -> [String] {
    struct Models: Decodable { let models: [String] }
    error = nil
    var payload: [String: Any] = ["action": "listModels", "kind": kind]
    if let channelID, !channelID.isEmpty { payload["channelID"] = channelID }
    if let providerType, !providerType.isEmpty { payload["providerType"] = providerType }
    if let endpoint { payload["endpoint"] = endpoint }
    if let model { payload["model"] = model }
    if let apiKey, !apiKey.isEmpty { payload["apiKey"] = apiKey }
    do {
      let result: Models = try await request(payload)
      return result.models
    } catch { self.error = error.localizedDescription; return [] }
  }
  func validate(
    kind: String,
    channelID: String?,
    providerType: String? = nil,
    endpoint: String? = nil,
    model: String? = nil,
    apiKey: String? = nil
  ) async -> Bool {
    struct Check: Decodable { let ok: Bool }
    error = nil
    var payload: [String: Any] = ["action": "validate", "kind": kind]
    if let channelID, !channelID.isEmpty { payload["channelID"] = channelID }
    if let providerType, !providerType.isEmpty { payload["providerType"] = providerType }
    if let endpoint { payload["endpoint"] = endpoint }
    if let model { payload["model"] = model }
    if let apiKey, !apiKey.isEmpty { payload["apiKey"] = apiKey }
    do {
      let result: Check = try await request(payload)
      if !result.ok { error = "验证未通过，请检查已保存的配置。" }
      return result.ok
    } catch { self.error = error.localizedDescription; return false }
  }
}
enum DeveloperError: Error, LocalizedError {
  case unavailable, timedOut, rejected(String)
  var errorDescription: String? {
    switch self {
    case .unavailable: "共享核心未就绪，请稍后重试。"
    case .timedOut: "提供商请求超时，请检查地址、模型与网络。"
    case .rejected(let message): message
    }
  }
}
