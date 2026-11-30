import Combine
import Foundation

@MainActor
final class AccountSettings: ObservableObject {
  typealias Request = @MainActor ([String: Any]) async throws -> Data
  typealias StatusDecoder = @MainActor (Data) throws -> AccountStatus

  enum Operation {
    case loading
    case starting
    case polling
    case cancelling
    case signingOut
    case signingOutSync
    case preparingEnable
    case creatingVault
    case unlocking
    case locking
    case updatingSync
    case syncing
    case refreshingMetadata
    case previewingRestore
    case applyingRestore
    case changingPassword
    case deletingRemote
    case configuringServer
    case signingInWithToken
  }

  struct Flow: Equatable {
    let authorizationSessionID: String
    let code: String
    let expiresAt: TimeInterval
    var interval: Int
    var nextPollAt: TimeInterval

    var id: String { authorizationSessionID }
  }

  @Published private(set) var status: AccountStatus?
  @Published private(set) var operation: Operation?
  @Published private(set) var flow: Flow?
  @Published private(set) var userCode: String?
  @Published private(set) var secondsRemaining = 0
  @Published private(set) var pollingInterval = 0
  @Published private(set) var activityBusy = false
  @Published private(set) var notice: String?
  @Published private(set) var error: String?
  @Published private(set) var cancelRequested = false
  @Published private(set) var signOutRequested = false
  @Published private(set) var activeRestorePreview: RestorePreview?
  @Published private(set) var pendingConflicts: [SyncConflictItem] = []
  @Published private(set) var needsStatusReconcile = false

  @MainActor
  private final class PendingCall {
    let id: UUID
    let cancellable: Bool
    let payload: [String: Any]
    private var continuation: CheckedContinuation<Data, any Error>?
    private var requestTask: Task<Void, Never>?
    private var timeoutTask: Task<Void, Never>?

    init(id: UUID, cancellable: Bool, payload: [String: Any]) {
      self.id = id
      self.cancellable = cancellable
      self.payload = payload
    }

    func attach(
      continuation: CheckedContinuation<Data, any Error>,
      requestTask: Task<Void, Never>,
      timeoutTask: Task<Void, Never>?
    ) {
      self.continuation = continuation
      self.requestTask = requestTask
      self.timeoutTask = timeoutTask
    }

    func resume(with result: Result<Data, any Error>) {
      guard let continuation else { return }
      self.continuation = nil
      timeoutTask?.cancel()
      timeoutTask = nil
      if case .failure = result {
        requestTask?.cancel()
      }
      requestTask = nil
      continuation.resume(with: result)
    }

    func cancel() {
      resume(with: .failure(CancellationError()))
    }

    func failTimedOut() {
      resume(with: .failure(DeveloperError.rejected("transport_failed")))
    }
  }

  private var request: Request?
  private var connectedCoreObjectID: ObjectIdentifier?
  private var connectionID = UUID()
  private let observerToken = UUID()
  private let now: @MainActor () -> TimeInterval
  private let decodeStatus: StatusDecoder
  private let operationTimeoutSeconds: TimeInterval
  private let persistentCacheEnabled: Bool
  private var visible = false
  private var foreground = false
  private var pollFailed = false
  private var pendingSyncRefresh = false
  private var inFlightPollTask: Task<Void, Never>?
  private var activePendingCall: PendingCall?
  private var notificationCancellables: Set<AnyCancellable> = []

  var ready: Bool { request != nil }
  var blocked: Bool { !ready || activityBusy || operation != nil || cancelRequested || signOutRequested }
  var hasFlow: Bool { flow != nil || operation == .starting }
  var canCancel: Bool { ready && hasFlow && !cancelRequested && !signOutRequested }
  var needsPollRetry: Bool { flow != nil && pollFailed && !cancelRequested && !signOutRequested }
  var pollingPaused: Bool { hasFlow && (!visible || !foreground || activityBusy || pollFailed) }
  var isCurrentOperationCancellable: Bool {
    switch operation {
    case .loading, .preparingEnable, .syncing, .refreshingMetadata, .previewingRestore:
      return true
    default:
      return false
    }
  }

