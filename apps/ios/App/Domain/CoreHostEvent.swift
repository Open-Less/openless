import Foundation

/// Allowlisted structured correction-rule validation metadata forwarded by `ios-host`.
nonisolated struct CorrectionRuleErrorDetails: Equatable, Sendable {
  let reason: String?
  let position: Int?
  let reference: String?
  let hint: String?
  let captureCount: Int?
  let limit: Int?
  let detail: String?

  init(
    reason: String? = nil,
    position: Int? = nil,
    reference: String? = nil,
    hint: String? = nil,
    captureCount: Int? = nil,
    limit: Int? = nil,
    detail: String? = nil
  ) {
    self.reason = reason
    self.position = position
    self.reference = reference
    self.hint = hint
    self.captureCount = captureCount
    self.limit = limit
    self.detail = detail
  }

  static func parse(from rawObject: Any?) -> Self? {
    guard let dict = rawObject as? [String: Any],
          (dict["kind"] as? String) == "correction_rule"
    else {
      return nil
    }
    func nonEmptyString(_ key: String) -> String? {
      guard let value = (dict[key] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines),
            !value.isEmpty
      else { return nil }
      return value
    }
    func nonNegativeInt(_ key: String) -> Int? {
      guard let number = dict[key] as? NSNumber,
            CFGetTypeID(number) != CFBooleanGetTypeID()
      else { return nil }
      let value = number.doubleValue
      guard value.isFinite, value >= 0, value.rounded(.towardZero) == value else { return nil }
      return Int(exactly: value)
    }
    let parsed = Self(
      reason: nonEmptyString("reason"),
      position: nonNegativeInt("position"),
      reference: nonEmptyString("reference"),
      hint: nonEmptyString("hint"),
      captureCount: nonNegativeInt("captureCount"),
      limit: nonNegativeInt("limit"),
      detail: nonEmptyString("detail")
    )
    guard parsed.reason != nil
      || parsed.position != nil
      || parsed.reference != nil
      || parsed.hint != nil
      || parsed.captureCount != nil
      || parsed.limit != nil
      || parsed.detail != nil
    else {
      return nil
    }
    return parsed
  }
}

/// Maps allowlisted `ProviderFailure` snake_case codes to bilingual polish-fallback copy.
nonisolated enum ProviderFailureMessage {
  static var generic: String {
    NSLocalizedString("润色未完成，原文已保留", comment: "")
  }

  static func specific(for raw: String?) -> String? {
    guard let code = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !code.isEmpty else {
      return nil
    }
    switch code {
    case "reasoning_no_text":
      return NSLocalizedString("模型仅返回思考内容，未输出正文，原文已保留。请调高输出上限、关闭思考或更换模型。", comment: "")
    case "response_incomplete":
      return NSLocalizedString("模型返回不完整，原文已保留。请稍后重试或检查输出上限。", comment: "")
    case "auth_failed":
      return NSLocalizedString("鉴权失败或无权限，原文已保留。请检查 API Key、权限与接口地址。", comment: "")
    case "quota_exhausted":
      return NSLocalizedString("账户余额或配额不足，原文已保留。请在服务商控制台确认额度。", comment: "")
    case "model_invalid":
      return NSLocalizedString("模型名称无效或不受支持，原文已保留。请检查模型 ID 拼写与大小写。", comment: "")
    case "network":
      return NSLocalizedString("网络连接失败，原文已保留。请检查网络后重试。", comment: "")
    case "timeout":
      return NSLocalizedString("请求超时，原文已保留。请稍后重试。", comment: "")
    case "rate_limited":
      return NSLocalizedString("请求过于频繁或触发限流，原文已保留。请稍后重试。", comment: "")
    case "endpoint_not_found":
      return NSLocalizedString("接口地址不可用或返回重定向，原文已保留。请检查接口路径。", comment: "")
    case "context_too_large":
      return NSLocalizedString("内容超出模型上下文上限，原文已保留。请缩短输入或更换模型。", comment: "")
    case "bad_request":
      return NSLocalizedString("请求参数不被服务商接受，原文已保留。请检查模型、协议和参数配置。", comment: "")
    case "channel_not_configured":
      return NSLocalizedString("未找到可用的模型渠道配置，原文已保留。请前往开发者模式检查配置。", comment: "")
    default:
      return nil
    }
  }

  static func localized(for raw: String?) -> String {
    specific(for: raw) ?? generic
  }
}

/// Translates common Rust `CoreHost` errors into concise UI copy using structured
/// `code` / `details` first, with safe fallbacks for legacy unstructured errors.
nonisolated func localizedCoreErrorMessage(_ raw: String) -> String {
  localizedCoreErrorMessage(code: nil, raw: raw, details: nil)
}

