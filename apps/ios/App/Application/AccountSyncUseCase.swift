import Combine
import Foundation

@MainActor
final class AccountSyncUseCase: ObservableObject {
  @Published private(set) var status: AccountStatus?
  @Published private(set) var sync = SyncStatus()
  @Published private(set) var flow: AccountAuthorization?
  @Published private(set) var busy = false
  @Published private(set) var error: String?
  @Published private(set) var conflicts: [SyncConflict] = []
  @Published private(set) var localRecoveryReport: LocalSyncRecoveryReport?
  @Published private(set) var localRecoveryLoading = false
  @Published private(set) var localRecoveryInspecting = false
  @Published private(set) var localRecoveryError: String?
  @Published private(set) var quarantinedInspection: LocalSyncQuarantinedSummary?

  var onSyncDataChanged: (@MainActor () async -> Void)?
  var captureRestoreOverrideCleanup: (@MainActor () -> (@MainActor () -> Void)?)?
  private let core: any CoreControlPort
  private let cache: any AccountIdentityCachePort
  private var isClosed = false
  private var backgrounded = false
  private var localRecoveryEpoch: UInt64 = 0
  private var stateRevision: UInt64 = 0
  private var authRevision: UInt64 = 0
  private var pollingTask: Task<Void, Never>?
  private var autoSyncTask: Task<Void, Never>?
  private var expiry = Date.distantPast
  private var interval = 5

  init(core: any CoreControlPort, cache: any AccountIdentityCachePort) {
    self.core = core
    self.cache = cache
    status = cache.load()
  }

  func close() {
    isClosed = true
    autoSyncTask?.cancel()
    cancelDeviceSignIn()
    conflicts = []
  }

  func handleSceneBackgrounded() {
    backgrounded = true
    autoSyncTask?.cancel()
    pollingTask?.cancel()
  }

  func resume() {
    backgrounded = false
    if flow != nil { startPolling() }
    Task { [weak self] in
      await self?.refreshLocalRecoveryReport()
      await self?.refreshSync()
      self?.scheduleSync()
    }
  }

  func scheduleSync(retry: Bool = false) {
    guard !isClosed, !backgrounded else { return }
    autoSyncTask?.cancel()
    autoSyncTask = Task { [weak self] in
      try? await Task.sleep(for: .seconds(retry ? 4 : 1))
      guard !Task.isCancelled, let self, !self.isClosed, !self.backgrounded else { return }
      self.autoSyncTask = nil
      if self.busy || self.sync.state == .syncing {
        self.scheduleSync(retry: true)
        return
      }
      guard self.sync.canAutoSync, self.localRecoveryReport?.hasLocalIssue == false else { return }
      do { try await self.update("sync_now") }
      catch let e as CoreBridgeError where ["busy", "runtime_busy", "sync_documents_source_changed"].contains(e.code) {
        if !retry { self.scheduleSync(retry: true) }
      } catch {}
    }
  }

  func load() async {
    await refreshSync()
    let revision = authRevision
    guard !isClosed, let auth = try? await read(AccountStatus.self, "github_auth_status"),
      revision == authRevision, !isClosed else { return }
    if !auth.signedIn { cache.clear() }
    status = AccountStatus(signedIn: auth.signedIn, login: auth.signedIn ? status?.profileLogin : nil)
  }

  private func refreshSync() async {
    let revision = stateRevision
    if let current = try? await read(SyncStatus.self, "sync_status"), revision == stateRevision {
      receive(current)
    }
  }

  func receive(_ next: SyncStatus) {
    guard !isClosed else { return }
    stateRevision &+= 1
    let changed = sync.lastSyncedAt != next.lastSyncedAt && next.lastSyncedAt != nil
    sync = next
    if !next.joined || [.locked, .revoked, .needsRecovery].contains(next.state) || next.conflictCount == 0 {
      conflicts = []
    }
    if changed { Task { [weak self] in await self?.onSyncDataChanged?() } }
  }

  func conflictsChanged(_ count: Int) {
    conflicts = []
    sync.conflictCount = count
  }

  func startDeviceSignIn() async throws {
    guard flow == nil else { return }
    authRevision &+= 1
    let revision = authRevision
    let next = try await request(AccountAuthorization.self, "github_start_device_flow")
    guard revision == authRevision, next.isValid, !isClosed else {
      cancelFlow(next.flowId)
      throw CancellationError()
    }
    expiry = Date().addingTimeInterval(TimeInterval(next.expiresInSecs))
    interval = next.intervalSecs
    flow = next
    startPolling()
  }