  var e2ee: EncryptedSyncStatus? { status?.sync.e2ee }
  var syncAvailable: Bool { status?.sync.available == true && status?.sync.e2ee != nil }
  var isCustomSyncSignedIn: Bool {
    status?.sync.isCustomServerConfigured == true && e2ee?.authState == "signed_in"
  }
  var isSignedInForSync: Bool {
    status?.profileLogin != nil || isCustomSyncSignedIn
  }
  var canSyncNow: Bool {
    !blocked && e2ee?.isUnlocked == true && e2ee?.enabled == true
  }

  init(core: CoreBridge?) {
    now = { ProcessInfo.processInfo.systemUptime }
    decodeStatus = { try JSONDecoder().decode(AccountStatus.self, from: $0) }
    operationTimeoutSeconds = 20
    persistentCacheEnabled = true
    observeCoreNotifications()
    if let cached = AccountProfileCache.load() {
      status = cached
    }
    connect(core)
  }

  // Pure transport/clock/decoder seams: tests never open Core, Keychain or HTTP.
  init(
    request: @escaping Request,
    now: @escaping @MainActor () -> TimeInterval = { ProcessInfo.processInfo.systemUptime },
    decodeStatus: @escaping StatusDecoder = { try JSONDecoder().decode(AccountStatus.self, from: $0) },
    observeNotifications: Bool = false,
    operationTimeoutSeconds: TimeInterval = 20
  ) {
    self.request = request
    self.now = now
    self.decodeStatus = decodeStatus
    self.operationTimeoutSeconds = operationTimeoutSeconds
    self.persistentCacheEnabled = false
    if observeNotifications {
      observeCoreNotifications()
    }
  }

  private func observeCoreNotifications() {
    for name in [Notification.Name.openlessCoreSyncStateChanged, Notification.Name.openlessCoreSyncRestoreCommitted] {
      NotificationCenter.default.publisher(for: name)
        .receive(on: RunLoop.main)
        .sink { [weak self] notification in
          guard let self else { return }
          if (notification.userInfo?["senderID"] as? UUID) == self.observerToken { return }
          self.handleCoreSyncNotification()
        }
        .store(in: &notificationCancellables)
    }
    if persistentCacheEnabled {
      NotificationCenter.default.publisher(for: .openlessAccountProfileCacheUpdated)
        .receive(on: RunLoop.main)
        .sink { [weak self] notification in
          guard let self else { return }
          if (notification.userInfo?["senderID"] as? UUID) == self.observerToken { return }
          if let cached = AccountProfileCache.load() {
            self.status = cached
          }
        }
        .store(in: &notificationCancellables)
    }
  }

  private func handleCoreSyncNotification() {
    guard ready else { return }
    pendingSyncRefresh = true
    needsStatusReconcile = true
    guard visible, foreground, !blocked else { return }
    Task { @MainActor [weak self] in
      await self?.refreshFromSyncEvent()
    }
  }

  private func refreshFromSyncEvent() async {
    guard pendingSyncRefresh, visible, foreground, !blocked else { return }
    pendingSyncRefresh = false
    let id = connectionID
    operation = .loading
    do {
      let decoded = try decodeStatus(await call("status", id: id, cancellable: true, timeout: operationTimeoutSeconds))
      applyStatus(decoded, id: id)
    } catch {
      if connectionID == id {
        needsStatusReconcile = true
      }
    }
    await finish(id)
  }

  func connect(_ core: CoreBridge?) {
    let nextID = core.map(ObjectIdentifier.init)
    if nextID == connectedCoreObjectID && (nextID != nil ? request != nil : request == nil) {
      return
    }
    connectedCoreObjectID = nextID
    if let core {
      let transport: Request = { [weak core] action in
        guard let core else { throw AccountResponseError.invalid }
        return try await core.control(action)
      }
      replaceConnection(transport)
    } else {
      replaceConnection(nil)
    }
  }

  func replaceConnection(_ request: Request?) {
    connectionID = UUID()
    activePendingCall?.cancel()
    activePendingCall = nil
    self.request = request
    if request == nil { connectedCoreObjectID = nil }
    status = (persistentCacheEnabled && request != nil) ? AccountProfileCache.load() : nil
    operation = nil
    flow = nil
    userCode = nil
    secondsRemaining = 0
    pollingInterval = 0
    pollFailed = false
    cancelRequested = false
    signOutRequested = false
    notice = nil
    error = nil
    activeRestorePreview = nil
    pendingConflicts = []
    needsStatusReconcile = false
    pendingSyncRefresh = false
    inFlightPollTask = nil
  }

