import Foundation

extension Notification.Name {
  static let openlessCoreSyncStateChanged = Notification.Name("app.openless.ios.coreSyncStateChanged")
  static let openlessCoreSyncRestoreCommitted = Notification.Name("app.openless.ios.coreSyncRestoreCommitted")
  static let openlessAccountProfileCacheUpdated = Notification.Name("app.openless.ios.accountProfileCacheUpdated")
}

nonisolated struct EncryptedSyncFailure: Codable, Equatable, Sendable {
  let code: String
  let retryAfterSeconds: Int?
}

nonisolated struct EncryptedSyncAccount: Codable, Equatable, Sendable {
  let githubId: String
  let login: String
}

nonisolated struct EncryptedSyncStatus: Codable, Equatable, Sendable {
  nonisolated enum SummaryState: Equatable, Sendable {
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
  let nextStep: String?
  let keyRemembered: Bool?
  let currentConsentVersion: String?
  let consentCurrent: Bool?
  let customServerConfigured: Bool?
  let customServerOrigin: String?
  let hasCustomToken: Bool?
  let hasGithubToken: Bool?
  let hasSyncIdentity: Bool?
  let authMode: String?
  let whitelistedDocuments: [String]?
  let mobileWhitelistEnabled: Bool?

  init(
    sequence: String = "0",
    enabled: Bool = false,
    authState: String = "signed_out",
    keyState: String = "locked",
    syncState: String = "disabled",
    account: EncryptedSyncAccount? = nil,
    vaultId: String? = nil,
    keyId: String? = nil,
    localGeneration: String = "0",
    lastSyncedLocalGeneration: String? = nil,
    remoteRevision: String? = nil,
    lastSuccessfulSyncAt: String? = nil,
    pendingOperationId: String? = nil,
    lastError: EncryptedSyncFailure? = nil,
    recoveryRequired: Bool = false,
    hasCloudSnapshot: Bool? = nil,
    taskId: String? = nil,
    serviceOrigin: String = "",
    consentVersion: String? = nil,
    backupRetentionDays: Int? = nil,
    nextStep: String? = nil,
    keyRemembered: Bool? = nil,
    currentConsentVersion: String? = nil,
    consentCurrent: Bool? = nil,
    customServerConfigured: Bool? = nil,
    customServerOrigin: String? = nil,
    hasCustomToken: Bool? = nil,
    hasGithubToken: Bool? = nil,
    hasSyncIdentity: Bool? = nil,
    authMode: String? = nil,
    whitelistedDocuments: [String]? = nil,
    mobileWhitelistEnabled: Bool? = nil
  ) {
    self.sequence = sequence
    self.enabled = enabled
    self.authState = authState
    self.keyState = keyState
    self.syncState = syncState
    self.account = account
    self.vaultId = vaultId
    self.keyId = keyId
    self.localGeneration = localGeneration
    self.lastSyncedLocalGeneration = lastSyncedLocalGeneration
    self.remoteRevision = remoteRevision
    self.lastSuccessfulSyncAt = lastSuccessfulSyncAt
    self.pendingOperationId = pendingOperationId
    self.lastError = lastError
    self.recoveryRequired = recoveryRequired
    self.hasCloudSnapshot = hasCloudSnapshot
    self.taskId = taskId
    self.serviceOrigin = serviceOrigin
    self.consentVersion = consentVersion
    self.backupRetentionDays = backupRetentionDays
    self.nextStep = nextStep
    self.keyRemembered = keyRemembered
    self.currentConsentVersion = currentConsentVersion
    self.consentCurrent = consentCurrent
    self.customServerConfigured = customServerConfigured
    self.customServerOrigin = customServerOrigin
    self.hasCustomToken = hasCustomToken
    self.hasGithubToken = hasGithubToken
    self.hasSyncIdentity = hasSyncIdentity
    self.authMode = authMode
    self.whitelistedDocuments = whitelistedDocuments
    self.mobileWhitelistEnabled = mobileWhitelistEnabled
  }

  var vaultID: String? { vaultId }
  var lastSyncedAt: String? { lastSuccessfulSyncAt }
  var isUnlocked: Bool { keyState == "unlocked" }
  var isSyncing: Bool { syncState == "syncing" }
  var isCustomServerMode: Bool { customServerConfigured == true }
  var isConsentCurrent: Bool {
    if consentCurrent == false { return false }
    guard let current = currentConsentVersion, !current.isEmpty else {
      return consentCurrent == true
    }
    return consentVersion == current
  }
  var hasStaleConsent: Bool {
    guard let recorded = consentVersion, !recorded.isEmpty else { return false }
    return !isConsentCurrent
  }
  var hasUsableSyncIdentity: Bool {
    if let hasSyncIdentity { return hasSyncIdentity }
    if isCustomServerMode { return hasCustomToken == true }
    return hasGithubToken == true
  }
  var hasExistingCloudVault: Bool {
    hasCloudSnapshot == true
      || nextStep == "unlock"
      || nextStep == "restore_review"
      || (vaultId?.isEmpty == false)
  }
  var hasPendingLocalChanges: Bool {
    syncState == "pending"
      || (lastSyncedLocalGeneration != nil && localGeneration != lastSyncedLocalGeneration)
      || (lastSyncedLocalGeneration == nil && enabled && isUnlocked && syncState == "ready")
  }
  var needsConflictReview: Bool { summaryState == .conflict }

  var summaryState: SummaryState {
    if recoveryRequired || syncState == "failed" || syncState == "recovery_required" || syncState == "outcome_unknown" {
      return .error
    }
    if nextStep == "restore_review" {
      return .conflict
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
      if hasExistingCloudVault {
        if !isUnlocked {
          return .locked
        }
        return lastSyncedLocalGeneration == nil ? .conflict : .unlocked
      }
      if enabled && isConsentCurrent && !isUnlocked {
        return .locked
      }
      return .disabled
    default:
      return .error
    }
  }
}

/// Account & 8-class whitelist E2EE cloud sync status projected from CoreHost.
nonisolated struct AccountStatus: Codable, Equatable, Sendable {
  /// The 8 mobile-to-desktop E2EE whitelist document classes.
  static let mobileWhitelistDocuments: [String] = [
    "StylePacks",
    "Dictionary",
    "VocabularyPresets",
    "Corrections",
    "Channels",
    "ProviderCredentials",
    "History",
    "Activity",
  ]

  nonisolated enum Authentication: Equatable, Sendable {
    case signedOut, unverified, verifiedLogin(String), cachedOfflineLogin(String), unsupported
  }

  nonisolated struct Account: Codable, Equatable, Sendable {
    let githubID: UInt64?
    let login: String
  }

  nonisolated struct Capabilities: Codable, Equatable, Sendable {
    let encryptedSync: Bool?
  }

  nonisolated struct Sync: Codable, Equatable, Sendable {
    let available: Bool
    let reason: String?
    let allowedDocuments: [String]
    let e2ee: EncryptedSyncStatus?
    let customServerConfigured: Bool?
    let customServerOrigin: String?
    let autoSyncEnabled: Bool?
    let keyRemembered: Bool?
    let consentVersion: String?

    init(
      available: Bool = true,
      reason: String? = nil,
      allowedDocuments: [String] = AccountStatus.mobileWhitelistDocuments,
      e2ee: EncryptedSyncStatus? = nil,
      customServerConfigured: Bool? = nil,
      customServerOrigin: String? = nil,
      autoSyncEnabled: Bool? = nil,
      keyRemembered: Bool? = nil,
      consentVersion: String? = nil
    ) {
      self.available = available
      self.reason = reason
      self.allowedDocuments = allowedDocuments
      self.e2ee = e2ee
      self.customServerConfigured = customServerConfigured
      self.customServerOrigin = customServerOrigin
      self.autoSyncEnabled = autoSyncEnabled
      self.keyRemembered = keyRemembered
      self.consentVersion = consentVersion
    }

    var vaultID: String? { e2ee?.vaultId }
    var remoteRevision: String? { e2ee?.remoteRevision }
    var lastSyncedAt: String? { e2ee?.lastSuccessfulSyncAt }
    var serviceOrigin: String? { e2ee?.serviceOrigin }
    var isCustomServerConfigured: Bool { e2ee?.customServerConfigured ?? customServerConfigured ?? false }
    var effectiveCustomServerOrigin: String? { e2ee?.customServerOrigin ?? customServerOrigin }
    var isAutoSyncEnabled: Bool { autoSyncEnabled ?? e2ee?.enabled ?? false }
    var isKeyRemembered: Bool { e2ee?.keyRemembered ?? keyRemembered ?? false }
    var isConsentCurrent: Bool { e2ee?.isConsentCurrent ?? false }
    var hasStaleConsent: Bool { e2ee?.hasStaleConsent ?? false }
    var hasUsableSyncIdentity: Bool { e2ee?.hasUsableSyncIdentity ?? false }
    var isEnabled: Bool { e2ee?.enabled ?? false }
    var hasExistingCloudVault: Bool { e2ee?.hasExistingCloudVault ?? false }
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
    guard schemaVersion == 2 else { return .unsupported }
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

  var profileGitHubID: UInt64? {
    guard profileLogin != nil else { return nil }
    if let direct = account?.githubID {
      return direct
    }
    if let raw = sync.e2ee?.account?.githubId.trimmingCharacters(in: .whitespacesAndNewlines),
       let parsed = UInt64(raw)
    {
      return parsed
    }
    return nil
  }

  var profileAvatarURL: URL? {
    if let githubID = profileGitHubID {
      return URL(string: "https://avatars.githubusercontent.com/u/\(githubID)?v=4&s=160")
    }
    if let login = profileLogin {
      return URL(string: "https://github.com/\(login).png?size=160")
    }
    return nil
  }

  var profileFallbackAvatarURL: URL? {
    guard profileGitHubID != nil, let login = profileLogin else { return nil }
    return URL(string: "https://github.com/\(login).png?size=160")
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

nonisolated enum AccountResponseError: Error, Sendable {
  case invalid
}

nonisolated struct AccountAuthorization: Decodable, Sendable {
  static let trustedVerificationURL = "https://github.com/login/device"
  let deviceCode: String
  let userCode: String
  let verificationURL: String
  let expiresIn: Int
  let interval: Int

  private enum CodingKeys: String, CodingKey {
    case deviceCode
    case flowId
    case authorizationSessionID
    case authorizationSessionId
    case userCode
    case verificationURL
    case verificationUri
    case expiresIn
    case expiresInSecs
    case interval
    case intervalSecs
  }

  init(
    deviceCode: String,
    userCode: String,
    verificationURL: String = trustedVerificationURL,
    expiresIn: Int,
    interval: Int
  ) {
    self.deviceCode = deviceCode
    self.userCode = userCode
    self.verificationURL = verificationURL
    self.expiresIn = expiresIn
    self.interval = interval
  }

  init(from decoder: Decoder) throws {
    let c = try decoder.container(keyedBy: CodingKeys.self)
    deviceCode = try c.decodeIfPresent(String.self, forKey: .deviceCode)
      ?? c.decodeIfPresent(String.self, forKey: .flowId)
      ?? c.decodeIfPresent(String.self, forKey: .authorizationSessionId)
      ?? c.decode(String.self, forKey: .authorizationSessionID)
    userCode = try c.decode(String.self, forKey: .userCode)
    verificationURL = try c.decodeIfPresent(String.self, forKey: .verificationURL)
      ?? c.decodeIfPresent(String.self, forKey: .verificationUri)
      ?? Self.trustedVerificationURL
    expiresIn = try c.decodeIfPresent(Int.self, forKey: .expiresIn)
      ?? c.decode(Int.self, forKey: .expiresInSecs)
    interval = try c.decodeIfPresent(Int.self, forKey: .interval)
      ?? c.decode(Int.self, forKey: .intervalSecs)
  }

  func validate() throws {
    guard !deviceCode.isEmpty,
          verificationURL == Self.trustedVerificationURL,
          !userCode.isEmpty, userCode.utf8.count <= 64,
          userCode.utf8.allSatisfy({ (65...90).contains($0) || (97...122).contains($0) || (48...57).contains($0) || $0 == 45 }),
          (1...3600).contains(expiresIn), (1...expiresIn).contains(interval)
    else { throw AccountResponseError.invalid }
  }
}

nonisolated struct AccountPollResponse: Decodable, Sendable {
  let status: String
  let slowDown: Bool?
  let state: AccountStatus?
}

nonisolated struct AccountCancelResponse: Decodable, Sendable {
  let cancelled: Bool
}

nonisolated struct SyncConflictItem: Codable, Identifiable, Equatable, Sendable {
  let id: String
  let kind: String
  let reason: String
  let localLabel: String?
  let cloudLabel: String?

  init(id: String, kind: String, reason: String, localLabel: String? = nil, cloudLabel: String? = nil) {
    self.id = id
    self.kind = kind
    self.reason = reason
    self.localLabel = localLabel
    self.cloudLabel = cloudLabel
  }
}

nonisolated struct SyncDisclosureScope: Equatable, Sendable {
  let serviceOrigin: String
  let authMode: String?
  let accountId: String?
  let vaultId: String?

  var payloadDictionary: [String: Any] {
    var dict: [String: Any] = ["serviceOrigin": serviceOrigin]
    if let accountId, !accountId.isEmpty { dict["accountId"] = accountId }
    if let vaultId, !vaultId.isEmpty { dict["vaultId"] = vaultId }
    return dict
  }
}

nonisolated struct SyncDisclosurePayload: Decodable, Equatable, Sendable {
  struct Section: Decodable, Identifiable, Equatable, Sendable {
    let id: String
    let title: String
    let body: String
  }

  struct LocaleContent: Decodable, Equatable, Sendable {
    let title: String
    let updatedTitle: String
    let updatedDescription: String
    let apiKeyNotice: String
    let apiProviderUse: String
    let intro: String
    let sections: [Section]
    let draftBoundary: String
    let checkbox: String
    let confirm: String
    let cancel: String
    let cancelHint: String
    let firstTimeTitle: String
    let firstTimeCheckbox: String
    let firstTimeConfirm: String
    let firstTimeCancelHint: String
  }

  let consentVersion: String
  let whitelistedDocuments: [String]
  let mobileWhitelistEnabled: Bool
  let disclosure: [String: LocaleContent]

  func localizedContent(preferredLanguages: [String] = Locale.preferredLanguages) -> LocaleContent? {
    let prefersChinese = preferredLanguages.first?.lowercased().hasPrefix("zh") ?? true
    if prefersChinese {
      return disclosure["zh-CN"] ?? disclosure["en"]
    }
    return disclosure["en"] ?? disclosure["zh-CN"]
  }
}

nonisolated enum AccountSyncDocumentLabels {
  static func title(for kind: String) -> String {
    switch kind {
    case "StylePacks", "style_packs", "stylePacks": "风格包"
    case "Dictionary", "dictionary": "词典"
    case "VocabularyPresets", "vocabulary_presets", "vocabularyPresets": "预设词库"
    case "Corrections", "corrections": "自动纠错"
    case "Channels", "channels": "服务商渠道"
    case "ProviderCredentials", "provider_credentials", "providerCredentials": "API 密钥凭据"
    case "History", "history": "文本历史记录"
    case "Activity", "activity": "统计指标"
    default: kind
    }
  }
}

nonisolated struct SyncConflictChoice: Codable, Equatable, Sendable {
  let id: String
  let side: String
}

nonisolated struct RestorePreview: Codable, Equatable, Sendable {
  let previewId: String
  let unconfirmedOperationId: String?
  let observedRevision: String
  let localGeneration: String
  let counts: [String: Int]
  let deviceSettingsToReview: [String]
  let conflicts: [SyncConflictItem]
}

nonisolated struct RestorePreviewResponse: Codable, Sendable {
  let preview: RestorePreview
  let state: AccountStatus?
}

nonisolated enum RestoreApplyMode: String, CaseIterable, Sendable {
  case merge = "merge"
  case keepLocal = "keep_local"
  case replaceLocal = "replace_local"
}

nonisolated enum SyncPasswordPolicy {
  /// Advisory UI check matching Core's password policy (12–128 chars, lower/upper/digit).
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
nonisolated enum AccountSyncErrorCatalog {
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
      "云端或本机状态已更新，请稍后重试。"
    case "metadata_required": "请先连接并检查云端同步状态。"
    case "sync_disabled": "云同步当前已关闭，请先开启或继续同步。"
    case "invalid_argument": "输入参数不完整或格式无效，请检查后重试。"
    case "conflict", "restore_review_required": "云端与本机存在差异，请先审阅恢复与冲突合并。"
    case "account_changed": "同步账户已变更，请稍后重试。"
    case "busy", "runtime_busy": "同步任务正在执行，请稍候。"
    case "cancelled": "操作已取消。"
    case "transport_failed", "service_failed": "暂时无法连接同步服务器，请检查网络后重试。"
    case "rate_limited": "请求过于频繁，请稍后重试。"
    case "outcome_unknown": "云端同步结果待确认，请重试同步。"
    case "delete_pending_operation": "存在待确认的同步操作，暂无法删除云端备份。"
    case "delete_confirmation_required": "请先确认删除云端加密备份。"
    case "recovery_required", "local_storage_unavailable", "sync_journal_unavailable", "sync_documents_capture_failed":
      "本机同步状态需要恢复，请保留本机数据后重试。"
    case "sync_restore_rolled_back": "恢复未完成，本机数据已自动回滚。"
    case "crypto_worker_failed", "secure_random_unavailable": "本机加密组件暂不可用，请重试。"
    case "payload_too_large": "加密备份超出服务器大小限制。"
    case "consent_required": "请先阅读并同意最新版端到端加密同步告知。"
    case "sync_conflict_choice_required": "请为每项冲突选择保留本机或使用云端。"
    case "stale_review", "review_required":
      NSLocalizedString("审阅期间远端状态已变化，已清空选择，请重新打开冲突审阅。", comment: "")
    case "invalid_response", "revision_rollback", "sync_documents_invalid",
         "sync_documents_invalid_reference", "sync_documents_duplicate_id",
         "sync_documents_excluded_field", "sync_documents_missing_tombstone":
      "同步数据校验未通过，未修改本机数据。"
    case "official_sync_enabled", "pause_required":
      NSLocalizedString("官方或自建同步正在启用，请先暂停后再配置外部存储目标。", comment: "")
    case "external_sync_configured", "external_sync_active", "disconnect_required":
      NSLocalizedString("已配置外部存储目标，请先断开后再切换回官方或自建同步。", comment: "")
    case "already_enabled":
      NSLocalizedString("当前已有另一项同步方式正在启用，请先暂停或断开。", comment: "")
    case "unauthorized", "forbidden":
      NSLocalizedString("外部存储认证失败或无权限，请检查凭据与访问范围。", comment: "")
    case "not_found":
      NSLocalizedString("未找到指定的远端路径或容器，请检查目标地址。", comment: "")
    case "invalid_config", "invalid_endpoint", "invalid_provider", "invalid_sas", "invalid_secret":
      NSLocalizedString("外部存储参数格式无效，请检查地址与凭据。", comment: "")
    case "unsafe_target", "unsafe_endpoint":
      NSLocalizedString("目标地址不安全，仅支持无查询参数的 HTTPS 地址及私库路径。", comment: "")
    case "repo_not_private", "private_repo_required":
      NSLocalizedString("GitHub 同步目标必须是私有仓库。", comment: "")
    case "object_too_large", "too_large":
      NSLocalizedString("加密备份超出目标存储允许的大小上限。", comment: "")
    case "unavailable", "storage_unavailable":
      NSLocalizedString("外部存储暂不可用，请检查网络或服务状态后重试。", comment: "")
    default: "操作未能完成，请稍后重试。"
    }
  }
}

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
    if needsReview { return .review }
    if locked { return .locked }
    if hasError { return .error }
    return enabled ? .enabled : .paused
  }
}

/// Persistent non-secret display cache for Account status (login, avatar identity, sync summary)
/// so Settings and Account views render immediately on frame 0 without flashing "未登录".
@MainActor
enum AccountProfileCache {
  private static var memoryStatus: AccountStatus?
  private static var loadedFromDisk = false

  private static func cacheURL() -> URL? {
    FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first?
      .appendingPathComponent("OpenLessAccountProfileCache.json")
  }

  static func load() -> AccountStatus? {
    if loadedFromDisk { return memoryStatus }
    loadedFromDisk = true
    guard let url = cacheURL(), let data = try? Data(contentsOf: url),
          let decoded = try? JSONDecoder().decode(AccountStatus.self, from: data) else {
      return nil
    }
    memoryStatus = decoded
    return decoded
  }

  static func save(_ status: AccountStatus, senderID: UUID) {
    memoryStatus = status
    loadedFromDisk = true
    if let url = cacheURL(), let data = try? JSONEncoder().encode(status) {
      try? data.write(to: url, options: .atomic)
    }
    NotificationCenter.default.post(
      name: .openlessAccountProfileCacheUpdated,
      object: nil,
      userInfo: ["senderID": senderID]
    )
  }

  static func clearAll() {
    memoryStatus = nil
    loadedFromDisk = false
    if let url = cacheURL() {
      try? FileManager.default.removeItem(at: url)
    }
    if let legacy = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first?
      .appendingPathComponent("OpenLessAccountProfileCache.dev.json") {
      try? FileManager.default.removeItem(at: legacy)
    }
  }
}
