import Combine
import Foundation

/// Single-responsibility UseCase for GitHub Device Authorization and 8-Class Whitelist E2EE Cloud Sync.
/// Strictly zero idle timers: polling exists ONLY while a device authorization flow is actively running,
/// and cancels immediately on completion, expiry, cancel, or background transition.
@MainActor
final class AccountSyncUseCase: ObservableObject {
  struct DeviceFlow: Equatable {
    let deviceCode: String
    let userCode: String
    let verificationURL: URL
    let expiresAt: Date
    var intervalSeconds: Int
  }

  @Published private(set) var status: AccountStatus?
  @Published private(set) var flow: DeviceFlow?
  @Published private(set) var busy = false
  @Published private(set) var error: String?
  @Published private(set) var isOffline = false
  @Published private(set) var restorePreview: RestorePreview?
  @Published private(set) var isPolling = false

  var onSyncDataChanged: (@MainActor () async -> Void)?
  var captureRestoreOverrideCleanup: (@MainActor () -> (@MainActor () -> Void)?)?

  private let core: any CoreControlPort
  private let cache: any AccountIdentityCachePort

  private static let syncProbeCooldown: Duration = .seconds(2)

  private var pollingTask: Task<Void, Never>?
  private var inFlightLoadTask: Task<Void, Never>?
  private var inFlightLoadID: UUID?
  private var inFlightLoadForceRefreshSync = false
  private var inFlightLoadRevision: UInt64 = 0
  private var pendingForceRefreshAfterLoad = false
  private var lastSuccessfulSyncProbeAt: ContinuousClock.Instant?
  private var lastSuccessfulSyncProbeRevision: UInt64?
  private var lastLoadFailed = false
  private var autoSyncTask: Task<Void, Never>?
  private var flowRevision = UUID()
  private var stateRevision: UInt64 = 0
  private var isClosed = false

  init(core: any CoreControlPort, cache: any AccountIdentityCachePort) {
    self.core = core
    self.cache = cache
    if let cached = cache.load(), cached.profileLogin != nil {
      self.status = cached
      self.isOffline = true
    }
  }

  deinit {
    pollingTask?.cancel()
    inFlightLoadTask?.cancel()
    autoSyncTask?.cancel()
  }

  func close() {
    isClosed = true
    cancelPollingOnly()
    pendingForceRefreshAfterLoad = false
    inFlightLoadTask?.cancel()
    inFlightLoadTask = nil
    inFlightLoadID = nil
    autoSyncTask?.cancel()
    autoSyncTask = nil
  }

  /// Pauses active device-code polling when app backgrounds so zero background polling runs.
  func handleSceneBackgrounded() {
    cancelPollingOnly()
  }

  /// React to foreground entry or a restored network path.
  func resume() {
    guard !isClosed else { return }
    if let flow {
      if flow.expiresAt > Date() {
        if pollingTask == nil {
          schedulePoll(revision: flowRevision)
        }
      } else {
        clearFlow()
        error = "登录代码已过期，请主动重新开始登录。"
      }
      return
    }
    Task { @MainActor [weak self] in
      await self?.refreshAndAutoSync(bypassCooldown: true)
    }
  }

  /// Explicitly resumes a paused device-code authorization flow after a transient poll error.
  func resumeDeviceSignInPolling() {
    guard !isClosed, let flow else { return }
    guard flow.expiresAt > Date() else {
      clearFlow()
      error = "登录代码已过期，请主动重新开始登录。"
      return
    }
    guard pollingTask == nil else { return }
    error = nil
    schedulePoll(revision: flowRevision)
  }

