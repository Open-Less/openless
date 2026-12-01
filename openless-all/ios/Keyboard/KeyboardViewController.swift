import OpenLessShared
import SwiftUI
import UIKit

@MainActor
final class KeyboardViewController: UIInputViewController {
  private enum ActiveVoiceMode: Equatable {
    case none
    case webViewLocal
    case webViewHostRelay(streamID: UUID)
    case hostPiP
  }

  private struct CandidateAnchor: Equatable {
    let document: UUID
    let before: String
    let after: String
  }

  private struct PendingVoiceProbe {
    let id: UUID
    let intent: KeyboardVoiceIntent
    let target: InputTarget
    let language: KeyboardLanguage
    let isHold: Bool
    let plan: VoiceCapturePreRoutePlan
  }

  private enum CompositionChoice {
    case native(Int)
    case supplementary(String)
  }

  // MARK: - Core Identity & IPC
  private let keyboardID = UUID()
  private var revision: UInt64 = 0
  /// Set after voice inserts text: some hosts (WeChat) report `hasText == false` until the
  /// next user edit, which left Send greyed out. Cleared by delete, return or a new field.
  private var voiceInsertedText = false
  private var lastDocumentID: UUID?
  private var preferences = KeyboardPreferences()
  private var deferredPreferences: KeyboardPreferences?
  private var interfacePreferences = SharedInterfacePreferences()
  private var mailbox: Mailbox?
  private var lastFullAccess: Bool?
  private var connectionRetryAfter = Date.distantPast
  private var observer: MailboxObserver?
  private var snapshot: VoiceSnapshot = {
    var s = VoiceSnapshot(hostEpoch: UUID())
    s.updatedAt = .distantPast
    s.inForeground = false
    return s
  }()
  private let urlBridge = KeyboardOpenURLBridge()
  private let voiceBackend = KeyboardVoiceBackendCoordinator()
  private var cachedConfiguredCapabilities: KeyboardVoiceCapabilities?
  private var currentProposalGeneration: UInt64?

  // MARK: - Dictus UI Hierarchy
  private let chromeModel = OpenLessKeyboardChromeModel()
  private var hostingController: UIHostingController<OpenLessKeyboardChrome>?
  private var giellaKeyboard: GiellaKeyboardView?
  private var heightConstraint: NSLayoutConstraint?
  private var keyboardHeightConstraint: NSLayoutConstraint?
  private var hostingHeightConstraint: NSLayoutConstraint?
  private var hostingBottomIdle: NSLayoutConstraint?
  private var hostingBottomExpanded: NSLayoutConstraint?
  private var isFirstLayoutPass = true
  private var builtNeedsGlobe: Bool?
  private var builtLanguage: KeyboardLanguage?
  private var builtVoicePlacement: VoiceButtonPlacement?
  private var disabledGestureHashes: Set<ObjectIdentifier> = []

  // MARK: - Rime & Prediction State
  private var rime: OLRimeSession?
  private var preedit = ""
  private var rawInput = ""
  private var candidates: [String] = []
  private var compositionChoices: [CompositionChoice] = []
  private var nativeCandidates: [String] = []
  private var lexiconRequestPending = false
  private var lastLexiconRequest = Date.distantPast
  private lazy var predictionEngine = KeyboardPredictionEngine(
    url: Bundle.main.url(forResource: "lexicon", withExtension: "sqlite3", subdirectory: "Prediction")
  )
  private var candidateAnchor: CandidateAnchor?
  private var lastEnglishPredictionAnchor: CandidateAnchor?
  private var hasNextPage = false
  private var hasMarkedText = false
  private var selfEditing = false
  private var englishWord = ""
  private var lastEnglishCorrections: [String] = []
  private var lastSpaceTapUptime: TimeInterval = 0
  private let checker = UITextChecker()
  private var lastVocabularyRevision: String?
  private var lastVocabularyPhrases: [String] = []
  private var vocabularyRetryAfter = Date.distantPast

  // MARK: - Voice State
  private var activeVoiceMode: ActiveVoiceMode = .none
  private var activeClient: UUID?
  private var activeTarget: InputTarget?
  private var activeStart: KeyboardVoiceStart?
  private var activeHostEpoch: UUID?
  private var activeTranslationTitle: String?
  private var voiceProgress = KeyboardVoiceProgress()
  private var localPhase: VoicePhase = .inactive {
    didSet {
      if localPhase == .error && oldValue != .error { voiceFailureFeedback() }
    }
  }
  private var liveElapsedMs: UInt64 = 0
  private var livePartialText = ""
  private var pendingStart: UUID?
  private var startHandshake: KeyboardStartHandshake?
  private var pendingVoiceProbe: PendingVoiceProbe?
  private var voiceProbeTask: Task<Void, Never>?
  private var webViewTask: Task<Void, Never>?
  private var activeRelayStreamID: UUID?
  private var webViewStopping = false
  private var webViewAcceptedPCM = false
  private var holdVoiceActive = false
  private var holdStartedOnBottomKey = false
  private var returnedHostActivation: HostVoiceActivation?
  private var liveHostActivation: HostVoiceActivation?
  private var activeHostActivationID: UUID?
  private var ignoredHostActivationID: UUID?
  private var foregroundHandoffID: UUID?
  private var keyboardIsVisible = false
  private var returnedInsertionScheduled = false
  private var deliveringReturnedInsertion = false

  private var selectedStyleID = KeyboardStyleSelection.load() {
    didSet { KeyboardStyleSelection.save(selectedStyleID) }
  }
  private var activeTranslationModeID: String? {
    didSet {
      if preferences.translationOutputLanguage != activeTranslationModeID {
        preferences.translationOutputLanguage = activeTranslationModeID
        savePreferences()
      }
    }
  }
  private var undoRecord: KeyboardUndoRecord?
  private var noticeDismissTask: Task<Void, Never>?
  private var requestTimeout: Timer?
  private var heartbeat: Timer?
  private var startAcknowledgementDeadline: Date?

  // MARK: - Haptics
  private let lightKeyFeedback = UIImpactFeedbackGenerator(style: .light)
  private let mediumKeyFeedback = UIImpactFeedbackGenerator(style: .medium)
  private let deleteKeyFeedback = UIImpactFeedbackGenerator(style: .rigid)
  private let voiceStartFeedback = UIImpactFeedbackGenerator(style: .heavy)
  private let voiceStopFeedback = UIImpactFeedbackGenerator(style: .medium)
  private let voiceErrorFeedback = UINotificationFeedbackGenerator()

  private var uiText: InterfaceLocalizer { InterfaceLocalizer(language: interfacePreferences.language) }

  private var target: InputTarget? {
    guard let documentID = DocumentIdentity.read(from: textDocumentProxy) else { return nil }
    return InputTarget(keyboardID: keyboardID, documentID: documentID, revision: revision)
  }

  private var capabilities: KeyboardVoiceCapabilities? {
    guard hasFullAccess, snapshot.isFresh(), let value = snapshot.capabilities, value.isValid else { return nil }
    return value
  }

  private var configuredCapabilities: KeyboardVoiceCapabilities? {
    guard hasFullAccess else { return nil }
    return cachedConfiguredCapabilities
  }

  // MARK: - Lifecycle

  override func viewDidLoad() {
    super.viewDidLoad()
    hasDictationKey = true

    let kbInputView = KeyboardAudioInputView(frame: .zero, inputViewStyle: .keyboard)
    kbInputView.backgroundColor = .clear
    kbInputView.isOpaque = false
    kbInputView.clipsToBounds = false

    let needsGlobe = needsInputModeSwitchKey
    builtNeedsGlobe = needsGlobe
    builtLanguage = preferences.language
    builtVoicePlacement = preferences.voiceButtonPlacement

    let definition = OpenLessKeyboardLayouts.build(
      language: preferences.language,
      needsGlobe: needsGlobe,
      voiceButtonPlacement: preferences.voiceButtonPlacement,
      localizer: uiText
    )
    let theme = DictusTheme.current(for: traitCollection)
    let keyboard = GiellaKeyboardView(definition: definition, theme: theme)
    keyboard.localizer = uiText
    keyboard.delegate = self
    keyboard.translatesAutoresizingMaskIntoConstraints = false
    self.giellaKeyboard = keyboard

    wireChromeCallbacks()

    let hosting = UIHostingController(rootView: OpenLessKeyboardChrome(model: chromeModel))
    self.hostingController = hosting
    if #available(iOS 16.4, *) {
      hosting.safeAreaRegions = []
    }
    addChild(hosting)
    hosting.view.translatesAutoresizingMaskIntoConstraints = false
    hosting.view.backgroundColor = .clear
    hosting.view.clipsToBounds = false
    hosting.view.setContentCompressionResistancePriority(.defaultLow, for: .vertical)

    kbInputView.addSubview(hosting.view)
    kbInputView.addSubview(keyboard)
    hosting.didMove(toParent: self)

    let gridHeight = computeKeyGridHeight()
    let kbHeight = keyboard.heightAnchor.constraint(equalToConstant: gridHeight)
    kbHeight.priority = UILayoutPriority(999)
    self.keyboardHeightConstraint = kbHeight

    let hHeight = hosting.view.heightAnchor.constraint(equalToConstant: OpenLessToolbarView.toolbarHeight)
    hHeight.priority = UILayoutPriority(999)
    self.hostingHeightConstraint = hHeight

    let bottomIdle = hosting.view.bottomAnchor.constraint(equalTo: keyboard.topAnchor)
    let bottomExpanded = hosting.view.bottomAnchor.constraint(equalTo: kbInputView.bottomAnchor)
    bottomIdle.isActive = true
    bottomExpanded.isActive = false
    self.hostingBottomIdle = bottomIdle
    self.hostingBottomExpanded = bottomExpanded

    NSLayoutConstraint.activate([
      hosting.view.topAnchor.constraint(equalTo: kbInputView.topAnchor),
      keyboard.bottomAnchor.constraint(equalTo: kbInputView.bottomAnchor),
      keyboard.leadingAnchor.constraint(equalTo: kbInputView.leadingAnchor),
      keyboard.trailingAnchor.constraint(equalTo: kbInputView.trailingAnchor),
      kbHeight,
      hosting.view.leadingAnchor.constraint(equalTo: kbInputView.leadingAnchor),
      hosting.view.trailingAnchor.constraint(equalTo: kbInputView.trailingAnchor),
      hHeight,
    ])

    self.inputView = kbInputView