nonisolated func localizedCoreErrorMessage(
  code: String? = nil,
  raw: String,
  details: CorrectionRuleErrorDetails? = nil
) -> String {
  let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
  let lower = trimmed.lowercased()
  if let correctionMessage = localizedCorrectionRuleError(code: code, lower: lower, details: details) {
    return correctionMessage
  }
  guard !trimmed.isEmpty else {
    if let code = code?.trimmingCharacters(in: .whitespacesAndNewlines), !code.isEmpty {
      return code
    }
    return "核心请求未成功"
  }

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

private nonisolated func localizedCorrectionRuleError(
  code: String?,
  lower: String,
  details: CorrectionRuleErrorDetails?
) -> String? {
  func lookup(_ key: String) -> String? {
    switch key {
    case "empty_pattern", "correction rule pattern is empty", "pattern is required":
      return NSLocalizedString("请输入纠错匹配内容", comment: "")
    case "empty_regex", "regex pattern is empty":
      return NSLocalizedString("请输入正则表达式", comment: "")
    case "replacement is required":
      return NSLocalizedString("请输入纠错替换内容", comment: "")
    case "isregex must be a boolean":
      return NSLocalizedString("正则模式参数无效", comment: "")
    case "correction rule not found":
      return NSLocalizedString("未找到该纠错规则", comment: "")
    case "unsupported_num_wildcard", "unsupported correction rule syntax":
      return NSLocalizedString("仅支持字面替换，或一个 {num} 数字通配规则（例如 {num}粒 → {num}例）", comment: "")
    case "unclosed_replacement_ref", "replacement contains an unclosed '${...}' reference; use '$$' for a literal '$'":
      return NSLocalizedString("替换文本中的 '${...}' 引用未闭合（字面 $ 请写 $$）", comment: "")
    case "invalid_replacement_ref", "replacement contains an empty '${}' reference; use '$$' for a literal '$'":
      return NSLocalizedString("替换文本包含空的 '${}' 引用（字面 $ 请写 $$）", comment: "")
    case "pattern_too_long", "regex pattern is too long":
      if let limit = details?.limit {
        return String(format: NSLocalizedString("正则规则过长（最多 %@ 字节）", comment: ""), String(limit))
      }
      return NSLocalizedString("正则规则过长", comment: "")
    case "replacement_too_long", "regex replacement is too long":
      if let limit = details?.limit {
        return String(format: NSLocalizedString("正则替换文本过长（最多 %@ 字节）", comment: ""), String(limit))
      }
      return NSLocalizedString("正则替换文本过长", comment: "")
    case "regex_too_complex", "regex exceeds complexity limit":
      if let limit = details?.limit {
        return String(format: NSLocalizedString("正则规则过于复杂（超过 %@ 字节）", comment: ""), String(limit))
      }
      if let detail = details?.detail {
        return String(format: NSLocalizedString("正则规则无效：%@", comment: ""), detail)
      }
      return NSLocalizedString("正则规则过于复杂", comment: "")
    case "invalid_regex", "invalid regex pattern":
      if let detail = details?.detail {
        return String(format: NSLocalizedString("正则规则无效：%@", comment: ""), detail)
      }
      return NSLocalizedString("正则规则无效", comment: "")
    case "capture_index_out_of_range", "replacement capture index is out of range":
      if let reference = details?.reference, let count = details?.captureCount {
        return String(
          format: NSLocalizedString("替换引用 %@ 超出范围（当前正则有 %@ 个捕获组；$0 表示完整匹配，字面 $ 请写 $$）", comment: ""),
          reference,
          String(count)
        )
      }
      return NSLocalizedString("替换捕获组编号超出范围", comment: "")
    case "unknown_capture_group", "replacement references an unknown capture group":
      if let reference = details?.reference, let hint = details?.hint {
        return String(
          format: NSLocalizedString("替换引用了不存在的捕获组 %@；你是否想写 %@？", comment: ""),
          reference,
          hint
        )
      }
      if let reference = details?.reference {
        return String(
          format: NSLocalizedString("替换引用了不存在的捕获组 %@（字面 $ 请写 $$）", comment: ""),
          reference
        )
      }
      return NSLocalizedString("替换引用了不存在的捕获组", comment: "")
    default:
      return nil
    }
  }

  let primary = details?.reason?.lowercased()
    ?? code?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    ?? lower
  if let matched = lookup(primary) {
    return matched
  }
  return primary == lower ? nil : lookup(lower)
}

nonisolated struct CoreBridgeError: Error, LocalizedError, Equatable, Sendable {
  let code: String
  let message: String
  let details: CorrectionRuleErrorDetails?

  init(
    code: String,
    message: String,
    details: CorrectionRuleErrorDetails? = nil
  ) {
    self.code = code
    self.message = message
    self.details = details
  }

  var errorDescription: String? {
    localizedCoreErrorMessage(code: code, raw: message, details: details)
  }

  static func fromResponse(_ object: [String: Any]) -> Self {
    let trimmedCode = (object["code"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines)
    let code = (trimmedCode?.isEmpty == false) ? trimmedCode! : "core_error"
    let rawMessage = (object["error"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    return Self(
      code: code,
      message: rawMessage.isEmpty ? code : rawMessage,
      details: CorrectionRuleErrorDetails.parse(from: object["details"])
    )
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
