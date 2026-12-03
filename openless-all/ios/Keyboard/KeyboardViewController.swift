import OpenLessShared
import SwiftUI
import UIKit

@MainActor
final class KeyboardViewController: UIInputViewController {
  private struct CandidateAnchor: Equatable {
    let document: UUID
    let before: String
    let after: String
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
  private var cachedConfiguredCapabilities: KeyboardVoiceCapabilities?
  private var currentProposalGeneration: UInt64?
  private var clipboardStore: Mailbox?
  private var clipboardDocumentID: UUID?
  private var clipboardSearchLanguage: KeyboardLanguage?

  private var clipboardPanel: KeyboardClipboardPanelModel { chromeModel.clipboard }
  private var canUseClipboard: Bool {
    guard hasFullAccess, textDocumentProxy.isSecureTextEntry != true else { return false }
    let blockedContentTypes: [UITextContentType] = [.password, .newPassword, .oneTimeCode]
    return !blockedContentTypes.contains(textDocumentProxy.textContentType ?? .init(rawValue: ""))
  }

  private var isSearchingClipboard: Bool { chromeModel.areaMode == .clipboardSearch }
  private var clipboardLayoutLanguage: KeyboardLanguage { clipboardSearchLanguage ?? preferences.language }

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
  private let disabledGestures = NSHashTable<UIGestureRecognizer>.weakObjects()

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
  private var lastChinesePredictionAnchor: CandidateAnchor?
  private var hasNextPage = false
  private var hasMarkedText = false
  private var selfEditSuppressionDepth = 0
  private var englishWord = ""
  private var lastEnglishCorrections: [String] = []
  private var lastSpaceTapUptime: TimeInterval = 0
  private let checker = UITextChecker()
  private var lastVocabularyRevision: String?
  private var lastVocabularyPhrases: [String] = []
  private var vocabularyRetryAfter = Date.distantPast

  // MARK: - Voice State
  private var voiceController: KeyboardVoiceCoordinator?
  private var hasVoiceSession = false
  private var voiceCaptureReady = false
  private var suppressPreferencesSync = false
  private var localPhase: VoicePhase = .inactive {
    didSet {
      if localPhase == .error && oldValue != .error { voiceFailureFeedback() }
    }
  }
  private var holdVoiceActive = false
  private var holdStartedOnBottomKey = false
  private var keyboardIsVisible = false

  private var styleSelectionState = KeyboardStyleSelection.loadState() {
    didSet { KeyboardStyleSelection.saveState(styleSelectionState) }
  }
  private var selectedStyleID: String? {
    get { styleSelectionState.selectedStyleID }
    set { styleSelectionState.selectedStyleID = newValue }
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

  private var configuredCapabilities: KeyboardVoiceCapabilities? {
    guard hasFullAccess else { return nil }
    return cachedConfiguredCapabilities
  }

  // MARK: - Lifecycle

  override func viewDidLoad() {
    super.viewDidLoad()
    hasDictationKey = true

    let kbInputView = KeyboardAudioInputView(frame: .zero, inputViewStyle: .keyboard)
    kbInputView.allowsSelfSizing = true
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
    keyboard.spaceHoldUsesRecording = preferences.usesSpaceRecording
    keyboard.delegate = self
    keyboard.translatesAutoresizingMaskIntoConstraints = false
    self.giellaKeyboard = keyboard

    wireChromeCallbacks()

    let hosting = UIHostingController(rootView: OpenLessKeyboardChrome(model: chromeModel))
    self.hostingController = hosting
    if #available(iOS 16.4, *) {
      hosting.safeAreaRegions = []
    }
    if #available(iOS 16.0, *) {
      // Keep UIHostingController from fighting explicit Auto Layout height/bottom constraints
      // across toolbar (52pt), clipboard search (88pt), and full-height clipboard transitions.
      hosting.sizingOptions = []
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
    installInputViewHeightConstraint()

    setupVoiceController()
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
    if hasFullAccess, let mailbox {
      try? mailbox.set(KeyboardExtensionStatus(hasFullAccess: true), for: KeyboardExtensionStatus.mailboxKey)
    }
    rebuildKeyboardIfNeeded()
    giellaKeyboard?.updateTheme(DictusTheme.current(for: traitCollection))
    updateHeightConstraints()
    refreshSystemLexicon()
    readState()
    if let hostView = inputView {
      voiceController?.handleKeyboardWillAppear(
        in: hostView,
        mode: preferences.voiceCaptureMode,
        hasFullAccess: hasFullAccess
      )
    }
    handleHostTextContextChange()
  }

