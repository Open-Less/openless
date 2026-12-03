import Combine
import Foundation

/// No timer exists outside an active device flow. Core validates Keychain credentials and
/// sync identity; a transport failure preserves the last verified display identity.
@MainActor final class AccountSyncUseCase: ObservableObject {
  struct DeviceFlow {
    let sessionID: String
    let userCode: String
    let expiresAt: Date
    var interval: Int
  }
  @Published private(set) var status: AccountStatus?
  @Published private(set) var flow: DeviceFlow?
  @Published private(set) var busy = false
  @Published private(set) var error: String?
  @Published private(set) var isOffline = false
  @Published private(set) var restorePreview: RestorePreview?
  @Published private(set) var isPolling = false
  private let core: any CoreControlPort
  private let cache: any AccountIdentityCachePort
  private var pollingTask: Task<Void, Never>?
  private var flowRevision = UUID()
  private var stateRevision: UInt64 = 0
  private var isClosed = false

  init(core: any CoreControlPort, cache: any AccountIdentityCachePort) {
    self.core = core; self.cache = cache
    if let cached = cache.load(), cached.profileLogin != nil { status = cached; isOffline = true }
  }

  func load() async {
    guard !isClosed else { return }
    let revision = stateRevision
    do {
      let data = try await call("status")
      guard stateRevision == revision else { return }
      let next = try JSONDecoder().decode(AccountStatus.self, from: data)
      guard next.authentication != .unsupported else { throw AccountResponseError.invalid }
      // An unverified token while offline is not evidence that the account signed out.
      if next.authentication == .unverified, status?.profileLogin != nil {
        isOffline = true
        return
      }
      apply(next)
      error = nil
    } catch {
      guard stateRevision == revision else { return }
      isOffline = status?.profileLogin != nil
      self.error = AccountSyncErrorCatalog.message(for: "transport_failed")
    }
  }

  func beginSignIn() async throws {
    guard !isClosed else { throw CancellationError() }
    guard !busy, flow == nil else { throw ApplicationFailure.busy }
    busy = true; error = nil
    defer { busy = false }
    let revision = UUID(); flowRevision = revision
    let authorization = try JSONDecoder().decode(AccountAuthorization.self, from: await call("beginSignIn"))
    try authorization.validate()
    guard flowRevision == revision else {
      _ = try? await call("cancelSignIn", parameters: ["authorizationSessionID": authorization.authorizationSessionID])
      throw CancellationError()
    }
    flow = DeviceFlow(sessionID: authorization.authorizationSessionID, userCode: authorization.userCode,
      expiresAt: Date().addingTimeInterval(Double(authorization.expiresIn)), interval: authorization.interval)
    schedulePoll(revision: flowRevision)
  }

  private func schedulePoll(revision: UUID) {
    pollingTask?.cancel()
    guard let flow else { isPolling = false; return }
    isPolling = true
    let delay = min(Double(flow.interval), max(0, flow.expiresAt.timeIntervalSinceNow))
    pollingTask = Task { @MainActor [weak self] in
      do { try await Task.sleep(for: .seconds(delay)) } catch { return }
      await self?.poll(revision: revision)
    }
  }
  private func poll(revision: UUID) async {
    guard revision == flowRevision, let flow else { return }
    guard flow.expiresAt > Date() else { clearFlow(); return }
    do {
      let data = try await call("pollSignIn", parameters: ["authorizationSessionID": flow.sessionID])
      guard revision == flowRevision else { return }
      let response = try JSONDecoder().decode(AccountPollResponse.self, from: data)
      switch response.status {
      case "pending":
        guard let slowDown = response.slowDown else { throw AccountResponseError.invalid }
        if slowDown { self.flow?.interval = min(3600, flow.interval + 5) }
        schedulePoll(revision: revision)
      case "signed_in":
        struct SignedIn: Decodable { let state: AccountStatus }
        let next = try JSONDecoder().decode(SignedIn.self, from: data).state
        guard case .verifiedLogin = next.authentication else { throw AccountResponseError.invalid }
        apply(next); clearFlow()
      case "expired": clearFlow()
      default: throw AccountResponseError.invalid
      }
    } catch is CancellationError {
    } catch {
      guard revision == flowRevision else { return }
      isPolling = false; pollingTask = nil
      self.error = AccountSyncErrorCatalog.message(for: "transport_failed")
    }
  }
  func retrySignIn() {
    guard flow != nil, !isPolling else { return }
    error = nil; schedulePoll(revision: flowRevision)
  }
  func cancelSignIn() async throws {
    let sessionID = flow?.sessionID
    clearFlow()
    if let sessionID {
      let result = try JSONDecoder().decode(AccountCancelResponse.self,
        from: await call("cancelSignIn", parameters: ["authorizationSessionID": sessionID]))
      guard result.cancelled else { throw AccountResponseError.invalid }
    }
  }
  private func clearFlow() {
    flowRevision = UUID(); flow = nil; isPolling = false
    pollingTask?.cancel(); pollingTask = nil
  }
  func shutdown() async {
    isClosed = true; stateRevision &+= 1
    try? await cancelSignIn()
  }

