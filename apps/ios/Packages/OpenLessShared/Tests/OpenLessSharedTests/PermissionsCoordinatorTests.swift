import Foundation
import Testing
@testable import OpenLessShared

private enum MockPermissionError: Error, Equatable {
  case transientFailure
}

/// Thread-safe, zero-TCC mock probe for deterministic verification of `PermissionCoordinator`.
private final class MockPermissionProbe: PermissionProbing, @unchecked Sendable {
  private let lock = NSLock()

  private var micStatus: SystemPermissionStatus
  private var speechStatus: SystemPermissionStatus
  private var appGroupStatus: AppGroupReachability
  private var keyboardStatusReport: KeyboardExtensionStatus?

  private(set) var micQueryCount = 0
  private(set) var micRequestCount = 0
  private(set) var speechQueryCount = 0
  private(set) var speechRequestCount = 0
  private(set) var appGroupQueryCount = 0

  private var nextMicHandler: (@Sendable () async throws -> SystemPermissionStatus)?
  private var nextSpeechHandler: (@Sendable () async throws -> SystemPermissionStatus)?

  init(
    mic: SystemPermissionStatus = .notDetermined,
    speech: SystemPermissionStatus = .notDetermined,
    appGroup: AppGroupReachability = .reachable(identifier: "group.test.openless"),
    keyboardReport: KeyboardExtensionStatus? = nil
  ) {
    self.micStatus = mic
    self.speechStatus = speech
    self.appGroupStatus = appGroup
    self.keyboardStatusReport = keyboardReport
  }

  func setMicStatus(_ status: SystemPermissionStatus) {
    lock.lock()
    micStatus = status
    lock.unlock()
  }

  func setSpeechStatus(_ status: SystemPermissionStatus) {
    lock.lock()
    speechStatus = status
    lock.unlock()
  }

  func setAppGroup(_ reachability: AppGroupReachability, keyboardReport: KeyboardExtensionStatus?) {
    lock.lock()
    appGroupStatus = reachability
    keyboardStatusReport = keyboardReport
    lock.unlock()
  }

  func setMicRequestHandler(_ handler: (@Sendable () async throws -> SystemPermissionStatus)?) {
    lock.lock()
    nextMicHandler = handler
    lock.unlock()
  }

  func setSpeechRequestHandler(_ handler: (@Sendable () async throws -> SystemPermissionStatus)?) {
    lock.lock()
    nextSpeechHandler = handler
    lock.unlock()
  }

  func counts() -> (micQuery: Int, micReq: Int, speechQuery: Int, speechReq: Int, appGroupQuery: Int) {
    lock.lock()
    defer { lock.unlock() }
    return (micQueryCount, micRequestCount, speechQueryCount, speechRequestCount, appGroupQueryCount)
  }

  func queryMicrophoneStatus() -> SystemPermissionStatus {
    lock.lock()
    defer { lock.unlock() }
    micQueryCount += 1
    return micStatus
  }

  func requestMicrophoneAuthorization() async throws -> SystemPermissionStatus {
    let (handler, fallback) = lock.withLock { () -> ((@Sendable () async throws -> SystemPermissionStatus)?, SystemPermissionStatus) in
      micRequestCount += 1
      return (nextMicHandler, micStatus)
    }
    if let handler {
      return try await handler()
    }
    return fallback
  }

  func querySpeechRecognitionStatus() -> SystemPermissionStatus {
    lock.withLock {
      speechQueryCount += 1
      return speechStatus
    }
  }

  func requestSpeechRecognitionAuthorization() async throws -> SystemPermissionStatus {
    let (handler, fallback) = lock.withLock { () -> ((@Sendable () async throws -> SystemPermissionStatus)?, SystemPermissionStatus) in
      speechRequestCount += 1
      return (nextSpeechHandler, speechStatus)
    }
    if let handler {
      return try await handler()
    }
    return fallback
  }

  private var readGate: AsyncGate<Void>?

  func suspendNextGroupRead(until gate: AsyncGate<Void>) {
    lock.withLock { readGate = gate }
  }