  /// Releases the UI from a slow or hung cancellable network operation immediately.
  func cancelCurrentOperation() {
    guard isCurrentOperationCancellable, let pending = activePendingCall, pending.cancellable else { return }
    activePendingCall = nil
    pending.cancel()
  }

  func setActivityBusy(_ value: Bool) { activityBusy = value }

  func setLifecycle(visible: Bool, foreground: Bool) {
    self.visible = visible
    self.foreground = foreground
    updateExpiry()
  }

  private func updateExpiry() {
    guard let flow else { return }
    secondsRemaining = max(0, Int(ceil(flow.expiresAt - now())))
    if secondsRemaining == 0 { userCode = nil }
    if secondsRemaining == 0 && operation == nil && !cancelRequested && !signOutRequested {
      clearFlow()
      notice = "登录代码已过期，请重新登录。"
    }
  }

  private func clearFlow() {
    flow = nil
    userCode = nil
    secondsRemaining = 0
    pollingInterval = 0
    pollFailed = false
  }

  private func call(
    _ command: String,
    id: UUID,
    session: String? = nil,
    parameters: [String: Any] = [:],
    cancellable: Bool = false,
    timeout: TimeInterval? = nil
  ) async throws -> Data {
    guard connectionID == id, let request else { throw CancellationError() }
    var payload: [String: Any] = ["command": command]
    if let session { payload["authorizationSessionID"] = session }
    for (key, value) in parameters { payload[key] = value }
    let action: [String: Any] = ["action": "accountSync", "request": payload]
    let data: Data
    if cancellable || timeout != nil {
      let callID = UUID()
      let pending = PendingCall(id: callID, cancellable: cancellable, payload: action)
      activePendingCall = pending
      defer {
        if activePendingCall?.id == callID {
          activePendingCall = nil
        }
      }
      data = try await withCheckedThrowingContinuation { continuation in
        let requestTask = Task { @MainActor [weak self, pending] in
          guard let self, let activeRequest = self.request, self.connectionID == id else {
            pending.resume(with: .failure(CancellationError()))
            return
          }
          do {
            let result = try await activeRequest(pending.payload)
            pending.resume(with: .success(result))
          } catch {
            pending.resume(with: .failure(error))
          }
        }
        let timeoutTask: Task<Void, Never>? = timeout.map { seconds in
          Task { @MainActor [pending] in
            let ns = UInt64(max(0.01, seconds) * 1_000_000_000)
            do { try await Task.sleep(nanoseconds: ns) } catch { return }
            pending.failTimedOut()
          }
        }
        pending.attach(continuation: continuation, requestTask: requestTask, timeoutTask: timeoutTask)
      }
    } else {
      data = try await request(action)
    }
    // Never claim Task cancellation interrupts Core's in-flight HTTP/persistence.
    // Its result still reconciles this connection; an old Core can never publish.
    guard connectionID == id else { throw CancellationError() }
    return data
  }

  private func failure(_ message: String, id: UUID, showToast: Bool = true) {
    if connectionID == id {
      error = message // Never reflect upstream text/codes/secrets.
      if showToast && persistentCacheEnabled {
        DialogAPI.shared.showTransientNotice(message, isError: true)
      }
    }
  }

  private func syncFailure(from err: Error, id: UUID, showToast: Bool = true) {
    if case DeveloperError.rejected(let code) = err {
      failure(AccountSyncErrorCatalog.message(for: code), id: id, showToast: showToast)
    } else {
      failure(AccountSyncErrorCatalog.message(for: "unknown"), id: id, showToast: showToast)
    }
  }

  private func finish(_ id: UUID) async {
    guard connectionID == id else { return }
    operation = nil
    await drainIntent()
    if connectionID == id, pendingSyncRefresh, visible, foreground, !blocked {
      await refreshFromSyncEvent()
    }
  }

  private func applyStatus(_ next: AccountStatus, id: UUID) {
    guard connectionID == id else { return }
    status = next
    if persistentCacheEnabled {
      AccountProfileCache.save(next, senderID: observerToken)
    }
    pendingSyncRefresh = false
    needsStatusReconcile = false
    if case .verifiedLogin = next.authentication {
      clearFlow()
    }
    if next.sync.e2ee?.syncState != "conflict" {
      activeRestorePreview = nil
      pendingConflicts = []
    }
  }