  override func viewDidLayoutSubviews() {
    super.viewDidLayoutSubviews()
    if isFirstLayoutPass {
      isFirstLayoutPass = false
      installInputViewHeightConstraint()
    }
  }

  override func viewWillDisappear(_ animated: Bool) {
    super.viewWillDisappear(animated)
    keyboardIsVisible = false
    closeClipboard(refresh: false)
    commitComposition()
    if hasMarkedText {
      textDocumentProxy.unmarkText()
      hasMarkedText = false
    }
    giellaKeyboard?.cancelActiveInteractions()
    holdVoiceActive = false
    holdStartedOnBottomKey = false
    voiceController?.handleKeyboardWillDisappear()
    chromeModel.waveformDriver.sync(status: .idle, isVisible: false)
  }

  override func viewDidDisappear(_ animated: Bool) {
    super.viewDidDisappear(animated)
    restoreWindowGestureDelay()
    if !localPhase.isBusy {
      mailbox?.close(checkpoint: true)
    }
  }

  override func didReceiveMemoryWarning() {
    super.didReceiveMemoryWarning()
    voiceController?.handleMemoryWarning()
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
    handleHostTextContextChange()
  }

  override func selectionDidChange(_ textInput: UITextInput?) {
    super.selectionDidChange(textInput)
    handleHostTextContextChange()
  }

  private func handleHostTextContextChange() {
    changedInput(sync: false)
    updateReturnKey()
    updateAutoCapitalization()
    refreshTypingCandidates(sync: false)
    syncChromeState()
  }

  // MARK: - Window Gesture Delay (Dictus Edge-Key Lag Fix)

  private func disableWindowGestureDelay() {
    guard let gestures = view.window?.gestureRecognizers else { return }
    for gesture in gestures where gesture.delaysTouchesBegan {
      gesture.delaysTouchesBegan = false
      disabledGestures.add(gesture)
    }
  }

  private func restoreWindowGestureDelay() {
    for gesture in disabledGestures.allObjects {
      gesture.delaysTouchesBegan = true
    }
    disabledGestures.removeAllObjects()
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
    let gridHeight = computeKeyGridHeight()
    let totalHeight = computeTotalKeyboardHeight()
    keyboardHeightConstraint?.constant = mode == .clipboardSearch
      ? gridHeight - KeyboardClipboardSearchBar.candidateHeight : gridHeight
    switch mode {
    case .keys, .clipboardSearch:
      giellaKeyboard?.isHidden = false
      giellaKeyboard?.alpha = 1
      hostingHeightConstraint?.constant = OpenLessToolbarView.toolbarHeight
        + (mode == .clipboardSearch ? KeyboardClipboardSearchBar.candidateHeight : 0)
      hostingBottomExpanded?.isActive = false
      hostingBottomIdle?.isActive = true
      if let giellaKeyboard {
        inputView?.bringSubviewToFront(giellaKeyboard)
      }
    case .candidatesExpanded, .clipboard:
      giellaKeyboard?.isHidden = true
      giellaKeyboard?.alpha = 1
      hostingHeightConstraint?.constant = totalHeight
      hostingBottomIdle?.isActive = false
      hostingBottomExpanded?.isActive = true
      if let hostingView = hostingController?.view {
        inputView?.bringSubviewToFront(hostingView)
      }
    case .recording:
      // If hold-to-talk started on the bottom-right mic key inside GiellaKeyboardView,
      // keep it attached with alpha 0.01 instead of isHidden=true so touchesEnded still fires.
      if holdVoiceActive && holdStartedOnBottomKey {
        giellaKeyboard?.isHidden = false
        giellaKeyboard?.alpha = 0.01
      } else {
        giellaKeyboard?.isHidden = true
        giellaKeyboard?.alpha = 1
        if let hostingView = hostingController?.view {
          inputView?.bringSubviewToFront(hostingView)
        }
      }
      hostingHeightConstraint?.constant = totalHeight
      hostingBottomIdle?.isActive = false
      hostingBottomExpanded?.isActive = true
    }
    inputView?.setNeedsLayout()
    hostingController?.view.setNeedsLayout()
    if inputView?.window != nil {
      inputView?.layoutIfNeeded()
      hostingController?.view.layoutIfNeeded()
    }
  }

