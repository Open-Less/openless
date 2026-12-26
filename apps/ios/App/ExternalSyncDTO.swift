import Foundation

// MARK: - External Object-Store E2EE Sync DTOs (WebDAV / S3 / GitHub Private Repo / Azure)

nonisolated enum ExternalSyncProvider: String, CaseIterable, Identifiable, Codable, Equatable, Sendable {
  case webDav = "web_dav"
  case s3 = "s3"
  case gitHub = "git_hub"
  case azure = "azure"

  var id: Self { self }

  var displayTitle: String {
    switch self {
    case .webDav: return NSLocalizedString("WebDAV", comment: "")
    case .s3: return NSLocalizedString("S3 对象存储", comment: "")
    case .gitHub: return NSLocalizedString("GitHub 私有仓库", comment: "")
    case .azure: return NSLocalizedString("Azure Blob", comment: "")
    }
  }

  var endpointLabel: String {
    switch self {
    case .webDav: return NSLocalizedString("HTTPS 文件地址", comment: "")
    case .s3: return NSLocalizedString("HTTPS 对象地址", comment: "")
    case .gitHub: return NSLocalizedString("私有仓库路径", comment: "")
    case .azure: return NSLocalizedString("HTTPS Blob 地址", comment: "")
    }
  }

  var endpointPlaceholder: String {
    switch self {
    case .webDav: return "https://dav.example.com/openless/vault.enc"
    case .s3: return "https://s3.us-east-1.amazonaws.com/bucket/vault.enc"
    case .gitHub: return "owner/repo/sync/vault.enc"
    case .azure: return "https://account.blob.core.windows.net/container/vault.enc"
    }
  }

  var usernameLabel: String? {
    switch self {
    case .webDav: return NSLocalizedString("用户名", comment: "")
    case .s3: return NSLocalizedString("Access Key ID", comment: "")
    case .gitHub, .azure: return nil
    }
  }

  var secretLabel: String {
    switch self {
    case .webDav: return NSLocalizedString("应用密码", comment: "")
    case .s3: return NSLocalizedString("Secret Access Key", comment: "")
    case .gitHub: return NSLocalizedString("Contents 读写 PAT", comment: "")
    case .azure: return NSLocalizedString("SAS 令牌", comment: "")
    }
  }

  var configurationHint: String {
    switch self {
    case .webDav:
      return NSLocalizedString("填写完整 HTTPS 文件 URL、用户名与应用密码。", comment: "")
    case .s3:
      return NSLocalizedString("填写完整 HTTPS 对象 URL、Access Key ID、Secret、区域及可选 Session Token。", comment: "")
    case .gitHub:
      return NSLocalizedString("填写 owner/repo/path、分支与独立的最小权限 Contents 读写 PAT；与风格市场 GitHub 登录完全独立。", comment: "")
    case .azure:
      return NSLocalizedString("填写不含查询参数的完整 HTTPS Blob URL 与独立 SAS 令牌。", comment: "")
    }
  }
}

