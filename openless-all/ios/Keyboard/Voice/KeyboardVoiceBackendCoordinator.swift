import Foundation
import OpenLessShared
import UIKit

@MainActor final class KeyboardVoiceBackendCoordinator {
  private struct Frame {
    let pcm: Data
    let rms: Float
    let elapsed: UInt64
  }

  @MainActor private final class Session {
    let recognizer: (any KeyboardPCMRecognizer)?
    let preferences: KeyboardPreferences
    let onReady: () -> Void
    let onAudioChunk: (Data, Float, UInt64) -> Void
    let onFailure: (VoiceCaptureFailureKind, String) -> Void
    var pending: [Frame] = []
    var recognizerReady = false
    var recognizerError: String?
    var ready = false
    var stopping = false
    var lastDiagnosticElapsed: UInt64 = 0
    var startup: Task<Void, Never>?
    var deadline: Task<Void, Never>?

    init(recognizer: (any KeyboardPCMRecognizer)?, preferences: KeyboardPreferences,
      onReady: @escaping () -> Void, onAudioChunk: @escaping (Data, Float, UInt64) -> Void,
      onFailure: @escaping (VoiceCaptureFailureKind, String) -> Void) {
      self.recognizer = recognizer
      self.preferences = preferences
      self.onReady = onReady
      self.onAudioChunk = onAudioChunk
      self.onFailure = onFailure
    }
  }

  var mailbox: Mailbox?
  var onLocalSpeechProbeFinished: ((KeyboardLanguage, LocalSpeechProbeState) -> Void)?
  private let defaults = UserDefaults.standard
  private let osVersionKey = VoiceCaptureCircuitBreakerState.currentOSVersionKey()
  private let capture = KeyboardWebViewAudioCapture()
  private var active: Session?
  private var probes: [KeyboardLanguage: Task<Void, Never>] = [:]
  private var availability: [KeyboardLanguage: (ready: Bool, checkedAt: Date)] = [:]
  private var probedLanguage: KeyboardLanguage?
  private(set) var localSpeechReady = false

  var isWebKitCircuitBroken: Bool { circuitBreaker().isTripped }

  /// Pre-attaches the hidden WKWebView in `viewDidLoad()` so capture is warm before the user taps mic.
  func attachWebView(to hostView: UIView) {
    capture.attach(to: hostView)
  }

  func localSpeechState(for language: KeyboardLanguage, now: Date = Date()) -> LocalSpeechProbeState {
    if KeyboardBufferSpeechRecognizer.isAvailable(localeIdentifier: language.locale) {
      return .available
    }
    guard #available(iOS 26.0, *) else { return .unavailable }
    if probes[language] != nil { return .probing }
    if let cached = availability[language], now.timeIntervalSince(cached.checkedAt) < 30 {
      return cached.ready ? .available : .unavailable
    }
    return .idle
  }

  func preRoutePlan(preferences: KeyboardPreferences, intent: KeyboardVoiceIntent,
    snapshot: VoiceSnapshot?, hasFullAccess: Bool) -> VoiceCapturePreRoutePlan {
    let hostFresh = snapshot?.isFresh() == true
    let hostPossiblyReachable = snapshot.map {
      $0.backgroundReady || $0.inForeground || $0.updatedAt != .distantPast
    } ?? false
    return VoiceCaptureRouter.preRoutePlan(
      preferredRoute: preferences.voiceCaptureRoute,
      osMajorVersion: ProcessInfo.processInfo.operatingSystemVersion.majorVersion,
      circuitBreaker: circuitBreaker(),
      intent: intent,
      speechState: localSpeechState(for: preferences.language),
      hostFresh: hostFresh,
      hostPossiblyReachable: hostPossiblyReachable,
      hasFullAccess: hasFullAccess
    )
  }

  init(mailbox: Mailbox? = nil) {
    self.mailbox = mailbox
    capture.onAudioChunk = { [weak self] pcm, rms, elapsed in
      self?.consume(Frame(pcm: pcm, rms: rms, elapsed: elapsed))
    }
    capture.onFailure = { [weak self] kind, detail in self?.fail(kind, detail) }
  }