    urlBridge.install(in: self)
    // Pre-attach hidden 1x1 WKWebView so secure-context capture is warm before the user taps mic.
    voiceBackend.attachWebView(to: kbInputView)
    voiceBackend.onLocalSpeechProbeFinished = { [weak self] _, _ in
      self?.handleVoiceProbeSignal()
    }
    loadRime()
    reconnect()
  }

  override func viewDidAppear(_ animated: Bool) {
    super.viewDidAppear(animated)
    // `view.window` is usually nil in viewWillAppear, so the system edge-gesture delay that
    // swallowed taps/drags on the toolbar's right edge was never turned off.
    disableWindowGestureDelay()
  }

  override func viewWillAppear(_ animated: Bool) {
    super.viewWillAppear(animated)
    hasDictationKey = true
    keyboardIsVisible = true
    disableWindowGestureDelay()
    refreshConnectionIfNeeded(force: true)
    rebuildKeyboardIfNeeded()
    giellaKeyboard?.updateTheme(DictusTheme.current(for: traitCollection))
    updateHeightConstraints()
    refreshSystemLexicon()
    readState()
    changedInput()
    updateReturnKey()
    updateAutoCapitalization()
    refreshTypingCandidates()
    if needsIdleHostSync { ping() }
    scheduleReturnedVoiceInsertion()
    syncChromeState()
  }

  override func viewDidLayoutSubviews() {
    super.viewDidLayoutSubviews()
    if isFirstLayoutPass {
      isFirstLayoutPass = false
      DispatchQueue.main.async { [weak self] in
        self?.installInputViewHeightConstraint()
      }
    }
  }

  override func viewWillDisappear(_ animated: Bool) {
    super.viewWillDisappear(animated)
    keyboardIsVisible = false
    if pendingVoiceProbe != nil {
      clearPendingVoiceProbe()
      resetVoiceState(phase: .inactive)
    }
    giellaKeyboard?.cancelKeyRepeat()
    giellaKeyboard?.removeAllOverlays()
    if activeVoiceMode == .webViewLocal {
      voiceBackend.cancelWebViewSession()
      resetVoiceState(phase: .inactive)
    } else if activeClient != nil && activeHostActivationID == nil {
      stopForDestinationChange()
    }
    chromeModel.waveformDriver.sync(status: .idle, isVisible: false)
  }

  override func viewDidDisappear(_ animated: Bool) {
    super.viewDidDisappear(animated)
    restoreWindowGestureDelay()
  }

  override func didReceiveMemoryWarning() {
    super.didReceiveMemoryWarning()
    if activeVoiceMode == .none {
      voiceBackend.handleMemoryWarning()
    }
  }

  override func viewWillTransition(to size: CGSize, with coordinator: UIViewControllerTransitionCoordinator) {
    super.viewWillTransition(to: size, with: coordinator)
    coordinator.animate(alongsideTransition: nil) { [weak self] _ in
      guard let self else { return }
      self.giellaKeyboard?.updateTheme(DictusTheme.current(for: self.traitCollection))
      self.updateHeightConstraints()
    }
  }

  override func traitCollectionDidChange(_ previousTraitCollection: UITraitCollection?) {
    super.traitCollectionDidChange(previousTraitCollection)
    if traitCollection.userInterfaceStyle != previousTraitCollection?.userInterfaceStyle {
      giellaKeyboard?.updateTheme(DictusTheme.current(for: traitCollection))
    }
  }

  override func textDidChange(_ textInput: UITextInput?) {
    super.textDidChange(textInput)
    changedInput()
    updateReturnKey()
    updateAutoCapitalization()
    refreshTypingCandidates()
    syncChromeState()
  }

  override func selectionDidChange(_ textInput: UITextInput?) {
    super.selectionDidChange(textInput)
    changedInput()
    updateReturnKey()
    updateAutoCapitalization()
    refreshTypingCandidates()
    syncChromeState()
  }

  // MARK: - Window Gesture Delay (Dictus Edge-Key Lag Fix)

  private func disableWindowGestureDelay() {
    guard let gestures = view.window?.gestureRecognizers else { return }
    for gesture in gestures where gesture.delaysTouchesBegan {
      gesture.delaysTouchesBegan = false
      disabledGestureHashes.insert(ObjectIdentifier(gesture))
    }
  }

  private func restoreWindowGestureDelay() {
    guard !disabledGestureHashes.isEmpty, let gestures = view.window?.gestureRecognizers else {
      disabledGestureHashes.removeAll()
      return
    }
    for gesture in gestures where disabledGestureHashes.contains(ObjectIdentifier(gesture)) {
      gesture.delaysTouchesBegan = true
    }
    disabledGestureHashes.removeAll()
  }

  // MARK: - Layout & Fixed Height (Zero Height Jump on Notices/Errors)

  private func computeKeyGridHeight() -> CGFloat {
    DictusKeyboardHeightProvider.height(
      for: DictusDeviceContext.current,
      traitCollection: traitCollection,
      scale: preferences.keyboardScale
    )
  }

  private func computeTotalKeyboardHeight() -> CGFloat {
    OpenLessToolbarView.toolbarHeight + computeKeyGridHeight()
  }

  private func installInputViewHeightConstraint() {
    guard heightConstraint == nil, let kbInputView = inputView else { return }
    let constraint = kbInputView.heightAnchor.constraint(equalToConstant: computeTotalKeyboardHeight())
    constraint.priority = UILayoutPriority(999)
    constraint.isActive = true
    self.heightConstraint = constraint
  }

  private func updateHeightConstraints() {
    let gridHeight = computeKeyGridHeight()
    let totalHeight = OpenLessToolbarView.toolbarHeight + gridHeight
    keyboardHeightConstraint?.constant = gridHeight
    heightConstraint?.constant = totalHeight
    applyAreaModeLayout(chromeModel.areaMode)
  }

  private func applyAreaModeLayout(_ mode: OpenLessKeyboardAreaMode) {
    let totalHeight = computeTotalKeyboardHeight()
    switch mode {
    case .keys:
      giellaKeyboard?.isHidden = false
      giellaKeyboard?.alpha = 1
      hostingHeightConstraint?.constant = OpenLessToolbarView.toolbarHeight
      hostingBottomExpanded?.isActive = false
      hostingBottomIdle?.isActive = true
    case .candidatesExpanded:
      giellaKeyboard?.isHidden = true
      giellaKeyboard?.alpha = 1
      hostingHeightConstraint?.constant = totalHeight
      hostingBottomIdle?.isActive = false
      hostingBottomExpanded?.isActive = true
    case .recording:
      // If hold-to-talk started on the bottom-right mic key inside GiellaKeyboardView,
      // keep it attached with alpha 0.01 instead of isHidden=true so touchesEnded still fires.
      if holdVoiceActive && holdStartedOnBottomKey {
        giellaKeyboard?.isHidden = false
        giellaKeyboard?.alpha = 0.01
      } else {
        giellaKeyboard?.isHidden = true
        giellaKeyboard?.alpha = 1
      }
      hostingHeightConstraint?.constant = totalHeight
      hostingBottomIdle?.isActive = false
      hostingBottomExpanded?.isActive = true
    }
    inputView?.setNeedsLayout()
    inputView?.layoutIfNeeded()
  }

  private func rebuildKeyboardIfNeeded(force: Bool = false) {
    let needsGlobe = needsInputModeSwitchKey
    guard force
      || builtNeedsGlobe != needsGlobe
      || builtLanguage != preferences.language
      || builtVoicePlacement != preferences.voiceButtonPlacement else { return }
    builtNeedsGlobe = needsGlobe
    builtLanguage = preferences.language
    builtVoicePlacement = preferences.voiceButtonPlacement
    let definition = OpenLessKeyboardLayouts.build(
      language: preferences.language,
      needsGlobe: needsGlobe,
      voiceButtonPlacement: preferences.voiceButtonPlacement,
      localizer: uiText
    )
    giellaKeyboard?.localizer = uiText
    giellaKeyboard?.updateDefinition(definition)
    giellaKeyboard?.page = .normal
    updateReturnKey()
    updateAutoCapitalization()
  }

  // MARK: - Chrome Callbacks

  private func wireChromeCallbacks() {
    chromeModel.onMicTap = { [weak self] in self?.handleMicTap() }
    chromeModel.onMicHoldStart = { [weak self] in self?.handleMicHoldBegin(fromBottomKey: false) }
    chromeModel.onMicHoldEnd = { [weak self] cancelled in self?.handleMicHoldEnd(cancelled: cancelled) }
    chromeModel.onRecordingCancel = { [weak self] in self?.voiceAction(.cancel) }
    chromeModel.onRecordingStop = { [weak self] in self?.voiceAction(.stop) }
    chromeModel.onSelectCandidate = { [weak self] index in self?.selectCandidate(at: index) }
    chromeModel.onNextCandidatePage = { [weak self] in
      guard let self, let rime = self.rime else { return }
      self.apply(rime.nextPage())
    }
    chromeModel.onToggleCandidatesExpanded = { [weak self] in
      guard let self else { return }
      if self.chromeModel.areaMode == .candidatesExpanded {
        self.setAreaMode(.keys)
      } else if !self.candidates.isEmpty {
        self.setAreaMode(.candidatesExpanded)
      }
    }
    chromeModel.onDismissPredictions = { [weak self] in
      guard let self else { return }
      self.englishWord = ""
      self.candidates = []
      self.candidateAnchor = nil
      self.setAreaMode(.keys)
      self.syncChromeState()
    }
    chromeModel.onUndoVoice = { [weak self] in self?.undoLastInsertion() }
    chromeModel.onSelectRaw = { [weak self] in
      guard let self else { return }
      self.selectedStyleID = nil
      self.activeTranslationModeID = nil
      self.clearNotice()
      self.syncChromeState()
    }
    chromeModel.onSelectStyle = { [weak self] styleID in
      guard let self else { return }
      self.activeTranslationModeID = nil
      self.selectedStyleID = styleID
      let ready = self.configuredCapabilities?.styles.contains(where: { $0.id == styleID }) == true
      if !ready { self.showNotice("此风格需要文字模型，请在 OpenLess 中配置。") } else { self.clearNotice() }
      self.syncChromeState()
    }
    chromeModel.onSelectTranslation = { [weak self] targetID in
      guard let self else { return }
      self.activeTranslationModeID = targetID
      if targetID != nil {
        self.selectedStyleID = nil
      }
      self.clearNotice()
      self.syncChromeState()
    }
    chromeModel.onSwapVoicePlacement = { [weak self] in
      guard let self else { return }
      self.preferences.voiceButtonPlacement = self.preferences.voiceButtonPlacement == .toolbar ? .bottomRight : .toolbar
      self.savePreferences()
      self.rebuildKeyboardIfNeeded(force: true)
      self.syncChromeState()
    }
    chromeModel.onOpenAppSettings = { [weak self] in
      guard let url = URL(string: "openless-ios://settings") else { return }
      self?.openContainingApp(url)
    }
    chromeModel.onOpenStyleSettings = { [weak self] in
      guard let url = URL(string: "openless-ios://styles") else { return }
      self?.openContainingApp(url)
    }
    chromeModel.onAcceptVocabularyProposal = { [weak self] proposalID in
      guard let self, let gen = self.currentProposalGeneration else { return }
      self.sendVocabularyDecision(.init(action: .accept, proposalID: proposalID, expectedGeneration: gen))
    }
    chromeModel.onRejectVocabularyProposal = { [weak self] proposalID in
      guard let self, let gen = self.currentProposalGeneration else { return }
      self.sendVocabularyDecision(.init(action: .reject, proposalID: proposalID, expectedGeneration: gen))
    }
    chromeModel.onDismissVocabularyProposals = { [weak self] in
      guard let self, let gen = self.currentProposalGeneration else { return }
      self.sendVocabularyDecision(.init(action: .dismiss, proposalID: nil, expectedGeneration: gen))
    }
  }

  private func setAreaMode(_ mode: OpenLessKeyboardAreaMode) {
    guard chromeModel.areaMode != mode else { return }
    chromeModel.areaMode = mode
    applyAreaModeLayout(mode)
  }

  // MARK: - Connection & Preferences

  private func refreshConnectionIfNeeded(force: Bool = false) {
    let accessChanged = lastFullAccess != hasFullAccess
    let retry = hasFullAccess && mailbox == nil && (force || Date() >= connectionRetryAfter)
    guard accessChanged || retry else { return }
    if !hasFullAccess {
      stopForDestinationChange()
      snapshot = VoiceSnapshot(hostEpoch: UUID())
      snapshot.updatedAt = .distantPast
      snapshot.inForeground = false
    }
    reconnect()
    if needsIdleHostSync { ping() }
  }

  private func reconnect() {
    let persistedStyle = KeyboardStyleSelection.load()
    if selectedStyleID != persistedStyle { selectedStyleID = persistedStyle }
    cachedConfiguredCapabilities = nil
    lastVocabularyRevision = nil
    vocabularyRetryAfter = .distantPast
    let previous = preferences
    lastFullAccess = hasFullAccess
    connectionRetryAfter = Date().addingTimeInterval(5)
    mailbox = hasFullAccess ? (try? SharedContainer.openMailbox()) : nil
    voiceBackend.mailbox = mailbox
    if let data = UserDefaults.standard.data(forKey: SharedContract.preferencesKey),
      let prefs = try? SharedContract.decode(KeyboardPreferences.self, from: data), prefs.version == 1 {
      preferences = prefs
    }
    if let saved = try? mailbox?.value(KeyboardPreferences.self, for: SharedContract.preferencesKey),
      saved.version == 1 {
      preferences = saved
    }
    activeTranslationModeID = preferences.translationOutputLanguage
    observer = MailboxObserver(name: SharedContainer.stateNotification) { [weak self] in
      self?.readState()
    }
    if previous != preferences {
      rebuildKeyboardIfNeeded()
      updateHeightConstraints()
    }
    clearNotice()
    readState()
    syncChromeState()
  }

  private func savePreferences() {
    if let data = try? SharedContract.encode(preferences) {
      UserDefaults.standard.set(data, forKey: SharedContract.preferencesKey)
    }
    try? mailbox?.set(preferences, for: SharedContract.preferencesKey)
    SharedContainer.post(SharedContainer.stateNotification)
  }

  // MARK: - Rime, Lexicon & Vocabulary

  private func loadRime() {
    do {
      guard let resources = Bundle.main.resourceURL?.appendingPathComponent("Rime") else {
        throw ContractError.unavailable
      }
      let user = try FileManager.default.url(
        for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true
      ).appendingPathComponent("RimeUser")
      rime = try OLRimeSession(sharedDataPath: resources.path, userDataPath: user.path)
      refreshRimeVocabulary()
    } catch {
      showNotice("拼音引擎未能加载，仍可使用英文输入。")
    }
  }

  private func refreshSystemLexicon() {
    guard !lexiconRequestPending, Date().timeIntervalSince(lastLexiconRequest) > 60 else { return }
    lexiconRequestPending = true
    lastLexiconRequest = Date()
    OLRequestSupplementaryLexicon(self) { [weak self] pairs in
      guard self != nil else { return }
      let entries: [KeyboardPredictionEngine.SupplementaryEntry] = pairs.compactMap { pair in
        guard pair.count >= 2 else { return nil }
        return KeyboardPredictionEngine.SupplementaryEntry(input: pair[0], text: pair[1])
      }
      Task { @MainActor [weak self] in
        let prepared = await Task.detached(priority: .utility) {
          entries.map { entry in
            var entry = entry
            entry.reading = KeyboardPredictionEngine.reading(for: entry.text)
            return entry
          }
        }.value
        guard let self else { return }
        self.lexiconRequestPending = false
        self.predictionEngine.setSupplementaryEntries(prepared)
        self.lastEnglishPredictionAnchor = nil
        guard self.keyboardIsVisible else { return }
        if self.preedit.isEmpty { self.refreshTypingCandidates() }
        else { self.updateCompositionCandidates() }
      }
    }
  }

  private func refreshRimeVocabulary() {
    guard let rime else { return }
    var phrases: [String] = []
    var revision = "unavailable"
    do {
      if hasFullAccess, let mailbox,
        let value = try mailbox.value(VocabularySnapshot.self, for: VocabularySnapshot.mailboxKey) {
        try value.validate()
        phrases = value.entries.map(\.phrase)
        revision = value.scope + ":" + String(value.generation)
      }
    } catch {}
    let changed = revision != lastVocabularyRevision || phrases != lastVocabularyPhrases
    guard changed || rime.vocabularyImportError != nil, Date() >= vocabularyRetryAfter else { return }
    var error: NSError?
    let outcome = rime.importConfirmedPhrases(phrases, revision: revision, error: &error)
    switch outcome {
    case .applied, .unchanged, .deferred:
      lastVocabularyRevision = revision
      lastVocabularyPhrases = phrases
      vocabularyRetryAfter = .distantPast
    case .failed:
      lastVocabularyRevision = nil
      vocabularyRetryAfter = Date().addingTimeInterval(3)
    @unknown default:
      lastVocabularyRevision = nil
      vocabularyRetryAfter = Date().addingTimeInterval(3)
    }
  }

  private func refreshVocabularyProposals() {
    guard hasFullAccess, !localPhase.isBusy, let mailbox,
      let proposals = try? mailbox.value(VocabularyProposals.self, for: VocabularyProposals.mailboxKey),
      let words = try? mailbox.value(VocabularySnapshot.self, for: VocabularySnapshot.mailboxKey),
      (try? proposals.validate()) != nil, (try? words.validate()) != nil,
      proposals.generation == words.generation, !proposals.visible().isEmpty else {
      currentProposalGeneration = nil
      chromeModel.vocabularyProposals = []
      return
    }
    currentProposalGeneration = proposals.generation
    chromeModel.vocabularyProposals = proposals.visible().map {
      OpenLessVocabularyProposalChoice(id: $0.id, phrase: $0.phrase)
    }
  }

  private func sendVocabularyDecision(_ decision: VocabularyDecision) {
    refreshSnapshotFromMailbox()
    guard hasFullAccess, !localPhase.isBusy, snapshot.updatedAt != .distantPast, let target, let mailbox else { return }
    var command = VoiceCommand(kind: .vocabularyDecision, sessionID: UUID(), hostEpoch: snapshot.hostEpoch,
      target: target, language: preferences.language)
    command.vocabularyDecision = decision
    do {
      try mailbox.enqueue(command)
      SharedContainer.post(SharedContainer.commandsNotification)
      chromeModel.vocabularyProposals = []
    } catch {
      showNotice("无法保存纠正建议，请重试。")
    }
  }

  // MARK: - Typing, Editing & Candidates

  private func changedInput() {
    guard !selfEditing else { return }
    guard let documentID = DocumentIdentity.read(from: textDocumentProxy) else {
      lastDocumentID = nil
      _ = rime?.clearComposition()
      preedit = ""; rawInput = ""; candidates = []; hasMarkedText = false; hasNextPage = false
      syncChromeState()
      return
    }
    revision &+= 1
    let newlyAttached = lastDocumentID != documentID
    if newlyAttached {
      if lastDocumentID != nil { voiceInsertedText = false }
      lastDocumentID = documentID
      _ = rime?.clearComposition()
      preedit = ""; rawInput = ""; candidates = []; hasMarkedText = false; hasNextPage = false
      if chromeModel.areaMode == .candidatesExpanded { setAreaMode(.keys) }
    }
    if newlyAttached, keyboardIsVisible, pendingStart == nil, needsIdleHostSync { ping() }
    scheduleReturnedVoiceInsertion()
  }

  private func handleCharacterInput(_ text: String) {
    clearNotice()
    lastSpaceTapUptime = 0
    guard let keyboard = giellaKeyboard else { return }

    if preferences.language == .chinese,
      (keyboard.page == .normal || keyboard.page == .shifted || keyboard.page == .capslock),
      let rime, text.count == 1, let code = text.unicodeScalars.first?.value,
      (97...122).contains(code) {
      let result = rime.processKey(Int32(code))
      apply(result)
      if !result.handled { edit { textDocumentProxy.insertText(text) } }
    } else {
      commitComposition()
      if preferences.language == .english, text.count == 1, ",.!?;:".contains(text) {
        applyEnglishAutocorrectionIfEligible()
      }
      edit { textDocumentProxy.insertText(text) }
      if keyboard.page == .shifted {
        keyboard.page = .normal
      }
    }
    updateReturnKey()
    updateAutoCapitalization()
    refreshTypingCandidates()
  }

  private func spaceTapped() {
    clearNotice()
    if !preedit.isEmpty {
      commitComposition()
      refreshTypingCandidates()
      return
    }
    let now = ProcessInfo.processInfo.systemUptime
    if preferences.language == .english {
      if predictionAllowed,
        textDocumentProxy.autocorrectionType != .no,
        textDocumentProxy.selectedText?.isEmpty != false,
        now - lastSpaceTapUptime < 0.36,
        let before = textDocumentProxy.documentContextBeforeInput,
        before.hasSuffix(" "),
        let prev = before.dropLast().last,
        prev.isLetter || prev.isNumber {
        lastSpaceTapUptime = 0
        edit {
          textDocumentProxy.deleteBackward()
          textDocumentProxy.insertText(". ")
        }
        updateAutoCapitalization()
        refreshTypingCandidates()
        return
      }
      applyEnglishAutocorrectionIfEligible()
      lastSpaceTapUptime = now
    }
    edit { textDocumentProxy.insertText(" ") }
    if let page = giellaKeyboard?.page, page == .symbols1 || page == .symbols2 {
      giellaKeyboard?.page = .normal
    }
    updateAutoCapitalization()
    refreshTypingCandidates()
  }

  private func pressReturn() {
    guard primaryKeyEnabled else { return }
    if !preedit.isEmpty {
      commitRawComposition()
      return
    }
    voiceInsertedText = false
    edit { textDocumentProxy.insertText("\n") }
    updateReturnKey()
    updateAutoCapitalization()
    refreshTypingCandidates()
  }

  private func toggleLanguage() {
    commitComposition()
    preferences.language = preferences.language == .chinese ? .english : .chinese
    englishWord = ""
    candidates = []
    savePreferences()
    rebuildKeyboardIfNeeded(force: true)
    if hasFullAccess && preferences.voiceCaptureRoute == .automatic && !voiceBackend.isWebKitCircuitBroken {
      voiceBackend.probeLocalSpeech(language: preferences.language)
    }
    syncChromeState()
  }

  private func applyEnglishAutocorrectionIfEligible() {
    guard preferences.language == .english, predictionAllowed,
      textDocumentProxy.autocorrectionType != .no,
      let anchor = currentCandidateAnchor,
      anchor.after.first.map(KeyboardPredictionEngine.EnglishInput.isWordCharacter) != true else { return }
    let input = KeyboardPredictionEngine.EnglishInput.parse(anchor.before)
    guard !input.prefix.isEmpty,
      let replacement = predictionEngine.autoCorrectionCandidate(for: input, corrections: lastEnglishCorrections),
      replacement != input.prefix else { return }
    edit {
      for _ in input.prefix { textDocumentProxy.deleteBackward() }
      textDocumentProxy.insertText(replacement)
    }
  }

  private func updateAutoCapitalization() {
    guard let keyboard = giellaKeyboard,
      preferences.language == .english,
      keyboard.page == .normal || keyboard.page == .shifted else { return }
    let type = textDocumentProxy.autocapitalizationType ?? .sentences
    let before = textDocumentProxy.documentContextBeforeInput ?? ""
    let shouldCap: Bool
    switch type {
    case .none: shouldCap = false
    case .allCharacters: shouldCap = true
    case .words:
      shouldCap = before.isEmpty || before.last?.isWhitespace == true || before.last?.isNewline == true
    case .sentences:
      let trimmed = before.trimmingCharacters(in: .whitespaces)
      shouldCap = trimmed.isEmpty
        || (before.hasSuffix(" ") && trimmed.last.map { ".!?。！？\n".contains($0) } == true)
        || trimmed.last.map { "。！？".contains($0) } == true
        || before.hasSuffix("\n")
    @unknown default: shouldCap = false
    }
    keyboard.page = shouldCap ? .shifted : .normal
  }

  /// The proxy's `hasText` can lag behind our own inserts; context strings and the voice
  /// insert flag cover that window so Send turns blue as soon as the field has content.
  private var documentHasText: Bool {
    if textDocumentProxy.hasText || !rawInput.isEmpty { return true }
    if textDocumentProxy.documentContextBeforeInput?.isEmpty == false { return true }
    if textDocumentProxy.documentContextAfterInput?.isEmpty == false { return true }
    return voiceInsertedText
  }

  private var primaryKeyEnabled: Bool {
    let requiresText = textDocumentProxy.returnKeyType == .send || textDocumentProxy.enablesReturnKeyAutomatically == true
    return !requiresText || documentHasText
  }

  private func updateReturnKey() {
    let appearance = ReturnKeyAppearance(
      returnKeyTypeRawValue: textDocumentProxy.returnKeyType?.rawValue,
      enablesReturnKeyAutomatically: textDocumentProxy.enablesReturnKeyAutomatically,
      hasText: documentHasText
    )
    giellaKeyboard?.updateReturnKey(appearance)
  }

  private func markVoiceTextInserted() {
    voiceInsertedText = true
    updateReturnKey()
    // The host updates the proxy asynchronously; re-read once it has settled.
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { [weak self] in self?.updateReturnKey() }
  }

  private func apply(_ result: OLRimeSnapshot) {
    edit {
      if !result.committedText.isEmpty {
        if hasMarkedText {
          textDocumentProxy.setMarkedText(result.committedText,
            selectedRange: NSRange(location: result.committedText.utf16.count, length: 0))
          textDocumentProxy.unmarkText()
          hasMarkedText = false
        } else {
          textDocumentProxy.insertText(result.committedText)
        }
      }
      if !result.preedit.isEmpty {
        textDocumentProxy.setMarkedText(result.preedit,
          selectedRange: NSRange(location: result.preedit.utf16.count, length: 0))
        hasMarkedText = true
      } else if hasMarkedText {
        textDocumentProxy.setMarkedText("", selectedRange: NSRange(location: 0, length: 0))
        textDocumentProxy.unmarkText()
        hasMarkedText = false
      }
    }
    preedit = result.preedit
    rawInput = result.rawInput
    nativeCandidates = result.candidates
    hasNextPage = result.hasNextPage
    if preedit.isEmpty {
      compositionChoices = []
      updateChineseCandidates()
    } else {
      updateCompositionCandidates()
    }
  }

  private func edit(_ operation: () -> Void) {
    guard DocumentIdentity.read(from: textDocumentProxy) != nil else { return }
    undoRecord = nil
    selfEditing = true
    operation()
    selfEditing = false
    revision &+= 1
  }

  private func commitComposition() {
    if !preedit.isEmpty, let rime { apply(rime.commitComposition()) }
  }

  private func commitRawComposition() {
    guard !rawInput.isEmpty, let rime else { return }
    apply(rime.commitRawInput())
  }

  private func deleteCharacter(byWord: Bool) -> DictusKeyRepeatOutcome {
    guard DocumentIdentity.read(from: textDocumentProxy) != nil else { return .unavailable }
    let hasContent: Bool
    if !preedit.isEmpty || textDocumentProxy.selectedText?.isEmpty == false {
      hasContent = true
    } else if textDocumentProxy.isSecureTextEntry == true {
      hasContent = textDocumentProxy.hasText
    } else if !textDocumentProxy.hasText {
      hasContent = false
    } else if let before = textDocumentProxy.documentContextBeforeInput {
      hasContent = !before.isEmpty
    } else {
      hasContent = true
    }
    guard hasContent else { return .nothingToDelete }

    if !preedit.isEmpty, let rime {
      apply(rime.processKey(0xff08))
    } else if byWord, let before = textDocumentProxy.documentContextBeforeInput, !before.isEmpty {
      let count = wordDeleteLength(in: before)
      edit {
        for _ in 0..<max(1, count) { textDocumentProxy.deleteBackward() }
      }
    } else {
      edit { textDocumentProxy.deleteBackward() }
    }
    voiceInsertedText = false
    updateReturnKey()
    updateAutoCapitalization()
    refreshTypingCandidates()
    return .deleted
  }

  private func wordDeleteLength(in context: String) -> Int {
    var remaining = Substring(context)
    var deleted = 0
    while let last = remaining.last, last.isWhitespace && !last.isNewline {
      remaining = remaining.dropLast(); deleted += 1
    }
    if remaining.last?.isNewline == true { return max(1, deleted + (deleted == 0 ? 1 : 0)) }
    let isHan: (Character) -> Bool = { $0.unicodeScalars.allSatisfy { (0x3400...0x9fff).contains($0.value) } }
    if let last = remaining.last, isHan(last) { return min(remaining.count, 2) + deleted }
    while let last = remaining.last, !last.isWhitespace && !last.isNewline && !isHan(last) {
      remaining = remaining.dropLast(); deleted += 1
      if deleted >= 24 { break }
    }
    return max(1, deleted)
  }

  private var predictionAllowed: Bool {
    guard textDocumentProxy.keyboardType != .emailAddress,
      textDocumentProxy.keyboardType != .URL,
      textDocumentProxy.isSecureTextEntry != true,
      textDocumentProxy.selectedText?.isEmpty != false else { return false }
    return ![UITextContentType.password, .newPassword, .oneTimeCode, .username, .emailAddress, .URL]
      .contains(textDocumentProxy.textContentType ?? .init(rawValue: ""))
  }

  private var currentCandidateAnchor: CandidateAnchor? {
    guard let document = DocumentIdentity.read(from: textDocumentProxy),
      let before = textDocumentProxy.documentContextBeforeInput else { return nil }
    return CandidateAnchor(
      document: document,
      before: String(before.suffix(160)),
      after: String((textDocumentProxy.documentContextAfterInput ?? "").prefix(80))
    )
  }

  private func refreshTypingCandidates() {
    if preferences.language == .english { updateEnglishCandidates() }
    else if preedit.isEmpty { updateChineseCandidates() }
  }

  private func updateCompositionCandidates() {
    let personal = predictionAllowed ? predictionEngine.supplementaryCandidates(for: rawInput, chinese: true) : []
    candidates = []; compositionChoices = []
    var seen = Set<String>()
    for word in personal where seen.insert(word).inserted {
      candidates.append(word)
      compositionChoices.append(nativeCandidates.firstIndex(of: word).map(CompositionChoice.native) ?? .supplementary(word))
    }
    for (index, word) in nativeCandidates.enumerated() where seen.insert(word).inserted {
      candidates.append(word)
      compositionChoices.append(.native(index))
    }
    syncChromeState()
  }

  private func updateEnglishCandidates() {
    guard predictionAllowed, let anchor = currentCandidateAnchor else {
      englishWord = ""; lastEnglishCorrections = []; candidates = []; candidateAnchor = nil
      syncChromeState()
      return
    }
    if lastEnglishPredictionAnchor == anchor, candidateAnchor == anchor { return }
    lastEnglishPredictionAnchor = anchor
    let input = KeyboardPredictionEngine.EnglishInput.parse(anchor.before)
    englishWord = input.prefix
    candidateAnchor = anchor
    if anchor.after.first.map(KeyboardPredictionEngine.EnglishInput.isWordCharacter) == true {
      candidates = []; lastEnglishCorrections = []
    } else {
      let context = anchor.before
      let range = NSRange(location: context.utf16.count - englishWord.utf16.count, length: englishWord.utf16.count)
      let completions = englishWord.isEmpty ? [] : checker.completions(forPartialWordRange: range, in: context, language: "en_US") ?? []
      let misspelled = englishWord.count >= 2 && textDocumentProxy.autocorrectionType != .no
        && checker.rangeOfMisspelledWord(in: context, range: range, startingAt: range.location, wrap: false, language: "en_US").location != NSNotFound
      let corrections = misspelled ? checker.guesses(forWordRange: range, in: context, language: "en_US") ?? [] : []
      lastEnglishCorrections = corrections
      candidates = predictionEngine.englishCandidates(for: input, corrections: corrections, completions: completions)
    }
    hasNextPage = false
    syncChromeState()
  }

  private func updateChineseCandidates() {
    guard preedit.isEmpty else { return }
    candidateAnchor = predictionAllowed ? currentCandidateAnchor : nil
    candidates = candidateAnchor.map { anchor in
      let nextIsHan = anchor.after.first?.unicodeScalars.contains { (0x3400...0x9fff).contains($0.value) } == true
      return nextIsHan ? [] : predictionEngine.chineseCandidates(before: anchor.before)
    } ?? []
    hasNextPage = false
    syncChromeState()
  }

  private func selectCandidate(at index: Int) {
    guard candidates.indices.contains(index) else { return }
    let text = candidates[index]
    keyFeedback(style: .light, playClick: true)
    if chromeModel.areaMode == .candidatesExpanded { setAreaMode(.keys) }

    if preferences.language == .chinese, !preedit.isEmpty, let rime {
      guard compositionChoices.indices.contains(index) else { return }
      switch compositionChoices[index] {
      case .native(let nativeIndex):
        guard nativeCandidates.indices.contains(nativeIndex) else { return }
        apply(rime.selectCandidate(UInt(nativeIndex)))
      case .supplementary(let word):
        apply(rime.clearComposition())
        edit { textDocumentProxy.insertText(word) }
        refreshTypingCandidates()
      }
    } else {
      edit {
        if preferences.language == .english {
          for _ in englishWord { textDocumentProxy.deleteBackward() }
          let after = textDocumentProxy.documentContextAfterInput?.first
          let space = after == nil || after?.isLetter == true || after?.isNumber == true ? " " : ""
          textDocumentProxy.insertText(text + space)
        } else {
          textDocumentProxy.insertText(text)
        }
      }
      englishWord = ""
      updateAutoCapitalization()
      refreshTypingCandidates()
    }
  }

  // MARK: - Voice Entry (Both Tap AND Hold Work Seamlessly)

  private func currentVoiceIntent() -> KeyboardVoiceIntent {
    if let trID = activeTranslationModeID {
      return KeyboardVoiceIntent(kind: .translation, targetLanguage: trID, stylePackID: nil)
    }
    return KeyboardVoiceIntent(kind: .dictation, targetLanguage: nil, stylePackID: selectedStyleID)
  }

  private func handleMicTap() {
    if localPhase == .recording {
      voiceAction(.stop)
    } else if localPhase == .starting || localPhase == .processing || localPhase == .awaitingInsertion {
      voiceAction(.cancel)
    } else {
      holdVoiceActive = false
      holdStartedOnBottomKey = false
      startVoice(isHold: false)
    }
  }

  private func handleMicHoldBegin(fromBottomKey: Bool) {
    guard !localPhase.isBusy, activeClient == nil, pendingVoiceProbe == nil else { return }
    holdVoiceActive = true
    holdStartedOnBottomKey = fromBottomKey
    startVoice(isHold: true)
  }

  private func handleMicHoldEnd(cancelled: Bool) {
    guard holdVoiceActive else { return }
    holdVoiceActive = false
    holdStartedOnBottomKey = false
    if cancelled {
      voiceAction(.cancel)
      return
    }
    if pendingVoiceProbe != nil {
      // Finger lifted while probing -> continue in tap mode so the press isn't dropped.
      syncChromeState()
      return
    }
    if localPhase == .recording {
      voiceAction(.stop)
    } else if localPhase == .starting && activeClient != nil {
      // Still starting when user let go quickly -> let user finish on overlay instead of dropping.
      syncChromeState()
    }
  }

  private func startVoice(isHold: Bool) {
    refreshConnectionIfNeeded(force: true)
    guard hasFullAccess else {
      holdVoiceActive = false
      voiceFailureFeedback()
      showNotice("需要完全访问权限")
      return
    }
    guard mailbox != nil else {
      holdVoiceActive = false
      voiceFailureFeedback()
      showNotice("暂时无法连接语音，请重试。")
      return
    }
    guard activeClient == nil, pendingVoiceProbe == nil, foregroundHandoffID == nil else { return }

    refreshSnapshotFromMailbox()

    let intent = currentVoiceIntent()
    let raw = intent.kind == .dictation && intent.targetLanguage == nil
      && (intent.stylePackID == nil || intent.stylePackID == "builtin.raw")
    if !raw, configuredCapabilities?.allows(intent) != true {
      holdVoiceActive = false
      voiceFailureFeedback()
      showNotice("请先在 OpenLess 中完成设置。")
      return
    }

    if beginPreRouteProbeIfNeeded(intent: intent, isHold: isHold) {
      return
    }
    let decision = voiceBackend.decideRoute(
      preferences: preferences,
      intent: intent,
      snapshot: snapshot,
      hasFullAccess: hasFullAccess
    )
    executeVoiceDecision(decision, intent: intent)
  }

  private func clearPendingVoiceProbe() {
    pendingVoiceProbe = nil
    voiceProbeTask?.cancel()
    voiceProbeTask = nil
  }

  private func beginPreRouteProbeIfNeeded(intent: KeyboardVoiceIntent, isHold: Bool) -> Bool {
    var plan = voiceBackend.preRoutePlan(
      preferences: preferences,
      intent: intent,
      snapshot: snapshot,
      hasFullAccess: hasFullAccess
    )
    guard plan.needsWait, let currentTarget = target else { return false }

    if plan.probeHost {
      plan.probeHost = send(.ping, session: nil, target: currentTarget)
    }
    let language = preferences.language
    if plan.probeLocalSpeech {
      voiceBackend.probeLocalSpeech(language: language)
      if plan.isSatisfied(speechState: voiceBackend.localSpeechState(for: language), hostFresh: snapshot.isFresh()) {
        return false
      }
    }
    guard plan.needsWait else { return false }

    let probeID = UUID()
    let deadline = ContinuousClock.now.advanced(by: .milliseconds(320))
    pendingVoiceProbe = PendingVoiceProbe(
      id: probeID, intent: intent, target: currentTarget, language: language, isHold: isHold, plan: plan
    )
    localPhase = .starting
    syncChromeState()

    voiceProbeTask?.cancel()
    voiceProbeTask = Task { [weak self] in
      do { try await Task.sleep(until: deadline, clock: .continuous) } catch { return }
      guard let self, self.pendingVoiceProbe?.id == probeID else { return }
      self.refreshSnapshotFromMailbox()
      self.completePendingVoiceProbe(id: probeID)
    }
    return true
  }

  private func handleVoiceProbeSignal() {
    guard let probe = pendingVoiceProbe else { return }
    let speechState = voiceBackend.localSpeechState(for: probe.language)
    if probe.plan.isSatisfied(speechState: speechState, hostFresh: snapshot.isFresh()) {
      completePendingVoiceProbe(id: probe.id)
    }
  }

  private func completePendingVoiceProbe(id: UUID) {
    guard let probe = pendingVoiceProbe, probe.id == id else { return }
    clearPendingVoiceProbe()
    localPhase = .inactive
    guard keyboardIsVisible, target == probe.target, hasFullAccess, mailbox != nil, activeClient == nil, foregroundHandoffID == nil else {
      holdVoiceActive = false
      syncChromeState()
      return
    }
    let decision = voiceBackend.decideRoute(
      preferences: preferences,
      intent: probe.intent,
      snapshot: snapshot,
      hasFullAccess: hasFullAccess
    )
    executeVoiceDecision(decision, intent: probe.intent)
  }

  private func executeVoiceDecision(_ decision: VoiceCaptureRouteDecision, intent: KeyboardVoiceIntent) {
    switch decision {
    case .unavailable:
      holdVoiceActive = false
      voiceFailureFeedback()
      showNotice("需要完全访问权限")
      syncChromeState()
    case .wkWebViewLocalSpeech:
      beginWebViewLocalVoice(intent: intent)
    case .wkWebViewHostRelay:
      beginWebViewHostRelayVoice(intent: intent)
    case .pipDirect:
      beginHostPiPVoice(intent: intent, capabilities: capabilities ?? configuredCapabilities)
    case .pipSilentHandoff:
      // Works seamlessly for both tap and hold without blocking with a nag notice.
      holdVoiceActive = false
      holdStartedOnBottomKey = false
      requestSilentHostHandoff(intent)
    }
  }

  // MARK: - Mode 1A: WKWebView + On-Device Speech (SpeechAnalyzer / SFSpeechRecognizer)

  private func beginWebViewLocalVoice(intent: KeyboardVoiceIntent) {
    clearNotice()
    voiceProgress.reset()
    commitComposition()
    guard let currentTarget = target, keyboardIsVisible, let hostView = inputView ?? view else {
      holdVoiceActive = false
      showNotice("请先选择输入框。")
      return
    }
    voiceFeedback(starting: true)

    let client = UUID()
    activeVoiceMode = .webViewLocal
    activeClient = client
    activeTarget = currentTarget
    activeStart = KeyboardVoiceStart(intent: intent, capabilities: configuredCapabilities, language: preferences.language)
    activeHostEpoch = nil
    activeHostActivationID = nil
    liveElapsedMs = 0
    livePartialText = ""
    webViewStopping = false
    webViewAcceptedPCM = false
    localPhase = .starting
    syncChromeState()

    let language = preferences.language
    let prefs = preferences
    webViewTask?.cancel()
    webViewTask = Task { [weak self] in
      guard let self else { return }
      do {
        try await self.voiceBackend.startWebViewLocalSession(
          in: hostView,
          language: language,
          preferences: prefs,
          onReady: { [weak self] in
            guard let self, self.activeClient == client, self.activeVoiceMode == .webViewLocal else { return }
            self.webViewAcceptedPCM = true
            self.localPhase = .recording
            self.syncChromeState()
          },
          onAudioChunk: { [weak self] _, rms, elapsed in
            guard let self, self.activeClient == client, self.activeVoiceMode == .webViewLocal, !self.webViewStopping else { return }
            self.webViewAcceptedPCM = true
            self.liveElapsedMs = elapsed
            self.chromeModel.waveformDriver.pushLevel(rms)
            self.chromeModel.elapsedSeconds = Double(elapsed) / 1000.0
            if Int(elapsed / 1000) >= SharedContract.maxRecordingSeconds {
              self.voiceAction(.stop)
            }
          },
          onPartial: { [weak self] text in
            guard let self, self.activeClient == client, self.activeVoiceMode == .webViewLocal else { return }
            self.livePartialText = text
            self.chromeModel.partialTranscript = text
          },
          onFailure: { [weak self] kind, detail in
            self?.handleWebViewFailure(client: client, intent: intent, kind: kind, detail: detail)
          }
        )
      } catch {
        guard self.activeClient == client, self.activeVoiceMode == .webViewLocal else { return }
        self.handleWebViewFailure(client: client, intent: intent, kind: .recognizerUnavailable, detail: error.localizedDescription)
      }
    }
  }

  // MARK: - Mode 1B: WKWebView PCM Relay -> Host SenseVoice / Polish / Translation

  private func beginWebViewHostRelayVoice(intent: KeyboardVoiceIntent) {
    clearNotice()
    voiceProgress.reset()
    commitComposition()
    guard let currentTarget = target, keyboardIsVisible, let hostView = inputView ?? view,
      let caps = capabilities, caps.allows(intent), snapshot.isFresh(), snapshot.canStart, !snapshot.phase.isBusy else {
      let fallback = voiceBackend.fallbackRoute(
        preferences: preferences, snapshot: snapshot, hasFullAccess: hasFullAccess, after: .bridgeLoadFailed
      )
      executeVoiceDecision(fallback, intent: intent)
      return
    }
    voiceFeedback(starting: true)

    let client = UUID()
    let streamID = UUID()
    activeVoiceMode = .webViewHostRelay(streamID: streamID)
    activeRelayStreamID = streamID
    activeClient = client
    activeTarget = currentTarget
    activeStart = KeyboardVoiceStart(intent: intent, capabilities: caps, language: preferences.language)
    activeTranslationTitle = caps.translationTargets.first { $0.id == intent.targetLanguage }?.title
    activeHostEpoch = snapshot.hostEpoch
    activeHostActivationID = nil
    liveElapsedMs = 0
    livePartialText = ""
    webViewStopping = false
    webViewAcceptedPCM = false
    localPhase = .starting
    syncChromeState()

    guard send(.start, session: client, target: currentTarget, externalAudioStreamID: streamID) else {
      resetVoiceState(phase: .error)
      showNotice("无法发送录音请求，请重试。")
      return
    }
    startAcknowledgementDeadline = Date().addingTimeInterval(5)
    startSessionHeartbeat(client, target: currentTarget)

    let language = preferences.language
    let prefs = preferences
    webViewTask?.cancel()
    webViewTask = Task { [weak self] in
      guard let self else { return }
      do {
        try await self.voiceBackend.startWebViewHostRelaySession(
          in: hostView,
          streamID: streamID,
          language: language,
          preferences: prefs,
          onReady: { [weak self] in
            guard let self, self.activeClient == client, self.activeVoiceMode == .webViewHostRelay(streamID: streamID) else { return }
            self.webViewAcceptedPCM = true
            self.localPhase = .recording
            self.syncChromeState()
          },
          onAudioChunk: { [weak self] _, rms, elapsed in
            guard let self, self.activeClient == client, self.activeVoiceMode == .webViewHostRelay(streamID: streamID), !self.webViewStopping else { return }
            self.webViewAcceptedPCM = true
            self.liveElapsedMs = elapsed
            self.chromeModel.waveformDriver.pushLevel(rms)
            self.chromeModel.elapsedSeconds = Double(elapsed) / 1000.0
          },
          onFailure: { [weak self] kind, detail in
            self?.handleWebViewFailure(client: client, intent: intent, kind: kind, detail: detail)
          }
        )
      } catch {
        guard self.activeClient == client, self.activeVoiceMode == .webViewHostRelay(streamID: streamID) else { return }
        self.handleWebViewFailure(client: client, intent: intent, kind: .bridgeLoadFailed, detail: error.localizedDescription)
      }
    }
  }

  private func handleWebViewFailure(client: UUID, intent: KeyboardVoiceIntent, kind: VoiceCaptureFailureKind, detail: String) {
    guard activeClient == client else { return }
    NSLog("OPENLESS_VOICE_FALLBACK %@", kind.diagnosticCode)
    let wasRelay = activeRelayStreamID != nil
    let priorTarget = activeTarget
    let stillAtTarget = keyboardIsVisible && priorTarget != nil && target == priorTarget
    let canAutoFallback = stillAtTarget && !webViewAcceptedPCM && !webViewStopping
    if wasRelay, let priorTarget {
      _ = send(.cancel, session: client, target: priorTarget)
    }
    resetVoiceState(phase: .inactive)
    guard stillAtTarget else { return }

    guard canAutoFallback else {
      voiceFailureFeedback()
      showNotice(kind == .userDeniedPermission ? "请允许麦克风访问" : "本次语音未完成，请重试。")
      _ = detail
      return
    }

    refreshSnapshotFromMailbox()
    let next = voiceBackend.fallbackRoute(
      preferences: preferences, snapshot: snapshot, hasFullAccess: hasFullAccess, after: kind
    )
    switch next {
    case .unavailable:
      voiceFailureFeedback()
      showNotice(kind == .userDeniedPermission ? "请允许麦克风访问" : "语音暂时不可用，请重试。")
    case .pipDirect, .pipSilentHandoff:
      executeVoiceDecision(next, intent: intent)
    default:
      voiceFailureFeedback()
      showNotice("语音暂时不可用，请重试。")
    }
    _ = detail
  }

  // MARK: - Mode 2: PiP Direct & Silent Jump-Once Handoff

  private func beginHostPiPVoice(intent: KeyboardVoiceIntent, capabilities: KeyboardVoiceCapabilities?) {
    guard hasFullAccess, mailbox != nil, activeClient == nil else { return }
    clearNotice()
    voiceProgress.reset()
    voiceFeedback(starting: true)
    clearStartHandshake()
    commitComposition()

    activeVoiceMode = .hostPiP
    activeHostActivationID = nil
    activeHostEpoch = nil
    activeStart = KeyboardVoiceStart(intent: intent, capabilities: capabilities, language: preferences.language)
    activeTranslationTitle = capabilities?.translationTargets.first { $0.id == intent.targetLanguage }?.title
    liveElapsedMs = 0
    livePartialText = ""

    let requestedTarget = target
    let client = UUID()
    let requestedAt = ProcessInfo.processInfo.systemUptime
    pendingStart = client
    activeClient = client
    localPhase = .starting
    syncChromeState()

    DispatchQueue.main.async { [weak self] in
      guard let self, self.pendingStart == client else { return }
      guard let current = self.target ?? requestedTarget, self.keyboardIsVisible else {
        self.resetVoiceState(phase: .inactive)
        return
      }
      self.activeTarget = current
      self.startHandshake = KeyboardStartHandshake(id: client, target: current, uptime: requestedAt)
      self.advancePendingStart()
    }
  }

  private func requestSilentHostHandoff(_ intent: KeyboardVoiceIntent) {
    guard hasFullAccess, let mailbox, activeClient == nil, foregroundHandoffID == nil else { return }
    commitComposition()
    guard let currentTarget = target else { showNotice("请先选择输入框。"); return }
    let query = UUID()
    let deadline = ProcessInfo.processInfo.systemUptime + 20
    foregroundHandoffID = query
    localPhase = .starting
    syncChromeState()
    OLKeyboardResolveHostBundleIdentifier(self) { [weak self] source in
      Task { @MainActor in
        guard let self, self.foregroundHandoffID == query else { return }
        self.foregroundHandoffID = nil
        self.localPhase = .inactive
        guard self.keyboardIsVisible, self.hasFullAccess, self.view.window != nil,
          ProcessInfo.processInfo.systemUptime < deadline else {
          self.syncChromeState()
          return
        }
        let destination = self.target ?? currentTarget
        let request = HostVoiceActivation(
          target: destination,
          language: self.preferences.language,
          intent: intent,
          startOnOpen: true,
          sourceApplication: source,
          silentHandoff: true
        )
        self.ignoredHostActivationID = nil
        do {
          // Always allow a fresh user mic tap/hold to supersede any stale prior activation.
          try mailbox.requestHostVoice(request, replacingUnresponsiveHost: true, supersedeActive: true)
          SharedContainer.post(SharedContainer.commandsNotification)
          self.openContainingApp(request.activationURL)
        } catch {
          self.showNotice("暂时无法连接语音，请重试。")
        }
        self.syncChromeState()
      }
    }
  }

  // MARK: - Stop / Cancel

  private func voiceAction(_ action: VoiceGesture.Action) {
    switch action {
    case .start:
      startVoice(isHold: false)
    case .stop:
      guard let client = activeClient else { return }
      holdVoiceActive = false
      holdStartedOnBottomKey = false
      if localPhase == .recording { voiceFeedback(starting: false) }
      switch activeVoiceMode {
      case .webViewLocal:
        guard !webViewStopping else { return }
        webViewStopping = true
        localPhase = .processing
        syncChromeState()
        Task { [weak self] in
          guard let self else { return }
          let finalText = await self.voiceBackend.stopWebViewSession()
          guard self.activeClient == client, self.activeVoiceMode == .webViewLocal else { return }
          self.finishDirectWebViewInsertion(text: finalText)
        }
      case .webViewHostRelay:
        guard !webViewStopping, let activeTarget else { return }
        webViewStopping = true
        localPhase = .processing
        voiceProgress.stopped(session: client)
        syncChromeState()
        Task { [weak self] in
          guard let self else { return }
          let flushed = await self.voiceBackend.stopWebViewSession()
          guard self.activeClient == client else { return }
          guard flushed != nil else {
            _ = self.send(.cancel, session: client, target: activeTarget)
            self.resetVoiceState(phase: .error)
            self.showNotice("本次语音未完成，请重试。")
            return
          }
          _ = self.send(.stop, session: client, target: activeTarget)
        }
      case .hostPiP, .none:
        stopHostSession(client: client)
      }
    case .cancel:
      cancelVoiceSession()
    }
  }

  private func finishDirectWebViewInsertion(text: String?) {
    let trimmed = text?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    guard !trimmed.isEmpty else {
      resetVoiceState(phase: .done)
      return
    }
    let replacedSelection = textDocumentProxy.selectedText?.isEmpty == false
    edit { textDocumentProxy.insertText(trimmed) }
    markVoiceTextInserted()
    if let updatedTarget = self.target {
      undoRecord = KeyboardUndoRecord(
        target: updatedTarget,
        text: trimmed,
        before: textDocumentProxy.documentContextBeforeInput,
        after: textDocumentProxy.documentContextAfterInput,
        replacedSelection: replacedSelection
      )
    }
    resetVoiceState(phase: .done)
    updateAutoCapitalization()
    refreshTypingCandidates()
  }

  private func stopHostSession(client: UUID) {
    if pendingStart != nil {
      cancelVoiceSession()
      return
    }
    guard let target = activeTarget else {
      resetVoiceState(phase: .cancelled)
      return
    }
    guard send(.stop, session: client, target: target) else {
      _ = send(.cancel, session: client, target: target)
      resetVoiceState(phase: .error)
      showNotice("暂时无法连接语音，请重试。")
      return
    }
    voiceProgress.stopped(session: client)
    localPhase = .processing
    syncChromeState()
  }

  private func cancelVoiceSession() {
    voiceProgress.reset()
    holdVoiceActive = false
    holdStartedOnBottomKey = false
    if pendingVoiceProbe != nil {
      clearPendingVoiceProbe()
      resetVoiceState(phase: .cancelled)
      return
    }
    if foregroundHandoffID != nil {
      foregroundHandoffID = nil
      resetVoiceState(phase: .cancelled)
      return
    }
    if let hostID = activeHostActivationID { ignoredHostActivationID = hostID }
    else if let live = liveHostActivation { ignoredHostActivationID = live.id }
    if var returned = returnedHostActivation {
      returned.phase = .cancelled
      try? mailbox?.updateHostVoice(returned)
      returnedHostActivation = nil
      syncChromeState()
      return
    }

    webViewTask?.cancel(); webViewTask = nil
    if activeVoiceMode == .webViewLocal {
      voiceBackend.cancelWebViewSession()
      resetVoiceState(phase: .cancelled)
      return
    }
    if case .webViewHostRelay = activeVoiceMode {
      voiceBackend.cancelWebViewSession()
    }
    if let client = activeClient, let target = activeTarget, pendingStart == nil {
      _ = send(.cancel, session: client, target: target)
    }
    resetVoiceState(phase: .cancelled)
  }

  private func resetVoiceState(phase: VoicePhase) {
    clearPendingVoiceProbe()
    clearStartHandshake()
    webViewTask?.cancel(); webViewTask = nil
    switch activeVoiceMode {
    case .webViewLocal, .webViewHostRelay:
      voiceBackend.cancelWebViewSession()
    case .hostPiP, .none:
      break
    }
    heartbeat?.invalidate(); heartbeat = nil
    startAcknowledgementDeadline = nil
    pendingStart = nil
    activeVoiceMode = .none
    activeRelayStreamID = nil
    activeClient = nil
    activeHostActivationID = nil
    activeTarget = nil
    activeStart = nil
    activeHostEpoch = nil
    activeTranslationTitle = nil
    webViewStopping = false
    webViewAcceptedPCM = false
    holdVoiceActive = false
    holdStartedOnBottomKey = false
    liveElapsedMs = 0
    livePartialText = ""
    localPhase = phase
    syncChromeState()
  }

  private func stopForDestinationChange() {
    voiceProgress.reset()
    holdVoiceActive = false
    holdStartedOnBottomKey = false
    clearPendingVoiceProbe()
    foregroundHandoffID = nil
    clearStartHandshake()
    webViewTask?.cancel(); webViewTask = nil

    if activeVoiceMode == .webViewLocal {
      voiceBackend.cancelWebViewSession()
    } else if case .webViewHostRelay = activeVoiceMode {
      voiceBackend.cancelWebViewSession()
      if let client = activeClient, let activeTarget, pendingStart == nil {
        _ = send(.cancel, session: client, target: activeTarget)
      }
    } else if let client = activeClient, let activeTarget, pendingStart == nil {
      if activeHostActivationID == client { ignoredHostActivationID = client }
      _ = send(localPhase == .recording ? .stop : .cancel, session: client, target: activeTarget)
    }
    resetVoiceState(phase: .inactive)
  }

  // MARK: - Host Handshake & State Sync

  private var needsIdleHostSync: Bool {
    hasFullAccess && mailbox != nil && (!snapshot.isFresh() || snapshot.phase.isBusy || snapshot.insertion != nil)
  }

  private func refreshSnapshotFromMailbox() {
    guard hasFullAccess,
      let next = try? mailbox?.value(VoiceSnapshot.self, for: SharedContract.snapshotKey) else { return }
    cachedConfiguredCapabilities = next.configuredVoiceCapabilities
    if next.isFresh() || next.updatedAt > snapshot.updatedAt {
      snapshot = next
    }
  }

  private func ping() {
    if pendingStart != nil { advancePendingStart(); return }
    guard mailbox != nil, let target else { return }
    if let activeClient, let activeTarget, activeVoiceMode != .webViewLocal {
      _ = send(.ping, session: activeClient, target: activeTarget)
      return
    }
    _ = send(.ping, session: nil, target: target)
  }

  private func clearStartHandshake() {
    startHandshake = nil
    requestTimeout?.invalidate()
    requestTimeout = nil
  }

  private func scheduleStartRetry(after delay: TimeInterval, probe: Bool = false) {
    guard let handshake = startHandshake else { return }
    let id = handshake.id, destination = handshake.target
    requestTimeout?.invalidate()
    requestTimeout = Timer.scheduledTimer(withTimeInterval: max(0.01, delay), repeats: false) { [weak self] _ in
      Task { @MainActor [weak self] in
        guard let self, self.pendingStart == id, self.startHandshake?.id == id else { return }
        guard self.keyboardIsVisible else { self.stopForDestinationChange(); return }
        if probe { _ = self.send(.ping, session: nil, target: destination) }
        self.advancePendingStart()
      }
    }
  }

  private func advancePendingStart() {
    guard var handshake = startHandshake, pendingStart == handshake.id,
      let intent = activeStart?.intent else { return }
    let action = handshake.advance(
      snapshot: snapshot, intent: intent, currentTarget: handshake.target,
      date: Date(), uptime: ProcessInfo.processInfo.systemUptime
    )
    startHandshake = handshake
    switch action {
    case .probe:
      _ = send(.ping, session: nil, target: handshake.target)
      scheduleStartRetry(after: KeyboardStartHandshake.probeTimeout)
    case .awaitResponse(let delay):
      scheduleStartRetry(after: delay)
    case .waitForHost:
      scheduleStartRetry(after: 0.5, probe: true)
    case .start:
      guard let capabilities = snapshot.capabilities else { return }
      clearStartHandshake()
      activeStart = KeyboardVoiceStart(intent: intent, capabilities: capabilities, language: preferences.language)
      sendStart(handshake.id)
    case .openHost:
      resetVoiceState(phase: .inactive)
      requestSilentHostHandoff(intent)
    case .expired:
      voiceFailureFeedback(); resetVoiceState(phase: .inactive); showNotice("语音仍在处理中，请稍后再试。")
    case .unavailable:
      voiceFailureFeedback(); resetVoiceState(phase: .inactive); showNotice("语音配置已变更，请重新选择。")
    case .targetChanged:
      resetVoiceState(phase: .inactive)
    case .hostChanged:
      voiceFailureFeedback(); resetVoiceState(phase: .inactive); showNotice("主应用会话已更新，请重新开始。")
    case .finished:
      break
    }
    syncChromeState()
  }

  private func sendStart(_ client: UUID) {
    guard pendingStart == client else { return }
    guard let activeTarget, keyboardIsVisible, view.window != nil else {
      resetVoiceState(phase: .inactive); return
    }
    guard let start = activeStart, let revision = start.capabilityRevision,
      capabilities?.revision == revision, capabilities?.allows(start.intent) == true else {
      voiceFailureFeedback(); resetVoiceState(phase: .inactive); showNotice("语音配置已变更，请重新选择。"); return
    }
    guard snapshot.isFresh(), snapshot.canStart, snapshot.inForeground || snapshot.backgroundReady else {
      resetVoiceState(phase: .inactive)
      requestSilentHostHandoff(start.intent)
      return
    }
    activeHostEpoch = snapshot.hostEpoch
    guard send(.start, session: client, target: activeTarget) else {
      voiceFailureFeedback(); resetVoiceState(phase: .inactive); showNotice("无法发送录音请求，请重试。"); return
    }
    pendingStart = nil
    startAcknowledgementDeadline = Date().addingTimeInterval(5)
    startSessionHeartbeat(client, target: activeTarget)
  }

  private func startSessionHeartbeat(_ client: UUID, target activeTarget: InputTarget) {
    heartbeat?.invalidate()
    heartbeat = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] timer in
      guard let self else { timer.invalidate(); return }
      MainActor.assumeIsolated {
        guard self.activeClient == client, self.view.window != nil else {
          self.heartbeat?.invalidate()
          self.heartbeat = nil
          return
        }
        if self.voiceProgress.expired(session: client) {
          self.voiceAction(.cancel)
          self.showNotice("处理等待超时，请重试；已有结果可在 OpenLess 中查看。")
          return
        }
        if let deadline = self.startAcknowledgementDeadline, Date() >= deadline {
          self.startAcknowledgementDeadline = nil
          if case .webViewHostRelay = self.activeVoiceMode, !self.webViewAcceptedPCM,
            let intent = self.activeStart?.intent {
            self.handleWebViewFailure(client: client, intent: intent, kind: .aborted, detail: "host_start_timeout")
            return
          }
          self.voiceFailureFeedback()
          self.voiceAction(.cancel)
          self.showNotice("主应用未确认本次录音，请重试。")
          return
        }
        guard self.snapshot.isFresh() else {
          if self.activeHostActivationID == client {
            self.stopForDestinationChange()
          } else {
            self.voiceAction(.cancel)
            self.showNotice("语音连接已中断，请在 OpenLess 中检查。")
          }
          return
        }
        _ = self.send(.ping, session: client, target: activeTarget)
      }
    }
  }

  @discardableResult
  private func send(_ kind: CommandKind, session: UUID?, target: InputTarget, externalAudioStreamID: UUID? = nil) -> Bool {
    var command = VoiceCommand(
      kind: kind,
      sessionID: session,
      hostEpoch: kind == .ping ? nil : activeHostEpoch ?? snapshot.hostEpoch,
      target: target,
      language: activeStart?.language ?? preferences.language
    )
    command.externalAudioStreamID = externalAudioStreamID
    if kind == .start {
      guard let start = activeStart, start.attachMetadata(to: &command) else {
        showNotice("语音配置尚未就绪，请在主应用刷新后重试。")
        return false
      }
    }
    do {
      guard let mailbox else { throw ContractError.unavailable }
      try mailbox.enqueue(command)
      SharedContainer.post(SharedContainer.commandsNotification)
      return true
    } catch {
      showNotice("暂时无法连接语音，请重试。")
      return false
    }
  }

  private func readInterfacePreferences() {
    let next = mailbox?.interfacePreferences(hasFullAccess: hasFullAccess) ?? SharedInterfacePreferences()
    let changed = next != interfacePreferences
    interfacePreferences = next
    chromeModel.interfaceLanguage = next.language
    giellaKeyboard?.localizer = uiText
    switch next.theme {
    case .system: overrideUserInterfaceStyle = .unspecified
    case .light: overrideUserInterfaceStyle = .light
    case .dark: overrideUserInterfaceStyle = .dark
    }
    if changed {
      rebuildKeyboardIfNeeded(force: true)
      updateReturnKey()
    }
  }

  private func readState() {
    readReturnedHostVoice()
    readInterfacePreferences()
    refreshRimeVocabulary()
    refreshVocabularyProposals()
    do {
      if let saved = try mailbox?.value(KeyboardPreferences.self, for: SharedContract.preferencesKey),
        saved.version == 1, saved != preferences {
        if localPhase.isBusy { deferredPreferences = saved }
        else {
          preferences = saved
          activeTranslationModeID = saved.translationOutputLanguage
          rebuildKeyboardIfNeeded()
          updateHeightConstraints()
        }
      }
      guard let next = try mailbox?.value(VoiceSnapshot.self, for: SharedContract.snapshotKey) else { return }
      cachedConfiguredCapabilities = next.configuredVoiceCapabilities
      guard next.isFresh() else { syncChromeState(); return }
      let hostChanged = activeClient != nil && activeHostEpoch != nil && activeHostEpoch != next.hostEpoch
      snapshot = next
      if pendingVoiceProbe != nil {
        handleVoiceProbeSignal()
        if pendingVoiceProbe != nil { syncChromeState() }
        return
      }
      // Attach to an active silent-handoff recording without rejecting on cursor/target changes.
      if activeClient == nil, let live = liveHostActivation, live.id != ignoredHostActivationID,
        next.sessionID == live.id, next.phase.isBusy, let currentTarget = target {
        activeVoiceMode = .hostPiP
        activeClient = live.id
        activeHostActivationID = live.id
        activeTarget = live.originalTarget ?? currentTarget
        activeHostEpoch = next.hostEpoch
        activeStart = KeyboardVoiceStart(intent: live.intent, capabilities: nil, language: live.language)
        activeTranslationTitle = live.intent.targetLanguage
        localPhase = next.phase
        startAcknowledgementDeadline = nil
        _ = send(.ping, session: live.id, target: activeTarget ?? currentTarget)
        startSessionHeartbeat(live.id, target: activeTarget ?? currentTarget)
      }
      if next.sessionID == activeClient, activeClient != nil { startAcknowledgementDeadline = nil }
      if hostChanged {
        stopForDestinationChange()
        showNotice("主应用会话已更新，录音已中断，请重新开始。")
        return
      }
      if let client = pendingStart {
        advancePendingStart()
        if pendingStart == client || activeClient != client { syncChromeState(); return }
      }
      if activeVoiceMode == .webViewLocal {
        syncChromeState()
        return
      }
      if (activeClient != nil && next.sessionID == activeClient)
        || (activeClient == nil && !next.phase.isBusy && ![.error, .cancelled].contains(next.phase)) {
        localPhase = voiceProgress.phase(next.phase, session: activeClient)
        if next.phase == .recording && next.captureReady && activeVoiceMode == .hostPiP {
          chromeModel.waveformDriver.pushLevel(next.level)
          chromeModel.elapsedSeconds = Double(next.elapsedMilliseconds) / 1000.0
        }
        if !next.preview.isEmpty && next.sessionID == activeClient {
          chromeModel.partialTranscript = next.preview
        }
        if next.phase == .error { showNotice("本次语音未完成，请重试。") }
        if let insertion = next.insertion, insertion.sessionID == activeClient,
          ![VoicePhase.cancelled, .error].contains(next.phase) {
          _ = try insert(insertion)
        }
        if [.done, .cancelled, .error].contains(next.phase) {
          resetVoiceState(phase: next.phase)
          if let prefs = deferredPreferences {
            deferredPreferences = nil
            preferences = prefs
            activeTranslationModeID = prefs.translationOutputLanguage
            rebuildKeyboardIfNeeded()
            updateHeightConstraints()
          }
        }
      }
      syncChromeState()
    } catch {
      showNotice("暂时无法连接语音，请重试。")
    }
  }

  private func insert(_ request: InsertionRequest) throws -> Bool {
    guard let mailbox, let currentTarget = target else { return false }
    guard let claimed = try mailbox.claimInsertion(request.id, target: currentTarget, allowAnyTarget: true) else {
      if let state = try mailbox.insertion(request.id)?.state, [.targetChanged, .uncertain].contains(state) {
        receipt(request, state: state)
      }
      return false
    }
    switch activeVoiceMode {
    case .webViewLocal, .webViewHostRelay:
      voiceBackend.cancelWebViewSession()
    case .hostPiP, .none:
      break
    }
    activeVoiceMode = .none
    activeRelayStreamID = nil
    webViewAcceptedPCM = false
    activeClient = nil
    activeHostActivationID = nil
    activeTarget = nil
    activeStart = nil
    pendingStart = nil
    clearStartHandshake()
    heartbeat?.invalidate()

    let replacedSelection = textDocumentProxy.selectedText?.isEmpty == false
    edit { textDocumentProxy.insertText(claimed.text) }
    if !claimed.text.isEmpty { markVoiceTextInserted() }
    if let updatedTarget = self.target {
      undoRecord = KeyboardUndoRecord(
        target: updatedTarget,
        text: claimed.text,
        before: textDocumentProxy.documentContextBeforeInput,
        after: textDocumentProxy.documentContextAfterInput,
        replacedSelection: replacedSelection
      )
    }
    voiceProgress.reset()
    activeHostEpoch = nil
    holdVoiceActive = false
    holdStartedOnBottomKey = false
    localPhase = .done
    do {
      try mailbox.acknowledgeInsertion(claimed.id)
      receipt(claimed, state: .submitted)
    } catch {
      try? mailbox.revokeInsertion(claimed.id)
      receipt(claimed, state: .uncertain)
    }
    updateAutoCapitalization()
    refreshTypingCandidates()
    syncChromeState()
    return true
  }

  private func receipt(_ request: InsertionRequest, state: InsertionState) {
    var command = VoiceCommand(
      kind: .insertionReceipt,
      sessionID: request.sessionID,
      hostEpoch: snapshot.hostEpoch,
      target: request.target,
      language: preferences.language
    )
    command.insertionID = request.id
    command.receipt = state
    try? mailbox?.enqueue(command)
    SharedContainer.post(SharedContainer.commandsNotification)
  }

  private func readReturnedHostVoice() {
    guard hasFullAccess, let mailbox,
      let value = try? mailbox.value(HostVoiceActivation.self, for: HostVoiceActivation.mailboxKey),
      value.isValid(), value.id != ignoredHostActivationID else {
      liveHostActivation = nil
      returnedHostActivation = nil
      return
    }
    if value.phase == .failed && value.isSilentHandoff {
      liveHostActivation = nil
      returnedHostActivation = nil
      ignoredHostActivationID = value.id
      voiceFailureFeedback()
      showNotice(value.message ?? "本次语音未完成，请重试。")
      return
    }
    liveHostActivation = [.starting, .recording, .processing].contains(value.phase) ? value : nil
    guard value.phase == .ready, value.text?.isEmpty == false else {
      returnedHostActivation = nil
      return
    }
    returnedHostActivation = value
    scheduleReturnedVoiceInsertion()
  }

  private func scheduleReturnedVoiceInsertion() {
    guard keyboardIsVisible, !returnedInsertionScheduled, !deliveringReturnedInsertion,
      returnedHostActivation != nil else { return }
    returnedInsertionScheduled = true
    DispatchQueue.main.async { [weak self] in
      guard let self else { return }
      self.returnedInsertionScheduled = false
      self.insertReturnedVoiceIntoCurrentInput()
    }
  }

  private func insertReturnedVoiceIntoCurrentInput() {
    guard keyboardIsVisible, view.window != nil, !deliveringReturnedInsertion,
      let returned = returnedHostActivation, let mailbox, returned.isValid() else { return }
    deliveringReturnedInsertion = true
    defer { deliveringReturnedInsertion = false }
    commitComposition()
    guard let destination = target else { return }
    do {
      let request = try mailbox.prepareHostVoiceInsertion(returned.id, target: destination)
      let didInsert = try insert(request)
      returnedHostActivation = nil
      ignoredHostActivationID = returned.id
      if didInsert { clearNotice() }
    } catch {
      returnedHostActivation = nil
      ignoredHostActivationID = returned.id
    }
    syncChromeState()
  }

  private func undoLastInsertion() {
    guard !localPhase.isBusy, let record = undoRecord,
      record.matches(
        target: target,
        before: textDocumentProxy.documentContextBeforeInput,
        after: textDocumentProxy.documentContextAfterInput,
        selection: textDocumentProxy.selectedText
      ) else {
      undoRecord = nil
      syncChromeState()
      return
    }
    undoRecord = nil
    var expected = record.before
    for _ in record.text {
      guard DocumentIdentity.read(from: textDocumentProxy) == record.target.documentID,
        textDocumentProxy.documentContextBeforeInput == expected,
        textDocumentProxy.documentContextAfterInput == record.after,
        textDocumentProxy.selectedText?.isEmpty != false else { break }
      edit { textDocumentProxy.deleteBackward() }
      expected.removeLast()
    }
    voiceInsertedText = false
    updateReturnKey()
    syncChromeState()
  }

  // MARK: - Chrome State Sync

  private func currentVoicePresentation() -> KeyboardVoicePresentation {
    let captureReady: Bool
    switch activeVoiceMode {
    case .webViewLocal:
      captureReady = localPhase == .recording
    case .webViewHostRelay:
      captureReady = localPhase == .recording || (snapshot.isFresh() && snapshot.sessionID == activeClient && snapshot.captureReady)
    case .hostPiP, .none:
      captureReady = snapshot.isFresh() && snapshot.sessionID == activeClient && snapshot.captureReady
    }
    return KeyboardVoicePresentation(
      phase: localPhase,
      hasSession: activeClient != nil || foregroundHandoffID != nil || pendingVoiceProbe != nil,
      captureReady: captureReady
    )
  }

  private func syncChromeState() {
    let presentation = currentVoicePresentation()
    let dictusStatus: DictusDictationStatus
    switch presentation {
    case .idle: dictusStatus = .idle
    case .preparing: dictusStatus = .requested
    case .recording: dictusStatus = .recording
    case .processing:
      let usesLLM = activeStart?.intent.kind == .translation
        || (activeStart?.intent.stylePackID != nil && activeStart?.intent.stylePackID != "builtin.raw")
      dictusStatus = usesLLM ? .processing : .transcribing
    }

    if chromeModel.hasFullAccess != hasFullAccess { chromeModel.hasFullAccess = hasFullAccess }
    if chromeModel.dictationStatus != dictusStatus { chromeModel.dictationStatus = dictusStatus }
    if chromeModel.isHoldRecording != holdVoiceActive { chromeModel.isHoldRecording = holdVoiceActive }
    if chromeModel.voiceButtonPlacement != preferences.voiceButtonPlacement { chromeModel.voiceButtonPlacement = preferences.voiceButtonPlacement }
    if chromeModel.candidates != candidates { chromeModel.candidates = candidates }
    if chromeModel.isComposingPinyin != !preedit.isEmpty { chromeModel.isComposingPinyin = !preedit.isEmpty }
    if chromeModel.hasNextCandidatePage != hasNextPage { chromeModel.hasNextCandidatePage = hasNextPage }
    if chromeModel.selectedStyleID != selectedStyleID { chromeModel.selectedStyleID = selectedStyleID }
    if chromeModel.selectedTranslationID != activeTranslationModeID { chromeModel.selectedTranslationID = activeTranslationModeID }

    let caps = configuredCapabilities
    let catalog = caps?.styleCatalog ?? caps?.styles ?? []
    chromeModel.availableStyles = catalog
      .filter { $0.id != "builtin.raw" }
      .map { style in
        OpenLessStyleChoice(
          id: style.id,
          title: style.title,
          ready: caps?.styles.contains(where: { $0.id == style.id }) == true
        )
      }
    chromeModel.translationTargets = (caps?.translationTargets ?? []).map {
      OpenLessTranslationChoice(id: $0.id, title: $0.title)
    }
    chromeModel.canTranslate = caps?.canTranslate == true

    if let trID = activeTranslationModeID,
      let target = caps?.translationTargets.first(where: { $0.id == trID }) {
      chromeModel.activeVoiceModeBadge = target.title
    } else if let styleID = selectedStyleID,
      let style = catalog.first(where: { $0.id == styleID }) {
      chromeModel.activeVoiceModeBadge = style.title
    } else {
      chromeModel.activeVoiceModeBadge = nil
    }

    chromeModel.canUndoVoice = !localPhase.isBusy && undoRecord?.matches(
      target: target,
      before: textDocumentProxy.documentContextBeforeInput,
      after: textDocumentProxy.documentContextAfterInput,
      selection: textDocumentProxy.selectedText
    ) == true

    if activeVoiceMode == .webViewLocal {
      chromeModel.partialTranscript = livePartialText
    } else if snapshot.sessionID == activeClient {
      chromeModel.partialTranscript = snapshot.preview
    } else if presentation == .idle {
      chromeModel.partialTranscript = ""
    }

    let nextAreaMode: OpenLessKeyboardAreaMode
    if presentation != .idle {
      nextAreaMode = .recording
    } else if chromeModel.areaMode == .candidatesExpanded && !candidates.isEmpty {
      nextAreaMode = .candidatesExpanded
    } else {
      nextAreaMode = .keys
    }
    setAreaMode(nextAreaMode)
    giellaKeyboard?.updateVoiceRecording(presentation == .recording)
    chromeModel.waveformDriver.sync(status: dictusStatus, isVisible: nextAreaMode == .recording)
  }

  // MARK: - Inline Notices (Fixed 52pt Bar — Zero Height Jump) & Feedback

  private func showNotice(_ message: String) {
    let localized = uiText.text(message)
    chromeModel.statusMessage = localized
    UIAccessibility.post(notification: .announcement, argument: localized)
    noticeDismissTask?.cancel()
    noticeDismissTask = Task { [weak self] in
      do { try await Task.sleep(for: .seconds(3.5)) } catch { return }
      self?.clearNotice()
    }
  }

  private func clearNotice() {
    noticeDismissTask?.cancel()
    noticeDismissTask = nil
    if chromeModel.statusMessage != nil {
      chromeModel.statusMessage = nil
    }
  }

  private func keyFeedback(style: UIImpactFeedbackGenerator.FeedbackStyle, playClick: Bool) {
    if preferences.haptics && hasFullAccess {
      switch style {
      case .rigid: deleteKeyFeedback.impactOccurred(intensity: 0.9)
      case .medium: mediumKeyFeedback.impactOccurred(intensity: 0.85)
      default: lightKeyFeedback.impactOccurred(intensity: 0.72)
      }
    }
    if playClick && preferences.keySound && hasFullAccess {
      KeyboardClickSounds.play()
    }
  }

  private func voiceFeedback(starting: Bool) {
    guard preferences.haptics && hasFullAccess else { return }
    (starting ? voiceStartFeedback : voiceStopFeedback).impactOccurred(intensity: 1.0)
  }

  private func voiceFailureFeedback() {
    guard preferences.haptics && hasFullAccess else { return }
    voiceErrorFeedback.notificationOccurred(.error)
  }

  private func openContainingApp(_ url: URL) {
    let dispatched = urlBridge.open(url) { [weak self] accepted in
      if !accepted { self?.showNotice("请打开 OpenLess 继续录音。") }
    }
    if !dispatched { showNotice("请打开 OpenLess 继续录音。") }
  }
}