nonisolated struct ExternalSyncConfig: Codable, Equatable, Sendable, CustomStringConvertible, CustomDebugStringConvertible {
  let provider: ExternalSyncProvider
  let endpoint: String
  let username: String
  let secret: String
  let region: String
  let branch: String
  let sessionToken: String

  private enum CodingKeys: String, CodingKey {
    case provider
    case endpoint
    case username
    case secret
    case region
    case branch
    case sessionToken = "session_token"
  }

  init(
    provider: ExternalSyncProvider,
    endpoint: String,
    username: String = "",
    secret: String,
    region: String = "",
    branch: String = "",
    sessionToken: String = ""
  ) {
    self.provider = provider
    self.endpoint = endpoint
    self.username = username
    self.secret = secret
    self.region = region
    self.branch = branch
    self.sessionToken = sessionToken
  }

  var description: String {
    "ExternalSyncConfig(provider: \(provider.rawValue), endpoint: [redacted], secret: [redacted])"
  }

  var debugDescription: String { description }

  /// Advisory local validation mirroring Core's `object_store` rules without echoing sensitive inputs.
  func validationErrorMessage() -> String? {
    let trimmedEndpoint = endpoint.trimmingCharacters(in: .whitespacesAndNewlines)
    if trimmedEndpoint.isEmpty || endpoint != trimmedEndpoint {
      return NSLocalizedString("请填写有效的目标地址，且首尾不要包含空格。", comment: "")
    }
    if trimmedEndpoint.utf8.count > 8192
      || trimmedEndpoint.contains("\\")
      || trimmedEndpoint.contains("?")
      || trimmedEndpoint.contains("#")
      || trimmedEndpoint.unicodeScalars.contains(where: { $0.value < 0x20 || $0.value == 0x7F })
    {
      return NSLocalizedString("目标地址不安全，仅支持无查询参数的 HTTPS 地址及私库路径。", comment: "")
    }
    if secret.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
      return NSLocalizedString("请填写必要的访问凭据。", comment: "")
    }

    switch provider {
    case .gitHub:
      let parts = trimmedEndpoint.split(separator: "/", omittingEmptySubsequences: false).map(String.init)
      guard parts.count >= 3,
            parts.allSatisfy({ !$0.isEmpty && $0 != "." && $0 != ".." })
      else {
        return NSLocalizedString("GitHub 路径格式应为 owner/repo/path。", comment: "")
      }
      let owner = parts[0]
      let repo = parts[1]
      let validRepoChars: (String) -> Bool = { text in
        text.utf8.allSatisfy { b in
          (48...57).contains(b) || (65...90).contains(b) || (97...122).contains(b) || b == 45 || b == 95 || b == 46
        }
      }
      guard validRepoChars(owner), validRepoChars(repo) else {
        return NSLocalizedString("GitHub 路径格式应为 owner/repo/path。", comment: "")
      }
      let trimmedBranch = branch.trimmingCharacters(in: .whitespacesAndNewlines)
      guard !trimmedBranch.isEmpty,
            trimmedBranch == branch,
            !trimmedBranch.hasPrefix("-"),
            !trimmedBranch.hasSuffix("."),
            !trimmedBranch.contains(".."),
            !trimmedBranch.contains("@{"),
            !trimmedBranch.contains(" "),
            !trimmedBranch.contains(where: { "~^:?*[\\".contains($0) }),
            trimmedBranch.split(separator: "/", omittingEmptySubsequences: false).allSatisfy({
              !$0.isEmpty && !$0.hasPrefix(".") && !$0.hasSuffix(".lock")
            })
      else {
        return NSLocalizedString("请填写有效的 GitHub 分支名。", comment: "")
      }
      return nil

    case .webDav, .s3, .azure:
      guard let url = URL(string: trimmedEndpoint),
            url.scheme?.lowercased() == "https",
            let host = url.host, !host.isEmpty,
            url.user == nil,
            url.password == nil,
            !trimmedEndpoint.hasSuffix("/")
      else {
        return NSLocalizedString("目标地址必须是完整 HTTPS 文件 URL，且不能包含账号信息或以 / 结尾。", comment: "")
      }
      if provider == .webDav {
        if username.isEmpty || username.contains(":") {
          return NSLocalizedString("请填写有效的 WebDAV 用户名（不能包含冒号）。", comment: "")
        }
      } else if provider == .s3 {
        let validKey = !username.isEmpty && username.utf8.allSatisfy { b in
          (48...57).contains(b) || (65...90).contains(b) || (97...122).contains(b) || b == 45 || b == 95 || b == 46
        }
        if !validKey {
          return NSLocalizedString("请填写有效的 S3 Access Key ID。", comment: "")
        }
        let validRegion = region.utf8.allSatisfy { b in
          (48...57).contains(b) || (65...90).contains(b) || (97...122).contains(b) || b == 45
        }
        if !validRegion {
          return NSLocalizedString("S3 区域格式无效（例如 us-east-1）。", comment: "")
        }
        let validSession = sessionToken.utf8.allSatisfy { $0 >= 0x21 && $0 <= 0x7E }
        if !validSession {
          return NSLocalizedString("S3 Session Token 包含无效字符。", comment: "")
        }
      } else if provider == .azure {
        let sas = secret.hasPrefix("?") ? String(secret.dropFirst()) : secret
        let hasSig = sas.split(separator: "&").contains { $0.hasPrefix("sig=") && $0.count > 4 }
        let safeASCII = sas.utf8.allSatisfy { $0 > 32 && $0 < 127 } && !sas.contains("#")
        if !hasSig || !safeASCII {
          return NSLocalizedString("请填写有效的 Azure SAS 令牌（需包含 sig= 且不含空格或 #）。", comment: "")
        }
      }
      return nil
    }
  }

  /// Returns a normalized payload dictionary matching Core's `ExternalSyncConfig` JSON field names.
  /// Never log the returned dictionary.
  func payloadDictionary() -> [String: Any] {
    [
      "provider": provider.rawValue,
      "endpoint": endpoint,
      "username": username,
      "secret": secret,
      "region": region,
      "branch": branch,
      "session_token": sessionToken,
    ]
  }
}