  func probeLocalSpeech(language: KeyboardLanguage) {
    probedLanguage = language
    let currentState = localSpeechState(for: language)
    localSpeechReady = currentState == .available
    guard #available(iOS 26.0, *), currentState == .idle else { return }
    probes[language] = Task { [weak self] in
      let ready = await KeyboardModernSpeechRecognizer.checkAvailability(localeIdentifier: language.locale)
      guard let self, !Task.isCancelled else { return }
      self.availability[language] = (ready, Date())
      self.probes[language] = nil
      let terminal: LocalSpeechProbeState = ready ? .available : .unavailable
      if self.probedLanguage == language { self.localSpeechReady = ready }
      self.onLocalSpeechProbeFinished?(language, terminal)
    }
  }

  func decideRoute(preferences: KeyboardPreferences, intent: KeyboardVoiceIntent,
    snapshot: VoiceSnapshot?, hasFullAccess: Bool) -> VoiceCaptureRouteDecision {
    let breaker = circuitBreaker()
    let raw = intent.kind == .dictation && intent.targetLanguage == nil
      && (intent.stylePackID == nil || intent.stylePackID == "builtin.raw")
    if hasFullAccess, preferences.voiceCaptureRoute == .automatic, !breaker.isTripped, raw {
      probeLocalSpeech(language: preferences.language)
    }
    localSpeechReady = localSpeechState(for: preferences.language) == .available
    // A host is relay-ready only when fresh, idle (not busy), and capable of starting.
    let hostRelayReady = snapshot?.isFresh() == true && snapshot?.canStart == true && snapshot?.phase.isBusy != true
    return VoiceCaptureRouter.decide(.init(preferredRoute: preferences.voiceCaptureRoute,
      osMajorVersion: ProcessInfo.processInfo.operatingSystemVersion.majorVersion,
      circuitBreaker: breaker, intent: intent, localSpeechReady: localSpeechReady,
      hostLive: hostRelayReady, hostBackgroundReady: snapshot?.backgroundReady == true,
      hostInForeground: snapshot?.inForeground == true, hasFullAccess: hasFullAccess))
  }

  /// Called by the keyboard after an automatic WebKit attempt fails for the same gesture.
  func fallbackRoute(preferences: KeyboardPreferences, snapshot: VoiceSnapshot?,
    hasFullAccess: Bool, after failure: VoiceCaptureFailureKind? = nil) -> VoiceCaptureRouteDecision {
    if let failure, preferences.voiceCaptureRoute == .wkWebView || failure == .userDeniedPermission {
      return .unavailable(reason: failure.diagnosticCode)
    }
    var fallback = preferences
    fallback.voiceCaptureRoute = .pip
    return decideRoute(preferences: fallback, intent: .init(), snapshot: snapshot, hasFullAccess: hasFullAccess)
  }

