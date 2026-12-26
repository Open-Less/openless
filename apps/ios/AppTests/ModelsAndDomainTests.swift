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

  func testCoreCorrectionEntryPreservesIsRegexAndLegacyJSON() throws {
    let coreJSON = Data(
      #"{"id":"c1","pattern":"(\\d+)\\s*粒","replacement":"$1例","enabled":true,"createdAt":"2026-01-01T00:00:00Z","source":"manual","isRegex":true}"#.utf8
    )
    let regexEntry = try JSONDecoder().decode(CoreCorrectionEntry.self, from: coreJSON)
    XCTAssertEqual(regexEntry.pattern, #"(\d+)\s*粒"#)
    XCTAssertEqual(regexEntry.fromText, #"(\d+)\s*粒"#)
    XCTAssertEqual(regexEntry.replacement, "$1例")
    XCTAssertEqual(regexEntry.toText, "$1例")
    XCTAssertEqual(regexEntry.source, "manual")
    XCTAssertTrue(regexEntry.isRegex)

    let encodedRegex = try JSONEncoder().encode(regexEntry)
    let encodedRegexObj = try XCTUnwrap(try JSONSerialization.jsonObject(with: encodedRegex) as? [String: Any])
    XCTAssertEqual(encodedRegexObj["isRegex"] as? Bool, true)

    let legacyJSON = Data(#"{"id":"c2","fromText":"open less","toText":"OpenLess","enabled":true}"#.utf8)
    let legacyEntry = try JSONDecoder().decode(CoreCorrectionEntry.self, from: legacyJSON)
    XCTAssertEqual(legacyEntry.pattern, "open less")
    XCTAssertEqual(legacyEntry.replacement, "OpenLess")
    XCTAssertFalse(legacyEntry.isRegex)

    let encodedLegacy = try JSONEncoder().encode(legacyEntry)
    let encodedLegacyObj = try XCTUnwrap(try JSONSerialization.jsonObject(with: encodedLegacy) as? [String: Any])
    XCTAssertNil(encodedLegacyObj["isRegex"])

    let emptyReplacementJSON = Data(#"{"id":"c3","pattern":"um","replacement":null}"#.utf8)
    let emptyReplacementEntry = try JSONDecoder().decode(CoreCorrectionEntry.self, from: emptyReplacementJSON)
    XCTAssertEqual(emptyReplacementEntry.pattern, "um")
    XCTAssertEqual(emptyReplacementEntry.replacement, "")
    XCTAssertTrue(emptyReplacementEntry.enabled)
    XCTAssertFalse(emptyReplacementEntry.isRegex)

    let listData = Data(
      #"""
      {"rules":[
        {"id":"a","pattern":"(\\d+)粒","replacement":"$1例","isRegex":true},
        {"id":"b","pattern":"{num}粒","replacement":"{num}例"},
        {"id":"c","pattern":"open less","replacement":"OpenLess"},
        {"id":"d","pattern":"um","replacement":""},
        {"id":"e","pattern":"off","replacement":"OFF","enabled":false}
      ]}
      """#.utf8
    )
    let decodedList = try ContentLibraryUseCase.decodeCorrectionList(from: listData)
    XCTAssertEqual(decodedList.map(\.id), ["a", "b", "c", "d", "e"])
    let snapshot = ContentLibraryUseCase.makeCorrectionRuleSnapshot(from: decodedList)
    XCTAssertEqual(snapshot.rules.count, 4)
    XCTAssertEqual(
      snapshot.apply(to: #"open less um (\d+)粒 {num}粒 off"#),
      #"OpenLess  (\d+)粒 {num}粒 off"#
    )
  }

  func testStructuredCorrectionRuleBridgeErrorsAndLegacyFallbacks() {
    let structuredCases: [(response: [String: Any], expectedContains: [String])] = [
      (
        [
          "code": "invalid_regex",
          "error": "ignored english text",
          "details": [
            "kind": "correction_rule",
            "reason": "invalid_regex",
            "detail": "unclosed group",
            "extra": "should_not_leak",
          ],
        ],
        ["unclosed group"]
      ),
      (
        [
          "code": "pattern_too_long",
          "error": "ignored",
          "details": ["kind": "correction_rule", "reason": "pattern_too_long", "limit": 512],
        ],
        ["512"]
      ),
      (
        [
          "code": "replacement_too_long",
          "error": "ignored",
          "details": ["kind": "correction_rule", "reason": "replacement_too_long", "limit": 16_384],
        ],
        ["16384"]
      ),
      (
        [
          "code": "regex_too_complex",
          "error": "ignored",
          "details": ["kind": "correction_rule", "reason": "regex_too_complex", "limit": 262_144],
        ],
        ["262144"]
      ),
      (
        [
          "code": "capture_index_out_of_range",
          "error": "ignored",
          "details": [
            "kind": "correction_rule",
            "reason": "capture_index_out_of_range",
            "position": 1,
            "reference": "$2",
            "captureCount": 1,
          ],
        ],
        ["$2", "1"]
      ),
      (
        [
          "code": "unknown_capture_group",
          "error": "ignored",
          "details": [
            "kind": "correction_rule",
            "reason": "unknown_capture_group",
            "position": 0,
            "reference": "$1a",
            "hint": "${1}a",
          ],
        ],
        ["$1a", "${1}a"]
      ),
      (
        [
          "code": "unknown_capture_group",
          "error": "ignored",
          "details": [
            "kind": "correction_rule",
            "reason": "unknown_capture_group",
            "reference": "${foo}",
          ],
        ],
        ["${foo}"]
      ),
      (
        [
          "code": "unclosed_replacement_ref",
          "error": "ignored",
          "details": ["kind": "correction_rule", "reason": "unclosed_replacement_ref"],
        ],
        ["${...}"]
      ),
      (
        [
          "code": "invalid_replacement_ref",
          "error": "ignored",
          "details": ["kind": "correction_rule", "reason": "invalid_replacement_ref"],
        ],
        ["${}"]
      ),
      (
        [
          "code": "unsupported_num_wildcard",
          "error": "ignored",
          "details": ["kind": "correction_rule", "reason": "unsupported_num_wildcard"],
        ],
        ["{num}"]
      ),
      (
        [
          "code": "empty_pattern",
          "error": "ignored",
          "details": ["kind": "correction_rule", "reason": "empty_pattern"],
        ],
        []
      ),
      (
        [
          "code": "empty_regex",
          "error": "ignored",
          "details": ["kind": "correction_rule", "reason": "empty_regex"],
        ],
        []
      ),
    ]

    for item in structuredCases {
      let err = CoreBridgeError.fromResponse(item.response)
      let localized = err.localizedDescription
      XCTAssertFalse(localized.isEmpty)
      XCTAssertNotEqual(localized, err.code)
      XCTAssertFalse(localized.contains("should_not_leak"))
      for fragment in item.expectedContains {
        XCTAssertTrue(localized.contains(fragment), "Missing '\(fragment)' in '\(localized)'")
      }
      // Single localization & idempotency.
      XCTAssertEqual(err.errorDescription, localized)
      XCTAssertEqual(localizedCoreErrorMessage(localized), localized)
    }

    // Non-correction_rule details must be discarded; invalid numeric types rejected.
    XCTAssertNil(CorrectionRuleErrorDetails.parse(from: [
      "kind": "other",
      "reason": "invalid_regex",
      "detail": "secret",
    ]))
    let sanitized = CorrectionRuleErrorDetails.parse(from: [
      "kind": "correction_rule",
      "reason": "pattern_too_long",
      "limit": true,
      "position": -1,
      "captureCount": 1.5,
      "detail": "   ",
      "extra": "secret",
    ])
    XCTAssertEqual(sanitized, CorrectionRuleErrorDetails(reason: "pattern_too_long"))

    // Legacy errors without details fall back safely without scraping English sentences.
    let legacyCases: [(code: String, raw: String, expected: String)] = [
      ("pattern_too_long", "regex pattern exceeds 512 bytes", NSLocalizedString("正则规则过长", comment: "")),
      ("replacement_too_long", "regex replacement exceeds 16384 bytes", NSLocalizedString("正则替换文本过长", comment: "")),
      ("regex_too_complex", "regex exceeds complexity limit (262144 bytes)", NSLocalizedString("正则规则过于复杂", comment: "")),
      ("invalid_regex", "invalid regex pattern: unclosed group", NSLocalizedString("正则规则无效", comment: "")),
      ("capture_index_out_of_range", "replacement references $2, but the regex defines 1 capture group(s)", NSLocalizedString("替换捕获组编号超出范围", comment: "")),
      ("unknown_capture_group", "replacement references unknown group $1a; did you mean ${1}a?", NSLocalizedString("替换引用了不存在的捕获组", comment: "")),
      ("invalid_argument", "pattern is required", NSLocalizedString("请输入纠错匹配内容", comment: "")),
      ("invalid_argument", "replacement is required", NSLocalizedString("请输入纠错替换内容", comment: "")),
      ("invalid_argument", "isRegex must be a boolean", NSLocalizedString("正则模式参数无效", comment: "")),
      ("invalid_argument", "correction rule not found", NSLocalizedString("未找到该纠错规则", comment: "")),
      ("invalid_argument", "regex pattern is empty", NSLocalizedString("请输入正则表达式", comment: "")),
      ("invalid_argument", "unsupported correction rule syntax", NSLocalizedString("仅支持字面替换，或一个 {num} 数字通配规则（例如 {num}粒 → {num}例）", comment: "")),
    ]
    for item in legacyCases {
      let err = CoreBridgeError.fromResponse(["code": item.code, "error": item.raw])
      XCTAssertNil(err.details)
      XCTAssertEqual(err.localizedDescription, item.expected)
    }
  }

  func testProviderFailureMessagesAndHistoryEntryDecoding() throws {
    let reasons = [
      "reasoning_no_text",
      "response_incomplete",
      "auth_failed",
      "quota_exhausted",
      "model_invalid",
      "network",
      "timeout",
      "rate_limited",
      "endpoint_not_found",
      "context_too_large",
      "bad_request",
      "channel_not_configured",
    ]
    var seen = Set<String>()
    for reason in reasons {
      let specific = try XCTUnwrap(ProviderFailureMessage.specific(for: reason))
      XCTAssertNotEqual(specific, ProviderFailureMessage.generic)
      XCTAssertFalse(specific.contains(reason))
      XCTAssertTrue(seen.insert(specific).inserted, "Expected distinct copy for '\(reason)'")
      XCTAssertEqual(ProviderFailureMessage.localized(for: reason), specific)
    }
    for unknown in [nil, "", "  ", "unknown_future_reason"] {
      XCTAssertNil(ProviderFailureMessage.specific(for: unknown))
      XCTAssertEqual(ProviderFailureMessage.localized(for: unknown), ProviderFailureMessage.generic)
    }

    let failedJSON = Data(
      #"{"id":"h1","createdAt":"2026-12-25T10:00:00Z","finalText":"raw","rawTranscript":"raw","errorCode":"polishFailed","providerFailure":"reasoning_no_text"}"#.utf8
    )
    let failedEntry = try JSONDecoder().decode(CoreHistoryEntry.self, from: failedJSON)
    XCTAssertEqual(failedEntry.providerFailure, "reasoning_no_text")
    XCTAssertEqual(failedEntry.statusTitle, NSLocalizedString("润色未完成，原文已保留", comment: ""))
    XCTAssertEqual(
      failedEntry.providerFailureMessage,
      ProviderFailureMessage.specific(for: "reasoning_no_text")
    )

    let unknownJSON = Data(
      #"{"id":"h2","createdAt":"2026-12-25T10:01:00Z","finalText":"raw","rawTranscript":"raw","errorCode":"polishFailed","providerFailure":"unlisted_code"}"#.utf8
    )
    let unknownEntry = try JSONDecoder().decode(CoreHistoryEntry.self, from: unknownJSON)
    XCTAssertNil(unknownEntry.providerFailureMessage)

    let legacyEntry = CoreHistoryEntry(
      id: "h3",
      createdAt: "2026-12-25T10:02:00Z",
      finalText: "raw",
      rawTranscript: "raw",
      errorCode: "llmNotConfigured"
    )
    XCTAssertEqual(legacyEntry.statusTitle, NSLocalizedString("未配置模型，原文已保留", comment: ""))
    XCTAssertEqual(
      legacyEntry.providerFailureMessage,
      ProviderFailureMessage.specific(for: "channel_not_configured")
    )
  }

  func testExternalSyncDTOsValidationAndRedaction() throws {
    let encoder = JSONEncoder()
    let decoder = JSONDecoder()

    for (provider, expected) in [
      (ExternalSyncProvider.webDav, "web_dav"),
      (.s3, "s3"),
      (.gitHub, "git_hub"),
      (.azure, "azure"),
    ] {
      let data = try encoder.encode(provider)
      XCTAssertEqual(String(decoding: data, as: UTF8.self), "\"\(expected)\"")
      XCTAssertEqual(try decoder.decode(ExternalSyncProvider.self, from: data), provider)
    }

    for (choice, expected) in [(ExternalSyncChoice.local, "local"), (.remote, "remote")] {
      let data = try encoder.encode(choice)
      XCTAssertEqual(String(decoding: data, as: UTF8.self), "\"\(expected)\"")
      XCTAssertEqual(try decoder.decode(ExternalSyncChoice.self, from: data), choice)
    }

    let config = ExternalSyncConfig(
      provider: .s3,
      endpoint: "https://s3.us-east-1.amazonaws.com/bucket/vault.enc",
      username: "AKIA_TEST_KEY",
      secret: "secret-never-log-xyz",
      region: "us-east-1",
      branch: "",
      sessionToken: "session-never-log-abc"
    )
    let encodedConfig = try encoder.encode(config)
    let jsonObj = try XCTUnwrap(JSONSerialization.jsonObject(with: encodedConfig) as? [String: Any])
    XCTAssertEqual(jsonObj["provider"] as? String, "s3")
    XCTAssertEqual(jsonObj["session_token"] as? String, "session-never-log-abc")
    XCTAssertNil(jsonObj["sessionToken"])
    XCTAssertEqual(try decoder.decode(ExternalSyncConfig.self, from: encodedConfig), config)
    for rendered in [String(describing: config), String(reflecting: config)] {
      XCTAssertFalse(rendered.contains(config.endpoint))
      XCTAssertFalse(rendered.contains(config.username))
      XCTAssertFalse(rendered.contains(config.secret))
      XCTAssertFalse(rendered.contains(config.sessionToken))
    }

    XCTAssertNil(config.validationErrorMessage())
    XCTAssertNotNil(ExternalSyncConfig(
      provider: .webDav,
      endpoint: "http://dav.example.com/vault.enc",
      username: "alice",
      secret: "pw"
    ).validationErrorMessage())
    XCTAssertNotNil(ExternalSyncConfig(
      provider: .webDav,
      endpoint: "https://dav.example.com/vault.enc",
      username: "bad:user",
      secret: "pw"
    ).validationErrorMessage())
    XCTAssertNil(ExternalSyncConfig(
      provider: .gitHub,
      endpoint: "owner/repo/sync/vault.enc",
      secret: "pat-value",
      branch: "main"
    ).validationErrorMessage())
    XCTAssertNotNil(ExternalSyncConfig(
      provider: .gitHub,
      endpoint: "owner/repo",
      secret: "pat-value",
      branch: "main"
    ).validationErrorMessage())
    XCTAssertNil(ExternalSyncConfig(
      provider: .azure,
      endpoint: "https://acct.blob.core.windows.net/c/vault.enc",
      secret: "sv=2023-11-03&sig=abc123"
    ).validationErrorMessage())
    XCTAssertNotNil(ExternalSyncConfig(
      provider: .azure,
      endpoint: "https://acct.blob.core.windows.net/c/vault.enc?sig=inline",
      secret: "sv=2023-11-03&sig=abc123"
    ).validationErrorMessage())
    XCTAssertNotNil(ExternalSyncConfig(
      provider: .azure,
      endpoint: "https://acct.blob.core.windows.net/c/vault.enc",
      secret: "sv=2023-11-03&sp=rw"
    ).validationErrorMessage())

    let statusJSON = Data(
      #"{"provider":"git_hub","enabled":true,"busy":false,"locked":true,"remembered":false,"lastSuccess":"2026-12-27T00:00:00Z","error":null,"review":null,"revision":"rev-1"}"#.utf8
    )
    let status = try decoder.decode(ExternalSyncStatus.self, from: statusJSON)
    XCTAssertEqual(status.provider, .gitHub)
    XCTAssertTrue(status.isConfigured)
    XCTAssertEqual(status.summaryState, .locked)
    XCTAssertEqual(ExternalSyncStatus().summaryState, .unconfigured)
    XCTAssertEqual(ExternalSyncStatus(provider: .webDav, enabled: true, busy: true).summaryState, .busy)
    XCTAssertEqual(ExternalSyncStatus(provider: .webDav, enabled: true, review: "tok").summaryState, .review)
    XCTAssertEqual(ExternalSyncStatus(provider: .webDav, enabled: true, error: "unauthorized").summaryState, .error)
    XCTAssertEqual(ExternalSyncStatus(provider: .webDav, enabled: false).summaryState, .paused)
    XCTAssertEqual(ExternalSyncStatus(provider: .webDav, enabled: true).summaryState, .enabled)

    let unknown = "secret_echo_never_shown"
    XCTAssertFalse(AccountSyncErrorCatalog.message(for: unknown).contains(unknown))
    XCTAssertEqual(
      AccountSyncErrorCatalog.message(for: unknown),
      AccountSyncErrorCatalog.message(for: "another_unknown")
    )
  }

  func testExternalSyncConflictBackwardCompatibleDecodingRedactionAndValidation() throws {
    let decoder = JSONDecoder()

    // Legacy status payload missing `conflicts` and optional flags still decodes cleanly.
    let legacyJSON = Data(#"{"provider":"web_dav","review":"rev-old"}"#.utf8)
    let legacy = try decoder.decode(ExternalSyncStatus.self, from: legacyJSON)
    XCTAssertEqual(legacy.provider, .webDav)
    XCTAssertFalse(legacy.enabled)
    XCTAssertFalse(legacy.busy)
    XCTAssertFalse(legacy.locked)
    XCTAssertFalse(legacy.remembered)
    XCTAssertEqual(legacy.conflicts, [])
    XCTAssertTrue(legacy.needsReview)

    // Null conflicts field also defaults to empty.
    let nullConflictsJSON = Data(
      #"{"provider":"s3","enabled":true,"busy":false,"locked":false,"remembered":false,"conflicts":null}"#.utf8
    )
    let nullConflicts = try decoder.decode(ExternalSyncStatus.self, from: nullConflictsJSON)
    XCTAssertEqual(nullConflicts.conflicts, [])

    // Full camelCase conflict payload with missing optional fields in second item.
    let conflictsJSON = Data(
      #"""
      {
        "provider": "git_hub",
        "enabled": true,
        "busy": false,
        "locked": false,
        "remembered": false,
        "review": "rev-token-1",
        "conflicts": [
          {"id":"opaque-cred-1","kind":"provider_credentials","reason":"delete_modify","sensitive":true,"localMs":1709164800000,"remoteMs":1709251200000},
          {"id":"opaque-dict-2"}
        ]
      }
      """#.utf8
    )
    let status = try decoder.decode(ExternalSyncStatus.self, from: conflictsJSON)
    XCTAssertEqual(status.conflicts.count, 2)
    let first = status.conflicts[0]
    let second = status.conflicts[1]
    XCTAssertEqual(first.kind, "provider_credentials")
    XCTAssertEqual(first.reason, "delete_modify")
    XCTAssertTrue(first.sensitive)
    XCTAssertEqual(first.localMs, 1_709_164_800_000)
    XCTAssertEqual(first.remoteMs, 1_709_251_200_000)
    XCTAssertEqual(second.kind, "other")
    XCTAssertEqual(second.reason, "other")
    XCTAssertFalse(second.sensitive)
    XCTAssertNil(second.localMs)
    XCTAssertNil(second.remoteMs)

    // Description redacts opaque IDs.
    XCTAssertFalse(String(describing: first).contains("opaque-cred-1"))
    XCTAssertFalse(String(reflecting: first).contains("opaque-cred-1"))

    // Sensitive items always omit timestamps even when localMs/remoteMs are populated.
    let utc = try XCTUnwrap(TimeZone(secondsFromGMT: 0))
    let unknownDateText = NSLocalizedString("日期/时间未知", comment: "")
    XCTAssertEqual(
      ExternalSyncConflictLabels.displayTimeText(for: first, side: .local, timeZone: utc),
      unknownDateText
    )
    XCTAssertEqual(
      ExternalSyncConflictLabels.displayTimeText(for: first, side: .remote, timeZone: utc),
      unknownDateText
    )

    // Unknown kind/reason fall back to safe allowlisted strings.
    let rawLeak = ExternalSyncConflict(
      id: "secret-id-99",
      kind: "unlisted_secret_kind",
      reason: "unlisted_secret_reason",
      sensitive: false,
      localMs: 1_709_164_800_000,
      remoteMs: nil
    )
    XCTAssertFalse(ExternalSyncConflictLabels.categoryTitle(for: rawLeak.kind).contains("unlisted_secret_kind"))
    XCTAssertFalse(ExternalSyncConflictLabels.reasonTitle(for: rawLeak.reason).contains("unlisted_secret_reason"))

    // Timestamp formatting handles leap day, cross-day timezone, DST, and invalid epochs.
    XCTAssertEqual(ExternalSyncConflictLabels.formattedTimestamp(1_709_164_800_000, timeZone: utc), "2024-02-29 00:00")
    let tokyo = try XCTUnwrap(TimeZone(identifier: "Asia/Tokyo"))
    XCTAssertEqual(ExternalSyncConflictLabels.formattedTimestamp(1_709_164_800_000 - 60_000, timeZone: tokyo), "2024-02-29 08:59")
    let ny = try XCTUnwrap(TimeZone(identifier: "America/New_York"))
    XCTAssertEqual(ExternalSyncConflictLabels.formattedTimestamp(1_710_053_940_000, timeZone: ny), "2024-03-10 01:59")
    XCTAssertEqual(ExternalSyncConflictLabels.formattedTimestamp(1_710_053_940_000 + 120_000, timeZone: ny), "2024-03-10 03:01")
    for invalid: Int64? in [nil, 0, -1, Int64.min, Int64.max] {
      XCTAssertNil(ExternalSyncConflictLabels.formattedTimestamp(invalid, timeZone: utc))
    }

    // Choice validation & stale review detection.
    XCTAssertEqual(
      ExternalSyncConflictLabels.validateChoices(conflicts: status.conflicts, choices: [first.id: .local]),
      "sync_conflict_choice_required"
    )
    XCTAssertEqual(
      ExternalSyncConflictLabels.validateChoices(conflicts: status.conflicts, choices: ["unknown": .local]),
      "stale_review"
    )
    let mixedChoices: [String: ExternalSyncChoice] = [first.id: .local, second.id: .remote]
    XCTAssertNil(ExternalSyncConflictLabels.validateChoices(conflicts: status.conflicts, choices: mixedChoices))
    let counts = ExternalSyncConflictLabels.choiceCounts(conflicts: status.conflicts, choices: mixedChoices)
    XCTAssertEqual(counts.selected, 2)
    XCTAssertEqual(counts.local, 1)
    XCTAssertEqual(counts.remote, 1)
    XCTAssertEqual(
      ExternalSyncConflictLabels.validateChoices(conflicts: [], choices: [:]),
      "stale_review"
    )
    XCTAssertEqual(
      ExternalSyncConflictLabels.validateChoices(
        conflicts: [ExternalSyncConflict(id: "dup", kind: "dictionary", reason: "both_modified"),
                    ExternalSyncConflict(id: "dup", kind: "dictionary", reason: "both_modified")],
        choices: ["dup": .local]
      ),
      "stale_review"
    )

    XCTAssertFalse(
      ExternalSyncConflictLabels.hasStaleReview(
        current: status,
        review: "rev-token-1",
        conflicts: status.conflicts
      )
    )
    XCTAssertTrue(
      ExternalSyncConflictLabels.hasStaleReview(
        current: status,
        review: "rev-token-other",
        conflicts: status.conflicts
      )
    )
    var lockedStatus = ExternalSyncStatus(
      provider: .gitHub,
      enabled: true,
      locked: true,
      review: "rev-token-1",
      conflicts: status.conflicts
    )
    XCTAssertTrue(
      ExternalSyncConflictLabels.hasStaleReview(
        current: lockedStatus,
        review: "rev-token-1",
        conflicts: status.conflicts
      )
    )
    lockedStatus = ExternalSyncStatus(
      provider: .gitHub,
      enabled: true,
      locked: false,
      review: "rev-token-1",
      conflicts: [first]
    )
    XCTAssertTrue(
      ExternalSyncConflictLabels.hasStaleReview(
        current: lockedStatus,
        review: "rev-token-1",
        conflicts: status.conflicts
      )
    )
  }

  func testExternalSyncActionStatePauseWhileBusyAndCredentialUpdate() {
    let unconfigured = ExternalSyncActionState.evaluate(
      status: nil,
      officialActive: false,
      localSyncFenced: false,
      operationInFlight: false,
      pausePending: false,
      disconnectInFlight: false
    )
    XCTAssertEqual(unconfigured.state, .unconfigured)
    XCTAssertFalse(unconfigured.canPause)
    XCTAssertFalse(unconfigured.canUpdateCredentials)

    // Core auto-sync busy: pause allowed, other actions blocked.
    let autoBusy = ExternalSyncStatus(provider: .webDav, enabled: true, busy: true)
    let autoBusyActions = ExternalSyncActionState.evaluate(
      status: autoBusy,
      officialActive: false,
      localSyncFenced: false,
      operationInFlight: false,
      pausePending: false,
      disconnectInFlight: false
    )
    XCTAssertEqual(autoBusyActions.state, .busy)
    XCTAssertTrue(autoBusyActions.canPause)
    XCTAssertFalse(autoBusyActions.canSyncNow)
    XCTAssertFalse(autoBusyActions.canResume)
    XCTAssertFalse(autoBusyActions.canUpdateCredentials)
    XCTAssertFalse(autoBusyActions.canUnlock)
    XCTAssertFalse(autoBusyActions.canReview)
    XCTAssertFalse(autoBusyActions.canDisconnect)

    // Unlocking while enabled: pause allowed, unlock/disconnect blocked.
    let unlocking = ExternalSyncStatus(provider: .gitHub, enabled: true, busy: true, locked: true)
    let unlockingActions = ExternalSyncActionState.evaluate(
      status: unlocking,
      officialActive: false,
      localSyncFenced: false,
      operationInFlight: true,
      pausePending: false,
      disconnectInFlight: false
    )
    XCTAssertEqual(unlockingActions.state, .busy)
    XCTAssertTrue(unlockingActions.canPause)
    XCTAssertFalse(unlockingActions.canUnlock)
    XCTAssertFalse(unlockingActions.canDisconnect)

    // Waiting to pause: distinct state, duplicate pause rejected, other actions blocked.
    let pausingActions = ExternalSyncActionState.evaluate(
      status: unlocking,
      officialActive: false,
      localSyncFenced: false,
      operationInFlight: true,
      pausePending: true,
      disconnectInFlight: false
    )
    XCTAssertEqual(pausingActions.state, .pausing)
    XCTAssertFalse(pausingActions.canPause)
    XCTAssertFalse(pausingActions.canSyncNow)
    XCTAssertFalse(pausingActions.canResume)
    XCTAssertFalse(pausingActions.canUpdateCredentials)
    XCTAssertFalse(pausingActions.canUnlock)
    XCTAssertFalse(pausingActions.canReview)
    XCTAssertFalse(pausingActions.canDisconnect)

    // Disconnect in flight: pause is mutually exclusive.
    let disconnectingActions = ExternalSyncActionState.evaluate(
      status: ExternalSyncStatus(provider: .webDav, enabled: true),
      officialActive: false,
      localSyncFenced: false,
      operationInFlight: true,
      pausePending: false,
      disconnectInFlight: true
    )
    XCTAssertFalse(disconnectingActions.canPause)
    XCTAssertFalse(disconnectingActions.canDisconnect)

    // Core pause_target sets enabled=false and locked=true; state remains paused and allows credential update.
    let pausedLocked = ExternalSyncStatus(provider: .s3, enabled: false, locked: true)
    XCTAssertEqual(pausedLocked.summaryState, .paused)
    let pausedActions = ExternalSyncActionState.evaluate(
      status: pausedLocked,
      officialActive: false,
      localSyncFenced: false,
      operationInFlight: false,
      pausePending: false,
      disconnectInFlight: false
    )
    XCTAssertEqual(pausedActions.state, .paused)
    XCTAssertTrue(pausedActions.canResume)
    XCTAssertTrue(pausedActions.canUpdateCredentials)
    XCTAssertTrue(pausedActions.canUnlock)
    XCTAssertFalse(pausedActions.canPause)
    XCTAssertFalse(pausedActions.canSyncNow)

    // Busy, local recovery fencing, and official active block credential update and resume.
    XCTAssertFalse(
      ExternalSyncActionState.evaluate(
        status: pausedLocked,
        officialActive: false,
        localSyncFenced: true,
        operationInFlight: false,
        pausePending: false,
        disconnectInFlight: false
      ).canUpdateCredentials
    )
    XCTAssertFalse(
      ExternalSyncActionState.evaluate(
        status: pausedLocked,
        officialActive: true,
        localSyncFenced: false,
        operationInFlight: false,
        pausePending: false,
        disconnectInFlight: false
      ).canUpdateCredentials
    )
    XCTAssertFalse(
      ExternalSyncActionState.evaluate(
        status: ExternalSyncStatus(provider: .s3, enabled: false, busy: true, locked: true),
        officialActive: false,
        localSyncFenced: false,
        operationInFlight: false,
        pausePending: false,
        disconnectInFlight: false
      ).canUpdateCredentials
    )
  }
}