  private func call(_ command: String, parameters: [String: Any] = [:]) async throws -> Data {
    var request = parameters; request["command"] = command
    return try await core.control(["action": "accountSync", "request": request])
  }
  private func apply(_ next: AccountStatus) {
    stateRevision &+= 1
    status = next; isOffline = next.isOfflineCached
    if next.profileLogin != nil { cache.save(next) }
    else if next.authentication == .signedOut { cache.clear() }
  }
  @discardableResult private func perform(_ command: String, parameters: [String: Any] = [:],
    returnsState: Bool = true) async throws -> Data {
    guard !busy else { throw ApplicationFailure.busy }
    guard !isClosed else { throw CancellationError() }
    busy = true; error = nil
    defer { busy = false }
    let revision = stateRevision
    do {
      let data = try await call(command, parameters: parameters)
      guard !isClosed, stateRevision == revision else { throw CancellationError() }
      if returnsState {
        let next = try JSONDecoder().decode(AccountStatus.self, from: data)
        guard next.authentication != .unsupported else { throw AccountResponseError.invalid }
        apply(next)
      }
      return data
    } catch {
      let code: String
      if case DeveloperError.rejected(let reason) = error { code = reason } else { code = "transport_failed" }
      self.error = AccountSyncErrorCatalog.message(for: code)
      throw error
    }
  }
  func prepareEnable(consentVersion: String) async throws -> EnablePreparationResponse {
    let value = try JSONDecoder().decode(EnablePreparationResponse.self,
      from: await perform("prepareEnable", parameters: ["consentVersion": consentVersion], returnsState: false))
    apply(value.state)
    return value
  }
  func create(password: String, confirmation: String, rememberKey: Bool,
    consentVersion: String, observedRevision: String) async throws {
    _ = try await perform("create", parameters: ["password": password, "passwordConfirmation": confirmation,
      "rememberKey": rememberKey, "consentVersion": consentVersion, "observedRevision": observedRevision])
  }
  func unlock(password: String, rememberKey: Bool) async throws {
    _ = try await perform("unlock", parameters: ["password": password, "rememberKey": rememberKey])
  }
  func lock() async throws { _ = try await perform("lock") }
  func syncNow() async throws { _ = try await perform("syncNow") }
  func setEnabled(_ enabled: Bool) async throws { _ = try await perform("setEnabled", parameters: ["enabled": enabled]) }
  func previewRestore(observedRevision: String) async throws -> RestorePreview {
    let value = try JSONDecoder().decode(RestorePreviewResponse.self,
      from: await perform("previewRestore", parameters: ["observedRevision": observedRevision], returnsState: false))
    apply(value.state); restorePreview = value.preview
    return value.preview
  }
  func applyRestore(previewID: String, mode: RestoreApplyMode, choices: [SyncConflictChoice]) async throws {
    _ = try await perform("applyRestore", parameters: ["previewId": previewID, "mode": mode.rawValue,
      "conflictChoices": choices.map { ["id": $0.id, "side": $0.side] }])
    restorePreview = nil
  }
  func changePassword(current: String, new: String, confirmation: String, rememberKey: Bool) async throws {
    _ = try await perform("changePassword", parameters: ["currentPassword": current, "newPassword": new,
      "confirmation": confirmation, "rememberKey": rememberKey])
  }
  func deleteRemote(vaultID: String, observedRevision: String, confirmed: Bool) async throws {
    _ = try await perform("deleteRemote", parameters: ["expectedVaultId": vaultID,
      "observedRevision": observedRevision, "confirmed": confirmed])
  }
  func configureServer(origin: String?, token: String) async throws {
    let origin = origin?.trimmingCharacters(in: .whitespacesAndNewlines)
    var parameters: [String: Any] = ["token": token.trimmingCharacters(in: .whitespacesAndNewlines)]
    if let origin, !origin.isEmpty { parameters["origin"] = origin }
    else { parameters["origin"] = NSNull() }
    _ = try await perform("configureServer", parameters: parameters)
  }
  func signOut() async throws {
    clearFlow()
    let data = try await perform("signOut")
    let next = try JSONDecoder().decode(AccountStatus.self, from: data)
    guard next.authentication == .signedOut else { throw AccountResponseError.invalid }
    apply(next)
  }
}
