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

  enum PrepareEnableOutcome: Equatable {
    case create(observedRevision: String?)
    case unlock
    case restoreReview
    case ready
  }

  @Published private(set) var status: AccountStatus?
  @Published private(set) var disclosure: SyncDisclosurePayload?
  @Published private(set) var flow: DeviceFlow?
  @Published private(set) var busy = false
  @Published private(set) var error: String?
  @Published private(set) var isOffline = false
  @Published private(set) var restorePreview: RestorePreview?
  @Published private(set) var isPolling = false
  @Published private(set) var localRecoveryReport: LocalSyncRecoveryReport?
  @Published private(set) var localRecoveryLoading = false
  @Published private(set) var localRecoveryInspecting = false
  @Published private(set) var localRecoveryError: String?
  @Published private(set) var quarantinedInspection: LocalSyncQuarantinedSummary?
  @Published private(set) var externalStatus: ExternalSyncStatus?
  @Published private(set) var externalBusy = false
  @Published private(set) var externalPausePending = false
  @Published private(set) var externalActiveOperation: ExternalSyncActiveOperation?
  @Published private(set) var externalError: String?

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
  private var localRecoveryEpoch: UInt64 = 0
  private var externalStateRevision: UInt64 = 0
  private var externalOperationInFlight = false
  private var externalOpSequence: UInt64 = 0
  private var externalPauseSequence: UInt64 = 0
  private var externalPauseCommitSequence: UInt64 = 0
  private var externalOperationError: String?
  private var externalRefreshTask: Task<Void, Never>?
  private var externalRefreshID: UUID?
  private var externalRefreshPending = false
  private var syncEventRefreshTask: Task<Void, Never>?
  private var isClosed = false

  var externalDisconnectInFlight: Bool {
    externalOperationInFlight && externalActiveOperation == .disconnect
  }

  var isOfficialSyncActive: Bool {
    status?.sync.isEnabled == true
      || status?.sync.e2ee?.isSyncing == true
      || !(status?.sync.e2ee?.taskId?.isEmpty ?? true)
      || !(status?.sync.e2ee?.pendingOperationId?.isEmpty ?? true)
  }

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
    externalRefreshTask?.cancel()
    syncEventRefreshTask?.cancel()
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
    externalRefreshPending = false
    externalRefreshTask?.cancel()
    externalRefreshTask = nil
    externalRefreshID = nil
    syncEventRefreshTask?.cancel()
    syncEventRefreshTask = nil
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
      Task { @MainActor [weak self] in
        await self?.loadExternalStatus()
      }
      return
    }
    Task { @MainActor [weak self] in
      await self?.refreshAndAutoSync(bypassCooldown: true)
    }
  }

  /// Strictly read-only reaction to CoreHost `cloudSyncStateChanged` events.
  /// Never starts duplicate uploads or bypasses lock/review states.
  func handleCoreSyncStateChanged() {
    guard !isClosed else { return }
    if syncEventRefreshTask != nil {
      externalRefreshPending = true
      return
    }
    syncEventRefreshTask = Task { @MainActor [weak self] in
      guard let self else { return }
      defer { self.syncEventRefreshTask = nil }
      while !self.isClosed {
        self.externalRefreshPending = false
        await self.loadExternalStatus()
        await self.refreshLocalSyncStatusOnly()
        if !self.externalRefreshPending {
          break
        }
      }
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
        await self.loadExternalStatus()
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

      // An unverified Keychain token while offline must not wipe the cached verified username,
      // yet we still read local sync status so custom-server / consented state stays accurate.
      if next.authentication == .unverified, let cached = status, cached.profileLogin != nil {
        isOffline = true
        lastLoadFailed = true
        lastSuccessfulSyncProbeAt = nil
        lastSuccessfulSyncProbeRevision = nil
        if let syncData = try? await core.send(action: "getSyncStatus", payload: ["refresh": false]),
           let syncStatus = try? JSONDecoder().decode(EncryptedSyncStatus.self, from: syncData),
           !isClosed, stateRevision == revision
        {
          apply(mergeSyncStatus(syncStatus, into: cached))
        }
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
      if let syncData = try? await core.send(action: "getSyncStatus", payload: ["refresh": false]),
         let syncStatus = try? JSONDecoder().decode(EncryptedSyncStatus.self, from: syncData),
         !isClosed, stateRevision == revision
      {
        applySyncStatus(syncStatus)
      }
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

    let preserveCustomSync = status?.sync.isCustomServerConfigured == true
    let previousSync = status?.sync

    _ = try await core.send(action: "signOutGithub", payload: [:])
    stateRevision &+= 1
    invalidateLoadDedupe()
    cache.clear()
    if !preserveCustomSync {
      autoSyncTask?.cancel()
      autoSyncTask = nil
      restorePreview = nil
    }

    var nextSync = preserveCustomSync
      ? (previousSync ?? .init(available: true, allowedDocuments: AccountStatus.mobileWhitelistDocuments))
      : .init(available: true, allowedDocuments: AccountStatus.mobileWhitelistDocuments)
    if preserveCustomSync,
       let syncData = try? await core.send(action: "getSyncStatus", payload: ["refresh": false]),
       let syncStatus = try? JSONDecoder().decode(EncryptedSyncStatus.self, from: syncData)
    {
      nextSync = AccountStatus.Sync(
        available: nextSync.available,
        reason: nextSync.reason,
        allowedDocuments: syncStatus.whitelistedDocuments ?? AccountStatus.mobileWhitelistDocuments,
        e2ee: syncStatus,
        customServerConfigured: syncStatus.customServerConfigured,
        customServerOrigin: syncStatus.customServerOrigin,
        autoSyncEnabled: syncStatus.enabled,
        keyRemembered: syncStatus.keyRemembered,
        consentVersion: syncStatus.consentVersion
      )
    }

    status = AccountStatus(
      schemaVersion: 2,
      authState: "signed_out",
      account: nil,
      identityState: "unresolved",
      capabilities: .init(encryptedSync: true),
      sync: nextSync
    )
    isOffline = false
  }

  // MARK: - 8-Class Whitelist E2EE Cloud Sync Lifecycle

  @discardableResult
  func loadDisclosure() async throws -> SyncDisclosurePayload {
    let data = try await core.send(action: "getSyncDisclosure", payload: [:])
    let payload = try JSONDecoder().decode(SyncDisclosurePayload.self, from: data)
    guard !payload.consentVersion.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
      throw AccountResponseError.invalid
    }
    disclosure = payload
    return payload
  }

  func currentDisclosureScope() -> SyncDisclosureScope? {
    guard let e2ee = status?.sync.e2ee else { return nil }
    return SyncDisclosureScope(
      serviceOrigin: e2ee.serviceOrigin,
      authMode: e2ee.authMode,
      accountId: e2ee.account?.githubId,
      vaultId: e2ee.vaultId
    )
  }

  func prepareEnableSync(
    consentAccepted: Bool = false,
    consentVersion: String? = nil,
    scope: SyncDisclosureScope? = nil
  ) async throws -> PrepareEnableOutcome {
    guard !isClosed else { throw CancellationError() }
    guard externalStatus?.isConfigured != true else {
      let message = AccountSyncErrorCatalog.message(for: "external_sync_configured")
      self.error = message
      throw CoreBridgeError(code: "external_sync_configured", message: message)
    }
    guard !busy else { throw ApplicationFailure.busy }
    busy = true
    error = nil
    defer { busy = false }

    var payload: [String: Any] = ["consentAccepted": consentAccepted]
    if let consentVersion, !consentVersion.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
      payload["consentVersion"] = consentVersion
    }
    if let activeScope = scope ?? currentDisclosureScope() {
      payload["expectedServiceOrigin"] = activeScope.serviceOrigin
      if let authMode = activeScope.authMode, !authMode.isEmpty {
        payload["expectedAuthMode"] = authMode
      }
      if activeScope.accountId != nil || activeScope.vaultId != nil {
        payload["expectedScope"] = activeScope.payloadDictionary
      }
    }

    do {
      let data = try await core.send(action: "prepareEnableSync", payload: payload)
      stateRevision &+= 1
      invalidateLoadDedupe()
      let syncStatus = try JSONDecoder().decode(EncryptedSyncStatus.self, from: data)
      applySyncStatus(syncStatus)
      switch syncStatus.nextStep {
      case "create":
        return .create(observedRevision: syncStatus.remoteRevision)
      case "unlock":
        return .unlock
      case "restore_review":
        return .restoreReview
      case "ready":
        return .ready
      default:
        throw AccountResponseError.invalid
      }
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

  func setSyncServerOrigin(_ origin: String, token: String = "", connect: Bool = true) async throws {
    let trimmedOrigin = origin.trimmingCharacters(in: .whitespacesAndNewlines)
    let trimmedToken = token.trimmingCharacters(in: .whitespacesAndNewlines)
    if !trimmedOrigin.isEmpty && trimmedToken.isEmpty {
      let message = "请填写自建同步服务器的访问 Token。"
      self.error = message
      throw CoreBridgeError(code: "invalid_argument", message: message)
    }
    if trimmedOrigin.isEmpty && !trimmedToken.isEmpty {
      let message = "填写访问 Token 时必须同时填写服务器地址。"
      self.error = message
      throw CoreBridgeError(code: "invalid_argument", message: message)
    }
    try await mutateSync(
      action: "setSyncServerOrigin",
      payload: [
        "origin": trimmedOrigin,
        "token": trimmedToken,
        "connect": connect,
      ]
    ) {
      self.restorePreview = nil
    }
  }

  func signInWithSyncToken() async throws {
    try await mutateSync(action: "signInWithSyncToken", payload: [:])
  }

  func signOutCustomSync() async throws {
    try await mutateSync(action: "signOutCustomSync", payload: [:]) {
      self.autoSyncTask?.cancel()
      self.autoSyncTask = nil
      self.restorePreview = nil
    }
  }

  func setSyncEnabled(_ enabled: Bool) async throws {
    if enabled && externalStatus?.isConfigured == true {
      let message = AccountSyncErrorCatalog.message(for: "external_sync_configured")
      self.error = message
      throw CoreBridgeError(code: "external_sync_configured", message: message)
    }
    try await mutateSync(action: "setSyncEnabled", payload: ["enabled": enabled])
    if enabled {
      scheduleAutoSyncIfNeeded()
    }
  }

  func enableEncryptedSync(
    password: String,
    passwordConfirmation: String? = nil,
    rememberKey: Bool = false,
    consentAccepted: Bool = false,
    consentVersion: String? = nil,
    observedRevision: String? = nil,
    expectedStep: String? = nil,
    scope: SyncDisclosureScope? = nil
  ) async throws {
    guard externalStatus?.isConfigured != true else {
      let message = AccountSyncErrorCatalog.message(for: "external_sync_configured")
      self.error = message
      throw CoreBridgeError(code: "external_sync_configured", message: message)
    }
    guard SyncPasswordPolicy.meetsBasicRequirements(password) else {
      throw CoreBridgeError(code: "weak_password", message: AccountSyncErrorCatalog.message(for: "weak_password"))
    }
    if let passwordConfirmation, passwordConfirmation != password {
      throw CoreBridgeError(
        code: "password_confirmation_mismatch",
        message: AccountSyncErrorCatalog.message(for: "password_confirmation_mismatch")
      )
    }
    let resolvedVersion = consentVersion ?? status?.sync.e2ee?.currentConsentVersion
    let consentSatisfied = status?.sync.e2ee?.isConsentCurrent == true || consentAccepted
    guard let resolvedVersion, !resolvedVersion.isEmpty, consentSatisfied else {
      throw CoreBridgeError(
        code: "consent_required",
        message: AccountSyncErrorCatalog.message(for: "consent_required")
      )
    }
    var payload: [String: Any] = [
      "password": password,
      "rememberKey": rememberKey,
      "consentAccepted": consentAccepted,
      "consentVersion": resolvedVersion,
    ]
    if let passwordConfirmation {
      payload["passwordConfirmation"] = passwordConfirmation
    }
    if let observedRevision, !observedRevision.isEmpty {
      payload["observedRevision"] = observedRevision
    }
    if let expectedStep, !expectedStep.isEmpty {
      payload["expectedStep"] = expectedStep
    }
    if let activeScope = scope ?? currentDisclosureScope() {
      payload["expectedServiceOrigin"] = activeScope.serviceOrigin
      if let authMode = activeScope.authMode, !authMode.isEmpty {
        payload["expectedAuthMode"] = authMode
      }
      if activeScope.accountId != nil || activeScope.vaultId != nil {
        payload["expectedScope"] = activeScope.payloadDictionary
      }
    }
    try await mutateSync(action: "enableEncryptedSync", payload: payload) {
      if self.status?.sync.e2ee?.nextStep != "restore_review" && self.status?.sync.e2ee?.nextStep != "unlock" {
        await self.onSyncDataChanged?()
      }
    }
    scheduleAutoSyncIfNeeded()
  }

  func unlockEncryptedSync(
    password: String,
    rememberKey: Bool = false,
    enableIfReady: Bool = false
  ) async throws {
    try await mutateSync(
      action: "unlockEncryptedSync",
      payload: [
        "password": password,
        "rememberKey": rememberKey,
        "enableIfReady": enableIfReady,
      ]
    ) {
      await self.onSyncDataChanged?()
    }
    scheduleAutoSyncIfNeeded()
  }

  func lockEncryptedSync() async throws {
    try await mutateSync(action: "lockEncryptedSync", payload: [:])
  }

  func changeSyncPassword(
    oldPassword: String,
    newPassword: String,
    confirmation: String? = nil,
    rememberKey: Bool = false
  ) async throws {
    guard SyncPasswordPolicy.meetsBasicRequirements(newPassword) else {
      throw CoreBridgeError(code: "weak_password", message: AccountSyncErrorCatalog.message(for: "weak_password"))
    }
    if let confirmation, confirmation != newPassword {
      throw CoreBridgeError(
        code: "password_confirmation_mismatch",
        message: AccountSyncErrorCatalog.message(for: "password_confirmation_mismatch")
      )
    }
    var payload: [String: Any] = [
      "oldPassword": oldPassword,
      "newPassword": newPassword,
      "rememberKey": rememberKey,
    ]
    if let confirmation {
      payload["confirmation"] = confirmation
    }
    try await mutateSync(action: "changeSyncPassword", payload: payload)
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
    var payload: [String: Any] = [
      "choices": rawChoices,
      "mode": mode.rawValue,
    ]
    if let previewID = restorePreview?.previewId, !previewID.isEmpty {
      payload["previewId"] = previewID
    }
    try await mutateSync(action: "resolveSyncConflicts", payload: payload) {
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

  // MARK: - Offline Local Sync Recovery (No Sign-In or Network Required)

  /// Strictly read-only query executed off the main thread by CoreHost. Never writes.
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
      let data = try await core.send(action: "getLocalSyncRecoveryReport", payload: [:])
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
    try await mutateLocalRecovery("retryLocalSyncRecovery")
  }

  @discardableResult
  func quarantineLocalSyncRecovery() async throws -> LocalSyncRecoveryReport {
    try await mutateLocalRecovery("quarantineLocalSyncRecovery")
  }

  @discardableResult
  func acceptQuarantinedLocalState(quarantineID: String) async throws -> LocalSyncRecoveryReport {
    guard localRecoveryReport?.activeQuarantine?.quarantineId == quarantineID else {
      throw CancellationError()
    }
    return try await mutateLocalRecovery(
      "acceptQuarantinedLocalState", payload: ["quarantineId": quarantineID]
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
      invalidateLoadDedupe()
      await refreshLocalSyncStatusOnly()
      NotificationCenter.default.post(name: .openlessCoreSyncStateChanged, object: nil)
      await onSyncDataChanged?()
      return report
    } catch is CancellationError {
      throw CancellationError()
    } catch {
      let code = (error as? CoreBridgeError)?.code ?? "recovery_required"
      let message = AccountSyncErrorCatalog.message(for: code)
      await refreshLocalRecoveryReport()
      await refreshLocalSyncStatusOnly()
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
        action: "inspectQuarantinedSyncRecovery",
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

  // MARK: - External Object-Store E2EE Sync (No GitHub Sign-In Required)

  /// Strictly read-only status refresh guarded by `externalStateRevision` so late responses
  /// never clobber a newer configure, unlock, pause, conflict resolution, or disconnect.
  func loadExternalStatus() async {
    guard !isClosed else { return }
    if let existing = externalRefreshTask {
      externalRefreshPending = true
      await existing.value
      return
    }
    guard !externalOperationInFlight, !externalPausePending else { return }

    let refreshID = UUID()
    externalRefreshID = refreshID
    let task = Task { @MainActor [weak self] in
      guard let self else { return }
      defer {
        if self.externalRefreshID == refreshID {
          self.externalRefreshTask = nil
          self.externalRefreshID = nil
        }
      }
      while !self.isClosed, !self.externalOperationInFlight, !self.externalPausePending {
        self.externalRefreshPending = false
        let revision = self.externalStateRevision
        do {
          let data = try await self.core.send(action: "cloudSyncExternalStatus", payload: [:])
          guard !self.isClosed,
                !self.externalOperationInFlight,
                !self.externalPausePending,
                self.externalStateRevision == revision else {
            return
          }
          let next = try JSONDecoder().decode(ExternalSyncStatus.self, from: data)
          self.applyExternalStatus(next)
        } catch is CancellationError {
          return
        } catch {
          // Keep last confirmed read-only external status when offline or unavailable.
        }
        if !self.externalRefreshPending {
          break
        }
      }
    }
    externalRefreshTask = task
    await task.value
  }

  @discardableResult
  func configureExternalSync(
    config: ExternalSyncConfig,
    password: String,
    passwordConfirmation: String,
    remember: Bool,
    consent: Bool,
    updatingCredentials: Bool = false
  ) async throws -> ExternalSyncStatus {
    guard consent else {
      let message = AccountSyncErrorCatalog.message(for: "consent_required")
      externalError = message
      throw CoreBridgeError(code: "consent_required", message: message)
    }
    if isOfficialSyncActive {
      let message = AccountSyncErrorCatalog.message(for: "official_sync_enabled")
      externalError = message
      throw CoreBridgeError(code: "official_sync_enabled", message: message)
    }
    if updatingCredentials {
      guard let current = externalStatus, current.isConfigured else {
        let message = NSLocalizedString("尚未配置外部同步目标。", comment: "")
        externalError = message
        throw CoreBridgeError(code: "external_not_configured", message: message)
      }
      guard !current.enabled, current.provider == config.provider else {
        let message = NSLocalizedString("目标与当前已暂停配置不一致。请核对同一服务、地址、WebDAV 用户名与 GitHub 分支，或先断开后重新配置。", comment: "")
        externalError = message
        throw CoreBridgeError(code: "external_target_mismatch", message: message)
      }
    }
    if let validationMessage = config.validationErrorMessage() {
      externalError = validationMessage
      throw CoreBridgeError(code: "invalid_config", message: validationMessage)
    }
    guard SyncPasswordPolicy.meetsBasicRequirements(password) else {
      let message = AccountSyncErrorCatalog.message(for: "weak_password")
      externalError = message
      throw CoreBridgeError(code: "weak_password", message: message)
    }
    guard password == passwordConfirmation else {
      let message = AccountSyncErrorCatalog.message(for: "password_confirmation_mismatch")
      externalError = message
      throw CoreBridgeError(code: "password_confirmation_mismatch", message: message)
    }

    let payload: [String: Any] = [
      "config": config.payloadDictionary(),
      "password": password,
      "passwordConfirmation": passwordConfirmation,
      "remember": remember,
      "consent": true,
      "updateCredentials": updatingCredentials,
    ]
    return try await mutateExternalSync(
      action: "cloudSyncExternalConfigure",
      payload: payload,
      operation: .configure(updateCredentials: updatingCredentials)
    ) { next in
      if !updatingCredentials && !next.locked && !next.needsReview && !next.hasError {
        await self.onSyncDataChanged?()
      }
    }
  }

  @discardableResult
  func unlockExternalSync(password: String, remember: Bool) async throws -> ExternalSyncStatus {
    guard !password.isEmpty else {
      let message = AccountSyncErrorCatalog.message(for: "invalid_argument")
      externalError = message
      throw CoreBridgeError(code: "invalid_argument", message: message)
    }
    return try await mutateExternalSync(
      action: "cloudSyncExternalUnlock",
      payload: [
        "password": password,
        "remember": remember,
      ],
      operation: .unlock
    ) { next in
      if !next.locked && !next.needsReview && !next.hasError {
        await self.onSyncDataChanged?()
      }
    }
  }

  @discardableResult
  func syncExternalNow() async throws -> ExternalSyncStatus {
    guard let current = externalStatus, current.isConfigured else {
      let message = AccountSyncErrorCatalog.message(for: "invalid_argument")
      externalError = message
      throw CoreBridgeError(code: "invalid_argument", message: message)
    }
    guard !current.busy, !externalPausePending else { throw ApplicationFailure.busy }
    if current.locked {
      let message = AccountSyncErrorCatalog.message(for: "unlock_required")
      externalError = message
      throw CoreBridgeError(code: "unlock_required", message: message)
    }
    if current.needsReview {
      let message = AccountSyncErrorCatalog.message(for: "restore_review_required")
      externalError = message
      throw CoreBridgeError(code: "restore_review_required", message: message)
    }
    if !current.enabled {
      let message = AccountSyncErrorCatalog.message(for: "sync_disabled")
      externalError = message
      throw CoreBridgeError(code: "sync_disabled", message: message)
    }
    return try await mutateExternalSync(
      action: "cloudSyncExternalSyncNow",
      payload: [:],
      operation: .syncNow
    ) { next in
      if !next.locked && !next.needsReview && !next.hasError {
        await self.onSyncDataChanged?()
      }
    }
  }

  @discardableResult
  func resolveExternalConflict(review: String, choice: ExternalSyncChoice) async throws -> ExternalSyncStatus {
    guard !review.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
      let message = AccountSyncErrorCatalog.message(for: "invalid_argument")
      externalError = message
      throw CoreBridgeError(code: "invalid_argument", message: message)
    }
    if let live = externalStatus {
      if live.locked {
        let message = AccountSyncErrorCatalog.message(for: "unlock_required")
        externalError = message
        throw CoreBridgeError(code: "unlock_required", message: message)
      }
      if live.review != review || !live.conflicts.isEmpty {
        let message = AccountSyncErrorCatalog.message(for: "stale_review")
        externalError = message
        throw CoreBridgeError(code: "stale_review", message: message)
      }
    }
    return try await mutateExternalSync(
      action: "cloudSyncExternalResolve",
      payload: [
        "review": review,
        "choice": choice.rawValue,
      ],
      operation: .resolve
    ) { next in
      if !next.locked && !next.needsReview && !next.hasError {
        await self.onSyncDataChanged?()
      }
    }
  }

  /// Resolves per-item external conflicts over the existing `cloudSyncExternalResolve` action.
  /// Payload sends `{ review, choices: { opaqueId: "local" | "remote" } }` without `choice`.
  @discardableResult
  func resolveExternalConflictItems(
    review: String,
    choices: [String: ExternalSyncChoice]
  ) async throws -> ExternalSyncStatus {
    guard !review.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
      let message = AccountSyncErrorCatalog.message(for: "invalid_argument")
      externalError = message
      throw CoreBridgeError(code: "invalid_argument", message: message)
    }
    guard !choices.isEmpty, choices.keys.allSatisfy({ !$0.isEmpty }) else {
      let code = choices.isEmpty ? "sync_conflict_choice_required" : "invalid_argument"
      let message = AccountSyncErrorCatalog.message(for: code)
      externalError = message
      throw CoreBridgeError(code: code, message: message)
    }
    if let live = externalStatus {
      if live.locked {
        let message = AccountSyncErrorCatalog.message(for: "unlock_required")
        externalError = message
        throw CoreBridgeError(code: "unlock_required", message: message)
      }
      if live.review != review {
        let message = AccountSyncErrorCatalog.message(for: "stale_review")
        externalError = message
        throw CoreBridgeError(code: "stale_review", message: message)
      }
      if let errorCode = ExternalSyncConflictLabels.validateChoices(
        conflicts: live.conflicts,
        choices: choices
      ) {
        let message = AccountSyncErrorCatalog.message(for: errorCode)
        externalError = message
        throw CoreBridgeError(code: errorCode, message: message)
      }
    }
    let rawChoices = choices.mapValues(\.rawValue)
    return try await mutateExternalSync(
      action: "cloudSyncExternalResolve",
      payload: [
        "review": review,
        "choices": rawChoices,
      ],
      operation: .resolve
    ) { next in
      if !next.locked && !next.needsReview && !next.hasError {
        await self.onSyncDataChanged?()
      }
    }
  }

  @discardableResult
  func setExternalSyncEnabled(_ enabled: Bool) async throws -> ExternalSyncStatus {
    if !enabled {
      return try await requestExternalPause()
    }
    if isOfficialSyncActive {
      let message = AccountSyncErrorCatalog.message(for: "official_sync_enabled")
      externalError = message
      throw CoreBridgeError(code: "official_sync_enabled", message: message)
    }
    return try await mutateExternalSync(
      action: "cloudSyncExternalSetEnabled",
      payload: ["enabled": true],
      operation: .setEnabled(true)
    )
  }

  @discardableResult
  func disconnectExternalSync() async throws -> ExternalSyncStatus {
    try await mutateExternalSync(
      action: "cloudSyncExternalDisconnect",
      payload: [:],
      operation: .disconnect
    )
  }

  /// Queues `setEnabled(false)` even while another transfer or auto-sync holds Core's lock.
  /// Core records the stop signal first and waits for the lock without aborting the transfer.
  private func requestExternalPause() async throws -> ExternalSyncStatus {
    try Task.checkCancellation()
    guard !isClosed else { throw CancellationError() }
    guard let current = externalStatus, current.isConfigured else {
      let message = NSLocalizedString("尚未配置外部同步目标。", comment: "")
      externalError = message
      throw CoreBridgeError(code: "external_not_configured", message: message)
    }
    guard current.enabled else {
      return current
    }
    guard !externalPausePending, !externalDisconnectInFlight else {
      throw ApplicationFailure.busy
    }

    externalPauseSequence &+= 1
    let pauseSeq = externalPauseSequence
    externalPausePending = true
    if !externalOperationInFlight {
      externalError = nil
    }
    externalOperationError = nil
    externalStateRevision &+= 1
    defer {
      if externalPauseSequence == pauseSeq {
        externalPausePending = false
      }
    }

    do {
      let data = try await Task { @MainActor in
        try await core.send(action: "cloudSyncExternalSetEnabled", payload: ["enabled": false])
      }.value
      guard pauseSeq == externalPauseSequence else {
        throw CancellationError()
      }
      externalPauseCommitSequence &+= 1
      externalStateRevision &+= 1
      let next = try JSONDecoder().decode(ExternalSyncStatus.self, from: data)
      let preservedError = externalOperationError
      externalOperationError = nil
      applyExternalStatus(next, preservedExplicitError: preservedError)
      return next
    } catch let coreError as CoreBridgeError {
      guard pauseSeq == externalPauseSequence else { throw CancellationError() }
      let message = AccountSyncErrorCatalog.message(for: coreError.code)
      if coreError.code != "cancelled" {
        externalError = message
      }
      if !externalOperationInFlight {
        await refreshExternalStatusSnapshotAfterFailure()
      }
      throw CoreBridgeError(code: coreError.code, message: message)
    } catch is CancellationError {
      throw CancellationError()
    } catch {
      guard pauseSeq == externalPauseSequence else { throw CancellationError() }
      let message = AccountSyncErrorCatalog.message(for: "transport_failed")
      externalError = message
      if !externalOperationInFlight {
        await refreshExternalStatusSnapshotAfterFailure()
      }
      throw CoreBridgeError(code: "transport_failed", message: message)
    }
  }

  private func mutateExternalSync(
    action: String,
    payload: [String: Any],
    operation: ExternalSyncActiveOperation,
    afterCommit: (@MainActor (ExternalSyncStatus) async -> Void)? = nil
  ) async throws -> ExternalSyncStatus {
    try Task.checkCancellation()
    guard !isClosed else { throw CancellationError() }
    guard !externalOperationInFlight, !externalPausePending, externalStatus?.busy != true else {
      throw ApplicationFailure.busy
    }
    externalOperationInFlight = true
    externalActiveOperation = operation
    externalBusy = true
    externalError = nil
    externalOperationError = nil
    externalOpSequence &+= 1
    let opSeq = externalOpSequence
    let pauseCommitAtStart = externalPauseCommitSequence
    externalStateRevision &+= 1
    defer {
      if externalOpSequence == opSeq {
        externalOperationInFlight = false
        externalActiveOperation = nil
        externalBusy = false
      }
    }

    do {
      let data = try await Task { @MainActor in
        try await core.send(action: action, payload: payload)
      }.value
      let next = try JSONDecoder().decode(ExternalSyncStatus.self, from: data)
      let supersededByPause = externalPauseCommitSequence > pauseCommitAtStart
      if supersededByPause {
        // Keep the committed paused status intact while preserving the op's own outcome.
        if let code = next.error, !code.isEmpty {
          externalError = AccountSyncErrorCatalog.message(for: code)
        }
        if let afterCommit {
          await afterCommit(next)
        }
        return next
      }
      externalStateRevision &+= 1
      if externalPausePending {
        if let code = next.error, !code.isEmpty {
          externalOperationError = AccountSyncErrorCatalog.message(for: code)
        }
        applyExternalStatus(next, preservedExplicitError: externalOperationError)
        if let afterCommit {
          await afterCommit(next)
        }
        return next
      }
      applyExternalStatus(next)
      if let afterCommit {
        await afterCommit(next)
      }
      return next
    } catch let coreError as CoreBridgeError {
      let isUpdateCredentials: Bool = {
        if case .configure(let updateCredentials) = operation {
          return updateCredentials
        }
        return false
      }()
      let message = (isUpdateCredentials && coreError.code == "external_target_mismatch")
        ? NSLocalizedString("目标与当前已暂停配置不一致。请核对同一服务、地址、WebDAV 用户名与 GitHub 分支，或先断开后重新配置。", comment: "")
        : AccountSyncErrorCatalog.message(for: coreError.code)
      let supersededByPause = externalPauseCommitSequence > pauseCommitAtStart
      if coreError.code != "cancelled" {
        if externalPausePending {
          externalOperationError = message
        }
        externalError = message
      }
      if !supersededByPause && !externalPausePending {
        await refreshExternalStatusSnapshotAfterFailure()
      }
      throw CoreBridgeError(code: coreError.code, message: message)
    } catch is CancellationError {
      throw CancellationError()
    } catch {
      let message = AccountSyncErrorCatalog.message(for: "transport_failed")
      let supersededByPause = externalPauseCommitSequence > pauseCommitAtStart
      if externalPausePending {
        externalOperationError = message
      }
      externalError = message
      if !supersededByPause && !externalPausePending {
        await refreshExternalStatusSnapshotAfterFailure()
      }
      throw CoreBridgeError(code: "transport_failed", message: message)
    }
  }

  private func refreshExternalStatusSnapshotAfterFailure() async {
    guard !isClosed else { return }
    let revision = externalStateRevision
    if let data = try? await core.send(action: "cloudSyncExternalStatus", payload: [:]),
       !isClosed,
       externalStateRevision == revision,
       let next = try? JSONDecoder().decode(ExternalSyncStatus.self, from: data)
    {
      applyExternalStatus(next, preserveExplicitError: true)
    }
  }

  private func applyExternalStatus(
    _ next: ExternalSyncStatus,
    preserveExplicitError: Bool = false,
    preservedExplicitError: String? = nil
  ) {
    externalStatus = next
    if let code = next.error, !code.isEmpty {
      externalError = AccountSyncErrorCatalog.message(for: code)
    } else if let preservedExplicitError, !preservedExplicitError.isEmpty {
      externalError = preservedExplicitError
    } else if !preserveExplicitError {
      externalError = nil
    }
  }

  // MARK: - Private Polling & State Helpers

  private func refreshLocalSyncStatusOnly() async {
    guard !isClosed else { return }
    let revision = stateRevision
    if let syncData = try? await core.send(action: "getSyncStatus", payload: ["refresh": false]),
       !isClosed,
       stateRevision == revision,
       let syncStatus = try? JSONDecoder().decode(EncryptedSyncStatus.self, from: syncData)
    {
      if let latest = self.status {
        apply(mergeSyncStatus(syncStatus, into: latest))
      } else {
        applySyncStatus(syncStatus)
      }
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
          externalStatus?.isConfigured != true,
          let sync = status?.sync,
          sync.hasUsableSyncIdentity,
          sync.isEnabled,
          let e2ee = sync.e2ee,
          e2ee.isConsentCurrent,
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
    let allowedDocs = (syncStatus.whitelistedDocuments?.isEmpty == false ? syncStatus.whitelistedDocuments : nil)
      ?? (base.sync.allowedDocuments.isEmpty ? AccountStatus.mobileWhitelistDocuments : base.sync.allowedDocuments)
    return AccountStatus(
      schemaVersion: base.schemaVersion,
      authState: base.authState,
      account: base.account,
      identityState: base.identityState,
      capabilities: base.capabilities,
      sync: AccountStatus.Sync(
        available: base.sync.available,
        reason: base.sync.reason,
        allowedDocuments: allowedDocs,
        e2ee: syncStatus,
        customServerConfigured: syncStatus.customServerConfigured ?? base.sync.customServerConfigured,
        customServerOrigin: syncStatus.customServerConfigured == nil
          ? base.sync.customServerOrigin
          : syncStatus.customServerOrigin,
        autoSyncEnabled: syncStatus.enabled,
        keyRemembered: syncStatus.keyRemembered ?? base.sync.keyRemembered,
        consentVersion: syncStatus.consentVersion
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
