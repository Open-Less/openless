import Combine
import Foundation
import OpenLessShared

// MARK: - Dependency Ports (Clean Architecture / Testable in OpenLessAppTests)

@MainActor
protocol KeyboardVoiceContextProviding: AnyObject {
  var hasFullAccess: Bool { get }
  func currentInputTarget() -> InputTarget
  func currentInputTarget(includeHostBundle: Bool) -> InputTarget
  func currentBeforeContext() -> String?
  func currentAfterContext() -> String?
  func currentSelectedText() -> String?
  func insertVoiceText(_ text: String)
  func deleteCharactersBackward(_ count: Int)
}

extension KeyboardVoiceContextProviding {
  func currentInputTarget(includeHostBundle: Bool) -> InputTarget {
    currentInputTarget()
  }
}

@MainActor
protocol KeyboardVoiceURLOpening: AnyObject {
  func openVoiceURL(_ url: URL) async -> Bool
}

protocol KeyboardHostLivenessChecking: Sendable {
  func checkFast() -> HostLivenessState
  func probeResponsive(timeout: TimeInterval) async -> HostLivenessState
}

struct LiveHostLivenessAdapter: KeyboardHostLivenessChecking {
  let probe: HostLivenessProbe
  let center: DarwinNotificationCenter

  init(probe: HostLivenessProbe, center: DarwinNotificationCenter = .shared) {
    self.probe = probe
    self.center = center
  }

  func checkFast() -> HostLivenessState {
    probe.checkLiveness()
  }

  func probeResponsive(timeout: TimeInterval) async -> HostLivenessState {
    await probe.probeResponsiveness(timeout: timeout, center: center)
  }
}

// MARK: - KeyboardVoiceCoordinator

/// Clean, unit-testable voice state machine for the OpenLess iOS keyboard extension.
///
/// Complementary Dual-Channel Routing:
/// 1. Sub-20ms `HostLivenessProbe` check determines whether the Main Host App is hot (PiP or foreground).
/// 2. If hot (and strategy allows): routes directly to Host App via `VoiceIPCCommand(.startPiP)`
///    with ZERO `WKWebView` allocation, streaming live levels, elapsed timer, and partial transcript.
/// 3. If not hot (and strategy allows): captures on-demand via `AudioCapturePort` (`WebViewAudioCapture`)
///    into `StreamingStagedAudio`, IMMEDIATELY tears down WebKit on stop, and hands off via
///    `VoiceIPCCommand(.processStagedAudio)` (plus instant URL wake if host is cold — zero 1.35s blind wait).
/// 4. Transactional claim-and-ack insertion via `Mailbox` prevents double-inserts and wrong-field inserts,
///    recording a `KeyboardUndoRecord` for the 1-tap Undo toolbar capsule.
@MainActor
final class KeyboardVoiceCoordinator: ObservableObject {
  enum ActiveChannel: Equatable {
    case none
    case pipHost
    case webView
    case coldHostLaunch
  }

  @Published private(set) var phase: VoicePhase = .idle
  @Published private(set) var activeChannel: ActiveChannel = .none
  @Published private(set) var audioLevel: Float = 0
  @Published private(set) var elapsedSeconds: TimeInterval = 0
  @Published private(set) var partialText: String = ""
  @Published private(set) var statusBanner: String?
  @Published private(set) var capabilities: KeyboardVoiceCapabilities = .defaultLocal
  @Published private(set) var preferences: KeyboardPreferences = KeyboardPreferences()
  @Published private(set) var styleState: KeyboardStyleSelection.State
  @Published private(set) var activeMode: VoiceIntentMode = .dictation
  @Published private(set) var selectedTranslationTarget: String = "English"
  @Published private(set) var undoRecord: KeyboardUndoRecord?

  var onCapabilitiesChanged: ((KeyboardVoiceCapabilities) -> Void)?
  var onPreferencesChanged: ((KeyboardPreferences) -> Void)?
  var onTextInserted: ((String) -> Void)?
  var onPrepareForHeavyVoiceProcessing: (() -> Void)?

  private let mailboxProvider: () -> Mailbox?
  private let sharedMemoryProvider: () -> SharedMemoryVoiceChannel?
  private let livenessProvider: () -> (any KeyboardHostLivenessChecking)?
  private let capturePort: (any AudioCapturePort)?
  private let localTranscriber: (any KeyboardSpeechTranscribing)?
  private let appGroupIdentifierProvider: () -> String?
  private let notificationCenter: DarwinNotificationCenter
  private let defaults: UserDefaults

  weak var contextProvider: (any KeyboardVoiceContextProviding)?
  weak var urlOpener: (any KeyboardVoiceURLOpening)?

  private var activeIntent: KeyboardVoiceIntent?
  private(set) var isSuspended = false
  private var needsPendingInsertionCheck = true
  private var retryDraft: InsertionRequest?
  private var suspendedRecoveryDraft: InsertionRequest?
  /// Session ID of a `polishFailed` draft originated by this exact unbroken foreground keyboard
  /// session. Cleared on deactivation/suspension so restored drafts never gain fake `active`.
  private var liveRecoverySessionID: UUID?
  private var liveCaptureSessionID: UUID?
  private var pendingFinishAfterPrepare = false
  private var lastSyncedDefaultTranslation: String?
  private var pendingLocalOverrideStyleID: String?
  private var pendingLocalOverrideAt: Date?
  private var notificationTokens: [DarwinNotificationToken] = []
  private var statusSyncTask: Task<Void, Never>?
  private var bannerDismissTask: Task<Void, Never>?
  private var timeoutTask: Task<Void, Never>?
  private var hotHostFallbackTask: Task<Void, Never>?
  private var localTranscribeTask: Task<String, Error>?

  private static let livenessProbeTimeout: TimeInterval = 0.045
  private static let processingLivenessRetryTimeout: TimeInterval = 0.180
  /// The fallback only covers commands the host hasn't acknowledged.
  private static let hotHostStartFallbackSeconds: TimeInterval = 2.1
  private static let hostPrepareTimeoutSeconds: TimeInterval = 10.0
  private static let hostProcessingTimeoutSeconds: TimeInterval = 45.0
  private static let bannerAutoClearSeconds: TimeInterval = 3.0

  init(
    mailboxProvider: @escaping () -> Mailbox?,
    sharedMemoryProvider: @escaping () -> SharedMemoryVoiceChannel? = { nil },
    livenessProvider: @escaping () -> (any KeyboardHostLivenessChecking)?,
    capturePort: (any AudioCapturePort)? = nil,
    localTranscriber: (any KeyboardSpeechTranscribing)? = nil,
    appGroupIdentifierProvider: @escaping () -> String?,
    notificationCenter: DarwinNotificationCenter = .shared,
    defaults: UserDefaults = .standard
  ) {
    self.mailboxProvider = mailboxProvider
    self.sharedMemoryProvider = sharedMemoryProvider
    self.livenessProvider = livenessProvider
    self.capturePort = capturePort
    self.localTranscriber = localTranscriber
    self.appGroupIdentifierProvider = appGroupIdentifierProvider
    self.notificationCenter = notificationCenter
    self.defaults = defaults
    self.styleState = KeyboardStyleSelection.loadState(from: defaults)
    self.activeMode = KeyboardStyleSelection.loadMode(from: defaults)
    self.lastSyncedDefaultTranslation = KeyboardStyleSelection.loadLastSyncedDefaultTranslation(from: defaults)
    if let savedTarget = KeyboardStyleSelection.loadTranslationTarget(from: defaults) {
      self.selectedTranslationTarget = savedTarget
    }
  }

  // MARK: - Computed Presentation Helpers

  var isOverlayVisible: Bool {
    phase.isBusy
  }