  /// Runs `syncNow()` automatically only when signed in, enabled, unlocked, healthy,
  /// and local changes are pending.
  func syncIfPending() async {
    guard !isClosed, flow == nil, !busy else { return }
    if let existing = autoSyncTask {
      await existing.value
      return
    }
    guard canAutoSyncPendingChanges else { return }
    let task = Task { @MainActor [weak self] in
      guard let self else { return }
      defer { self.autoSyncTask = nil }
      guard !self.isClosed, self.flow == nil, !self.busy, self.canAutoSyncPendingChanges else { return }
      try? await self.syncNow()
    }
    autoSyncTask = task
    await task.value
  }

  // MARK: - Startup Token Validation & Offline Fallback

  func load(forceRefreshSync: Bool = false, bypassCooldown: Bool = false) async {
    guard !isClosed else { return }
    if let existing = inFlightLoadTask, inFlightLoadRevision == stateRevision {
      if forceRefreshSync && !inFlightLoadForceRefreshSync {
        pendingForceRefreshAfterLoad = true
      }
      await existing.value
      return
    }
    if !bypassCooldown,
       forceRefreshSync,
       !lastLoadFailed,
       !isOffline,
       error == nil,
       lastSuccessfulSyncProbeRevision == stateRevision,
       let last = lastSuccessfulSyncProbeAt,
       last.duration(to: .now) < Self.syncProbeCooldown
    {
      return
    }

    let startRevision = stateRevision
    let loadID = UUID()
    inFlightLoadID = loadID
    inFlightLoadForceRefreshSync = forceRefreshSync
    inFlightLoadRevision = startRevision
    let task = Task { @MainActor [weak self] in
      guard let self else { return }
      defer {
        if self.inFlightLoadID == loadID {
          self.inFlightLoadTask = nil
          self.inFlightLoadID = nil
          self.inFlightLoadForceRefreshSync = false
        }
      }
      var nextForce = forceRefreshSync
      while !self.isClosed {
        self.pendingForceRefreshAfterLoad = false
        let iterRevision = self.stateRevision
        self.inFlightLoadRevision = iterRevision
        self.inFlightLoadForceRefreshSync = nextForce
        await self.performLoadOnce(forceRefreshSync: nextForce, revision: iterRevision)
        if self.pendingForceRefreshAfterLoad, !self.isClosed, self.stateRevision == iterRevision {
          nextForce = true
          continue
        }
        break
      }
    }
    inFlightLoadTask = task
    await task.value
  }

  private func performLoadOnce(forceRefreshSync: Bool, revision: UInt64) async {
    do {
      let authData = try await core.send(action: "getAuthStatus", payload: [:])
      guard !isClosed, stateRevision == revision else { return }
      let next = try Self.decodeAuthStatus(from: authData)
      guard next.authentication != .unsupported else { throw AccountResponseError.invalid }

      // An unverified Keychain token while offline must not wipe the cached verified username.
      if next.authentication == .unverified, status?.profileLogin != nil {
        isOffline = true
        lastLoadFailed = true
        lastSuccessfulSyncProbeAt = nil
        lastSuccessfulSyncProbeRevision = nil
        return
      }

      let syncPayload: [String: Any] = forceRefreshSync ? ["refresh": true] : [:]
      if let syncData = try? await core.send(action: "getSyncStatus", payload: syncPayload),
         let syncStatus = try? JSONDecoder().decode(EncryptedSyncStatus.self, from: syncData)
      {
        guard !isClosed, stateRevision == revision else { return }
        apply(mergeSyncStatus(syncStatus, into: next))
        lastLoadFailed = false
        if forceRefreshSync {
          lastSuccessfulSyncProbeAt = .now
          lastSuccessfulSyncProbeRevision = revision
        }
      } else {
        guard !isClosed, stateRevision == revision else { return }
        apply(next)
        lastLoadFailed = true
        lastSuccessfulSyncProbeAt = nil
        lastSuccessfulSyncProbeRevision = nil
      }
      error = nil
    } catch {
      guard !isClosed, stateRevision == revision else { return }
      isOffline = status?.profileLogin != nil
      lastLoadFailed = true
      lastSuccessfulSyncProbeAt = nil
      lastSuccessfulSyncProbeRevision = nil
      if let coreError = error as? CoreBridgeError {
        self.error = AccountSyncErrorCatalog.message(for: coreError.code)
      } else {
        self.error = AccountSyncErrorCatalog.message(for: "transport_failed")
      }
    }
  }