  private func rebuildKeyboardIfNeeded(force: Bool = false) {
    let needsGlobe = needsInputModeSwitchKey
    let language = clipboardLayoutLanguage
    let placement: VoiceButtonPlacement = isSearchingClipboard ? .toolbar : preferences.voiceButtonPlacement
    guard force
      || builtNeedsGlobe != needsGlobe
      || builtLanguage != language
      || builtVoicePlacement != placement else { return }
    builtNeedsGlobe = needsGlobe
    builtLanguage = language
    builtVoicePlacement = placement
    let definition = OpenLessKeyboardLayouts.build(
      language: language,
      needsGlobe: needsGlobe,
      voiceButtonPlacement: placement,
      localizer: uiText
    )
    giellaKeyboard?.localizer = uiText
    giellaKeyboard?.spaceHoldUsesRecording = preferences.usesSpaceRecording
    giellaKeyboard?.updateDefinition(definition)
    giellaKeyboard?.page = .normal
    updateReturnKey()
    updateAutoCapitalization()
  }

  // MARK: - Chrome Callbacks

  private func wireChromeCallbacks() {
    wireClipboardCallbacks()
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
      self.styleSelectionState.selectedStyleID = nil
      self.styleSelectionState.explicitRaw = true
      self.activeTranslationModeID = nil
      self.clearNotice()
      self.syncChromeState()
    }
    chromeModel.onSelectStyle = { [weak self] styleID in
      guard let self else { return }
      self.activeTranslationModeID = nil
      self.styleSelectionState.explicitRaw = false
      self.styleSelectionState.selectedStyleID = styleID
      let ready = self.configuredCapabilities?.styles.contains(where: { $0.id == styleID }) == true
      if !ready { self.showNotice("此风格需要文字模型，请在 OpenLess 中配置。") } else { self.clearNotice() }
      self.syncChromeState()
    }
    chromeModel.onSelectTranslation = { [weak self] targetID in
      guard let self else { return }
      self.activeTranslationModeID = targetID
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

  // MARK: - Clipboard History

  private func wireClipboardCallbacks() {
    chromeModel.onOpenClipboard = { [weak self] in self?.openClipboard() }
    clipboardPanel.onClose = { [weak self] in self?.closeClipboard() }
    clipboardPanel.onSearch = { [weak self] in self?.beginClipboardSearch() }
    clipboardPanel.onSearchDone = { [weak self] in self?.finishClipboardSearch() }
    clipboardPanel.onClearQuery = { [weak self] in self?.clipboardPanel.query = "" }
    clipboardPanel.onCandidate = { [weak self] in self?.selectClipboardCandidate(at: $0) }
    clipboardPanel.onImport = { [weak self] in self?.saveClipboardItems($0) }
    clipboardPanel.onInsert = { [weak self] in self?.insertClipboardEntry($0) }
    clipboardPanel.onDelete = { [weak self] id in
      self?.updateClipboard { $0.remove(id) }
    }
    clipboardPanel.onClearHistory = { [weak self] in
      guard let self else { return }
      if self.updateClipboard({ $0.clear() }) {
        self.clipboardPanel.query = ""
        self.clipboardPanel.page = .list
      }
    }
  }

  private func openClipboard() {
    guard keyboardIsVisible, currentVoicePresentation() == .idle else { return }
    guard hasFullAccess else {
      showNotice("需要完全访问权限")
      return
    }
    guard canUseClipboard,
          clipboardDocumentID == nil, let document = DocumentIdentity.read(from: textDocumentProxy) else { return }
    do {
      let store = try SharedContainer.openKeyboardClipboard()
      let history = try store.keyboardClipboardHistory()
      commitComposition()
      guard DocumentIdentity.read(from: textDocumentProxy) == document else { return }
      giellaKeyboard?.cancelActiveInteractions()
      clipboardPanel.reset()
      clipboardPanel.history = history
      clipboardStore = store
      clipboardDocumentID = document
      setAreaMode(.clipboard)
    } catch {
      showNotice("剪贴板历史暂不可用")
    }
  }

  private func closeClipboard(refresh: Bool = true) {
    guard clipboardDocumentID != nil else { return }
    if isSearchingClipboard { _ = rime?.clearComposition() }
    clipboardDocumentID = nil
    clipboardSearchLanguage = nil
    clipboardPanel.reset()
    clipboardStore?.close()
    clipboardStore = nil
    setAreaMode(.keys)
    rebuildKeyboardIfNeeded()
    if refresh { handleHostTextContextChange() }
  }

  private func beginClipboardSearch() {
    guard clipboardDocumentID != nil, canUseClipboard else { return }
    clipboardPanel.feedback = nil
    clipboardSearchLanguage = preferences.language
    setAreaMode(.clipboardSearch)
    rebuildKeyboardIfNeeded(force: true)
  }

  private func finishClipboardSearch() {
    guard isSearchingClipboard else { return }
    commitClipboardCandidate()
    clipboardSearchLanguage = nil
    setAreaMode(.clipboard)
    rebuildKeyboardIfNeeded(force: true)
  }

  private func handleClipboardCharacter(_ text: String) {
    guard let keyboard = giellaKeyboard else { return }
    if clipboardLayoutLanguage == .chinese,
       keyboard.page == .normal || keyboard.page == .shifted || keyboard.page == .capslock,
       let rime, text.utf8.count == 1, let code = text.lowercased().utf8.first, (97...122).contains(code) {
      let result = rime.processKey(Int32(code))
      applyClipboardComposition(result)
      if !result.handled { appendClipboardQuery(text) }
    } else {
      commitClipboardCandidate()
      appendClipboardQuery(text)
    }
    if keyboard.page == .shifted { keyboard.page = .normal }
  }

  private func applyClipboardComposition(_ result: OLRimeSnapshot) {
    appendClipboardQuery(result.committedText)
    clipboardPanel.preedit = result.preedit
    clipboardPanel.candidates = result.candidates
  }

  private func selectClipboardCandidate(at index: Int) {
    guard isSearchingClipboard, clipboardPanel.candidates.indices.contains(index), let rime else { return }
    applyClipboardComposition(rime.selectCandidate(UInt(index)))
  }

  private func commitClipboardCandidate() {
    guard isSearchingClipboard, !clipboardPanel.preedit.isEmpty, let rime else { return }
    let fallback = clipboardPanel.candidates.first ?? clipboardPanel.preedit
    let result = rime.commitComposition()
    appendClipboardQuery(result.committedText.isEmpty ? fallback : result.committedText)
    _ = rime.clearComposition()
    clipboardPanel.preedit = ""
    clipboardPanel.candidates = []
  }

  private func appendClipboardQuery(_ suffix: String) {
    guard !suffix.isEmpty else { return }
    clipboardPanel.query = String((clipboardPanel.query + suffix).prefix(160))
  }

  @discardableResult
  private func updateClipboard(_ change: (inout KeyboardClipboardHistory) -> Void) -> Bool {
    guard let clipboardStore, canUseClipboard, keyboardIsVisible,
          clipboardDocumentID == DocumentIdentity.read(from: textDocumentProxy) else { return false }
    do {
      clipboardPanel.history = try clipboardStore.updateKeyboardClipboardHistory(change)
      clipboardPanel.feedback = nil
      return true
    } catch {
      clipboardPanel.feedback = "剪贴板历史暂不可用"
      return false
    }
  }

  private func saveClipboardItems(_ items: [String]) {
    guard chromeModel.areaMode == .clipboard, clipboardPanel.page == .list else { return }
    var saved = false
    let succeeded = updateClipboard { history in
      for item in items.prefix(KeyboardClipboardHistory.maximumEntries).reversed() {
        if history.save(item) { saved = true }
      }
    }
    if succeeded {
      if saved { clipboardPanel.query = "" }
      clipboardPanel.feedback = saved ? "已保存到剪贴板历史" : "没有可保存的文字（每项上限 16 KB）"
    }
  }

  private func insertClipboardEntry(_ entry: KeyboardClipboardEntry) {
    guard let clipboardStore, canUseClipboard, keyboardIsVisible,
          clipboardDocumentID == DocumentIdentity.read(from: textDocumentProxy) else { return }
    do {
      let history = try clipboardStore.keyboardClipboardHistory()
      guard let current = history.entries.first(where: { $0.id == entry.id }) else {
        clipboardPanel.history = history
        clipboardPanel.page = .list
        return
      }
      guard edit({ textDocumentProxy.insertText(current.text) }) else { return }
      markVoiceTextInserted()
      closeClipboard()
    } catch {
      clipboardPanel.feedback = "剪贴板历史暂不可用"
    }
  }

  // MARK: - Connection & Preferences

  private func refreshConnectionIfNeeded(force: Bool = false) {
    let accessChanged = lastFullAccess != hasFullAccess
    let retry = hasFullAccess && mailbox == nil && (force || Date() >= connectionRetryAfter)
    guard accessChanged || retry else { return }
    reconnect()
  }

  private func reconnect() {
    styleSelectionState = KeyboardStyleSelection.loadState()
    cachedConfiguredCapabilities = nil
    lastVocabularyRevision = nil
    vocabularyRetryAfter = .distantPast
    let previous = preferences
    lastFullAccess = hasFullAccess
    connectionRetryAfter = Date().addingTimeInterval(5)
    mailbox = hasFullAccess ? (try? SharedContainer.openMailbox()) : nil
    suppressPreferencesSync = true
    if let data = UserDefaults.standard.data(forKey: SharedContract.preferencesKey),
      let prefs = try? SharedContract.decode(KeyboardPreferences.self, from: data), prefs.version == 1 {
      preferences = prefs
    }
    if let saved = try? mailbox?.value(KeyboardPreferences.self, for: SharedContract.preferencesKey),
      saved.version == 1 {
      preferences = saved
    }
    activeTranslationModeID = preferences.translationOutputLanguage
    suppressPreferencesSync = false
    voiceController?.attach(controller: self, mailbox: mailbox)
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
    guard !suppressPreferencesSync else { return }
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
        self.lastChinesePredictionAnchor = nil
        guard self.keyboardIsVisible else { return }
        if self.preedit.isEmpty { self.refreshTypingCandidates() }
        else { self.updateCompositionCandidates() }
      }
    }
  }

