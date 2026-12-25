import Foundation
import OpenLessShared
import XCTest
@testable import OpenLess

nonisolated final class ModelsAndDomainTests: XCTestCase {
  // MARK: - HistoryModels

  func testHistoryFormattingNewestFirstAndSavedTime() {
    let older = CoreHistoryEntry(id: "1", createdAt: "2026-12-08T10:00:00Z", finalText: "old", rawTranscript: "old", durationMs: 3000)
    let newer = CoreHistoryEntry(id: "2", createdAt: "2026-12-09T10:00:00Z", finalText: "new", rawTranscript: "new", durationMs: 5000)
    let ordered = HistoryFormatting.newestFirst([older, newer])
    XCTAssertEqual(ordered.map(\.id), ["2", "1"])

    let stats = CoreActivityStats(totalCount: 10, totalChars: 1500, totalDurationMs: 60_000, days: [])
    // 1500 chars / 2.5 chars/s = 600s typing - 60s voice = 540s = 9 min saved
    XCTAssertEqual(stats.savedMinutes, 9)
    XCTAssertEqual(HistoryFormatting.savedTimeSummary(minutes: 9), "9 分")
    XCTAssertEqual(HistoryFormatting.savedTimeSummary(minutes: 75), "1小时15分")

    let failedWithAudio = CoreHistoryEntry(
      id: "3",
      createdAt: "2026-12-09T12:00:00Z",
      finalText: "",
      rawTranscript: "",
      errorCode: "transcribeFailed",
      hasAudioRecording: true
    )
    XCTAssertTrue(failedWithAudio.canExportAudio)
  }

  // MARK: - VocabularyBridge

  func testVocabularyBridgeFiltersDisabledAndDeduplicates() throws {
    let entries = [
      CoreVocabularyEntry(id: "1", phrase: "OpenLess", enabled: true),
      CoreVocabularyEntry(id: "2", phrase: "OpenLess", enabled: true),
      CoreVocabularyEntry(id: "3", phrase: "DisabledWord", enabled: false),
      CoreVocabularyEntry(id: "4", phrase: "SenseVoice", enabled: true),
    ]
    let snapshot = VocabularyBridge.makeSnapshot(from: entries, generation: 5)
    try snapshot.validate()
    XCTAssertEqual(snapshot.generation, 5)
    XCTAssertEqual(snapshot.words, ["OpenLess", "SenseVoice"])
  }

  // MARK: - StyleArchiveImport

  func testStyleArchiveImportValidatesExtensionAndSize() throws {
    let tmpDir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
    try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: tmpDir) }

    let txtURL = tmpDir.appendingPathComponent("bad.txt")
    try Data("not a zip".utf8).write(to: txtURL)
    XCTAssertThrowsError(try StyleArchiveImport.readBoundedBase64(from: txtURL)) { err in
      XCTAssertEqual(err as? StyleArchiveImport.Failure, .unsupported)
    }

    let validZipURL = tmpDir.appendingPathComponent("style.zip")
    let payload = Data([0x50, 0x4B, 0x03, 0x04, 0x01, 0x02])
    try payload.write(to: validZipURL)
    let encoded = try StyleArchiveImport.readBoundedBase64(from: validZipURL)
    XCTAssertEqual(Data(base64Encoded: encoded), payload)

    let hugeZipURL = tmpDir.appendingPathComponent("huge.zip")
    try Data(repeating: 0xAA, count: StyleArchiveImport.maximumBytes + 64).write(to: hugeZipURL)
    XCTAssertThrowsError(try StyleArchiveImport.readBoundedBase64(from: hugeZipURL)) { err in
      XCTAssertEqual(err as? StyleArchiveImport.Failure, .oversized)
    }
  }

  // MARK: - Account & E2EE State

  func testSyncPasswordPolicyAndSummaryStates() {
    XCTAssertFalse(SyncPasswordPolicy.meetsBasicRequirements("Short1A"))
    XCTAssertFalse(SyncPasswordPolicy.meetsBasicRequirements("alllowercase1234"))
    XCTAssertFalse(SyncPasswordPolicy.meetsBasicRequirements("NoDigitsHereAtAll"))
    XCTAssertTrue(SyncPasswordPolicy.meetsBasicRequirements("StrongPass1234"))

    let locked = EncryptedSyncStatus(enabled: true, keyState: "locked", syncState: "unlock_required")
    XCTAssertEqual(locked.summaryState, .locked)
    let unlocked = EncryptedSyncStatus(enabled: true, keyState: "unlocked", syncState: "ready")
    XCTAssertEqual(unlocked.summaryState, .unlocked)
    let conflict = EncryptedSyncStatus(enabled: true, keyState: "unlocked", syncState: "conflict")
    XCTAssertEqual(conflict.summaryState, .conflict)

    // Fresh device where cloud vault already exists must prompt unlock, NOT set new password.
    let cloudExistsSnapshot = EncryptedSyncStatus(
      enabled: false,
      keyState: "locked",
      syncState: "disabled",
      hasCloudSnapshot: true
    )
    XCTAssertTrue(cloudExistsSnapshot.hasExistingCloudVault)
    XCTAssertEqual(cloudExistsSnapshot.summaryState, .locked)

    let cloudExistsNextStep = EncryptedSyncStatus(
      enabled: false,
      keyState: "locked",
      syncState: "disabled",
      nextStep: "unlock"
    )
    XCTAssertTrue(cloudExistsNextStep.hasExistingCloudVault)
    XCTAssertEqual(cloudExistsNextStep.summaryState, .locked)

    let cloudExistsVaultID = EncryptedSyncStatus(
      enabled: false,
      keyState: "locked",
      syncState: "disabled",
      vaultId: "vault-existing"
    )
    XCTAssertTrue(cloudExistsVaultID.hasExistingCloudVault)
    XCTAssertEqual(cloudExistsVaultID.summaryState, .locked)

    let noCloudVault = EncryptedSyncStatus(
      enabled: false,
      keyState: "locked",
      syncState: "disabled",
      hasCloudSnapshot: false,
      nextStep: "create"
    )
    XCTAssertFalse(noCloudVault.hasExistingCloudVault)
    XCTAssertEqual(noCloudVault.summaryState, .disabled)

    let restoreReviewNextStep = EncryptedSyncStatus(
      enabled: false,
      keyState: "unlocked",
      syncState: "disabled",
      hasCloudSnapshot: true,
      nextStep: "restore_review"
    )
    XCTAssertEqual(restoreReviewNextStep.summaryState, .conflict)
    XCTAssertTrue(restoreReviewNextStep.needsConflictReview)

    let unlockedWithoutBaseline = EncryptedSyncStatus(
      enabled: false,
      keyState: "unlocked",
      syncState: "disabled",
      lastSyncedLocalGeneration: nil,
      hasCloudSnapshot: true
    )
    XCTAssertEqual(unlockedWithoutBaseline.summaryState, .conflict)

    let unlockedWithBaseline = EncryptedSyncStatus(
      enabled: false,
      keyState: "unlocked",
      syncState: "disabled",
      lastSyncedLocalGeneration: "4",
      hasCloudSnapshot: true
    )
    XCTAssertEqual(unlockedWithBaseline.summaryState, .unlocked)

    // Consented V2 restarted without remembered key or probe metadata must stay locked, not disabled.
    let consentedRestartLocked = EncryptedSyncStatus(
      enabled: true,
      keyState: "locked",
      syncState: "disabled",
      hasCloudSnapshot: nil,
      consentVersion: "dynamic-v2",
      currentConsentVersion: "dynamic-v2",
      consentCurrent: true
    )
    XCTAssertTrue(consentedRestartLocked.isConsentCurrent)
    XCTAssertEqual(consentedRestartLocked.summaryState, .locked)

    let staleConsent = EncryptedSyncStatus(
      enabled: true,
      keyState: "locked",
      syncState: "disabled",
      consentVersion: "old-v1",
      currentConsentVersion: "dynamic-v2",
      consentCurrent: false
    )
    XCTAssertFalse(staleConsent.isConsentCurrent)
    XCTAssertTrue(staleConsent.hasStaleConsent)
    XCTAssertEqual(staleConsent.summaryState, .disabled)
  }

  func testLocalSyncRecoveryGuardsAndAllowlists() {
    let healthy = LocalSyncRecoveryReport()
    let remoteCorrupt = EncryptedSyncStatus(syncState: "recovery_required", recoveryRequired: true)
    XCTAssertFalse(healthy.hasLocalIssue)
    XCTAssertTrue(LocalSyncRecoveryReport.canShowRemoteCacheReset(report: healthy, e2ee: remoteCorrupt))
    XCTAssertFalse(LocalSyncRecoveryReport.canShowRemoteCacheReset(report: nil, e2ee: remoteCorrupt))

    let pending = LocalSyncRecoveryReport(
      kind: .pendingRestore,
      syncFenced: true,
      pendingJournalReady: true,
      canRetryRecovery: true,
      canQuarantine: true
    )
    XCTAssertTrue(pending.hasLocalIssue)
    XCTAssertTrue(pending.canRetry)
    XCTAssertTrue(pending.canQuarantineAction)
    XCTAssertFalse(pending.canAcceptLocal)
    XCTAssertFalse(LocalSyncRecoveryReport.canShowRemoteCacheReset(report: pending, e2ee: remoteCorrupt))

    let restoring = LocalSyncRecoveryReport(
      kind: .pendingRestore,
      syncFenced: true,
      activeRestoreInProgress: true,
      canRetryRecovery: true,
      canQuarantine: true
    )
    XCTAssertFalse(restoring.canRetry)
    XCTAssertFalse(restoring.canQuarantineAction)

    let quarantined = LocalSyncRecoveryReport(
      kind: .quarantined,
      syncFenced: true,
      canAcceptQuarantinedLocal: true,
      activeQuarantine: .init(
        quarantineId: "q-1",
        createdAt: "2026-12-25T10:00:00Z",
        reason: "uncertain_interrupted_restore",
        preservedJournal: true,
        canInspectJournal: true,
        preservedLocalSnapshot: true,
        preservedProtectedCache: false
      )
    )
    XCTAssertTrue(quarantined.canAcceptLocal)
    XCTAssertTrue(quarantined.canInspectActiveQuarantine)
    XCTAssertFalse(LocalSyncRecoveryReport.canShowRemoteCacheReset(report: quarantined, e2ee: remoteCorrupt))
    XCTAssertEqual(
      LocalSyncRecoveryText.quarantineReason("arbitrary_raw_secret"),
      NSLocalizedString("未知同步异常", comment: "")
    )
  }

  // MARK: - PCMStartupRecovery

  @MainActor
  func testPCMStartupRecoveryRetriesOnceAndCleansUpOnFailure() async throws {
    var attempts = 0
    var cleanups = 0
    var rebuilds = 0

    try await PCMStartupRecovery.run(
      operation: {
        attempts += 1
        if attempts == 1 { throw ApplicationFailure.invalidAudio }
      },
      cleanup: { cleanups += 1 },
      rebuild: { rebuilds += 1 }
    )
    XCTAssertEqual(attempts, 2)
    XCTAssertEqual(cleanups, 1)
    XCTAssertEqual(rebuilds, 1)
  }

  // MARK: - AppInterfacePreferences

  @MainActor
  func testAppInterfacePreferencesPersistsAndHandlesSyncFailure() {
    let suiteName = "app.openless.tests.\(UUID().uuidString)"
    let defaults = UserDefaults(suiteName: suiteName)!
    defer { defaults.removePersistentDomain(forName: suiteName) }

    var shouldFail = true
    var synced: [OpenLessShared.InterfacePreferences] = []
    let prefs = AppInterfacePreferences(store: InterfacePreferenceStore(defaults: defaults)) { value in
      if shouldFail { throw ContractError.unavailable }
      synced.append(value)
    }

    prefs.appearance = .dark
    prefs.accentColor = .teal
    XCTAssertNotNil(prefs.syncWarning)
    XCTAssertEqual(prefs.colorScheme, .dark)
    XCTAssertEqual(AppDesign.currentAccent, .teal)
    XCTAssertEqual(KeyboardThemeColors.currentAccent, .teal)
    XCTAssertEqual(KeyboardThemeColors.voicePrimaryHex, 0x14B8A6)

    prefs.accentColor = .orange
    XCTAssertEqual(AppDesign.currentAccent, .orange)
    XCTAssertEqual(KeyboardThemeColors.voicePrimaryHex, 0xF97316)

    prefs.accentColor = .blue
    XCTAssertEqual(AppDesign.currentAccent, .blue)
    XCTAssertEqual(KeyboardThemeColors.voicePrimaryHex, 0x3D7EFF)

    prefs.accentColor = .teal
    shouldFail = false
    prefs.retrySync()
    XCTAssertNil(prefs.syncWarning)
    XCTAssertEqual(synced.last?.appearance, .dark)
    XCTAssertEqual(synced.last?.accentColor, .teal)

    // Restore default accent so subsequent tests start cleanly.
    prefs.accentColor = .blue
  }

  // MARK: - PiPLockRecovery & PiPKeepAliveController

  func testPiPLockRecoveryGrantsSingleRecoveryOnlyForLockedGeneration() {
    var recovery = PiPLockRecovery()
    let genA = UUID()
    let genB = UUID()

    // Ordinary stop while unlocked must never grant recovery.
    recovery.didStop(generation: genA)
    XCTAssertFalse(recovery.consumeOnUnlock(generation: genA, active: false))

    // Active PiP interrupted during lock grants exactly one recovery on unlock.
    recovery.didLock(generation: genA, active: true, recovering: false)
    recovery.didStop(generation: genA)
    XCTAssertTrue(recovery.consumeOnUnlock(generation: genA, active: false))
    XCTAssertFalse(recovery.consumeOnUnlock(generation: genA, active: false))

    // Active PiP that stays active across unlock needs no recovery.
    recovery.didLock(generation: genA, active: true, recovering: false)
    XCTAssertFalse(recovery.consumeOnUnlock(generation: genA, active: true))

    // Mismatched replacement generation cannot claim a lock-time grant without explicit stop.
    recovery.didLock(generation: genA, active: true, recovering: false)
    XCTAssertFalse(recovery.consumeOnUnlock(generation: genB, active: false))

    // Recovering state at lock time preserves recovery grant on unlock.
    recovery.didLock(generation: genA, active: false, recovering: true)
    XCTAssertTrue(recovery.consumeOnUnlock(generation: genA, active: false))
  }

  @MainActor
  func testPiPKeepAliveControllerArmDeactivateAndUnattachedSafety() {
    let pip = PiPKeepAliveController(usePrivateHooks: false)
    var stateChangeCount = 0
    pip.onStateChanged = { stateChangeCount += 1 }

    XCTAssertFalse(pip.isArmed)
    XCTAssertFalse(pip.shouldMountSource)
    XCTAssertFalse(pip.isActive)
    XCTAssertNil(pip.sourceView.window)
    XCTAssertEqual(pip.statusTitle, pip.isSupported ? "未开启" : "设备不支持画中画")

    pip.activate(defaultHidden: true)
    XCTAssertTrue(pip.isArmed)
    XCTAssertTrue(pip.shouldMountSource)
    XCTAssertTrue(pip.defaultHidden)
    XCTAssertGreaterThanOrEqual(stateChangeCount, 1)
    XCTAssertTrue(pip.diagnosticSummary.contains("route=videoCall"))

    // Calling startIfPossible and scene-phase changes before sourceView attaches to a window must not crash.
    pip.startIfPossible()
    pip.handleScenePhaseChanged(isForeground: false)
    pip.updateVisualState(.recording)
    pip.handleScenePhaseChanged(isForeground: true)

    pip.deactivate()
    XCTAssertFalse(pip.isArmed)
    XCTAssertFalse(pip.shouldMountSource)
    XCTAssertFalse(pip.isActive)
    XCTAssertNil(pip.lastError)
    XCTAssertEqual(pip.statusTitle, pip.isSupported ? "未开启" : "设备不支持画中画")
  }

  @MainActor
  func testHostAudioRuntimePiPLifecycleNeverTouchesAudioSession() {
    let driver = AudioSessionActivationSpy()
    let audioSession = AudioSessionCoordinator(driver: driver)
    let permissions = MockPermissionPort(microphone: .notDetermined)
    let audio = OnDemandAudioController(permissions: permissions, audioSession: audioSession)
    let pip = PiPKeepAliveController(usePrivateHooks: false)
    let runtime = HostAudioRuntimeAdapter(audio: audio, pip: pip)

    runtime.activatePiP()
    XCTAssertTrue(pip.isArmed)
    runtime.updatePiPVisual(phase: .idle)
    pip.handleScenePhaseChanged(isForeground: false)
    pip.handleScenePhaseChanged(isForeground: true)
    runtime.deactivatePiP()

    XCTAssertFalse(pip.isArmed)
    XCTAssertEqual(driver.activateCount, 0, "Idle PiP must never activate AVAudioSession")
    XCTAssertEqual(driver.deactivateCount, 0, "Idle PiP deactivate must never call AVAudioSession.setActive(false)")
    XCTAssertEqual(permissions.microphoneRequestCount, 0, "Idle PiP must never request microphone permission")
  }
}