  var isRecording: Bool {
    phase == .recording
  }

  private var captureStrategy: VoiceCaptureStrategy {
    #if OPENLESS_APPSTORE
    if preferences.captureStrategy == .pipHostOnly { return .webViewOnly }
    #endif
    return preferences.captureStrategy
  }

  var effectiveStyleID: String {
    KeyboardStyleSelection.effectiveStyleID(state: styleState, capabilities: capabilities)
  }

  var effectiveStyleTitle: String {
    KeyboardStyleSelection.resolveEffectiveStyle(state: styleState, capabilities: capabilities).title
  }

  func resolveEffectiveStyle(
    capabilities: KeyboardVoiceCapabilities,
    state: KeyboardStyleSelection.State
  ) -> (id: String, title: String) {
    KeyboardStyleSelection.resolveEffectiveStyle(state: state, capabilities: capabilities)
  }

  var formattedElapsedTime: String {
    VoiceWaveform.formatTimer(seconds: elapsedSeconds)
  }

  var hasValidUndo: Bool {
    guard let undoRecord, let contextProvider else { return false }
    return undoRecord.matches(
      target: contextProvider.currentInputTarget(includeHostBundle: false),
      beforeContext: contextProvider.currentBeforeContext(),
      afterContext: contextProvider.currentAfterContext(),
      selectedText: contextProvider.currentSelectedText()
    )
  }

  // MARK: - Lifecycle & Cross-Process Observation

  func activate() {
    isSuspended = false
    needsPendingInsertionCheck = true
    if let mailbox = mailboxProvider() {
      try? mailbox.recoverUncertainInsertions()
    }
    refreshSharedState()
    startObservingDarwinNotifications()
    if phase.isBusy, let expectedSession = activeIntent?.sessionID {
      startHostStatusSyncLoop()
      if phase == .preparing {
        scheduleTimeout(seconds: Self.hostPrepareTimeoutSeconds, sessionID: expectedSession)
      } else if phase == .processing {
        scheduleTimeout(seconds: Self.hostProcessingTimeoutSeconds, sessionID: expectedSession)
      }
    }
    tryDeliverPendingInsertions()
  }

  /// Synchronously halts mailbox polling and Darwin observers before iOS suspends the extension
  /// (for example while switching to Main App) to prevent `0xDEAD10CC` SQLite file-lock kills.
  func prepareForExtensionSuspension() {
    isSuspended = true
    liveCaptureSessionID = nil
    liveRecoverySessionID = nil
    suspendedRecoveryDraft = nil
    stopObservingDarwinNotifications()
    stopTimers()
    if activeChannel == .none && phase == .preparing {
      resetVoiceState(to: .idle)
    } else if activeChannel == .webView {
      abandonWebViewCapture()
    }
  }

  func deactivate() {
    isSuspended = true
    liveCaptureSessionID = nil
    liveRecoverySessionID = nil
    suspendedRecoveryDraft = nil
    stopObservingDarwinNotifications()
    stopTimers()
    switch activeChannel {
    case .webView:
      abandonWebViewCapture()
    case .pipHost:
      // Keyboard disappeared while Host App was holding the microphone: immediately cancel
      // the active recording so the mic is released and next keyboard open never jumps to Host.
      if phase == .recording || phase == .preparing, let intent = activeIntent {
        if let mailbox = mailboxProvider() {
          let cancelCmd = VoiceIPCCommand(action: .cancel, intent: intent)
          try? mailbox.writeCommand(cancelCmd)
          postDarwin(.voiceCommand)
        }
        resetVoiceState(to: .idle)
      }
    case .coldHostLaunch:
      // Keep `.preparing` intact while intentionally switching to Host App for cold wake;
      // if already actively recording and keyboard is dismissed, cancel and release mic.
      if phase == .recording, let intent = activeIntent {
        if let mailbox = mailboxProvider() {
          let cancelCmd = VoiceIPCCommand(action: .cancel, intent: intent)
          try? mailbox.writeCommand(cancelCmd)
          postDarwin(.voiceCommand)
        }
        resetVoiceState(to: .idle)
      }
    case .none:
      if phase == .preparing {
        resetVoiceState(to: .idle)
      }
    }
  }

  func handleMemoryWarning() {
    if activeChannel == .webView && phase.isBusy {
      abandonWebViewCapture(failure: "系统内存不足，录音已中止")
    } else if !phase.isBusy {
      partialText = ""
      statusBanner = nil
      if activeChannel == .webView {
        let port = capturePort
        Task { await port?.cancel() }
        activeChannel = .none
      }
    }
    if let undoRecord, undoRecord.isExpired() {
      self.undoRecord = nil
    }
  }

  /// Synchronously primes persisted preferences and voice capabilities before the first layout pass
  /// so keyboard total height, Row-4 voice placement, and active style never jump after `viewDidLoad`.
  func preloadSharedStateSynchronously() {
    guard let mailbox = mailboxProvider() else { return }
    if let loadedPreferences = try? mailbox.preferences() {
      preferences = loadedPreferences
    }
    if let loadedCapabilities = try? mailbox.capabilities(), loadedCapabilities.isValid {
      applyCapabilities(loadedCapabilities)
    }
  }

  func refreshSharedState() {
    guard !isSuspended, let mailbox = mailboxProvider() else { return }
    if let loadedPreferences = try? mailbox.preferences() {
      if loadedPreferences != preferences {
        preferences = loadedPreferences
        onPreferencesChanged?(loadedPreferences)
      }
    }
    if let loadedCapabilities = try? mailbox.capabilities(), loadedCapabilities.isValid {
      applyCapabilities(loadedCapabilities)
    }
    if let status = readFastHostStatus(), status.isFresh() {
      reconcileHostStatus(status)
    }
  }

  /// Reads live `VoiceHostStatus` from lock-free 4 KiB `mmap` shared memory (~2 µs, zero SQLite WAL)
  /// with seamless fallback to SQLite `Mailbox` when running in unit tests without `mmap`.
  private func readFastHostStatus() -> VoiceHostStatus? {
    if let shm = sharedMemoryProvider()?.readHostStatus() {
      return shm
    }
    return try? mailboxProvider()?.hostStatus()
  }

  func updateInputLanguage(_ language: KeyboardLanguage) {
    guard preferences.language != language else { return }
    preferences.language = language
    if let mailbox = mailboxProvider() {
      try? mailbox.writePreferences(preferences)
      postDarwin(.preferencesChanged)
    }
  }

  func selectStyle(_ styleID: String) {
    let isRaw = styleID == "builtin.raw"
    styleState = KeyboardStyleSelection.State(
      selectedStyleID: isRaw ? nil : styleID,
      explicitRaw: isRaw,
      lastSyncedAppStyleID: styleState.lastSyncedAppStyleID
    )
    pendingLocalOverrideStyleID = styleID
    pendingLocalOverrideAt = Date()
    KeyboardStyleSelection.saveState(styleState, to: defaults)
    activeMode = .dictation
    KeyboardStyleSelection.saveMode(.dictation, to: defaults)
    publishSelectionOverrideToHost(mode: .dictation, stylePackID: styleID, targetLanguage: nil)
  }

  func selectTranslationTarget(_ targetLanguage: String) {
    guard capabilities.canTranslate else {
      showTransientBanner("请先在主应用中配置翻译模型")
      return
    }
    let trimmed = targetLanguage.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty else { return }
    selectedTranslationTarget = trimmed
    KeyboardStyleSelection.saveTranslationTarget(trimmed, to: defaults)
    activeMode = .translation
    KeyboardStyleSelection.saveMode(.translation, to: defaults)
    publishSelectionOverrideToHost(mode: .translation, stylePackID: nil, targetLanguage: trimmed)
  }