  func startWebViewLocalSession(in hostView: UIView, language: KeyboardLanguage,
    preferences: KeyboardPreferences, onReady: @escaping () -> Void = {},
    onAudioChunk: @escaping (Data, Float, UInt64) -> Void = { _, _, _ in },
    onPartial: @escaping (String) -> Void = { _ in },
    onFailure: @escaping (VoiceCaptureFailureKind, String) -> Void = { _, _ in }) async throws {
    try Task.checkCancellation()
    let recognizer: (any KeyboardPCMRecognizer)?
    if #available(iOS 26.0, *), await KeyboardModernSpeechRecognizer.checkAvailability(localeIdentifier: language.locale) {
      recognizer = KeyboardModernSpeechRecognizer()
    } else if KeyboardBufferSpeechRecognizer.isAvailable(localeIdentifier: language.locale) {
      recognizer = KeyboardBufferSpeechRecognizer()
    } else {
      recognizer = nil
    }
    recognizer?.onPartial = onPartial
    start(in: hostView, language: language, session: Session(recognizer: recognizer, preferences: preferences,
      onReady: onReady, onAudioChunk: onAudioChunk, onFailure: onFailure))
  }

  func startWebViewHostRelaySession(in hostView: UIView, streamID: UUID, language: KeyboardLanguage,
    preferences: KeyboardPreferences, onReady: @escaping () -> Void = {},
    onAudioChunk: @escaping (Data, Float, UInt64) -> Void = { _, _, _ in },
    onFailure: @escaping (VoiceCaptureFailureKind, String) -> Void = { _, _ in }) async throws {
    try Task.checkCancellation()
    guard let directory = mailbox?.externalAudioDirectory else { throw ContractError.unavailable }
    let recognizer = try KeyboardHostPCMRelayRecognizer(baseDirectory: directory, streamID: streamID)
    start(in: hostView, language: language, session: Session(recognizer: recognizer, preferences: preferences,
      onReady: onReady, onAudioChunk: onAudioChunk, onFailure: onFailure))
  }

  private func start(in hostView: UIView, language: KeyboardLanguage, session: Session) {
    cancelWebViewSession()
    active = session
    if session.recognizer == nil { session.recognizerError = KeyboardPCMError.unavailable.localizedDescription }
    session.recognizer?.onFailure = { [weak self, weak session] detail in
      guard let self, let session, self.active === session else { return }
      self.recognizerFailed(session, detail: detail)
    }
    session.startup = Task { [weak self, weak session] in
      guard let session, let recognizer = session.recognizer else { return }
      do {
        try await recognizer.start(language: language)
        guard let self, self.active === session, !Task.isCancelled else { return }
        session.recognizerReady = true
        self.deliverPending(for: session)
      } catch {
        guard let self, self.active === session, !Task.isCancelled else { return }
        self.recognizerFailed(session, detail: error.localizedDescription)
      }
    }
    capture.start(in: hostView)
  }

  private func recognizerFailed(_ session: Session, detail: String) {
    session.recognizerError = detail
    // Give forced WKWebView mode a chance to report a capture-specific failure first.
    if session.ready || !session.pending.isEmpty { fail(.recognizerUnavailable, detail) }
  }

  private func consume(_ frame: Frame) {
    guard let session = active else { return }
    if let error = session.recognizerError { fail(.recognizerUnavailable, error); return }
    if !session.recognizerReady {
      guard session.pending.count < 16 else {
        fail(.recognizerUnavailable, "Speech startup buffer is full"); return
      }
      session.pending.append(frame)
      if session.deadline == nil {
        session.deadline = Task { [weak self, weak session] in
          do { try await Task.sleep(for: .milliseconds(1500)) } catch { return }
          guard let self, let session, self.active === session, !session.recognizerReady else { return }
          self.fail(.recognizerUnavailable, "Speech startup timed out")
        }
      }
      return
    }
    deliver(frame, for: session)
  }

  private func deliverPending(for session: Session) {
    session.deadline?.cancel()
    session.deadline = nil
    let frames = session.pending
    session.pending.removeAll()
    for frame in frames where active === session { deliver(frame, for: session) }
  }

  private func deliver(_ frame: Frame, for session: Session) {
    do { try session.recognizer?.consume(frame.pcm) }
    catch {
      let kind: VoiceCaptureFailureKind = (error as? KeyboardPCMError) == .invalidAudio ? .invalidAudio : .recognizerUnavailable
      fail(kind, error.localizedDescription)
      return
    }
    if !session.ready {
      session.ready = true
      session.lastDiagnosticElapsed = frame.elapsed
      publishDiagnostics(to: mailbox, preferredRoute: session.preferences.voiceCaptureRoute, activeMode: .wkWebView)
      session.onReady()
    } else if frame.elapsed - session.lastDiagnosticElapsed >= 2_000 {
      session.lastDiagnosticElapsed = frame.elapsed
      publishDiagnostics(to: mailbox, preferredRoute: session.preferences.voiceCaptureRoute, activeMode: .wkWebView)
    }
    guard active === session else { return }
    session.onAudioChunk(frame.pcm, frame.rms, frame.elapsed)
  }

  func stopWebViewSession() async -> String? {
    guard let session = active, !session.stopping else { return nil }
    session.stopping = true
    await capture.stopAndDrain()
    guard active === session else { return nil }
    guard session.recognizerReady, let recognizer = session.recognizer else { cancelWebViewSession(); return nil }
    session.deadline?.cancel()
    session.deadline = Task { [weak self, weak session] in
      do { try await Task.sleep(for: .seconds(15)) } catch { return }
      guard let self, let session, self.active === session else { return }
      self.fail(.recognizerUnavailable, "Speech finalization timed out")
    }
    defer { session.deadline?.cancel() }
    do {
      let text = try await recognizer.finish()
      guard active === session else { return nil }
      active = nil
      if session.ready {
        var state = circuitBreaker()
        state.recordSuccess(osVersionKey: osVersionKey)
        save(state)
        publishDiagnostics(to: mailbox, preferredRoute: session.preferences.voiceCaptureRoute, activeMode: .wkWebView)
      }
      return text
    } catch {
      if active === session { fail(.recognizerUnavailable, error.localizedDescription) }
      return nil
    }
  }

  func cancelWebViewSession() {
    cancelWebViewSession(teardown: false)
  }

  private func cancelWebViewSession(teardown: Bool) {
    let previous = active
    active = nil
    if teardown { capture.teardown() }
    else { capture.cancelSession() }
    previous?.startup?.cancel()
    previous?.deadline?.cancel()
    if let recognizer = previous?.recognizer { Task { await recognizer.cancel() } }
    if let previous, previous.ready {
      publishDiagnostics(to: mailbox, preferredRoute: previous.preferences.voiceCaptureRoute, activeMode: .unavailable)
    }
  }

  func handleMemoryWarning() { teardownWebView() }
  func teardownWebView() { cancelWebViewSession(teardown: true) }

  private func fail(_ kind: VoiceCaptureFailureKind, _ detail: String) {
    guard let session = active else { return }
    cancelWebViewSession(teardown: true)
    var state = circuitBreaker()
    state.recordFailure(kind, detail: detail == kind.diagnosticCode ? nil : detail, osVersionKey: osVersionKey)
    save(state)
    publishDiagnostics(to: mailbox, preferredRoute: session.preferences.voiceCaptureRoute, activeMode: .unavailable)
    session.onFailure(kind, detail)
  }

  private func circuitBreaker() -> VoiceCaptureCircuitBreakerState {
    let key = VoiceCaptureCircuitBreakerState.mailboxKey
    let shared = try? mailbox?.value(VoiceCaptureCircuitBreakerState.self, for: key)
    let local = defaults.data(forKey: key).flatMap { try? SharedContract.decode(VoiceCaptureCircuitBreakerState.self, from: $0) }
    let saved = [shared, local].compactMap { $0 }.max(by: { $0.updatedAt < $1.updatedAt })
      ?? VoiceCaptureCircuitBreakerState(osVersionKey: osVersionKey)
    return saved.normalized(for: osVersionKey)
  }

  private func save(_ state: VoiceCaptureCircuitBreakerState) {
    let key = VoiceCaptureCircuitBreakerState.mailboxKey
    if let data = try? SharedContract.encode(state) { defaults.set(data, forKey: key) }
    try? mailbox?.set(state, for: key)
  }

  func currentDiagnostics(preferredRoute: VoiceCaptureRoutePreference, activeMode: VoiceCaptureMode) -> VoiceCaptureDiagnostics {
    let state = circuitBreaker()
    return .init(activeMode: activeMode, preferredRoute: preferredRoute,
      wkWebViewCircuitBroken: state.isTripped, lastFallbackReason: state.lastFallbackReason)
  }

  func publishDiagnostics(to mailbox: Mailbox?, preferredRoute: VoiceCaptureRoutePreference, activeMode: VoiceCaptureMode) {
    do {
      try mailbox?.set(currentDiagnostics(preferredRoute: preferredRoute, activeMode: activeMode),
        for: VoiceCaptureDiagnostics.mailboxKey)
      SharedContainer.post(SharedContainer.commandsNotification)
    } catch { /* Capture can still finish if diagnostic persistence fails. */ }
  }
}