  private func startPolling() {
    pollingTask?.cancel()
    guard let current = flow else { return }
    pollingTask = Task { [weak self] in
      while let self, self.flow?.flowId == current.flowId, !Task.isCancelled {
        let remaining = self.expiry.timeIntervalSinceNow
        guard remaining > 0 else { self.cancelDeviceSignIn(); return }
        do {
          try await Task.sleep(for: .seconds(min(Double(self.interval), remaining)))
          if Date() >= self.expiry { self.cancelDeviceSignIn(); return }
          let response = try await self.read(AccountPollResponse.self, "github_poll_device_flow", ["flowId": current.flowId])
          guard !Task.isCancelled, self.flow?.flowId == current.flowId else { return }
          switch response.kind {
          case .pending: continue
          case .slowDown: self.interval += 5
          case .authorized:
            self.flow = nil
            self.authRevision &+= 1
            let auth = AccountStatus(signedIn: true, login: response.login)
            self.status = auth
            if auth.profileLogin != nil { self.cache.save(auth) }
            if self.sync.mode == .official && self.sync.errorCode == "sign_in_required" {
              Task { [weak self] in try? await self?.perform(.official) }
            }
            return
          case .error:
            self.error = AccountSyncErrorCatalog.message(for: "sign_in_required")
            self.cancelDeviceSignIn()
          }
        } catch {
          guard !Task.isCancelled else { return }
          self.error = AccountSyncErrorCatalog.message(for: "transport_failed")
          self.cancelDeviceSignIn()
        }
      }
    }
  }

  private func cancelFlow(_ id: String) {
    Task { [core] in _ = try? await core.send(action: "github_cancel_device_flow", payload: ["flowId": id]) }
  }

  func cancelDeviceSignIn() {
    authRevision &+= 1
    pollingTask?.cancel()
    if let flow { cancelFlow(flow.flowId) }
    flow = nil
  }

  func signOut() async throws {
    cancelDeviceSignIn()
    _ = try await request(Empty.self, "sign_out_account")
    authRevision &+= 1
    cache.clear()
    status = AccountStatus(signedIn: false)
  }

  private struct Empty: Decodable {}

  private func read<T: Decodable>(_ type: T.Type, _ action: String, _ payload: [String: Any] = [:]) async throws -> T {
    let data = try await core.send(action: action, payload: payload)
    return try JSONDecoder().decode(type, from: data)
  }

  private func request<T: Decodable>(_ type: T.Type, _ action: String, _ payload: [String: Any] = [:]) async throws -> T {
    guard !isClosed else { throw CancellationError() }
    guard !busy else { throw ApplicationFailure.busy }
    busy = true
    error = nil
    defer { busy = false }
    do {
      return try await read(type, action, payload)
    } catch {
      let code = (error as? CoreBridgeError)?.code ?? "invalid_input"
      let custom = action == "sync_probe_webdav" || action == "sync_configure_custom_webdav"
        || (sync.mode == .custom && action.hasPrefix("sync_"))
      let reason = custom && code == "sign_in_required" ? "dav_auth_required" : code
      if !custom && code == "sign_in_required" {
        authRevision &+= 1
        cache.clear()
        status = AccountStatus(signedIn: false)
      }
      self.error = AccountSyncErrorCatalog.message(for: reason)
      if action.hasPrefix("sync_") { await refreshSync() }
      throw CoreBridgeError(code: code, message: self.error ?? "")
    }
  }

  struct WebDAVLogin {
    let url: String
    let username: String
    let password: String
    fileprivate var fields: [String: Any] { ["url": url, "username": username, "password": password] }
  }

  enum VaultAction {
    case official, custom(WebDAVLogin), disconnect, retry, lock, unlock(String)
    case changePassphrase(old: String?, new: String?)
    case enroll(receipt: String, passphrase: String?)
    case recover(phrase: String, receipt: String?, passphrase: String?)
    case revoke(String), rotate, checkpoint, collectGarbage, setScopes(Set<SyncScope>)
  }