  func setMode(_ mode: VoiceIntentMode) {
    if mode == .translation && !capabilities.canTranslate {
      showTransientBanner("请先在主应用中配置翻译模型")
      return
    }
    activeMode = mode
    KeyboardStyleSelection.saveMode(mode, to: defaults)
    if mode == .translation {
      publishSelectionOverrideToHost(mode: .translation, stylePackID: nil, targetLanguage: selectedTranslationTarget)
    } else {
      publishSelectionOverrideToHost(mode: .dictation, stylePackID: effectiveStyleID, targetLanguage: nil)
    }
  }

  private func publishSelectionOverrideToHost(
    mode: VoiceIntentMode,
    stylePackID: String?,
    targetLanguage: String?
  ) {
    guard let mailbox = mailboxProvider() else { return }
    let override = KeyboardSelectionOverride(
      mode: mode,
      stylePackID: stylePackID,
      targetLanguage: targetLanguage
    )
    try? mailbox.writeKeyboardSelectionOverride(override)
    if let appGroupID = appGroupIdentifierProvider() {
      notificationCenter.post(.preferencesChanged, appGroupIdentifier: appGroupID)
    }
  }

  // MARK: - Primary Voice Actions

  func toggleVoice() {
    switch phase {
    case .idle, .polishFailed, .failed:
      Task { await startVoice(mode: activeMode, targetLanguage: activeMode == .translation ? selectedTranslationTarget : nil) }
    case .recording:
      Task { await finishVoice() }
    case .preparing:
      Task { await cancelVoice() }
    case .processing, .inserting:
      break
    }
  }

  func startVoice(mode: VoiceIntentMode? = nil, targetLanguage: String? = nil) async {
    guard !isSuspended, !phase.isBusy else { return }
    let existingRecoveryDraft: InsertionRequest? = {
      if case .polishFailed(let draft) = phase { return draft }
      return nil
    }()
    guard let contextProvider else { return }
    guard contextProvider.hasFullAccess else {
      failVoiceBeforeStart("请在系统设置中开启完全访问以使用语音输入", preserving: existingRecoveryDraft)
      return
    }
    guard let mailbox = mailboxProvider() else {
      failVoiceBeforeStart(ContractError.unavailable.localizedDescription, preserving: existingRecoveryDraft)
      return
    }
    guard capabilities.hasActiveProvider else {
      failVoiceBeforeStart("请先在主应用中启用语音识别服务", preserving: existingRecoveryDraft)
      return
    }

    let resolvedMode = mode ?? activeMode
    if resolvedMode == .translation && !capabilities.canTranslate {
      failVoiceBeforeStart("请先在主应用中配置翻译模型", preserving: existingRecoveryDraft)
      return
    }
    let resolvedTargetLanguage: String?
    if resolvedMode == .translation {
      let candidate = targetLanguage ?? selectedTranslationTarget
      resolvedTargetLanguage = candidate.isEmpty ? capabilities.defaultTranslationLanguage : candidate
      if let lang = resolvedTargetLanguage {
        selectedTranslationTarget = lang
      }
      activeMode = .translation
    } else {
      resolvedTargetLanguage = nil
      activeMode = .dictation
    }

    let inputTarget = contextProvider.currentInputTarget(includeHostBundle: true)
    let intent = KeyboardVoiceIntent(
      sessionID: UUID(),
      mode: resolvedMode,
      stylePackID: effectiveStyleID,
      targetLanguage: resolvedTargetLanguage,
      inputTarget: inputTarget
    )

    suspendedRecoveryDraft = existingRecoveryDraft
    activeIntent = intent
    liveCaptureSessionID = intent.sessionID
    partialText = ""
    audioLevel = 0
    elapsedSeconds = 0
    statusBanner = nil
    phase = .preparing

    let strategy = captureStrategy
    var hostState: HostLivenessState = strategy == .webViewOnly ? .inactive(nil) : await probeHost(forCapture: true)
    if case .stale(let heartbeat) = hostState, heartbeat.captureReady, isPreparing(intent) {
      hostState = await probeHost(forCapture: true)
    }
    guard isPreparing(intent) else { return }
    let hostHot = hostState.isReadyForInstantCapture

    // Route 1: Hot Host App (PiP / Foreground active) -> Zero WebKit overhead!
    if hostHot && (strategy == .automatic || strategy == .pipHostOnly) {
      startViaHotHost(intent: intent, mailbox: mailbox)
      return
    }

    // Route 2: Zero-jump on-demand WebView capture when host is not hot (or webViewOnly)
    if (strategy == .automatic || strategy == .webViewOnly), let capturePort {
      let available = await capturePort.isAvailable
      guard isPreparing(intent) else { return }
      if available {
        if await startViaWebView(intent: intent, capturePort: capturePort) { return }
        guard isPreparing(intent) else { return }
        // PiP may have finished starting while the keyboard was attempting capture.
        if strategy == .automatic {
          let recoveredHost = await probeHost(forCapture: true)
          guard isPreparing(intent) else { return }
          if recoveredHost.isReadyForInstantCapture {
            startViaHotHost(intent: intent, mailbox: mailbox)
            return
          }
        }
      }
    }

    if strategy == .webViewOnly {
      failVoice("当前无法在键盘内启动免跳转录音，请稍后重试")
      return
    }

    // Route 3: Instant cold Host App handoff (zero 1.35s blind wait!)
    await startViaColdHostLaunch(intent: intent, mailbox: mailbox)
  }

  func finishVoice() async {
    guard phase == .recording || phase == .preparing else { return }
    guard let intent = activeIntent else {
      resetVoiceState(to: .idle)
      return
    }
    if phase == .preparing {
      pendingFinishAfterPrepare = true
      return
    }

    switch activeChannel {
    case .webView:
      phase = .processing
      audioLevel = 0
      stopTimers()

      let stagedURL = await capturePort?.stopAndDrain()
      guard activeIntent?.sessionID == intent.sessionID, phase == .processing else {
        if let stagedURL { StreamingStagedAudio.remove(at: stagedURL) }
        return
      }
      guard let stagedURL else {
        failVoice("未检测到有效语音，请重试")
        return
      }
      onPrepareForHeavyVoiceProcessing?()
      guard let mailbox = mailboxProvider() else {
        StreamingStagedAudio.remove(at: stagedURL)
        failVoice(ContractError.unavailable.localizedDescription)
        return
      }
      guard capabilities.hasActiveProvider else {
        StreamingStagedAudio.remove(at: stagedURL)
        failVoice("请先在主应用中启用语音识别服务")
        return
      }

      var hostState = await probeHost()
      if case .stale = hostState {
        // PiP may be attaching, or its process may have missed the first short ping.
        // Give it one more chance before downgrading a completed recording to local text.
        hostState = await probeHost(timeout: Self.processingLivenessRetryTimeout)
      }
      guard activeIntent?.sessionID == intent.sessionID, phase == .processing else {
        StreamingStagedAudio.remove(at: stagedURL)
        return
      }

      // A responsive host can process staged audio even when its microphone is unavailable.
      if case .alive = hostState {
        handoffStagedAudioToHotHost(stagedURL: stagedURL, intent: intent, mailbox: mailbox)
        return
      }

      let canAutoReturnToHost = KnownHostAppSchemes.returnURL(forHostBundleID: intent.inputTarget.hostBundleHint) != nil
      let needsTranslation = intent.mode == .translation
      let requestedStyleID = intent.stylePackID ?? effectiveStyleID
      let needsStylePolish = intent.mode == .dictation
        && capabilities.canPolish
        && !requestedStyleID.isEmpty
        && requestedStyleID != "builtin.raw"
      let prefersHostPipeline =
        (!capabilities.isLocalProvider || needsTranslation || needsStylePolish)
        && captureStrategy != .webViewOnly
        && canAutoReturnToHost

      if prefersHostPipeline {
        await handoffStagedAudioToColdHost(
          stagedURL: stagedURL,
          intent: intent,
          mailbox: mailbox,
          allowLocalFallback: !needsTranslation
        )
        return
      }

      let fallbackBanner = needsTranslation || needsStylePolish ? "主应用未保活，已暂用本地原文" : nil
      if await tryLocalZeroJumpTranscription(
        stagedURL: stagedURL,
        intent: intent,
        mailbox: mailbox,
        banner: fallbackBanner
      ) {
        return
      }

      // Only wake the cold host if local in-keyboard recognition failed AND we have a verified
      // auto-return URL scheme back to the caller app (preventing stranding in OpenLess).
      if captureStrategy != .webViewOnly && canAutoReturnToHost {
        await handoffStagedAudioToColdHost(
          stagedURL: stagedURL,
          intent: intent,
          mailbox: mailbox,
          allowLocalFallback: false
        )
        return
      }

      StreamingStagedAudio.remove(at: stagedURL)
      failVoice("请先在主应用开启语音识别权限或后台保活")
      return

    case .pipHost, .coldHostLaunch:
      do {
        guard let mailbox = mailboxProvider() else { throw ContractError.unavailable }
        try mailbox.writeCommand(VoiceIPCCommand(action: .stopPiP, intent: intent))
        postDarwin(.voiceCommand)
      } catch {
        showTransientBanner(ContractError.unavailable.localizedDescription)
        return
      }
      phase = .processing
      audioLevel = 0
      scheduleTimeout(seconds: Self.hostProcessingTimeoutSeconds, sessionID: intent.sessionID)

    case .none:
      resetVoiceState(to: .idle)
    }
  }

