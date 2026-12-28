import Foundation
import XCTest
@testable import OpenLess

nonisolated final class AccountSyncTests: XCTestCase {
  @MainActor
  func testAccountSyncLocalRecoveryWorksOfflineWithoutAuthOrAutoReplay() async throws {
    let core = MockCoreControlPort()
    let cache = MockAccountIdentityCachePort()
    core.handlers["local_sync_recovery_status"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "kind": "pending_restore",
        "syncFenced": true,
        "activeRestoreInProgress": false,
        "localRuntimeAvailable": false,
        "localEditingAvailable": false,
        "pendingJournalReady": true,
        "canRetryRecovery": true,
        "canQuarantine": true,
        "canAcceptQuarantinedLocal": false,
        "activeQuarantine": NSNull(),
      ])
    }
    core.handlers["quarantine_local_sync_recovery"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "kind": "quarantined",
        "syncFenced": true,
        "activeRestoreInProgress": false,
        "localRuntimeAvailable": true,
        "localEditingAvailable": true,
        "pendingJournalReady": false,
        "canRetryRecovery": false,
        "canQuarantine": false,
        "canAcceptQuarantinedLocal": true,
        "activeQuarantine": [
          "quarantineId": "q-1",
          "createdAt": "2026-12-25T10:00:00Z",
          "reason": "uncertain_interrupted_restore",
          "preservedJournal": true,
          "canInspectJournal": true,
          "preservedLocalSnapshot": true,
          "preservedProtectedCache": false,
        ],
      ])
    }
    core.handlers["inspect_quarantined_sync_recovery"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "quarantineId": "q-1",
        "durablePhaseCommitted": false,
        "beforeDocumentCount": 10,
        "afterDocumentCount": 12,
        "localMatch": "diverged",
        "journalAvailable": true,
      ])
    }
    core.handlers["accept_quarantined_local_state"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "kind": "healthy",
        "syncFenced": false,
        "activeRestoreInProgress": false,
        "localRuntimeAvailable": true,
        "localEditingAvailable": true,
        "pendingJournalReady": false,
        "canRetryRecovery": false,
        "canQuarantine": false,
        "canAcceptQuarantinedLocal": false,
        "activeQuarantine": NSNull(),
      ])
    }
    core.handlers["sync_status"] = { _ in try JSONEncoder().encode(SyncStatus()) }

    let useCase = AccountSyncUseCase(core: core, cache: cache)
    await useCase.refreshLocalRecoveryReport()
    XCTAssertEqual(useCase.localRecoveryReport?.kind, .pendingRestore)
    XCTAssertEqual(core.calls.map(\.action), ["local_sync_recovery_status"])

    let record = try await useCase.quarantineLocalSyncRecovery()
    XCTAssertEqual(record.activeQuarantine?.quarantineId, "q-1")
    XCTAssertEqual(useCase.localRecoveryReport?.kind, .quarantined)
    XCTAssertTrue(useCase.localRecoveryReport?.canAcceptLocal == true)

    let summary = try await useCase.inspectQuarantinedSyncRecovery(quarantineID: "q-1")
    XCTAssertEqual(summary.localMatch, .diverged)
    XCTAssertEqual(useCase.quarantinedInspection, summary)

    do {
      _ = try await useCase.acceptQuarantinedLocalState(quarantineID: "stale")
      XCTFail("A stale confirmation must not accept the new quarantine")
    } catch is CancellationError {}
    XCTAssertFalse(core.calls.contains(where: { $0.action == "accept_quarantined_local_state" }))
    let finalReport = try await useCase.acceptQuarantinedLocalState(quarantineID: "q-1")
    XCTAssertEqual(finalReport.kind, .healthy)
    XCTAssertFalse(finalReport.syncFenced)
    XCTAssertNil(useCase.quarantinedInspection)
    XCTAssertEqual(core.calls.filter { $0.action == "accept_quarantined_local_state" }.count, 1)
  }

  func testWireAndScheduling() throws {
    let wire = #"{"mode":"Disabled","state":"Unconfigured","vaultAddress":null,"vaultFingerprint":null,"remotePin":null,"deviceId":null,"scopes":["Core"],"pendingChanges":0,"conflictCount":0,"lastSyncedAt":null,"probe":"Unchecked","errorCode":null,"warningCode":null,"passphraseRequired":false}"#
    let decoder = JSONDecoder()
    XCTAssertEqual(try decoder.decode(SyncStatus.self, from: Data(wire.utf8)), SyncStatus())
    let pair = PairingRequest(requestJson: "{ \"a\": 1 }", deviceFingerprint: "fingerprint")
    XCTAssertEqual(try decoder.decode(PairingRequest.self, from: JSONEncoder().encode(pair)), pair)
    var state = SyncStatus(mode: .custom, state: .ready, remotePin: "pin", deviceId: "id")
    XCTAssertTrue(state.canAutoSync)
    for value in [SyncState.locked, .conflict, .revoked, .needsRecovery, .syncing, .unconfigured] {
      state.state = value
      XCTAssertFalse(state.canAutoSync)
    }
    XCTAssertEqual(try decoder.decode(ProbeState.self, from: Data("\"Passed\"".utf8)), .passed)
  }

  @MainActor
  func testCreateReturnsPhraseEvenOnUnknownCommitWithoutCaching() async throws {
    let core = MockCoreControlPort()
    let cache = MockAccountIdentityCachePort()
    let useCase = AccountSyncUseCase(core: core, cache: cache)
    core.handlers["sync_create_vault"] = { payload in
      XCTAssertTrue(JSONSerialization.isValidJSONObject(payload))
      let state = SyncStatus(mode: .custom, state: .error, errorCode: "outcome_unknown")
      let object = try JSONSerialization.jsonObject(with: JSONEncoder().encode(state))
      return try JSONSerialization.data(withJSONObject: ["status": object, "recoveryPhrase": "fixture"])
    }
    let phrase = try await useCase.create(passphrase: nil)
    XCTAssertEqual(phrase, "fixture")
    XCTAssertEqual(useCase.sync.state, .error)
    XCTAssertNil(cache.cached)
    XCTAssertEqual(core.calls.map(\.action), ["sync_create_vault"])
  }

  @MainActor
  func testConflictSendsEntireReviewAndExplicitNull() async throws {
    let core = MockCoreControlPort()
    let useCase = AccountSyncUseCase(core: core, cache: MockAccountIdentityCachePort())
    let item = SyncConflict(conflictId: "id", scope: .history, reviewedVersions: [nil, "a", "b"])
    useCase.receive(SyncStatus(mode: .custom, state: .conflict, remotePin: "pin", deviceId: "id", conflictCount: 1))
    core.handlers["sync_list_conflicts"] = { _ in try JSONEncoder().encode([item]) }
    core.handlers["sync_resolve_conflict"] = { payload in
      let data = try JSONSerialization.data(withJSONObject: payload)
      let object = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
      XCTAssertTrue(object["choice"] is NSNull)
      let versions = try XCTUnwrap(object["reviewedVersions"] as? [Any])
      XCTAssertTrue(versions[0] is NSNull)
      XCTAssertEqual(versions.dropFirst().compactMap { $0 as? String }, ["a", "b"])
      return try JSONEncoder().encode(SyncStatus())
    }
    try await useCase.loadConflicts()
    try await useCase.resolve(item, choice: nil)
    XCTAssertTrue(useCase.conflicts.isEmpty)
    XCTAssertEqual(core.calls.map(\.action), ["sync_list_conflicts", "sync_resolve_conflict"])
  }

  @MainActor
  func testDeviceFlowCancellationAndDisconnectPreserveMarketplace() async throws {
    let core = MockCoreControlPort()
    let cache = MockAccountIdentityCachePort()
    cache.cached = AccountStatus(signedIn: true, login: "octocat")
    let account = AccountSyncUseCase(core: core, cache: cache)
    core.handlers["github_start_device_flow"] = { _ in
      try JSONEncoder().encode(AccountAuthorization(flowId: "flow", userCode: "AB-CD", verificationUri: "https://github.com/login/device", expiresInSecs: 60, intervalSecs: 5))
    }
    try await account.startDeviceSignIn()
    account.cancelDeviceSignIn()
    await Task.yield()
    core.handlers["sync_disconnect"] = { payload in
      XCTAssertEqual(payload["clearLocalSyncStateOnly"] as? Bool, true)
      return try JSONEncoder().encode(SyncStatus())
    }
    try await account.perform(.disconnect)
    XCTAssertNil(account.flow)
    XCTAssertEqual(cache.cached?.profileLogin, "octocat")
    XCTAssertFalse(core.calls.contains { $0.action == "sign_out_account" })
    XCTAssertTrue(core.calls.contains { $0.action == "github_cancel_device_flow" })
  }

  @MainActor
  func testCustomBearerScopesAndRawPairingNeverRequireGitHub() async throws {
    let core = MockCoreControlPort()
    let account = AccountSyncUseCase(core: core, cache: MockAccountIdentityCachePort())
    let login = AccountSyncUseCase.WebDAVLogin(url: "https://storage.example/dav/", username: "", password: "fixture")
    core.handlers["sync_probe_webdav"] = { fields in
      XCTAssertEqual(fields["username"] as? String, "")
      XCTAssertEqual(fields["password"] as? String, "fixture")
      return try JSONEncoder().encode(ProbeState.passed)
    }
    core.handlers["sync_configure_custom_webdav"] = { fields in
      XCTAssertEqual(fields["scopes"] as? [String], ["Core"])
      return try JSONEncoder().encode(SyncStatus(mode: .custom))
    }
    let probe = try await account.probe(login)
    XCTAssertEqual(probe, .passed)
    try await account.perform(.custom(login))
    let signed = #"{  "body" : "A", "signature" : "B" }"#
    core.handlers["sync_pairing_request"] = { fields in
      XCTAssertEqual(fields["remotePin"] as? String, signed)
      return try JSONEncoder().encode(PairingRequest(requestJson: signed, deviceFingerprint: "full"))
    }
    let pair = try await account.pair(address: "opaque", pin: signed)
    XCTAssertEqual(pair.requestJson, signed)
    let ready = SyncStatus(mode: .custom, state: .ready, remotePin: signed, deviceId: "full")
    core.handlers["sync_enroll_device"] = { fields in
      XCTAssertEqual(fields["receiptJson"] as? String, signed)
      XCTAssertTrue(JSONSerialization.isValidJSONObject(fields))
      return try JSONEncoder().encode(ready)
    }
    try await account.perform(.enroll(receipt: signed, passphrase: nil))
    core.handlers["sync_set_scopes"] = { fields in
      XCTAssertEqual(fields["scopes"] as? [String], ["Core", "History"])
      return try JSONEncoder().encode(ready)
    }
    core.handlers["sync_now"] = { _ in try JSONEncoder().encode(ready) }
    try await account.perform(.setScopes([.history]))
    XCTAssertEqual(core.calls.map(\.action), [
      "sync_probe_webdav", "sync_configure_custom_webdav", "sync_pairing_request",
      "sync_enroll_device", "sync_set_scopes", "sync_now",
    ])
  }

  @MainActor
  func testLocalChangesCoalesceAndStateEventsDoNotTriggerSync() async throws {
    let core = MockCoreControlPort()
    let account = AccountSyncUseCase(core: core, cache: MockAccountIdentityCachePort())
    let ready = SyncStatus(mode: .official, state: .ready, remotePin: "pin", deviceId: "id")
    core.handlers["local_sync_recovery_status"] = { _ in try JSONEncoder().encode(LocalSyncRecoveryReport()) }
    core.handlers["sync_now"] = { _ in try JSONEncoder().encode(ready) }
    await account.refreshLocalRecoveryReport()
    account.receive(ready)
    account.scheduleSync()
    account.scheduleSync()
    try await Task.sleep(for: .milliseconds(1250))
    account.receive(ready)
    try await Task.sleep(for: .milliseconds(1150))
    XCTAssertEqual(core.calls.map(\.action), ["local_sync_recovery_status", "sync_now"])
  }

  @MainActor
  func testFailedCustomLoginDoesNotPromptForGitHub() async throws {
    let core = MockCoreControlPort()
    let account = AccountSyncUseCase(core: core, cache: MockAccountIdentityCachePort())
    core.handlers["sync_probe_webdav"] = { _ in
      throw CoreBridgeError(code: "sign_in_required", message: "private server response")
    }
    do {
      _ = try await account.probe(.init(url: "https://storage.example/", username: "user", password: "fixture"))
      XCTFail("Authentication failure must be surfaced")
    } catch {
      XCTAssertEqual(account.error, AccountSyncErrorCatalog.message(for: "dav_auth_required"))
      XCTAssertFalse(account.error?.contains("private server response") == true)
    }
  }

  @MainActor
  func testRejectedOfficialTokenClearsStaleSignedInState() async throws {
    let core = MockCoreControlPort()
    let cache = MockAccountIdentityCachePort()
    cache.save(AccountStatus(signedIn: true, login: "octocat"))
    let account = AccountSyncUseCase(core: core, cache: cache)
    core.handlers["sync_configure_official"] = { _ in
      throw CoreBridgeError(code: "sign_in_required", message: "revoked")
    }
    core.handlers["sync_status"] = { _ in try JSONEncoder().encode(SyncStatus()) }
    do {
      try await account.perform(.official)
      XCTFail("Rejected GitHub token must fail")
    } catch {
      XCTAssertEqual(account.status?.signedIn, false)
      XCTAssertNil(cache.load())
      XCTAssertEqual(account.error, AccountSyncErrorCatalog.message(for: "sign_in_required"))
    }
  }
}