nonisolated enum ExternalSyncChoice: String, CaseIterable, Codable, Equatable, Sendable {
  case local = "local"
  case remote = "remote"
}

/// Redacted conflict descriptor matching Core's `ExternalConflict` camelCase JSON.
/// Never exposes values, labels, endpoints, or credentials.
nonisolated struct ExternalSyncConflict: Codable, Identifiable, Equatable, Sendable,
  CustomStringConvertible, CustomDebugStringConvertible
{
  let id: String
  let kind: String
  let reason: String
  let sensitive: Bool
  let localMs: Int64?
  let remoteMs: Int64?

  private enum CodingKeys: String, CodingKey {
    case id
    case kind
    case reason
    case sensitive
    case localMs
    case remoteMs
  }

  init(
    id: String,
    kind: String,
    reason: String,
    sensitive: Bool = false,
    localMs: Int64? = nil,
    remoteMs: Int64? = nil
  ) {
    self.id = id
    self.kind = kind
    self.reason = reason
    self.sensitive = sensitive
    self.localMs = localMs
    self.remoteMs = remoteMs
  }

  init(from decoder: Decoder) throws {
    let c = try decoder.container(keyedBy: CodingKeys.self)
    id = try c.decode(String.self, forKey: .id)
    kind = try c.decodeIfPresent(String.self, forKey: .kind) ?? "other"
    reason = try c.decodeIfPresent(String.self, forKey: .reason) ?? "other"
    sensitive = try c.decodeIfPresent(Bool.self, forKey: .sensitive) ?? false
    localMs = try c.decodeIfPresent(Int64.self, forKey: .localMs)
    remoteMs = try c.decodeIfPresent(Int64.self, forKey: .remoteMs)
  }

  var description: String {
    "ExternalSyncConflict(kind: \(kind), reason: \(reason), sensitive: \(sensitive), id: [redacted])"
  }

  var debugDescription: String { description }
}