  // MARK: - Auth Lifecycle

  func load() async {
    guard !blocked else { return }
    let id = connectionID
    operation = .loading
    do {
      let decoded = try decodeStatus(await call("status", id: id, cancellable: true, timeout: operationTimeoutSeconds))
      applyStatus(decoded, id: id)
      if connectionID == id { error = nil }
    } catch is CancellationError {
      if connectionID == id {
        if status == nil {
          failure("无法读取账户状态。请稍后刷新；未验证任何云服务。", id: id)
        } else {
          notice = "操作已取消。"
        }
      }
    } catch {
      failure("无法读取账户状态。请稍后刷新；未验证任何云服务。", id: id)
    }
    await finish(id)
  }

  func beginSignIn() async {
    guard !blocked, !hasFlow, visible, foreground else { return }
    let id = connectionID
    operation = .starting
    error = nil
    notice = nil
    do {
      let response = try JSONDecoder().decode(AccountAuthorization.self, from: await call("beginSignIn", id: id))
      try response.validate()
      let time = now()
      flow = Flow(
        authorizationSessionID: response.authorizationSessionID,
        code: response.userCode,
        expiresAt: time + Double(response.expiresIn),
        interval: response.interval,
        nextPollAt: time + Double(response.interval)
      )
      pollingInterval = response.interval
      secondsRemaining = response.expiresIn
      userCode = cancelRequested || signOutRequested ? nil : response.userCode
      pollFailed = false
    } catch {
      failure("无法开始登录或 Core 返回了不受信任的登录信息。请刷新后重试。", id: id)
    }
    await finish(id)
  }

  /// Only schedules new polls while the owning view is visible and foreground.
  /// Runs each admitted poll in a model-owned unstructured Task so view dismissal
  /// cancels only future ticks and never drops an already-admitted OAuth result.
  func tick() async {
    updateExpiry()
    await drainIntent()
    guard !blocked, visible, foreground, !pollFailed, let flow, now() >= flow.nextPollAt else { return }
    let id = connectionID
    let session = flow.id
    operation = .polling
    let task = Task { @MainActor [weak self] in
      guard let self else { return }
      await self.executePoll(id: id, session: session, flow: flow)
    }
    inFlightPollTask = task
    await task.value
  }

  private func executePoll(id: UUID, session: String, flow: Flow) async {
    defer {
      if connectionID == id {
        inFlightPollTask = nil
      }
    }
    do {
      let data = try await call("pollSignIn", id: id, session: session)
      let response = try JSONDecoder().decode(AccountPollResponse.self, from: data)
      switch response.status {
      case "pending":
        guard let slowDown = response.slowDown else { throw AccountResponseError.invalid }
        // RFC 8628 slow_down increases this and every subsequent interval by 5s.
        var next = flow
        if slowDown { next.interval = min(3600, next.interval + 5) }
        next.nextPollAt = now() + Double(next.interval)
        self.flow = next
        pollingInterval = next.interval
      case "signed_in":
        let root = try JSONSerialization.jsonObject(with: data) as? [String: Any]
        guard let object = root?["state"] as? [String: Any] else { throw AccountResponseError.invalid }
        let state = try decodeStatus(JSONSerialization.data(withJSONObject: object))
        guard case .verifiedLogin = state.authentication else { throw AccountResponseError.invalid }
        applyStatus(state, id: id)
        clearFlow()
        notice = "已登录 GitHub"
      case "expired":
        clearFlow()
        notice = "登录代码已过期，请重新登录。"
      default:
        throw AccountResponseError.invalid
      }
    } catch is CancellationError {
      if connectionID == id {
        needsStatusReconcile = true
        pollFailed = true
      }
    } catch {
      if connectionID == id {
        needsStatusReconcile = true
        pollFailed = true
        failure("登录检查失败，已暂停轮询。凭据是否保存尚未确认；请刷新状态后重试或取消。", id: id)
      }
    }
    await finish(id)
  }

  func retryPolling() {
    guard !blocked, let flow else { return }
    pollFailed = false
    error = nil
    userCode = flow.code
    // Never shorten the server interval, even after an error or lifecycle pause.
    var next = flow
    next.nextPollAt = max(next.nextPollAt, now() + Double(next.interval))
    self.flow = next
  }

