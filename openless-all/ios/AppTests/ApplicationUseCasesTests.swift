import Foundation
import OpenLessShared
import Testing
import os
@testable import OpenLess

@MainActor struct ApplicationUseCasesTests {
  final class MockCore: CoreControlPort {
    var actions: [String] = []
    var respond: @MainActor ([String: Any]) async throws -> Data = { _ in Data("{}".utf8) }
    func control(_ action: [String: Any]) async throws -> Data {
      actions.append(action["action"] as? String ?? "")
      return try await respond(action)
    }
  }
  final class MockMailbox: VoiceMailboxPort {
    var capabilities: KeyboardVoiceCapabilities?
    var publications: [KeyboardVoiceCapabilities] = []
    var snapshots: [VoiceHostSnapshot] = []
    var insertions: [InsertionRequest] = []
    var providerRuntime: ProviderRuntimeSummary?
    func currentCapabilities() throws -> KeyboardVoiceCapabilities? { capabilities }
    func publishProviderRuntime(_ value: ProviderRuntimeSummary) throws { providerRuntime = value }
    func publishCapabilities(_ value: KeyboardVoiceCapabilities) throws {
      capabilities = value; publications.append(value)
    }
    func publishVoice(_ value: VoiceHostSnapshot) throws { snapshots.append(value) }
    func storeInsertion(_ insertion: InsertionRequest) throws { insertions.append(insertion) }
  }
  final class MockSpeech: SpeechPreparationPort {
    var invalidations = 0
    func invalidatePreparation() async { invalidations += 1 }
  }
  final class MockJournal: ContentDeletionJournalPort {
    var deletions: [DeferredContentDeletion] = []
    func load() throws -> [DeferredContentDeletion] { deletions }
    func save(_ value: [DeferredContentDeletion]) throws { deletions = value }
  }
  final class MockIdentityCache: AccountIdentityCachePort {
    var status: AccountStatus?
    func load() -> AccountStatus? { status }
    func save(_ status: AccountStatus) { self.status = status }
    func clear() { status = nil }
  }
  final class MockAudio: AudioRuntimePort {
    var isAvailable = true
    var isKeepAliveActive = false
    var starts = 0
    var stops = 0
    var cancels = 0
    var phase: VoicePhase = .inactive
    func armKeepAlive() { isKeepAliveActive = true }
    func start(onPCM: @escaping @Sendable (Data) -> Void) async throws {
      starts += 1; onPCM(Data([1, 0, 2, 0]))
    }
    func stopAndDrain() async { stops += 1 }
    func cancel() async { cancels += 1 }
    func display(_ phase: VoicePhase) { self.phase = phase }
  }
  final class MockProcessing: VoiceProcessingPort {
    var onProgress: (@MainActor @Sendable (Float, UInt64, String) -> Void)?
    var onFailure: (@MainActor @Sendable (Error) -> Void)?
    var intent: KeyboardVoiceIntent?
    var begins = 0
    var finishes = 0
    var result = "润色后的结果"
    var beforeFinish: (() -> Void)?
    nonisolated let pcm = OSAllocatedUnfairLock<Data>(initialState: Data())
    func begin(sessionID: UUID, intent: KeyboardVoiceIntent) async throws { begins += 1; self.intent = intent }
    nonisolated func append(_ data: Data, sessionID: UUID) -> Bool { pcm.withLock { $0.append(data) }; return true }
    func finish(sessionID: UUID) async throws -> String { finishes += 1; beforeFinish?(); return result }
    func transcript(_ text: String, sessionID: UUID, intent: KeyboardVoiceIntent) async throws -> String {
      self.intent = intent; return result
    }
    func cancel(sessionID: UUID) async {}
  }
  func json(_ value: Any) throws -> Data { try JSONSerialization.data(withJSONObject: value) }
  func target() -> InputTarget { InputTarget(keyboardID: UUID(), documentID: UUID(), revision: 1) }
  func capabilities() -> KeyboardVoiceCapabilities {
    KeyboardVoiceCapabilities(revision: UUID(), sourceLanguage: "auto",
      translationTargets: [KeyboardVoiceOption(id: "en", title: "English")],
      styles: [KeyboardVoiceOption(id: "builtin.raw", title: "原文"), KeyboardVoiceOption(id: "polish", title: "润色")],
      canTranslate: true, canHelpWrite: false)
  }