  func queryAppGroupAndKeyboardReport() async -> (
    appGroup: AppGroupReachability,
    keyboardReport: KeyboardExtensionStatus?
  ) {
    let (group, report, gate) = lock.withLock {
      appGroupQueryCount += 1
      defer { readGate = nil }
      return (appGroupStatus, keyboardStatusReport, readGate)
    }
    if let gate { _ = try? await gate.waitForPromptResult() }
    return (group, report)
  }
}

/// Deterministic async barrier for pausing and releasing mocked permission prompts.
private actor AsyncGate<Value: Sendable> {
  private var arrivedCount = 0
  private var arrivalWaiters: [(target: Int, continuation: CheckedContinuation<Void, Never>)] = []
  private var releaseContinuation: CheckedContinuation<Result<Value, Error>, Never>?
  private var queuedRelease: Result<Value, Error>?

  func waitForPromptResult() async throws -> Value {
    arrivedCount += 1
    let satisfied = arrivalWaiters.filter { arrivedCount >= $0.target }
    arrivalWaiters.removeAll { arrivedCount >= $0.target }
    for waiter in satisfied {
      waiter.continuation.resume()
    }
    if let queued = queuedRelease {
      queuedRelease = nil
      return try queued.get()
    }
    let result = await withCheckedContinuation { (continuation: CheckedContinuation<Result<Value, Error>, Never>) in
      releaseContinuation = continuation
    }
    return try result.get()
  }

  func waitUntilArrived(count: Int = 1) async {
    guard arrivedCount < count else { return }
    await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
      arrivalWaiters.append((count, continuation))
    }
  }

  func resolve(with value: Value) {
    if let continuation = releaseContinuation {
      releaseContinuation = nil
      continuation.resume(returning: .success(value))
    } else {
      queuedRelease = .success(value)
    }
  }

  func fail(with error: Error) {
    if let continuation = releaseContinuation {
      releaseContinuation = nil
      continuation.resume(returning: .failure(error))
    } else {
      queuedRelease = .failure(error)
    }
  }
}

@Suite("iOS Unified Permission Contracts & Coordinator")
struct PermissionsCoordinatorTests {
  @Test("Older App Group reads cannot rewind permissions after a newer refresh")
  func stalePermissionRead() async {
    for cancel in [false, true] {
      let gate = AsyncGate<Void>()
      let old = AppGroupReachability.reachable(identifier: "old")
      let current = AppGroupReachability.reachable(identifier: "current")
      let probe = MockPermissionProbe(mic: .granted, speech: .notDetermined, appGroup: old)
      probe.suspendNextGroupRead(until: gate)
      let coordinator = PermissionCoordinator(probe: probe)
      let slow = Task { await coordinator.refresh() }
      await gate.waitUntilArrived()
      if cancel { slow.cancel() }
      probe.setAppGroup(current, keyboardReport: nil)
      let fresh = await coordinator.refresh()
      await gate.resolve(with: ())
      _ = await slow.value
      #expect(fresh.appGroup == current)
      #expect(await coordinator.snapshot() == fresh)
    }
  }

  @Test("Keyboard reports expire, reject future timestamps and never expire a newer observation")
  func boundedKeyboardConfirmation() async {
    let date = Date(timeIntervalSince1970: 1_800_000_000)
    let container = AppGroupReachability.reachable(identifier: "fixture")
    func report(_ age: TimeInterval) -> KeyboardExtensionStatus {
      KeyboardExtensionStatus(hasFullAccess: true, lastActiveAt: date.addingTimeInterval(-age))
    }
    for age in [-1, KeyboardFullAccessStatus.reportLifetime, 86_400] {
      let stale = KeyboardFullAccessStatus.fromExtensionReport(report(age), appGroup: container, now: date)
      #expect(stale == .unknown)
    }
    let probe = MockPermissionProbe(
      mic: .granted, speech: .notDetermined, appGroup: container, keyboardReport: report(1)
    )
    let coordinator = PermissionCoordinator(probe: probe, clock: { date })
    let initial = await coordinator.refresh()
    #expect(initial.isKeyboardFullAccessConfirmed)
    probe.setAppGroup(container, keyboardReport: report(0))
    let latest = await coordinator.refresh()
    await coordinator.expireKeyboardReport(reportedAt: date.addingTimeInterval(-1))
    #expect(await coordinator.snapshot() == latest)
    await coordinator.expireKeyboardReport(reportedAt: date)
    #expect(await coordinator.snapshot().keyboardFullAccess == .unknown)
  }