  func cancelVoice() async {
    await cancelVoice(preserveStagedAudio: false)
  }

  private func cancelVoice(preserveStagedAudio: Bool) async {
    guard phase.isBusy else { return }
    let previousChannel = activeChannel
    let previousIntent = activeIntent
    let restoredDraft = restorableRecoveryDraft()
    resetVoiceState(to: restoredDraft.map(VoicePhase.polishFailed) ?? .idle)

    if previousChannel == .webView, let previousIntent {
      await capturePort?.cancel(sessionID: previousIntent.sessionID)
    }
    if (previousChannel == .pipHost || previousChannel == .coldHostLaunch),
       let previousIntent,
       let mailbox = mailboxProvider()
    {
      try? mailbox.revokePendingInsertions(forSessionID: previousIntent.sessionID)
      let command = VoiceIPCCommand(
        action: .cancel, intent: previousIntent, preserveStagedAudio: preserveStagedAudio ? true : nil
      )
      try? mailbox.writeCommand(command)
      postDarwin(.voiceCommand)
    }
  }

  private func abandonWebViewCapture(failure: String? = nil) {
    let sessionID = activeIntent?.sessionID
    if let failure {
      failVoice(failure)
    } else {
      resetVoiceState(to: .idle)
    }
    if let sessionID, let capturePort {
      Task { await capturePort.cancel(sessionID: sessionID) }
    }
  }

  // MARK: - Transactional Text Insertion & 1-Tap Undo

  /// Fast-path guard for `textDidChange`: performs zero SQLite or KVC work during normal typing
  /// unless an insertion notification arrived or the keyboard just activated.
  @discardableResult
  func tryDeliverPendingInsertionsIfNeeded() -> Bool {
    guard needsPendingInsertionCheck || phase.isBusy else { return false }
    return tryDeliverPendingInsertions()
  }

  @discardableResult
  func tryDeliverPendingInsertions() -> Bool {
    guard !isSuspended, let contextProvider, let mailbox = mailboxProvider() else { return false }
    let currentTarget = contextProvider.currentInputTarget(includeHostBundle: true)

    do {
      let resolution = try mailbox.resolveAndClaimPendingInsertion(
        for: currentTarget,
        sessionID: activeIntent?.sessionID,
        liveSessionID: liveCaptureSessionID ?? liveRecoverySessionID,
        allowSameHostFallback: true
      )
      switch resolution {
      case .claimed(let request):
        insert(request.text, sessionID: request.sessionID, target: currentTarget, using: contextProvider)
        try? mailbox.acknowledgeInsertion(request.id)
        needsPendingInsertionCheck = false
        return true
      case .polishFailed(let draft):
        let isLiveOrigin = liveCaptureSessionID == draft.sessionID || liveRecoverySessionID == draft.sessionID
        liveRecoverySessionID = isLiveOrigin ? draft.sessionID : nil
        resetVoiceState(to: .polishFailed(draft))
        needsPendingInsertionCheck = true
        return true
      case .targetChanged:
        needsPendingInsertionCheck = false
        failVoice("输入框已切换，未插入语音文本")
      case .none:
        if let retryDraft, let intent = activeIntent,
           Date().timeIntervalSince(intent.createdAt) > VoiceIPCCommand.lifetime,
           !isHostProcessing(intent.sessionID),
           let saved = try mailbox.polishDraft(retryDraft.id),
           saved.target.acceptsDelivery(
             to: currentTarget,
             allowReturn: true,
             active: isLiveRecoverySession(for: saved)
           ) {
          resetVoiceState(to: .polishFailed(saved))
          needsPendingInsertionCheck = true
          return true
        }
        if case .polishFailed(let shownDraft) = phase {
          let stillValid = (try? mailbox.polishDraft(shownDraft.id)) != nil
            && shownDraft.target.acceptsDelivery(
              to: currentTarget,
              allowReturn: true,
              active: isLiveRecoverySession(for: shownDraft)
            )
          if stillValid {
            needsPendingInsertionCheck = true
          } else {
            resetVoiceState(to: .idle)
            needsPendingInsertionCheck = false
          }
        } else {
          needsPendingInsertionCheck = false
        }
      case .waitingForOtherHost:
        needsPendingInsertionCheck = false
      }
    } catch {
      // A busy App Group database must not permanently disable the fast path.
      needsPendingInsertionCheck = true
    }
    return false
  }

  private func insert(
    _ text: String, sessionID: UUID, target: InputTarget, using context: any KeyboardVoiceContextProviding
  ) {
    phase = .inserting
    let replaced = !(context.currentSelectedText()?.isEmpty ?? true)
    context.insertVoiceText(text)
    undoRecord = KeyboardUndoRecord(
      sessionID: sessionID, target: target, insertedText: text,
      beforeContextAfterInsertion: context.currentBeforeContext(),
      afterContextAfterInsertion: context.currentAfterContext(),
      replacedSelection: replaced
    )
    onTextInserted?(text)
    resetVoiceState(to: .idle)
  }

  func dismissRecovery() {
    guard case .polishFailed(let draft) = phase else { return }
    if let mailbox = mailboxProvider() {
      try? mailbox.discardInsertion(draft.id)
    }
    needsPendingInsertionCheck = false
    resetVoiceState(to: .idle)
  }

  func insertOriginal() {
    guard !isSuspended, case .polishFailed(let draft) = phase,
          let contextProvider, let mailbox = mailboxProvider() else { return }
    let target = contextProvider.currentInputTarget(includeHostBundle: true)
    let sessionID = isLiveRecoverySession(for: draft) ? draft.sessionID : nil
    do {
      guard let request = try mailbox.claimInsertion(draft.id, target: target, sessionID: sessionID) else {
        if tryDeliverPendingInsertions() { return }
        failVoice("输入框已切换，未插入语音文本")
        return
      }
      insert(request.rawText, sessionID: request.sessionID, target: target, using: contextProvider)
      try? mailbox.acknowledgeInsertion(request.id)
      needsPendingInsertionCheck = false
    } catch {
      showTransientBanner("暂时无法读取原文，请重试")
    }
  }