  // MARK: - GitHub Device Code Authorization (On-Demand Polling Only)

  func startDeviceSignIn() async throws {
    guard !isClosed else { throw CancellationError() }
    guard !busy, flow == nil else { throw ApplicationFailure.busy }
    busy = true
    error = nil
    defer { busy = false }

    let revision = UUID()
    flowRevision = revision

    let data = try await core.send(action: "startGithubDeviceFlow", payload: [:])
    let authorization = try JSONDecoder().decode(AccountAuthorization.self, from: data)
    try authorization.validate()

    guard flowRevision == revision, let url = URL(string: authorization.verificationURL) else {
      throw CancellationError()
    }

    flow = DeviceFlow(
      deviceCode: authorization.deviceCode,
      userCode: authorization.userCode,
      verificationURL: url,
      expiresAt: Date().addingTimeInterval(Double(authorization.expiresIn)),
      intervalSeconds: authorization.interval
    )
    schedulePoll(revision: revision)
  }

  func cancelDeviceSignIn() {
    clearFlow()
  }

  func signOut() async throws {
    guard !busy else { throw ApplicationFailure.busy }
    clearFlow()
    busy = true
    error = nil
    defer { busy = false }

    _ = try await core.send(action: "signOutGithub", payload: [:])
    stateRevision &+= 1
    invalidateLoadDedupe()
    autoSyncTask?.cancel()
    autoSyncTask = nil
    restorePreview = nil
    cache.clear()
    status = AccountStatus(
      schemaVersion: 2,
      authState: "signed_out",
      account: nil,
      identityState: "unresolved",
      capabilities: .init(encryptedSync: true),
      sync: .init(available: true, allowedDocuments: AccountStatus.mobileWhitelistDocuments)
    )
    isOffline = false
  }

  // MARK: - 8-Class Whitelist E2EE Cloud Sync Lifecycle

  func setSyncServerOrigin(_ origin: String) async throws {
    try await mutateSync(action: "setSyncServerOrigin", payload: ["origin": origin.trimmingCharacters(in: .whitespacesAndNewlines)])
    if !isClosed, status?.profileLogin != nil {
      await load(forceRefreshSync: true, bypassCooldown: true)
      scheduleAutoSyncIfNeeded()
    }
  }

  func enableEncryptedSync(password: String) async throws {
    guard SyncPasswordPolicy.meetsBasicRequirements(password) else {
      throw CoreBridgeError(code: "weak_password", message: AccountSyncErrorCatalog.message(for: "weak_password"))
    }
    try await mutateSync(action: "enableEncryptedSync", payload: ["password": password]) {
      await self.onSyncDataChanged?()
    }
    scheduleAutoSyncIfNeeded()
  }

  func unlockEncryptedSync(password: String) async throws {
    try await mutateSync(action: "unlockEncryptedSync", payload: ["password": password]) {
      await self.onSyncDataChanged?()
    }
    scheduleAutoSyncIfNeeded()
  }

  func lockEncryptedSync() async throws {
    try await mutateSync(action: "lockEncryptedSync", payload: [:])
  }

  func changeSyncPassword(oldPassword: String, newPassword: String) async throws {
    guard SyncPasswordPolicy.meetsBasicRequirements(newPassword) else {
      throw CoreBridgeError(code: "weak_password", message: AccountSyncErrorCatalog.message(for: "weak_password"))
    }
    try await mutateSync(action: "changeSyncPassword", payload: [
      "oldPassword": oldPassword,
      "newPassword": newPassword,
    ])
  }