  func perform(_ action: VaultAction) async throws {
    switch action {
    case .official:
      let scopes: [SyncScope] = sync.mode == .official ? sync.scopes : [.core]
      try await update("sync_configure_official", ["scopes": scopes.map(\.rawValue)])
    case .custom(let login):
      var payload = login.fields
      payload["scopes"] = [SyncScope.core.rawValue]
      try await update("sync_configure_custom_webdav", payload)
    case .disconnect: try await update("sync_disconnect", ["clearLocalSyncStateOnly": true])
    case .retry: try await update("sync_now")
    case .lock: try await update("sync_lock")
    case .unlock(let pass): try await update("sync_unlock", ["passphrase": pass])
    case .changePassphrase(let old, let new):
      try await update("sync_change_local_passphrase", ["old": old as Any, "new": new as Any])
    case .enroll(let receipt, let pass):
      try await update("sync_enroll_device", ["receiptJson": receipt, "passphrase": pass as Any])
    case .recover(let phrase, let anchor, let pass):
      try await update("sync_recover_with_phrase", ["recoveryPhrase": phrase, "receiptJson": anchor as Any, "passphrase": pass as Any])
    case .revoke(let device): try await update("sync_revoke_device", ["deviceFingerprint": device])
    case .rotate: try await update("sync_rotate_keys")
    case .checkpoint: try await update("sync_checkpoint")
    case .collectGarbage: try await update("sync_collect_garbage")
    case .setScopes(let scopes):
      let required = scopes.union([.core])
      try await update("sync_set_scopes", ["scopes": SyncScope.allCases.filter(required.contains).map(\.rawValue)])
    }
  }

  func probe(_ login: WebDAVLogin) async throws -> ProbeState {
    try await request(ProbeState.self, "sync_probe_webdav", login.fields)
  }

  func pair(address: String, pin: String) async throws -> PairingRequest {
    try await request(PairingRequest.self, "sync_pairing_request", ["vaultAddress": address, "remotePin": pin])
  }

  func approve(requestJson: String, verifiedFingerprint: String) async throws -> String {
    try await request(String.self, "sync_approve_device", [
      "requestJson": requestJson, "verifiedFingerprint": verifiedFingerprint,
    ])
  }

  func devices() async throws -> [String] { try await request([String].self, "sync_list_devices") }

  func receipt(for device: String) async throws -> String {
    try await request(String.self, "sync_device_receipt", ["deviceFingerprint": device])
  }

  private func update(_ action: String, _ payload: [String: Any] = [:]) async throws {
    let cleanup = captureRestoreOverrideCleanup?()
    let result = try await request(SyncStatus.self, action, payload)
    if ["sync_recover_with_phrase", "sync_enroll_device", "sync_resolve_conflict"].contains(action) { cleanup?() }
    receive(result)
    if action == "sync_set_scopes" { try await update("sync_now") }
    if action == "sync_unlock" || (action == "sync_configure_official" && result.joined) { scheduleSync() }
  }

  func create(passphrase: String?) async throws -> String {
    let created = try await request(CreatedVault.self, "sync_create_vault", ["passphrase": passphrase as Any])
    receive(created.status)
    return created.recoveryPhrase
  }

  func cancelSync() async {
    _ = try? await core.send(action: "sync_cancel", payload: [:])
  }

  func endReview() { conflicts = [] }

  func loadConflicts() async throws {
    guard sync.canSync, sync.conflictCount > 0 else { conflicts = []; return }
    let result = try await request([SyncConflict].self, "sync_list_conflicts")
    conflicts = sync.canSync ? result : []
  }

  func resolve(_ item: SyncConflict, choice: String?) async throws {
    guard conflicts.contains(item), item.reviewedVersions.contains(choice), sync.canSync else { throw CancellationError() }
    conflicts = []
    do {
      try await update("sync_resolve_conflict", [
        "conflictId": item.conflictId, "reviewedVersions": item.reviewedVersions as Any,
        "choice": choice.map { $0 as Any } ?? NSNull(),
      ])
    } catch {
      let previous = self.error
      try? await loadConflicts()
      self.error = previous
      throw error
    }
    try await loadConflicts()
  }