  func retryPolish() async {
    guard !isSuspended, case .polishFailed(let draft) = phase,
          let original = draft.retryIntent, let mailbox = mailboxProvider(),
          let target = contextProvider?.currentInputTarget(includeHostBundle: true) else { return }
    let isLiveSession = isLiveRecoverySession(for: draft)
    guard draft.target.acceptsDelivery(to: target, allowReturn: true, active: isLiveSession) else {
      resetVoiceState(to: .idle)
      failVoice("输入框已切换，未插入语音文本")
      return
    }
    let intent = KeyboardVoiceIntent(
      mode: original.mode, stylePackID: original.stylePackID,
      targetLanguage: original.targetLanguage, inputTarget: draft.target
    )
    let command = VoiceIPCCommand(action: .retryPolish, intent: intent, retryInsertionID: draft.id)
    retryDraft = draft
    activeIntent = intent
    liveCaptureSessionID = intent.sessionID
    phase = .processing
    let state = await probeHost()
    guard activeIntent?.sessionID == intent.sessionID, !isSuspended else { return }
    do {
      if case .alive = state {
        try mailbox.writeCommand(command)
        activeChannel = .pipHost
        postDarwin(.voiceCommand)
      } else {
        guard KnownHostAppSchemes.returnURL(forHostBundleID: target.hostBundleHint) != nil else {
          failVoice("主应用未运行，原文已保留。可直接插入原文，或打开主应用后重试。")
          return
        }
        let link = VoiceStartDeepLink(sessionID: intent.sessionID, hostBundleID: target.hostBundleHint)
        guard let url = link.makeURL(), let urlOpener else { throw ContractError.unavailable }
        try mailbox.reserveColdLaunchCommand(command)
        activeChannel = .coldHostLaunch
        mailbox.close(checkpoint: false)
        guard await urlOpener.openVoiceURL(url) else { throw ContractError.unavailable }
      }
      guard !isSuspended, activeIntent?.sessionID == intent.sessionID else { return }
      startHostStatusSyncLoop()
      scheduleTimeout(seconds: Self.hostProcessingTimeoutSeconds, sessionID: intent.sessionID)
    } catch {
      guard activeIntent?.sessionID == intent.sessionID else { return }
      clearAbandonedCommandIfMatching(intent.sessionID)
      failVoice("无法通知主应用，请重试")
    }
  }

  @discardableResult
  func performUndo() -> Bool {
    guard let record = undoRecord, let contextProvider else {
      undoRecord = nil
      return false
    }
    guard record.matches(
      target: contextProvider.currentInputTarget(includeHostBundle: false),
      beforeContext: contextProvider.currentBeforeContext(),
      afterContext: contextProvider.currentAfterContext(),
      selectedText: contextProvider.currentSelectedText()
    ) else {
      undoRecord = nil
      return false
    }
    contextProvider.deleteCharactersBackward(record.characterCount)
    undoRecord = nil
    showTransientBanner("已撤销语音输入")
    return true
  }

  func invalidateUndoIfContextChanged() {
    guard let undoRecord, let contextProvider else { return }
    if !undoRecord.matches(
      target: contextProvider.currentInputTarget(includeHostBundle: false),
      beforeContext: contextProvider.currentBeforeContext(),
      afterContext: contextProvider.currentAfterContext(),
      selectedText: contextProvider.currentSelectedText()
    ) {
      self.undoRecord = nil
    }
  }

  // MARK: - Cold Zero-Jump Local Transcription & Staged Audio Handoff

  private func handoffStagedAudioToHotHost(
    stagedURL: URL,
    intent: KeyboardVoiceIntent,
    mailbox: Mailbox
  ) {
    let command = VoiceIPCCommand(
      action: .processStagedAudio,
      intent: intent,
      stagedAudioFilename: stagedURL.lastPathComponent
    )
    do {
      try mailbox.writeCommand(command)
      activeChannel = .pipHost
      postDarwin(.voiceCommand)
    } catch {
      StreamingStagedAudio.remove(at: stagedURL)
      failVoice("发送音频失败，请重试")
      return
    }
    startHostStatusSyncLoop()
    scheduleTimeout(seconds: Self.hostProcessingTimeoutSeconds, sessionID: intent.sessionID)
  }

  private func handoffStagedAudioToColdHost(
    stagedURL: URL,
    intent: KeyboardVoiceIntent,
    mailbox: Mailbox,
    allowLocalFallback: Bool
  ) async {
    let filename = stagedURL.lastPathComponent
    let command = VoiceIPCCommand(
      action: .processStagedAudio,
      intent: intent,
      stagedAudioFilename: filename
    )
    do {
      try mailbox.reserveColdLaunchCommand(command)
      activeChannel = .coldHostLaunch
    } catch {
      if allowLocalFallback,
         await tryLocalZeroJumpTranscription(
           stagedURL: stagedURL,
           intent: intent,
           mailbox: mailbox,
           banner: "已免跳转本地识别上屏"
         )
      {
        return
      }
      StreamingStagedAudio.remove(at: stagedURL)
      if activeIntent?.sessionID == intent.sessionID {
        failVoice("发送音频失败，请重试")
      }
      return
    }

    let deepLink = VoiceStartDeepLink(
      sessionID: intent.sessionID,
      hostBundleID: intent.inputTarget.hostBundleHint,
      documentIdentifier: intent.inputTarget.documentIdentifier,
      mode: intent.mode,
      stylePackID: intent.stylePackID,
      targetLanguage: intent.targetLanguage,
      stagedAudioFilename: filename
    )

    // Release App Group SQLite WAL descriptor BEFORE switching to Main App so RunningBoard
    // never terminates the backgrounded keyboard extension with `0xDEAD10CC`.
    stopTimers()
    mailbox.close(checkpoint: false)

    let opened: Bool
    if let url = deepLink.makeURL(), let urlOpener {
      opened = await urlOpener.openVoiceURL(url)
    } else {
      opened = false
    }

    if !opened {
      guard activeIntent?.sessionID == intent.sessionID, phase == .processing else { return }
      clearAbandonedCommandIfMatching(intent.sessionID)
      activeChannel = .webView
      if allowLocalFallback,
         let reopened = mailboxProvider(),
         await tryLocalZeroJumpTranscription(
           stagedURL: stagedURL,
           intent: intent,
           mailbox: reopened,
           banner: "已免跳转本地识别上屏"
         )
      {
        return
      }
      StreamingStagedAudio.remove(at: stagedURL)
      if activeIntent?.sessionID == intent.sessionID {
        failVoice("无法唤起 OpenLess 处理语音")
      }
      return
    }
    // Do NOT restart `statusSyncTask` while iOS is backgrounding the keyboard for Main App handoff;
    // `viewWillAppear` -> `activate()` resumes polling and delivers the pending insertion on return.
  }