  func syncNow() async throws {
    try await mutateSync(action: "syncNow", payload: [:]) {
      NotificationCenter.default.post(name: .openlessCoreSyncStateChanged, object: nil)
      await self.onSyncDataChanged?()
    }
  }

  @discardableResult
  func previewSyncConflicts() async throws -> RestorePreview {
    guard !busy else { throw ApplicationFailure.busy }
    busy = true
    error = nil
    defer { busy = false }

    do {
      let data = try await core.send(action: "previewSyncConflicts", payload: [:])
      if let wrapped = try? JSONDecoder().decode(RestorePreviewResponse.self, from: data) {
        restorePreview = wrapped.preview
        if let nextState = wrapped.state { apply(nextState) }
        return wrapped.preview
      }
      let preview = try JSONDecoder().decode(RestorePreview.self, from: data)
      restorePreview = preview
      return preview
    } catch let coreError as CoreBridgeError {
      let message = AccountSyncErrorCatalog.message(for: coreError.code)
      self.error = message
      await refreshLocalSyncStatusOnly()
      throw CoreBridgeError(code: coreError.code, message: message)
    } catch {
      self.error = error.localizedDescription
      await refreshLocalSyncStatusOnly()
      throw error
    }
  }

  func resolveSyncConflicts(choices: [SyncConflictChoice], mode: RestoreApplyMode = .merge) async throws {
    let encodedChoices = try JSONEncoder().encode(choices)
    let clearStaleOverride = captureRestoreOverrideCleanup?()
    let rawChoices = (try? JSONSerialization.jsonObject(with: encodedChoices)) ?? []
    try await mutateSync(action: "resolveSyncConflicts", payload: [
      "choices": rawChoices,
      "mode": mode.rawValue,
    ]) {
      clearStaleOverride?()
      self.restorePreview = nil
      NotificationCenter.default.post(name: .openlessCoreSyncRestoreCommitted, object: nil)
      await self.onSyncDataChanged?()
    }
  }

  func resetLocalSyncState() async throws {
    try await mutateSync(action: "resetLocalSyncState", payload: [:]) {
      self.restorePreview = nil
    }
  }

  // MARK: - Private Polling & State Helpers

  private func refreshLocalSyncStatusOnly() async {
    guard !isClosed, self.status != nil else { return }
    let revision = stateRevision
    if let syncData = try? await core.send(action: "getSyncStatus", payload: ["refresh": false]),
       !isClosed,
       stateRevision == revision,
       let latest = self.status,
       let syncStatus = try? JSONDecoder().decode(EncryptedSyncStatus.self, from: syncData)
    {
      apply(mergeSyncStatus(syncStatus, into: latest))
    }
  }

  private func mutateSync(
    action: String,
    payload: [String: Any],
    afterCommit: (@MainActor () async -> Void)? = nil
  ) async throws {
    try Task.checkCancellation()
    guard !isClosed else { throw CancellationError() }
    guard !busy else { throw ApplicationFailure.busy }
    busy = true
    error = nil
    defer { busy = false }

    do {
      // CoreHost can commit after the initiating sheet disappears. Keep waiting for
      // its response so the in-memory state and keyboard reload reflect that commit.
      try await Task { @MainActor in
        let data = try await core.send(action: action, payload: payload)
        stateRevision &+= 1
        invalidateLoadDedupe()
        let decoder = JSONDecoder()
        if action == "resetLocalSyncState" {
          struct ResetResponse: Decodable {
            let reset: Bool
            let status: EncryptedSyncStatus?
          }
          let result = try decoder.decode(ResetResponse.self, from: data)
          guard result.reset else { throw AccountResponseError.invalid }
          applySyncStatus(result.status ?? EncryptedSyncStatus(authState: status?.authState ?? "signed_out"))
        } else if let updatedStatus = try? decoder.decode(AccountStatus.self, from: data),
                  updatedStatus.authentication != .unsupported
        {
          apply(updatedStatus)
        } else if let syncStatus = try? decoder.decode(EncryptedSyncStatus.self, from: data) {
          applySyncStatus(syncStatus)
        } else {
          await load()
        }
        await afterCommit?()
      }.value
    } catch let coreError as CoreBridgeError {
      let message = AccountSyncErrorCatalog.message(for: coreError.code)
      self.error = message
      await refreshLocalSyncStatusOnly()
      throw CoreBridgeError(code: coreError.code, message: message)
    } catch {
      self.error = error.localizedDescription
      await refreshLocalSyncStatusOnly()
      throw error
    }
  }