  func refreshLocalRecoveryReport() async {
    guard !isClosed else { return }
    localRecoveryEpoch &+= 1
    let epoch = localRecoveryEpoch
    localRecoveryLoading = true
    defer {
      if epoch == localRecoveryEpoch {
        localRecoveryLoading = false
      }
    }
    do {
      let data = try await core.send(action: "local_sync_recovery_status", payload: [:])
      guard !isClosed, epoch == localRecoveryEpoch else { return }
      let report = try JSONDecoder().decode(LocalSyncRecoveryReport.self, from: data)
      if localRecoveryReport?.activeQuarantine != report.activeQuarantine {
        quarantinedInspection = nil
      }
      localRecoveryReport = report
      localRecoveryError = nil
    } catch let coreError as CoreBridgeError {
      guard !isClosed, epoch == localRecoveryEpoch else { return }
      localRecoveryError = AccountSyncErrorCatalog.message(for: coreError.code)
    } catch is CancellationError {
      return
    } catch {
      guard !isClosed, epoch == localRecoveryEpoch else { return }
      localRecoveryError = AccountSyncErrorCatalog.message(for: "recovery_required")
    }
  }

  @discardableResult
  func retryLocalSyncRecovery() async throws -> LocalSyncRecoveryReport {
    try await mutateLocalRecovery("retry_local_sync_recovery")
  }

  @discardableResult
  func quarantineLocalSyncRecovery() async throws -> LocalSyncRecoveryReport {
    try await mutateLocalRecovery("quarantine_local_sync_recovery")
  }

  @discardableResult
  func acceptQuarantinedLocalState(quarantineID: String) async throws -> LocalSyncRecoveryReport {
    guard localRecoveryReport?.activeQuarantine?.quarantineId == quarantineID else {
      throw CancellationError()
    }
    return try await mutateLocalRecovery(
      "accept_quarantined_local_state", payload: ["quarantineId": quarantineID]
    )
  }

  private func mutateLocalRecovery(
    _ action: String, payload: [String: Any] = [:]
  ) async throws -> LocalSyncRecoveryReport {
    try Task.checkCancellation()
    guard !isClosed else { throw CancellationError() }
    guard !busy else { throw ApplicationFailure.busy }
    busy = true
    localRecoveryError = nil
    error = nil
    defer { busy = false }
    do {
      let data = try await core.send(action: action, payload: payload)
      guard !isClosed else { throw CancellationError() }
      let report = try JSONDecoder().decode(LocalSyncRecoveryReport.self, from: data)
      localRecoveryEpoch &+= 1
      localRecoveryLoading = false
      localRecoveryReport = report
      quarantinedInspection = nil
      stateRevision &+= 1
      await refreshSync()
      NotificationCenter.default.post(name: .openlessCoreSyncStateChanged, object: nil)
      await onSyncDataChanged?()
      return report
    } catch is CancellationError {
      throw CancellationError()
    } catch {
      let code = (error as? CoreBridgeError)?.code ?? "recovery_required"
      let message = AccountSyncErrorCatalog.message(for: code)
      await refreshLocalRecoveryReport()
      await refreshSync()
      localRecoveryError = message
      throw CoreBridgeError(code: code, message: message)
    }
  }

  @discardableResult
  func inspectQuarantinedSyncRecovery(quarantineID: String) async throws -> LocalSyncQuarantinedSummary {
    guard !isClosed else { throw CancellationError() }
    guard !busy, !localRecoveryInspecting else { throw ApplicationFailure.busy }
    let trimmed = quarantineID.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty else {
      throw CoreBridgeError(
        code: "invalid_argument",
        message: AccountSyncErrorCatalog.message(for: "invalid_argument")
      )
    }
    localRecoveryInspecting = true
    localRecoveryError = nil
    defer { localRecoveryInspecting = false }

    do {
      let data = try await core.send(
        action: "inspect_quarantined_sync_recovery",
        payload: ["quarantineId": trimmed]
      )
      let summary = try JSONDecoder().decode(LocalSyncQuarantinedSummary.self, from: data)
      guard !isClosed, summary.quarantineId == trimmed,
        localRecoveryReport?.activeQuarantine?.quarantineId == trimmed
      else { throw CancellationError() }
      quarantinedInspection = summary
      return summary
    } catch is CancellationError {
      throw CancellationError()
    } catch let coreError as CoreBridgeError {
      let message = AccountSyncErrorCatalog.message(for: coreError.code)
      localRecoveryError = message
      throw CoreBridgeError(code: coreError.code, message: message)
    } catch {
      localRecoveryError = error.localizedDescription
      throw error
    }
  }

}