// MARK: - GiellaKeyboardViewDelegate

extension KeyboardViewController: GiellaKeyboardViewDelegate {
  func didTriggerKeyFeedback(for key: DictusKeyDefinition) {
    switch key.type {
    case .backspace:
      keyFeedback(style: .rigid, playClick: true)
    case .shift, .symbols, .shiftSymbols, .languageSwitch, .returnkey, .spacebar:
      keyFeedback(style: .medium, playClick: true)
    case .voiceMic, .keyboard:
      keyFeedback(style: .light, playClick: false)
    case .input:
      keyFeedback(style: .light, playClick: true)
    case .spacer:
      break
    }
  }

  func didSwipeKey(_ key: DictusKeyDefinition) {
    if case let .input(_, alt) = key.type, let alt {
      handleCharacterInput(alt)
    }
  }

  func didTriggerKey(_ key: DictusKeyDefinition) {
    guard let keyboard = giellaKeyboard else { return }
    switch key.type {
    case let .input(char, _):
      handleCharacterInput(char)
    case .spacebar:
      spaceTapped()
    case .returnkey:
      pressReturn()
    case .backspace:
      _ = deleteCharacter(byWord: false)
    case .shift:
      if preferences.language == .chinese && !preedit.isEmpty, let rime {
        apply(rime.processKey(Int32(Character("'").asciiValue ?? 39)))
        return
      }
      keyboard.page = (keyboard.page == .normal) ? .shifted : .normal
    case .symbols:
      commitComposition()
      keyboard.page = (keyboard.page == .symbols1 || keyboard.page == .symbols2) ? .normal : .symbols1
    case .shiftSymbols:
      keyboard.page = (keyboard.page == .symbols1) ? .symbols2 : .symbols1
    case .languageSwitch:
      toggleLanguage()
    case .voiceMic:
      handleMicTap()
    case .keyboard, .spacer:
      break
    }
  }