  private func schedulePoll(revision: UUID) {
    pollingTask?.cancel()
    guard let flow else {
      isPolling = false
      return
    }
    isPolling = true
    let delay = max(1.0, min(Double(flow.intervalSeconds), max(0, flow.expiresAt.timeIntervalSinceNow)))
    pollingTask = Task { @MainActor [weak self] in
      do {
        try await Task.sleep(nanoseconds: UInt64(delay * 1_000_000_000))
      } catch {
        return
      }
      await self?.pollOnce(revision: revision)
    }
  }

  private func pollOnce(revision: UUID) async {
    guard !isClosed, revision == flowRevision, let activeFlow = flow else {
      isPolling = false
      return
    }
    guard activeFlow.expiresAt > Date() else {
      clearFlow()
      error = "登录代码已过期，请主动重新开始登录。"
      return
    }

    do {
      let data = try await core.send(action: "pollGithubDeviceFlow", payload: [
        "deviceCode": activeFlow.deviceCode,
      ])
      guard revision == flowRevision else { return }
      let response = try JSONDecoder().decode(AccountPollResponse.self, from: data)
      switch response.status {
      case "pending", "slow_down":
        if response.slowDown == true || response.status == "slow_down" {
          self.flow?.intervalSeconds = min(3600, activeFlow.intervalSeconds + 5)
        }
        schedulePoll(revision: revision)
      case "signed_in", "authorized":
        if let next = response.state, next.profileLogin != nil {
          apply(next)
        }
        stateRevision &+= 1
        invalidateLoadDedupe()
        clearFlow()
        await load(forceRefreshSync: true, bypassCooldown: true)
        scheduleAutoSyncIfNeeded()
      case "expired":
        clearFlow()
        error = "登录代码已过期，请主动重新开始登录。"
      case "error":
        cancelPollingOnly()
        error = "登录检查失败，已暂停轮询。"
      default:
        throw AccountResponseError.invalid
      }
    } catch {
      guard revision == flowRevision else { return }
      cancelPollingOnly()
      if let coreError = error as? CoreBridgeError {
        self.error = AccountSyncErrorCatalog.message(for: coreError.code)
      } else {
        self.error = "登录检查失败，已暂停轮询。"
      }
    }
  }

  private var canAutoSyncPendingChanges: Bool {
    guard !isOffline,
          let status,
          status.profileLogin != nil,
          status.sync.isEnabled,
          let e2ee = status.sync.e2ee,
          e2ee.isUnlocked,
          e2ee.summaryState == .unlocked
    else {
      return false
    }
    return e2ee.hasPendingLocalChanges
  }

  private func refreshAndAutoSync(bypassCooldown: Bool) async {
    guard !isClosed, !busy, flow == nil else { return }
    await load(forceRefreshSync: true, bypassCooldown: bypassCooldown)
    await syncIfPending()
  }

  private func scheduleAutoSyncIfNeeded() {
    guard !isClosed, canAutoSyncPendingChanges, autoSyncTask == nil else { return }
    Task { @MainActor [weak self] in
      await self?.syncIfPending()
    }
  }

  private func invalidateLoadDedupe() {
    pendingForceRefreshAfterLoad = false
    lastSuccessfulSyncProbeAt = nil
    lastSuccessfulSyncProbeRevision = nil
    lastLoadFailed = false
  }