/// Allowlisted presentation, redaction, timestamp, and validation helpers for external conflicts.
nonisolated enum ExternalSyncConflictLabels {
  private static let maxEpochMillis: Int64 = 253_402_300_799_999

  /// Never echoes unknown raw `kind` strings.
  static func categoryTitle(for kind: String) -> String {
    switch kind {
    case "preferences", "Preferences":
      NSLocalizedString("应用偏好", comment: "")
    case "ui_preferences", "uiPreferences", "UiPreferences":
      NSLocalizedString("界面设置", comment: "")
    case "channels", "Channels":
      NSLocalizedString("服务商渠道", comment: "")
    case "provider_credentials", "providerCredentials", "ProviderCredentials":
      NSLocalizedString("API 密钥凭据", comment: "")
    case "dictionary", "Dictionary":
      NSLocalizedString("词典", comment: "")
    case "vocabulary_presets", "vocabularyPresets", "VocabularyPresets":
      NSLocalizedString("预设词库", comment: "")
    case "corrections", "Corrections":
      NSLocalizedString("自动纠错", comment: "")
    case "style_packs", "stylePacks", "StylePacks":
      NSLocalizedString("风格包", comment: "")
    case "history", "History":
      NSLocalizedString("文本历史记录", comment: "")
    case "activity", "Activity":
      NSLocalizedString("统计指标", comment: "")
    case "device_profile", "deviceProfile", "DeviceProfile":
      NSLocalizedString("设备配置档案", comment: "")
    default:
      NSLocalizedString("其他同步资料", comment: "")
    }
  }

  /// Never echoes unknown raw `reason` strings.
  static func reasonTitle(for reason: String) -> String {
    switch reason {
    case "both_modified":
      NSLocalizedString("本机和云端都修改了这项资料。", comment: "")
    case "delete_modify":
      NSLocalizedString("一端删除了这项资料，另一端进行了修改。", comment: "")
    case "no_common_baseline":
      NSLocalizedString("没有共同的同步基线，请选择要保留的一端。", comment: "")
    default:
      NSLocalizedString("请选择本机或云端版本，具体值不会展示。", comment: "")
    }
  }

  static func formattedTimestamp(_ ms: Int64?, timeZone: TimeZone = .current) -> String? {
    guard let ms, ms > 0, ms <= maxEpochMillis else { return nil }
    let date = Date(timeIntervalSince1970: Double(ms) / 1000.0)
    let formatter = DateFormatter()
    formatter.calendar = Calendar(identifier: .gregorian)
    formatter.locale = Locale(identifier: "en_US_POSIX")
    formatter.timeZone = timeZone
    formatter.dateFormat = "yyyy-MM-dd HH:mm"
    return formatter.string(from: date)
  }

  /// Sensitive items always omit timestamps even if `localMs`/`remoteMs` were populated.
  static func displayTimeText(
    for conflict: ExternalSyncConflict,
    side: ExternalSyncChoice,
    timeZone: TimeZone = .current
  ) -> String {
    if conflict.sensitive {
      return NSLocalizedString("日期/时间未知", comment: "")
    }
    let raw = side == .local ? conflict.localMs : conflict.remoteMs
    guard let formatted = formattedTimestamp(raw, timeZone: timeZone) else {
      return NSLocalizedString("日期/时间未知", comment: "")
    }
    let format = side == .local
      ? NSLocalizedString("本机时间：%@", comment: "")
      : NSLocalizedString("云端时间：%@", comment: "")
    return String(format: format, formatted)
  }

  static func conflictsAreValid(_ conflicts: [ExternalSyncConflict]) -> Bool {
    var seen = Set<String>()
    for item in conflicts {
      if item.id.isEmpty || !seen.insert(item.id).inserted {
        return false
      }
    }
    return true
  }

  /// Returns `nil` when `choices` covers every conflict ID exactly; otherwise returns an error code.
  static func validateChoices(
    conflicts: [ExternalSyncConflict],
    choices: [String: ExternalSyncChoice]
  ) -> String? {
    guard !conflicts.isEmpty, conflictsAreValid(conflicts) else {
      return "stale_review"
    }
    let expected = Set(conflicts.map(\.id))
    if choices.keys.contains(where: { !expected.contains($0) }) {
      return "stale_review"
    }
    if expected.contains(where: { choices[$0] == nil }) {
      return "sync_conflict_choice_required"
    }
    return nil
  }

  static func choiceCounts(
    conflicts: [ExternalSyncConflict],
    choices: [String: ExternalSyncChoice]
  ) -> (selected: Int, local: Int, remote: Int) {
    var local = 0
    var remote = 0
    for item in conflicts {
      switch choices[item.id] {
      case .local: local += 1
      case .remote: remote += 1
      case nil: break
      }
    }
    return (local + remote, local, remote)
  }

  static func hasStaleReview(
    current: ExternalSyncStatus?,
    review: String,
    conflicts: [ExternalSyncConflict]
  ) -> Bool {
    guard let current, !current.locked, current.review == review else {
      return true
    }
    guard conflictsAreValid(current.conflicts) else {
      return true
    }
    return current.conflicts != conflicts
  }
}

nonisolated enum ExternalSyncActiveOperation: Equatable, Sendable {
  case configure(updateCredentials: Bool)
  case unlock
  case syncNow
  case resolve
  case setEnabled(Bool)
  case disconnect
}