  private func tryLocalZeroJumpTranscription(
    stagedURL: URL,
    intent: KeyboardVoiceIntent,
    mailbox: Mailbox,
    banner: String?
  ) async -> Bool {
    guard let localTranscriber else { return false }
    let localeIdentifier = preferences.preferredSpeechLocale
    let scriptPreference = preferences.chineseScriptPreference
    let noiseReductionEnabled = preferences.noiseReductionEnabled
    let available = await localTranscriber.isAvailable(
      localeIdentifier: localeIdentifier,
      scriptPreference: scriptPreference
    )
    guard activeIntent?.sessionID == intent.sessionID, phase == .processing else {
      StreamingStagedAudio.remove(at: stagedURL)
      return true
    }
    guard available else { return false }

    let pcmByteCount = Self.pcmFileSize(at: stagedURL)
    let transcriber = localTranscriber
    let task = Task.detached(priority: .userInitiated) {
      try await transcriber.transcribeStagedPCM(
        at: stagedURL,
        localeIdentifier: localeIdentifier,
        scriptPreference: scriptPreference,
        noiseReductionEnabled: noiseReductionEnabled
      )
    }
    localTranscribeTask?.cancel()
    localTranscribeTask = task

    let rawResult: String
    do {
      rawResult = try await task.value
    } catch {
      if localTranscribeTask == task {
        localTranscribeTask = nil
      }
      if activeIntent?.sessionID != intent.sessionID {
        StreamingStagedAudio.remove(at: stagedURL)
        return true
      }
      return false
    }

    if localTranscribeTask == task {
      localTranscribeTask = nil
    }
    guard activeIntent?.sessionID == intent.sessionID else {
      StreamingStagedAudio.remove(at: stagedURL)
      return true
    }

    let rawText = ChineseScriptConverter.apply(
      to: rawResult.trimmingCharacters(in: .whitespacesAndNewlines),
      preference: scriptPreference,
      mode: intent.mode,
      targetLanguage: intent.targetLanguage,
      recognizedLocale: localeIdentifier
    )
    guard !rawText.isEmpty else { return false }

    let durationMs = pcmByteCount / 32
    let corrected = (try? mailbox.correctionRules())?.apply(to: rawText) ?? rawText
    let finalText = ChineseScriptConverter.apply(
      to: corrected.isEmpty ? rawText : corrected,
      preference: scriptPreference,
      mode: intent.mode,
      targetLanguage: intent.targetLanguage,
      recognizedLocale: localeIdentifier
    )

    StreamingStagedAudio.remove(at: stagedURL)
    deliverLocalZeroJumpText(
      rawText: rawText,
      finalText: finalText,
      durationMs: durationMs,
      intent: intent,
      mailbox: mailbox,
      banner: banner
    )
    return true
  }

  private func deliverLocalZeroJumpText(
    rawText: String,
    finalText: String,
    durationMs: UInt64,
    intent: KeyboardVoiceIntent,
    mailbox: Mailbox,
    banner: String?
  ) {
    let record = PendingColdVoiceRecord(
      sessionID: intent.sessionID,
      rawText: rawText,
      finalText: finalText,
      durationMs: durationMs,
      mode: intent.mode
    )
    let savedToHistory = (try? mailbox.appendPendingColdVoiceRecord(record)) != nil
    guard intent.inputTarget.hasDeliverableTarget, let contextProvider else {
      failVoice(VoicePhase.missingInputTargetMessage(savedToHistory: savedToHistory))
      return
    }
    let currentTarget = contextProvider.currentInputTarget(includeHostBundle: true)
    guard intent.inputTarget.acceptsDelivery(to: currentTarget, allowReturn: false, active: true) else {
      failVoice("输入框已切换，未插入语音文本")
      return
    }
    insert(finalText, sessionID: intent.sessionID, target: currentTarget, using: contextProvider)

    if let banner, !banner.isEmpty {
      showTransientBanner(banner)
    }
  }

  private static func pcmFileSize(at url: URL) -> UInt64 {
    guard let attrs = try? FileManager.default.attributesOfItem(atPath: url.path),
          let size = attrs[.size] as? NSNumber
    else {
      return 0
    }
    return size.uint64Value
  }

  // MARK: - Channel Starters

  private func probeHost(forCapture: Bool = false, timeout: TimeInterval = livenessProbeTimeout) async -> HostLivenessState {
    guard let liveness = livenessProvider() else { return .inactive(nil) }
    let quick = liveness.checkFast()
    guard quick.shouldProbeResponsiveness, !forCapture || quick.mayCapture else { return quick }
    return await liveness.probeResponsive(timeout: timeout)
  }

  private func isPreparing(_ intent: KeyboardVoiceIntent) -> Bool {
    !isSuspended && phase == .preparing && activeIntent?.sessionID == intent.sessionID
  }

  private func startViaHotHost(intent: KeyboardVoiceIntent, mailbox: Mailbox) {
    activeChannel = .pipHost
    let command = VoiceIPCCommand(action: .startPiP, intent: intent)
    do {
      try mailbox.writeCommand(command)
      postDarwin(.voiceCommand)
    } catch {
      failVoice("无法通知主应用开始录音")
      return
    }
    startHostStatusSyncLoop()
    scheduleTimeout(seconds: Self.hostPrepareTimeoutSeconds, sessionID: intent.sessionID)
    scheduleHotHostFallback(intent: intent)
  }

  /// Cancels a stalled start. Automatic capture can then try WebView capture.
  private func scheduleHotHostFallback(intent: KeyboardVoiceIntent) {
    hotHostFallbackTask?.cancel()
    hotHostFallbackTask = Task { @MainActor [weak self] in
      do {
        try await Task.sleep(nanoseconds: UInt64(Self.hotHostStartFallbackSeconds * 1_000_000_000))
      } catch {
        return
      }
      guard let self,
            self.isPreparing(intent),
            self.activeChannel == .pipHost
      else { return }

      if let mailbox = self.mailboxProvider() {
        let cancelCommand = VoiceIPCCommand(action: .cancel, intent: intent)
        try? mailbox.writeCommand(cancelCommand)
        self.postDarwin(.voiceCommand)
      }
      self.statusSyncTask?.cancel()
      self.statusSyncTask = nil
      self.timeoutTask?.cancel()
      self.timeoutTask = nil
      self.activeChannel = .none
      // The user released the hold while waiting for the original host.
      // Don't start a fresh microphone after sending that host a cancellation.
      if self.pendingFinishAfterPrepare {
        let restored = self.restorableRecoveryDraft()
        self.resetVoiceState(to: restored.map(VoicePhase.polishFailed) ?? .idle)
        return
      }
      if self.captureStrategy == .pipHostOnly {
        self.failVoice("主应用录音连接中断，请重试")
        return
      }

      // A delayed callback or cancellation from the hot host belongs to the
      // previous capture and must never affect the replacement.
      let fallbackIntent = KeyboardVoiceIntent(
        mode: intent.mode,
        stylePackID: intent.stylePackID,
        targetLanguage: intent.targetLanguage,
        inputTarget: intent.inputTarget
      )
      self.activeIntent = fallbackIntent
      self.liveCaptureSessionID = fallbackIntent.sessionID
      if let capturePort = self.capturePort {
        let available = await capturePort.isAvailable
        guard self.isPreparing(fallbackIntent), self.activeChannel == .none else { return }
        if available {
          if await self.startViaWebView(intent: fallbackIntent, capturePort: capturePort) { return }
          guard self.isPreparing(fallbackIntent) else { return }
        }
      }
      if let mailbox = self.mailboxProvider() {
        await self.startViaColdHostLaunch(intent: fallbackIntent, mailbox: mailbox)
      } else {
        self.failVoice("语音处理超时，请重试")
      }
    }
  }

