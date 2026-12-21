import Foundation
/// Translates common Rust `CoreHost` English error messages into concise Chinese UI copy
/// so raw backend strings never leak into user-facing toasts or banners.
nonisolated func localizedCoreErrorMessage(_ raw: String) -> String {
  let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
  guard !trimmed.isEmpty else { return "核心请求未成功" }
  let lower = trimmed.lowercased()

  if lower.contains("translation requires a configured llm or omni provider") {
    return "请先在开发者模式中配置润色或全模态模型"
  }
  if lower.contains("history entry not found") {
    return "未找到该条记录"
  }
  if lower.contains("vocabulary entry not found") {
    return "未找到该词条"
  }
  if lower.contains("duplicate_vocabulary") || lower.contains("phrase already exists") {
    return "词典中已存在相同词条"
  }
  if lower.contains("audio recording is not available") {
    return "该记录没有可用的录音文件"
  }
  if lower.contains("staged audio must contain non-empty") {
    return "未检测到有效语音，请重试"
  }
  if lower.contains("timed out") || lower.contains("timeout") {
    return "请求超时，请稍后重试"
  }
  if lower.contains("offline")
    || lower.contains("dns error")
    || lower.contains("error sending request")
    || lower.contains("connection refused")
    || lower.contains("connection reset")
    || lower.contains("failed to lookup address")
    || lower.contains("network is unreachable")
  {
    return "网络连接失败，请检查网络后重试"
  }
  if lower.contains("sync restore is active") {
    return "正在恢复云端数据，请稍后重试"
  }
  if lower.contains("unauthorized") || lower.contains("invalid api key") {
    return "认证失败，请检查账号或 API Key 配置"
  }
  return trimmed
}

nonisolated struct CoreBridgeError: Error, LocalizedError, Equatable, Sendable {
  let code: String
  let message: String

  var errorDescription: String? {
    let raw = message.isEmpty ? code : message
    return localizedCoreErrorMessage(raw)
  }
}

/// Async event emitted by `CoreHost` (`{"kind":"event","event":"...","payload":...}`).
nonisolated struct CoreHostEvent: Sendable {
  let name: String
  let payloadData: Data

  func decodePayload<T: Decodable>(_ type: T.Type) throws -> T {
    try JSONDecoder().decode(type, from: payloadData)
  }
}
