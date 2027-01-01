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
}