  private func startViaWebView(intent: KeyboardVoiceIntent, capturePort: any AudioCapturePort) async -> Bool {
    guard isPreparing(intent) else { return false }
    activeChannel = .webView
    let sessionID = intent.sessionID
    do {
      try await capturePort.start(
        sessionID: sessionID,
        onPCM: { _ in },
        onLevel: { [weak self] level in
          Task { @MainActor [weak self] in
            guard let self, self.activeIntent?.sessionID == sessionID,
                  self.activeChannel == .webView, self.phase == .recording else { return }
            self.audioLevel = level
          }
        },
        onElapsed: { [weak self] elapsed in
          Task { @MainActor [weak self] in
            guard let self, self.activeIntent?.sessionID == sessionID,
                  self.activeChannel == .webView, self.phase == .recording else { return }
            self.elapsedSeconds = elapsed
          }
        },
        onFailure: { [weak self] message in
          Task { @MainActor [weak self] in
            guard let self, self.activeIntent?.sessionID == sessionID, self.activeChannel == .webView else { return }
            self.failVoice(message)
          }
        }
      )
      guard isPreparing(intent), activeChannel == .webView else {
        await capturePort.cancel(sessionID: sessionID)
        return false
      }
      phase = .recording
      if pendingFinishAfterPrepare {
        pendingFinishAfterPrepare = false
        await finishVoice()
      }
      return true
    } catch {
      guard isPreparing(intent), activeChannel == .webView else {
        await capturePort.cancel(sessionID: sessionID)
        return false
      }
      activeChannel = .none
      if captureStrategy == .webViewOnly {
        failVoice(error.localizedDescription)
      }
      return false
    }
  }

  private func startViaColdHostLaunch(intent: KeyboardVoiceIntent, mailbox: Mailbox) async {
    guard isPreparing(intent) else { return }
    activeChannel = .coldHostLaunch
    let command = VoiceIPCCommand(action: .startPiP, intent: intent)
    do {
      try mailbox.reserveColdLaunchCommand(command)
    } catch {
      failVoice("无法通知主应用开始录音")
      return
    }

    let deepLink = VoiceStartDeepLink(
      sessionID: intent.sessionID,
      hostBundleID: intent.inputTarget.hostBundleHint,
      documentIdentifier: intent.inputTarget.documentIdentifier,
      mode: intent.mode,
      stylePackID: intent.stylePackID,
      targetLanguage: intent.targetLanguage
    )
    guard let url = deepLink.makeURL(), let urlOpener else {
      clearAbandonedCommandIfMatching(intent.sessionID)
      failVoice("无法唤起 OpenLess 主应用")
      return
    }
    // Release App Group SQLite WAL descriptor BEFORE switching to Main App so RunningBoard
    // never kills `OpenLessKeyboard` with `0xDEAD10CC` during the app handoff.
    stopTimers()
    mailbox.close(checkpoint: false)

    let opened = await urlOpener.openVoiceURL(url)
    if !opened, activeIntent?.sessionID == intent.sessionID, phase == .preparing {
      clearAbandonedCommandIfMatching(intent.sessionID)
      failVoice("无法唤起 OpenLess 主应用")
      return
    }
    // `viewWillAppear` -> `activate()` resumes status polling cleanly once iOS returns to the keyboard.
  }

  // MARK: - Host Status Reconciliation & Darwin Notifications

  private func startObservingDarwinNotifications() {
    stopObservingDarwinNotifications()
    guard let groupID = appGroupIdentifierProvider() else { return }

    let hostStatusToken = notificationCenter.observe(.hostStatus, appGroupIdentifier: groupID) { [weak self] in
      Task { @MainActor [weak self] in
        self?.pollHostStatusNow()
      }
    }
    let insertionToken = notificationCenter.observe(.insertionReady, appGroupIdentifier: groupID) { [weak self] in
      Task { @MainActor [weak self] in
        self?.needsPendingInsertionCheck = true
        _ = self?.tryDeliverPendingInsertions()
      }
    }
    let capabilitiesToken = notificationCenter.observe(.capabilitiesChanged, appGroupIdentifier: groupID) { [weak self] in
      Task { @MainActor [weak self] in
        self?.refreshSharedState()
      }
    }
    let preferencesToken = notificationCenter.observe(.preferencesChanged, appGroupIdentifier: groupID) { [weak self] in
      Task { @MainActor [weak self] in
        self?.refreshSharedState()
      }
    }
    notificationTokens = [hostStatusToken, insertionToken, capabilitiesToken, preferencesToken]
  }

  private func stopObservingDarwinNotifications() {
    for token in notificationTokens {
      token.cancel()
    }
    notificationTokens.removeAll()
  }

  private func postDarwin(_ channel: DarwinNotificationChannel) {
    guard let groupID = appGroupIdentifierProvider() else { return }
    notificationCenter.post(channel, appGroupIdentifier: groupID)
  }

  func pollHostStatusNow() {
    guard !isSuspended, let status = readFastHostStatus(),
          status.isFresh()
    else { return }
    reconcileHostStatus(status)
  }

  private func reconcileHostStatus(_ status: VoiceHostStatus) {
    guard let expectedSession = activeIntent?.sessionID else {
      // Allow passive recovery if an insertion arrived while keyboard was backgrounded.
      if status.phase == .inserting {
        _ = tryDeliverPendingInsertions()
      }
      return
    }
    guard activeChannel == .pipHost || activeChannel == .coldHostLaunch else { return }
    // The global idle status may be left over from startup or the previous recording.
    // Only a status for this request can advance or reset it.
    guard status.sessionID == expectedSession else {
      if status.phase == .idle,
         let request = activeIntent,
         status.updatedAt >= request.createdAt
      {
        if tryDeliverPendingInsertions() { return }
        if retryDraft != nil, activeChannel == .coldHostLaunch {
          failVoice("润色未完成，原文已保留")
        }
      }
      return
    }

    switch status.phase {
    case .preparing:
      if phase == .preparing {
        hotHostFallbackTask?.cancel()
        hotHostFallbackTask = nil
        if let partial = status.partialText, !partial.isEmpty {
          partialText = partial
        }
      }
    case .recording:
      if phase == .preparing || phase == .recording {
        if phase != .recording {
          timeoutTask?.cancel()
          timeoutTask = nil
          hotHostFallbackTask?.cancel()
          hotHostFallbackTask = nil
        }
        phase = .recording
        audioLevel = status.level
        elapsedSeconds = status.elapsedSeconds
        if let partial = status.partialText {
          partialText = partial
        }
        if pendingFinishAfterPrepare {
          pendingFinishAfterPrepare = false
          Task { @MainActor [weak self] in
            guard let self, self.activeIntent?.sessionID == expectedSession else { return }
            await self.finishVoice()
          }
        }
      }
    case .processing:
      if phase != .processing {
        scheduleTimeout(seconds: Self.hostProcessingTimeoutSeconds, sessionID: expectedSession)
      }
      phase = .processing
      audioLevel = 0
      if let partial = status.partialText {
        partialText = partial
      }
    case .inserting, .polishFailed:
      _ = tryDeliverPendingInsertions()
    case .failed(let message):
      let display = status.errorMessage ?? (message.isEmpty ? "语音识别失败，请重试" : message)
      failVoice(display)
    case .idle:
      if !tryDeliverPendingInsertions(), phase == .processing || phase == .preparing || phase == .recording {
        resetVoiceState(to: .idle)
      }
    }
  }