  func cancelSignIn() async {
    guard canCancel else { return }
    cancelRequested = true
    userCode = nil
    error = nil
    notice = "正在取消登录…"
    await drainIntent()
  }

  /// Only the view's explicit destructive confirmation may call this method.
  func confirmSignOut() async {
    guard ready, !signOutRequested else { return }
    signOutRequested = true
    userCode = nil
    error = nil
    notice = "正在退出账户…"
    await drainIntent()
  }

  private func drainIntent() async {
    guard ready, !activityBusy, operation == nil else { return }
    let id = connectionID
    if signOutRequested {
      operation = .signingOut
      do {
        let state = try decodeStatus(await call("signOut", id: id))
        guard state.authentication == .signedOut else { throw AccountResponseError.invalid }
        applyStatus(state, id: id)
        clearFlow()
        cancelRequested = false
        activeRestorePreview = nil
        pendingConflicts = []
        notice = "已退出，本地数据已保留。"
      } catch {
        if connectionID == id {
          pollFailed = true
          notice = nil
        }
        failure("退出未确认，可能未能保存凭据变更。请刷新状态后重试；本地数据未要求删除。", id: id)
      }
      guard connectionID == id else { return }
      signOutRequested = false
      operation = nil
    } else if cancelRequested {
      guard let flow else { cancelRequested = false; return }
      operation = .cancelling
      do {
        let result = try JSONDecoder().decode(
          AccountCancelResponse.self,
          from: await call("cancelSignIn", id: id, session: flow.id)
        )
        guard result.cancelled else { throw AccountResponseError.invalid }
        clearFlow()
        notice = "已取消登录检查"
      } catch {
        if connectionID == id {
          pollFailed = true
          notice = nil
        }
        failure("取消未确认，轮询保持暂停。请重试取消或刷新账户状态。", id: id)
      }
      guard connectionID == id else { return }
      cancelRequested = false
      operation = nil
      // A confirmed logout requested while cancellation was settling must not
      // depend on another foreground timer tick to reach Core.
      if signOutRequested { await drainIntent() }
    }
  }

  // MARK: - E2EE Cloud Sync Flows

  func prepareEnable(consentVersion: String? = nil) async -> EnablePreparationResponse? {
    guard !blocked else { return nil }
    let id = connectionID
    operation = .preparingEnable
    error = nil
    notice = nil
    var params: [String: Any] = [:]
    if let consentVersion { params["consentVersion"] = consentVersion }
    var prepared: EnablePreparationResponse?
    do {
      let data = try await call(
        "prepareEnable",
        id: id,
        parameters: params,
        cancellable: true,
        timeout: operationTimeoutSeconds
      )
      let response = try JSONDecoder().decode(EnablePreparationResponse.self, from: data)
      applyStatus(response.state, id: id)
      prepared = response
    } catch is CancellationError {
      if connectionID == id { notice = "操作已取消。" }
    } catch {
      syncFailure(from: error, id: id)
    }
    await finish(id)
    return prepared
  }

  func createVault(
    password: String,
    passwordConfirmation: String,
    rememberKey: Bool,
    consentVersion: String? = nil,
    observedRevision: String
  ) async -> Bool {
    guard !blocked else { return false }
    let id = connectionID
    operation = .creatingVault
    error = nil
    notice = nil
    var params: [String: Any] = [
      "password": password,
      "passwordConfirmation": passwordConfirmation,
      "rememberKey": rememberKey,
      "observedRevision": observedRevision
    ]
    if let consentVersion { params["consentVersion"] = consentVersion }
    var succeeded = false
    do {
      let next = try decodeStatus(await call("create", id: id, parameters: params))
      applyStatus(next, id: id)
      notice = "已创建加密备份并开启同步"
      succeeded = true
    } catch {
      syncFailure(from: error, id: id)
    }
    await finish(id)
    return succeeded
  }

  func unlock(password: String, rememberKey: Bool) async -> Bool {
    guard !blocked else { return false }
    let id = connectionID
    operation = .unlocking
    error = nil
    notice = nil
    var succeeded = false
    do {
      let next = try decodeStatus(
        await call("unlock", id: id, parameters: ["password": password, "rememberKey": rememberKey])
      )
      applyStatus(next, id: id)
      notice = next.sync.e2ee?.syncState == "conflict" ? "已解锁，请先审阅恢复与冲突合并" : "已解锁加密云同步"
      succeeded = true
    } catch {
      syncFailure(from: error, id: id)
    }
    await finish(id)
    return succeeded
  }