  @Test func everyProviderKindInvalidatesAndPublishesBeforeReturning() async throws {
    let core = MockCore(), mailbox = MockMailbox(), speech = MockSpeech()
    core.respond = { action in
      switch action["action"] as? String {
      case "capabilitySnapshot": return try json([
        "developerMode": false,
        "llm": ["canAttemptPolish": true, "canAttemptTranslation": true, "canAttemptHelpWrite": true],
        "translation": ["targetLanguages": ["en"], "effectiveTargetLanguages": ["en"], "workingLanguages": ["zh"]]
      ])
      case "styleLibrary": return try json([
        "packs": [["id": "builtin.raw", "name": "原文", "enabled": true],
                  ["id": "polish", "name": "润色", "enabled": true]], "activeStylePackId": "polish"
      ])
      case "snapshot": return try json([
        "developerMode": false, "preferences": ["pipelineMode": "standard", "multimodalPipelineEnabled": false],
        "polishEnabled": true, "channels": ["asr": [], "llm": []],
        "active": ["asr": "cloud", "llm": "llm", "omni": "omni"],
        "providerDescriptors": [], "omniConfigurations": [],
        "credentialsStatus": ["asrConfigured": true, "llmConfigured": true, "omniConfigured": true]
      ])
      default: return try json(["ok": true])
      }
    }
    let model = ProviderConfigUseCase(core: core, mailbox: mailbox, speech: speech)
    for kind in [ProviderConfigUseCase.Kind.asr, .llm, .omni] {
      try await model.switchProvider(kind, channelID: "new-provider")
    }
    #expect(speech.invalidations == 3)
    #expect(mailbox.publications.count == 3)
    #expect(Set(mailbox.publications.map(\.revision)).count == 3)
    #expect(mailbox.capabilities?.canTranslate == true)
    #expect(mailbox.capabilities?.styles.contains(where: { $0.id == "polish" }) == true)
    #expect(core.actions.filter { $0 == "setActive" }.count == 3)
    #expect(mailbox.providerRuntime?.revision == mailbox.capabilities?.revision)
  }

  @Test func contentChannelsDoNotShareLoadingOrErrors() async throws {
    let core = MockCore(), journal = MockJournal()
    core.respond = { action in
      switch action["action"] as? String {
      case "marketplaceList": throw DeveloperError.rejected("market unavailable")
      case "translationConfiguration": throw DeveloperError.rejected("translation unavailable")
      case "styleLibrary": return try json([
        "packs": [], "activeStylePackId": "builtin.raw",
        "archive": ["format": "zip", "maxCompressedBytes": 1024, "stagingDirectory": "staging"],
        "editorSupported": false, "updateSupported": false, "repeatImportBehavior": "replace"
      ])
      default: return try json(["history": [], "activity": []])
      }
    }
    let model = try ContentLibraryUseCase(core: core, journal: journal)
    await model.refreshMarket()
    #expect(model.marketState.state.error == "market unavailable")
    #expect(model.installedStylesState.state.error == nil)
    #expect(model.translationState.state.error == nil)
    await model.refreshInstalledStyles()
    await model.refreshTranslation()
    #expect(model.installedStylesState.state.value?.packs.isEmpty == true)
    #expect(model.installedStylesState.state.error == nil)
    #expect(model.translationState.state.error == "translation unavailable")
    #expect(!model.marketState.state.isLoading && !model.installedStylesState.state.isLoading)
    #expect(!model.translationState.state.isLoading)
  }

  @Test func forcedRefreshCannotBeOverwrittenByCancelledInitialRequest() async throws {
    let channel = ApplicationStateChannel<Int>()
    var continuation: CheckedContinuation<Int, Never>?
    let first = Task { await channel.load { await withCheckedContinuation { continuation = $0 } } }
    for _ in 0..<20 where continuation == nil { await Task.yield() }
    let waiter = try #require(continuation)
    await channel.load { 2 }
    waiter.resume(returning: 1)
    await first.value
    #expect(channel.state.value == 2)
    #expect(!channel.state.isLoading)
    #expect(channel.state.error == nil)
  }

  @Test func deferredDeletionCanUndoAndFlushSurvivesARefresh() async throws {
    let core = MockCore(), journal = MockJournal()
    let model = try ContentLibraryUseCase(core: core, journal: journal)
    let undo = try model.deferDeletion(.history, entryID: "undo", undoSeconds: 60)
    try model.undoDeletion(undo)
    _ = try model.deferDeletion(.vocabulary, entryID: "remove", undoSeconds: 60)
    #expect(journal.deletions.count == 1)
    try await model.flushPendingDeletions()
    #expect(core.actions == ["removeVocabulary"])
    #expect(journal.deletions.isEmpty)
  }

  @Test func accountHasNoIdlePollingAndKeepsVerifiedIdentityOffline() async throws {
    let core = MockCore(), cache = MockIdentityCache()
    cache.status = try JSONDecoder().decode(AccountStatus.self, from: json([
      "schemaVersion": 1, "authState": "signed_in", "identityState": "verified_login_only",
      "account": ["githubID": NSNull(), "login": "verified-user"], "capabilities": NSNull(),
      "sync": ["available": false, "reason": "sync_scope_unavailable", "allowedDocuments": []]
    ]))
    core.respond = { _ in throw DeveloperError.unavailable }
    let model = AccountSyncUseCase(core: core, cache: cache)
    #expect(!model.isPolling)
    #expect(core.actions.isEmpty)
    await model.load()
    #expect(model.status?.profileLogin == "verified-user")
    #expect(model.isOffline)
    #expect(!model.isPolling && model.flow == nil)
    #expect(core.actions == ["accountSync"])
  }

