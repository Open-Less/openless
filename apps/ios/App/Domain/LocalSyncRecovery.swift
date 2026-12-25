import Foundation

nonisolated enum LocalSyncRecoveryKind: String, Codable, Equatable, Sendable {
  case healthy = "healthy"
  case syncMetadataDirty = "sync_metadata_dirty"
  case pendingRestore = "pending_restore"
  case quarantined = "quarantined"
  case identityUnavailable = "identity_unavailable"
}

nonisolated struct LocalSyncQuarantineRecord: Codable, Equatable, Sendable {
  let quarantineId: String
  let createdAt: String
  let reason: String
  let preservedJournal: Bool
  let canInspectJournal: Bool
  let preservedLocalSnapshot: Bool
  let preservedProtectedCache: Bool
}

nonisolated struct LocalSyncRecoveryReport: Codable, Equatable, Sendable {
  let kind: LocalSyncRecoveryKind
  let syncFenced: Bool
  let activeRestoreInProgress: Bool
  let localRuntimeAvailable: Bool
  let localEditingAvailable: Bool
  let pendingJournalReady: Bool
  let canRetryRecovery: Bool
  let canQuarantine: Bool
  let canAcceptQuarantinedLocal: Bool
  let activeQuarantine: LocalSyncQuarantineRecord?

  init(
    kind: LocalSyncRecoveryKind = .healthy,
    syncFenced: Bool = false,
    activeRestoreInProgress: Bool = false,
    localRuntimeAvailable: Bool = true,
    localEditingAvailable: Bool = true,
    pendingJournalReady: Bool = false,
    canRetryRecovery: Bool = false,
    canQuarantine: Bool = false,
    canAcceptQuarantinedLocal: Bool = false,
    activeQuarantine: LocalSyncQuarantineRecord? = nil
  ) {
    self.kind = kind
    self.syncFenced = syncFenced
    self.activeRestoreInProgress = activeRestoreInProgress
    self.localRuntimeAvailable = localRuntimeAvailable
    self.localEditingAvailable = localEditingAvailable
    self.pendingJournalReady = pendingJournalReady
    self.canRetryRecovery = canRetryRecovery
    self.canQuarantine = canQuarantine
    self.canAcceptQuarantinedLocal = canAcceptQuarantinedLocal
    self.activeQuarantine = activeQuarantine
  }

  var hasLocalIssue: Bool {
    kind != .healthy || syncFenced || activeRestoreInProgress
  }

  var canRetry: Bool {
    canRetryRecovery && !activeRestoreInProgress
  }

  var canQuarantineAction: Bool {
    canQuarantine && !activeRestoreInProgress
  }

  var canAcceptLocal: Bool {
    canAcceptQuarantinedLocal && activeQuarantine != nil && !activeRestoreInProgress
  }

  var canInspectActiveQuarantine: Bool {
    !activeRestoreInProgress && activeQuarantine?.canInspectJournal == true
  }

  /// Ordinary remote cache reset is permitted only when no pending local transaction,
  /// dirty sync metadata, quarantine, or active restore fence is present.
  static func canShowRemoteCacheReset(
    report: LocalSyncRecoveryReport?,
    e2ee: EncryptedSyncStatus?
  ) -> Bool {
    guard let report, !report.hasLocalIssue, let e2ee else { return false }
    return e2ee.recoveryRequired || e2ee.syncState == "recovery_required"
  }
}

nonisolated enum LocalSyncCandidateMatch: String, Codable, Equatable, Sendable {
  case matchesBefore = "matches_before"
  case matchesAfter = "matches_after"
  case matchesBoth = "matches_both"
  case diverged = "diverged"
  case localUnreadable = "local_unreadable"
}

nonisolated struct LocalSyncQuarantinedSummary: Codable, Equatable, Sendable {
  let quarantineId: String
  let durablePhaseCommitted: Bool
  let beforeDocumentCount: Int
  let afterDocumentCount: Int
  let localMatch: LocalSyncCandidateMatch
  let journalAvailable: Bool
}

nonisolated enum LocalSyncRecoveryText {
  static func headline(for kind: LocalSyncRecoveryKind) -> String {
    switch kind {
    case .healthy: NSLocalizedString("本机同步状态正常", comment: "")
    case .syncMetadataDirty: NSLocalizedString("同步元数据异常", comment: "")
    case .pendingRestore: NSLocalizedString("检测到未完成的本地恢复", comment: "")
    case .quarantined: NSLocalizedString("已隔离异常同步状态", comment: "")
    case .identityUnavailable: NSLocalizedString("设备同步身份不可用", comment: "")
    }
  }

  static func detail(for report: LocalSyncRecoveryReport) -> String {
    switch report.kind {
    case .pendingRestore where report.pendingJournalReady:
      NSLocalizedString("上次本地恢复中途中断，但恢复日志仍完整。建议先离线安全重试；若仍无法确定状态，可在确认后隔离并恢复本地使用。", comment: "")
    case .pendingRestore:
      NSLocalizedString("上次本地恢复中途中断，且恢复日志尚未就绪。可在阅读说明并确认后隔离异常状态，保留原始证据并立即恢复本地使用。", comment: "")
    case .syncMetadataDirty:
      NSLocalizedString("本机同步记录不完整或损坏。可优先安全重试；若无法自动修复，可在确认后隔离异常状态并保留本机资料。", comment: "")
    case .quarantined:
      NSLocalizedString("异常同步资料已隔离保存，本机听写与编辑已恢复，云同步保持暂停。核对无误后可确认采用当前本机资料并解除暂停。", comment: "")
    case .identityUnavailable:
      NSLocalizedString("本机设备同步标识损坏或缺失。可在确认后将旧加密缓存与异常标识隔离保存，并生成新的设备标识以恢复本地使用。", comment: "")
    case .healthy:
      NSLocalizedString("云同步当前处于保护性暂停状态，请稍后重试。", comment: "")
    }
  }

  static func quarantineReason(_ raw: String) -> String {
    switch raw {
    case "device_identity_fault": NSLocalizedString("设备标识异常", comment: "")
    case "gate_metadata_fault": NSLocalizedString("同步状态文件损坏", comment: "")
    case "uncertain_interrupted_restore": NSLocalizedString("未完成的恢复事务", comment: "")
    case "interrupted_restore_unready": NSLocalizedString("恢复日志未就绪", comment: "")
    case "sync_metadata_dirty": NSLocalizedString("同步元数据待修复", comment: "")
    default: NSLocalizedString("未知同步异常", comment: "")
    }
  }

  static func candidateMatch(_ match: LocalSyncCandidateMatch) -> String {
    switch match {
    case .matchesBefore: NSLocalizedString("当前本机资料与恢复前镜像一致。", comment: "")
    case .matchesAfter: NSLocalizedString("当前本机资料与恢复后镜像一致。", comment: "")
    case .matchesBoth: NSLocalizedString("恢复前后镜像与当前本机资料一致。", comment: "")
    case .diverged: NSLocalizedString("当前本机资料已与隔离镜像存在差异（例如隔离后新增听写或编辑）。", comment: "")
    case .localUnreadable: NSLocalizedString("当前暂无法读取本机资料以完成比对。", comment: "")
    }
  }

  static func formattedTimestamp(_ raw: String) -> String? {
    let iso = ISO8601DateFormatter()
    iso.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
    let date = iso.date(from: raw) ?? ISO8601DateFormatter().date(from: raw)
    guard let date else { return nil }
    let formatter = DateFormatter()
    formatter.dateStyle = .short
    formatter.timeStyle = .short
    return formatter.string(from: date)
  }
}