  func lock() async -> Bool {
    guard !blocked else { return false }
    let id = connectionID
    operation = .locking
    error = nil
    notice = nil
    var succeeded = false
    do {
      let next = try decodeStatus(await call("lock", id: id))
      applyStatus(next, id: id)
      activeRestorePreview = nil
      pendingConflicts = []
      notice = "已锁定同步密钥"
      succeeded = true
    } catch {
      syncFailure(from: error, id: id)
    }
    await finish(id)
    return succeeded
  }

  func setEnabled(_ enabled: Bool) async -> Bool {
    guard !blocked else { return false }
    let id = connectionID
    operation = .updatingSync
    error = nil
    notice = nil
    var succeeded = false
    do {
      let next = try decodeStatus(await call("setEnabled", id: id, parameters: ["enabled": enabled]))
      applyStatus(next, id: id)
      notice = enabled ? "已开启自动云同步" : "已暂停自动云同步"
      succeeded = true
    } catch {
      syncFailure(from: error, id: id)
    }
    await finish(id)
    return succeeded
  }

  func syncNow() async -> Bool {
    guard !blocked, e2ee?.enabled == true else { return false }
    let id = connectionID
    operation = .syncing
    error = nil
    notice = nil
    var succeeded = false
    do {
      let next = try decodeStatus(await call("syncNow", id: id, cancellable: true, timeout: operationTimeoutSeconds))
      applyStatus(next, id: id)
      notice = "已完成加密云同步"
      succeeded = true
    } catch is CancellationError {
      if connectionID == id {
        notice = "操作已取消。"
        needsStatusReconcile = true
      }
    } catch {
      syncFailure(from: error, id: id)
      if let refreshed = try? decodeStatus(
        await call("status", id: id, cancellable: true, timeout: min(operationTimeoutSeconds, 5))
      ) {
        applyStatus(refreshed, id: id)
      }
    }
    await finish(id)
    return succeeded
  }

  func refreshMetadata() async -> Bool {
    guard !blocked else { return false }
    let id = connectionID
    operation = .refreshingMetadata
    error = nil
    notice = nil
    var succeeded = false
    do {
      let next = try decodeStatus(await call("refreshMetadata", id: id, cancellable: true, timeout: operationTimeoutSeconds))
      applyStatus(next, id: id)
      notice = "已刷新云端备份状态"
      succeeded = true
    } catch is CancellationError {
      if connectionID == id { notice = "操作已取消。" }
    } catch {
      syncFailure(from: error, id: id)
    }
    await finish(id)
    return succeeded
  }

  func previewRestore(observedRevision: String? = nil) async -> RestorePreview? {
    guard !blocked else { return nil }
    guard let revision = observedRevision ?? status?.sync.remoteRevision else {
      failure(AccountSyncErrorCatalog.message(for: "stale_preview"), id: connectionID)
      return nil
    }
    let id = connectionID
    operation = .previewingRestore
    error = nil
    notice = nil
    var preview: RestorePreview?
    do {
      let data = try await call(
        "previewRestore",
        id: id,
        parameters: ["observedRevision": revision],
        cancellable: true,
        timeout: operationTimeoutSeconds
      )
      let response = try JSONDecoder().decode(RestorePreviewResponse.self, from: data)
      applyStatus(response.state, id: id)
      activeRestorePreview = response.preview
      pendingConflicts = response.preview.conflicts
      preview = response.preview
    } catch is CancellationError {
      if connectionID == id { notice = "操作已取消。" }
    } catch {
      syncFailure(from: error, id: id)
    }
    await finish(id)
    return preview
  }

  func applyRestore(
    previewId: String,
    mode: RestoreApplyMode,
    conflictChoices: [SyncConflictChoice]
  ) async -> Bool {
    guard !blocked else { return false }
    let id = connectionID
    operation = .applyingRestore
    error = nil
    notice = nil
    var succeeded = false
    do {
      let serializedChoices = conflictChoices.map { ["id": $0.id, "side": $0.side] }
      let next = try decodeStatus(
        await call(
          "applyRestore",
          id: id,
          parameters: [
            "previewId": previewId,
            "mode": mode.rawValue,
            "conflictChoices": serializedChoices
          ]
        )
      )
      applyStatus(next, id: id)
      activeRestorePreview = nil
      pendingConflicts = []
      notice = "已完成恢复与合并同步"
      succeeded = true
      NotificationCenter.default.post(
        name: .openlessCoreSyncRestoreCommitted,
        object: nil,
        userInfo: ["senderID": observerToken]
      )
    } catch {
      syncFailure(from: error, id: id, showToast: false)
    }
    await finish(id)
    return succeeded
  }

