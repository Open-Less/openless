import Foundation

extension Notification.Name {
  static let openlessCoreSyncStateChanged = Notification.Name("app.openless.ios.coreSyncStateChanged")
  static let openlessCoreSyncRestoreCommitted = Notification.Name("app.openless.ios.coreSyncRestoreCommitted")
  static let openlessAccountProfileCacheUpdated = Notification.Name("app.openless.ios.accountProfileCacheUpdated")
}

struct EncryptedSyncFailure: Codable, Equatable {
  let code: String
  let retryAfterSeconds: Int?
}

struct EncryptedSyncAccount: Codable, Equatable {
  let githubId: String
  let login: String
}

struct EncryptedSyncStatus: Codable, Equatable {
  enum SummaryState: Equatable {
    case disabled, locked, unlocked, syncing, conflict, error
  }

  let sequence: String
  let enabled: Bool
  let authState: String
  let keyState: String
  let syncState: String
  let account: EncryptedSyncAccount?
  let vaultId: String?
  let keyId: String?
  let localGeneration: String
  let lastSyncedLocalGeneration: String?
  let remoteRevision: String?
  let lastSuccessfulSyncAt: String?
  let pendingOperationId: String?
  let lastError: EncryptedSyncFailure?
  let recoveryRequired: Bool
  let hasCloudSnapshot: Bool?
  let taskId: String?
  let serviceOrigin: String
  let consentVersion: String?
  let backupRetentionDays: Int?

  var vaultID: String? { vaultId }
  var lastSyncedAt: String? { lastSuccessfulSyncAt }
  var isUnlocked: Bool { keyState == "unlocked" }
  var isSyncing: Bool { syncState == "syncing" }
  var needsConflictReview: Bool { syncState == "conflict" }

  var summaryState: SummaryState {
    if recoveryRequired || syncState == "failed" || syncState == "recovery_required" || syncState == "outcome_unknown" {
      return .error
    }
    switch syncState {
    case "syncing":
      return .syncing
    case "conflict":
      return .conflict
    case "unlock_required":
      return .locked
    case "ready", "pending":
      return isUnlocked ? .unlocked : .locked
    case "disabled", "sign_in_required":
      if hasCloudSnapshot == true && !isUnlocked {
        return .locked
      }
      return .disabled
    default:
      return .error
    }
  }
}

/// Account & E2EE cloud sync status projected from CoreHost.
struct AccountStatus: Codable {
  enum Authentication: Equatable {
    case signedOut, unverified, verifiedLogin(String), cachedOfflineLogin(String), unsupported
  }

  struct Account: Codable, Equatable {
    let githubID: UInt64?
    let login: String
  }

  struct Capabilities: Codable, Equatable {
    let encryptedSync: Bool?
  }

  struct Sync: Codable, Equatable {
    let available: Bool
    let reason: String?
    let allowedDocuments: [String]
    let e2ee: EncryptedSyncStatus?
    let customServerConfigured: Bool?
    let customServerOrigin: String?
    let autoSyncEnabled: Bool?
    let keyRemembered: Bool?
    let consentVersion: String?

    var vaultID: String? { e2ee?.vaultId }
    var remoteRevision: String? { e2ee?.remoteRevision }
    var lastSyncedAt: String? { e2ee?.lastSuccessfulSyncAt }
    var serviceOrigin: String? { e2ee?.serviceOrigin }
    var isCustomServerConfigured: Bool { customServerConfigured ?? false }
    var isAutoSyncEnabled: Bool { autoSyncEnabled ?? e2ee?.enabled ?? false }
    var isKeyRemembered: Bool { keyRemembered ?? false }
    var isEnabled: Bool { e2ee?.enabled ?? false }
    var summaryState: EncryptedSyncStatus.SummaryState { e2ee?.summaryState ?? .disabled }
  }

  let schemaVersion: Int
  let authState: String
  let account: Account?
  let identityState: String
  let capabilities: Capabilities?
  let sync: Sync

