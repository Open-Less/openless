import Foundation
import LocalSpeech
import OpenLessShared
import XCTest
import os
@testable import OpenLess

/// Simulator tests for speech availability, live CoreHost, and keyboard voice routing.
nonisolated final class EndToEndVoiceAndSenseVoiceTests: XCTestCase {

  // Opt in via the scheme's Test action environment. The CoreML fixture can be prepared
  // with ios/scripts/bootstrap-local-speech.sh --with-test-model.
  @MainActor
  private static func makeSenseVoiceFixtureService() async throws -> NativeSpeechService {
    guard let path = ProcessInfo.processInfo.environment["OPENLESS_TEST_SENSEVOICE_MODEL_DIR"], !path.isEmpty else {
      throw XCTSkip("Set OPENLESS_TEST_SENSEVOICE_MODEL_DIR to run real SenseVoice transcription tests")
    }
    let directory = URL(fileURLWithPath: path, isDirectory: true)
    let speech = NativeSpeechService(
      bundleModelDirectory: directory,
      downloadedModelDirectory: nil,
      permissions: MockPermissionPort(speechRecognition: .notRequired)
    )
    let availability = await speech.engineAvailability(for: .senseVoice, locale: "auto")
    return try XCTUnwrap(
      availability == .ready ? speech : nil,
      "SenseVoice model fixture is unavailable at \(directory.path): \(availability)"
    )
  }

  private static func loadSenseVoiceFixturePCM16() throws -> Data {
    let testBundle = Bundle(for: EndToEndVoiceAndSenseVoiceTests.self)
    let wavURL = try XCTUnwrap(
      testBundle.url(forResource: "sensevoice-zh", withExtension: "wav", subdirectory: "Fixtures")
        ?? testBundle.url(forResource: "sensevoice-zh", withExtension: "wav"),
      "Fixture sensevoice-zh.wav must be bundled in the test target"
    )
    let wav = try Data(contentsOf: wavURL)
    let dataRange = try XCTUnwrap(wav.range(of: Data("data".utf8)), "WAV fixture must contain a data chunk")
    let pcmOffset = dataRange.upperBound + 4
    return try XCTUnwrap(
      pcmOffset < wav.count ? wav.subdata(in: pcmOffset..<wav.count) : nil,
      "WAV fixture must contain PCM data"
    )
  }

  private static func makeTempDir(_ label: String) throws -> URL {
    let dir = FileManager.default.temporaryDirectory
      .appendingPathComponent("openless-e2e-\(label)-\(UUID().uuidString)", isDirectory: true)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    return dir
  }

  // MARK: - 1. Real SenseVoice-Small On-Device Transcription

  @MainActor
  func testSenseVoiceRealAudioTranscriptionAndMemoryRelease() async throws {
    let speech = try await Self.makeSenseVoiceFixtureService()
    let pcm = try Self.loadSenseVoiceFixturePCM16()

    let sessionID = UUID().uuidString.lowercased()
    let startedAt = CFAbsoluteTimeGetCurrent()
    try await speech.startSession(id: sessionID, provider: "ios-sensevoice", locale: "auto", onPartial: { _ in })
    _ = speech.consumeFromCore(pcm, id: sessionID)
    let transcript = try await speech.finishSession(id: sessionID)
    let elapsed = CFAbsoluteTimeGetCurrent() - startedAt

    XCTAssertFalse(
      transcript.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
      "SenseVoice must transcribe non-empty Chinese text from sensevoice-zh.wav"
    )
    let containsChinese = transcript.unicodeScalars.contains { (0x4E00...0x9FFF).contains($0.value) }
    XCTAssertTrue(containsChinese, "Expected Chinese transcript from sensevoice-zh.wav, got: '\(transcript)'")
    XCTAssertLessThan(elapsed, 10.0, "SenseVoice transcription took too long: \(elapsed)s")
    print("[E2E SenseVoice] transcript='\(transcript)' elapsed=\(String(format: "%.3f", elapsed))s")

    await speech.handleMemoryWarning()
  }

  // MARK: - 2. Apple SpeechAnalyzer (iOS 26+ ANE) Dynamic Locale & Dual Engine Availability

  @MainActor
  func testAppleSpeechDynamicLocaleResolutionAndDualAvailability() async throws {
    let zh = SpeechLocaleResolver.candidateLocales(preferred: "zh-Hans").first
    let zhTW = SpeechLocaleResolver.candidateLocales(preferred: "zh-Hant").first
    let en = SpeechLocaleResolver.candidateLocales(preferred: "en-US").first
    let ja = SpeechLocaleResolver.candidateLocales(preferred: "ja").first
    let ko = SpeechLocaleResolver.candidateLocales(preferred: "ko").first

    XCTAssertTrue(zh?.identifier.lowercased().hasPrefix("zh") == true)
    XCTAssertTrue(zhTW?.identifier.lowercased().hasPrefix("zh") == true)
    XCTAssertTrue(en?.identifier.lowercased().hasPrefix("en") == true)
    XCTAssertTrue(ja?.identifier.lowercased().hasPrefix("ja") == true)
    XCTAssertTrue(ko?.identifier.lowercased().hasPrefix("ko") == true)

    let modelDirectory = try Self.makeTempDir("sensevoice-uninstalled")
    defer { try? FileManager.default.removeItem(at: modelDirectory) }
    let speech = NativeSpeechService(
      downloadedModelDirectory: modelDirectory,
      permissions: MockPermissionPort(speechRecognition: .required(.notDetermined))
    )
    let svStatus = await speech.engineAvailability(for: .senseVoice, locale: "auto")
    XCTAssertEqual(svStatus, .modelMissing)
    let installStatus = await speech.senseVoiceInstallStatus()
    XCTAssertEqual(
      installStatus,
      .notInstalled(expectedBytes: SenseVoiceModelFormat.preferredForCurrentDevice.totalExpectedBytes)
    )
    do {
      try await speech.prepareEngine(.senseVoice, locale: "auto", allowDownload: false)
      XCTFail("Preparing an uninstalled SenseVoice model requires explicit download permission")
    } catch let error as LocalSpeechError {
      XCTAssertEqual(error, .modelMissing)
    }

    let appleStatus = await speech.engineAvailability(for: .appleSpeechAnalyzer, locale: "zh-Hans")
    switch appleStatus {
    case .ready, .needsPermission, .needsAssetDownload, .downloading, .unsupported:
      break
    case .modelMissing:
      XCTFail("Apple Speech should not report .modelMissing")
    }
  }

  func testSenseVoiceModelManagerRejectsNonEmptyPartialInstall() async throws {
    let modelDirectory = try Self.makeTempDir("sensevoice-partial")
    defer { try? FileManager.default.removeItem(at: modelDirectory) }
    let format = SenseVoiceModelFormat.onnxINT8
    let manager = SenseVoiceModelManager(installDirectory: modelDirectory, format: format)
    for file in format.files {
      try Data([0]).write(to: modelDirectory.appendingPathComponent(file.relativePath))
    }

    let isInstalled = await manager.isInstalled
    let validates = await manager.validateInstalledModel()
    XCTAssertFalse(isInstalled)
    XCTAssertFalse(validates)
  }

  // MARK: - 3. Live Rust CoreHost (`libOpenLessCore.a`) + SenseVoice + Post-Processing + History

  @MainActor
  func testLiveCoreHostSenseVoicePostProcessingAndProviderPersistence() async throws {
    let speech = try await Self.makeSenseVoiceFixtureService()
    let pcm = try Self.loadSenseVoiceFixturePCM16()
    let tempDir = try Self.makeTempDir("corehost")
    defer { try? FileManager.default.removeItem(at: tempDir) }

    let dataDir = tempDir.appendingPathComponent("data", isDirectory: true)
    let cacheDir = tempDir.appendingPathComponent("cache", isDirectory: true)
    try FileManager.default.createDirectory(at: dataDir, withIntermediateDirectories: true)
    try FileManager.default.createDirectory(at: cacheDir, withIntermediateDirectories: true)

    let bridge = try CoreBridge(dataDirectory: dataDir, cacheDirectory: cacheDir, developerMode: false)
    defer {
      bridge.close()
      Task { @MainActor in await speech.handleMemoryWarning() }
    }

    bridge.setPCMSink { session, chunk in
      let disposition = speech.consumeFromCore(chunk, id: session)
      if disposition == .forwardToMain {
        Task { @MainActor in
          try? speech.feedPCM(sessionID: session, data: chunk)
        }
      }
    }

    bridge.onEvent = { event in
      guard let obj = try? JSONSerialization.jsonObject(with: event.payloadData) as? [String: Any] else {
        return
      }
      let requestID = obj["requestId"] as? String ?? ""
      let session = obj["session"] as? String ?? ""
      switch event.name {
      case "nativeTranscribeStart":
        let provider = obj["provider"] as? String ?? "ios-sensevoice"
        let language = obj["language"] as? String ?? "auto"
        Task { @MainActor in
          do {
            try await speech.startSession(id: session, provider: provider, locale: language, onPartial: { _ in })
            bridge.reply(requestID: requestID, ok: true, value: [:])
          } catch {
            bridge.reply(requestID: requestID, ok: false, error: error.localizedDescription)
          }
        }
      case "nativeTranscribeFinish":
        Task { @MainActor in
          do {
            let text = try await speech.finishSession(id: session)
            bridge.reply(requestID: requestID, ok: true, value: ["text": text])
          } catch {
            bridge.reply(requestID: requestID, ok: false, error: error.localizedDescription)
          }
        }
      case "nativeTranscribeCancel":
        Task { @MainActor in
          await speech.cancelSession(id: session)
        }
      default:
        break
      }
    }

    // 3a. Verify bootstrap snapshot from live Rust openless-core SQLite WAL
    let bootstrapData = try await bridge.send(action: "bootstrapSnapshot")
    let bootstrapObj = try XCTUnwrap(JSONSerialization.jsonObject(with: bootstrapData) as? [String: Any])
    XCTAssertNotNil(bootstrapObj["preferences"])

    // 3b. Verify provider switching persists in CoreHost
    _ = try await bridge.send(action: "setActiveProvider", payload: [
      "kind": "asr",
      "channelId": "ios-sensevoice",
    ])

    // 3c. Stage real PCM file via StreamingStagedAudio and run full `processStagedAudio` pipeline
    let sessionID = UUID()
    let writer = try StreamingStagedAudio.makeWriter(in: tempDir, sessionID: sessionID)
    try writer.append(pcm)
    let descriptor = try writer.finish()

    let resultData = try await bridge.send(action: "processStagedAudio", payload: [
      "session": sessionID.uuidString.lowercased(),
      "audioPath": descriptor.fileURL.path,
      "mode": "dictation",
      "stylePackId": "builtin.raw",
    ])
    let resultObj = try XCTUnwrap(JSONSerialization.jsonObject(with: resultData) as? [String: Any])
    let rawText = resultObj["rawText"] as? String ?? ""
    let finalText = resultObj["finalText"] as? String ?? ""
    XCTAssertFalse(rawText.isEmpty, "CoreHost processStagedAudio must return rawText from SenseVoice")
    XCTAssertFalse(finalText.isEmpty, "CoreHost processStagedAudio must return finalText")
    print("[E2E CoreHost] raw='\(rawText)' final='\(finalText)'")

    // 3d. Verify openless-core post-processing (`polishText` + correction rule application)
    _ = try await bridge.send(action: "saveCorrection", payload: [
      "pattern": "open less",
      "replacement": "OpenLess",
    ])
    let polishedData = try await bridge.send(action: "polishText", payload: [
      "text": "欢迎使用 open less 语音输入法",
      "mode": "dictation",
      "stylePackId": "builtin.raw",
      "recordHistory": false,
    ])
    let polishedObj = try XCTUnwrap(JSONSerialization.jsonObject(with: polishedData) as? [String: Any])
    let polishedText = polishedObj["finalText"] as? String ?? ""
    XCTAssertTrue(polishedText.contains("OpenLess"), "Expected core correction/polish rule applied, got: '\(polishedText)'")

    // 3e. Verify history & activity persisted in SQLite WAL
    let historyData = try await bridge.send(action: "listHistory", payload: ["limit": 10, "offset": 0])
    let historyObj = try XCTUnwrap(JSONSerialization.jsonObject(with: historyData) as? [String: Any])
    let items = historyObj["items"] as? [[String: Any]] ?? []
    XCTAssertGreaterThanOrEqual(items.count, 1, "Dictation must persist into SQLite WAL history")
  }

  // MARK: - 4. 12-Cycle Dual-Channel KeyboardVoiceCoordinator Stress & Anti-JetSam Verification

  @MainActor
  func testTwelveCycleKeyboardVoiceStressZeroWebKitLeakAndTransactionalInsert() async throws {
    let tempDir = try Self.makeTempDir("kb-stress")
    defer { try? FileManager.default.removeItem(at: tempDir) }

    let mailboxURL = tempDir.appendingPathComponent("mailbox.sqlite3")
    let mailbox = try Mailbox(url: mailboxURL)
    defer { mailbox.close(checkpoint: false) }

    let capture = CountingMockAudioCapturePort(stagedDir: tempDir)
    let liveness = ToggleableMockLiveness()
    let context = RecordingMockKeyboardContext()
    let opener = RecordingMockURLOpener()
    let suiteName = "openless.stress.\(UUID().uuidString)"
    let defaults = try XCTUnwrap(UserDefaults(suiteName: suiteName))
    defer { defaults.removePersistentDomain(forName: suiteName) }

    let coordinator = KeyboardVoiceCoordinator(
      mailboxProvider: { mailbox },
      livenessProvider: { liveness },
      capturePort: capture,
      appGroupIdentifierProvider: { "group.openless.test" },
      defaults: defaults
    )
    coordinator.contextProvider = context
    coordinator.urlOpener = opener

    // Alternate hot PiP and cold WebView capture. With no local transcriber, the cold
    // capture hands off staged audio to CoreHost and returns to the same keyboard.
    try mailbox.writePreferences(KeyboardPreferences(captureStrategy: .automatic))
    coordinator.preloadSharedStateSynchronously()
    for cycle in 0..<12 {
      let useHotPiP = (cycle % 2 == 0)
      liveness.isHot = useHotPiP

      await coordinator.startVoice(mode: .dictation, targetLanguage: nil)
      let hotSessionID: UUID?
      if useHotPiP {
        XCTAssertEqual(coordinator.activeChannel, .pipHost, "Cycle \(cycle): Hot PiP must bypass WebView")
        let startCmd = try XCTUnwrap(mailbox.consumeCommand(), "Cycle \(cycle): Expected .startPiP IPC command")
        XCTAssertEqual(startCmd.action, .startPiP)
        try mailbox.writeHostStatus(VoiceHostStatus(sessionID: startCmd.sessionID, phase: .recording))
        coordinator.pollHostStatusNow()
        hotSessionID = startCmd.sessionID
      } else {
        XCTAssertEqual(coordinator.activeChannel, .webView, "Cycle \(cycle): Cold host should use on-demand WebView")
        hotSessionID = nil
      }
      XCTAssertEqual(coordinator.phase, .recording, "Cycle \(cycle): Capture must be confirmed before stopping")

      await coordinator.finishVoice()
      if !useHotPiP {
        let activeWebViews = await capture.currentlyActiveCount
        XCTAssertEqual(activeWebViews, 0, "Cycle \(cycle): WebView must be torn down immediately on confirm")
      }

      let command: VoiceIPCCommand
      if let hotSessionID {
        command = try XCTUnwrap(mailbox.consumeCommand(), "Cycle \(cycle): Expected stop IPC command")
        XCTAssertEqual(command.action, .stopPiP)
        XCTAssertEqual(command.sessionID, hotSessionID)
      } else {
        XCTAssertNil(try mailbox.consumeCommand(), "A Darwin drain must leave cold staged audio reserved")
        let url = try XCTUnwrap(opener.openedURLs.last)
        let sessionID = try XCTUnwrap(VoiceStartDeepLink.parse(url)?.sessionID)
        command = try XCTUnwrap(mailbox.consumeColdLaunchCommand(sessionID: sessionID))
        XCTAssertEqual(command.action, .processStagedAudio)
        XCTAssertEqual(command.stagedAudioFilename, StreamingStagedAudio.filename(for: command.sessionID))
      }
      let insertedText = "第\(cycle + 1)轮语音润色结果"
      let insertion = InsertionRequest(
        id: UUID(),
        sessionID: command.sessionID,
        text: insertedText,
        rawText: insertedText,
        target: context.currentInputTarget()
      )
      try mailbox.storeInsertion(insertion)
      coordinator.tryDeliverPendingInsertions()

      XCTAssertEqual(context.insertedTexts.last, insertedText)
      XCTAssertEqual(coordinator.phase, .idle)

      let countBefore = context.insertedTexts.count
      coordinator.tryDeliverPendingInsertions()
      XCTAssertEqual(context.insertedTexts.count, countBefore, "Cycle \(cycle): Double-insert detected")

      if let filename = command.stagedAudioFilename,
         let url = StreamingStagedAudio.fileURL(in: tempDir, filename: filename) {
        try? FileManager.default.removeItem(at: url)
      }
    }

    let starts = await capture.startCount
    let teardowns = await capture.teardownCount
    XCTAssertEqual(starts, 6, "Only the 6 cold cycles should touch WebView")
    XCTAssertEqual(teardowns, 6, "Every single WebView capture must tear down cleanly (0 leaks)")
    XCTAssertEqual(opener.openedURLs.count, 6, "Only cold staged-audio handoffs should open the Host")
    XCTAssertEqual(context.insertedTexts.count, 12)
  }

  // MARK: - 5. Cold-Host Plain Dictation -> 100% Zero-Jump Local Transcription + Corrections + Undo + History Queue

  @MainActor
  func testColdHostPlainDictationZeroJumpAppliesCorrectionsUndoAndColdRecord() async throws {
    let tempDir = try Self.makeTempDir("cold-zero-jump")
    defer { try? FileManager.default.removeItem(at: tempDir) }

    let mailbox = try Mailbox(url: tempDir.appendingPathComponent("mailbox.sqlite3"))
    defer { mailbox.close(checkpoint: false) }
    try mailbox.writePreferences(KeyboardPreferences(captureStrategy: .automatic))

    try mailbox.writeCorrectionRules(
      CorrectionRuleSnapshot(rules: [
        .init(pattern: "open less", replacement: "OpenLess"),
        .init(pattern: "语音输入", replacement: "语音输入法"),
      ])
    )

    let capture = CountingMockAudioCapturePort(stagedDir: tempDir)
    let liveness = ToggleableMockLiveness()
    liveness.isHot = false
    let context = RecordingMockKeyboardContext(hostBundleHint: "com.apple.mobilenotes", trackContext: true)
    let opener = RecordingMockURLOpener()
    let transcriber = MockKeyboardSpeechTranscriber(
      result: "  欢迎使用 OPEN LESS 语音输入  ",
      observeActiveWebViews: { await capture.currentlyActiveCount }
    )

    let suiteName = "openless.cold.plain.\(UUID().uuidString)"
    let defaults = try XCTUnwrap(UserDefaults(suiteName: suiteName))
    defer { defaults.removePersistentDomain(forName: suiteName) }

    let coordinator = KeyboardVoiceCoordinator(
      mailboxProvider: { mailbox },
      livenessProvider: { liveness },
      capturePort: capture,
      localTranscriber: transcriber,
      appGroupIdentifierProvider: { "group.openless.test" },
      defaults: defaults
    )
    coordinator.contextProvider = context
    coordinator.urlOpener = opener

    coordinator.preloadSharedStateSynchronously()
    await coordinator.startVoice(mode: .dictation, targetLanguage: nil)
    XCTAssertEqual(coordinator.activeChannel, .webView)
    XCTAssertEqual(coordinator.phase, .recording)

    await coordinator.finishVoice()

    XCTAssertTrue(opener.openedURLs.isEmpty, "Cold plain dictation must achieve ZERO URL jumps")
    XCTAssertNil(try mailbox.latestCommand(), "Zero-jump local path must not leave an unconsumed IPC command")
    XCTAssertEqual(coordinator.phase, .idle)
    XCTAssertEqual(context.insertedTexts, ["欢迎使用 OpenLess 语音输入法"])
    let localCallCount = await transcriber.callCount
    XCTAssertEqual(localCallCount, 1)
    let webViewsAtTranscribe = await transcriber.observedActiveWebViews
    XCTAssertEqual(webViewsAtTranscribe, 0, "Anti-JetSam invariant: WebView must be torn down BEFORE local transcriber starts")

    let stagedPath = await transcriber.lastPCMURL
    if let stagedPath {
      XCTAssertFalse(FileManager.default.fileExists(atPath: stagedPath.path), "Staged PCM file must be deleted after local transcription")
    }

    // 1-tap Undo works identically to Host insertions
    XCTAssertNotNil(coordinator.undoRecord)
    XCTAssertTrue(coordinator.hasValidUndo)
    XCTAssertTrue(coordinator.performUndo())
    XCTAssertEqual(context.deletedCount, "欢迎使用 OpenLess 语音输入法".count)

    // Cold history record queued atomically for deferred CoreHost ingestion
    let coldRecords = try mailbox.drainPendingColdVoiceRecords()
    XCTAssertEqual(coldRecords.count, 1)
    XCTAssertEqual(coldRecords.first?.rawText, "欢迎使用 OPEN LESS 语音输入")
    XCTAssertEqual(coldRecords.first?.finalText, "欢迎使用 OpenLess 语音输入法")
    XCTAssertEqual(coldRecords.first?.durationMs, 200)
    XCTAssertEqual(coldRecords.first?.mode, .dictation)
  }

  // MARK: - 6. Cold-Host State-Losing Host App (Safari) with Cloud Polish Enabled Stays ZERO JUMP

  @MainActor
  func testColdHostStateLosingSafariWithCloudPolishStaysZeroJump() async throws {
    let tempDir = try Self.makeTempDir("cold-safari")
    defer { try? FileManager.default.removeItem(at: tempDir) }

    let mailbox = try Mailbox(url: tempDir.appendingPathComponent("mailbox.sqlite3"))
    defer { mailbox.close(checkpoint: false) }
    try mailbox.writePreferences(KeyboardPreferences(captureStrategy: .automatic))

    let capabilities = KeyboardVoiceCapabilities(
      activeProviderID: "ios-sensevoice",
      activeProviderTitle: "SenseVoice",
      isLocalProvider: true,
      canPolish: true,
      canTranslate: true,
      activeStyleID: "builtin.light",
      activeStyleTitle: "轻度润色",
      availableStyles: [
        KeyboardStyleOption(id: "builtin.raw", title: "原文"),
        KeyboardStyleOption(id: "builtin.light", title: "轻度润色"),
      ],
      defaultTranslationLanguage: "English",
      translationTargets: ["English", "中文"],
      autoPolishEnabled: true
    )
    try mailbox.writeCapabilities(capabilities)

    let capture = CountingMockAudioCapturePort(stagedDir: tempDir)
    let liveness = ToggleableMockLiveness()
    liveness.isHot = false
    let context = RecordingMockKeyboardContext(hostBundleHint: "com.apple.mobilesafari", trackContext: true)
    let opener = RecordingMockURLOpener()
    let transcriber = MockKeyboardSpeechTranscriber(result: "Safari 网页表单草稿内容")

    let suiteName = "openless.cold.safari.\(UUID().uuidString)"
    let defaults = try XCTUnwrap(UserDefaults(suiteName: suiteName))
    defer { defaults.removePersistentDomain(forName: suiteName) }

    let coordinator = KeyboardVoiceCoordinator(
      mailboxProvider: { mailbox },
      livenessProvider: { liveness },
      capturePort: capture,
      localTranscriber: transcriber,
      appGroupIdentifierProvider: { "group.openless.test" },
      defaults: defaults
    )
    coordinator.contextProvider = context
    coordinator.urlOpener = opener
    coordinator.refreshSharedState()
    XCTAssertEqual(coordinator.effectiveStyleID, "builtin.light")

    await coordinator.startVoice(mode: .dictation, targetLanguage: nil)
    XCTAssertEqual(coordinator.activeChannel, .webView)

    await coordinator.finishVoice()

    XCTAssertTrue(opener.openedURLs.isEmpty, "Safari is state-losing and must NEVER jump even when cloud polish is enabled")
    XCTAssertEqual(context.insertedTexts, ["Safari 网页表单草稿内容"])
    XCTAssertEqual(coordinator.phase, .idle)
    XCTAssertNil(try mailbox.latestCommand())
  }

  // MARK: - 7. Cold-Host Cloud Polish in WeChat Hands Off Staged Audio

  @MainActor
  func testColdHostCloudPolishReturnableAppHandsOffStagedAudio() async throws {
    let tempDir = try Self.makeTempDir("cold-wechat-polish")
    defer { try? FileManager.default.removeItem(at: tempDir) }

    let mailbox = try Mailbox(url: tempDir.appendingPathComponent("mailbox.sqlite3"))
    defer { mailbox.close(checkpoint: false) }
    try mailbox.writePreferences(KeyboardPreferences(captureStrategy: .automatic))

    let capabilities = KeyboardVoiceCapabilities(
      activeProviderID: "ios-sensevoice",
      activeProviderTitle: "SenseVoice",
      isLocalProvider: true,
      canPolish: true,
      canTranslate: true,
      activeStyleID: "builtin.light",
      activeStyleTitle: "轻度润色",
      availableStyles: [
        KeyboardStyleOption(id: "builtin.raw", title: "原文"),
        KeyboardStyleOption(id: "builtin.light", title: "轻度润色"),
      ],
      defaultTranslationLanguage: "English",
      translationTargets: ["English", "中文"],
      autoPolishEnabled: true
    )
    try mailbox.writeCapabilities(capabilities)

    let capture = CountingMockAudioCapturePort(stagedDir: tempDir)
    let liveness = ToggleableMockLiveness()
    liveness.isHot = false
    let context = RecordingMockKeyboardContext(hostBundleHint: "com.tencent.xin", trackContext: true)
    let opener = RecordingMockURLOpener()
    let transcriber = MockKeyboardSpeechTranscriber(result: "微信消息本地原文")

    let suiteName = "openless.cold.wechat.\(UUID().uuidString)"
    let defaults = try XCTUnwrap(UserDefaults(suiteName: suiteName))
    defer { defaults.removePersistentDomain(forName: suiteName) }

    let coordinator = KeyboardVoiceCoordinator(
      mailboxProvider: { mailbox },
      livenessProvider: { liveness },
      capturePort: capture,
      localTranscriber: transcriber,
      appGroupIdentifierProvider: { "group.openless.test" },
      defaults: defaults
    )
    coordinator.contextProvider = context
    coordinator.urlOpener = opener
    coordinator.refreshSharedState()

    await coordinator.startVoice(mode: .dictation, targetLanguage: nil)
    XCTAssertEqual(coordinator.activeChannel, .webView)
    XCTAssertEqual(coordinator.phase, .recording)
    await coordinator.finishVoice()

    let localCalls = await transcriber.callCount
    let activeCaptures = await capture.currentlyActiveCount
    XCTAssertEqual(localCalls, 0)
    XCTAssertEqual(activeCaptures, 0)
    XCTAssertEqual(coordinator.phase, .processing)
    XCTAssertEqual(coordinator.activeChannel, .coldHostLaunch)
    XCTAssertTrue(context.insertedTexts.isEmpty)
    XCTAssertTrue(try mailbox.drainPendingColdVoiceRecords().isEmpty)

    XCTAssertNil(try mailbox.consumeCommand())
    XCTAssertEqual(opener.openedURLs.count, 1)
    let url = try XCTUnwrap(opener.openedURLs.first)
    let deepLink = try XCTUnwrap(VoiceStartDeepLink.parse(url))
    let command = try XCTUnwrap(mailbox.consumeColdLaunchCommand(sessionID: deepLink.sessionID))
    let filename = try XCTUnwrap(command.stagedAudioFilename)
    let stagedURL = try XCTUnwrap(StreamingStagedAudio.fileURL(in: tempDir, filename: filename))
    XCTAssertEqual(command.action, .processStagedAudio)
    XCTAssertEqual(command.intent.stylePackID, "builtin.light")
    XCTAssertEqual(filename, StreamingStagedAudio.filename(for: command.sessionID))
    XCTAssertTrue(FileManager.default.fileExists(atPath: stagedURL.path))

    XCTAssertEqual(deepLink.sessionID, command.sessionID)
    XCTAssertEqual(deepLink.hostBundleID, "com.tencent.xin")
    XCTAssertEqual(deepLink.stagedAudioFilename, filename)

    try mailbox.storeInsertion(InsertionRequest(
      sessionID: command.sessionID,
      text: "微信消息润色结果",
      rawText: "微信消息原文",
      target: command.intent.inputTarget
    ))
    XCTAssertTrue(coordinator.tryDeliverPendingInsertions())
    XCTAssertEqual(context.insertedTexts, ["微信消息润色结果"])
    XCTAssertEqual(coordinator.phase, .idle)
  }

  @MainActor
  func testHapticStrengthCodableAndSenseVoiceAutoGuards() throws {
    // 1. Legacy preferences JSON with hapticFeedback=false decodes as .off
    let legacyJSON = #"{"hapticFeedback":false}"#.data(using: .utf8)!
    let decodedLegacy = try JSONDecoder().decode(KeyboardPreferences.self, from: legacyJSON)
    XCTAssertEqual(decodedLegacy.hapticStrength, .off)
    XCTAssertFalse(decodedLegacy.hapticFeedback)

    // 2. Explicit hapticStrength round-trips and synchronizes hapticFeedback
    var prefs = KeyboardPreferences()
    prefs.hapticStrength = .heavy
    XCTAssertTrue(prefs.hapticFeedback)
    let encoded = try JSONEncoder().encode(prefs)
    let decoded = try JSONDecoder().decode(KeyboardPreferences.self, from: encoded)
    XCTAssertEqual(decoded.hapticStrength, .heavy)

    // 3. SenseVoice PCM preprocessing removes DC offset and boosts quiet audio safely
    var quietPCM = Data(capacity: 3200 * 2)
    for i in 0..<3200 {
      let wave = sin(Double(i) * 0.1) * 1800.0 + 400.0 // quiet ~0.055 amplitude + DC offset
      var sample = Int16(wave).littleEndian
      withUnsafeBytes(of: &sample) { quietPCM.append(contentsOf: $0) }
    }
    let processed = SenseVoiceRuntime.preprocessPCM16ToFloatSamples(quietPCM)
    XCTAssertFalse(processed.isEmpty)
    let peak = processed.map { abs($0) }.max() ?? 0
    XCTAssertGreaterThan(peak, 0.40, "Quiet PCM should be normalized to healthy speech dynamics")
    XCTAssertLessThanOrEqual(peak, 0.99, "Normalized PCM must never clip")

    // 4. Auto LID guard triggers on Korean/Japanese hallucinations for CN/EN users, not on CN/EN text
    XCTAssertTrue(
      SenseVoiceRuntime.shouldRetryAutoWithChineseFallback(
        transcript: "안녕하세요",
        pcmData: quietPCM,
        preferredLanguages: ["zh-Hans-CN", "en-US"]
      )
    )
    XCTAssertFalse(
      SenseVoiceRuntime.shouldRetryAutoWithChineseFallback(
        transcript: "打开 OpenLess 设置",
        pcmData: quietPCM,
        preferredLanguages: ["zh-Hans-CN", "en-US"]
      )
    )
    // 5. SupportedSpeechLocale preserves "auto" literally for SenseVoice auto mode
    let autoLocale = VoiceSessionUseCase.SupportedSpeechLocale.catalog.first { $0.code == "auto" }
    XCTAssertEqual(autoLocale?.locale.identifier, "auto")
  }

  @MainActor
  func testLiveCoreHostVocabularyGroupsCreateSwitchAndKeyboardSnapshot() async throws {
    let tempDir = try Self.makeTempDir("vocab-groups")
    defer { try? FileManager.default.removeItem(at: tempDir) }

    let dataDir = tempDir.appendingPathComponent("data", isDirectory: true)
    let cacheDir = tempDir.appendingPathComponent("cache", isDirectory: true)
    try FileManager.default.createDirectory(at: dataDir, withIntermediateDirectories: true)
    try FileManager.default.createDirectory(at: cacheDir, withIntermediateDirectories: true)

    let mailbox = try Mailbox(url: tempDir.appendingPathComponent("mailbox.sqlite3"))
    defer { mailbox.close(checkpoint: false) }

    let bridge = try CoreBridge(dataDirectory: dataDir, cacheDirectory: cacheDir, developerMode: false)
    defer { bridge.close() }

    let content = ContentLibraryUseCase(core: bridge, mailbox: MailboxApplicationAdapter(mailbox: mailbox))
    try await content.saveVocabulary(phrase: "默认术语", editingID: nil, source: .manual)
    await content.loadVocabularyGroups()
    XCTAssertNil(content.activeVocabularyGroupID)
    XCTAssertFalse(content.builtinVocabularyPresets.isEmpty, "CoreHost must expose official built-in presets")

    // Create and activate custom "编程和工作" group
    try await content.saveVocabularyGroup(id: nil, name: "编程和工作", phrases: ["Rust", "TypeScript"], activate: true)
    XCTAssertEqual(content.activeVocabularyGroup?.name, "编程和工作")
    XCTAssertEqual(content.activeVocabularyGroup?.phrases, ["Rust", "TypeScript"])

    // Append phrase into active custom group and verify keyboard snapshot reflects active group
    try await content.appendPhraseToActiveGroup("Kubernetes")
    XCTAssertEqual(content.activeVocabularyGroup?.phrases, ["Rust", "TypeScript", "Kubernetes"])
    let groupSnapshot = try XCTUnwrap(mailbox.vocabularySnapshot())
    XCTAssertTrue(groupSnapshot.words.contains("Kubernetes"))
    XCTAssertFalse(groupSnapshot.words.contains("默认术语"))

    // Switch back to default dictionary -> keyboard snapshot switches back
    try await content.selectVocabularyGroup(id: nil)
    XCTAssertNil(content.activeVocabularyGroupID)
    let defaultSnapshot = try XCTUnwrap(mailbox.vocabularySnapshot())
    XCTAssertTrue(defaultSnapshot.words.contains("默认术语"))
  }

  // MARK: - 8. Hot-Host PiP Active Routes Straight to .pipHost with ZERO WebView & ZERO URL Jump

  @MainActor
  func testHotHostPiPActiveRoutesToPiPHostZeroWebViewZeroJump() async throws {
    let tempDir = try Self.makeTempDir("hot-pip")
    defer { try? FileManager.default.removeItem(at: tempDir) }

    let mailbox = try Mailbox(url: tempDir.appendingPathComponent("mailbox.sqlite3"))
    defer { mailbox.close(checkpoint: false) }

    let capture = CountingMockAudioCapturePort(stagedDir: tempDir)
    let liveness = ToggleableMockLiveness()
    liveness.isHot = true
    let context = RecordingMockKeyboardContext(hostBundleHint: "com.tencent.xin", trackContext: true)
    let opener = RecordingMockURLOpener()
    let transcriber = MockKeyboardSpeechTranscriber(result: "should not be called")

    let suiteName = "openless.hot.pip.\(UUID().uuidString)"
    let defaults = try XCTUnwrap(UserDefaults(suiteName: suiteName))
    defer { defaults.removePersistentDomain(forName: suiteName) }

    let coordinator = KeyboardVoiceCoordinator(
      mailboxProvider: { mailbox },
      livenessProvider: { liveness },
      capturePort: capture,
      localTranscriber: transcriber,
      appGroupIdentifierProvider: { "group.openless.test" },
      defaults: defaults
    )
    coordinator.contextProvider = context
    coordinator.urlOpener = opener

    await coordinator.startVoice(mode: .dictation, targetLanguage: nil)
    XCTAssertEqual(coordinator.activeChannel, .pipHost)
    let startsBeforeFinish = await capture.startCount
    XCTAssertEqual(startsBeforeFinish, 0, "Hot PiP must NEVER allocate WebView")
    XCTAssertTrue(opener.openedURLs.isEmpty, "Hot PiP must NEVER trigger openVoiceURL")

    let startCmd = try XCTUnwrap(mailbox.consumeCommand())
    XCTAssertEqual(startCmd.action, .startPiP)
    XCTAssertEqual(coordinator.phase, .preparing)
    try mailbox.writeHostStatus(VoiceHostStatus(phase: .idle))
    coordinator.pollHostStatusNow()
    XCTAssertEqual(coordinator.phase, .preparing, "Startup idle telemetry must not reset a new session")
    try mailbox.writeHostStatus(VoiceHostStatus(sessionID: startCmd.sessionID, phase: .recording))
    coordinator.pollHostStatusNow()
    XCTAssertEqual(coordinator.phase, .recording)

    await coordinator.finishVoice()
    let stopCmd = try XCTUnwrap(mailbox.consumeCommand())
    XCTAssertEqual(stopCmd.action, .stopPiP)
    XCTAssertEqual(stopCmd.sessionID, startCmd.sessionID)
    let startsAfterFinish = await capture.startCount
    let localCallsAfterFinish = await transcriber.callCount
    XCTAssertEqual(startsAfterFinish, 0)
    XCTAssertEqual(localCallsAfterFinish, 0)
    XCTAssertTrue(opener.openedURLs.isEmpty)

    try mailbox.storeInsertion(
      InsertionRequest(
        sessionID: stopCmd.sessionID,
        text: "PiP 后台免跳转识别结果",
        rawText: "PiP 后台免跳转识别结果",
        target: context.currentInputTarget()
      )
    )
    XCTAssertTrue(coordinator.tryDeliverPendingInsertions())
    XCTAssertEqual(context.insertedTexts, ["PiP 后台免跳转识别结果"])
    XCTAssertEqual(coordinator.phase, .idle)
  }

  @MainActor
  func testAutomaticCaptureHandsOffAudioWhenHostRespondsOnSecondProbe() async throws {
    let tempDir = try Self.makeTempDir("hot-pip-staged-audio")
    defer { try? FileManager.default.removeItem(at: tempDir) }
    let mailbox = try Mailbox(url: tempDir.appendingPathComponent("mailbox.sqlite3"))
    defer { mailbox.close(checkpoint: false) }

    let capture = CountingMockAudioCapturePort(stagedDir: tempDir)
    let liveness = ToggleableMockLiveness()
    liveness.hostMicReady = false
    liveness.missNextProbe = true
    let context = RecordingMockKeyboardContext(hostBundleHint: "com.apple.mobilesafari")
    let opener = RecordingMockURLOpener()
    let transcriber = MockKeyboardSpeechTranscriber(result: "local fallback")
    let suiteName = "openless.hot.staged.\(UUID().uuidString)"
    let defaults = try XCTUnwrap(UserDefaults(suiteName: suiteName))
    defer { defaults.removePersistentDomain(forName: suiteName) }

    let coordinator = KeyboardVoiceCoordinator(
      mailboxProvider: { mailbox },
      livenessProvider: { liveness },
      capturePort: capture,
      localTranscriber: transcriber,
      appGroupIdentifierProvider: { nil },
      defaults: defaults
    )
    coordinator.contextProvider = context
    coordinator.urlOpener = opener

    try mailbox.writePreferences(KeyboardPreferences(captureStrategy: .automatic))
    coordinator.preloadSharedStateSynchronously()
    await coordinator.startVoice()
    XCTAssertEqual(coordinator.activeChannel, .webView)
    XCTAssertEqual(coordinator.phase, .recording)
    await coordinator.finishVoice()

    XCTAssertEqual(liveness.lastProbeTimeout, 0.180)
    let command = try XCTUnwrap(mailbox.consumeCommand())
    XCTAssertEqual(command.action, .processStagedAudio)
    XCTAssertEqual(coordinator.phase, .processing)
    XCTAssertTrue(opener.openedURLs.isEmpty)
    let localCalls = await transcriber.callCount
    XCTAssertEqual(localCalls, 0)
    try mailbox.storeInsertion(InsertionRequest(
      sessionID: command.sessionID,
      text: "云端润色结果",
      rawText: "语音原文",
      target: command.intent.inputTarget
    ))
    XCTAssertTrue(coordinator.tryDeliverPendingInsertions())
    XCTAssertEqual(context.insertedTexts, ["云端润色结果"])
  }

  // MARK: - 9. Live CoreHost Correction Rule Snapshot Sync & Cold Voice History Ingestion

  @MainActor
  func testLiveCoreHostCorrectionSyncAndColdVoiceRecordIngestion() async throws {
    let tempDir = try Self.makeTempDir("cold-sync-ingest")
    defer { try? FileManager.default.removeItem(at: tempDir) }

    let dataDir = tempDir.appendingPathComponent("data", isDirectory: true)
    let cacheDir = tempDir.appendingPathComponent("cache", isDirectory: true)
    try FileManager.default.createDirectory(at: dataDir, withIntermediateDirectories: true)
    try FileManager.default.createDirectory(at: cacheDir, withIntermediateDirectories: true)

    let mailbox = try Mailbox(url: tempDir.appendingPathComponent("mailbox.sqlite3"))
    defer { mailbox.close(checkpoint: false) }

    let bridge = try CoreBridge(dataDirectory: dataDir, cacheDirectory: cacheDir, developerMode: false)
    defer { bridge.close() }

    let mailboxAdapter = MailboxApplicationAdapter(mailbox: mailbox)
    let contentUseCase = ContentLibraryUseCase(core: bridge, mailbox: mailboxAdapter)
    let voiceUseCase = VoiceSessionUseCase(
      core: bridge,
      mailbox: mailboxAdapter,
      liveness: MockHostLivenessPort(),
      audio: MockAudioRuntimePort(),
      speech: MockNativeSpeechPort(),
      stagedAudio: MockStagedAudioPort()
    )

    // Save a correction rule via ContentLibraryUseCase -> synced automatically to Mailbox
    try await contentUseCase.saveCorrection(pattern: "open less", replacement: "OpenLess")
    let syncedRules = try XCTUnwrap(mailbox.correctionRules())
    XCTAssertEqual(syncedRules.apply(to: "hello open less"), "hello OpenLess")

    // Queue a cold zero-jump record -> drain into CoreHost history without any cloud LLM call
    let record = PendingColdVoiceRecord(
      sessionID: UUID(),
      rawText: "冷启动免跳转 open less 记录",
      finalText: "冷启动免跳转 OpenLess 记录",
      durationMs: 1_800,
      mode: .dictation
    )
    try mailbox.appendPendingColdVoiceRecord(record)

    let ingested = await voiceUseCase.ingestPendingColdVoiceRecords(refreshHistory: false)
    XCTAssertEqual(ingested, 1)
    XCTAssertTrue(try mailbox.drainPendingColdVoiceRecords().isEmpty)

    await contentUseCase.loadHistory()
    await contentUseCase.loadActivityStats()
    XCTAssertTrue(contentUseCase.visibleHistory.contains(where: { $0.finalText.contains("OpenLess") }))
    XCTAssertGreaterThanOrEqual(contentUseCase.activityState.value?.totalDurationMs ?? 0, 1_800)
  }

  // MARK: - 10. Hot-Host Liveness Probe & Cold Host Launch Fallback

  @MainActor
  func testKeyboardVoiceCoordinatorUses45msLivenessProbeAndColdFallback() async throws {
    let tempDir = try Self.makeTempDir("liveness")
    defer { try? FileManager.default.removeItem(at: tempDir) }

    let mailbox = try Mailbox(url: tempDir.appendingPathComponent("mailbox.sqlite3"))
    defer { mailbox.close(checkpoint: false) }

    let liveness = ToggleableMockLiveness()
    let capture = CountingMockAudioCapturePort(stagedDir: tempDir)
    liveness.isHot = true
    let context = RecordingMockKeyboardContext(hostBundleHint: "com.tencent.xin", trackContext: true)
    let opener = RecordingMockURLOpener()
    opener.shouldSucceed = true

    let suiteName = "openless.liveness.\(UUID().uuidString)"
    let defaults = try XCTUnwrap(UserDefaults(suiteName: suiteName))
    defer { defaults.removePersistentDomain(forName: suiteName) }

    let coordinator = KeyboardVoiceCoordinator(
      mailboxProvider: { mailbox },
      livenessProvider: { liveness },
      capturePort: capture,
      localTranscriber: nil,
      appGroupIdentifierProvider: { "group.openless.test" },
      defaults: defaults
    )
    coordinator.contextProvider = context
    coordinator.urlOpener = opener

    // The hot heartbeat is confirmed by a 45 ms probe before using PiP.
    await coordinator.startVoice(mode: .dictation, targetLanguage: nil)
    XCTAssertEqual(liveness.lastProbeTimeout ?? 0, 0.045, accuracy: 0.001)
    XCTAssertEqual(coordinator.activeChannel, .pipHost)
    XCTAssertTrue(opener.openedURLs.isEmpty)
    let hotStart = try XCTUnwrap(mailbox.consumeCommand())
    XCTAssertEqual(hotStart.action, .startPiP)
    for _ in 0..<60 where coordinator.phase == .preparing {
      try await Task.sleep(for: .milliseconds(50))
    }
    XCTAssertEqual(coordinator.phase, .failed("主应用录音连接中断，请重试"))
    XCTAssertTrue(opener.openedURLs.isEmpty, "A stalled hot PiP handoff must not switch apps")
    XCTAssertEqual(try mailbox.consumeCommand()?.action, .cancel)

    // Default PiP-only capture bypasses WebKit even when it is available.
    liveness.isHot = false
    liveness.lastProbeTimeout = nil
    await coordinator.startVoice(mode: .dictation, targetLanguage: nil)
    XCTAssertNil(liveness.lastProbeTimeout)
    XCTAssertEqual(coordinator.activeChannel, .coldHostLaunch)
    let webViewStarts = await capture.startCount
    XCTAssertEqual(webViewStarts, 0)
    XCTAssertEqual(opener.openedURLs.count, 1)
    let url = try XCTUnwrap(opener.openedURLs.first)
    let deepLink = try XCTUnwrap(VoiceStartDeepLink.parse(url))
    XCTAssertNil(try mailbox.consumeCommand())
    let start = try XCTUnwrap(mailbox.consumeColdLaunchCommand(sessionID: deepLink.sessionID))
    XCTAssertEqual(start.action, .startPiP)
    XCTAssertNil(try mailbox.consumeColdLaunchCommand(sessionID: deepLink.sessionID))
    await coordinator.cancelVoice()
  }

  @MainActor
  func testCancellingDuringHostProbePreventsCaptureAndHandoff() async throws {
    let tempDir = try Self.makeTempDir("cancel-host-probe")
    defer { try? FileManager.default.removeItem(at: tempDir) }
    let mailbox = try Mailbox(url: tempDir.appendingPathComponent("mailbox.sqlite3"))
    defer { mailbox.close(checkpoint: false) }

    let capture = CountingMockAudioCapturePort(stagedDir: tempDir)
    let liveness = ToggleableMockLiveness()
    let context = RecordingMockKeyboardContext()
    let opener = RecordingMockURLOpener()
    let suiteName = "openless.cancel-probe.\(UUID().uuidString)"
    let defaults = try XCTUnwrap(UserDefaults(suiteName: suiteName))
    defer { defaults.removePersistentDomain(forName: suiteName) }

    let coordinator = KeyboardVoiceCoordinator(
      mailboxProvider: { mailbox },
      livenessProvider: { liveness },
      capturePort: capture,
      appGroupIdentifierProvider: { nil },
      defaults: defaults
    )
    coordinator.contextProvider = context
    coordinator.urlOpener = opener
    liveness.onProbe = { [weak coordinator] in
      await coordinator?.cancelVoice()
    }

    await coordinator.startVoice(mode: .dictation)

    XCTAssertEqual(coordinator.phase, .idle)
    XCTAssertEqual(coordinator.activeChannel, .none)
    XCTAssertNil(try mailbox.latestCommand())
    XCTAssertTrue(opener.openedURLs.isEmpty)
    let captureStarts = await capture.startCount
    XCTAssertEqual(captureStarts, 0)
  }

  @MainActor
  func testCancellingWhileWebViewStartsClosesLateCaptureWithoutHostHandoff() async throws {
    let tempDir = try Self.makeTempDir("cancel-webview-start")
    defer { try? FileManager.default.removeItem(at: tempDir) }
    let mailbox = try Mailbox(url: tempDir.appendingPathComponent("mailbox.sqlite3"))
    defer { mailbox.close(checkpoint: false) }

    let capture = CountingMockAudioCapturePort(stagedDir: tempDir)
    let context = RecordingMockKeyboardContext()
    let opener = RecordingMockURLOpener()
    let suiteName = "openless.cancel-webview.\(UUID().uuidString)"
    let defaults = try XCTUnwrap(UserDefaults(suiteName: suiteName))
    defer { defaults.removePersistentDomain(forName: suiteName) }

    let coordinator = KeyboardVoiceCoordinator(
      mailboxProvider: { mailbox },
      livenessProvider: { nil },
      capturePort: capture,
      appGroupIdentifierProvider: { nil },
      defaults: defaults
    )
    coordinator.contextProvider = context
    coordinator.urlOpener = opener
    try mailbox.writePreferences(KeyboardPreferences(captureStrategy: .webViewOnly))
    coordinator.preloadSharedStateSynchronously()
    await capture.setBeforeStart { [weak coordinator] in
      await coordinator?.cancelVoice()
    }

    await coordinator.startVoice(mode: .dictation)

    let starts = await capture.startCount
    let teardowns = await capture.teardownCount
    let activeCaptures = await capture.currentlyActiveCount
    XCTAssertEqual(starts, 1)
    XCTAssertEqual(teardowns, 1)
    XCTAssertEqual(activeCaptures, 0)
    XCTAssertEqual(coordinator.phase, .idle)
    XCTAssertEqual(coordinator.activeChannel, .none)
    XCTAssertNil(try mailbox.latestCommand())
    XCTAssertTrue(opener.openedURLs.isEmpty)
  }

  // MARK: - 11. CoreBridge Self-Heal on Corrupt encrypted-sync (Missing device-id)

  @MainActor
  func testCoreBridgeRetriesInitializationAfterStorageBecomesAvailable() async throws {
    let root = try Self.makeTempDir("corehost-retry")
    defer { try? FileManager.default.removeItem(at: root) }
    let blocked = root.appendingPathComponent("blocked")
    try Data().write(to: blocked)
    let bridge = try CoreBridge(
      dataDirectory: blocked.appendingPathComponent("data", isDirectory: true),
      cacheDirectory: root.appendingPathComponent("cache", isDirectory: true)
    )
    defer { bridge.close() }

    do {
      _ = try await bridge.send(action: "listVocabulary")
      XCTFail("CoreHost must reject inaccessible storage")
    } catch let error as CoreBridgeError {
      XCTAssertEqual(error.code, "init_failed")
    }
    try FileManager.default.removeItem(at: blocked)
    let result = try await bridge.send(action: "listVocabulary")
    XCTAssertFalse(result.isEmpty)
  }

  @MainActor
  func testCoreBridgePreservesOrphanJournalWithoutDeviceID() async throws {
    let tempDir = try Self.makeTempDir("corrupt-sync-heal")
    defer { try? FileManager.default.removeItem(at: tempDir) }

    let dataDir = tempDir.appendingPathComponent("data", isDirectory: true)
    let cacheDir = tempDir.appendingPathComponent("cache", isDirectory: true)
    let protectedDir = dataDir
      .appendingPathComponent("encrypted-sync", isDirectory: true)
      .appendingPathComponent("protected", isDirectory: true)
    try FileManager.default.createDirectory(at: protectedDir, withIntermediateDirectories: true)
    try Data("orphan-ciphertext".utf8).write(to: protectedDir.appendingPathComponent("9d31f22d.enc"))
    try Data(#"{"schemaVersion":1,"generation":"35","incompleteMutations":[],"pendingRestore":null,"completedRestores":{}}"#.utf8)
      .write(to: dataDir.appendingPathComponent("encrypted-sync/generation.json"))

    let bridge = try CoreBridge(dataDirectory: dataDir, cacheDirectory: cacheDir, developerMode: true)
    defer { bridge.close() }

    let mailbox = try Mailbox(url: tempDir.appendingPathComponent("mailbox.sqlite3"))
    defer { mailbox.close(checkpoint: false) }

    let content = ContentLibraryUseCase(core: bridge, mailbox: MailboxApplicationAdapter(mailbox: mailbox))
    await content.loadInstalledStyles()
    XCTAssertNil(content.installedStylesState.error)
    XCTAssertGreaterThanOrEqual(
      content.installedStylesState.value?.packs.count ?? 0,
      4,
      "Built-in styles remain available while sync is fenced"
    )

    await content.loadVocabulary()
    XCTAssertNil(content.vocabularyState.error)

    let data = try await bridge.control(["action": "local_sync_recovery_status"])
    let report = try JSONDecoder().decode(LocalSyncRecoveryReport.self, from: data)
    XCTAssertTrue(report.syncFenced)
    XCTAssertEqual(try Data(contentsOf: protectedDir.appendingPathComponent("9d31f22d.enc")), Data("orphan-ciphertext".utf8))
    XCTAssertFalse(FileManager.default.fileExists(atPath: dataDir.appendingPathComponent("encrypted-sync/device-id").path))
  }

  // MARK: - 12. Keyboard Dismiss Releases PiP Host Mic & Orphan Session Recovery

  @MainActor
  func testKeyboardDismissDuringPiPRecordingCancelsHostMicAndAvoidsNextOpenJump() async throws {
    let tempDir = try Self.makeTempDir("dismiss-releases-mic")
    defer { try? FileManager.default.removeItem(at: tempDir) }

    let mailbox = try Mailbox(url: tempDir.appendingPathComponent("mailbox.sqlite3"))
    defer { mailbox.close(checkpoint: false) }

    let liveness = ToggleableMockLiveness()
    liveness.isHot = true
    let capture = CountingMockAudioCapturePort(stagedDir: tempDir)
    let context = RecordingMockKeyboardContext()
    let opener = RecordingMockURLOpener()

    let coordinator = KeyboardVoiceCoordinator(
      mailboxProvider: { mailbox },
      livenessProvider: { liveness },
      capturePort: capture,
      localTranscriber: MockKeyboardSpeechTranscriber(available: true, result: "local"),
      appGroupIdentifierProvider: { nil },
      defaults: UserDefaults(suiteName: "test.dismiss.\(UUID().uuidString)") ?? .standard
    )
    coordinator.contextProvider = context
    coordinator.urlOpener = opener
    coordinator.activate()

    // Start recording over hot PiP host channel.
    await coordinator.startVoice()
    let firstCommand = try mailbox.consumeCommand(id: nil)
    XCTAssertEqual(firstCommand?.action, .startPiP)
    let firstSessionID = try XCTUnwrap(firstCommand?.sessionID)

    // Host confirms recording started.
    try mailbox.writeHostStatus(VoiceHostStatus(sessionID: firstSessionID, phase: .recording))
    coordinator.pollHostStatusNow()
    XCTAssertEqual(coordinator.phase, .recording)

    // Keyboard dismisses (`viewWillDisappear` -> `deactivate()`) while PiP host is actively recording.
    coordinator.deactivate()
    XCTAssertEqual(coordinator.phase, .idle)

    // Mailbox MUST immediately contain a `.cancel` command for the active PiP session so host releases the mic!
    let cancelCommand = try mailbox.consumeCommand(id: nil)
    XCTAssertEqual(cancelCommand?.action, .cancel)
    XCTAssertEqual(cancelCommand?.sessionID, firstSessionID)
    XCTAssertTrue(opener.openedURLs.isEmpty, "Dismissing keyboard must release mic without jumping to Main App")
  }

  @MainActor
  func testNativeMicrophoneDeliversPCMOnConsecutiveStarts() async throws {
    let permissions = IOSPermissionStore.live(speechRecognitionRequired: false)
    _ = await permissions.refresh()
    guard permissions.snapshot.isMicrophoneGranted else {
      throw XCTSkip("Grant the simulator app microphone permission to measure native capture")
    }
    let audioSession = AudioSessionCoordinator.live()
    let audio = OnDemandAudioController(permissions: permissions, audioSession: audioSession)
    for attempt in 1...3 {
      let pcmBytes = OSAllocatedUnfairLock(initialState: 0)
      let start = ContinuousClock.now
      try await audio.startCapture(onPCM: { data in pcmBytes.withLock { $0 += data.count } })
      let startup = start.duration(to: .now)
      await audio.stopCapture()
      XCTAssertGreaterThan(pcmBytes.withLock { $0 }, 0)
      print("Native microphone start \(attempt) to first PCM: \(startup)")
    }
  }

  @MainActor
  func testHostCaptureAndFirstPCMDoNotWaitForCoreStartupOrLoseAudioOnStop() async throws {
    let core = MockCoreControlPort()
    let audio = MockAudioRuntimePort()
    let (coreReady, releaseCore) = AsyncStream<Void>.makeStream()
    defer { releaseCore.finish() }
    core.handlers["startDictation"] = { _ in
      for await _ in coreReady { break }
      return Data("{}".utf8)
    }
    let first = Data([1, 2, 3, 4])
    let second = Data([5, 6, 7, 8])
    core.handlers["finishDictation"] = { _ in
      XCTAssertEqual(core.fedPCM.map(\.data), [first, second])
      return Data(#"{"text":"测试"}"#.utf8)
    }
    let voice = VoiceSessionUseCase(
      core: core, mailbox: MockVoiceMailboxPort(), liveness: MockHostLivenessPort(),
      audio: audio, speech: MockNativeSpeechPort(), stagedAudio: MockStagedAudioPort()
    )
    let intent = KeyboardVoiceIntent(mode: .dictation, inputTarget: InputTarget(documentIdentifier: "test"))
    await voice.startSession(intent: intent)
    XCTAssertEqual(voice.phase, .recording)
    audio.capturedOnPCM?(first)
    audio.capturedOnPCM?(second)
    XCTAssertTrue(core.fedPCM.isEmpty)

    let finish = Task { await voice.finishSession() }
    // `finishSession` releases hardware while Core is still gated.
    for _ in 0..<20 where audio.stopCount == 0 { try await Task.sleep(for: .milliseconds(5)) }
    XCTAssertEqual(audio.stopCount, 1)
    releaseCore.yield(())
    await finish.value
    XCTAssertEqual(voice.lastOutcome?.bestText, "测试")
  }

  @MainActor
  func testHostStartsNewMicWhileWaitingForPreviousCoreCancellation() async throws {
    let core = MockCoreControlPort()
    let audio = MockAudioRuntimePort()
    let (cancelGate, releaseCancel) = AsyncStream<Void>.makeStream()
    defer { releaseCancel.finish() }
    core.handlers["cancelDictation"] = { _ in
      for await _ in cancelGate { break }
      return Data("{}".utf8)
    }
    let voice = VoiceSessionUseCase(
      core: core, mailbox: MockVoiceMailboxPort(), liveness: MockHostLivenessPort(),
      audio: audio, speech: MockNativeSpeechPort(), stagedAudio: MockStagedAudioPort()
    )
    let target = InputTarget(documentIdentifier: "test")
    let previous = KeyboardVoiceIntent(mode: .dictation, inputTarget: target)
    await voice.startSession(intent: previous)
    await voice.cancelSession()
    let next = KeyboardVoiceIntent(mode: .dictation, inputTarget: target)
    await voice.startSession(intent: next)
    XCTAssertEqual(voice.phase, .recording)
    XCTAssertEqual(audio.startCount, 2)
    XCTAssertFalse(core.calls.contains { $0.payload["session"] as? String == next.sessionID.uuidString.lowercased() })
    releaseCancel.finish()
    await voice.cancelSession()
  }

  @MainActor
  func testHostVoiceUseCaseAutoRecoversStaleOrphanedRecordingAndHandlesCaptureInterruption() async throws {
    let tempDir = try Self.makeTempDir("orphan-recovery")
    defer { try? FileManager.default.removeItem(at: tempDir) }

    let core = MockCoreControlPort()
    let mailbox = MockVoiceMailboxPort()
    let liveness = MockHostLivenessPort()
    let audio = MockAudioRuntimePort()
    audio.isPiPActive = true
    let speech = MockNativeSpeechPort()
    let stagedAudio = MockStagedAudioPort()
    let voice = VoiceSessionUseCase(
      core: core,
      mailbox: mailbox,
      liveness: liveness,
      audio: audio,
      speech: speech,
      stagedAudio: stagedAudio
    )

    let staleSessionID = UUID()
    let target = InputTarget(documentIdentifier: "doc-1", beforeHash: "a", afterHash: "b")
    await voice.handleIPCCommand(
      VoiceIPCCommand(
        action: .startPiP,
        intent: KeyboardVoiceIntent(
          sessionID: staleSessionID,
          mode: .dictation,
          stylePackID: "builtin.raw",
          inputTarget: target
        )
      )
    )
    XCTAssertEqual(voice.phase, .recording)
    XCTAssertEqual(voice.activeSessionID, staleSessionID)

    // Simulate keyboard being Jetsam'd before sending `.cancel`, then reopened with a NEW `.startPiP`.
    let freshSessionID = UUID()
    await voice.handleIPCCommand(
      VoiceIPCCommand(
        action: .startPiP,
        intent: KeyboardVoiceIntent(
          sessionID: freshSessionID,
          mode: .dictation,
          stylePackID: "builtin.raw",
          inputTarget: target
        )
      )
    )
    XCTAssertEqual(voice.phase, .recording, "New session must auto-cancel stale orphaned recording instead of rejecting")
    XCTAssertEqual(voice.activeSessionID, freshSessionID)

    // Simulate audio route disconnect / hardware interruption while recording.
    await voice.handleCaptureInterrupted("音频输入设备已断开，请重试。")
    XCTAssertEqual(voice.phase, .failed("音频输入设备已断开，请重试。"))
    XCTAssertEqual(mailbox.hostStatuses.last?.phase, .failed("音频输入设备已断开，请重试。"))
  }

  @MainActor
  func testAllDisabledCapabilitiesBlockKeyboardVoiceWithoutAppleFallback() async throws {
    let tempDir = try Self.makeTempDir("all-disabled-kb")
    defer { try? FileManager.default.removeItem(at: tempDir) }

    let mailbox = try Mailbox(url: tempDir.appendingPathComponent("mailbox.sqlite3"))
    defer { mailbox.close(checkpoint: false) }
    try mailbox.writePreferences(KeyboardPreferences(captureStrategy: .automatic))

    let disabled = KeyboardVoiceCapabilities(
      activeProviderID: "",
      activeProviderTitle: "",
      isLocalProvider: false,
      canPolish: false,
      canTranslate: false,
      activeStyleID: "builtin.raw",
      activeStyleTitle: "原文",
      availableStyles: [KeyboardStyleOption(id: "builtin.raw", title: "原文")],
      defaultTranslationLanguage: "English",
      translationTargets: ["English"],
      autoPolishEnabled: false
    )
    try mailbox.writeCapabilities(disabled)

    let capture = CountingMockAudioCapturePort(stagedDir: tempDir)
    let liveness = ToggleableMockLiveness()
    liveness.isHot = false
    let context = RecordingMockKeyboardContext(hostBundleHint: "com.apple.mobilesafari", trackContext: true)
    let opener = RecordingMockURLOpener()
    let transcriber = MockKeyboardSpeechTranscriber(result: "不应触发本地识别")

    let suiteName = "openless.disabled.kb.\(UUID().uuidString)"
    let defaults = try XCTUnwrap(UserDefaults(suiteName: suiteName))
    defer { defaults.removePersistentDomain(forName: suiteName) }

    let coordinator = KeyboardVoiceCoordinator(
      mailboxProvider: { mailbox },
      livenessProvider: { liveness },
      capturePort: capture,
      localTranscriber: transcriber,
      appGroupIdentifierProvider: { "group.openless.test" },
      defaults: defaults
    )
    coordinator.contextProvider = context
    coordinator.urlOpener = opener
    coordinator.refreshSharedState()

    XCTAssertEqual(coordinator.capabilities.activeProviderID, "")
    XCTAssertFalse(coordinator.capabilities.isLocalProvider)

    await coordinator.startVoice(mode: .dictation, targetLanguage: nil)
    let startCount = await capture.startCount
    let transcribeCount = await transcriber.callCount
    XCTAssertEqual(startCount, 0)
    XCTAssertEqual(transcribeCount, 0)
    XCTAssertTrue(opener.openedURLs.isEmpty)
    XCTAssertEqual(coordinator.phase, .failed("请先在主应用中启用语音识别服务"))
  }
}

// MARK: - Test Doubles

private actor CountingMockAudioCapturePort: AudioCapturePort {
  let stagedDir: URL
  private(set) var startCount = 0
  private(set) var teardownCount = 0
  private(set) var currentlyActiveCount = 0
  private var activeSession: UUID?
  private var beforeStart: (@Sendable () async -> Void)?

  init(stagedDir: URL) {
    self.stagedDir = stagedDir
  }

  var isAvailable: Bool { true }

  func setBeforeStart(_ beforeStart: @escaping @Sendable () async -> Void) {
    self.beforeStart = beforeStart
  }

  func start(
    sessionID: UUID,
    onPCM: @escaping @Sendable (Data) -> Void,
    onLevel: @escaping @Sendable (Float) -> Void,
    onElapsed: @escaping @Sendable (TimeInterval) -> Void,
    onFailure: @escaping @Sendable (String) -> Void
  ) async throws {
    if let beforeStart {
      await beforeStart()
    }
    startCount += 1
    currentlyActiveCount += 1
    activeSession = sessionID
    let sampleChunk = Data(repeating: 0x05, count: 6400)
    onPCM(sampleChunk)
    onLevel(0.25)
    onElapsed(0.2)
  }

  func stopAndDrain() async -> URL? {
    guard let sessionID = activeSession else { return nil }
    activeSession = nil
    currentlyActiveCount = max(0, currentlyActiveCount - 1)
    teardownCount += 1
    guard let writer = try? StreamingStagedAudio.makeWriter(in: stagedDir, sessionID: sessionID) else {
      return nil
    }
    try? writer.append(Data(repeating: 0x05, count: 6400))
    return try? writer.finish().fileURL
  }

  func cancel() async {
    if activeSession != nil {
      activeSession = nil
      currentlyActiveCount = max(0, currentlyActiveCount - 1)
      teardownCount += 1
    }
  }

  func cancel(sessionID: UUID) async {
    if activeSession == sessionID { await cancel() }
  }
}

@MainActor
private final class RecordingMockURLOpener: KeyboardVoiceURLOpening {
  var openedURLs: [URL] = []
  var shouldSucceed: Bool = true
  func openVoiceURL(_ url: URL) async -> Bool {
    openedURLs.append(url)
    return shouldSucceed
  }
}

private actor MockKeyboardSpeechTranscriber: KeyboardSpeechTranscribing {
  let available: Bool
  let result: String
  let observeActiveWebViews: (@Sendable () async -> Int)?
  private(set) var callCount = 0
  private(set) var lastPCMURL: URL?
  private(set) var observedActiveWebViews: Int?

  init(
    available: Bool = true,
    result: String,
    observeActiveWebViews: (@Sendable () async -> Int)? = nil
  ) {
    self.available = available
    self.result = result
    self.observeActiveWebViews = observeActiveWebViews
  }

  func isAvailable(localeIdentifier: String) async -> Bool {
    available
  }

  func transcribeStagedPCM(at pcmURL: URL, localeIdentifier: String) async throws -> String {
    callCount += 1
    lastPCMURL = pcmURL
    if let observeActiveWebViews {
      observedActiveWebViews = await observeActiveWebViews()
    }
    return result
  }
}