nonisolated struct ExternalSyncActionState: Equatable, Sendable {
  nonisolated enum StateKind: Equatable, Sendable {
    case unconfigured
    case pausing
    case busy
    case paused
    case locked
    case review
    case error
    case enabled
  }

  let state: StateKind
  let canSyncNow: Bool
  let canPause: Bool
  let canResume: Bool
  let canUpdateCredentials: Bool
  let canUnlock: Bool
  let canReview: Bool
  let canDisconnect: Bool

  static func evaluate(
    status: ExternalSyncStatus?,
    officialActive: Bool,
    localSyncFenced: Bool,
    operationInFlight: Bool,
    pausePending: Bool,
    disconnectInFlight: Bool
  ) -> ExternalSyncActionState {
    guard let status, status.isConfigured else {
      return ExternalSyncActionState(
        state: .unconfigured,
        canSyncNow: false,
        canPause: false,
        canResume: false,
        canUpdateCredentials: false,
        canUnlock: false,
        canReview: false,
        canDisconnect: false
      )
    }
    let busy = operationInFlight || pausePending || status.busy
    let state: StateKind
    if pausePending {
      state = .pausing
    } else if busy {
      state = .busy
    } else if !status.enabled {
      state = .paused
    } else if status.locked {
      state = .locked
    } else if status.needsReview {
      state = .review
    } else if status.hasError {
      state = .error
    } else {
      state = .enabled
    }
    return ExternalSyncActionState(
      state: state,
      canSyncNow: !busy && status.enabled && !status.locked && !status.needsReview && !localSyncFenced,
      // Core registers stop before waiting on the transfer lock.
      canPause: status.enabled && !pausePending && !disconnectInFlight,
      canResume: !busy && !status.enabled && !officialActive && !localSyncFenced,
      canUpdateCredentials: !busy && !status.enabled && !officialActive && !localSyncFenced,
      canUnlock: !busy && status.locked && !localSyncFenced,
      canReview: !busy && !status.locked && status.needsReview && !localSyncFenced,
      canDisconnect: !busy
    )
  }
}

/// Secret-free projection matching `openless_core::cloud_sync_e2ee::ExternalSyncStatus` camelCase JSON.
nonisolated struct ExternalSyncStatus: Codable, Equatable, Sendable {
  nonisolated enum SummaryState: Equatable, Sendable {
    case unconfigured, busy, review, locked, enabled, paused, error
  }

  let provider: ExternalSyncProvider?
  let enabled: Bool
  let busy: Bool
  let locked: Bool
  let remembered: Bool
  let lastSuccess: String?
  let error: String?
  let review: String?
  let revision: String?
  let conflicts: [ExternalSyncConflict]

  private enum CodingKeys: String, CodingKey {
    case provider
    case enabled
    case busy
    case locked
    case remembered
    case lastSuccess
    case error
    case review
    case revision
    case conflicts
  }

  init(
    provider: ExternalSyncProvider? = nil,
    enabled: Bool = false,
    busy: Bool = false,
    locked: Bool = false,
    remembered: Bool = false,
    lastSuccess: String? = nil,
    error: String? = nil,
    review: String? = nil,
    revision: String? = nil,
    conflicts: [ExternalSyncConflict] = []
  ) {
    self.provider = provider
    self.enabled = enabled
    self.busy = busy
    self.locked = locked
    self.remembered = remembered
    self.lastSuccess = lastSuccess
    self.error = error
    self.review = review
    self.revision = revision
    self.conflicts = conflicts
  }

  init(from decoder: Decoder) throws {
    let c = try decoder.container(keyedBy: CodingKeys.self)
    provider = try c.decodeIfPresent(ExternalSyncProvider.self, forKey: .provider)
    enabled = try c.decodeIfPresent(Bool.self, forKey: .enabled) ?? false
    busy = try c.decodeIfPresent(Bool.self, forKey: .busy) ?? false
    locked = try c.decodeIfPresent(Bool.self, forKey: .locked) ?? false
    remembered = try c.decodeIfPresent(Bool.self, forKey: .remembered) ?? false
    lastSuccess = try c.decodeIfPresent(String.self, forKey: .lastSuccess)
    error = try c.decodeIfPresent(String.self, forKey: .error)
    review = try c.decodeIfPresent(String.self, forKey: .review)
    revision = try c.decodeIfPresent(String.self, forKey: .revision)
    conflicts = try c.decodeIfPresent([ExternalSyncConflict].self, forKey: .conflicts) ?? []
  }

  var isConfigured: Bool { provider != nil }
  var needsReview: Bool {
    guard let review else { return false }
    return !review.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
  }
  var hasError: Bool {
    guard let error else { return false }
    return !error.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
  }

  var summaryState: SummaryState {
    guard isConfigured else { return .unconfigured }
    if busy { return .busy }
    if !enabled { return .paused }
    if needsReview { return .review }
    if locked { return .locked }
    if hasError { return .error }
    return .enabled
  }
}