  var authentication: Authentication {
    if schemaVersion == 1 {
      switch (authState, identityState) {
      case ("signed_out", "unresolved") where account == nil: return .signedOut
      case ("unverified", "unresolved") where account == nil: return .unverified
      case ("signed_in", "verified_login_only"):
        guard let account, account.githubID == nil, Self.validLogin(account.login) else { return .unsupported }
        return .verifiedLogin(account.login)
      default: return .unsupported
      }
    }
    guard schemaVersion == 2, sync.e2ee != nil else { return .unsupported }
    switch (authState, identityState) {
    case ("signed_out", "unresolved") where account == nil: return .signedOut
    case ("unverified", "unresolved") where account == nil: return .unverified
    case ("signed_in", "verified_login_only"):
      guard let account, Self.validLogin(account.login) else { return .unsupported }
      return .verifiedLogin(account.login)
    case ("signed_in", "verified_identity"):
      guard let account, account.githubID != nil, Self.validLogin(account.login) else { return .unsupported }
      return .verifiedLogin(account.login)
    case ("signed_in", "cached_offline"):
      guard let account, Self.validLogin(account.login) else { return .unsupported }
      return .cachedOfflineLogin(account.login)
    default: return .unsupported
    }
  }

  var isOfflineCached: Bool {
    if case .cachedOfflineLogin = authentication { return true }
    return false
  }

  var profileLogin: String? {
    switch authentication {
    case .verifiedLogin(let login), .cachedOfflineLogin(let login):
      return login
    default:
      return nil
    }
  }

  var limitedScopeUnavailable: Bool {
    !sync.available && sync.reason == "sync_scope_unavailable"
  }

  private static func validLogin(_ login: String) -> Bool {
    !login.isEmpty && login.utf8.count <= 39 && login.utf8.allSatisfy {
      (65...90).contains($0) || (97...122).contains($0) || (48...57).contains($0) || $0 == 45
    }
  }
}

enum AccountResponseError: Error { case invalid }

struct AccountAuthorization: Decodable {
  static let trustedVerificationURL = "https://github.com/login/device"
  let authorizationSessionID: String
  let userCode: String
  let verificationURL: String
  let expiresIn: Int
  let interval: Int

  func validate() throws {
    guard let id = UUID(uuidString: authorizationSessionID),
          id.uuidString.lowercased() == authorizationSessionID,
          authorizationSessionID[authorizationSessionID.index(authorizationSessionID.startIndex, offsetBy: 14)] == "4",
          ["8", "9", "a", "b"].contains(String(authorizationSessionID[authorizationSessionID.index(authorizationSessionID.startIndex, offsetBy: 19)])),
          verificationURL == Self.trustedVerificationURL,
          !userCode.isEmpty, userCode.utf8.count <= 64,
          userCode.utf8.allSatisfy({ (65...90).contains($0) || (97...122).contains($0) || (48...57).contains($0) || $0 == 45 }),
          (1...3600).contains(expiresIn), (1...expiresIn).contains(interval)
    else { throw AccountResponseError.invalid }
  }
}

struct AccountPollResponse: Decodable {
  let status: String
  let slowDown: Bool?
}

struct AccountCancelResponse: Decodable { let cancelled: Bool }

struct EnablePreparationResponse: Decodable {
  let nextStep: String
  let sync: EncryptedSyncStatus
  let state: AccountStatus
}

struct SyncConflictItem: Decodable, Identifiable, Equatable {
  let id: String
  let kind: String
  let reason: String
}

struct SyncConflictChoice: Encodable, Equatable {
  let id: String
  let side: String
}

struct RestorePreview: Decodable, Equatable {
  let previewId: String
  let unconfirmedOperationId: String?
  let observedRevision: String
  let localGeneration: String
  let counts: [String: Int]
  let deviceSettingsToReview: [String]
  let conflicts: [SyncConflictItem]
}

struct RestorePreviewResponse: Decodable {
  let preview: RestorePreview
  let state: AccountStatus
}

enum RestoreApplyMode: String, CaseIterable {
  case merge = "merge"
  case keepLocal = "keep_local"
  case replaceLocal = "replace_local"
}

enum SyncPasswordPolicy {
  /// Advisory UI check matching Core's password policy (12-128 chars, lower/upper/digit).
  static func meetsBasicRequirements(_ password: String) -> Bool {
    let normalized = password.precomposedStringWithCanonicalMapping
    let count = normalized.count
    guard (12...128).contains(count) else { return false }
    var hasLower = false
    var hasUpper = false
    var hasDigit = false
    for scalar in normalized.unicodeScalars {
      if ("a"..."z").contains(scalar) { hasLower = true }
      else if ("A"..."Z").contains(scalar) { hasUpper = true }
      else if ("0"..."9").contains(scalar) { hasDigit = true }
    }
    return hasLower && hasUpper && hasDigit
  }
}