  @Test("Read-only keyboard status lookup never initializes a mailbox or repairs a damaged file")
  func readExistingMailbox() throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: dir) }
    let url = dir.appendingPathComponent("mailbox.sqlite3")
    #expect(try Mailbox.readKeyboardExtensionStatus(at: url) == nil)
    #expect(!FileManager.default.fileExists(atPath: dir.path))
    let writer = try Mailbox(url: url)
    let report = KeyboardExtensionStatus(hasFullAccess: true, lastActiveAt: Date(timeIntervalSince1970: 100))
    try writer.writeKeyboardExtensionStatus(report)
    #expect(try Mailbox.readKeyboardExtensionStatus(at: url) == report)
    try writer.set("not a keyboard report", for: KeyboardExtensionStatus.mailboxKey)
    #expect(try Mailbox.readKeyboardExtensionStatus(at: url) == nil)
    writer.close()
    let corrupt = Data("not sqlite".utf8)
    try corrupt.write(to: url)
    #expect(throws: (any Error).self) { try Mailbox.readKeyboardExtensionStatus(at: url) }
    #expect(try Data(contentsOf: url) == corrupt)
  }


  @Test("Read-only queries never trigger permission prompts and skip Apple Speech when not required")
  func queriesNeverPromptAndDistinguishAppleSpeechRequirement() async {
    let probe = MockPermissionProbe(
      mic: .notDetermined,
      speech: .notDetermined,
      appGroup: .reachable(identifier: "group.test.openless"),
      keyboardReport: nil
    )
    let coordinator = PermissionCoordinator(probe: probe, speechRecognitionRequired: false)

    let snap = await coordinator.refresh()
    #expect(snap.microphone == .notDetermined)
    #expect(!snap.isMicrophoneGranted)
    #expect(!snap.isCaptureAuthorized)
    #expect(snap.speechRecognition == .notRequired)
    #expect(snap.isSpeechRecognitionSatisfied)
    #expect(snap.appGroup == .reachable(identifier: "group.test.openless"))
    #expect(snap.keyboardFullAccess == .unknown)
    #expect(!snap.isKeyboardFullAccessConfirmed)

    let counts1 = probe.counts()
    #expect(counts1.micReq == 0)
    #expect(counts1.speechReq == 0)
    #expect(counts1.speechQuery == 0, "Non-Apple Speech engines must not even query SFSpeechRecognizer")

    // Requesting speech recognition while not required returns .notRequired with zero OS prompt.
    let req = try? await coordinator.requestSpeechRecognitionIfRequired()
    #expect(req == .notRequired)
    #expect(probe.counts().speechReq == 0)

    // Switching to Apple Speech queries read-only without prompting.
    let appleSnap = await coordinator.setSpeechRecognitionRequired(true)
    #expect(appleSnap.speechRecognition == .required(.notDetermined))
    #expect(!appleSnap.isSpeechRecognitionSatisfied)
    #expect(probe.counts().speechQuery == 1)
    #expect(probe.counts().speechReq == 0)
  }

  @Test("SpeechRecognitionPolicy requires Apple Speech authorization strictly for apple-speech protocol")
  func speechRecognitionPolicyDistinguishesEngines() {
    #expect(SpeechRecognitionPolicy.requiresAppleSpeechPermission(for: .appleSpeechAnalyzer))
    #expect(!SpeechRecognitionPolicy.requiresAppleSpeechPermission(for: .senseVoice))

    #expect(SpeechRecognitionPolicy.requiresAppleSpeechPermission(activeASRProviderType: "apple-speech", usesOmni: false))
    #expect(!SpeechRecognitionPolicy.requiresAppleSpeechPermission(activeASRProviderType: "ios-sensevoice", usesOmni: false))
    #expect(!SpeechRecognitionPolicy.requiresAppleSpeechPermission(activeASRProviderType: "sensevoice", usesOmni: false))
    #expect(!SpeechRecognitionPolicy.requiresAppleSpeechPermission(activeASRProviderType: "volcengine", usesOmni: false))
    #expect(!SpeechRecognitionPolicy.requiresAppleSpeechPermission(activeASRProviderType: nil, usesOmni: false))
    #expect(!SpeechRecognitionPolicy.requiresAppleSpeechPermission(activeASRProviderType: "", usesOmni: false))
    #expect(!SpeechRecognitionPolicy.requiresAppleSpeechPermission(activeASRProviderType: "apple-speech", usesOmni: true))

    // Legacy ID-only overload remains compatible when no separate protocol field exists.
    #expect(SpeechRecognitionPolicy.requiresAppleSpeechPermission(activeASRProviderID: "apple-speech", usesOmni: false))
    #expect(!SpeechRecognitionPolicy.requiresAppleSpeechPermission(activeASRProviderID: "ios-sensevoice", usesOmni: false))
    #expect(!SpeechRecognitionPolicy.requiresAppleSpeechPermission(activeASRProviderID: "sensevoice", usesOmni: false))
    #expect(!SpeechRecognitionPolicy.requiresAppleSpeechPermission(activeASRProviderID: "openai-asr", usesOmni: false))
    #expect(!SpeechRecognitionPolicy.requiresAppleSpeechPermission(activeASRProviderID: "apple-speech", usesOmni: true))
  }

  @Test("Keyboard Full Access is exclusively extension-reported and strictly separated from App Group reachability")
  func keyboardFullAccessAndAppGroupSeparation() async throws {
    let dir = FileManager.default.temporaryDirectory
      .appendingPathComponent("ol-perm-mailbox-\(UUID().uuidString)", isDirectory: true)
    defer { try? FileManager.default.removeItem(at: dir) }
    let mailbox = try Mailbox(url: dir.appendingPathComponent("mailbox.sqlite3"))
    defer { mailbox.close(checkpoint: false) }

    // 1. Reachable App Group with no extension report -> App Group reachable, keyboard Full Access MUST stay .unknown.
    #expect(try mailbox.keyboardExtensionStatus() == nil)
    let probe = MockPermissionProbe(
      mic: .granted,
      speech: .notDetermined,
      appGroup: .reachable(identifier: "group.test.openless"),
      keyboardReport: try mailbox.keyboardExtensionStatus()
    )
    let coordinator = PermissionCoordinator(probe: probe, speechRecognitionRequired: false)
    let initial = await coordinator.refresh()
    #expect(initial.appGroup.isReachable)
    #expect(initial.keyboardFullAccess == .unknown)
    #expect(!initial.isKeyboardFullAccessConfirmed)

    // 2. Keyboard extension writes explicit Full Access report -> host observes .granted(reportedAt:).
    let reportTime = Date().addingTimeInterval(-2)
    try mailbox.writeKeyboardExtensionStatus(KeyboardExtensionStatus(hasFullAccess: true, lastActiveAt: reportTime))
    let stored = try mailbox.keyboardExtensionStatus()
    #expect(stored == KeyboardExtensionStatus(hasFullAccess: true, lastActiveAt: reportTime))
    probe.setAppGroup(.reachable(identifier: "group.test.openless"), keyboardReport: stored)
    let afterReport = await coordinator.refresh()
    #expect(afterReport.keyboardFullAccess == .granted(reportedAt: reportTime))
    #expect(afterReport.isKeyboardFullAccessConfirmed)

    // 3. Explicit false extension report -> .denied(reportedAt:), never .granted.
    let deniedTime = reportTime.addingTimeInterval(1)
    try mailbox.writeKeyboardExtensionStatus(KeyboardExtensionStatus(hasFullAccess: false, lastActiveAt: deniedTime))
    probe.setAppGroup(.reachable(identifier: "group.test.openless"), keyboardReport: try mailbox.keyboardExtensionStatus())
    let deniedSnap = await coordinator.refresh()
    #expect(deniedSnap.keyboardFullAccess == .denied(reportedAt: deniedTime))
    #expect(!deniedSnap.isKeyboardFullAccessConfirmed)

    // 4. Unreachable App Group MUST force keyboardFullAccess to .unknown even if a report object was passed.
    probe.setAppGroup(.containerMissing(candidates: ["group.test.openless"]), keyboardReport: stored)
    let missingSnap = await coordinator.refresh()
    #expect(!missingSnap.appGroup.isReachable)
    #expect(missingSnap.keyboardFullAccess == .unknown)
    #expect(!missingSnap.isKeyboardFullAccessConfirmed)

    probe.setAppGroup(.storageUnavailable(identifier: "group.test.openless", reason: "locked"), keyboardReport: stored)
    let lockedSnap = await coordinator.refresh()
    #expect(!lockedSnap.appGroup.isReachable)
    #expect(lockedSnap.keyboardFullAccess == .unknown)
  }

  @Test("Concurrent microphone requests coalesce into a single OS prompt and never forge granted while pending")
  func concurrentMicrophoneRequestsCoalesce() async throws {
    let gate = AsyncGate<SystemPermissionStatus>()
    let probe = MockPermissionProbe(mic: .notDetermined)
    probe.setMicRequestHandler {
      let result = try await gate.waitForPromptResult()
      probe.setMicStatus(result)
      return result
    }
    let coordinator = PermissionCoordinator(probe: probe, speechRecognitionRequired: false)

    async let r1 = coordinator.requestMicrophone()
    async let r2 = coordinator.requestMicrophone()
    async let r3 = coordinator.requestMicrophone()
    async let r4 = coordinator.requestMicrophone()
    async let r5 = coordinator.requestMicrophone()

    await gate.waitUntilArrived(count: 1)

    // While pending, snapshot MUST remain .notDetermined and NEVER pretend granted.
    let pendingSnapshot = await coordinator.snapshot()
    #expect(pendingSnapshot.microphone == .notDetermined)
    #expect(!pendingSnapshot.isMicrophoneGranted)
    #expect(!pendingSnapshot.isCaptureAuthorized)
    #expect(probe.counts().micReq == 1)

    await gate.resolve(with: .granted)
    let results = try await [r1, r2, r3, r4, r5]
    #expect(results == Array(repeating: .granted, count: 5))
    #expect(probe.counts().micReq == 1)

    // Subsequent call short-circuits without prompting again.
    let cached = try await coordinator.requestMicrophone()
    #expect(cached == .granted)
    #expect(probe.counts().micReq == 1)
  }

  @Test("Concurrent speech recognition requests coalesce into a single OS prompt and respect denial/restriction")
  func concurrentSpeechRequestsCoalesceAndShortCircuitBlocked() async throws {
    let gate = AsyncGate<SystemPermissionStatus>()
    let probe = MockPermissionProbe(mic: .granted, speech: .notDetermined)
    probe.setSpeechRequestHandler {
      let result = try await gate.waitForPromptResult()
      probe.setSpeechStatus(result)
      return result
    }
    let coordinator = PermissionCoordinator(probe: probe, speechRecognitionRequired: true)

    async let s1 = coordinator.requestSpeechRecognitionIfRequired()
    async let s2 = coordinator.requestSpeechRecognitionIfRequired()
    async let s3 = coordinator.requestSpeechRecognitionIfRequired()

    await gate.waitUntilArrived(count: 1)
    #expect(probe.counts().speechReq == 1)
    #expect(await coordinator.snapshot().speechRecognition == .required(.notDetermined))

    await gate.resolve(with: .denied)
    let results = try await [s1, s2, s3]
    #expect(results == [.required(.denied), .required(.denied), .required(.denied)])
    #expect(probe.counts().speechReq == 1)

    let snap = await coordinator.snapshot()
    #expect(snap.speechRecognition == .required(.denied))
    #expect(!snap.isSpeechRecognitionSatisfied)
    #expect(snap.speechRecognition.requiresSettingsRedirect)

    // Already denied -> subsequent request must NOT re-prompt or fake .granted.
    let afterDenied = try await coordinator.requestSpeechRecognitionIfRequired()
    #expect(afterDenied == .required(.denied))
    #expect(probe.counts().speechReq == 1)

    // Restricted -> subsequent request must NOT prompt or fake .granted.
    probe.setSpeechStatus(.restricted)
    let afterRestricted = try await coordinator.requestSpeechRecognitionIfRequired()
    #expect(afterRestricted == .required(.restricted))
    #expect(probe.counts().speechReq == 1)
  }

  @Test("Cancelling one coalesced waiter exits immediately without aborting sibling waiters")
  func cancellationOfOneWaiterPreservesSiblingWaiter() async throws {
    let gate = AsyncGate<SystemPermissionStatus>()
    let probe = MockPermissionProbe(mic: .notDetermined)
    probe.setMicRequestHandler {
      let result = try await gate.waitForPromptResult()
      probe.setMicStatus(result)
      return result
    }
    let coordinator = PermissionCoordinator(probe: probe, speechRecognitionRequired: false)

    let callerA = Task { try await coordinator.requestMicrophone() }
    let callerB = Task { try await coordinator.requestMicrophone() }

    await gate.waitUntilArrived(count: 1)
    #expect(probe.counts().micReq == 1)

    callerA.cancel()
    do {
      _ = try await callerA.value
      Issue.record("Expected callerA to throw CancellationError")
    } catch is CancellationError {
      // Expected immediate cancellation.
    }

    // Sibling waiter B must still receive the real OS resolution.
    await gate.resolve(with: .granted)
    let bResult = try await callerB.value
    #expect(bResult == .granted)
    #expect(probe.counts().micReq == 1)
    #expect(await coordinator.snapshot().isMicrophoneGranted)
  }

  @Test("Pre-cancelled request, sole-caller cancellation, and transient failure all recover cleanly")
  func cancellationAndFailureRecovery() async throws {
    let probe = MockPermissionProbe(mic: .notDetermined)
    let coordinator = PermissionCoordinator(probe: probe, speechRecognitionRequired: false)

    // 1. Pre-cancelled task never starts an OS prompt.
    let barrier = AsyncGate<Void>()
    let preCancelled = Task<SystemPermissionStatus, Error> {
      try await barrier.waitForPromptResult()
      return try await coordinator.requestMicrophone()
    }
    await barrier.waitUntilArrived()
    preCancelled.cancel()
    await barrier.resolve(with: ())
    do {
      _ = try await preCancelled.value
      Issue.record("Expected pre-cancelled task to throw CancellationError")
    } catch is CancellationError {}
    #expect(probe.counts().micReq == 0)

    // 2. Transient request failure never fakes .granted and allows immediate retry.
    probe.setMicRequestHandler {
      throw MockPermissionError.transientFailure
    }
    do {
      _ = try await coordinator.requestMicrophone()
      Issue.record("Expected transientFailure to propagate")
    } catch let error as MockPermissionError {
      #expect(error == .transientFailure)
    }
    #expect(await coordinator.snapshot().microphone == .notDetermined)
    #expect(!(await coordinator.snapshot().isMicrophoneGranted))
    #expect(probe.counts().micReq == 1)

    // 3. Sole caller cancels while OS prompt is unanswered -> prompt resolves .notDetermined -> retry succeeds!
    let gate = AsyncGate<SystemPermissionStatus>()
    probe.setMicRequestHandler {
      try await gate.waitForPromptResult()
    }
    let soleCaller = Task { try await coordinator.requestMicrophone() }
    await gate.waitUntilArrived(count: 1)
    soleCaller.cancel()
    do {
      _ = try await soleCaller.value
      Issue.record("Expected soleCaller to throw CancellationError")
    } catch is CancellationError {}
    // Prompt dismissed without choice -> remains .notDetermined, clears in-flight slot.
    await gate.resolve(with: .notDetermined)
    try await Task.sleep(for: .milliseconds(20))
    #expect(await coordinator.snapshot().microphone == .notDetermined)
    #expect(probe.counts().micReq == 2)

    // 4. Subsequent retry succeeds cleanly.
    probe.setMicRequestHandler {
      probe.setMicStatus(.granted)
      return .granted
    }
    let recovered = try await coordinator.requestMicrophone()
    #expect(recovered == .granted)
    #expect(await coordinator.snapshot().isMicrophoneGranted)
    #expect(probe.counts().micReq == 3)
  }

  @Test("SystemPermissionReconciler never forges granted over denied, restricted, unavailable, or unanswered prompts")
  func reconcilerNeverForgesGranted() {
    #expect(SystemPermissionReconciler.reconcileMicrophoneAfterRequest(callbackGranted: true, rereadStatus: .granted) == .granted)
    #expect(SystemPermissionReconciler.reconcileMicrophoneAfterRequest(callbackGranted: true, rereadStatus: .notDetermined) == .granted)
    #expect(SystemPermissionReconciler.reconcileMicrophoneAfterRequest(callbackGranted: false, rereadStatus: .notDetermined) == .notDetermined)
    #expect(SystemPermissionReconciler.reconcileMicrophoneAfterRequest(callbackGranted: true, rereadStatus: .denied) == .denied)
    #expect(SystemPermissionReconciler.reconcileMicrophoneAfterRequest(callbackGranted: true, rereadStatus: .restricted) == .restricted)
    #expect(SystemPermissionReconciler.reconcileMicrophoneAfterRequest(callbackGranted: true, rereadStatus: .unavailable) == .unavailable)

    #expect(SystemPermissionReconciler.reconcileAfterRequest(reportedStatus: .granted, rereadStatus: .denied) == .denied)
    #expect(SystemPermissionReconciler.reconcileAfterRequest(reportedStatus: .granted, rereadStatus: .restricted) == .restricted)
    #expect(SystemPermissionReconciler.reconcileAfterRequest(reportedStatus: .denied, rereadStatus: .notDetermined) == .denied)
    #expect(SystemPermissionReconciler.reconcileAfterRequest(reportedStatus: .notDetermined, rereadStatus: .notDetermined) == .notDetermined)
    #expect(SystemPermissionReconciler.reconcileAfterRequest(reportedStatus: .notDetermined, rereadStatus: .granted) == .granted)
  }

  @Test("Keyboard extension heartbeat policy blocks writes without Full Access and throttles repeated granted reports")
  func keyboardHeartbeatPolicy() {
    let now = Date(timeIntervalSince1970: 1_760_000_000)
    #expect(!SystemPermissionReconciler.shouldWriteKeyboardExtensionHeartbeat(existing: nil, hasFullAccess: false, now: now))
    #expect(SystemPermissionReconciler.shouldWriteKeyboardExtensionHeartbeat(existing: nil, hasFullAccess: true, now: now))

    let recentGranted = KeyboardExtensionStatus(hasFullAccess: true, lastActiveAt: now.addingTimeInterval(-10))
    #expect(!SystemPermissionReconciler.shouldWriteKeyboardExtensionHeartbeat(existing: recentGranted, hasFullAccess: true, now: now))

    let oldGranted = KeyboardExtensionStatus(hasFullAccess: true, lastActiveAt: now.addingTimeInterval(-65))
    #expect(SystemPermissionReconciler.shouldWriteKeyboardExtensionHeartbeat(existing: oldGranted, hasFullAccess: true, now: now))

    let previousDenied = KeyboardExtensionStatus(hasFullAccess: false, lastActiveAt: now.addingTimeInterval(-5))
    #expect(SystemPermissionReconciler.shouldWriteKeyboardExtensionHeartbeat(existing: previousDenied, hasFullAccess: true, now: now))

    let futureSkew = KeyboardExtensionStatus(hasFullAccess: true, lastActiveAt: now.addingTimeInterval(30))
    #expect(SystemPermissionReconciler.shouldWriteKeyboardExtensionHeartbeat(existing: futureSkew, hasFullAccess: true, now: now))
  }

  @Test("Reactive snapshot stream publishes state transitions automatically without duplicate churn")
  func snapshotStreamPublishesChanges() async {
    let probe = MockPermissionProbe(mic: .notDetermined, speech: .notDetermined)
    let coordinator = PermissionCoordinator(probe: probe, speechRecognitionRequired: false)

    let stream = await coordinator.snapshots()
    var iterator = stream.makeAsyncIterator()

    let first = await iterator.next()
    #expect(first?.microphone == .notDetermined)
    #expect(first?.speechRecognition == .notRequired)

    probe.setMicStatus(.granted)
    _ = await coordinator.refresh()
    let second = await iterator.next()
    #expect(second?.microphone == .granted)

    _ = await coordinator.setSpeechRecognitionRequired(true)
    let third = await iterator.next()
    #expect(third?.speechRecognition == .required(.notDetermined))
  }
}