  func didTriggerDoubleTap(forKey key: DictusKeyDefinition) {
    guard key.type == .shift, let keyboard = giellaKeyboard else { return }
    if preferences.language == .chinese && !preedit.isEmpty { return }
    keyboard.page = (keyboard.page == .capslock) ? .normal : .capslock
  }

  func didTriggerHoldKey(_ key: DictusKeyDefinition) {
    if case .languageSwitch = key.type {
      toggleLanguage()
    }
  }

  func didTriggerRepeat(_ key: DictusKeyDefinition, wordMode: Bool) -> DictusKeyRepeatOutcome {
    guard key.type == .backspace else { return .unavailable }
    return deleteCharacter(byWord: wordMode)
  }

  func didMoveCursor(_ movement: Int) {
    commitComposition()
    edit { textDocumentProxy.adjustTextPosition(byCharacterOffset: movement) }
  }

  func trackpadTextContext() -> (before: String, after: String) {
    (
      textDocumentProxy.documentContextBeforeInput ?? "",
      textDocumentProxy.documentContextAfterInput ?? ""
    )
  }

  func didBeginVoiceMicHold() {
    handleMicHoldBegin(fromBottomKey: true)
  }

  func didEndVoiceMicHold(cancelled: Bool) {
    handleMicHoldEnd(cancelled: cancelled)
  }

  func didTriggerKeyboardButton(sender: UIView, forEvent event: UIEvent) {
    handleInputModeList(from: sender, with: event)
  }
}