/// Maps only allowlisted, value-free Core E2EE reason codes to user-facing copy.
enum AccountSyncErrorCatalog {
  static func message(for code: String) -> String {
    switch code {
    case "sign_in_required": "请先登录 GitHub 或配置同步 Token。"
    case "unlock_required", "sync_documents_locked": "请先输入同步密码解锁云同步。"
    case "sync_documents_unsupported": "当前版本无法恢复此备份中的部分数据。"
    case "service_unavailable", "unsupported_protocol": "当前同步服务配置不受支持或暂不可用。"
    case "weak_password": "同步密码需 12–128 位，包含大小写字母和数字。"
    case "password_confirmation_mismatch": "两次输入的同步密码不一致。"
    case "invalid_password_or_ciphertext": "同步密码不正确，或加密数据校验未通过。"
    case "secure_storage_denied": "无法访问系统钥匙串，请检查设备权限或取消记住密钥。"
    case "revision_conflict", "cloud_deleted", "stale_preview", "sync_documents_source_changed", "stale_task":
      "云端或本机状态已更新，请刷新状态后重试。"
    case "conflict", "restore_review_required": "云端与本机存在差异，请先审阅恢复与冲突合并。"
    case "account_changed": "同步账户已变更，请刷新状态后再试。"
    case "busy", "runtime_busy": "同步任务正在执行，请稍候。"
    case "cancelled": "操作已取消。"
    case "transport_failed", "service_failed": "暂时无法连接同步服务器，请检查网络后重试。"
    case "rate_limited": "请求过于频繁，请稍后重试。"
    case "outcome_unknown": "云端同步结果待确认，请刷新或重试同步。"
    case "delete_pending_operation": "存在待确认的同步操作，暂无法删除云端备份。"
    case "delete_confirmation_required": "请先确认删除云端加密备份。"
    case "recovery_required", "local_storage_unavailable", "sync_journal_unavailable":
      "本机同步状态需要恢复，请保留本机数据后重试。"
    case "sync_restore_rolled_back": "恢复未完成，本机数据已自动回滚。"
    case "payload_too_large": "加密备份超出服务器大小限制。"
    case "consent_required": "请先确认端到端加密同步范围。"
    case "sync_conflict_choice_required": "请为每项冲突选择保留本机或使用云端。"
    case "invalid_response", "revision_rollback", "sync_documents_invalid",
         "sync_documents_invalid_reference", "sync_documents_duplicate_id",
         "sync_documents_excluded_field", "sync_documents_missing_tombstone":
      "同步数据校验未通过，未修改本机数据。"
    default: "操作未能完成，请刷新状态后重试。"
    }
  }
}

/// Persistent non-secret display cache for Account status (login, avatar identity, sync summary)
/// so Settings and Account views render immediately on frame 0 without flashing "未登录".
@MainActor
enum AccountProfileCache {
  private static var memoryStatusByMode: [Bool: AccountStatus] = [:]
  private static var loadedFromDiskByMode: Set<Bool> = []

  private static var currentDeveloperMode: Bool {
    UserDefaults.standard.bool(forKey: "ol.ios.developerMode")
  }

  private static func cacheURL(developerMode: Bool) -> URL? {
    let filename = developerMode ? "OpenLessAccountProfileCache.dev.json" : "OpenLessAccountProfileCache.json"
    return FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first?
      .appendingPathComponent(filename)
  }

  static func load() -> AccountStatus? {
    let mode = currentDeveloperMode
    if loadedFromDiskByMode.contains(mode) { return memoryStatusByMode[mode] }
    loadedFromDiskByMode.insert(mode)
    guard let url = cacheURL(developerMode: mode), let data = try? Data(contentsOf: url),
          let decoded = try? JSONDecoder().decode(AccountStatus.self, from: data) else {
      return nil
    }
    memoryStatusByMode[mode] = decoded
    return decoded
  }

  static func save(_ status: AccountStatus, senderID: UUID) {
    let mode = currentDeveloperMode
    memoryStatusByMode[mode] = status
    loadedFromDiskByMode.insert(mode)
    if let url = cacheURL(developerMode: mode), let data = try? JSONEncoder().encode(status) {
      try? data.write(to: url, options: .atomic)
    }
    NotificationCenter.default.post(
      name: .openlessAccountProfileCacheUpdated,
      object: nil,
      userInfo: ["senderID": senderID]
    )
  }

  static func clearAll() {
    memoryStatusByMode.removeAll()
    loadedFromDiskByMode.removeAll()
    for mode in [false, true] {
      if let url = cacheURL(developerMode: mode) {
        try? FileManager.default.removeItem(at: url)
      }
    }
  }
}