  func changePassword(
    currentPassword: String,
    newPassword: String,
    confirmation: String,
    rememberKey: Bool
  ) async -> Bool {
    guard !blocked else { return false }
    let id = connectionID
    operation = .changingPassword
    error = nil
    notice = nil
    var succeeded = false
    do {
      let next = try decodeStatus(
        await call(
          "changePassword",
          id: id,
          parameters: [
            "currentPassword": currentPassword,
            "newPassword": newPassword,
            "confirmation": confirmation,
            "rememberKey": rememberKey
          ]
        )
      )
      applyStatus(next, id: id)
      notice = "同步密码已更新"
      succeeded = true
    } catch {
      syncFailure(from: error, id: id)
    }
    await finish(id)
    return succeeded
  }

  func deleteRemote(
    expectedVaultId: String? = nil,
    observedRevision: String? = nil,
    confirmed: Bool
  ) async -> Bool {
    guard !blocked else { return false }
    guard let vaultId = expectedVaultId ?? status?.sync.vaultID,
          let revision = observedRevision ?? status?.sync.remoteRevision else {
      failure(AccountSyncErrorCatalog.message(for: "stale_preview"), id: connectionID)
      return false
    }
    let id = connectionID
    operation = .deletingRemote
    error = nil
    notice = nil
    var succeeded = false
    do {
      let next = try decodeStatus(
        await call(
          "deleteRemote",
          id: id,
          parameters: [
            "expectedVaultId": vaultId,
            "observedRevision": revision,
            "confirmed": confirmed
          ]
        )
      )
      applyStatus(next, id: id)
      activeRestorePreview = nil
      pendingConflicts = []
      notice = "已删除云端加密备份，本机数据已保留。"
      succeeded = true
    } catch {
      syncFailure(from: error, id: id)
    }
    await finish(id)
    return succeeded
  }

  func configureServer(origin: String?, token: String) async -> Bool {
    guard !blocked else { return false }
    let id = connectionID
    operation = .configuringServer
    error = nil
    notice = nil
    let trimmedOrigin = origin?.trimmingCharacters(in: .whitespacesAndNewlines)
    let normalizedOrigin = (trimmedOrigin?.isEmpty == false) ? trimmedOrigin : nil
    let trimmedToken = token.trimmingCharacters(in: .whitespacesAndNewlines)
    var params: [String: Any] = ["token": trimmedToken]
    if let normalizedOrigin {
      params["origin"] = normalizedOrigin
    } else {
      params["origin"] = NSNull()
    }
    var succeeded = false
    do {
      let next = try decodeStatus(await call("configureServer", id: id, parameters: params))
      applyStatus(next, id: id)
      notice = normalizedOrigin == nil ? "已恢复官方同步服务器" : "已保存自定义同步服务器"
      succeeded = true
    } catch {
      syncFailure(from: error, id: id)
    }
    await finish(id)
    return succeeded
  }

  func signInWithToken() async -> Bool {
    guard !blocked else { return false }
    let id = connectionID
    operation = .signingInWithToken
    error = nil
    notice = nil
    var succeeded = false
    do {
      let next = try decodeStatus(await call("signInWithToken", id: id))
      applyStatus(next, id: id)
      notice = "已连接自定义同步服务器"
      succeeded = true
    } catch {
      syncFailure(from: error, id: id)
    }
    await finish(id)
    return succeeded
  }

  func signOutCustomSync() async -> Bool {
    guard !blocked else { return false }
    let id = connectionID
    operation = .signingOutSync
    error = nil
    notice = nil
    var succeeded = false
    do {
      let next = try decodeStatus(await call("signOutSync", id: id))
      applyStatus(next, id: id)
      activeRestorePreview = nil
      pendingConflicts = []
      notice = "已断开自建同步连接，本地数据已保留。"
      succeeded = true
    } catch {
      syncFailure(from: error, id: id)
    }
    await finish(id)
    return succeeded
  }
}
