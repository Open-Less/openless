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

  @MainActor
  func testPolishContextWindowPolicyAndProviderConfigWiring() async throws {
    // Policy validation: blank inherits (nil), 0..60 allowed, invalid rejected.
    XCTAssertEqual(try PolishContextWindowPolicy.validateInput("").get(), nil)
    XCTAssertEqual(try PolishContextWindowPolicy.validateInput("   ").get(), nil)
    XCTAssertEqual(try PolishContextWindowPolicy.validateInput("0").get(), 0)
    XCTAssertEqual(try PolishContextWindowPolicy.validateInput("05").get(), 5)
    XCTAssertEqual(try PolishContextWindowPolicy.validateInput("60").get(), 60)
    for invalid in ["-1", "+5", "61", "1.5", "abc", "999999999999999999999"] {
      XCTAssertThrowsError(try PolishContextWindowPolicy.validateInput(invalid).get(), invalid)
    }
    XCTAssertEqual(PolishContextWindowPolicy.effectiveMinutes(global: 0, channel: 15), 0)
    XCTAssertEqual(PolishContextWindowPolicy.effectiveMinutes(global: 5, channel: 15), 5)
    XCTAssertEqual(PolishContextWindowPolicy.effectiveMinutes(global: 15, channel: 5), 5)
    XCTAssertEqual(PolishContextWindowPolicy.effectiveMinutes(global: 5, channel: nil), 5)
    XCTAssertEqual(PolishContextWindowPolicy.effectiveMinutes(global: 5, channel: 0), 0)

    let core = MockCoreControlPort()
    let mailbox = MockVoiceMailboxPort()
    let speech = MockNativeSpeechPort()
    let useCase = ProviderConfigUseCase(core: core, mailbox: mailbox, speech: speech)

    var capturedCredentials: [[String: String]] = []
    core.handlers["listProviders"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "asr": [],
        "llm": [
          [
            "id": "local-lmstudio",
            "kind": "llm",
            "name": "Local LM Studio",
            "providerType": "lmstudio",
            "enabled": true,
            "isLocal": false,
            "configured": true,
            "hasSecret": false,
            "configuration": [
              "ark.endpoint": "http://localhost:1234/v1",
              "ark.model_id": "qwen2.5-3b",
              "ark.polish_context_window_minutes": "0",
            ],
          ],
          [
            "id": "legacy-openai",
            "kind": "llm",
            "name": "Legacy OpenAI",
            "providerType": "openai",
            "enabled": true,
            "isLocal": false,
            "configured": true,
            "hasSecret": true,
            "configuration": [
              "ark.endpoint": "https://api.openai.com/v1",
              "ark.model_id": "gpt-4o-mini",
            ],
          ],
        ],
        "omni": [],
        "activeAsrProvider": "",
        "activeLlmProvider": "local-lmstudio",
        "activeOmniProvider": "",
        "pipelineMode": "traditional",
        "autoPolishEnabled": true,
        "canPolish": true,
        "canTranslate": true,
        "polishContextWindowMinutes": 5,
        "llmDefaultContextWindowMinutes": [
          "custom": 0,
          "custom_responses": 0,
          "custom_messages": 0,
          "lmstudio": 0,
        ],
      ])
    }
    core.handlers["upsertChannel"] = { payload in
      capturedCredentials.append(payload["credentials"] as? [String: String] ?? [:])
      return Data(#"{"channelId":"new-llm"}"#.utf8)
    }

    await useCase.refresh()
    XCTAssertEqual(useCase.configuration.polishContextWindowMinutes, 5)
    XCTAssertEqual(useCase.configuration.defaultPolishContextWindowMinutes(for: "custom"), 0)
    XCTAssertEqual(useCase.configuration.defaultPolishContextWindowMinutes(for: "lmstudio"), 0)
    XCTAssertNil(useCase.configuration.defaultPolishContextWindowMinutes(for: "openai"))
    XCTAssertEqual(
      useCase.configuration.channels.llm.first { $0.id == "local-lmstudio" }?.polishContextWindowMinutes,
      0
    )
    XCTAssertNil(
      useCase.configuration.channels.llm.first { $0.id == "legacy-openai" }?.polishContextWindowMinutes
    )

    // Create with .unchanged omits the key so Core keeps its default (0 for custom/lmstudio).
    try await useCase.upsertChannel(
      kind: .llm,
      providerType: "custom",
      name: "Custom Default",
      endpoint: "http://localhost:1234/v1",
      model: "small-model",
      polishContextWindow: .unchanged
    )
    XCTAssertNil(capturedCredentials.last?[PolishContextWindowPolicy.account])

    // Create with explicit .inheritGlobal sends "" so host clears Core's seeded default.
    try await useCase.upsertChannel(
      kind: .llm,
      providerType: "custom",
      name: "Custom Inherit",
      endpoint: "http://localhost:1234/v1",
      model: "large-model",
      polishContextWindow: .inheritGlobal
    )
    XCTAssertEqual(capturedCredentials.last?[PolishContextWindowPolicy.account], "")

    // Edit with explicit minutes sends canonical decimal string.
    try await useCase.upsertChannel(
      id: "local-lmstudio",
      kind: .llm,
      providerType: "lmstudio",
      name: "Local LM Studio",
      endpoint: "http://localhost:1234/v1",
      model: "qwen2.5-3b",
      polishContextWindow: .minutes(15)
    )
    XCTAssertEqual(capturedCredentials.last?[PolishContextWindowPolicy.account], "15")

    // Invalid minutes or non-LLM namespace must throw before reaching Core.
    let sentBeforeInvalid = capturedCredentials.count
    do {
      try await useCase.upsertChannel(
        id: "local-lmstudio",
        kind: .llm,
        providerType: "lmstudio",
        name: "Local LM Studio",
        endpoint: "http://localhost:1234/v1",
        model: "qwen2.5-3b",
        polishContextWindow: .minutes(61)
      )
      XCTFail("Expected invalidRange error")
    } catch let error as PolishContextWindowPolicy.ValidationError {
      XCTAssertEqual(error, .invalidRange)
    }
    do {
      try await useCase.upsertChannel(
        kind: .asr,
        providerType: "openai",
        name: "ASR",
        endpoint: "https://api.openai.com/v1",
        model: "whisper-1",
        polishContextWindow: .minutes(5)
      )
      XCTFail("Expected invalidRange error for non-LLM channel")
    } catch let error as PolishContextWindowPolicy.ValidationError {
      XCTAssertEqual(error, .invalidRange)
    }
    XCTAssertEqual(capturedCredentials.count, sentBeforeInvalid)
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
        "consentVersion": "test-consent-v2",
        "currentConsentVersion": "test-consent-v2",
        "consentCurrent": true,
        "hasGithubToken": true,
        "hasCustomToken": false,
        "hasSyncIdentity": true,
        "authMode": "github",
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
        "consentVersion": "test-consent-v2",
        "currentConsentVersion": "test-consent-v2",
        "consentCurrent": true,
        "hasGithubToken": true,
        "hasCustomToken": false,
        "hasSyncIdentity": true,
        "authMode": "github",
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
        "serviceOrigin": "https://apic.openless.top:9444",
        "consentVersion": "test-consent-v2",
        "currentConsentVersion": "test-consent-v2",
        "consentCurrent": true,
        "hasGithubToken": true,
        "hasCustomToken": false,
        "hasSyncIdentity": true,
        "authMode": "github",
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
        "serviceOrigin": "https://apic.openless.top:9444",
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

  @MainActor
  func testGetSyncStatusWithoutConsentNeverCallsPrepareOrEnable() async throws {
    let core = MockCoreControlPort()
    let cache = MockAccountIdentityCachePort()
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
        "sequence": "1",
        "enabled": false,
        "authState": "signed_out",
        "keyState": "locked",
        "syncState": "disabled",
        "localGeneration": "0",
        "recoveryRequired": false,
        "serviceOrigin": "https://sync.example",
        "consentVersion": "old-v1",
        "currentConsentVersion": "server-v2",
        "consentCurrent": false,
        "hasGithubToken": true,
        "hasCustomToken": false,
        "hasSyncIdentity": true,
        "authMode": "github",
      ])
    }

    let useCase = AccountSyncUseCase(core: core, cache: cache)
    await useCase.load(forceRefreshSync: true)
    await useCase.syncIfPending()

    XCTAssertEqual(useCase.status?.sync.isConsentCurrent, false)
    XCTAssertEqual(useCase.status?.sync.hasStaleConsent, true)
    XCTAssertEqual(useCase.status?.sync.hasUsableSyncIdentity, true)
    XCTAssertEqual(
      core.calls.map(\.action),
      ["getAuthStatus", "getSyncStatus"],
      "Entering settings must stay strictly read-only without calling prepareEnableSync or mutating sync"
    )

    // Without matching consent, enableEncryptedSync must reject locally before calling CoreHost.
    do {
      try await useCase.enableEncryptedSync(
        password: "ValidPassword123",
        passwordConfirmation: "ValidPassword123"
      )
      XCTFail("Expected consent_required error")
    } catch let error as CoreBridgeError {
      XCTAssertEqual(error.code, "consent_required")
    }
    XCTAssertFalse(core.calls.contains(where: { $0.action == "enableEncryptedSync" || $0.action == "prepareEnableSync" }))
  }

  @MainActor
  func testPrepareEnableSyncUsesDisclosureVersionAndRoutesOutcomes() async throws {
    let core = MockCoreControlPort()
    let cache = MockAccountIdentityCachePort()
    var nextStep = "create"
    var recordedConsentAccepted: Bool?
    var recordedConsentVersion: String?
    var recordedEnablePayload: [String: Any]?

    core.handlers["getSyncDisclosure"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "consentVersion": "dynamic-v2",
        "whitelistedDocuments": AccountStatus.mobileWhitelistDocuments,
        "mobileWhitelistEnabled": true,
        "disclosure": [
          "zh-CN": [
            "title": "标题",
            "updatedTitle": "更新标题",
            "updatedDescription": "更新说明",
            "apiKeyNotice": "API 密钥密文上传",
            "apiProviderUse": "服务商认证",
            "intro": "说明",
            "sections": [["id": "scope", "title": "范围", "body": "含文本历史，排除录音"]],
            "draftBoundary": "草案边界",
            "checkbox": "同意更新",
            "confirm": "确认更新",
            "cancel": "暂不同意",
            "cancelHint": "取消提示",
            "firstTimeTitle": "首次标题",
            "firstTimeCheckbox": "同意首次",
            "firstTimeConfirm": "同意并继续",
            "firstTimeCancelHint": "首次取消提示",
          ],
        ],
      ])
    }

    core.handlers["prepareEnableSync"] = { payload in
      recordedConsentAccepted = payload["consentAccepted"] as? Bool
      recordedConsentVersion = payload["consentVersion"] as? String
      return try JSONSerialization.data(withJSONObject: [
        "sequence": "2",
        "enabled": false,
        "authState": "signed_in",
        "keyState": "locked",
        "syncState": "disabled",
        "localGeneration": "0",
        "remoteRevision": "5",
        "recoveryRequired": false,
        "hasCloudSnapshot": nextStep != "create",
        "serviceOrigin": "https://sync.example",
        "consentVersion": "dynamic-v2",
        "currentConsentVersion": "dynamic-v2",
        "consentCurrent": true,
        "hasGithubToken": true,
        "hasCustomToken": false,
        "hasSyncIdentity": true,
        "authMode": "github",
        "nextStep": nextStep,
      ])
    }

    core.handlers["enableEncryptedSync"] = { payload in
      recordedEnablePayload = payload
      return try JSONSerialization.data(withJSONObject: [
        "sequence": "3",
        "enabled": true,
        "authState": "signed_in",
        "keyState": "unlocked",
        "syncState": "ready",
        "localGeneration": "0",
        "lastSyncedLocalGeneration": "0",
        "remoteRevision": "6",
        "recoveryRequired": false,
        "hasCloudSnapshot": true,
        "serviceOrigin": "https://sync.example",
        "consentVersion": "dynamic-v2",
        "currentConsentVersion": "dynamic-v2",
        "consentCurrent": true,
        "hasGithubToken": true,
        "hasCustomToken": false,
        "hasSyncIdentity": true,
        "authMode": "github",
      ])
    }

    let useCase = AccountSyncUseCase(core: core, cache: cache)
    let disclosure = try await useCase.loadDisclosure()
    XCTAssertEqual(disclosure.consentVersion, "dynamic-v2")

    let createOutcome = try await useCase.prepareEnableSync(
      consentAccepted: true,
      consentVersion: disclosure.consentVersion
    )
    XCTAssertEqual(createOutcome, .create(observedRevision: "5"))
    XCTAssertEqual(recordedConsentAccepted, true)
    XCTAssertEqual(recordedConsentVersion, "dynamic-v2")

    try await useCase.enableEncryptedSync(
      password: "ValidPassword123",
      passwordConfirmation: "ValidPassword123",
      rememberKey: false,
      consentAccepted: false,
      consentVersion: disclosure.consentVersion,
      observedRevision: "5",
      expectedStep: "create"
    )
    XCTAssertEqual(recordedEnablePayload?["rememberKey"] as? Bool, false)
    XCTAssertEqual(recordedEnablePayload?["passwordConfirmation"] as? String, "ValidPassword123")
    XCTAssertEqual(recordedEnablePayload?["consentVersion"] as? String, "dynamic-v2")
    XCTAssertEqual(recordedEnablePayload?["observedRevision"] as? String, "5")
    XCTAssertEqual(recordedEnablePayload?["expectedStep"] as? String, "create")

    nextStep = "unlock"
    let unlock = try await useCase.prepareEnableSync()
    XCTAssertEqual(unlock, .unlock)

    nextStep = "restore_review"
    let review = try await useCase.prepareEnableSync()
    XCTAssertEqual(review, .restoreReview)
  }

  @MainActor
  func testCustomServerTokenAndGithubMarketplaceStayIsolated() async throws {
    let core = MockCoreControlPort()
    let cache = MockAccountIdentityCachePort()
    var savedServerPayload: [String: Any]?
    var ghSignedOut = false

    core.handlers["setSyncServerOrigin"] = { payload in
      savedServerPayload = payload
      return try JSONSerialization.data(withJSONObject: [
        "sequence": "2",
        "enabled": false,
        "authState": "signed_in",
        "keyState": "locked",
        "syncState": "disabled",
        "localGeneration": "0",
        "recoveryRequired": false,
        "serviceOrigin": "https://self.example",
        "consentVersion": NSNull(),
        "currentConsentVersion": "dynamic-v2",
        "consentCurrent": false,
        "customServerConfigured": true,
        "customServerOrigin": "https://self.example",
        "hasCustomToken": true,
        "hasGithubToken": true,
        "hasSyncIdentity": true,
        "authMode": "token",
      ])
    }
    core.handlers["signOutGithub"] = { _ in
      ghSignedOut = true
      return Data(#"{"signedIn":false,"syncPreserved":true}"#.utf8)
    }
    core.handlers["getSyncStatus"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "sequence": "3",
        "enabled": true,
        "authState": "signed_in",
        "keyState": "unlocked",
        "syncState": "pending",
        "localGeneration": "2",
        "lastSyncedLocalGeneration": "1",
        "recoveryRequired": false,
        "hasCloudSnapshot": true,
        "serviceOrigin": "https://self.example",
        "consentVersion": "dynamic-v2",
        "currentConsentVersion": "dynamic-v2",
        "consentCurrent": true,
        "customServerConfigured": true,
        "customServerOrigin": "https://self.example",
        "hasCustomToken": true,
        "hasGithubToken": !ghSignedOut,
        "hasSyncIdentity": true,
        "authMode": "token",
      ])
    }
    core.handlers["signOutCustomSync"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "sequence": "4",
        "enabled": false,
        "authState": "signed_out",
        "keyState": "locked",
        "syncState": "sign_in_required",
        "localGeneration": "2",
        "recoveryRequired": false,
        "serviceOrigin": "https://self.example",
        "consentVersion": "dynamic-v2",
        "currentConsentVersion": "dynamic-v2",
        "consentCurrent": true,
        "customServerConfigured": true,
        "customServerOrigin": "https://self.example",
        "hasCustomToken": false,
        "hasGithubToken": false,
        "hasSyncIdentity": false,
        "authMode": "token",
      ])
    }

    let useCase = AccountSyncUseCase(core: core, cache: cache)
    // Reject custom origin without token locally.
    do {
      try await useCase.setSyncServerOrigin("https://self.example", token: "")
      XCTFail("Expected invalid_argument error")
    } catch let error as CoreBridgeError {
      XCTAssertEqual(error.code, "invalid_argument")
    }

    try await useCase.setSyncServerOrigin("https://self.example", token: "tok_123", connect: true)
    XCTAssertEqual(savedServerPayload?["origin"] as? String, "https://self.example")
    XCTAssertEqual(savedServerPayload?["token"] as? String, "tok_123")
    XCTAssertEqual(useCase.status?.sync.isCustomServerConfigured, true)
    XCTAssertEqual(useCase.status?.sync.hasUsableSyncIdentity, true)

    // Signing out GitHub preserves custom server sync status.
    try await useCase.signOut()
    XCTAssertNil(useCase.status?.profileLogin)
    XCTAssertEqual(useCase.status?.sync.isCustomServerConfigured, true)
    XCTAssertEqual(useCase.status?.sync.hasUsableSyncIdentity, true)
    XCTAssertEqual(useCase.status?.sync.isConsentCurrent, true)

    // Auto-sync runs for consented, unlocked custom-server sync even without GitHub login.
    var syncNowCalls = 0
    core.handlers["syncNow"] = { _ in
      syncNowCalls += 1
      return try JSONSerialization.data(withJSONObject: [
        "sequence": "4",
        "enabled": true,
        "authState": "signed_in",
        "keyState": "unlocked",
        "syncState": "ready",
        "localGeneration": "2",
        "lastSyncedLocalGeneration": "2",
        "recoveryRequired": false,
        "hasCloudSnapshot": true,
        "serviceOrigin": "https://self.example",
        "consentVersion": "dynamic-v2",
        "currentConsentVersion": "dynamic-v2",
        "consentCurrent": true,
        "customServerConfigured": true,
        "customServerOrigin": "https://self.example",
        "hasCustomToken": true,
        "hasGithubToken": false,
        "hasSyncIdentity": true,
        "authMode": "token",
      ])
    }
    await useCase.syncIfPending()
    XCTAssertEqual(syncNowCalls, 1)

    // Signing out custom sync clears custom token flag cleanly.
    try await useCase.signOutCustomSync()
    XCTAssertEqual(useCase.status?.sync.hasUsableSyncIdentity, false)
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

  @MainActor
  func testAccountSyncLocalRecoveryWorksOfflineWithoutAuthOrAutoReplay() async throws {
    let core = MockCoreControlPort()
    let cache = MockAccountIdentityCachePort()
    core.handlers["getLocalSyncRecoveryReport"] = { _ in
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
    core.handlers["quarantineLocalSyncRecovery"] = { _ in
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
    core.handlers["inspectQuarantinedSyncRecovery"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "quarantineId": "q-1",
        "durablePhaseCommitted": false,
        "beforeDocumentCount": 10,
        "afterDocumentCount": 12,
        "localMatch": "diverged",
        "journalAvailable": true,
      ])
    }
    core.handlers["acceptQuarantinedLocalState"] = { _ in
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
    core.handlers["getSyncStatus"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "sequence": "1",
        "enabled": false,
        "authState": "signed_out",
        "keyState": "locked",
        "syncState": "disabled",
        "localGeneration": "1",
        "recoveryRequired": false,
        "serviceOrigin": "https://apic.openless.top:9444",
      ])
    }

    let useCase = AccountSyncUseCase(core: core, cache: cache)
    await useCase.refreshLocalRecoveryReport()
    XCTAssertEqual(useCase.localRecoveryReport?.kind, .pendingRestore)
    XCTAssertEqual(core.calls.map(\.action), ["getLocalSyncRecoveryReport"])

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
    XCTAssertFalse(core.calls.contains(where: { $0.action == "acceptQuarantinedLocalState" }))
    let finalReport = try await useCase.acceptQuarantinedLocalState(quarantineID: "q-1")
    XCTAssertEqual(finalReport.kind, .healthy)
    XCTAssertFalse(finalReport.syncFenced)
    XCTAssertNil(useCase.quarantinedInspection)
    XCTAssertEqual(core.calls.filter { $0.action == "acceptQuarantinedLocalState" }.count, 1)
  }

  @MainActor
  func testSaveCorrectionPreservesAndForwardsIsRegexAndSnapshotSkipsNonLiteralRules() async throws {
    final class CorrectionMailboxSpy: ContentMailboxPort {
      var snapshots: [CorrectionRuleSnapshot] = []
      func publishVocabulary(_ snapshot: VocabularySnapshot) throws {}
      func publishCorrectionRules(_ snapshot: CorrectionRuleSnapshot) throws {
        snapshots.append(snapshot)
      }
    }

    let core = MockCoreControlPort()
    let mailbox = CorrectionMailboxSpy()
    core.handlers["listCorrections"] = { _ in
      Data(
        #"""
        {"items":[
          {"id":"r1","pattern":"(\\d+)\\s*粒","replacement":"$1例","enabled":true,"isRegex":true},
          {"id":"r2","pattern":"{num}粒","replacement":"{num}例","enabled":true},
          {"id":"r3","pattern":"open less","replacement":"OpenLess","enabled":true},
          {"id":"r4","pattern":"disabled","replacement":"ignored","enabled":false,"isRegex":true}
        ]}
        """#.utf8
      )
    }
    let useCase = ContentLibraryUseCase(core: core, mailbox: mailbox)

    // Omitting isRegex keeps it absent from payload so Core preserves existing mode on edit.
    try await useCase.saveCorrection(pattern: #"(\d+)\s*粒"#, replacement: "${1}例", editingID: "r1")
    let editCall = try XCTUnwrap(core.calls.first(where: { $0.action == "saveCorrection" }))
    XCTAssertEqual(editCall.payload["id"] as? String, "r1")
    XCTAssertNil(editCall.payload["isRegex"])

    // Explicit isRegex values are forwarded cleanly.
    try await useCase.saveCorrection(pattern: #"(\d+)粒"#, replacement: "$1例", isRegex: true)
    try await useCase.saveCorrection(pattern: "open less", replacement: "OpenLess", isRegex: false)
    let saveCalls = core.calls.filter { $0.action == "saveCorrection" }
    XCTAssertEqual(saveCalls.count, 3)
    XCTAssertEqual(saveCalls[1].payload["isRegex"] as? Bool, true)
    XCTAssertEqual(saveCalls[2].payload["isRegex"] as? Bool, false)

    let snapshot = try XCTUnwrap(mailbox.snapshots.last)
    XCTAssertEqual(snapshot.rules.count, 3)
    XCTAssertEqual(snapshot.rules[0], .init(pattern: #"(\d+)\s*粒"#, replacement: "$1例", isRegex: true))
    XCTAssertEqual(snapshot.rules[1], .init(pattern: "{num}粒", replacement: "{num}例", isRegex: false))
    XCTAssertEqual(snapshot.rules[2], .init(pattern: "open less", replacement: "OpenLess", isRegex: false))
    XCTAssertEqual(
      snapshot.apply(to: #"open less (\d+)\s*粒 {num}粒"#),
      #"OpenLess (\d+)\s*粒 {num}粒"#
    )
  }

  @MainActor
  func testSaveCorrectionSurfacesLocalizedRegexBackendError() async {
    let core = MockCoreControlPort()
    let mailbox = MockVoiceMailboxPort()
    core.handlers["saveCorrection"] = { _ in
      throw CoreBridgeError.fromResponse([
        "code": "unknown_capture_group",
        "error": "ignored backend text",
        "details": [
          "kind": "correction_rule",
          "reason": "unknown_capture_group",
          "position": 0,
          "reference": "$1a",
          "hint": "${1}a",
        ],
      ])
    }
    let useCase = ContentLibraryUseCase(core: core, mailbox: mailbox)

    do {
      try await useCase.saveCorrection(pattern: #"(\d+)"#, replacement: "$1a", isRegex: true)
      XCTFail("Expected localized regex error")
    } catch {
      let description = error.localizedDescription
      XCTAssertTrue(description.contains("$1a"), "Expected bad reference in message: \(description)")
      XCTAssertTrue(description.contains("${1}a"), "Expected hint in message: \(description)")
      XCTAssertFalse(description.contains("did you mean"), "Expected localized copy: \(description)")
    }
  }

  @MainActor
  func testCorrectionLifecycleUsesSharedStateAndDecodeWithoutWipingOnFailure() async throws {
    final class CorrectionMailboxSpy: ContentMailboxPort {
      var snapshots: [CorrectionRuleSnapshot] = []
      func publishVocabulary(_ snapshot: VocabularySnapshot) throws {}
      func publishCorrectionRules(_ snapshot: CorrectionRuleSnapshot) throws {
        snapshots.append(snapshot)
      }
    }

    var currentJSON = Data(
      #"""
      {"items":[
        {"id":"r1","pattern":"(\\d+)\\s*粒","replacement":"$1例","enabled":true,"isRegex":true},
        {"id":"r2","pattern":"open less","replacement":"OpenLess","enabled":true},
        {"id":"r3","pattern":"legacy","enabled":true}
      ]}
      """#.utf8
    )
    var shouldFailList = false

    let core = MockCoreControlPort()
    let mailbox = CorrectionMailboxSpy()
    core.handlers["listCorrections"] = { _ in
      if shouldFailList {
        throw CoreBridgeError(code: "internal", message: "boom")
      }
      return currentJSON
    }
    core.handlers["saveCorrection"] = { payload in
      if let id = payload["id"] as? String, id == "r1", let enabled = payload["enabled"] as? Bool, !enabled {
        currentJSON = Data(
          #"""
          {"items":[
            {"id":"r1","pattern":"(\\d+)\\s*粒","replacement":"$1例","enabled":false,"isRegex":true},
            {"id":"r2","pattern":"open less","replacement":"OpenLess","enabled":true},
            {"id":"r3","pattern":"legacy","enabled":true}
          ]}
          """#.utf8
        )
      }
      return Data("{}".utf8)
    }
    core.handlers["deleteCorrection"] = { _ in
      currentJSON = Data(
        #"""
        {"items":[
          {"id":"r1","pattern":"(\\d+)\\s*粒","replacement":"$1例","enabled":false,"isRegex":true},
          {"id":"r3","pattern":"legacy","enabled":true}
        ]}
        """#.utf8
      )
      return Data("{\"deleted\":1}".utf8)
    }

    let useCase = ContentLibraryUseCase(core: core, mailbox: mailbox)
    await useCase.loadCorrections()
    XCTAssertNil(useCase.correctionsState.error)
    XCTAssertFalse(useCase.correctionsState.isLoading)
    XCTAssertEqual(useCase.correctionsState.value?.map(\.id), ["r1", "r2", "r3"])
    XCTAssertEqual(useCase.correctionsState.value?[2].replacement, "")
    XCTAssertEqual(useCase.correctionsState.value?[2].isRegex, false)
    XCTAssertEqual(mailbox.snapshots.last?.rules.count, 3)

    // Toggle disabled omitting isRegex so Core preserves authoritative regex mode.
    try await useCase.saveCorrection(
      pattern: #"(\d+)\s*粒"#,
      replacement: "$1例",
      editingID: "r1",
      enabled: false,
      isRegex: nil
    )
    let toggleCall = try XCTUnwrap(core.calls.first(where: { $0.action == "saveCorrection" }))
    XCTAssertEqual(toggleCall.payload["id"] as? String, "r1")
    XCTAssertEqual(toggleCall.payload["enabled"] as? Bool, false)
    XCTAssertNil(toggleCall.payload["isRegex"])
    XCTAssertEqual(useCase.correctionsState.value?.first?.enabled, false)
    XCTAssertEqual(mailbox.snapshots.last?.rules.count, 2)

    // Empty replacement is forwarded verbatim (never blocked client-side).
    try await useCase.saveCorrection(pattern: "um", replacement: "", isRegex: false)
    let emptyReplacementCall = try XCTUnwrap(core.calls.filter { $0.action == "saveCorrection" }.last)
    XCTAssertEqual(emptyReplacementCall.payload["replacement"] as? String, "")
    XCTAssertEqual(emptyReplacementCall.payload["isRegex"] as? Bool, false)

    // Single-item delete refreshes both correctionsState and mailbox snapshot.
    try await useCase.deleteCorrections(ids: ["r2"])
    let deleteCall = try XCTUnwrap(core.calls.first(where: { $0.action == "deleteCorrection" }))
    XCTAssertEqual(deleteCall.payload["ids"] as? [String], ["r2"])
    XCTAssertEqual(useCase.correctionsState.value?.map(\.id), ["r1", "r3"])
    XCTAssertEqual(mailbox.snapshots.last?.rules, [.init(pattern: "legacy", replacement: "", isRegex: false)])

    // Transport or decode failure keeps prior list and does not publish an empty mailbox snapshot.
    let snapshotCountBeforeFailure = mailbox.snapshots.count
    shouldFailList = true
    await useCase.loadCorrections()
    XCTAssertEqual(useCase.correctionsState.value?.map(\.id), ["r1", "r3"])
    XCTAssertNotNil(useCase.correctionsState.error)
    XCTAssertEqual(mailbox.snapshots.count, snapshotCountBeforeFailure)

    shouldFailList = false
    currentJSON = Data("{\"items\":[{\"pattern\":\"missing-id\"}]}".utf8)
    await useCase.loadCorrections()
    XCTAssertEqual(useCase.correctionsState.value?.map(\.id), ["r1", "r3"])
    XCTAssertNotNil(useCase.correctionsState.error)
    XCTAssertEqual(mailbox.snapshots.count, snapshotCountBeforeFailure)
  }

  @MainActor
  func testExternalSyncLifecycleGuardsConcurrencyAndNoGithubDependency() async throws {
    let core = MockCoreControlPort()
    let cache = MockAccountIdentityCachePort()
    let useCase = AccountSyncUseCase(core: core, cache: cache)

    var statusPayload: [String: Any] = [
      "provider": NSNull(),
      "enabled": false,
      "busy": false,
      "locked": false,
      "remembered": false,
      "lastSuccess": NSNull(),
      "error": NSNull(),
      "review": NSNull(),
      "revision": NSNull(),
    ]
    var syncNowCalls = 0
    var syncGate: CheckedContinuation<Void, Never>?
    var syncStarted: CheckedContinuation<Void, Never>?
    var receivedReviewToken: String?
    var receivedChoice: String?
    var dataChangedCount = 0

    useCase.onSyncDataChanged = {
      dataChangedCount += 1
    }

    core.handlers["cloudSyncExternalStatus"] = { _ in
      try JSONSerialization.data(withJSONObject: statusPayload)
    }
    core.handlers["cloudSyncExternalConfigure"] = { payload in
      XCTAssertEqual(payload["consent"] as? Bool, true)
      XCTAssertEqual(payload["remember"] as? Bool, false)
      XCTAssertEqual(payload["password"] as? String, "StrongPass123")
      XCTAssertEqual(payload["passwordConfirmation"] as? String, "StrongPass123")
      let cfg = try XCTUnwrap(payload["config"] as? [String: Any])
      XCTAssertEqual(cfg["provider"] as? String, "web_dav")
      XCTAssertEqual(cfg["session_token"] as? String, "")
      statusPayload = [
        "provider": "web_dav",
        "enabled": true,
        "busy": false,
        "locked": false,
        "remembered": false,
        "lastSuccess": NSNull(),
        "error": NSNull(),
        "review": "opaque-review-token-42",
        "revision": "etag-v2",
      ]
      return try JSONSerialization.data(withJSONObject: statusPayload)
    }
    core.handlers["cloudSyncExternalResolve"] = { payload in
      receivedReviewToken = payload["review"] as? String
      receivedChoice = payload["choice"] as? String
      statusPayload["review"] = NSNull()
      statusPayload["lastSuccess"] = "2026-12-27T00:10:00Z"
      return try JSONSerialization.data(withJSONObject: statusPayload)
    }
    core.handlers["cloudSyncExternalSyncNow"] = { _ in
      syncNowCalls += 1
      if let started = syncStarted {
        syncStarted = nil
        started.resume()
      }
      await withCheckedContinuation { cont in
        syncGate = cont
      }
      return try JSONSerialization.data(withJSONObject: statusPayload)
    }
    core.handlers["cloudSyncExternalSetEnabled"] = { payload in
      statusPayload["enabled"] = payload["enabled"] as? Bool ?? false
      return try JSONSerialization.data(withJSONObject: statusPayload)
    }
    core.handlers["cloudSyncExternalDisconnect"] = { _ in
      statusPayload = [
        "provider": NSNull(),
        "enabled": false,
        "busy": false,
        "locked": false,
        "remembered": false,
        "lastSuccess": NSNull(),
        "error": NSNull(),
        "review": NSNull(),
        "revision": NSNull(),
      ]
      return try JSONSerialization.data(withJSONObject: statusPayload)
    }

    let config = ExternalSyncConfig(
      provider: .webDav,
      endpoint: "https://dav.example.com/openless/vault.enc",
      username: "alice",
      secret: "app-password-secret"
    )

    // Guard 1: explicit consent required.
    do {
      _ = try await useCase.configureExternalSync(
        config: config,
        password: "StrongPass123",
        passwordConfirmation: "StrongPass123",
        remember: false,
        consent: false
      )
      XCTFail("Expected consent_required")
    } catch let error as CoreBridgeError {
      XCTAssertEqual(error.code, "consent_required")
    }

    // Guard 2: matching independent password confirmation required.
    do {
      _ = try await useCase.configureExternalSync(
        config: config,
        password: "StrongPass123",
        passwordConfirmation: "OtherPass123",
        remember: false,
        consent: true
      )
      XCTFail("Expected password_confirmation_mismatch")
    } catch let error as CoreBridgeError {
      XCTAssertEqual(error.code, "password_confirmation_mismatch")
    }

    // Configure succeeds while completely signed out of GitHub and never caches secrets.
    let configured = try await useCase.configureExternalSync(
      config: config,
      password: "StrongPass123",
      passwordConfirmation: "StrongPass123",
      remember: false,
      consent: true
    )
    XCTAssertEqual(configured.provider, .webDav)
    XCTAssertTrue(configured.needsReview)
    XCTAssertNil(cache.cached)
    XCTAssertFalse(core.calls.contains(where: { $0.action == "startGithubDeviceFlow" || $0.action == "getAuthStatus" }))
    XCTAssertEqual(dataChangedCount, 0)

    // Syncing is blocked while conflict review is pending.
    do {
      _ = try await useCase.syncExternalNow()
      XCTFail("Expected restore_review_required")
    } catch let error as CoreBridgeError {
      XCTAssertEqual(error.code, "restore_review_required")
    }

    // Official sync cannot be enabled while an external target is configured.
    do {
      try await useCase.setSyncEnabled(true)
      XCTFail("Expected external_sync_configured")
    } catch let error as CoreBridgeError {
      XCTAssertEqual(error.code, "external_sync_configured")
    }

    // Conflict resolution sends the opaque review token verbatim.
    let resolved = try await useCase.resolveExternalConflict(review: "opaque-review-token-42", choice: .remote)
    XCTAssertFalse(resolved.needsReview)
    XCTAssertEqual(receivedReviewToken, "opaque-review-token-42")
    XCTAssertEqual(receivedChoice, "remote")
    XCTAssertEqual(dataChangedCount, 1)

    // Foreground event refresh stays strictly read-only (no duplicate uploads).
    useCase.handleCoreSyncStateChanged()
    try await Task.sleep(for: .milliseconds(50))
    XCTAssertEqual(syncNowCalls, 0)

    // Concurrent syncNow calls coalesce/reject duplicates.
    let startedTask = Task { @MainActor in
      await withCheckedContinuation { cont in
        syncStarted = cont
      }
    }
    let firstSync = Task { @MainActor in
      try await useCase.syncExternalNow()
    }
    await startedTask.value
    do {
      _ = try await useCase.syncExternalNow()
      XCTFail("Expected busy on overlapping syncExternalNow")
    } catch ApplicationFailure.busy {
      // expected
    }
    syncGate?.resume()
    syncGate = nil
    _ = try await firstSync.value
    XCTAssertEqual(syncNowCalls, 1)

    // Pause and disconnect clear binding without touching GitHub cache.
    let paused = try await useCase.setExternalSyncEnabled(false)
    XCTAssertFalse(paused.enabled)
    let disconnected = try await useCase.disconnectExternalSync()
    XCTAssertFalse(disconnected.isConfigured)
    XCTAssertNil(cache.cached)
  }

  func testExternalSyncPerItemConflictResolutionPayloadAndStaleGuards() async throws {
    let core = MockCoreControlPort()
    let cache = MockAccountIdentityCachePort()
    let useCase = AccountSyncUseCase(core: core, cache: cache)

    let conflictsPayload: [[String: Any]] = [
      [
        "id": "opaque-item-1",
        "kind": "dictionary",
        "reason": "both_modified",
        "sensitive": false,
        "localMs": 1_709_164_800_000,
        "remoteMs": 1_709_251_200_000,
      ],
      [
        "id": "opaque-item-2",
        "kind": "provider_credentials",
        "reason": "delete_modify",
        "sensitive": true,
        "localMs": NSNull(),
        "remoteMs": NSNull(),
      ],
    ]
    var statusPayload: [String: Any] = [
      "provider": "s3",
      "enabled": true,
      "busy": false,
      "locked": false,
      "remembered": false,
      "lastSuccess": NSNull(),
      "error": NSNull(),
      "review": "review-items-token",
      "revision": "etag-9",
      "conflicts": conflictsPayload,
    ]
    var capturedResolvePayload: [String: Any]?
    var resolveCount = 0

    core.handlers["cloudSyncExternalStatus"] = { _ in
      try JSONSerialization.data(withJSONObject: statusPayload)
    }
    core.handlers["cloudSyncExternalResolve"] = { payload in
      resolveCount += 1
      capturedResolvePayload = payload
      statusPayload["review"] = NSNull()
      statusPayload["conflicts"] = []
      statusPayload["lastSuccess"] = "2026-12-27T01:00:00Z"
      return try JSONSerialization.data(withJSONObject: statusPayload)
    }

    await useCase.loadExternalStatus()
    XCTAssertEqual(useCase.externalStatus?.conflicts.count, 2)

    // Legacy single-choice API is rejected when per-item conflicts exist.
    do {
      _ = try await useCase.resolveExternalConflict(review: "review-items-token", choice: .local)
      XCTFail("Expected stale_review when calling single-choice resolve with item conflicts")
    } catch let error as CoreBridgeError {
      XCTAssertEqual(error.code, "stale_review")
    }

    // Incomplete selection is rejected before sending over the bridge.
    do {
      _ = try await useCase.resolveExternalConflictItems(
        review: "review-items-token",
        choices: ["opaque-item-1": .local]
      )
      XCTFail("Expected sync_conflict_choice_required")
    } catch let error as CoreBridgeError {
      XCTAssertEqual(error.code, "sync_conflict_choice_required")
    }

    // Stale review token is rejected before sending over the bridge.
    do {
      _ = try await useCase.resolveExternalConflictItems(
        review: "review-stale-token",
        choices: ["opaque-item-1": .local, "opaque-item-2": .remote]
      )
      XCTFail("Expected stale_review")
    } catch let error as CoreBridgeError {
      XCTAssertEqual(error.code, "stale_review")
    }
    XCTAssertEqual(resolveCount, 0)

    // Mixed per-item resolution sends { review, choices } with NO `choice` key.
    let resolved = try await useCase.resolveExternalConflictItems(
      review: "review-items-token",
      choices: ["opaque-item-1": .local, "opaque-item-2": .remote]
    )
    XCTAssertFalse(resolved.needsReview)
    XCTAssertEqual(resolved.conflicts, [])
    XCTAssertEqual(resolveCount, 1)
    let payload = try XCTUnwrap(capturedResolvePayload)
    XCTAssertEqual(payload["review"] as? String, "review-items-token")
    XCTAssertNil(payload["choice"])
    let choices = try XCTUnwrap(payload["choices"] as? [String: String])
    XCTAssertEqual(choices, ["opaque-item-1": "local", "opaque-item-2": "remote"])
  }

  func testExternalSyncPauseWhileBusyRejectsDuplicatesPreservesOutcomeAndUpdatesCredentials() async throws {
    let core = MockCoreControlPort()
    let cache = MockAccountIdentityCachePort()
    let useCase = AccountSyncUseCase(core: core, cache: cache)

    var statusPayload: [String: Any] = [
      "provider": "web_dav",
      "enabled": true,
      "busy": false,
      "locked": false,
      "remembered": false,
      "lastSuccess": NSNull(),
      "error": NSNull(),
      "review": NSNull(),
      "revision": "etag-1",
      "conflicts": [],
    ]
    var pauseCalls = 0
    var syncStarted: CheckedContinuation<Void, Never>?
    var syncGate: CheckedContinuation<Void, Never>?
    var syncShouldFail = false
    var pauseStarted: CheckedContinuation<Void, Never>?
    var pauseGate: CheckedContinuation<Void, Never>?
    var unlockStarted: CheckedContinuation<Void, Never>?
    var unlockGate: CheckedContinuation<Void, Never>?
    var disconnectStarted: CheckedContinuation<Void, Never>?
    var disconnectGate: CheckedContinuation<Void, Never>?
    var configureCalls = 0
    var dataChangedCalls = 0

    useCase.onSyncDataChanged = {
      dataChangedCalls += 1
    }

    core.handlers["cloudSyncExternalStatus"] = { _ in
      try JSONSerialization.data(withJSONObject: statusPayload)
    }
    core.handlers["cloudSyncExternalSyncNow"] = { _ in
      if let started = syncStarted {
        syncStarted = nil
        started.resume()
      }
      await withCheckedContinuation { cont in
        syncGate = cont
      }
      if syncShouldFail {
        throw CoreBridgeError(code: "transport_failed", message: "network down")
      }
      statusPayload["lastSuccess"] = "2026-12-27T02:00:00Z"
      return try JSONSerialization.data(withJSONObject: statusPayload)
    }
    core.handlers["cloudSyncExternalSetEnabled"] = { payload in
      let enabled = payload["enabled"] as? Bool ?? false
      if !enabled {
        pauseCalls += 1
        if let started = pauseStarted {
          pauseStarted = nil
          started.resume()
        }
        await withCheckedContinuation { cont in
          pauseGate = cont
        }
        statusPayload["enabled"] = false
        statusPayload["locked"] = true
        statusPayload["review"] = NSNull()
        statusPayload["conflicts"] = []
      } else {
        statusPayload["enabled"] = true
      }
      return try JSONSerialization.data(withJSONObject: statusPayload)
    }
    core.handlers["cloudSyncExternalUnlock"] = { _ in
      if let started = unlockStarted {
        unlockStarted = nil
        started.resume()
      }
      await withCheckedContinuation { cont in
        unlockGate = cont
      }
      // Return a deliberately stale enabled+unlocked snapshot.
      return try JSONSerialization.data(withJSONObject: [
        "provider": "web_dav",
        "enabled": true,
        "busy": false,
        "locked": false,
        "remembered": false,
        "lastSuccess": NSNull(),
        "error": NSNull(),
        "review": NSNull(),
        "revision": "etag-1",
        "conflicts": [],
      ])
    }
    core.handlers["cloudSyncExternalDisconnect"] = { _ in
      if let started = disconnectStarted {
        disconnectStarted = nil
        started.resume()
      }
      await withCheckedContinuation { cont in
        disconnectGate = cont
      }
      statusPayload["provider"] = NSNull()
      statusPayload["enabled"] = false
      statusPayload["locked"] = true
      return try JSONSerialization.data(withJSONObject: statusPayload)
    }
    core.handlers["cloudSyncExternalConfigure"] = { payload in
      XCTAssertEqual(payload["updateCredentials"] as? Bool, true)
      configureCalls += 1
      XCTAssertEqual(payload["consent"] as? Bool, true)
      statusPayload["enabled"] = false
      statusPayload["locked"] = true
      return try JSONSerialization.data(withJSONObject: statusPayload)
    }

    await useCase.loadExternalStatus()
    XCTAssertEqual(useCase.externalStatus?.enabled, true)

    // Scenario 1: Manual SyncNow in flight -> Pause queues without cancelling SyncNow,
    // duplicate pause is rejected, SyncNow success is preserved, then Pause commits.
    let waitSync1 = Task { @MainActor in
      await withCheckedContinuation { cont in syncStarted = cont }
    }
    let syncTask1 = Task { @MainActor in try await useCase.syncExternalNow() }
    await waitSync1.value

    let waitPause1 = Task { @MainActor in
      await withCheckedContinuation { cont in pauseStarted = cont }
    }
    let pauseTask1 = Task { @MainActor in try await useCase.setExternalSyncEnabled(false) }
    await waitPause1.value
    XCTAssertTrue(useCase.externalPausePending)
    XCTAssertEqual(pauseCalls, 1)

    do {
      _ = try await useCase.setExternalSyncEnabled(false)
      XCTFail("Expected busy on duplicate pause request")
    } catch ApplicationFailure.busy {
      // expected
    }
    XCTAssertEqual(pauseCalls, 1)

    syncGate?.resume()
    syncGate = nil
    let syncResult1 = try await syncTask1.value
    XCTAssertEqual(syncResult1.lastSuccess, "2026-12-27T02:00:00Z")
    XCTAssertTrue(useCase.externalPausePending)

    pauseGate?.resume()
    pauseGate = nil
    let paused1 = try await pauseTask1.value
    XCTAssertFalse(paused1.enabled)
    XCTAssertTrue(paused1.locked)
    XCTAssertFalse(useCase.externalPausePending)
    XCTAssertEqual(useCase.externalStatus?.enabled, false)

    // Scenario 2: SyncNow failure while pause is pending is NOT swallowed by pause success.
    statusPayload["enabled"] = true
    statusPayload["locked"] = false
    await useCase.loadExternalStatus()
    syncShouldFail = true
    let waitSync2 = Task { @MainActor in
      await withCheckedContinuation { cont in syncStarted = cont }
    }
    let syncTask2 = Task { @MainActor in try await useCase.syncExternalNow() }
    await waitSync2.value

    let waitPause2 = Task { @MainActor in
      await withCheckedContinuation { cont in pauseStarted = cont }
    }
    let pauseTask2 = Task { @MainActor in try await useCase.setExternalSyncEnabled(false) }
    await waitPause2.value

    syncGate?.resume()
    syncGate = nil
    do {
      _ = try await syncTask2.value
      XCTFail("Expected transport_failed from SyncNow")
    } catch let error as CoreBridgeError {
      XCTAssertEqual(error.code, "transport_failed")
    }
    pauseGate?.resume()
    pauseGate = nil
    _ = try await pauseTask2.value
    XCTAssertEqual(useCase.externalStatus?.enabled, false)
    XCTAssertEqual(useCase.externalError, AccountSyncErrorCatalog.message(for: "transport_failed"))

    // Scenario 3: Ordering B — pause commits BEFORE slow unlock returns stale enabled status.
    statusPayload["enabled"] = true
    statusPayload["locked"] = true
    await useCase.loadExternalStatus()
    let waitUnlock = Task { @MainActor in
      await withCheckedContinuation { cont in unlockStarted = cont }
    }
    let unlockTask = Task { @MainActor in
      try await useCase.unlockExternalSync(password: "StrongPass123", remember: false)
    }
    await waitUnlock.value

    let waitPause3 = Task { @MainActor in
      await withCheckedContinuation { cont in pauseStarted = cont }
    }
    let pauseTask3 = Task { @MainActor in try await useCase.setExternalSyncEnabled(false) }
    await waitPause3.value

    pauseGate?.resume()
    pauseGate = nil
    let paused3 = try await pauseTask3.value
    XCTAssertFalse(paused3.enabled)
    XCTAssertTrue(paused3.locked)

    unlockGate?.resume()
    unlockGate = nil
    let staleUnlockResult = try await unlockTask.value
    XCTAssertFalse(staleUnlockResult.locked)
    // Committed paused state must NOT be overwritten by stale unlock status.
    XCTAssertEqual(useCase.externalStatus?.enabled, false)
    XCTAssertEqual(useCase.externalStatus?.locked, true)

    // Scenario 4: Core auto-sync busy flag alone does not block explicit pause.
    statusPayload["enabled"] = true
    statusPayload["busy"] = true
    statusPayload["locked"] = false
    await useCase.loadExternalStatus()
    let waitPause4 = Task { @MainActor in
      await withCheckedContinuation { cont in pauseStarted = cont }
    }
    let pauseTask4 = Task { @MainActor in try await useCase.setExternalSyncEnabled(false) }
    await waitPause4.value
    statusPayload["busy"] = false
    pauseGate?.resume()
    pauseGate = nil
    let paused4 = try await pauseTask4.value
    XCTAssertFalse(paused4.enabled)

    // Scenario 5: Credential update on paused target reuses configure and validates provider/consent.
    let wrongProviderConfig = ExternalSyncConfig(
      provider: .s3,
      endpoint: "https://bucket.s3.example.com/vault.enc",
      username: "AKIA_TEST",
      secret: "secret-key"
    )
    do {
      _ = try await useCase.configureExternalSync(
        config: wrongProviderConfig,
        password: "StrongPass123",
        passwordConfirmation: "StrongPass123",
        remember: false,
        consent: true,
        updatingCredentials: true
      )
      XCTFail("Expected external_target_mismatch on provider mismatch")
    } catch let error as CoreBridgeError {
      XCTAssertEqual(error.code, "external_target_mismatch")
    }
    XCTAssertEqual(configureCalls, 0)

    let sameProviderConfig = ExternalSyncConfig(
      provider: .webDav,
      endpoint: "https://dav.example.com/openless/vault.enc",
      username: "alice",
      secret: "rotated-app-password"
    )
    let dataChangesBeforeUpdate = dataChangedCalls
    let updated = try await useCase.configureExternalSync(
      config: sameProviderConfig,
      password: "StrongPass123",
      passwordConfirmation: "StrongPass123",
      remember: false,
      consent: true,
      updatingCredentials: true
    )
    XCTAssertEqual(configureCalls, 1)
    XCTAssertFalse(updated.enabled)
    XCTAssertEqual(dataChangedCalls, dataChangesBeforeUpdate)

    // Scenario 6: Disconnect in flight blocks pause (mutual exclusion).
    statusPayload["enabled"] = true
    statusPayload["locked"] = false
    await useCase.loadExternalStatus()
    let waitDisc = Task { @MainActor in
      await withCheckedContinuation { cont in disconnectStarted = cont }
    }
    let discTask = Task { @MainActor in try await useCase.disconnectExternalSync() }
    await waitDisc.value
    do {
      _ = try await useCase.setExternalSyncEnabled(false)
      XCTFail("Expected busy when disconnecting")
    } catch ApplicationFailure.busy {
      // expected
    }
    disconnectGate?.resume()
    disconnectGate = nil
    let disconnected = try await discTask.value
    XCTAssertFalse(disconnected.isConfigured)
  }
}