  @Test func firstPCMStartupRebuildsOnceAndCleansUpOnFinalFailure() async throws {
    var attempts = 0, cleanups = 0, rebuilds = 0
    try await PCMStartupRecovery.run(operation: {
      attempts += 1
      if attempts == 1 { throw ApplicationFailure.invalidAudio }
    }, cleanup: { cleanups += 1 }, rebuild: { rebuilds += 1 })
    #expect(attempts == 2 && cleanups == 1 && rebuilds == 1)
    attempts = 0; cleanups = 0; rebuilds = 0
    do {
      try await PCMStartupRecovery.run(operation: {
        attempts += 1; throw ApplicationFailure.invalidAudio
      }, cleanup: { cleanups += 1 }, rebuild: { rebuilds += 1 })
      Issue.record("A zero-frame engine must fail after its single rebuild")
    } catch {}
    #expect(attempts == 2 && cleanups == 2 && rebuilds == 1)
  }

  @Test func cancellingDeviceFlowImmediatelyStopsItsOnlyScheduledPoll() async throws {
    let core = MockCore(), cache = MockIdentityCache()
    var commands: [String] = []
    core.respond = { action in
      let request = try #require(action["request"] as? [String: Any])
      let command = try #require(request["command"] as? String)
      commands.append(command)
      if command == "beginSignIn" {
        return try json(["authorizationSessionID": UUID().uuidString.lowercased(), "userCode": "ABCD-EFGH",
          "verificationURL": AccountAuthorization.trustedVerificationURL, "expiresIn": 30, "interval": 5])
      }
      return try json(["cancelled": true])
    }
    let model = AccountSyncUseCase(core: core, cache: cache)
    try await model.beginSignIn()
    #expect(model.isPolling && model.flow != nil)
    try await model.cancelSignIn()
    #expect(!model.isPolling && model.flow == nil)
    #expect(commands == ["beginSignIn", "cancelSignIn"])
  }

  @Test func vocabularyDedupIsCaseInsensitiveAcrossUnfilteredPages() async throws {
    let core = MockCore(), journal = MockJournal()
    core.respond = { _ in
      try json(["entries": [["id": "existing", "phrase": "OpenLess", "enabled": true,
        "hits": 0, "createdAt": "2026-12-03", "source": "manual"]], "total": 1])
    }
    let model = try ContentLibraryUseCase(core: core, journal: journal)
    do {
      try await model.saveVocabulary(phrase: " openless ")
      Issue.record("A case-insensitive duplicate must not be saved")
    } catch {}
    #expect(core.actions == ["vocabulary"])
  }

  @Test func hostRecordingReleasesHardwareBeforePolishAndInsertsOnce() async {
    let audio = MockAudio(), processor = MockProcessing(), mailbox = MockMailbox()
    mailbox.capabilities = capabilities()
    let model = VoiceSessionUseCase(audio: audio, processing: processor, mailbox: mailbox)
    let id = UUID(), target = target()
    let start = VoiceIPCCommand(action: .start, sessionID: id, target: target,
      intent: KeyboardVoiceIntent(stylePackID: "polish"))
    await model.handle(start)
    #expect(model.snapshot.captureReady && audio.starts == 1)
    processor.beforeFinish = { #expect(audio.stops == 1) }
    let stop = VoiceIPCCommand(action: .stop, sessionID: id)
    await model.handle(stop)
    await model.handle(stop)
    #expect(processor.finishes == 1)
    #expect(mailbox.insertions.count == 1)
    #expect(mailbox.insertions.first?.text == "润色后的结果")
    #expect(mailbox.insertions.first?.target == target)
    #expect(audio.isKeepAliveActive)
  }

  @Test func stagedWebAudioUsesSameTranslationPipelineWithoutOpeningMicrophone() async {
    let audio = MockAudio(), processor = MockProcessing(), mailbox = MockMailbox()
    mailbox.capabilities = capabilities()
    processor.result = "Translated and polished"
    let model = VoiceSessionUseCase(audio: audio, processing: processor, mailbox: mailbox)
    let id = UUID()
    let intent = KeyboardVoiceIntent(kind: .translation, targetLanguage: "en", stylePackID: "polish")
    await model.handle(VoiceIPCCommand(action: .processTranscript, sessionID: id, target: target(), intent: intent),
      stagedPCM: Data([1, 0, 2, 0]))
    #expect(audio.starts == 0)
    #expect(processor.intent == intent)
    #expect(processor.pcm.withLock { $0.count } == 4)
    #expect(mailbox.insertions.first?.text == "Translated and polished")
  }
}