  private func applyCapabilities(_ loaded: KeyboardVoiceCapabilities) {
    capabilities = loaded

    // Ignore stale echo broadcasts from Host that predate an in-flight keyboard style selection
    // (e.g. user rapidly switched A -> B in keyboard while Host is still broadcasting A).
    let isStaleEcho: Bool = {
      guard let pendingID = pendingLocalOverrideStyleID, let pendingAt = pendingLocalOverrideAt else {
        return false
      }
      if loaded.activeStyleID == pendingID {
        pendingLocalOverrideStyleID = nil
        pendingLocalOverrideAt = nil
        return false
      }
      if loaded.updatedAt < pendingAt.addingTimeInterval(0.35),
         Date().timeIntervalSince(pendingAt) < 3.0
      {
        return true
      }
      pendingLocalOverrideStyleID = nil
      pendingLocalOverrideAt = nil
      return false
    }()

    if !isStaleEcho {
      let appStyleChanged = loaded.activeStyleID != styleState.lastSyncedAppStyleID
      let reconciled = KeyboardStyleSelection.reconcile(state: styleState, appActiveStyleID: loaded.activeStyleID)
      if reconciled != styleState {
        styleState = reconciled
        KeyboardStyleSelection.saveState(reconciled, to: defaults)
      }
      // If Main App explicitly switched the active style pack, return Keyboard from `.translation`
      // back to `.dictation` so the user's Main App style selection takes effect immediately.
      if appStyleChanged && activeMode == .translation {
        activeMode = .dictation
        KeyboardStyleSelection.saveMode(.dictation, to: defaults)
      }
    }

    if !loaded.translationTargets.isEmpty {
      let defaultChanged = !loaded.defaultTranslationLanguage.isEmpty
        && loaded.defaultTranslationLanguage != lastSyncedDefaultTranslation
      if defaultChanged || !loaded.translationTargets.contains(selectedTranslationTarget) {
        selectedTranslationTarget = loaded.defaultTranslationLanguage
        KeyboardStyleSelection.saveTranslationTarget(selectedTranslationTarget, to: defaults)
      }
      if !loaded.defaultTranslationLanguage.isEmpty {
        lastSyncedDefaultTranslation = loaded.defaultTranslationLanguage
        KeyboardStyleSelection.saveLastSyncedDefaultTranslation(loaded.defaultTranslationLanguage, to: defaults)
      }
    }
    if activeMode == .translation && !loaded.canTranslate {
      activeMode = .dictation
      KeyboardStyleSelection.saveMode(.dictation, to: defaults)
    }
    onCapabilitiesChanged?(loaded)
  }

  // MARK: - Timers & Reset

  private func startHostStatusSyncLoop() {
    statusSyncTask?.cancel()
    let hasSharedMemory = sharedMemoryProvider() != nil
    // With lock-free mmap shared memory (~2 µs read, zero SQLite), poll at 50 ms for
    // butter-smooth live waveform levels and only hit SQLite on fallback/insertion ticks.
    let intervalNanos: UInt64 = hasSharedMemory ? 50_000_000 : 150_000_000
    let staleTickLimit = hasSharedMemory ? 60 : 20
    statusSyncTask = Task { @MainActor [weak self] in
      var staleRecordingTicks = 0
      var tickCount = 0
      while !Task.isCancelled {
        do { try await Task.sleep(nanoseconds: intervalNanos) } catch { return }
        guard let self, self.phase.isBusy else { return }
        tickCount += 1
        if self.activeChannel == .pipHost || self.activeChannel == .coldHostLaunch {
          if let liveness = self.livenessProvider()?.checkFast(),
             case .dead = liveness,
             self.phase == .recording || self.phase == .processing
          {
            self.failVoice("主应用已停止响应，请重试")
            return
          }
          let latestStatus = self.readFastHostStatus()
          if self.phase == .recording {
            let fresh = latestStatus?.sessionID == self.activeIntent?.sessionID
              && (latestStatus?.isFresh() ?? false)
            if fresh {
              staleRecordingTicks = 0
            } else {
              staleRecordingTicks += 1
              if staleRecordingTicks >= staleTickLimit { // ~3s past staleness window
                self.failVoice("主应用录音连接中断，请重试")
                return
              }
            }
          }
          if let latestStatus {
            self.reconcileHostStatus(latestStatus)
          }
        } else {
          self.pollHostStatusNow()
        }
        if !hasSharedMemory || tickCount % (self.phase == .processing ? 4 : 20) == 0 {
          _ = self.tryDeliverPendingInsertions()
        }
      }
    }
  }

  private func isHostProcessing(_ sessionID: UUID) -> Bool {
    guard let status = readFastHostStatus() else { return false }
    return status.sessionID == sessionID && status.phase == .processing && status.isFresh()
  }

  private func scheduleTimeout(seconds: TimeInterval, sessionID: UUID) {
    timeoutTask?.cancel()
    timeoutTask = Task { @MainActor [weak self] in
      do { try await Task.sleep(nanoseconds: UInt64(seconds * 1_000_000_000)) } catch { return }
      guard let self, self.activeIntent?.sessionID == sessionID, self.phase.isBusy else { return }
      if self.phase == .processing && self.isHostProcessing(sessionID) {
        self.scheduleTimeout(seconds: Self.hostProcessingTimeoutSeconds, sessionID: sessionID)
        return
      }
      if self.tryDeliverPendingInsertions() || self.activeIntent?.sessionID != sessionID { return }
      self.clearAbandonedCommandIfMatching(sessionID)
      await self.cancelVoice(preserveStagedAudio: true)
      guard self.activeIntent == nil else { return }
      if case .polishFailed = self.phase { return }
      self.failVoice("语音处理超时，请重试")
    }
  }

  private func clearAbandonedCommandIfMatching(_ sessionID: UUID) {
    try? mailboxProvider()?.clearCommands(forSessionID: sessionID)
  }

  private func stopTimers() {
    statusSyncTask?.cancel()
    statusSyncTask = nil
    timeoutTask?.cancel()
    timeoutTask = nil
    hotHostFallbackTask?.cancel()
    hotHostFallbackTask = nil
    localTranscribeTask?.cancel()
    localTranscribeTask = nil
  }

  private func isLiveRecoverySession(for draft: InsertionRequest) -> Bool {
    !isSuspended && liveRecoverySessionID == draft.sessionID
  }

  private func restorableRecoveryDraft() -> InsertionRequest? {
    guard !isSuspended,
          let candidate = retryDraft ?? suspendedRecoveryDraft,
          let mailbox = mailboxProvider(),
          let saved = try? mailbox.polishDraft(candidate.id),
          let target = contextProvider?.currentInputTarget(includeHostBundle: true)
    else { return nil }
    let valid = saved.target.acceptsDelivery(
      to: target,
      allowReturn: true,
      active: isLiveRecoverySession(for: saved)
    )
    return valid ? saved : nil
  }

  private func failVoiceBeforeStart(_ message: String, preserving draft: InsertionRequest?) {
    if let draft {
      phase = .polishFailed(draft)
      showTransientBanner(message)
    } else {
      failVoice(message)
    }
  }

  private func resetVoiceState(to nextPhase: VoicePhase) {
    stopTimers()
    pendingFinishAfterPrepare = false
    activeIntent = nil
    liveCaptureSessionID = nil
    retryDraft = nil
    suspendedRecoveryDraft = nil
    if case .polishFailed(let draft) = nextPhase {
      if liveRecoverySessionID != draft.sessionID {
        liveRecoverySessionID = nil
      }
      needsPendingInsertionCheck = true
    } else {
      liveRecoverySessionID = nil
    }
    activeChannel = .none
    audioLevel = 0
    elapsedSeconds = 0
    partialText = ""
    phase = nextPhase
  }

  private func failVoice(_ message: String) {
    if let saved = restorableRecoveryDraft() {
      resetVoiceState(to: .polishFailed(saved))
    } else {
      resetVoiceState(to: .failed(message))
    }
    showTransientBanner(message)
  }

  private func showTransientBanner(_ message: String) {
    bannerDismissTask?.cancel()
    statusBanner = message
    bannerDismissTask = Task { @MainActor [weak self] in
      do { try await Task.sleep(nanoseconds: UInt64(Self.bannerAutoClearSeconds * 1_000_000_000)) } catch { return }
      guard let self, self.statusBanner == message else { return }
      self.statusBanner = nil
      if case .failed = self.phase { self.phase = .idle }
    }
  }
}