  private func cancelPollingOnly() {
    pollingTask?.cancel()
    pollingTask = nil
    isPolling = false
  }

  private func clearFlow() {
    flowRevision = UUID()
    cancelPollingOnly()
    flow = nil
  }

  private func applySyncStatus(_ syncStatus: EncryptedSyncStatus) {
    let base = status ?? AccountStatus(
      schemaVersion: 2,
      authState: syncStatus.authState,
      account: syncStatus.account.map { .init(githubID: UInt64($0.githubId), login: $0.login) },
      identityState: syncStatus.account == nil ? "unresolved" : "cached_offline",
      capabilities: .init(encryptedSync: true),
      sync: .init(available: true, allowedDocuments: AccountStatus.mobileWhitelistDocuments)
    )
    apply(mergeSyncStatus(syncStatus, into: base))
  }

  private func mergeSyncStatus(_ syncStatus: EncryptedSyncStatus, into base: AccountStatus) -> AccountStatus {
    AccountStatus(
      schemaVersion: base.schemaVersion,
      authState: base.authState,
      account: base.account,
      identityState: base.identityState,
      capabilities: base.capabilities,
      sync: AccountStatus.Sync(
        available: base.sync.available,
        reason: base.sync.reason,
        allowedDocuments: base.sync.allowedDocuments.isEmpty
          ? AccountStatus.mobileWhitelistDocuments
          : base.sync.allowedDocuments,
        e2ee: syncStatus,
        customServerConfigured: base.sync.customServerConfigured,
        customServerOrigin: base.sync.customServerOrigin,
        autoSyncEnabled: base.sync.autoSyncEnabled,
        keyRemembered: base.sync.keyRemembered,
        consentVersion: syncStatus.consentVersion ?? base.sync.consentVersion
      )
    )
  }

  private func apply(_ next: AccountStatus) {
    status = next
    isOffline = next.isOfflineCached
    if next.profileLogin != nil {
      cache.save(next)
    } else if next.authentication == .signedOut {
      cache.clear()
    }
  }

  /// Decodes BOTH `platforms/ios-host/src/account_sync.rs`'s `getAuthStatus` wire JSON
  /// (`{ signedIn, login, githubId, offlineCached }`) and rich `AccountStatus` DTOs.
  private static func decodeAuthStatus(from data: Data) throws -> AccountStatus {
    if let direct = try? JSONDecoder().decode(AccountStatus.self, from: data) {
      return direct
    }
    struct WireAuth: Decodable {
      let signedIn: Bool
      let login: String?
      let githubId: String?
      let offlineCached: Bool?
    }
    let wire = try JSONDecoder().decode(WireAuth.self, from: data)
    let sync = AccountStatus.Sync(available: true, allowedDocuments: AccountStatus.mobileWhitelistDocuments)
    if !wire.signedIn {
      return AccountStatus(
        schemaVersion: 2,
        authState: "signed_out",
        account: nil,
        identityState: "unresolved",
        capabilities: .init(encryptedSync: true),
        sync: sync
      )
    }
    if let login = wire.login, !login.isEmpty {
      let parsedID = wire.githubId.flatMap(UInt64.init)
      let identityState: String
      if wire.offlineCached == true {
        identityState = "cached_offline"
      } else if parsedID != nil {
        identityState = "verified_identity"
      } else {
        identityState = "verified_login_only"
      }
      return AccountStatus(
        schemaVersion: 2,
        authState: "signed_in",
        account: .init(githubID: parsedID, login: login),
        identityState: identityState,
        capabilities: .init(encryptedSync: true),
        sync: sync
      )
    }
    return AccountStatus(
      schemaVersion: 2,
      authState: "unverified",
      account: nil,
      identityState: "unresolved",
      capabilities: .init(encryptedSync: true),
      sync: sync
    )
  }
}
