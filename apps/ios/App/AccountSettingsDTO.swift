import Foundation

extension Notification.Name {
  static let openlessCoreSyncStateChanged = Notification.Name("app.openless.ios.coreSyncStateChanged")
  static let openlessAccountProfileCacheUpdated = Notification.Name("app.openless.ios.accountProfileCacheUpdated")
}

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

// Only the marketplace display name may enter the profile cache.
nonisolated struct AccountStatus: Codable, Sendable, Equatable {
  let signedIn: Bool
  var login: String? = nil
  var profileLogin: String? {
    guard signedIn, let login, (1...39).contains(login.utf8.count),
      login.utf8.allSatisfy({ (65...90).contains($0) || (97...122).contains($0) || (48...57).contains($0) || $0 == 45 })
    else { return nil }
    return login
  }
  var profileAvatarURL: URL? {
    profileLogin.flatMap { URL(string: "https://github.com/\($0).png?size=160") }
  }
}

nonisolated struct AccountAuthorization: Codable, Sendable {
  let flowId: String
  let userCode: String
  let verificationUri: String
  let expiresInSecs: Int
  let intervalSecs: Int

  var isValid: Bool {
    !flowId.isEmpty && verificationUri == "https://github.com/login/device"
      && (1...64).contains(userCode.utf8.count)
      && userCode.utf8.allSatisfy { (65...90).contains($0) || (97...122).contains($0) || (48...57).contains($0) || $0 == 45 }
      && (1...3600).contains(expiresInSecs) && intervalSecs > 0 && intervalSecs <= expiresInSecs
  }
}

nonisolated struct AccountPollResponse: Decodable, Sendable {
  enum Kind: String, Decodable { case pending, slowDown, authorized, error }
  let kind: Kind
  let login: String?
}

nonisolated enum SyncMode: String, Codable, Sendable {
  case disabled = "Disabled", official = "OfficialWebDav", custom = "CustomWebDav"
}
nonisolated enum SyncScope: String, Codable, Sendable, CaseIterable {
  case core = "Core", history = "History", credentials = "Credentials"
}
nonisolated enum SyncState: String, Codable, Sendable {
  case unconfigured = "Unconfigured", locked = "Locked", ready = "Ready", syncing = "Syncing"
  case conflict = "Conflict", needsRecovery = "NeedsRecovery", revoked = "Revoked", error = "Error"
}
nonisolated enum ProbeState: String, Codable, Sendable {
  case unchecked = "Unchecked", passed = "Passed", failed = "Failed"
}
nonisolated struct SyncStatus: Codable, Sendable, Equatable {
  var mode: SyncMode = .disabled
  var state: SyncState = .unconfigured
  var vaultAddress: String?
  var vaultFingerprint: String?
  var remotePin: String?
  var deviceId: String?
  var scopes: [SyncScope] = [.core]
  var pendingChanges = 0
  var conflictCount = 0
  var lastSyncedAt: Int64?
  var probe: ProbeState = .unchecked
  var errorCode: String?
  var warningCode: String?
  var passphraseRequired = false

  var joined: Bool { mode != .disabled && remotePin != nil && deviceId != nil }
  var canSync: Bool {
    joined && (state == .ready || state == .conflict || state == .error)
  }
  var canAutoSync: Bool {
    canSync && (state == .ready || (state == .error && ["transport_failed", "busy", "runtime_busy", "sync_documents_source_changed"].contains(errorCode)))
  }
  var summary: String {
    switch state {
    case .unconfigured: NSLocalizedString("尚未连接同步库", comment: "")
    case .locked: NSLocalizedString("同步库已锁定", comment: "")
    case .ready: NSLocalizedString("加密同步已就绪", comment: "")
    case .syncing: NSLocalizedString("正在同步…", comment: "")
    case .conflict: NSLocalizedString("有冲突待处理", comment: "")
    case .needsRecovery: NSLocalizedString("需要恢复同步状态", comment: "")
    case .revoked: NSLocalizedString("设备已撤销", comment: "")
    case .error: NSLocalizedString("同步需要处理", comment: "")
    }
  }
}

nonisolated struct CreatedVault: Decodable, Sendable {
  let recoveryPhrase: String
  let status: SyncStatus
}
nonisolated struct PairingRequest: Codable, Sendable, Equatable {
  let requestJson: String
  let deviceFingerprint: String
}
nonisolated struct SyncConflict: Codable, Sendable, Identifiable, Equatable {
  let conflictId: String
  let scope: SyncScope
  let reviewedVersions: [String?]
  var id: String { conflictId }
}

nonisolated enum AccountSyncErrorCatalog {
  static func message(for code: String) -> String {
    switch code {
    case "dav_auth_required", "dav_access_denied": NSLocalizedString("请检查 WebDAV 用户名、密码或令牌及目录权限。", comment: "")
    case "sign_in_required": NSLocalizedString("请先登录 GitHub。", comment: "")
    case "unlock_required", "wrong_passphrase": NSLocalizedString("请检查本机口令并解锁。", comment: "")
    case "invalid_passphrase": NSLocalizedString("本机口令需为 12–512 个 UTF-8 字节。", comment: "")
    case "invalid_recovery_phrase": NSLocalizedString("请核对恢复词和顺序。", comment: "")
    case "strong_etag_required": NSLocalizedString("请检查 WebDAV 是否支持强 ETag 和条件写入。", comment: "")
    case "transport_failed", "rate_limited": NSLocalizedString("网络不可用或请求过多，请稍后重试。", comment: "")
    case "device_revoked": NSLocalizedString("这台设备已被撤销，请断开后重新加入。", comment: "")
    case "rollback_detected", "integrity_failed", "vault_missing", "recovery_required":
      NSLocalizedString("请停止写入并与可信设备核对同步库。", comment: "")
    case "secure_storage_denied", "local_storage_unavailable":
      NSLocalizedString("请检查本机钥匙串和可用空间。", comment: "")
    case "busy", "runtime_busy", "sync_documents_source_changed", "stale_preview", "revision_conflict":
      NSLocalizedString("资料已变化或正在使用，请刷新后重新确认。", comment: "")
    case "recovery_without_anchor":
      NSLocalizedString("没有签名回执，首次恢复无法识别服务器返回的有效旧版本。", comment: "")
    case "cleanup_pending": NSLocalizedString("本机清理未完成，请检查钥匙串并重试断开。", comment: "")
    case "session_revocation_unconfirmed":
      NSLocalizedString("本机已断开，服务器尚未确认撤销同步会话。", comment: "")
    case "outcome_unknown": NSLocalizedString("提交结果尚未确认。请先核对同步库，不要重复创建。", comment: "")
    case "cancelled": NSLocalizedString("已请求取消，已提交的操作仍可能完成。", comment: "")
    default: NSLocalizedString("操作未能完成，请稍后重试。", comment: "")
    }
  }
}