  private func refreshRimeVocabulary() {
    guard !isSearchingClipboard, let rime else { return }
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
      if !chromeModel.vocabularyProposals.isEmpty {
        chromeModel.vocabularyProposals = []
      }
      return
    }
    currentProposalGeneration = proposals.generation
    let mapped = proposals.visible().map {
      OpenLessVocabularyProposalChoice(id: $0.id, phrase: $0.phrase)
    }
    if chromeModel.vocabularyProposals != mapped {
      chromeModel.vocabularyProposals = mapped
    }
  }

  private func sendVocabularyDecision(_ decision: VocabularyDecision) {
    voiceController?.sendVocabularyDecision(decision)
    chromeModel.vocabularyProposals = []
  }

  // MARK: - Typing, Editing & Candidates

  private func changedInput(sync: Bool = true) {
    guard selfEditSuppressionDepth == 0 else { return }
    guard let documentID = DocumentIdentity.read(from: textDocumentProxy) else {
      lastDocumentID = nil
      lastChinesePredictionAnchor = nil
      lastEnglishPredictionAnchor = nil
      _ = rime?.clearComposition()
      preedit = ""; rawInput = ""; candidates = []; hasMarkedText = false; hasNextPage = false
      if sync { syncChromeState() }
      return
    }
    revision &+= 1
    let newlyAttached = lastDocumentID != documentID
    if newlyAttached {
      if lastDocumentID != nil { voiceInsertedText = false }
      lastDocumentID = documentID
      lastChinesePredictionAnchor = nil
      lastEnglishPredictionAnchor = nil
      _ = rime?.clearComposition()
      preedit = ""; rawInput = ""; candidates = []; hasMarkedText = false; hasNextPage = false
      if chromeModel.areaMode == .candidatesExpanded { setAreaMode(.keys) }
    }
    if sync { syncChromeState() }
  }

  private func handleCharacterInput(_ text: String) {
    if isSearchingClipboard {
      handleClipboardCharacter(text)
      return
    }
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
    if isSearchingClipboard {
      if clipboardPanel.preedit.isEmpty { appendClipboardQuery(" ") }
      else { commitClipboardCandidate() }
      return
    }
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
    if isSearchingClipboard {
      finishClipboardSearch()
      return
    }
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
    if isSearchingClipboard {
      commitClipboardCandidate()
      clipboardSearchLanguage = clipboardLayoutLanguage == .chinese ? .english : .chinese
      rebuildKeyboardIfNeeded()
      return
    }
    commitComposition()
    preferences.language = preferences.language == .chinese ? .english : .chinese
    englishWord = ""
    candidates = []
    savePreferences()
    rebuildKeyboardIfNeeded(force: true)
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
    guard !isSearchingClipboard, let keyboard = giellaKeyboard,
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
    if isSearchingClipboard {
      giellaKeyboard?.updateReturnKey(ReturnKeyAppearance(returnKeyTypeRawValue: UIReturnKeyType.search.rawValue,
                                                          enablesReturnKeyAutomatically: false, hasText: true))
      return
    }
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

  @discardableResult
  private func edit(_ operation: () -> Void) -> Bool {
    guard DocumentIdentity.read(from: textDocumentProxy) != nil else { return false }
    undoRecord = nil
    selfEditSuppressionDepth += 1
    operation()
    revision &+= 1
    DispatchQueue.main.async { [weak self] in
      guard let self else { return }
      self.selfEditSuppressionDepth = max(0, self.selfEditSuppressionDepth - 1)
    }
    return true
  }

  private func commitComposition() {
    if !preedit.isEmpty, let rime { apply(rime.commitComposition()) }
  }

  private func commitRawComposition() {
    guard !rawInput.isEmpty, let rime else { return }
    apply(rime.commitRawInput())
  }

  private func deleteCharacter(byWord: Bool) -> DictusKeyRepeatOutcome {
    if isSearchingClipboard {
      if !clipboardPanel.preedit.isEmpty, let rime {
        applyClipboardComposition(rime.processKey(0xff08))
        return .deleted
      }
      let query = clipboardPanel.query
      guard !query.isEmpty else { return .nothingToDelete }
      clipboardPanel.query = String(query.dropLast(byWord ? max(1, wordDeleteLength(in: query)) : 1))
      return .deleted
    }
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

  private func refreshTypingCandidates(sync: Bool = true) {
    guard !isSearchingClipboard else { return }
    if preferences.language == .english { updateEnglishCandidates(sync: sync) }
    else if preedit.isEmpty { updateChineseCandidates(sync: sync) }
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

  private func updateEnglishCandidates(sync: Bool = true) {
    guard predictionAllowed, let anchor = currentCandidateAnchor else {
      englishWord = ""; lastEnglishCorrections = []; candidates = []; candidateAnchor = nil
      if sync { syncChromeState() }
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
    if sync { syncChromeState() }
  }

  private func updateChineseCandidates(sync: Bool = true) {
    guard preedit.isEmpty else { return }
    let anchor = predictionAllowed ? currentCandidateAnchor : nil
    if anchor != nil, lastChinesePredictionAnchor == anchor, candidateAnchor == anchor { return }
    lastChinesePredictionAnchor = anchor
    candidateAnchor = anchor
    candidates = anchor.map { anchor in
      let nextIsHan = anchor.after.first?.unicodeScalars.contains { (0x3400...0x9fff).contains($0.value) } == true
      return nextIsHan ? [] : predictionEngine.chineseCandidates(before: anchor.before)
    } ?? []
    hasNextPage = false
    if sync { syncChromeState() }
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

  // MARK: - Voice Entry (Automatic complementary capture)

  private func setupVoiceController() {
    let controller = KeyboardVoiceCoordinator(
      callbacks: .init(
        onPhaseChanged: { [weak self] phase, hasSession, ready in
          guard let self else { return }
          let wasBusy = self.localPhase.isBusy
          self.localPhase = phase
          self.hasVoiceSession = hasSession
          self.voiceCaptureReady = ready
          if !phase.isBusy {
            self.holdVoiceActive = false
            self.holdStartedOnBottomKey = false
            if wasBusy, let deferred = self.deferredPreferences {
              self.deferredPreferences = nil
              self.applyRemotePreferences(deferred)
            }
          }
          self.syncChromeState()
        },
        onLevelChanged: { [weak self] rms in
          self?.chromeModel.waveformDriver.pushLevel(rms)
        },
        onElapsedChanged: { [weak self] seconds in
          guard let self else { return }
          let floored = Double(max(0, Int(seconds)))
          if self.chromeModel.elapsedSeconds != floored {
            self.chromeModel.elapsedSeconds = floored
          }
        },
        onPartialTranscript: { [weak self] text in
          guard let self, self.chromeModel.partialTranscript != text else { return }
          self.chromeModel.partialTranscript = text
        },
        onInsertText: { [weak self] text, requestedTarget in
          self?.insertVoiceText(text, requestedTarget: requestedTarget) ?? false
        },
        onNotice: { [weak self] message in
          self?.showNotice(message)
        },
        onCapabilitiesUpdated: { [weak self] capabilities in
          guard let self else { return }
          var changed = self.cachedConfiguredCapabilities != capabilities
          let reconciled = KeyboardStyleSelection.reconcile(
            state: self.styleSelectionState,
            appActiveStyleID: capabilities?.activeStyleID
          )
          if reconciled != self.styleSelectionState {
            self.styleSelectionState = reconciled
            changed = true
          }
          if changed {
            self.cachedConfiguredCapabilities = capabilities
            self.syncChromeState()
          }
        },
        onOpenURL: { [weak self] url, completion in
          guard let self else {
            completion(false)
            return
          }
          KeyboardOpenURLBridge.open(url, from: self, completion: completion)
        },
        currentTarget: { [weak self] in
          self?.target
        }
      ), runtime: KeyboardVoiceRuntimeAdapter()
    )
    voiceController = controller
    controller.attach(controller: self, mailbox: mailbox)
  }

  private func currentVoiceIntent() -> KeyboardVoiceIntent {
    let effectiveStyleID = KeyboardStyleSelection.effectiveStyleID(
      state: styleSelectionState,
      capabilities: configuredCapabilities
    )
    if let translationID = activeTranslationModeID,
      configuredCapabilities?.canTranslate == true,
      configuredCapabilities?.translationTargets.contains(where: { $0.id == translationID }) == true
    {
      return KeyboardVoiceIntent(kind: .translation, targetLanguage: translationID, stylePackID: effectiveStyleID)
    }
    return KeyboardVoiceIntent(kind: .dictation, stylePackID: effectiveStyleID)
  }

  private func beginVoiceCapture() {
    guard !isSearchingClipboard, let hostView = inputView else { return }
    clearNotice()
    commitComposition()
    voiceFeedback(starting: true)
    voiceController?.start(
      mode: preferences.voiceCaptureMode,
      language: preferences.language,
      intent: currentVoiceIntent(),
      capabilities: configuredCapabilities,
      target: target,
      hasFullAccess: hasFullAccess,
      hostView: hostView
    )
  }

  private func handleMicTap() {
    if localPhase == .recording {
      voiceAction(.stop)
    } else if localPhase == .starting {
      voiceAction(.cancel)
    } else if !localPhase.isBusy {
      holdVoiceActive = false
      holdStartedOnBottomKey = false
      beginVoiceCapture()
    }
  }

  private func handleMicHoldBegin(fromBottomKey: Bool) {
    guard !localPhase.isBusy, !isSearchingClipboard else { return }
    holdVoiceActive = true
    holdStartedOnBottomKey = fromBottomKey
    beginVoiceCapture()
  }

  private func handleMicHoldEnd(cancelled: Bool) {
    guard holdVoiceActive else { return }
    holdVoiceActive = false
    holdStartedOnBottomKey = false
    if cancelled || localPhase == .starting {
      voiceAction(.cancel)
    } else if localPhase == .recording {
      voiceAction(.stop)
    } else {
      syncChromeState()
    }
  }

  private func voiceAction(_ action: VoiceGesture.Action) {
    switch action {
    case .start:
      if !localPhase.isBusy {
        beginVoiceCapture()
      }
    case .stop:
      holdVoiceActive = false
      holdStartedOnBottomKey = false
      voiceFeedback(starting: false)
      voiceController?.stop()
    case .cancel:
      holdVoiceActive = false
      holdStartedOnBottomKey = false
      voiceController?.cancel()
    }
    syncChromeState()
  }

  @discardableResult
  private func insertVoiceText(_ text: String, requestedTarget: InputTarget?) -> Bool {
    guard !text.isEmpty else { return false }
    commitComposition()
    let hadSelection = textDocumentProxy.selectedText?.isEmpty == false
    let inserted = edit {
      textDocumentProxy.insertText(text)
    }
    guard inserted else { return false }
    if let currentTarget = target ?? requestedTarget {
      undoRecord = KeyboardUndoRecord(
        target: currentTarget,
        text: text,
        before: textDocumentProxy.documentContextBeforeInput,
        after: textDocumentProxy.documentContextAfterInput,
        replacedSelection: hadSelection
      )
    }
    markVoiceTextInserted()
    updateAutoCapitalization()
    refreshTypingCandidates(sync: false)
    syncChromeState()
    return true
  }

  private func applyRemotePreferences(_ saved: KeyboardPreferences) {
    suppressPreferencesSync = true
    let previousMode = preferences.voiceCaptureMode
    preferences = saved
    activeTranslationModeID = saved.translationOutputLanguage
    suppressPreferencesSync = false
    if previousMode != saved.voiceCaptureMode {
      voiceController?.handleModeChanged(saved.voiceCaptureMode, hostView: inputView, hasFullAccess: hasFullAccess)
    }
    rebuildKeyboardIfNeeded()
    giellaKeyboard?.spaceHoldUsesRecording = preferences.usesSpaceRecording
    updateHeightConstraints()
  }

  // MARK: - Shared State Sync

  private func readInterfacePreferences() {
    let next = mailbox?.interfacePreferences(hasFullAccess: hasFullAccess) ?? SharedInterfacePreferences()
    let changed = next != interfacePreferences
    interfacePreferences = next
    if chromeModel.interfaceLanguage != next.language {
      chromeModel.interfaceLanguage = next.language
    }
    giellaKeyboard?.localizer = uiText
    let desiredStyle: UIUserInterfaceStyle
    switch next.theme {
    case .system: desiredStyle = .unspecified
    case .light: desiredStyle = .light
    case .dark: desiredStyle = .dark
    }
    if overrideUserInterfaceStyle != desiredStyle {
      overrideUserInterfaceStyle = desiredStyle
    }
    if changed {
      rebuildKeyboardIfNeeded(force: true)
      updateReturnKey()
    }
  }

  private func readState() {
    readInterfacePreferences()
    refreshRimeVocabulary()
    refreshVocabularyProposals()
    if let saved = try? mailbox?.value(KeyboardPreferences.self, for: SharedContract.preferencesKey),
      saved.version == 1, saved != preferences {
      if localPhase.isBusy { deferredPreferences = saved }
      else {
        applyRemotePreferences(saved)
      }
    }
    voiceController?.refreshFromHost()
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
    KeyboardVoicePresentation(phase: localPhase, hasSession: hasVoiceSession, captureReady: voiceCaptureReady)
  }

  private func syncChromeState() {
    let presentation = currentVoicePresentation()
    let clipboardAvailable = canUseClipboard && presentation == .idle
    if chromeModel.clipboardAvailable != clipboardAvailable { chromeModel.clipboardAvailable = clipboardAvailable }
    if let clipboardDocumentID,
       !clipboardAvailable || DocumentIdentity.read(from: textDocumentProxy) != clipboardDocumentID {
      closeClipboard(refresh: false)
    }
    let dictusStatus: DictusDictationStatus
    switch presentation {
    case .idle: dictusStatus = .idle
    case .preparing: dictusStatus = .requested
    case .recording: dictusStatus = .recording
    case .processing: dictusStatus = .transcribing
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
    let nextStyles = catalog
      .filter { $0.id != "builtin.raw" }
      .map { style in
        OpenLessStyleChoice(
          id: style.id,
          title: style.title,
          ready: caps?.styles.contains(where: { $0.id == style.id }) == true
        )
      }
    if chromeModel.availableStyles != nextStyles {
      chromeModel.availableStyles = nextStyles
    }
    let nextTranslations = (caps?.translationTargets ?? []).map {
      OpenLessTranslationChoice(id: $0.id, title: $0.title)
    }
    if chromeModel.translationTargets != nextTranslations {
      chromeModel.translationTargets = nextTranslations
    }
    let nextCanTranslate = caps?.canTranslate == true
    if chromeModel.canTranslate != nextCanTranslate {
      chromeModel.canTranslate = nextCanTranslate
    }

    let nextBadge: String?
    if let trID = activeTranslationModeID,
      let target = caps?.translationTargets.first(where: { $0.id == trID }) {
      nextBadge = target.title
    } else if let styleID = selectedStyleID,
      let style = catalog.first(where: { $0.id == styleID }) {
      nextBadge = style.title
    } else {
      nextBadge = nil
    }
    if chromeModel.activeVoiceModeBadge != nextBadge {
      chromeModel.activeVoiceModeBadge = nextBadge
    }

    let nextCanUndo = !localPhase.isBusy && undoRecord?.matches(
      target: target,
      before: textDocumentProxy.documentContextBeforeInput,
      after: textDocumentProxy.documentContextAfterInput,
      selection: textDocumentProxy.selectedText
    ) == true
    if chromeModel.canUndoVoice != nextCanUndo {
      chromeModel.canUndoVoice = nextCanUndo
    }

    if presentation == .idle && !chromeModel.partialTranscript.isEmpty {
      chromeModel.partialTranscript = ""
    }

    let nextAreaMode: OpenLessKeyboardAreaMode
    if presentation != .idle {
      nextAreaMode = .recording
    } else if clipboardDocumentID != nil {
      nextAreaMode = isSearchingClipboard ? .clipboardSearch : .clipboard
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
    KeyboardOpenURLBridge.open(url, from: self) { [weak self] opened in
      if !opened {
        self?.showNotice("请手动打开 OpenLess 完成设置。")
      }
    }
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
      if isSearchingClipboard { commitClipboardCandidate() }
      else { commitComposition() }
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
    guard !isSearchingClipboard else { return }
    commitComposition()
    edit { textDocumentProxy.adjustTextPosition(byCharacterOffset: movement) }
  }

  func trackpadTextContext() -> (before: String, after: String) {
    if isSearchingClipboard { return ("", "") }
    return (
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
