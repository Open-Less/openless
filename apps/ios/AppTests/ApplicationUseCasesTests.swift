import Foundation
import OpenLessShared
import XCTest
@testable import OpenLess

nonisolated final class ApplicationUseCasesTests: XCTestCase {
  // MARK: - ProviderConfigUseCase

  @MainActor
  func testProviderSwitchProjectsCapabilitiesAndInvalidatesLocalSpeechCache() async throws {
    let core = MockCoreControlPort()
    let mailbox = MockVoiceMailboxPort()
    let speech = MockNativeSpeechPort()

    var activeASR = "ios-sensevoice"
    var pipelineMode = "traditional"
    var autoPolish = true

    core.handlers["listProviders"] = { _ in
      let json: [String: Any] = [
        "asr": [
          [
            "id": "ios-sensevoice",
            "kind": "asr",
            "name": "SenseVoice Small",
            "providerType": "sherpa-onnx-local",
            "isLocal": true,
            "configured": true,
            "hasSecret": true,
            "configuration": [:],
          ],
          [
            "id": "openai-asr",
            "kind": "asr",
            "name": "OpenAI Transcribe",
            "providerType": "openai",
            "isLocal": false,
            "configured": true,
            "hasSecret": true,
            "configuration": [
              "asr.endpoint": "https://api.openai.com/v1",
              "asr.model": "gpt-4o-mini-transcribe",
            ],
          ],
        ],
        "llm": [
          [
            "id": "openai-fast",
            "kind": "llm",
            "name": "OpenAI Fast",
            "providerType": "openai",
            "isLocal": false,
            "configured": true,
            "hasSecret": true,
            "configuration": [
              "ark.endpoint": "https://api.openai.com/v1",
              "ark.model_id": "gpt-4.1-nano",
            ],
          ],
        ],
        "omni": [
          [
            "id": "openai-realtime",
            "kind": "omni",
            "name": "OpenAI Realtime",
            "providerType": "openai-realtime",
            "isLocal": false,
            "configured": true,
            "hasSecret": true,
            "configuration": [
              "omni.endpoint": "wss://api.openai.com/v1/realtime",
              "omni.model": "gpt-realtime-2.1-mini",
            ],
          ],
        ],
        "activeAsrProvider": activeASR,
        "activeLlmProvider": "openai-fast",
        "activeOmniProvider": "openai-realtime",
        "pipelineMode": pipelineMode,
        "autoPolishEnabled": autoPolish,
        "canPolish": true,
        "canTranslate": true,
      ]
      return try JSONSerialization.data(withJSONObject: json)
    }

    core.handlers["setActiveProvider"] = { payload in
      if payload["kind"] as? String == "asr", let id = payload["channelId"] as? String {
        activeASR = id
      }
      return Data("{}".utf8)
    }

    core.handlers["setPipelineMode"] = { payload in
      if let mode = payload["mode"] as? String { pipelineMode = mode }
      return Data("{}".utf8)
    }

    core.handlers["setAutoPolish"] = { payload in
      if let flag = payload["enabled"] as? Bool { autoPolish = flag }
      return Data("{}".utf8)
    }

    let cachedCapabilities = KeyboardVoiceCapabilities(
      activeProviderID: "ios-sensevoice",
      activeProviderTitle: "SenseVoice Small",
      isLocalProvider: true,
      canPolish: true,
      canTranslate: true,
      activeStyleID: "builtin.light",
      activeStyleTitle: "轻度润色",
      availableStyles: [
        .init(id: "builtin.raw", title: "原文"),
        .init(id: "builtin.light", title: "轻度润色"),
      ],
      defaultTranslationLanguage: "中文",
      translationTargets: ["English", "中文"],
      autoPolishEnabled: true
    )
    mailbox.capabilitiesHistory = [cachedCapabilities]
    let useCase = ProviderConfigUseCase(core: core, mailbox: mailbox, speech: speech)
    useCase.updateLibraryContext(
      styles: nil,
      activeStylePackID: nil,
      translationTargets: ["English", "中文"],
      defaultTranslationLanguage: "中文"
    )
    XCTAssertEqual(mailbox.capabilitiesHistory, [cachedCapabilities])
    XCTAssertTrue(mailbox.runtimeSummaries.isEmpty)

    await useCase.refresh()

    XCTAssertEqual(useCase.capabilities.activeProviderID, "ios-sensevoice")
    XCTAssertEqual(useCase.configuration.activeLocalSpeechEngine, .senseVoice)
    XCTAssertEqual(useCase.configuration.channels.asr.first?.localSpeechEngine, .senseVoice)
    XCTAssertTrue(useCase.capabilities.isLocalProvider)
    XCTAssertTrue(useCase.capabilities.canPolish)
    XCTAssertTrue(useCase.capabilities.canTranslate)
    XCTAssertEqual(mailbox.capabilitiesHistory.last?.activeStyleID, "builtin.light")
    XCTAssertEqual(mailbox.capabilitiesHistory.last?.defaultTranslationLanguage, "中文")

    useCase.updateLibraryContext(
      styles: [.init(id: "builtin.light", name: "轻度润色")],
      activeStylePackID: "builtin.light",
      translationTargets: nil,
      defaultTranslationLanguage: nil
    )
    XCTAssertEqual(useCase.capabilities.translationTargets, ["English", "中文"])

    // Switch ASR -> cloud OpenAI: must immediately project to mailbox AND invalidate local speech cache
    try await useCase.setActiveProvider(kind: .asr, channelID: "openai-asr")
    XCTAssertEqual(useCase.capabilities.activeProviderID, "openai-asr")
    XCTAssertFalse(useCase.capabilities.isLocalProvider)
    XCTAssertEqual(speech.invalidateCount, 1)
    XCTAssertEqual(mailbox.capabilitiesHistory.last?.activeProviderID, "openai-asr")

    // Switch pipeline -> multimodal Realtime Omni
    try await useCase.setPipelineMode(.multimodal)
    XCTAssertTrue(useCase.configuration.isOmni)
    XCTAssertEqual(useCase.capabilities.activeProviderID, "openai-realtime")
    XCTAssertEqual(mailbox.runtimeSummaries.last?.usesOmni, true)

    // Disable auto polish
    try await useCase.setAutoPolish(enabled: false)
    XCTAssertFalse(useCase.capabilities.autoPolishEnabled)
  }

  @MainActor
  func testProviderConfigSeparatesChannelIDFromProtocolAndPreservesAllDisabledState() async throws {
    let core = MockCoreControlPort()
    let mailbox = MockVoiceMailboxPort()
    let speech = MockNativeSpeechPort()
    let useCase = ProviderConfigUseCase(core: core, mailbox: mailbox, speech: speech)

    // 1. Channel ID collides with "apple-speech" while protocol is cloud "volcengine".
    core.handlers["listProviders"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "asr": [
          [
            "id": "apple-speech",
            "kind": "asr",
            "name": "Volcengine Alias",
            "providerType": "volcengine",
            "enabled": true,
            "isLocal": false,
            "configured": true,
            "hasSecret": true,
            "configuration": ["asr.model": "bigmodel"],
          ],
          [
            "id": "apple-alt",
            "kind": "asr",
            "name": "Apple Alt",
            "providerType": "apple-speech",
            "enabled": true,
            "isLocal": true,
            "configured": true,
            "hasSecret": true,
            "configuration": [:],
          ],
        ],
        "llm": [],
        "omni": [],
        "activeAsrProvider": "apple-speech",
        "activeLlmProvider": "",
        "activeOmniProvider": "",
        "pipelineMode": "traditional",
        "autoPolishEnabled": false,
        "canPolish": false,
        "canTranslate": false,
      ])
    }
    await useCase.refresh()
    XCTAssertEqual(useCase.capabilities.activeProviderID, "apple-speech")
    XCTAssertFalse(useCase.capabilities.isLocalProvider)
    XCTAssertEqual(useCase.configuration.activeASRProviderType, "volcengine")
    XCTAssertNil(useCase.configuration.activeLocalSpeechEngine)
    XCTAssertFalse(SpeechRecognitionPolicy.requiresAppleSpeechPermission(
      activeASRProviderType: useCase.configuration.activeASRProviderType,
      usesOmni: useCase.configuration.isOmni
    ))
    XCTAssertEqual(useCase.runtimeSummary?.activeASR?.channelID, "apple-speech")
    XCTAssertEqual(useCase.runtimeSummary?.activeASR?.providerType, "volcengine")
    XCTAssertEqual(useCase.configuration.asrChannelID(for: .appleSpeechAnalyzer), "apple-alt")

    // 2. Custom channel ID backed by "apple-speech" protocol requires Apple Speech permission.
    core.handlers["listProviders"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "asr": [
          [
            "id": "apple-alt",
            "kind": "asr",
            "name": "Apple Alt",
            "providerType": "apple-speech",
            "enabled": true,
            "isLocal": true,
            "configured": true,
            "hasSecret": true,
            "configuration": [:],
          ],
        ],
        "llm": [],
        "omni": [],
        "activeAsrProvider": "apple-alt",
        "activeLlmProvider": "",
        "activeOmniProvider": "",
        "pipelineMode": "traditional",
        "autoPolishEnabled": false,
        "canPolish": false,
        "canTranslate": false,
      ])
    }
    await useCase.refresh()
    XCTAssertEqual(useCase.capabilities.activeProviderID, "apple-alt")
    XCTAssertTrue(useCase.capabilities.isLocalProvider)
    XCTAssertEqual(useCase.configuration.activeASRProviderType, "apple-speech")
    XCTAssertEqual(useCase.configuration.activeLocalSpeechEngine, .appleSpeechAnalyzer)
    XCTAssertTrue(SpeechRecognitionPolicy.requiresAppleSpeechPermission(
      activeASRProviderType: useCase.configuration.activeASRProviderType,
      usesOmni: useCase.configuration.isOmni
    ))
    XCTAssertEqual(useCase.runtimeSummary?.activeASR?.channelID, "apple-alt")
    XCTAssertEqual(useCase.runtimeSummary?.activeASR?.providerType, "apple-speech")

    // 3. All ASR channels disabled: activeASR is nil, ID/Title empty, isLocalProvider false, never resurrects Apple.
    core.handlers["listProviders"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "asr": [
          [
            "id": "apple-speech",
            "kind": "asr",
            "name": "Apple Speech",
            "providerType": "apple-speech",
            "enabled": false,
            "isLocal": true,
            "configured": true,
            "hasSecret": true,
            "configuration": [:],
          ],
          [
            "id": "ios-sensevoice",
            "kind": "asr",
            "name": "SenseVoice",
            "providerType": "sherpa-onnx-local",
            "enabled": false,
            "isLocal": true,
            "configured": true,
            "hasSecret": true,
            "configuration": [:],
          ],
        ],
        "llm": [],
        "omni": [],
        "activeAsrProvider": "",
        "activeLlmProvider": "",
        "activeOmniProvider": "",
        "pipelineMode": "traditional",
        "autoPolishEnabled": false,
        "canPolish": false,
        "canTranslate": false,
      ])
    }
    await useCase.refresh()
    XCTAssertNil(useCase.configuration.activeASR)
    XCTAssertNil(useCase.configuration.activeASRProviderType)
    XCTAssertNil(useCase.configuration.activeLocalSpeechEngine)
    XCTAssertFalse(useCase.configuration.credentialsStatus.asrConfigured)
    XCTAssertEqual(useCase.capabilities.activeProviderID, "")
    XCTAssertEqual(useCase.capabilities.activeProviderTitle, "")
    XCTAssertFalse(useCase.capabilities.isLocalProvider)
    XCTAssertFalse(useCase.capabilities.hasActiveProvider)
    XCTAssertNil(useCase.runtimeSummary?.activeASR)
    XCTAssertEqual(useCase.runtimeSummary?.requiresHostProcessing, true)
    XCTAssertFalse(SpeechRecognitionPolicy.requiresAppleSpeechPermission(
      activeASRProviderType: useCase.configuration.activeASRProviderType,
      usesOmni: useCase.configuration.isOmni
    ))

    // 4. Omni mode with no active Omni channel must never leak active.asr.
    core.handlers["listProviders"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "asr": [
          [
            "id": "apple-speech",
            "kind": "asr",
            "name": "Apple Speech",
            "providerType": "apple-speech",
            "enabled": true,
            "isLocal": true,
            "configured": true,
            "hasSecret": true,
            "configuration": [:],
          ],
        ],
        "llm": [],
        "omni": [],
        "activeAsrProvider": "apple-speech",
        "activeLlmProvider": "",
        "activeOmniProvider": "",
        "pipelineMode": "multimodal",
        "autoPolishEnabled": false,
        "canPolish": false,
        "canTranslate": false,
      ])
    }
    await useCase.refresh()
    XCTAssertTrue(useCase.configuration.isOmni)
    XCTAssertEqual(useCase.capabilities.activeProviderID, "")
    XCTAssertEqual(useCase.capabilities.activeProviderTitle, "")
    XCTAssertFalse(useCase.capabilities.isLocalProvider)
    XCTAssertFalse(SpeechRecognitionPolicy.requiresAppleSpeechPermission(
      activeASRProviderType: useCase.configuration.activeASRProviderType,
      usesOmni: useCase.configuration.isOmni
    ))

    // 5. Legacy channel missing providerType falls back to channel ID solely when protocol is absent.
    core.handlers["listProviders"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "asr": [
          [
            "id": "ios-sensevoice",
            "kind": "asr",
            "name": "Legacy SenseVoice",
            "isLocal": true,
            "configured": true,
            "hasSecret": true,
            "configuration": [:],
          ],
        ],
        "llm": [],
        "omni": [],
        "activeAsrProvider": "ios-sensevoice",
        "activeLlmProvider": "",
        "activeOmniProvider": "",
        "pipelineMode": "traditional",
        "autoPolishEnabled": false,
        "canPolish": false,
        "canTranslate": false,
      ])
    }
    await useCase.refresh()
    XCTAssertEqual(useCase.configuration.activeASRProviderType, "ios-sensevoice")
    XCTAssertEqual(useCase.configuration.activeLocalSpeechEngine, .senseVoice)
    XCTAssertTrue(useCase.capabilities.isLocalProvider)

    // 6. Direct DeveloperConfiguration decode resets stale wire capability flags.
    core.handlers["listProviders"] = { _ in
      try JSONEncoder().encode(DeveloperConfiguration(
        developerMode: false,
        preferences: .init(pipelineMode: "traditional", multimodalPipelineEnabled: false),
        polishEnabled: false,
        channels: .init(
          asr: [DeveloperChannel(id: "sv-wire", kind: .asr, providerType: "ios-sensevoice", isLocal: true, enabled: true)],
          llm: []
        ),
        active: .init(asr: "sv-wire", llm: "", omni: ""),
        providerDescriptors: [],
        omniConfigurations: [],
        credentialsStatus: .init(asrConfigured: true, llmConfigured: false, omniConfigured: false)
      ))
    }
    await useCase.refresh()
    XCTAssertEqual(useCase.capabilities.activeProviderID, "sv-wire")
    XCTAssertTrue(useCase.capabilities.isLocalProvider)
    XCTAssertFalse(useCase.capabilities.canPolish)
    XCTAssertFalse(useCase.capabilities.canTranslate)
  }

  // MARK: - ContentLibraryUseCase

  @MainActor
  func testVocabularyPublicationContinuesPersistedGenerationAfterRestart() async throws {
    let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    let mailbox = try Mailbox(url: directory.appendingPathComponent("mailbox.sqlite"))
    defer { mailbox.close(checkpoint: false) }
    try mailbox.writeVocabularySnapshot(VocabularySnapshot(generation: 42, entries: []))

    let core = MockCoreControlPort()
    core.handlers["exportKeyboardVocabularySnapshot"] = { _ in
      try JSONEncoder().encode(VocabularySnapshot(generation: 1, entries: []))
    }
    let adapter = MailboxApplicationAdapter(mailbox: mailbox, sharedMemory: nil)
    let useCase = ContentLibraryUseCase(core: core, mailbox: adapter)
    try await useCase.syncVocabularyToKeyboard()
    XCTAssertEqual(try mailbox.vocabularySnapshot()?.generation, 43)

    let restarted = ContentLibraryUseCase(core: core, mailbox: adapter)
    try await restarted.syncVocabularyToKeyboard()
    XCTAssertEqual(try mailbox.vocabularySnapshot()?.generation, 44)
  }

  @MainActor
  func testContentLibraryChannelIsolationDedupAndUndoableDeletion() async throws {
    let core = MockCoreControlPort()
    let mailbox = MockVoiceMailboxPort()

    var vocabStore: [[String: Any]] = [
      ["id": "v1", "phrase": "OpenLess", "enabled": true, "hits": 3, "createdAt": "2026-12-01T00:00:00Z"],
    ]
    var historyStore: [[String: Any]] = [
      ["id": "h1", "createdAt": "2026-12-09T10:00:00Z", "finalText": "你好世界", "rawTranscript": "你好世界"],
      ["id": "h2", "createdAt": "2026-12-09T11:00:00Z", "finalText": "第二条", "rawTranscript": "第二条"],
    ]
    var deletedHistoryIDs: [String] = []

    core.handlers["listVocabulary"] = { _ in
      try JSONSerialization.data(withJSONObject: ["items": vocabStore])
    }
    core.handlers["saveVocabulary"] = { payload in
      let phrase = payload["phrase"] as? String ?? ""
      vocabStore.append(["id": "v2", "phrase": phrase, "enabled": true, "hits": 0, "createdAt": "2026-12-09T12:00:00Z"])
      return Data("{}".utf8)
    }
    core.handlers["listHistory"] = { _ in
      try JSONSerialization.data(withJSONObject: ["items": historyStore])
    }
    core.handlers["deleteHistory"] = { payload in
      if let ids = payload["ids"] as? [String] {
        deletedHistoryIDs.append(contentsOf: ids)
        historyStore.removeAll { ids.contains($0["id"] as? String ?? "") }
      }
      return Data("{}".utf8)
    }
    core.handlers["listMarketStyles"] = { _ in
      throw CoreBridgeError(code: "transport_failed", message: "offline")
    }

    let useCase = ContentLibraryUseCase(core: core, mailbox: mailbox)
    await useCase.loadVocabulary()
    await useCase.loadHistory()
    await useCase.loadMarketStyles()

    // Error in marketState MUST NOT clear or pollute vocabularyState or historyState
    XCTAssertNotNil(useCase.marketState.error)
    XCTAssertNil(useCase.vocabularyState.error)
    XCTAssertNil(useCase.historyState.error)
    XCTAssertEqual(useCase.visibleVocabulary.count, 1)
    XCTAssertEqual(useCase.visibleHistory.count, 2)

    // Case-insensitive duplicate rejection before calling CoreHost
    do {
      try await useCase.saveVocabulary(phrase: "openless")
      XCTFail("Expected duplicateVocabulary error")
    } catch let failure as ApplicationFailure {
      XCTAssertEqual(failure, .duplicateVocabulary)
    }

    // Reject phrases beyond the current editor limit.
    do {
      try await useCase.saveVocabulary(phrase: String(repeating: "a", count: VocabularyInput.maxCharacters + 1))
      XCTFail("Expected invalidVocabulary error")
    } catch let failure as ApplicationFailure {
      XCTAssertEqual(failure, .invalidVocabulary)
    }

    // Valid word saves & publishes VocabularySnapshot to Mailbox
    try await useCase.saveVocabulary(phrase: "SenseVoice")
    XCTAssertEqual(useCase.visibleVocabulary.count, 2)
    XCTAssertEqual(mailbox.publishedVocabSnapshots.last?.words.contains("SenseVoice"), true)

    // Date filter validation rejects start > end
    let today = Date()
    let yesterday = Calendar.current.date(byAdding: .day, value: -1, to: today)!
    await useCase.loadHistory(fromDate: today, toDate: yesterday)
    XCTAssertEqual(useCase.historyState.error, ApplicationFailure.invalidDateRange.localizedDescription)

    // Undoable deferred history deletion: undo restores; flush commits to Core
    let undoToken = useCase.scheduleDeleteHistory(ids: ["h1"], delay: 60)
    XCTAssertEqual(useCase.visibleHistory.map(\.id), ["h2"])
    XCTAssertTrue(deletedHistoryIDs.isEmpty)

    useCase.undoPendingDeletion(id: undoToken)
    XCTAssertEqual(useCase.visibleHistory.count, 2)

    _ = useCase.scheduleDeleteHistory(ids: ["h2"], delay: 60)
    await useCase.flushPendingDeletionsImmediately()
    XCTAssertEqual(deletedHistoryIDs, ["h2"])
    XCTAssertEqual(useCase.visibleHistory.map(\.id), ["h1"])
  }

  @MainActor
  func testLoadHistoryFetchesAllSubsequentPagesWhenTotalExceedsPageLimit() async throws {
    let core = MockCoreControlPort()
    let mailbox = MockVoiceMailboxPort()
    let allEntries: [[String: Any]] = [
      ["id": "h3", "createdAt": "2026-12-09T12:00:00Z", "finalText": "第三条", "rawTranscript": "第三条"],
      ["id": "h2", "createdAt": "2026-12-09T11:00:00Z", "finalText": "第二条", "rawTranscript": "第二条"],
      ["id": "h1", "createdAt": "2026-12-09T10:00:00Z", "finalText": "第一条", "rawTranscript": "第一条"],
    ]
    var requestedOffsets: [Int] = []
    core.handlers["listHistory"] = { payload in
      let offset = payload["offset"] as? Int ?? 0
      let limit = payload["limit"] as? Int ?? 100
      requestedOffsets.append(offset)
      let start = min(offset, allEntries.count)
      let end = min(start + limit, allEntries.count)
      let slice = Array(allEntries[start..<end])
      return try JSONSerialization.data(withJSONObject: [
        "items": slice,
        "total": allEntries.count,
        "limit": limit,
        "offset": offset,
      ])
    }

    let useCase = ContentLibraryUseCase(core: core, mailbox: mailbox)
    await useCase.loadHistory(limit: 2)

    XCTAssertEqual(requestedOffsets, [0, 2])
    XCTAssertEqual(useCase.visibleHistory.map(\.id), ["h3", "h2", "h1"])
    XCTAssertNil(useCase.historyState.error)
  }

  // MARK: - AccountSyncUseCase

  @MainActor
  func testAccountSyncOfflineCacheDeviceFlowAndPasswordPolicy() async throws {
    let core = MockCoreControlPort()
    let cache = MockAccountIdentityCachePort()

    let cachedStatus = AccountStatus(
      schemaVersion: 2,
      authState: "signed_in",
      account: .init(githubID: 42, login: "octocat"),
      identityState: "verified_identity",
      capabilities: .init(encryptedSync: true),
      sync: .init(available: true, allowedDocuments: AccountStatus.mobileWhitelistDocuments)
    )
    cache.save(cachedStatus)

    // Simulate offline failure on startup -> cached login MUST remain visible
    core.handlers["getAuthStatus"] = { _ in
      throw CoreBridgeError(code: "transport_failed", message: "offline")
    }

    let useCase = AccountSyncUseCase(core: core, cache: cache)
    XCTAssertEqual(useCase.status?.profileLogin, "octocat")
    await useCase.load()
    XCTAssertEqual(useCase.status?.profileLogin, "octocat")
    XCTAssertTrue(useCase.isOffline)

    // Reject weak E2EE password locally before calling CoreHost
    do {
      try await useCase.enableEncryptedSync(password: "weak")
      XCTFail("Expected weak_password error")
    } catch let err as CoreBridgeError {
      XCTAssertEqual(err.code, "weak_password")
    }
    XCTAssertFalse(core.calls.contains(where: { $0.action == "enableEncryptedSync" }))

    // Device flow starts on-demand polling and cancels immediately on background/cancel
    core.handlers["startGithubDeviceFlow"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "deviceCode": "dev-code-123",
        "userCode": "ABCD-1234",
        "verificationUri": "https://github.com/login/device",
        "expiresInSecs": 900,
        "intervalSecs": 30,
      ])
    }

    try await useCase.startDeviceSignIn()
    XCTAssertEqual(useCase.flow?.userCode, "ABCD-1234")
    XCTAssertTrue(useCase.isPolling)

    useCase.handleSceneBackgrounded()
    XCTAssertFalse(useCase.isPolling)
    XCTAssertNotNil(useCase.flow)

    useCase.cancelDeviceSignIn()
    XCTAssertNil(useCase.flow)
    XCTAssertFalse(useCase.isPolling)

    // Sign out clears cached profile
    try await useCase.signOut()
    XCTAssertNil(useCase.status?.profileLogin)
    XCTAssertEqual(cache.clearCount, 1)
  }

  @MainActor
  func testAccountSyncLoadProbesExistingCloudVaultAndMergesUnlockDirectly() async throws {
    let core = MockCoreControlPort()
    let cache = MockAccountIdentityCachePort()

    var authCalls = 0
    var receivedRefreshFlags: [Bool] = []

    core.handlers["getAuthStatus"] = { _ in
      authCalls += 1
      return try JSONSerialization.data(withJSONObject: [
        "signedIn": true,
        "login": "octocat",
        "githubId": "42",
        "offlineCached": false,
      ])
    }

    core.handlers["getSyncStatus"] = { payload in
      receivedRefreshFlags.append(payload["refresh"] as? Bool ?? false)
      return try JSONSerialization.data(withJSONObject: [
        "sequence": "2",
        "enabled": false,
        "authState": "signed_in",
        "keyState": "locked",
        "syncState": "disabled",
        "vaultId": "vault-existing-1",
        "localGeneration": "0",
        "remoteRevision": "9",
        "recoveryRequired": false,
        "hasCloudSnapshot": true,
        "serviceOrigin": "https://sync.openless.app",
        "consentVersion": "encrypted-full-snapshot-v2",
        "nextStep": "unlock",
      ])
    }

    core.handlers["unlockEncryptedSync"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "sequence": "3",
        "enabled": false,
        "authState": "signed_in",
        "keyState": "unlocked",
        "syncState": "conflict",
        "vaultId": "vault-existing-1",
        "localGeneration": "0",
        "remoteRevision": "9",
        "recoveryRequired": false,
        "hasCloudSnapshot": true,
        "serviceOrigin": "https://sync.openless.app",
        "consentVersion": "encrypted-full-snapshot-v2",
      ])
    }

    let useCase = AccountSyncUseCase(core: core, cache: cache)
    await useCase.load(forceRefreshSync: true)

    XCTAssertEqual(receivedRefreshFlags, [true])
    XCTAssertEqual(useCase.status?.profileLogin, "octocat")
    XCTAssertEqual(useCase.status?.sync.isEnabled, false)
    XCTAssertEqual(useCase.status?.sync.hasExistingCloudVault, true)
    XCTAssertEqual(useCase.status?.sync.summaryState, .locked)

    // Unlock returns EncryptedSyncStatus directly: must merge immediately without refetching auth.
    try await useCase.unlockEncryptedSync(password: "ExistingPass123")
    XCTAssertEqual(authCalls, 1)
    XCTAssertEqual(useCase.status?.profileLogin, "octocat")
    XCTAssertEqual(useCase.status?.sync.summaryState, .conflict)
  }

  @MainActor
  func testAccountSyncDeviceAuthorizationProbesCloudVaultImmediately() async throws {
    let core = MockCoreControlPort()
    let cache = MockAccountIdentityCachePort()
    var receivedRefreshFlags: [Bool] = []

    core.handlers["startGithubDeviceFlow"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "deviceCode": "dev-code-probe",
        "userCode": "WXYZ-5678",
        "verificationUri": "https://github.com/login/device",
        "expiresInSecs": 900,
        "intervalSecs": 1,
      ])
    }

    core.handlers["pollGithubDeviceFlow"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "status": "authorized",
        "signedIn": true,
        "login": "octocat",
        "githubId": "42",
      ])
    }

    core.handlers["getAuthStatus"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "signedIn": true,
        "login": "octocat",
        "githubId": "42",
        "offlineCached": false,
      ])
    }

    core.handlers["getSyncStatus"] = { payload in
      receivedRefreshFlags.append(payload["refresh"] as? Bool ?? false)
      return try JSONSerialization.data(withJSONObject: [
        "sequence": "1",
        "enabled": false,
        "authState": "signed_in",
        "keyState": "locked",
        "syncState": "disabled",
        "vaultId": "vault-after-login",
        "localGeneration": "0",
        "remoteRevision": "3",
        "recoveryRequired": false,
        "hasCloudSnapshot": true,
        "serviceOrigin": "https://sync.openless.app",
        "nextStep": "unlock",
      ])
    }

    let useCase = AccountSyncUseCase(core: core, cache: cache)
    try await useCase.startDeviceSignIn()

    for _ in 0..<30 {
      if useCase.flow == nil && useCase.status?.sync.summaryState == .locked {
        break
      }
      try await Task.sleep(nanoseconds: 100_000_000)
    }

    XCTAssertNil(useCase.flow)
    XCTAssertEqual(receivedRefreshFlags, [true])
    XCTAssertEqual(useCase.status?.profileLogin, "octocat")
    XCTAssertEqual(useCase.status?.sync.summaryState, .locked)
  }

  @MainActor
  func testAccountSyncSyncNowRefreshesStatusOnConflictAndNotifiesOnSuccess() async throws {
    let core = MockCoreControlPort()
    let cache = MockAccountIdentityCachePort()
    var syncStatusState = "ready"
    var onDataChangedCount = 0

    core.handlers["getAuthStatus"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "signedIn": true,
        "login": "octocat",
        "githubId": "42",
        "offlineCached": false,
      ])
    }
    core.handlers["getSyncStatus"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "sequence": "2",
        "enabled": true,
        "authState": "signed_in",
        "keyState": "unlocked",
        "syncState": syncStatusState,
        "localGeneration": "4",
        "lastSyncedLocalGeneration": "3",
        "remoteRevision": "9",
        "recoveryRequired": false,
        "hasCloudSnapshot": true,
        "serviceOrigin": "https://apic.openless.top:9443",
      ])
    }

    let useCase = AccountSyncUseCase(core: core, cache: cache)
    useCase.onSyncDataChanged = {
      onDataChangedCount += 1
    }
    await useCase.load()
    XCTAssertEqual(useCase.status?.sync.summaryState, .unlocked)

    // 1. When syncNow returns conflict, error is mapped and status immediately refreshes to .conflict.
    core.handlers["syncNow"] = { _ in
      syncStatusState = "conflict"
      throw CoreBridgeError(code: "conflict", message: "conflict")
    }
    do {
      try await useCase.syncNow()
      XCTFail("Expected conflict error")
    } catch let error as CoreBridgeError {
      XCTAssertEqual(error.code, "conflict")
      XCTAssertEqual(useCase.error, AccountSyncErrorCatalog.message(for: "conflict"))
    }
    XCTAssertEqual(useCase.status?.sync.summaryState, .conflict)
    XCTAssertEqual(onDataChangedCount, 0)

    // 2. When syncNow succeeds, status updates and onSyncDataChanged fires.
    core.handlers["syncNow"] = { _ in
      syncStatusState = "ready"
      return try JSONSerialization.data(withJSONObject: [
        "sequence": "3",
        "enabled": true,
        "authState": "signed_in",
        "keyState": "unlocked",
        "syncState": "ready",
        "localGeneration": "4",
        "lastSyncedLocalGeneration": "4",
        "remoteRevision": "10",
        "recoveryRequired": false,
        "hasCloudSnapshot": true,
        "serviceOrigin": "https://apic.openless.top:9443",
      ])
    }
    try await useCase.syncNow()
    XCTAssertEqual(useCase.status?.sync.summaryState, .unlocked)
    XCTAssertEqual(onDataChangedCount, 1)
  }

  @MainActor
  func testResetLocalSyncUsesWrappedStatusWithoutFetchingAuth() async throws {
    let core = MockCoreControlPort()
    let cache = MockAccountIdentityCachePort()
    let resetStatus = EncryptedSyncStatus(
      sequence: "3",
      authState: "signed_in",
      account: .init(githubId: "42", login: "octocat")
    )
    core.handlers["resetLocalSyncState"] = { _ in
      let status = try JSONSerialization.jsonObject(with: JSONEncoder().encode(resetStatus))
      return try JSONSerialization.data(withJSONObject: ["reset": true, "status": status])
    }

    let useCase = AccountSyncUseCase(core: core, cache: cache)
    try await useCase.resetLocalSyncState()

    XCTAssertEqual(core.calls.map(\.action), ["resetLocalSyncState"])
    XCTAssertEqual(useCase.status?.profileLogin, "octocat")
    XCTAssertEqual(useCase.status?.sync.e2ee, resetStatus)
  }

  func testAccountStatusResolvesGitHubAvatarURLs() {
    let signedOut = AccountStatus(
      schemaVersion: 2,
      authState: "signed_out",
      account: nil,
      identityState: "unresolved",
      capabilities: nil,
      sync: .init()
    )
    XCTAssertNil(signedOut.profileAvatarURL)
    XCTAssertNil(signedOut.profileFallbackAvatarURL)

    let withID = AccountStatus(
      schemaVersion: 2,
      authState: "signed_in",
      account: .init(githubID: 583231, login: "octocat"),
      identityState: "verified_identity",
      capabilities: nil,
      sync: .init()
    )
    XCTAssertEqual(withID.profileAvatarURL?.absoluteString, "https://avatars.githubusercontent.com/u/583231?v=4&s=160")
    XCTAssertEqual(withID.profileFallbackAvatarURL?.absoluteString, "https://github.com/octocat.png?size=160")

    let loginOnlyWithE2EEID = AccountStatus(
      schemaVersion: 2,
      authState: "signed_in",
      account: .init(githubID: nil, login: "octocat"),
      identityState: "verified_login_only",
      capabilities: nil,
      sync: .init(e2ee: EncryptedSyncStatus(account: .init(githubId: "583231", login: "octocat")))
    )
    XCTAssertEqual(loginOnlyWithE2EEID.profileGitHubID, 583231)
    XCTAssertEqual(
      loginOnlyWithE2EEID.profileAvatarURL?.absoluteString,
      "https://avatars.githubusercontent.com/u/583231?v=4&s=160"
    )

    let loginOnly = AccountStatus(
      schemaVersion: 2,
      authState: "signed_in",
      account: .init(githubID: nil, login: "octocat"),
      identityState: "verified_login_only",
      capabilities: nil,
      sync: .init()
    )
    XCTAssertEqual(loginOnly.profileAvatarURL?.absoluteString, "https://github.com/octocat.png?size=160")
    XCTAssertNil(loginOnly.profileFallbackAvatarURL)
  }
}
