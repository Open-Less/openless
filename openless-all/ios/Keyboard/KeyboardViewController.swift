import OpenLessShared
import UIKit

@MainActor
final class KeyboardViewController: UIInputViewController {
  private enum ActiveVoiceMode: Equatable {
    case none
    case webViewLocal
    case webViewHostRelay(streamID: UUID)
    case hostPiP
  }

  private enum FeedbackKind { case input, delete, modifier, control, cursor }

  private struct CandidateAnchor: Equatable {
    let document: UUID
    let before: String
    let after: String
  }

  private struct HandoffInputAnchor {
    let target: InputTarget
    let before: String?
    let after: String?
    let selection: String?
  }

  private struct PendingVoiceProbe {
    enum Trigger {
      case tap(KeyboardVoiceIntent)
      case spaceHold(provisionalCanTranslate: Bool)
    }
    let id: UUID
    let trigger: Trigger
    let target: InputTarget
    let language: KeyboardLanguage
    let plan: VoiceCapturePreRoutePlan

    var isSpaceHold: Bool {
      if case .spaceHold = trigger { return true }
      return false
    }
  }

  private struct CandidateRenderState: Equatable {
    let input: String
    let preedit: String
    let words: [String]
    let anchor: CandidateAnchor?
    let nextPage: Bool
    let language: KeyboardLanguage
    let interfaceLanguage: InterfaceLanguage
    let expanded: Bool
  }

  private enum DeleteTiming {
    static let delay: TimeInterval = 0.5
    static let interval: TimeInterval = 0.1
    static let wordInterval: TimeInterval = 0.35
    static let wordModeThreshold = 20
  }

  // MARK: - Core Identity & IPC
  private let keyboardID = UUID()
  private var revision: UInt64 = 0
  private var lastDocumentID: UUID?
  private var preferences = KeyboardPreferences()
  private var deferredPreferences: KeyboardPreferences?
  private var interfacePreferences = SharedInterfacePreferences()
  private var mailbox: Mailbox?
  private var lastFullAccess: Bool?
  private var connectionRetryAfter = Date.distantPast
  private var observer: MailboxObserver?
  private var snapshot: VoiceSnapshot = {
    var unavailable = VoiceSnapshot(hostEpoch: UUID())
    unavailable.updatedAt = .distantPast
    unavailable.inForeground = false
    return unavailable
  }()
  private let urlBridge = KeyboardOpenURLBridge()
  private let voiceBackend = KeyboardVoiceBackendCoordinator()
  private var hasTriggeredVoiceCapture = false
  private var pendingVoiceProbe: PendingVoiceProbe?
  private var voiceProbeTask: Task<Void, Never>?
  private var cachedConfiguredCapabilities: KeyboardVoiceCapabilities?

  // MARK: - Typing / Rime / Prediction State
  private var rime: OLRimeSession?
  private var rimeError: String?
  private var preedit = ""
  private var rawInput = ""
  private var candidates: [String] = []
  private enum CompositionChoice { case native(Int), supplementary(String) }
  private var compositionChoices: [CompositionChoice] = []
  private var nativeCandidates: [String] = []
  private var lexiconRequestPending = false
  private var lastLexiconRequest = Date.distantPast
  private lazy var predictionEngine = KeyboardPredictionEngine(
    url: Bundle.main.url(forResource: "lexicon", withExtension: "sqlite3", subdirectory: "Prediction"))
  private var candidateAnchor: CandidateAnchor?
  private var lastEnglishPredictionAnchor: CandidateAnchor?
  private var candidateRenderState: CandidateRenderState?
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
  private var rimeVocabularyError: String?

  // MARK: - Voice Session State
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
  private var liveLevel: Float = 0
  private var liveElapsedMs: UInt64 = 0
  private var livePartialText = ""
  private var pendingStart: UUID?
  private var startHandshake: KeyboardStartHandshake?
  private var webViewTask: Task<Void, Never>?
  private var activeRelayStreamID: UUID?
  private var webViewStopping = false
  private var pendingGeneratedPreview: KeyboardGeneratedPreview?
  private var confirmedPreviewID: UUID?
  private var returnedHostActivation: HostVoiceActivation?
  private var liveHostActivation: HostVoiceActivation?
  private var activeHostActivationID: UUID?
  private var ignoredHostActivationID: UUID?
  private var keyboardIsVisible = false
  private var returnedInsertionScheduled = false
  private var deliveringReturnedInsertion = false
  private var handoffInputAnchor: HandoffInputAnchor?
  private var foregroundHandoffID: UUID?
  private var selectedStyleID = KeyboardStyleSelection.load() {
    didSet { KeyboardStyleSelection.save(selectedStyleID) }
  }
  private var styleMenuCapabilities: KeyboardVoiceCapabilities?
  private var styleMenuSelection: String?
  private var styleMenuLanguage: InterfaceLanguage?
  private var outputMenuTargets: [KeyboardVoiceOption] = []
  private var outputMenuSelection: String?
  private var outputMenuLanguage: InterfaceLanguage?
  private var undoRecord: KeyboardUndoRecord?
  private var notice: String?
  private var noticeDismissTask: Task<Void, Never>?

  // MARK: - Space / Hold-to-Talk Voice State
  private var spaceSessionID: UUID?
  private var startingSpaceVoice = false
  private var awaitingSpaceTranslation = false
  private var spaceFinish: SpaceVoiceFinish?
  private var spaceTranslationTargets: [KeyboardVoiceOption] = []
  private var spaceOutputTarget: KeyboardVoiceOption?
  private var submitIntent: KeyboardSubmitIntent?
  private var spaceHoldTouchActive = false
  private var webViewAcceptedPCM = false

  // MARK: - Timers & Haptics
  private var requestTimeout: Timer?
  private var heartbeat: Timer?
  private var startAcknowledgementDeadline: Date?
  private var deleteTimer: Timer?
  private var deleteDocumentID: UUID?
  private var deleteRepeatCount = 0
  private var deleteWordModeActive = false
  private var lastReturnKeyType: UIReturnKeyType?
  private var lastPrimaryKeyEnabled: Bool?
  private let lightKeyFeedback = UIImpactFeedbackGenerator(style: .light)
  private let mediumKeyFeedback = UIImpactFeedbackGenerator(style: .medium)
  private let deleteKeyFeedback = UIImpactFeedbackGenerator(style: .rigid)
  private let voiceStartFeedback = UIImpactFeedbackGenerator(style: .heavy)
  private let voiceStopFeedback = UIImpactFeedbackGenerator(style: .medium)
  private let voiceErrorFeedback = UINotificationFeedbackGenerator()
  private let selectionFeedback = UISelectionFeedbackGenerator()

  // MARK: - UI Hierarchy
  private let root = UIStackView()
  private let header = UIView()
  private let toolbar = UIStackView()
  private let brandButton = UIButton(type: .system)
  private let undoButton = UIButton(type: .system)
  private let proposalButton = UIButton(type: .system)
  private let helpWriteButton = UIButton(type: .system)
  private let outputLanguageButton = UIButton(type: .system)
  private let styleButton = UIButton(type: .system)
  private let toolbarMicButton = UIButton(type: .custom)
  private let toolbarMicSpinner = UIActivityIndicatorView(style: .medium)
  private var toolbarMicHoldActive = false
  private let dismissButton = UIButton(type: .system)

  private let candidateScroll = UIScrollView()
  private let candidateRow = UIStackView()
  private let candidateToggle = UIButton(type: .system)
  private let candidateToggleDivider = UIView()
  private let candidatePanel = UIScrollView()
  private let candidateGrid = UIStackView()
  private var candidatePanelExpanded = false

  private let voiceStrip = UIStackView()
  private let voiceCancelButton = UIButton(type: .system)
  private let voiceSpinner = UIActivityIndicatorView(style: .medium)
  private let voiceWaveform = UIStackView()
  private var voiceWaveBars: [NSLayoutConstraint] = []
  private let voiceLabel = UILabel()
  private let voiceElapsedLabel = UILabel()
  private let voiceDoneButton = UIButton(type: .system)

  private let noticeBanner = UILabel()
  private let body = UIView()
  private let keyboardCanvas = NativeKeyboardCanvasView()
  private let translationArc = TranslationArcView()
  private let previewPanel = UIStackView()
  private let previewText = UITextView()
  private let previewCancel = UIButton(type: .system)
  private let insertPreview = UIButton(type: .system)
  private let spaceVoiceOverlay = SpaceVoiceOverlay()

  private var headerMode: HeaderMode = .toolbar
  private enum HeaderMode: Equatable { case toolbar, candidates, voice }
  private var headerMotion: UIViewPropertyAnimator?
  private enum BodyOverlayState: Equatable { case keyboard, candidates, preview }
  private var bodyOverlayState: BodyOverlayState = .keyboard
  private var bodyOverlayMotion: UIViewPropertyAnimator?
  private var bodyOverlayGeneration: UInt = 0
  private var bodyHeight: NSLayoutConstraint?
  private var rootHeight: NSLayoutConstraint?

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
  private var selectedStyleRequiresSetup: Bool {
    guard let id = selectedStyleID, let capabilities = configuredCapabilities else { return false }
    return capabilities.styleCatalog?.contains(where: { $0.id == id }) == true
      && !capabilities.styles.contains(where: { $0.id == id })
  }

  // MARK: - Lifecycle
  override init(nibName: String?, bundle: Bundle?) {
    super.init(nibName: nibName, bundle: bundle)
    hasDictationKey = true
  }
  required init?(coder: NSCoder) {
    super.init(coder: coder)
    hasDictationKey = true
  }

  override func loadView() {
    let keyboard = KeyboardAudioInputView(frame: .zero, inputViewStyle: .keyboard)
    keyboard.allowsSelfSizing = true
    keyboard.backgroundColor = .clear
    keyboard.isOpaque = false
    inputView = keyboard
  }

  override func viewDidLoad() {
    super.viewDidLoad()
    hasDictationKey = true
    inputView?.backgroundColor = .clear
    inputView?.isOpaque = false
    view.backgroundColor = .clear
    view.isOpaque = false
    view.clipsToBounds = false
    setupLayout()
    bindCanvasCallbacks()
    voiceBackend.onLocalSpeechProbeFinished = { [weak self] _, _ in
      self?.handleVoiceProbeSignal()
    }
    urlBridge.install(in: self)
    loadRime()
    reconnect()
    applyPreferencesToCanvas()
  }

  override func viewWillAppear(_ animated: Bool) {
    super.viewWillAppear(animated)
    hasDictationKey = true
    keyboardCanvas.needsGlobe = needsInputModeSwitchKey
    reconnect()
    updateReturnKey()
    updateAutoCapitalization()
  }

  override func viewDidAppear(_ animated: Bool) {
    super.viewDidAppear(animated)
    keyboardIsVisible = true
    refreshSystemLexicon()
    prepareFeedback()
    refreshConnectionIfNeeded(force: true)
    readState()
    if pendingStart == nil, needsIdleHostSync { ping() }
    UIAccessibility.post(notification: .layoutChanged, argument: nil)
  }

  override func viewWillDisappear(_ animated: Bool) {
    keyboardIsVisible = false
    commitComposition()
    clearPendingVoiceProbe()
    stopForDestinationChange()
    endDelete()
    toolbarMicHoldActive = false
    toolbarMicButton.layer.removeAnimation(forKey: "openless.toolbarMicPulse")
    keyboardCanvas.cancelAllTouches()
    voiceBackend.teardownWebView()
    requestTimeout?.invalidate(); requestTimeout = nil
    heartbeat?.invalidate(); heartbeat = nil
    noticeDismissTask?.cancel(); noticeDismissTask = nil
    headerMotion?.stopAnimation(true); headerMotion = nil
    bodyOverlayGeneration &+= 1
    if let motion = bodyOverlayMotion {
      motion.stopAnimation(false)
      if motion.state == .stopped { motion.finishAnimation(at: .current) }
      bodyOverlayMotion = nil
    }
    applyBodyOverlayStateImmediately(bodyOverlayState)
    observer = nil
    super.viewWillDisappear(animated)
  }

  override func didReceiveMemoryWarning() {
    super.didReceiveMemoryWarning()
    if activeVoiceMode == .none {
      voiceBackend.handleMemoryWarning()
    } else if activeVoiceMode != .hostPiP {
      cancelVoiceSession()
      voiceBackend.handleMemoryWarning()
      showNotice("内存不足，语音已停止。")
    }
  }

  override func viewDidLayoutSubviews() {
    super.viewDidLayoutSubviews()
    let landscape = view.bounds.width > 600
    let contentHeight = CGFloat(KeyboardSizing.bodyHeight(scale: preferences.keyboardScale,
      landscape: landscape, experience: .singleKeyboard))
    bodyHeight?.constant = contentHeight
    let noticeExtra: CGFloat = noticeBanner.isHidden ? 0 : 28
    rootHeight?.constant = contentHeight + 44 + 14 + noticeExtra + view.safeAreaInsets.bottom
  }

  override func viewWillLayoutSubviews() {
    super.viewWillLayoutSubviews()
    guard view.window != nil, DocumentIdentity.read(from: textDocumentProxy) != nil else { return }
    keyboardCanvas.needsGlobe = needsInputModeSwitchKey
  }

  override func traitCollectionDidChange(_ previousTraitCollection: UITraitCollection?) {
    super.traitCollectionDidChange(previousTraitCollection)
    updateToolbarMicAppearance(for: currentVoicePresentation())
  }

  override func textDidChange(_ textInput: (any UITextInput)?) {
    super.textDidChange(textInput)
    changedInput()
    updateReturnKey()
    updateAutoCapitalization()
    keyboardCanvas.calloutsAllowed = textDocumentProxy.isSecureTextEntry != true
    refreshTypingCandidates()
  }

  override func selectionDidChange(_ textInput: (any UITextInput)?) {
    super.selectionDidChange(textInput)
    changedInput()
    updateAutoCapitalization()
    if !selfEditing { refreshTypingCandidates() }
  }

  // MARK: - Layout Setup
  private func setupLayout() {
    root.axis = .vertical
    root.spacing = 4
    root.clipsToBounds = false
    root.translatesAutoresizingMaskIntoConstraints = false
    view.addSubview(root)
    NSLayoutConstraint.activate([
      root.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor),
      root.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor),
      root.topAnchor.constraint(equalTo: view.topAnchor, constant: 4),
      root.bottomAnchor.constraint(equalTo: view.safeAreaLayoutGuide.bottomAnchor, constant: -4),
    ])
    rootHeight = view.heightAnchor.constraint(equalToConstant: 266)
    rootHeight?.priority = .defaultHigh
    rootHeight?.isActive = true

    // Header (44pt unified toolbar / candidate bar / live voice strip)
    header.translatesAutoresizingMaskIntoConstraints = false
    header.heightAnchor.constraint(equalToConstant: 44).isActive = true
    root.addArrangedSubview(header)

    setupToolbar()
    setupCandidateBar()
    setupVoiceStrip()

    // Compact transient error / permission banner (hidden when idle)
    noticeBanner.font = .systemFont(ofSize: 12, weight: .medium)
    noticeBanner.textColor = .secondaryLabel
    noticeBanner.textAlignment = .center
    noticeBanner.numberOfLines = 1
    noticeBanner.lineBreakMode = .byTruncatingTail
    noticeBanner.accessibilityIdentifier = "keyboardTypingHint"
    noticeBanner.heightAnchor.constraint(equalToConstant: 24).isActive = true
    noticeBanner.isHidden = true
    root.addArrangedSubview(noticeBanner)

    // Body (native UIKit keyboard canvas + overlays)
    body.translatesAutoresizingMaskIntoConstraints = false
    body.clipsToBounds = false
    bodyHeight = body.heightAnchor.constraint(equalToConstant: KeyboardStyle.voicePanelHeight)
    bodyHeight?.isActive = true
    root.addArrangedSubview(body)

    keyboardCanvas.translatesAutoresizingMaskIntoConstraints = false
    body.addSubview(keyboardCanvas)
    NSLayoutConstraint.activate([
      keyboardCanvas.leadingAnchor.constraint(equalTo: body.leadingAnchor),
      keyboardCanvas.trailingAnchor.constraint(equalTo: body.trailingAnchor),
      keyboardCanvas.topAnchor.constraint(equalTo: body.topAnchor),
      keyboardCanvas.bottomAnchor.constraint(equalTo: body.bottomAnchor),
    ])

    // Expanded 4-column candidate grid
    candidatePanel.translatesAutoresizingMaskIntoConstraints = false
    candidatePanel.accessibilityIdentifier = "keyboardExpandedCandidates"
    candidatePanel.isHidden = true
    candidatePanel.alpha = 0
    candidatePanel.isUserInteractionEnabled = false
    candidatePanel.accessibilityElementsHidden = true
    candidatePanel.alwaysBounceVertical = true
    candidateGrid.axis = .vertical
    candidateGrid.spacing = 4
    candidateGrid.translatesAutoresizingMaskIntoConstraints = false
    candidatePanel.addSubview(candidateGrid)
    body.addSubview(candidatePanel)
    NSLayoutConstraint.activate([
      candidatePanel.leadingAnchor.constraint(equalTo: body.leadingAnchor),
      candidatePanel.trailingAnchor.constraint(equalTo: body.trailingAnchor),
      candidatePanel.topAnchor.constraint(equalTo: body.topAnchor),
      candidatePanel.bottomAnchor.constraint(equalTo: body.bottomAnchor),
      candidateGrid.leadingAnchor.constraint(equalTo: candidatePanel.contentLayoutGuide.leadingAnchor, constant: 4),
      candidateGrid.trailingAnchor.constraint(equalTo: candidatePanel.contentLayoutGuide.trailingAnchor, constant: -4),
      candidateGrid.topAnchor.constraint(equalTo: candidatePanel.contentLayoutGuide.topAnchor, constant: 4),
      candidateGrid.bottomAnchor.constraint(equalTo: candidatePanel.contentLayoutGuide.bottomAnchor, constant: -4),
      candidateGrid.widthAnchor.constraint(equalTo: candidatePanel.frameLayoutGuide.widthAnchor, constant: -8),
    ])

    // Translation arc selector overlay
    translationArc.translatesAutoresizingMaskIntoConstraints = false
    translationArc.isHidden = true
    translationArc.onChoose = { [weak self] in self?.chooseTranslation($0) }
    translationArc.onCancel = { [weak self] in
      if self?.awaitingSpaceTranslation == true { self?.cancelSpaceVoice() }
      else { self?.hideTranslationArc() }
    }
    body.addSubview(translationArc)
    NSLayoutConstraint.activate([
      translationArc.leadingAnchor.constraint(equalTo: body.leadingAnchor),
      translationArc.trailingAnchor.constraint(equalTo: body.trailingAnchor),
      translationArc.topAnchor.constraint(equalTo: body.topAnchor),
      translationArc.bottomAnchor.constraint(equalTo: body.bottomAnchor),
    ])

    // Help-Write preview overlay
    setupPreviewPanel()

    // Hold-to-talk slide-up 3-action fan overlay
    spaceVoiceOverlay.translatesAutoresizingMaskIntoConstraints = false
    view.addSubview(spaceVoiceOverlay)
    NSLayoutConstraint.activate([
      spaceVoiceOverlay.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor),
      spaceVoiceOverlay.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor),
      spaceVoiceOverlay.topAnchor.constraint(equalTo: view.topAnchor),
      spaceVoiceOverlay.bottomAnchor.constraint(equalTo: view.safeAreaLayoutGuide.bottomAnchor),
    ])
    spaceVoiceOverlay.onAction = { [weak self] action in
      if action == .cancel { self?.cancelSpaceVoice() }
      else { self?.finishSpaceVoice(action) }
    }
  }

  private func setupToolbar() {
    toolbar.axis = .horizontal
    toolbar.alignment = .center
    toolbar.spacing = 4
    toolbar.isLayoutMarginsRelativeArrangement = true
    toolbar.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 0, leading: 6, bottom: 0, trailing: 6)
    toolbar.translatesAutoresizingMaskIntoConstraints = false
    header.addSubview(toolbar)
    NSLayoutConstraint.activate([
      toolbar.leadingAnchor.constraint(equalTo: header.leadingAnchor),
      toolbar.trailingAnchor.constraint(equalTo: header.trailingAnchor),
      toolbar.topAnchor.constraint(equalTo: header.topAnchor),
      toolbar.bottomAnchor.constraint(equalTo: header.bottomAnchor),
    ])

    // Brand button
    var brandCfg = UIButton.Configuration.plain()
    brandCfg.contentInsets = .zero
    if let artwork = UIImage(named: "OpenLessBrand") {
      let size = CGSize(width: 24, height: 24)
      brandCfg.image = UIGraphicsImageRenderer(size: size).image { _ in
        artwork.draw(in: CGRect(origin: .zero, size: size))
      }.withRenderingMode(.alwaysOriginal)
    } else {
      brandCfg.title = "OL"
      brandCfg.baseForegroundColor = .label
    }
    brandButton.configuration = brandCfg
    brandButton.accessibilityLabel = "打开 OpenLess 设置"
    brandButton.accessibilityIdentifier = "keyboardBrand"
    brandButton.widthAnchor.constraint(equalToConstant: 36).isActive = true
    brandButton.heightAnchor.constraint(equalToConstant: 44).isActive = true
    brandButton.addAction(UIAction { [weak self] _ in self?.openApp() }, for: .touchUpInside)
    addButtonFeedback(brandButton, kind: .control)
    toolbar.addArrangedSubview(brandButton)

    // Contextual Undo (appears briefly after voice insertion)
    var undoCfg = UIButton.Configuration.tinted()
    undoCfg.cornerStyle = .capsule
    undoCfg.image = UIImage(systemName: "arrow.uturn.backward")
    undoCfg.preferredSymbolConfigurationForImage = UIImage.SymbolConfiguration(pointSize: 12, weight: .semibold)
    undoCfg.contentInsets = NSDirectionalEdgeInsets(top: 6, leading: 10, bottom: 6, trailing: 10)
    undoButton.configuration = undoCfg
    undoButton.accessibilityIdentifier = "keyboardUndo"
    undoButton.accessibilityLabel = "撤销"
    undoButton.heightAnchor.constraint(equalToConstant: 32).isActive = true
    undoButton.isHidden = true
    undoButton.addAction(UIAction { [weak self] _ in self?.undoLastInsertion() }, for: .touchUpInside)
    addButtonFeedback(undoButton, kind: .control)
    toolbar.addArrangedSubview(undoButton)

    // Contextual vocabulary proposals
    proposalButton.showsMenuAsPrimaryAction = true
    proposalButton.accessibilityIdentifier = "keyboardCorrectionProposals"
    proposalButton.setImage(UIImage(systemName: "checkmark.bubble"), for: .normal)
    proposalButton.tintColor = KeyboardStyle.accent
    proposalButton.widthAnchor.constraint(equalToConstant: 40).isActive = true
    proposalButton.heightAnchor.constraint(equalToConstant: 44).isActive = true
    proposalButton.isHidden = true
    addButtonFeedback(proposalButton, kind: .control)
    toolbar.addArrangedSubview(proposalButton)

    let spacer = UIView()
    spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
    toolbar.addArrangedSubview(spacer)

    // Help-Write quick button
    var helpCfg = UIButton.Configuration.plain()
    helpCfg.image = UIImage(systemName: "pencil.and.outline")
    helpCfg.preferredSymbolConfigurationForImage = UIImage.SymbolConfiguration(pointSize: 15, weight: .medium)
    helpCfg.baseForegroundColor = .label
    helpCfg.contentInsets = .zero
    helpWriteButton.configuration = helpCfg
    helpWriteButton.accessibilityIdentifier = "keyboardHelpWrite"
    helpWriteButton.accessibilityLabel = "帮我写"
    helpWriteButton.widthAnchor.constraint(equalToConstant: 34).isActive = true
    helpWriteButton.heightAnchor.constraint(equalToConstant: 44).isActive = true
    helpWriteButton.addAction(UIAction { [weak self] _ in self?.startVoice(kind: .helpWrite) }, for: .touchUpInside)
    addButtonFeedback(helpWriteButton, kind: .control)
    toolbar.addArrangedSubview(helpWriteButton)

    // Translation output language menu button
    var outCfg = UIButton.Configuration.plain()
    outCfg.image = UIImage(systemName: "character.bubble")
    outCfg.imagePadding = 3
    outCfg.preferredSymbolConfigurationForImage = UIImage.SymbolConfiguration(pointSize: 13, weight: .medium)
    outCfg.baseForegroundColor = .label
    outCfg.contentInsets = NSDirectionalEdgeInsets(top: 4, leading: 6, bottom: 4, trailing: 6)
    outputLanguageButton.configuration = outCfg
    outputLanguageButton.titleLabel?.lineBreakMode = .byTruncatingTail
    outputLanguageButton.accessibilityIdentifier = "keyboardOutputLanguage"
    outputLanguageButton.showsMenuAsPrimaryAction = true
    outputLanguageButton.heightAnchor.constraint(equalToConstant: 44).isActive = true
    outputLanguageButton.widthAnchor.constraint(lessThanOrEqualToConstant: 86).isActive = true
    addButtonFeedback(outputLanguageButton, kind: .control)
    toolbar.addArrangedSubview(outputLanguageButton)

    // Style capsule selector
    var styleCfg = UIButton.Configuration.filled()
    styleCfg.baseBackgroundColor = KeyboardStyle.key
    styleCfg.baseForegroundColor = .label
    styleCfg.cornerStyle = .capsule
    styleCfg.image = UIImage(systemName: "chevron.down")
    styleCfg.imagePlacement = .trailing
    styleCfg.imagePadding = 3
    styleCfg.preferredSymbolConfigurationForImage = UIImage.SymbolConfiguration(pointSize: 9, weight: .semibold)
    styleCfg.contentInsets = NSDirectionalEdgeInsets(top: 6, leading: 9, bottom: 6, trailing: 7)
    styleButton.configuration = styleCfg
    styleButton.accessibilityIdentifier = "keyboardStylePicker"
    styleButton.showsMenuAsPrimaryAction = true
    styleButton.titleLabel?.lineBreakMode = .byTruncatingTail
    styleButton.heightAnchor.constraint(equalToConstant: 32).isActive = true
    styleButton.widthAnchor.constraint(lessThanOrEqualToConstant: 96).isActive = true
    addButtonFeedback(styleButton, kind: .control)
    toolbar.addArrangedSubview(styleButton)

    // Top-bar voice mic pill (36pt capsule; tap toggles dictation, hold-and-slide opens voice fan)
    toolbarMicButton.layer.cornerRadius = 18
    toolbarMicButton.layer.cornerCurve = .continuous
    toolbarMicButton.accessibilityIdentifier = "keyboardToolbarMic"
    toolbarMicButton.accessibilityLabel = uiText.text("语音输入")
    toolbarMicButton.widthAnchor.constraint(equalToConstant: 50).isActive = true
    toolbarMicButton.heightAnchor.constraint(equalToConstant: 36).isActive = true
    toolbarMicButton.setContentCompressionResistancePriority(.required, for: .horizontal)
    toolbarMicButton.setContentHuggingPriority(.required, for: .horizontal)
    toolbarMicButton.addAction(UIAction { [weak self] _ in self?.handleToolbarMicTap() }, for: .touchUpInside)
    addButtonFeedback(toolbarMicButton, kind: .control, event: .touchDown)
    let micHold = UILongPressGestureRecognizer(target: self, action: #selector(handleToolbarMicLongPress(_:)))
    micHold.minimumPressDuration = 0.28
    micHold.cancelsTouchesInView = true
    toolbarMicButton.addGestureRecognizer(micHold)

    toolbarMicSpinner.hidesWhenStopped = true
    toolbarMicSpinner.isUserInteractionEnabled = false
    toolbarMicSpinner.transform = CGAffineTransform(scaleX: 0.78, y: 0.78)
    toolbarMicSpinner.translatesAutoresizingMaskIntoConstraints = false
    toolbarMicButton.addSubview(toolbarMicSpinner)
    NSLayoutConstraint.activate([
      toolbarMicSpinner.centerXAnchor.constraint(equalTo: toolbarMicButton.centerXAnchor),
      toolbarMicSpinner.centerYAnchor.constraint(equalTo: toolbarMicButton.centerYAnchor),
    ])
    toolbar.addArrangedSubview(toolbarMicButton)

    // Dismiss keyboard button
    dismissButton.setImage(UIImage(systemName: "keyboard.chevron.compact.down"), for: .normal)
    dismissButton.tintColor = .secondaryLabel
    dismissButton.accessibilityLabel = "收起键盘"
    dismissButton.widthAnchor.constraint(equalToConstant: 34).isActive = true
    dismissButton.heightAnchor.constraint(equalToConstant: 44).isActive = true
    dismissButton.addAction(UIAction { [weak self] _ in self?.dismissFromUser() }, for: .touchUpInside)
    addButtonFeedback(dismissButton, kind: .control)
    toolbar.addArrangedSubview(dismissButton)
  }

  private func setupCandidateBar() {
    candidateScroll.translatesAutoresizingMaskIntoConstraints = false
    candidateScroll.showsHorizontalScrollIndicator = false
    candidateScroll.contentInsetAdjustmentBehavior = .never
    candidateScroll.accessibilityIdentifier = "keyboardCandidates"
    candidateScroll.isHidden = true
    candidateScroll.alpha = 0
    if #available(iOS 26, *) {
      candidateScroll.topEdgeEffect.isHidden = true
      candidateScroll.bottomEdgeEffect.isHidden = true
      candidateScroll.leftEdgeEffect.isHidden = true
      candidateScroll.rightEdgeEffect.isHidden = true
    }
    header.addSubview(candidateScroll)

    candidateRow.axis = .horizontal
    candidateRow.spacing = 6
    candidateRow.alignment = .center
    candidateRow.translatesAutoresizingMaskIntoConstraints = false
    candidateScroll.addSubview(candidateRow)

    candidateToggle.translatesAutoresizingMaskIntoConstraints = false
    candidateToggle.tintColor = .label
    candidateToggle.setImage(UIImage(systemName: "chevron.down"), for: .normal)
    candidateToggle.accessibilityLabel = uiText.text("展开候选")
    candidateToggle.accessibilityValue = "collapsed"
    candidateToggle.accessibilityIdentifier = "keyboardExpandCandidates"
    candidateToggle.isHidden = true
    candidateToggle.addAction(UIAction { [weak self] _ in
      guard let self, !self.localPhase.isBusy, !self.candidates.isEmpty else { return }
      self.candidatePanelExpanded.toggle()
      self.candidateRenderState = nil
      self.updateCandidates()
    }, for: .touchUpInside)
    header.addSubview(candidateToggle)

    candidateToggleDivider.backgroundColor = .separator
    candidateToggleDivider.translatesAutoresizingMaskIntoConstraints = false
    candidateToggleDivider.isHidden = true
    header.addSubview(candidateToggleDivider)

    NSLayoutConstraint.activate([
      candidateScroll.leadingAnchor.constraint(equalTo: header.leadingAnchor),
      candidateScroll.trailingAnchor.constraint(equalTo: candidateToggle.leadingAnchor),
      candidateScroll.topAnchor.constraint(equalTo: header.topAnchor),
      candidateScroll.bottomAnchor.constraint(equalTo: header.bottomAnchor),
      candidateToggle.trailingAnchor.constraint(equalTo: header.trailingAnchor),
      candidateToggle.topAnchor.constraint(equalTo: header.topAnchor),
      candidateToggle.bottomAnchor.constraint(equalTo: header.bottomAnchor),
      candidateToggle.widthAnchor.constraint(equalToConstant: 44),
      candidateToggleDivider.widthAnchor.constraint(equalToConstant: 0.5),
      candidateToggleDivider.leadingAnchor.constraint(equalTo: candidateScroll.trailingAnchor),
      candidateToggleDivider.topAnchor.constraint(equalTo: header.topAnchor, constant: 8),
      candidateToggleDivider.bottomAnchor.constraint(equalTo: header.bottomAnchor, constant: -8),
      candidateRow.leadingAnchor.constraint(equalTo: candidateScroll.contentLayoutGuide.leadingAnchor, constant: 6),
      candidateRow.trailingAnchor.constraint(equalTo: candidateScroll.contentLayoutGuide.trailingAnchor, constant: -6),
      candidateRow.topAnchor.constraint(equalTo: candidateScroll.contentLayoutGuide.topAnchor),
      candidateRow.bottomAnchor.constraint(equalTo: candidateScroll.contentLayoutGuide.bottomAnchor),
      candidateRow.heightAnchor.constraint(equalTo: candidateScroll.frameLayoutGuide.heightAnchor),
    ])
  }

  private func setupVoiceStrip() {
    voiceStrip.axis = .horizontal
    voiceStrip.alignment = .center
    voiceStrip.spacing = 8
    voiceStrip.isLayoutMarginsRelativeArrangement = true
    voiceStrip.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 0, leading: 8, bottom: 0, trailing: 8)
    voiceStrip.translatesAutoresizingMaskIntoConstraints = false
    voiceStrip.isHidden = true
    voiceStrip.alpha = 0
    header.addSubview(voiceStrip)
    NSLayoutConstraint.activate([
      voiceStrip.leadingAnchor.constraint(equalTo: header.leadingAnchor),
      voiceStrip.trailingAnchor.constraint(equalTo: header.trailingAnchor),
      voiceStrip.topAnchor.constraint(equalTo: header.topAnchor),
      voiceStrip.bottomAnchor.constraint(equalTo: header.bottomAnchor),
    ])

    var cancelCfg = UIButton.Configuration.filled()
    cancelCfg.cornerStyle = .capsule
    cancelCfg.baseBackgroundColor = KeyboardStyle.auxiliary
    cancelCfg.baseForegroundColor = .label
    cancelCfg.image = UIImage(systemName: "xmark")
    cancelCfg.preferredSymbolConfigurationForImage = UIImage.SymbolConfiguration(pointSize: 12, weight: .semibold)
    cancelCfg.contentInsets = NSDirectionalEdgeInsets(top: 6, leading: 8, bottom: 6, trailing: 8)
    voiceCancelButton.configuration = cancelCfg
    voiceCancelButton.accessibilityLabel = uiText.text("取消录音")
    voiceCancelButton.accessibilityIdentifier = "keyboardVoiceCancel"
    voiceCancelButton.widthAnchor.constraint(equalToConstant: 32).isActive = true
    voiceCancelButton.heightAnchor.constraint(equalToConstant: 32).isActive = true
    voiceCancelButton.addAction(UIAction { [weak self] _ in self?.voiceAction(.cancel) }, for: .touchUpInside)
    addButtonFeedback(voiceCancelButton, kind: .control)
    voiceStrip.addArrangedSubview(voiceCancelButton)

    voiceSpinner.hidesWhenStopped = true
    voiceSpinner.color = .secondaryLabel
    voiceStrip.addArrangedSubview(voiceSpinner)

    voiceWaveform.axis = .horizontal
    voiceWaveform.alignment = .center
    voiceWaveform.spacing = 2.5
    voiceWaveform.setContentHuggingPriority(.required, for: .horizontal)
    voiceWaveform.setContentCompressionResistancePriority(.required, for: .horizontal)
    for index in 0..<11 {
      let bar = UIView()
      bar.backgroundColor = index < 6 ? .systemTeal : KeyboardStyle.accent
      bar.layer.cornerRadius = 1.5
      let h = bar.heightAnchor.constraint(equalToConstant: 4)
      NSLayoutConstraint.activate([bar.widthAnchor.constraint(equalToConstant: 3), h])
      voiceWaveBars.append(h)
      voiceWaveform.addArrangedSubview(bar)
    }
    voiceStrip.addArrangedSubview(voiceWaveform)

    voiceLabel.font = .systemFont(ofSize: 13, weight: .medium)
    voiceLabel.textColor = .label
    voiceLabel.lineBreakMode = .byTruncatingHead
    voiceLabel.setContentHuggingPriority(.defaultLow, for: .horizontal)
    voiceLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    voiceLabel.accessibilityIdentifier = "keyboardVoiceTranscript"
    voiceStrip.addArrangedSubview(voiceLabel)

    voiceElapsedLabel.font = .monospacedDigitSystemFont(ofSize: 12, weight: .medium)
    voiceElapsedLabel.textColor = .secondaryLabel
    voiceElapsedLabel.setContentHuggingPriority(.required, for: .horizontal)
    voiceElapsedLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
    voiceStrip.addArrangedSubview(voiceElapsedLabel)

    var doneCfg = UIButton.Configuration.filled()
    doneCfg.cornerStyle = .capsule
    doneCfg.baseBackgroundColor = KeyboardStyle.accent
    doneCfg.baseForegroundColor = .white
    doneCfg.image = UIImage(systemName: "checkmark")
    doneCfg.preferredSymbolConfigurationForImage = UIImage.SymbolConfiguration(pointSize: 12, weight: .bold)
    doneCfg.contentInsets = NSDirectionalEdgeInsets(top: 6, leading: 10, bottom: 6, trailing: 10)
    voiceDoneButton.configuration = doneCfg
    voiceDoneButton.accessibilityLabel = uiText.text("完成")
    voiceDoneButton.accessibilityIdentifier = "keyboardVoiceDone"
    voiceDoneButton.heightAnchor.constraint(equalToConstant: 32).isActive = true
    voiceDoneButton.addAction(UIAction { [weak self] _ in self?.voiceAction(.stop) }, for: .touchUpInside)
    addButtonFeedback(voiceDoneButton, kind: .control)
    voiceStrip.addArrangedSubview(voiceDoneButton)
  }

  private func setupPreviewPanel() {
    previewPanel.axis = .vertical
    previewPanel.spacing = 8
    previewPanel.isLayoutMarginsRelativeArrangement = true
    previewPanel.directionalLayoutMargins = NSDirectionalEdgeInsets(top: 10, leading: 10, bottom: 8, trailing: 10)
    previewPanel.backgroundColor = .secondarySystemBackground
    previewPanel.layer.cornerRadius = 12
    previewPanel.layer.cornerCurve = .continuous
    previewPanel.translatesAutoresizingMaskIntoConstraints = false
    previewPanel.isHidden = true
    previewPanel.alpha = 0
    previewPanel.isUserInteractionEnabled = false
    previewPanel.accessibilityElementsHidden = true

    previewText.isEditable = false
    previewText.font = .preferredFont(forTextStyle: .body)
    previewText.adjustsFontForContentSizeCategory = true
    previewText.backgroundColor = .clear
    previewText.accessibilityLabel = "帮写结果预览"

    var cancelCfg = UIButton.Configuration.tinted()
    cancelCfg.cornerStyle = .capsule
    cancelCfg.title = "取消"
    previewCancel.configuration = cancelCfg
    previewCancel.heightAnchor.constraint(equalToConstant: 40).isActive = true
    previewCancel.addAction(UIAction { [weak self] _ in self?.voiceAction(.cancel) }, for: .touchUpInside)

    var insertCfg = UIButton.Configuration.filled()
    insertCfg.cornerStyle = .capsule
    insertCfg.baseBackgroundColor = KeyboardStyle.accent
    insertCfg.baseForegroundColor = .white
    insertCfg.title = "插入"
    insertPreview.configuration = insertCfg
    insertPreview.heightAnchor.constraint(equalToConstant: 40).isActive = true
    insertPreview.addAction(UIAction { [weak self] _ in self?.confirmHelpWriteInsertion() }, for: .touchUpInside)
    addButtonFeedback(insertPreview, kind: .input)

    let actions = UIStackView(arrangedSubviews: [previewCancel, insertPreview])
    actions.axis = .horizontal
    actions.spacing = 10
    actions.distribution = .fillEqually

    previewPanel.addArrangedSubview(previewText)
    previewPanel.addArrangedSubview(actions)
    body.addSubview(previewPanel)
    NSLayoutConstraint.activate([
      previewPanel.leadingAnchor.constraint(equalTo: body.leadingAnchor, constant: 4),
      previewPanel.trailingAnchor.constraint(equalTo: body.trailingAnchor, constant: -4),
      previewPanel.topAnchor.constraint(equalTo: body.topAnchor, constant: 4),
      previewPanel.bottomAnchor.constraint(equalTo: body.bottomAnchor, constant: -4),
    ])
  }

  private func bindCanvasCallbacks() {
    keyboardCanvas.onKeyFeedback = { [weak self] kind in
      guard let self else { return }
      switch kind {
      case .character: self.feedback(kind: .input)
      case .space, .shift, .page, .languageToggle, .primary: self.feedback(kind: .modifier)
      case .mic, .globe: self.feedback(kind: .control)
      case .backspace, .spacer: break
      }
    }
    keyboardCanvas.onGlobeTouch = { [weak self] sender, event in
      self?.handleInputModeList(from: sender, with: event)
    }
    keyboardCanvas.onCharacter = { [weak self] text in self?.handleCharacterInput(text) }
    keyboardCanvas.onShiftTap = { [weak self] in self?.toggleShift() }
    keyboardCanvas.onShiftDoubleTap = { [weak self] in self?.lockCaps() }
    keyboardCanvas.onBackspaceDown = { [weak self] in self?.beginDelete() }
    keyboardCanvas.onBackspaceUp = { [weak self] in self?.endDelete() }
    keyboardCanvas.onLanguageToggle = { [weak self] in self?.toggleLanguage() }
    keyboardCanvas.onPageChange = { [weak self] _ in self?.commitComposition() }
    keyboardCanvas.onSpaceTap = { [weak self] in self?.spaceTapped() }
    keyboardCanvas.onSpaceCursorMove = { [weak self] offset in
      guard let self else { return }
      self.feedback(kind: .cursor)
      self.adjustTextPosition(by: offset)
    }
    keyboardCanvas.onSpaceCursorStateChange = { [weak self] active in
      if active { self?.commitComposition(); self?.feedback(kind: .control) }
    }
    keyboardCanvas.onPrimaryTap = { [weak self] in self?.pressReturn() }
    keyboardCanvas.onMicTap = { [weak self] in self?.handleMicTap() }
    keyboardCanvas.onVoiceHoldBegin = { [weak self] in self?.beginSpaceVoice() }
    keyboardCanvas.onVoiceHoldMove = { [weak self] point in
      guard let self else { return }
      self.moveSpaceVoice(to: self.view.convert(point, from: self.keyboardCanvas))
    }
    keyboardCanvas.onVoiceHoldEnd = { [weak self] point in
      guard let self else { return }
      self.endSpaceVoice(at: self.view.convert(point, from: self.keyboardCanvas))
    }
    keyboardCanvas.onVoiceHoldCancel = { [weak self] in self?.cancelSpaceVoice() }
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
    if hasFullAccess { mailbox = try? SharedContainer.openMailbox() } else { mailbox = nil }
    voiceBackend.mailbox = mailbox
    if let data = UserDefaults.standard.data(forKey: SharedContract.preferencesKey),
      let prefs = try? SharedContract.decode(KeyboardPreferences.self, from: data), prefs.version == 1 {
      preferences = prefs
    }
    if let saved = try? mailbox?.value(KeyboardPreferences.self, for: SharedContract.preferencesKey),
      saved.version == 1 {
      preferences = saved
    }
    observer = MailboxObserver(name: SharedContainer.stateNotification) { [weak self] in
      self?.readState()
    }
    if previous != preferences { applyPreferencesToCanvas() }
    clearNotice()
    readState()
    refreshVoice()
  }

  private func applyPreferencesToCanvas() {
    lastEnglishPredictionAnchor = nil
    candidateRenderState = nil
    keyboardCanvas.language = preferences.language
    keyboardCanvas.interfaceLanguage = interfacePreferences.language
    keyboardCanvas.spaceHoldRecording = preferences.usesSpaceRecording
    keyboardCanvas.voiceButtonPlacement = preferences.voiceButtonPlacement
    keyboardCanvas.isComposingPinyin = !preedit.isEmpty
    toolbarMicButton.isHidden = preferences.voiceButtonPlacement != .toolbar
    if preferences.language == .chinese { keyboardCanvas.shiftState = .lowercased }
    else { updateAutoCapitalization() }
    view.setNeedsLayout()
    updateReturnKey()
    updateCandidates()
    refreshVoice()
  }

  private func savePreferences() {
    if let data = try? SharedContract.encode(preferences) {
      UserDefaults.standard.set(data, forKey: SharedContract.preferencesKey)
    }
    try? mailbox?.set(preferences, for: SharedContract.preferencesKey)
    SharedContainer.post(SharedContainer.stateNotification)
  }

  // MARK: - Rime & Lexicon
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
      rimeError = error.localizedDescription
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
    } catch { /* Keep base pinyin usable. */ }
    let changed = revision != lastVocabularyRevision || phrases != lastVocabularyPhrases
    guard changed || rime.vocabularyImportError != nil else { return }
    guard Date() >= vocabularyRetryAfter else { return }
    var error: NSError?
    let outcome = rime.importConfirmedPhrases(phrases, revision: revision, error: &error)
    switch outcome {
    case .applied, .unchanged, .deferred:
      lastVocabularyRevision = revision
      lastVocabularyPhrases = phrases
      rimeVocabularyError = nil
      vocabularyRetryAfter = .distantPast
    case .failed:
      lastVocabularyRevision = nil
      rimeVocabularyError = error?.localizedDescription ?? rime.vocabularyImportError?.localizedDescription
      vocabularyRetryAfter = Date().addingTimeInterval(3)
    @unknown default:
      lastVocabularyRevision = nil
      vocabularyRetryAfter = Date().addingTimeInterval(3)
    }
  }

  private func refreshVocabularyProposals() {
    proposalButton.isHidden = true
    guard hasFullAccess, !localPhase.isBusy, let mailbox,
      let proposals = try? mailbox.value(VocabularyProposals.self, for: VocabularyProposals.mailboxKey),
      let words = try? mailbox.value(VocabularySnapshot.self, for: VocabularySnapshot.mailboxKey),
      (try? proposals.validate()) != nil, (try? words.validate()) != nil,
      proposals.generation == words.generation, !proposals.visible().isEmpty else { return }
    let menus: [UIMenuElement] = proposals.visible().map { proposal in
      UIMenu(title: proposal.phrase, children: [
        UIAction(title: uiText.text("添加到词典")) { [weak self] _ in
          self?.sendVocabularyDecision(.init(action: .accept, proposalID: proposal.id, expectedGeneration: proposals.generation))
        },
        UIAction(title: uiText.text("忽略")) { [weak self] _ in
          self?.sendVocabularyDecision(.init(action: .reject, proposalID: proposal.id, expectedGeneration: proposals.generation))
        }
      ])
    }
    let dismiss = UIAction(title: uiText.text("关闭")) { [weak self] _ in
      self?.sendVocabularyDecision(.init(action: .dismiss, proposalID: nil, expectedGeneration: proposals.generation))
    }
    proposalButton.menu = UIMenu(title: uiText.text("纠正建议"), children: menus + [dismiss])
    proposalButton.isHidden = false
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
      proposalButton.isHidden = true
    } catch {
      showNotice("无法保存纠正建议，请重试。")
    }
  }

  // MARK: - Typing & Editing
  private func changedInput() {
    guard !selfEditing else { return }
    guard let documentID = DocumentIdentity.read(from: textDocumentProxy) else {
      endDelete()
      stopForDestinationChange()
      lastDocumentID = nil
      _ = rime?.clearComposition()
      preedit = ""; rawInput = ""; candidates = []; hasMarkedText = false; hasNextPage = false
      keyboardCanvas.isComposingPinyin = false
      updateCandidates()
      refreshVoice()
      return
    }
    let unchangedHandoff = handoffInputAnchor.map { anchor in
      anchor.target == target && anchor.before == textDocumentProxy.documentContextBeforeInput
        && anchor.after == textDocumentProxy.documentContextAfterInput
        && anchor.selection == textDocumentProxy.selectedText
    } ?? false
    if !unchangedHandoff { revision &+= 1; handoffInputAnchor = nil }
    let newlyAttached = lastDocumentID != documentID
    if newlyAttached {
      endDelete()
      lastDocumentID = documentID
      _ = rime?.clearComposition()
      preedit = ""; rawInput = ""; candidates = []; hasMarkedText = false; hasNextPage = false
      keyboardCanvas.isComposingPinyin = false
      updateCandidates()
    }
    if let activeTarget, activeTarget != target { stopForDestinationChange() }
    if newlyAttached, keyboardIsVisible, pendingStart == nil, needsIdleHostSync { ping() }
    scheduleReturnedVoiceInsertion()
  }

  private func handleCharacterInput(_ text: String) {
    clearNotice()
    if activeClient != nil { stopForDestinationChange() }
    lastSpaceTapUptime = 0

    if preferences.language == .chinese, keyboardCanvas.layoutPage == .alphabetic,
      let rime, text.count == 1, let code = text.unicodeScalars.first?.value,
      (97...122).contains(code) {
      let result = rime.processKey(Int32(code))
      apply(result)
      if !result.handled { edit { textDocumentProxy.insertText(text) } }
    } else {
      commitComposition()
      // Apply subtle English autocorrection before terminal punctuation
      if preferences.language == .english, text.count == 1, ",.!?;:".contains(text) {
        applyEnglishAutocorrectionIfEligible()
      }
      edit { textDocumentProxy.insertText(text) }
      if keyboardCanvas.shiftState == .uppercased {
        keyboardCanvas.shiftState = .lowercased
      }
      if keyboardCanvas.layoutPage != .alphabetic, text == " " {
        keyboardCanvas.layoutPage = .alphabetic
      }
    }
    updateAutoCapitalization()
    refreshTypingCandidates()
  }

  private func toggleShift() {
    if preferences.language == .chinese && !preedit.isEmpty, let rime {
      // Shift acts as syllable separator (') while composing Pinyin
      apply(rime.processKey(Int32(Character("'").asciiValue ?? 39)))
      return
    }
    switch keyboardCanvas.shiftState {
    case .lowercased: keyboardCanvas.shiftState = .uppercased
    case .uppercased, .capsLocked: keyboardCanvas.shiftState = .lowercased
    }
  }

  private func lockCaps() {
    keyboardCanvas.shiftState = keyboardCanvas.shiftState == .capsLocked ? .lowercased : .capsLocked
  }

  private func toggleLanguage() {
    stopForDestinationChange()
    commitComposition()
    preferences.language = preferences.language == .chinese ? .english : .chinese
    englishWord = ""
    candidates = []
    keyboardCanvas.layoutPage = .alphabetic
    savePreferences()
    if hasFullAccess && hasTriggeredVoiceCapture && preferences.voiceCaptureRoute == .automatic
      && !voiceBackend.isWebKitCircuitBroken {
      voiceBackend.probeLocalSpeech(language: preferences.language)
    }
    applyPreferencesToCanvas()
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
      // Double-tap space inserts ". " when following a word character in non-sensitive fields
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
    if keyboardCanvas.layoutPage != .alphabetic {
      keyboardCanvas.layoutPage = .alphabetic
    }
    updateAutoCapitalization()
    refreshTypingCandidates()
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

  private func pressReturn() {
    guard primaryKeyEnabled else { return }
    if !preedit.isEmpty {
      commitRawComposition()
      return
    }
    edit { textDocumentProxy.insertText("\n") }
    updateAutoCapitalization()
    refreshTypingCandidates()
  }

  private func adjustTextPosition(by offset: Int) {
    commitComposition()
    edit { textDocumentProxy.adjustTextPosition(byCharacterOffset: offset) }
  }

  private func updateAutoCapitalization() {
    guard preferences.language == .english, keyboardCanvas.layoutPage == .alphabetic,
      keyboardCanvas.shiftState != .capsLocked else { return }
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
    keyboardCanvas.shiftState = shouldCap ? .uppercased : .lowercased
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
    keyboardCanvas.isComposingPinyin = !preedit.isEmpty
    candidateScroll.accessibilityValue = rawInput
    nativeCandidates = result.candidates
    hasNextPage = result.hasNextPage
    if preedit.isEmpty { compositionChoices = []; updateChineseCandidates() }
    else { updateCompositionCandidates() }
  }

  private func edit(_ operation: () -> Void) {
    guard DocumentIdentity.read(from: textDocumentProxy) != nil else {
      stopForDestinationChange()
      return
    }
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

  private func delete(byWord: Bool = false) {
    if activeClient != nil { stopForDestinationChange() }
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
    updateAutoCapitalization()
    refreshTypingCandidates()
  }

  private func wordDeleteLength(in context: String) -> Int {
    var remaining = Substring(context)
    var deleted = 0
    while let last = remaining.last, last.isWhitespace && !last.isNewline {
      remaining = remaining.dropLast()
      deleted += 1
    }
    if let last = remaining.last, last.isNewline {
      return max(1, deleted + (deleted == 0 ? 1 : 0))
    }
    let isHan: (Character) -> Bool = { ch in
      ch.unicodeScalars.allSatisfy { (0x3400...0x9fff).contains($0.value) }
    }
    if let last = remaining.last, isHan(last) {
      return min(remaining.count, 2) + deleted
    }
    while let last = remaining.last, !last.isWhitespace && !last.isNewline && !isHan(last) {
      remaining = remaining.dropLast()
      deleted += 1
      if deleted >= 24 { break }
    }
    return max(1, deleted)
  }

  private var hasContentToDelete: Bool {
    if !preedit.isEmpty || textDocumentProxy.selectedText?.isEmpty == false {
      return true
    }
    if textDocumentProxy.isSecureTextEntry == true {
      return textDocumentProxy.hasText
    }
    guard textDocumentProxy.hasText else { return false }
    if let before = textDocumentProxy.documentContextBeforeInput {
      return !before.isEmpty
    }
    return true
  }

  private func beginDelete() {
    endDelete()
    guard let documentID = DocumentIdentity.read(from: textDocumentProxy) else { return }
    deleteDocumentID = documentID
    deleteRepeatCount = 0
    deleteWordModeActive = false
    prepareFeedback()
    feedback(kind: .delete)
    delete()
    let delay = Timer(timeInterval: DeleteTiming.delay, repeats: false) { [weak self] _ in
      MainActor.assumeIsolated {
        guard let self, self.repeatDelete() else { return }
        self.scheduleDeleteRepeatTimer(interval: DeleteTiming.interval)
      }
    }
    deleteTimer = delay
    RunLoop.main.add(delay, forMode: .common)
  }

  private func scheduleDeleteRepeatTimer(interval: TimeInterval) {
    deleteTimer?.invalidate()
    let repeating = Timer(timeInterval: interval, repeats: true) { [weak self] _ in
      MainActor.assumeIsolated { _ = self?.repeatDelete() }
    }
    deleteTimer = repeating
    RunLoop.main.add(repeating, forMode: .common)
  }

  private func repeatDelete() -> Bool {
    guard let deleteDocumentID, deleteDocumentID == DocumentIdentity.read(from: textDocumentProxy),
      keyboardIsVisible else { endDelete(); return false }
    guard hasContentToDelete else {
      endDelete()
      return false
    }
    deleteRepeatCount += 1
    let wordMode = preedit.isEmpty && deleteRepeatCount > DeleteTiming.wordModeThreshold
    feedback(kind: .delete)
    delete(byWord: wordMode)
    guard self.deleteDocumentID != nil else { return false }
    if wordMode && !deleteWordModeActive {
      deleteWordModeActive = true
      scheduleDeleteRepeatTimer(interval: DeleteTiming.wordInterval)
    }
    return true
  }

  private func endDelete() {
    deleteTimer?.invalidate()
    deleteTimer = nil
    deleteDocumentID = nil
    deleteRepeatCount = 0
    deleteWordModeActive = false
  }

  private var primaryKeyEnabled: Bool {
    let requiresText = textDocumentProxy.returnKeyType == .send || textDocumentProxy.enablesReturnKeyAutomatically == true
    return !requiresText || textDocumentProxy.hasText || !rawInput.isEmpty
  }

  private func updateReturnKey() {
    let type = textDocumentProxy.returnKeyType ?? .default
    let enabled = primaryKeyEnabled
    guard lastReturnKeyType != type || lastPrimaryKeyEnabled != enabled else { return }
    lastReturnKeyType = type
    lastPrimaryKeyEnabled = enabled
    let (title, symbol, prominent): (String, String?, Bool) = switch type {
    case .go: ("前往", "arrow.right", true)
    case .search: ("搜索", "magnifyingglass", true)
    case .send: ("发送", "arrow.up", true)
    case .done: ("完成", "checkmark", true)
    case .next: ("下一项", "arrow.right", false)
    case .join: ("加入", "arrow.right", true)
    case .continue: ("继续", "arrow.right", true)
    default: ("换行", "return", false)
    }
    keyboardCanvas.primaryTitle = title
    keyboardCanvas.primarySymbol = symbol
    keyboardCanvas.primaryEnabled = enabled
    keyboardCanvas.primaryIsProminent = prominent
  }

  // MARK: - Candidates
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
    return CandidateAnchor(document: document, before: String(before.suffix(160)),
      after: String((textDocumentProxy.documentContextAfterInput ?? "").prefix(80)))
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
    updateCandidates()
  }

  private func updateEnglishCandidates() {
    guard predictionAllowed, let anchor = currentCandidateAnchor else {
      englishWord = ""; lastEnglishCorrections = []; candidates = []; candidateAnchor = nil
      updateCandidates()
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
      let completions = englishWord.isEmpty ? [] : checker.completions(
        forPartialWordRange: range, in: context, language: "en_US") ?? []
      let misspelled = englishWord.count >= 2 && textDocumentProxy.autocorrectionType != .no
        && checker.rangeOfMisspelledWord(in: context, range: range, startingAt: range.location,
          wrap: false, language: "en_US").location != NSNotFound
      let corrections = misspelled ? checker.guesses(forWordRange: range, in: context, language: "en_US") ?? [] : []
      lastEnglishCorrections = corrections
      candidates = predictionEngine.englishCandidates(for: input, corrections: corrections, completions: completions)
    }
    hasNextPage = false
    updateCandidates()
  }

  private func updateChineseCandidates() {
    guard preedit.isEmpty else { return }
    candidateAnchor = predictionAllowed ? currentCandidateAnchor : nil
    candidates = candidateAnchor.map { anchor in
      let nextIsHan = anchor.after.first?.unicodeScalars.contains { (0x3400...0x9fff).contains($0.value) } == true
      return nextIsHan ? [] : predictionEngine.chineseCandidates(before: anchor.before)
    } ?? []
    hasNextPage = false
    updateCandidates()
  }

  private func updateCandidates() {
    if candidates.isEmpty { closeCandidatePanel() }
    let rendering = CandidateRenderState(input: rawInput, preedit: preedit, words: candidates,
      anchor: candidateAnchor, nextPage: hasNextPage, language: preferences.language,
      interfaceLanguage: interfacePreferences.language, expanded: candidatePanelExpanded)
    guard candidateRenderState != rendering else {
      updateHeaderPresentation()
      return
    }
    candidateRenderState = rendering
    candidateRow.arrangedSubviews.forEach {
      candidateRow.removeArrangedSubview($0)
      $0.removeFromSuperview()
    }
    let isPrediction = preedit.isEmpty
    if isPrediction && !candidates.isEmpty {
      let close = UIButton(type: .system)
      close.setImage(UIImage(systemName: "chevron.backward"), for: .normal)
      close.tintColor = .secondaryLabel
      close.accessibilityLabel = uiText.text("返回键盘工具栏")
      close.accessibilityIdentifier = "dismissKeyboardPredictions"
      close.widthAnchor.constraint(equalToConstant: 36).isActive = true
      close.heightAnchor.constraint(equalToConstant: 44).isActive = true
      close.addAction(UIAction { [weak self] _ in
        self?.englishWord = ""; self?.candidates = []; self?.candidateAnchor = nil
        self?.updateCandidates()
      }, for: .touchUpInside)
      candidateRow.addArrangedSubview(close)
    }
    for (index, text) in candidates.enumerated() {
      candidateRow.addArrangedSubview(candidateButton(text, index: index))
    }
    if !candidatePanelExpanded && hasNextPage && preferences.language == .chinese && !preedit.isEmpty {
      let more = UIButton(type: .system)
      more.setTitle(uiText.text("更多 ›"), for: .normal)
      more.heightAnchor.constraint(equalToConstant: 44).isActive = true
      addButtonFeedback(more, kind: .control)
      more.addAction(UIAction { [weak self] _ in
        guard let self, let rime = self.rime else { return }
        self.apply(rime.nextPage())
      }, for: .touchUpInside)
      candidateRow.addArrangedSubview(more)
    }
    candidateScroll.setContentOffset(.zero, animated: false)
    updateCandidatePanel()
    updateHeaderPresentation()
  }

  private static func attributedButtonTitle(_ text: String, size: CGFloat, weight: UIFont.Weight) -> AttributedString {
    var attributes = AttributeContainer()
    attributes.uiKit.font = .systemFont(ofSize: size, weight: weight)
    return AttributedString(text, attributes: attributes)
  }

  private func candidateButton(_ text: String, index: Int, expanded: Bool = false) -> UIButton {
    let anchor = candidateAnchor
    let composingInput = rawInput
    let document = DocumentIdentity.read(from: textDocumentProxy)
    let choice = compositionChoices.indices.contains(index) ? compositionChoices[index] : nil
    let button = UIButton(type: .system)
    var cfg = UIButton.Configuration.plain()
    let isPrimary = index == 0 && !preedit.isEmpty
    cfg.attributedTitle = Self.attributedButtonTitle(text, size: 19, weight: isPrimary ? .semibold : .regular)
    cfg.baseForegroundColor = isPrimary ? KeyboardStyle.accent : .label
    cfg.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 9, bottom: 0, trailing: 9)
    button.configuration = cfg
    button.heightAnchor.constraint(equalToConstant: 44).isActive = true
    button.titleLabel?.adjustsFontSizeToFitWidth = true
    button.titleLabel?.minimumScaleFactor = 0.75
    button.accessibilityIdentifier = (expanded ? "expandedCandidate-" : "keyboardCandidate-") + String(index)
    button.addAction(UIAction { [weak self] _ in
      self?.prepareFeedback(); self?.feedback(kind: .input)
    }, for: .touchDown)
    button.addAction(UIAction { [weak self] _ in
      guard let self else { return }
      self.closeCandidatePanel()
      if self.preferences.language == .chinese, !self.preedit.isEmpty, let rime = self.rime {
        guard self.rawInput == composingInput, DocumentIdentity.read(from: self.textDocumentProxy) == document,
          self.candidates.contains(text), let choice else { return }
        switch choice {
        case .native(let nativeIndex):
          guard self.nativeCandidates.indices.contains(nativeIndex), self.nativeCandidates[nativeIndex] == text else { return }
          self.apply(rime.selectCandidate(UInt(nativeIndex)))
        case .supplementary(let word):
          self.apply(rime.clearComposition())
          self.edit { self.textDocumentProxy.insertText(word) }
          self.refreshTypingCandidates()
        }
      } else {
        guard let anchor, anchor == self.currentCandidateAnchor, self.predictionAllowed else {
          self.refreshTypingCandidates()
          return
        }
        self.edit {
          if self.preferences.language == .english {
            for _ in self.englishWord { self.textDocumentProxy.deleteBackward() }
            let after = self.textDocumentProxy.documentContextAfterInput?.first
            let space = after == nil || after?.isLetter == true || after?.isNumber == true ? " " : ""
            self.textDocumentProxy.insertText(text + space)
          } else {
            self.textDocumentProxy.insertText(text)
          }
        }
        self.englishWord = ""
        self.updateAutoCapitalization()
        self.refreshTypingCandidates()
      }
    }, for: .touchUpInside)
    return button
  }

  private func closeCandidatePanel() {
    candidatePanelExpanded = false
    candidateToggle.accessibilityLabel = uiText.text("展开候选")
    candidateToggle.accessibilityValue = "collapsed"
    candidateRenderState = nil
    updateBodyOverlayPresentation()
  }

  private func updateCandidatePanel() {
    candidateToggle.accessibilityLabel = uiText.text(candidatePanelExpanded ? "收起候选" : "展开候选")
    candidateToggle.accessibilityValue = candidatePanelExpanded ? "expanded" : "collapsed"
    if candidatePanelExpanded {
      candidateGrid.arrangedSubviews.forEach { $0.removeFromSuperview() }
      let columns = candidates.allSatisfy { $0.count <= 4 } ? 4 : 2
      for start in stride(from: 0, to: candidates.count, by: columns) {
        let row = UIStackView()
        row.axis = .horizontal; row.spacing = 4; row.distribution = .fillEqually
        for index in start..<min(start + columns, candidates.count) {
          row.addArrangedSubview(candidateButton(candidates[index], index: index, expanded: true))
        }
        for _ in min(start + columns, candidates.count)..<(start + columns) { row.addArrangedSubview(UIView()) }
        candidateGrid.addArrangedSubview(row)
      }
      if hasNextPage && !preedit.isEmpty {
        let more = UIButton(type: .system)
        more.setTitle(uiText.text("更多 ›"), for: .normal)
        more.accessibilityIdentifier = "keyboardMoreCandidates"
        more.heightAnchor.constraint(equalToConstant: 44).isActive = true
        more.addAction(UIAction { [weak self] _ in
          guard let self, let rime = self.rime else { return }
          self.apply(rime.nextPage())
        }, for: .touchUpInside)
        candidateGrid.addArrangedSubview(more)
      }
      candidatePanel.setContentOffset(.zero, animated: false)
    }
    updateBodyOverlayPresentation()
  }

  private func targetBodyOverlayState() -> BodyOverlayState {
    if pendingGeneratedPreview != nil { return .preview }
    if candidatePanelExpanded { return .candidates }
    return .keyboard
  }

  private func applyBodyOverlayStateImmediately(_ state: BodyOverlayState) {
    let showCandidates = state == .candidates
    let showPreview = state == .preview
    let showKeyboard = state == .keyboard

    if showCandidates { body.bringSubviewToFront(candidatePanel) }
    else if showPreview { body.bringSubviewToFront(previewPanel) }

    candidatePanel.isHidden = !showCandidates
    candidatePanel.alpha = showCandidates ? 1 : 0
    candidatePanel.transform = .identity
    candidatePanel.isUserInteractionEnabled = showCandidates
    candidatePanel.accessibilityElementsHidden = !showCandidates

    previewPanel.isHidden = !showPreview
    previewPanel.alpha = showPreview ? 1 : 0
    previewPanel.transform = .identity
    previewPanel.isUserInteractionEnabled = showPreview
    previewPanel.accessibilityElementsHidden = !showPreview

    keyboardCanvas.alpha = showKeyboard ? 1 : 0
    keyboardCanvas.transform = .identity
    keyboardCanvas.isUserInteractionEnabled = showKeyboard
    keyboardCanvas.accessibilityElementsHidden = !showKeyboard

    candidateToggle.transform = showCandidates ? CGAffineTransform(rotationAngle: .pi) : .identity
  }

  private func updateBodyOverlayPresentation() {
    let nextState = targetBodyOverlayState()
    guard nextState != bodyOverlayState else { return }
    bodyOverlayState = nextState
    bodyOverlayGeneration &+= 1
    let generation = bodyOverlayGeneration

    if let motion = bodyOverlayMotion {
      motion.stopAnimation(false)
      if motion.state == .stopped { motion.finishAnimation(at: .current) }
      bodyOverlayMotion = nil
    }

    guard view.window != nil else {
      applyBodyOverlayStateImmediately(nextState)
      return
    }

    let opening = nextState != .keyboard
    let reduceMotion = UIAccessibility.isReduceMotionEnabled
    let candidateHiddenTransform: CGAffineTransform = reduceMotion ? .identity : CGAffineTransform(translationX: 0, y: -10)
    let previewHiddenTransform: CGAffineTransform = reduceMotion ? .identity : CGAffineTransform(translationX: 0, y: 8).scaledBy(x: 0.97, y: 0.97)
    let canvasRecessedTransform: CGAffineTransform = reduceMotion ? .identity : CGAffineTransform(scaleX: 0.96, y: 0.96)
    let toggleTransform: CGAffineTransform = nextState == .candidates ? CGAffineTransform(rotationAngle: .pi) : .identity

    if opening {
      keyboardCanvas.cancelAllTouches()
    }

    candidatePanel.isUserInteractionEnabled = nextState == .candidates
    candidatePanel.accessibilityElementsHidden = nextState != .candidates
    previewPanel.isUserInteractionEnabled = nextState == .preview
    previewPanel.accessibilityElementsHidden = nextState != .preview
    keyboardCanvas.isUserInteractionEnabled = nextState == .keyboard
    keyboardCanvas.accessibilityElementsHidden = nextState != .keyboard

    if nextState == .candidates {
      body.bringSubviewToFront(candidatePanel)
      if candidatePanel.isHidden {
        UIView.performWithoutAnimation {
          candidatePanel.transform = .identity
          candidatePanel.isHidden = false
          candidatePanel.layoutIfNeeded()
          candidatePanel.alpha = 0
          candidatePanel.transform = candidateHiddenTransform
        }
      }
    } else if nextState == .preview {
      body.bringSubviewToFront(previewPanel)
      if previewPanel.isHidden {
        UIView.performWithoutAnimation {
          previewPanel.transform = .identity
          previewPanel.isHidden = false
          previewPanel.layoutIfNeeded()
          previewPanel.alpha = 0
          previewPanel.transform = previewHiddenTransform
        }
      }
    }

    if reduceMotion {
      UIView.performWithoutAnimation {
        self.candidateToggle.transform = toggleTransform
        self.candidatePanel.transform = .identity
        self.previewPanel.transform = .identity
        self.keyboardCanvas.transform = .identity
      }
    }

    let duration: TimeInterval = reduceMotion ? 0.14 : (opening ? 0.26 : 0.20)
    let timing: UICubicTimingParameters = reduceMotion
      ? PlatformMotion.easeInOut
      : UICubicTimingParameters(controlPoint1: CGPoint(x: 0.32, y: 0.72), controlPoint2: CGPoint(x: 0.0, y: 1.0))

    let animator = UIViewPropertyAnimator(duration: duration, timingParameters: timing)
    animator.addAnimations {
      if !self.candidatePanel.isHidden {
        self.candidatePanel.alpha = nextState == .candidates ? 1 : 0
        self.candidatePanel.transform = nextState == .candidates ? .identity : candidateHiddenTransform
      }
      if !self.previewPanel.isHidden {
        self.previewPanel.alpha = nextState == .preview ? 1 : 0
        self.previewPanel.transform = nextState == .preview ? .identity : previewHiddenTransform
      }
      self.keyboardCanvas.alpha = nextState == .keyboard ? 1 : 0
      self.keyboardCanvas.transform = nextState == .keyboard ? .identity : canvasRecessedTransform
      if !reduceMotion {
        self.candidateToggle.transform = toggleTransform
      }
    }
    animator.addCompletion { [weak self] _ in
      guard let self, self.bodyOverlayGeneration == generation else { return }
      if self.bodyOverlayState != .candidates && !self.candidatePanelExpanded {
        self.candidatePanel.isHidden = true
        self.candidatePanel.alpha = 0
        self.candidatePanel.transform = .identity
      }
      if self.bodyOverlayState != .preview && self.pendingGeneratedPreview == nil {
        self.previewPanel.isHidden = true
        self.previewPanel.alpha = 0
        self.previewPanel.transform = .identity
      }
      if self.bodyOverlayState == .keyboard {
        self.keyboardCanvas.alpha = 1
        self.keyboardCanvas.transform = .identity
      }
      self.bodyOverlayMotion = nil
    }
    bodyOverlayMotion = animator
    animator.startAnimation()
  }

  private func updateHeaderPresentation() {
    let voiceActive = currentVoicePresentation() != .idle && !isShowingSpaceOverlay()
    let hasCandidates = !candidates.isEmpty || (preferences.language == .chinese ? !preedit.isEmpty : !englishWord.isEmpty)
    let nextMode: HeaderMode = voiceActive ? .voice : (hasCandidates ? .candidates : .toolbar)
    let hideCandidateToggle = nextMode != .candidates || candidates.isEmpty
    candidateToggle.isHidden = hideCandidateToggle
    candidateToggleDivider.isHidden = hideCandidateToggle
    guard nextMode != headerMode else { return }
    headerMode = nextMode

    headerMotion?.stopAnimation(false)
    headerMotion?.finishAnimation(at: .current)
    headerMotion = nil

    toolbar.isHidden = false
    candidateScroll.isHidden = false
    voiceStrip.isHidden = false

    toolbar.isUserInteractionEnabled = nextMode == .toolbar
    candidateScroll.isUserInteractionEnabled = nextMode == .candidates
    voiceStrip.isUserInteractionEnabled = nextMode == .voice
    toolbar.accessibilityElementsHidden = nextMode != .toolbar
    candidateScroll.accessibilityElementsHidden = nextMode != .candidates
    voiceStrip.accessibilityElementsHidden = nextMode != .voice

    let apply = {
      self.toolbar.alpha = nextMode == .toolbar ? 1 : 0
      self.candidateScroll.alpha = nextMode == .candidates ? 1 : 0
      self.voiceStrip.alpha = nextMode == .voice ? 1 : 0
    }
    let finish = { [weak self] in
      guard let self, self.headerMode == nextMode else { return }
      self.toolbar.isHidden = nextMode != .toolbar
      self.candidateScroll.isHidden = nextMode != .candidates
      self.voiceStrip.isHidden = nextMode != .voice
      self.headerMotion = nil
    }
    guard view.window != nil, !UIAccessibility.isReduceMotionEnabled else {
      apply(); finish(); return
    }
    let animator = PlatformMotion.moveAnimator(duration: PlatformMotion.durationSmOut, animations: apply)
    headerMotion = animator
    animator.addCompletion { _ in finish() }
    animator.startAnimation()
  }

  // MARK: - Dual-Mode Voice Trigger & Routing
  private func handleToolbarMicTap() {
    guard !toolbarMicHoldActive else { return }
    handleMicTap()
  }

  @objc private func handleToolbarMicLongPress(_ gesture: UILongPressGestureRecognizer) {
    switch gesture.state {
    case .began:
      guard !localPhase.isBusy, spaceSessionID == nil, pendingVoiceProbe == nil else { return }
      toolbarMicHoldActive = true
      feedback(kind: .control)
      beginSpaceVoice()
    case .changed:
      guard toolbarMicHoldActive else { return }
      moveSpaceVoice(to: gesture.location(in: view))
    case .ended:
      guard toolbarMicHoldActive else { return }
      toolbarMicHoldActive = false
      endSpaceVoice(at: gesture.location(in: view))
    case .cancelled, .failed:
      guard toolbarMicHoldActive else { return }
      toolbarMicHoldActive = false
      cancelSpaceVoice()
    default:
      break
    }
  }

  private func handleMicTap() {
    if localPhase == .recording {
      voiceAction(.stop)
    } else if localPhase == .starting || localPhase == .processing || localPhase == .awaitingInsertion {
      voiceAction(.cancel)
    } else {
      startVoice(kind: .dictation)
    }
  }

  private func beginSpaceVoice() {
    guard !localPhase.isBusy, spaceSessionID == nil, pendingVoiceProbe == nil else { return }
    refreshConnectionIfNeeded(force: true)
    guard hasFullAccess, mailbox != nil else {
      showNotice("需要完全访问权限")
      return
    }
    refreshSnapshotFromMailbox()
    hasTriggeredVoiceCapture = true
    let intent = KeyboardVoiceIntent(kind: .dictation, targetLanguage: nil, stylePackID: selectedStyleID)
    spaceHoldTouchActive = true
    let provisionalCaps = configuredCapabilities
    let provisionalOutput = provisionalCaps.flatMap { preferences.translationOutput(in: $0) }
    let provisionalCanTranslate = provisionalCaps?.canTranslate == true && provisionalOutput != nil
    if beginPreRouteProbeIfNeeded(intent: intent, trigger: .spaceHold(provisionalCanTranslate: provisionalCanTranslate)) {
      spaceVoiceOverlay.begin(canTranslate: provisionalCanTranslate,
        canSend: textDocumentProxy.returnKeyType == .send,
        language: interfacePreferences.language,
        fixedOutput: true,
        outputTitle: provisionalOutput?.title)
      refreshVoice()
      return
    }
    completeBeginSpaceVoice(provisionalCanTranslate: nil)
  }

  private func completeBeginSpaceVoice(provisionalCanTranslate: Bool?) {
    guard spaceHoldTouchActive, !localPhase.isBusy, spaceSessionID == nil else {
      spaceHoldTouchActive = false
      spaceVoiceOverlay.dismiss()
      refreshVoice()
      return
    }
    let intent = KeyboardVoiceIntent(kind: .dictation, targetLanguage: nil, stylePackID: selectedStyleID)
    let decision = voiceBackend.decideRoute(preferences: preferences, intent: intent,
      snapshot: snapshot, hasFullAccess: hasFullAccess)

    // A hold gesture requires an in-place release owner; switching apps would
    // sever touch-up delivery and create an unowned open-ended recording.
    if case .pipSilentHandoff = decision {
      spaceHoldTouchActive = false
      spaceVoiceOverlay.dismiss()
      voiceFailureFeedback()
      showNotice("请轻点麦克风以连接 OpenLess")
      refreshVoice()
      return
    }
    if case .unavailable = decision {
      spaceHoldTouchActive = false
      spaceVoiceOverlay.dismiss()
      showNotice("需要完全访问权限")
      refreshVoice()
      return
    }

    startingSpaceVoice = true
    defer { startingSpaceVoice = false }
    startVoice(kind: .dictation)
    guard let client = activeClient else {
      spaceHoldTouchActive = false
      spaceVoiceOverlay.dismiss()
      refreshVoice()
      return
    }
    spaceSessionID = client
    let caps = configuredCapabilities
    let canHostTranslate = (activeVoiceMode != .webViewLocal) && (caps?.canTranslate == true)
    spaceTranslationTargets = canHostTranslate ? (caps?.translationTargets ?? []) : []
    spaceOutputTarget = canHostTranslate ? preferences.translationOutput(in: caps) : nil
    spaceFinish = nil; awaitingSpaceTranslation = false; submitIntent = nil
    let actualCanTranslate = canHostTranslate && spaceOutputTarget != nil
    if spaceVoiceOverlay.isHidden || provisionalCanTranslate != actualCanTranslate {
      spaceVoiceOverlay.begin(canTranslate: actualCanTranslate,
        canSend: textDocumentProxy.returnKeyType == .send,
        language: interfacePreferences.language,
        fixedOutput: true,
        outputTitle: spaceOutputTarget?.title)
    }
    refreshVoice()
  }

  private func moveSpaceVoice(to point: CGPoint) {
    guard (spaceSessionID != nil || pendingVoiceProbe?.isSpaceHold == true), !spaceVoiceOverlay.isHidden else { return }
    if spaceVoiceOverlay.move(to: spaceVoiceOverlay.convert(point, from: view)),
      preferences.haptics && hasFullAccess {
      selectionFeedback.selectionChanged()
    }
  }

  private func endSpaceVoice(at point: CGPoint) {
    spaceHoldTouchActive = false
    if pendingVoiceProbe != nil {
      _ = spaceVoiceOverlay.release(at: spaceVoiceOverlay.convert(point, from: view))
      cancelPendingSpaceProbe()
      return
    }
    guard let action = spaceVoiceOverlay.release(at: spaceVoiceOverlay.convert(point, from: view)) else {
      if spaceSessionID != nil { cancelSpaceVoice() }
      return
    }
    finishSpaceVoice(action)
  }

  private func cancelPendingSpaceProbe() {
    clearPendingVoiceProbe()
    spaceHoldTouchActive = false
    spaceVoiceOverlay.dismiss()
    awaitingSpaceTranslation = false
    spaceFinish = nil
    submitIntent = nil
    spaceSessionID = nil
    localPhase = .inactive
    refreshVoice()
  }

  private func finishSpaceVoice(_ action: SpaceVoiceGesture.Action) {
    guard spaceFinish == nil else { return }
    guard let client = spaceSessionID, activeClient == client else { cancelSpaceVoice(); return }
    guard localPhase == .recording else { cancelSpaceVoice(); return }
    if action == .cancel { cancelSpaceVoice(); return }

    if action == .translate {
      guard activeVoiceMode != .webViewLocal, !spaceTranslationTargets.isEmpty, let output = spaceOutputTarget else {
        cancelSpaceVoice()
        showNotice("请先配置翻译模型和语言")
        return
      }
      let isRelay = {
        if case .webViewHostRelay = activeVoiceMode { return true }
        return false
      }()
      awaitingSpaceTranslation = true
      spaceFinish = SpaceVoiceFinish(.chooseTranslation)
      voiceAction(.stop)
      if !isRelay {
        guard spaceSessionID == client, activeClient == client, awaitingSpaceTranslation else { return }
        chooseTranslation(output.id)
      }
      return
    }

    let send = action == .send && textDocumentProxy.returnKeyType == .send
    spaceFinish = SpaceVoiceFinish(send ? .send : .input)
    if send, let target = activeTarget {
      submitIntent = KeyboardSubmitIntent(sessionID: client, target: target)
    }
    voiceAction(.stop)
  }

  private func cancelSpaceVoice() {
    if pendingVoiceProbe != nil && spaceSessionID == nil && activeClient == nil {
      cancelPendingSpaceProbe()
      return
    }
    let hadSession = spaceSessionID != nil
    spaceHoldTouchActive = false
    spaceVoiceOverlay.dismiss()
    awaitingSpaceTranslation = false
    spaceFinish = nil
    submitIntent = nil
    spaceSessionID = nil
    if hadSession { voiceAction(.cancel) }
  }

  private func startVoice(kind: KeyboardVoiceIntent.Kind, targetLanguage: String? = nil) {
    refreshConnectionIfNeeded(force: true)
    guard hasFullAccess else {
      voiceFailureFeedback()
      showNotice("需要完全访问权限")
      return
    }
    guard mailbox != nil else {
      voiceFailureFeedback()
      showNotice("暂时无法连接语音，请重试。")
      return
    }
    guard activeClient == nil, pendingVoiceProbe == nil, foregroundHandoffID == nil else { return }

    refreshSnapshotFromMailbox()

    let intent = KeyboardVoiceIntent(kind: kind, targetLanguage: targetLanguage,
      stylePackID: kind == .helpWrite ? nil : selectedStyleID)
    let raw = intent.kind == .dictation && intent.targetLanguage == nil && (intent.stylePackID == nil || intent.stylePackID == "builtin.raw")
    if !raw, configuredCapabilities?.allows(intent) != true {
      voiceFailureFeedback()
      showNotice(selectedStyleRequiresSetup ? "此风格需要文字模型，请在 OpenLess 中配置。" : "请先在 OpenLess 中完成设置。")
      return
    }

    hasTriggeredVoiceCapture = true
    if !startingSpaceVoice, beginPreRouteProbeIfNeeded(intent: intent, trigger: .tap(intent)) {
      return
    }

    let decision = voiceBackend.decideRoute(preferences: preferences, intent: intent,
      snapshot: snapshot, hasFullAccess: hasFullAccess)
    executeVoiceDecision(decision, intent: intent)
  }

  private func clearPendingVoiceProbe() {
    pendingVoiceProbe = nil
    voiceProbeTask?.cancel()
    voiceProbeTask = nil
  }

  private func beginPreRouteProbeIfNeeded(intent: KeyboardVoiceIntent, trigger: PendingVoiceProbe.Trigger) -> Bool {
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
      let state = voiceBackend.localSpeechState(for: language)
      if plan.isSatisfied(speechState: state, hostFresh: snapshot.isFresh()) {
        return false
      }
    }
    guard plan.needsWait else { return false }

    let probeID = UUID()
    let deadline = ContinuousClock.now.advanced(by: .milliseconds(350))
    pendingVoiceProbe = PendingVoiceProbe(
      id: probeID,
      trigger: trigger,
      target: currentTarget,
      language: language,
      plan: plan
    )
    localPhase = .starting
    refreshVoice()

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
    guard keyboardIsVisible, hasFullAccess, mailbox != nil, activeClient == nil,
      foregroundHandoffID == nil, target == probe.target else {
      if probe.isSpaceHold {
        spaceHoldTouchActive = false
        spaceVoiceOverlay.dismiss()
      }
      refreshVoice()
      return
    }
    switch probe.trigger {
    case .tap(let intent):
      let decision = voiceBackend.decideRoute(preferences: preferences, intent: intent,
        snapshot: snapshot, hasFullAccess: hasFullAccess)
      executeVoiceDecision(decision, intent: intent)
    case .spaceHold(let provisionalCanTranslate):
      guard spaceHoldTouchActive else {
        spaceVoiceOverlay.dismiss()
        refreshVoice()
        return
      }
      completeBeginSpaceVoice(provisionalCanTranslate: provisionalCanTranslate)
    }
  }

  private func executeVoiceDecision(_ decision: VoiceCaptureRouteDecision, intent: KeyboardVoiceIntent) {
    switch decision {
    case .unavailable:
      voiceFailureFeedback()
      showNotice("需要完全访问权限")
      refreshVoice()
    case .wkWebViewLocalSpeech:
      beginWebViewLocalVoice(intent: intent)
    case .wkWebViewHostRelay:
      beginWebViewHostRelayVoice(intent: intent)
    case .pipDirect:
      beginHostPiPVoice(intent: intent, capabilities: capabilities ?? configuredCapabilities)
    case .pipSilentHandoff:
      requestSilentHostHandoff(intent)
    }
  }

  // MARK: - Mode 1 Path 1A: WKWebView + On-Device SpeechAnalyzer (Cold Zero-Jump)
  private func beginWebViewLocalVoice(intent: KeyboardVoiceIntent) {
    clearNotice()
    voiceProgress.reset()
    hideTranslationArc()
    // Commit marked Chinese text BEFORE freezing target so revision matches post-commit state.
    commitComposition()
    guard let currentTarget = target, keyboardIsVisible else {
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
    liveLevel = 0
    liveElapsedMs = 0
    livePartialText = ""
    webViewStopping = false
    webViewAcceptedPCM = false
    if startingSpaceVoice { spaceSessionID = client }
    localPhase = .starting
    refreshVoice()

    let language = preferences.language
    let prefs = preferences
    webViewTask?.cancel()
    webViewTask = Task { [weak self] in
      guard let self else { return }
      do {
        try await self.voiceBackend.startWebViewLocalSession(
          in: self.view,
          language: language,
          preferences: prefs,
          onReady: { [weak self] in
            guard let self, self.activeClient == client, self.activeVoiceMode == .webViewLocal else { return }
            self.webViewAcceptedPCM = true
            self.localPhase = .recording
            self.refreshVoice()
          },
          onAudioChunk: { [weak self] _, rms, elapsed in
            guard let self, self.activeClient == client, self.activeVoiceMode == .webViewLocal, !self.webViewStopping else { return }
            self.webViewAcceptedPCM = true
            self.liveLevel = rms
            self.liveElapsedMs = elapsed
            if Int(elapsed / 1000) >= SharedContract.maxRecordingSeconds {
              self.voiceAction(.stop)
            } else {
              self.refreshVoice()
            }
          },
          onPartial: { [weak self] text in
            guard let self, self.activeClient == client, self.activeVoiceMode == .webViewLocal else { return }
            self.livePartialText = text
            self.refreshVoice()
          },
          onFailure: { [weak self] kind, detail in
            self?.handleWebViewFailure(client: client, intent: intent, kind: kind, detail: detail)
          })
      } catch {
        guard self.activeClient == client, self.activeVoiceMode == .webViewLocal else { return }
        self.handleWebViewFailure(client: client, intent: intent, kind: .recognizerUnavailable, detail: error.localizedDescription)
      }
    }
  }

  // MARK: - Mode 1 Path 1B: WKWebView PCM -> Live Host App Core Pipeline
  private func beginWebViewHostRelayVoice(intent: KeyboardVoiceIntent) {
    clearNotice()
    voiceProgress.reset()
    hideTranslationArc()
    // Commit marked Chinese text BEFORE freezing target so mailbox revision matches.
    commitComposition()
    guard let currentTarget = target, keyboardIsVisible, let caps = capabilities,
      caps.allows(intent), snapshot.isFresh(), snapshot.canStart, !snapshot.phase.isBusy else {
      let fallback = voiceBackend.fallbackRoute(preferences: preferences, snapshot: snapshot,
        hasFullAccess: hasFullAccess, after: .bridgeLoadFailed)
      if startingSpaceVoice, case .pipSilentHandoff = fallback {
        voiceFailureFeedback()
        showNotice("请轻点麦克风以连接 OpenLess")
        return
      }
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
    liveLevel = 0; liveElapsedMs = 0; livePartialText = ""
    webViewStopping = false
    webViewAcceptedPCM = false
    if startingSpaceVoice { spaceSessionID = client }
    localPhase = .starting
    refreshVoice()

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
          in: self.view,
          streamID: streamID,
          language: language,
          preferences: prefs,
          onReady: { [weak self] in
            guard let self, self.activeClient == client, self.activeVoiceMode == .webViewHostRelay(streamID: streamID) else { return }
            self.webViewAcceptedPCM = true
            self.localPhase = .recording
            self.refreshVoice()
          },
          onAudioChunk: { [weak self] _, rms, elapsed in
            guard let self, self.activeClient == client, self.activeVoiceMode == .webViewHostRelay(streamID: streamID), !self.webViewStopping else { return }
            self.webViewAcceptedPCM = true
            self.liveLevel = rms
            self.liveElapsedMs = elapsed
            self.refreshVoice()
          },
          onFailure: { [weak self] kind, detail in
            self?.handleWebViewFailure(client: client, intent: intent, kind: kind, detail: detail)
          })
      } catch {
        guard self.activeClient == client, self.activeVoiceMode == .webViewHostRelay(streamID: streamID) else { return }
        self.handleWebViewFailure(client: client, intent: intent, kind: .bridgeLoadFailed, detail: error.localizedDescription)
      }
    }
  }

  private func handleWebViewFailure(client: UUID, intent: KeyboardVoiceIntent, kind: VoiceCaptureFailureKind, detail: String) {
    guard activeClient == client else { return }
    let wasRelay = activeRelayStreamID != nil
    let priorTarget = activeTarget
    let wasSpace = spaceSessionID == client
    let holdStillDown = wasSpace && spaceHoldTouchActive
    // Only allow automatic restart on another backend while the original start
    // is still pending and before any usable PCM was accepted.
    let canAutoFallback = !webViewAcceptedPCM && !webViewStopping && localPhase == .starting
    if wasRelay, let priorTarget {
      _ = send(.cancel, session: client, target: priorTarget)
    }
    resetVoiceState(phase: .inactive)

    guard canAutoFallback else {
      if wasSpace {
        spaceVoiceOverlay.dismiss(); spaceSessionID = nil; spaceFinish = nil; submitIntent = nil
        spaceHoldTouchActive = false
      }
      voiceFailureFeedback()
      showNotice(kind == .userDeniedPermission ? "请允许麦克风访问" : "本次语音未完成，请重试。")
      _ = detail
      return
    }

    let next = voiceBackend.fallbackRoute(preferences: preferences, snapshot: snapshot, hasFullAccess: hasFullAccess, after: kind)
    if wasSpace {
      // Preserve single hold gesture ownership only for in-place PiP fallback
      // while the finger is still down; never start an unowned capture or switch apps.
      if case .pipDirect = next, holdStillDown {
        startingSpaceVoice = true
        defer { startingSpaceVoice = false }
        beginHostPiPVoice(intent: intent, capabilities: capabilities ?? configuredCapabilities)
        if let replacement = activeClient {
          spaceSessionID = replacement
          refreshVoice()
          return
        }
      }
      spaceVoiceOverlay.dismiss(); spaceSessionID = nil; spaceFinish = nil; submitIntent = nil
      spaceHoldTouchActive = false
      voiceFailureFeedback()
      if case .pipSilentHandoff = next {
        showNotice("请轻点麦克风以连接 OpenLess")
      } else {
        showNotice(kind == .userDeniedPermission ? "请允许麦克风访问" : "语音暂时不可用，请重试。")
      }
      _ = detail
      return
    }

    switch next {
    case .unavailable:
      voiceFailureFeedback()
      if kind == .userDeniedPermission {
        showNotice("请允许麦克风访问")
      } else {
        showNotice("语音暂时不可用，请重试。")
      }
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
    hideTranslationArc()
    commitComposition()

    activeVoiceMode = .hostPiP
    activeHostActivationID = nil
    activeHostEpoch = nil
    activeStart = KeyboardVoiceStart(intent: intent, capabilities: capabilities, language: preferences.language)
    activeTranslationTitle = capabilities?.translationTargets.first { $0.id == intent.targetLanguage }?.title
    pendingGeneratedPreview = nil
    confirmedPreviewID = nil
    liveLevel = 0; liveElapsedMs = 0; livePartialText = ""

    let requestedTarget = target
    let client = UUID()
    if startingSpaceVoice { spaceSessionID = client }
    let requestedAt = ProcessInfo.processInfo.systemUptime
    pendingStart = client
    activeClient = client
    localPhase = .starting
    refreshVoice()

    DispatchQueue.main.async { [weak self] in
      guard let self, self.pendingStart == client else { return }
      guard let current = self.target, current == requestedTarget, self.keyboardIsVisible else {
        self.resetVoiceState(phase: .inactive)
        self.showNotice("输入框已断开，请重新选择输入框。")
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
    guard let target else { showNotice("请先选择输入框。"); return }
    handoffInputAnchor = HandoffInputAnchor(target: target,
      before: textDocumentProxy.documentContextBeforeInput,
      after: textDocumentProxy.documentContextAfterInput,
      selection: textDocumentProxy.selectedText)
    let query = UUID()
    let deadline = ProcessInfo.processInfo.systemUptime + 20
    foregroundHandoffID = query
    localPhase = .starting
    refreshVoice()
    OLKeyboardResolveHostBundleIdentifier(self) { [weak self] source in
      Task { @MainActor in
        guard let self, self.foregroundHandoffID == query else { return }
        self.foregroundHandoffID = nil
        self.localPhase = .inactive
        guard self.keyboardIsVisible, self.hasFullAccess, self.view.window != nil, self.target == target,
          ProcessInfo.processInfo.systemUptime < deadline else {
          self.refreshVoice()
          return
        }
        let request = HostVoiceActivation(target: target, language: self.preferences.language,
          intent: intent, startOnOpen: true, sourceApplication: source, silentHandoff: true)
        self.ignoredHostActivationID = nil
        do {
          try mailbox.requestHostVoice(request, replacingUnresponsiveHost: true)
          SharedContainer.post(SharedContainer.commandsNotification)
          self.openContainingApp(request.activationURL)
        } catch {
          self.showNotice("无法创建录音请求，请稍后重试。")
        }
        self.refreshVoice()
      }
    }
  }

  // MARK: - Voice Stop / Cancel
  private func voiceAction(_ action: VoiceGesture.Action) {
    switch action {
    case .start:
      startVoice(kind: .dictation)
    case .stop:
      guard let client = activeClient else { return }
      if localPhase == .recording { voiceFeedback(starting: false) }
      switch activeVoiceMode {
      case .webViewLocal:
        guard !webViewStopping else { return }
        webViewStopping = true
        localPhase = .processing
        liveLevel = 0
        refreshVoice()
        let frozenTarget = activeTarget
        Task { [weak self] in
          guard let self else { return }
          let finalText = await self.voiceBackend.stopWebViewSession()
          guard self.activeClient == client, self.activeVoiceMode == .webViewLocal else { return }
          self.finishDirectWebViewInsertion(text: finalText, sessionID: client, target: frozenTarget)
        }
      case .webViewHostRelay:
        guard !webViewStopping, let target = activeTarget else { return }
        webViewStopping = true
        localPhase = .processing
        liveLevel = 0
        voiceProgress.stopped(session: client)
        refreshVoice()
        Task { [weak self] in
          guard let self else { return }
          // Require confirmed PCM drain + EOF sentinel BEFORE sending .stop to host!
          let flushed = await self.voiceBackend.stopWebViewSession()
          guard self.activeClient == client else { return }
          guard flushed != nil else {
            _ = self.send(.cancel, session: client, target: target)
            self.resetVoiceState(phase: .error)
            self.showNotice("本次语音未完成，请重试。")
            return
          }
          _ = self.send(.stop, session: client, target: target)
          if self.awaitingSpaceTranslation, self.spaceSessionID == client, let output = self.spaceOutputTarget {
            self.chooseTranslation(output.id)
          }
        }
      case .hostPiP, .none:
        stopHostSession(client: client)
      }
    case .cancel:
      cancelVoiceSession()
    }
  }

  private func finishDirectWebViewInsertion(text: String?, sessionID: UUID, target frozenTarget: InputTarget?) {
    let trimmed = text?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    let currentTarget = self.target
    let shouldSubmit = frozenTarget.flatMap { ft in
      submitIntent?.consume(for: InsertionRequest(sessionID: sessionID, target: ft, text: trimmed),
        current: currentTarget, supportsSend: textDocumentProxy.returnKeyType == .send)
    } == true
    submitIntent = nil
    spaceVoiceOverlay.dismiss()
    spaceSessionID = nil; spaceFinish = nil; awaitingSpaceTranslation = false

    guard !trimmed.isEmpty else {
      resetVoiceState(phase: .done)
      return
    }
    guard let frozenTarget, currentTarget == frozenTarget else {
      resetVoiceState(phase: .error)
      showNotice("输入框已断开，请重试。")
      return
    }

    let replacedSelection = textDocumentProxy.selectedText?.isEmpty == false
    var didInsert = false
    edit {
      textDocumentProxy.insertText(trimmed)
      if shouldSubmit, DocumentIdentity.read(from: textDocumentProxy) == frozenTarget.documentID,
        textDocumentProxy.returnKeyType == .send {
        textDocumentProxy.insertText("\n")
      }
      didInsert = true
    }
    if didInsert, !shouldSubmit, let updatedTarget = self.target {
      undoRecord = KeyboardUndoRecord(target: updatedTarget, text: trimmed,
        before: textDocumentProxy.documentContextBeforeInput,
        after: textDocumentProxy.documentContextAfterInput,
        replacedSelection: replacedSelection)
    }
    resetVoiceState(phase: didInsert ? .done : .error)
    updateAutoCapitalization()
    refreshTypingCandidates()
  }

  private func stopHostSession(client: UUID) {
    hideTranslationArc()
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
    refreshVoice()
  }

  private func cancelVoiceSession() {
    voiceProgress.reset()
    spaceVoiceOverlay.dismiss()
    spaceSessionID = nil; spaceFinish = nil; awaitingSpaceTranslation = false; submitIntent = nil
    pendingGeneratedPreview = nil; confirmedPreviewID = nil
    hideTranslationArc()

    if pendingVoiceProbe != nil {
      clearPendingVoiceProbe()
      resetVoiceState(phase: .cancelled)
      return
    }
    if foregroundHandoffID != nil {
      foregroundHandoffID = nil
      handoffInputAnchor = nil
      resetVoiceState(phase: .cancelled)
      return
    }
    if let hostID = activeHostActivationID { ignoredHostActivationID = hostID }
    else if let live = liveHostActivation { ignoredHostActivationID = live.id }
    if var returned = returnedHostActivation {
      returned.phase = .cancelled
      try? mailbox?.updateHostVoice(returned)
      returnedHostActivation = nil
      refreshVoice()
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
    liveLevel = 0
    liveElapsedMs = 0
    livePartialText = ""
    localPhase = phase
    refreshVoice()
  }

  // MARK: - Host Handshake & Heartbeat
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
      send(.ping, session: activeClient, target: activeTarget)
      return
    }
    send(.ping, session: nil, target: target)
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
      MainActor.assumeIsolated {
        guard let self, self.pendingStart == id, self.startHandshake?.id == id else { return }
        guard self.keyboardIsVisible, self.target == destination else {
          self.stopForDestinationChange(); return
        }
        if probe { self.send(.ping, session: nil, target: destination) }
        self.advancePendingStart()
      }
    }
  }

  private func advancePendingStart() {
    guard var handshake = startHandshake, pendingStart == handshake.id,
      let intent = activeStart?.intent else { return }
    let action = handshake.advance(snapshot: snapshot, intent: intent, currentTarget: target,
      date: Date(), uptime: ProcessInfo.processInfo.systemUptime)
    startHandshake = handshake
    switch action {
    case .probe:
      send(.ping, session: nil, target: handshake.target)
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
      let wasSpace = spaceSessionID != nil
      if wasSpace {
        cancelSpaceVoice()
        resetVoiceState(phase: .inactive)
        voiceFailureFeedback()
        showNotice("请轻点麦克风以连接 OpenLess")
      } else {
        resetVoiceState(phase: .inactive)
        requestSilentHostHandoff(intent)
      }
    case .expired:
      voiceFailureFeedback(); resetVoiceState(phase: .inactive); showNotice("语音仍在处理中，请稍后再试。")
    case .unavailable:
      voiceFailureFeedback(); resetVoiceState(phase: .inactive); showNotice("语音配置已变更，请重新选择。")
    case .targetChanged:
      voiceFailureFeedback(); resetVoiceState(phase: .inactive); showNotice("输入框已断开，请重新选择输入框。")
    case .hostChanged:
      voiceFailureFeedback(); resetVoiceState(phase: .inactive); showNotice("主应用会话已更新，请重新开始。")
    case .finished: break
    }
    refreshVoice()
  }

  private func sendStart(_ client: UUID) {
    guard pendingStart == client else { return }
    guard let activeTarget, target == activeTarget, keyboardIsVisible, view.window != nil else {
      resetVoiceState(phase: .inactive); showNotice("输入框已断开，请重新选择输入框。"); return
    }
    guard let start = activeStart, let revision = start.capabilityRevision,
      capabilities?.revision == revision, capabilities?.allows(start.intent) == true else {
      voiceFailureFeedback(); resetVoiceState(phase: .inactive); showNotice("语音配置已变更，请重新选择。"); return
    }
    guard snapshot.isFresh(), snapshot.canStart, snapshot.inForeground || snapshot.backgroundReady else {
      voiceFailureFeedback(); resetVoiceState(phase: .inactive); showNotice("当前无法开始录音，请手动打开 OpenLess。"); return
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
      let finished = MainActor.assumeIsolated {
        guard let self, self.activeClient == client, self.view.window != nil else { return true }
        if self.voiceProgress.expired(session: client) {
          self.voiceAction(.cancel)
          self.showNotice("处理等待超时，请重试；已有结果可在 OpenLess 中查看。")
          return true
        }
        if let deadline = self.startAcknowledgementDeadline, Date() >= deadline {
          self.startAcknowledgementDeadline = nil
          if case .webViewHostRelay = self.activeVoiceMode, !self.webViewAcceptedPCM,
            let intent = self.activeStart?.intent {
            self.handleWebViewFailure(client: client, intent: intent, kind: .aborted, detail: "host_start_timeout")
            return true
          }
          self.voiceFailureFeedback()
          self.voiceAction(.cancel)
          self.showNotice("主应用未确认本次录音，请重试。")
          return true
        }
        let previewExpired = self.pendingGeneratedPreview.map {
          !$0.isUsable(sessionID: client, target: activeTarget)
        } ?? false
        guard self.snapshot.isFresh(), !previewExpired else {
          if self.activeHostActivationID == client {
            self.stopForDestinationChange()
          } else {
            self.voiceAction(.cancel)
            self.showNotice("语音连接已中断，请在 OpenLess 中检查。")
          }
          return true
        }
        self.send(.ping, session: client, target: activeTarget)
        return false
      }
      if finished { timer.invalidate() }
    }
  }

  @discardableResult
  private func send(_ kind: CommandKind, session: UUID?, target: InputTarget,
    previewID: UUID? = nil, externalAudioStreamID: UUID? = nil) -> Bool {
    var command = VoiceCommand(kind: kind, sessionID: session,
      hostEpoch: kind == .ping ? nil : activeHostEpoch ?? snapshot.hostEpoch,
      target: target, language: activeStart?.language ?? preferences.language)
    command.previewID = previewID
    command.externalAudioStreamID = externalAudioStreamID
    if kind == .start, spaceSessionID == session || startingSpaceVoice { command.deferredSpaceVoice = true }
    if kind == .stop, spaceSessionID == session { command.spaceVoiceFinish = spaceFinish ?? SpaceVoiceFinish(.input) }
    if kind == .start || kind == .confirmGeneratedPreview {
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

  // MARK: - Host State Sync & Durable Insertion
  private func readInterfacePreferences() {
    let next = mailbox?.interfacePreferences(hasFullAccess: hasFullAccess) ?? SharedInterfacePreferences()
    let changed = next != interfacePreferences
    if changed { lastReturnKeyType = nil }
    interfacePreferences = next
    translationArc.interfaceLanguage = next.language
    keyboardCanvas.interfaceLanguage = next.language
    switch next.theme {
    case .system: overrideUserInterfaceStyle = .unspecified
    case .light: overrideUserInterfaceStyle = .light
    case .dark: overrideUserInterfaceStyle = .dark
    }
    if changed {
      updateReturnKey()
      updateStyleMenu()
      updateOutputLanguageMenu()
      voiceCancelButton.accessibilityLabel = uiText.text("取消录音")
      voiceDoneButton.accessibilityLabel = uiText.text("完成")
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
        else { preferences = saved; applyPreferencesToCanvas() }
      }
      guard let next = try mailbox?.value(VoiceSnapshot.self, for: SharedContract.snapshotKey) else { return }
      cachedConfiguredCapabilities = next.configuredVoiceCapabilities
      guard next.isFresh() else { refreshVoice(); return }
      let hostChanged = activeClient != nil && activeHostEpoch != nil && activeHostEpoch != next.hostEpoch
      snapshot = next
      if pendingVoiceProbe != nil {
        handleVoiceProbeSignal()
        if pendingVoiceProbe != nil { refreshVoice() }
        return
      }
      if activeClient == nil, let live = liveHostActivation, live.id != ignoredHostActivationID,
        next.sessionID == live.id, next.phase.isBusy, let target,
        matchesHandoffAnchor(for: live, currentTarget: target) {
        activeVoiceMode = .hostPiP
        activeClient = live.id; activeHostActivationID = live.id
        activeTarget = target; activeHostEpoch = next.hostEpoch
        activeStart = KeyboardVoiceStart(intent: live.intent, capabilities: nil, language: live.language)
        activeTranslationTitle = live.intent.targetLanguage
        localPhase = next.phase; startAcknowledgementDeadline = nil
        send(.ping, session: live.id, target: target)
        startSessionHeartbeat(live.id, target: target)
      }
      if next.sessionID == activeClient, activeClient != nil { startAcknowledgementDeadline = nil }
      if hostChanged {
        stopForDestinationChange()
        showNotice("主应用会话已更新，录音已中断，请重新开始。")
        return
      }
      if let client = pendingStart {
        advancePendingStart()
        if pendingStart == client || activeClient != client { refreshVoice(); return }
      }
      if activeVoiceMode == .webViewLocal {
        refreshVoice()
        return
      }
      if (activeClient != nil && next.sessionID == activeClient)
        || (activeClient == nil && !next.phase.isBusy && ![.error, .cancelled].contains(next.phase)) {
        localPhase = voiceProgress.phase(next.phase, session: activeClient)
        if next.phase == .error { showNotice("本次语音未完成，请重试。") }
        if next.phase == .error || next.phase == .cancelled {
          pendingGeneratedPreview = nil; confirmedPreviewID = nil
        }
        if let preview = next.generatedPreview, let start = activeStart,
          start.intent.kind == .helpWrite, ![VoicePhase.error, .cancelled].contains(next.phase) {
          let valid = activeClient == preview.sessionID && activeTarget == preview.target
            && target == preview.target && next.activeIntent == start.intent
            && preview.isUsable(sessionID: preview.sessionID, target: preview.target)
          if !valid || (pendingGeneratedPreview != nil && pendingGeneratedPreview != preview) {
            showNotice("帮写预览已失效，未插入文字。")
            voiceAction(.cancel)
          } else {
            pendingGeneratedPreview = preview
            localPhase = .awaitingInsertion
          }
        }
        if let insertion = next.insertion, insertion.target.keyboardID == keyboardID,
          insertion.sessionID == activeClient, insertion.target == activeTarget,
          ![VoicePhase.cancelled, .error].contains(next.phase), let start = activeStart {
          let confirmed = pendingGeneratedPreview.map {
            confirmedPreviewID == $0.id && $0.matches(insertion)
          } ?? false
          switch KeyboardVoiceDelivery.disposition(start: start, echoedIntent: next.activeIntent,
            confirmedHelpWrite: confirmed) {
          case .reject:
            showNotice("主应用返回的会话意图不匹配，未插入文字。")
            voiceAction(.cancel)
          case .preview:
            showNotice("帮写尚未确认，未插入文字。")
            voiceAction(.cancel)
          case .insert:
            if try insert(insertion) {
              pendingGeneratedPreview = nil; confirmedPreviewID = nil
            }
          }
        }
        if [.done, .cancelled, .error].contains(next.phase), pendingGeneratedPreview == nil {
          resetVoiceState(phase: next.phase)
          if let prefs = deferredPreferences {
            deferredPreferences = nil
            preferences = prefs
            applyPreferencesToCanvas()
          }
        }
      }
      refreshVoice()
    } catch {
      showNotice("暂时无法连接语音，请重试。")
    }
  }

  private func insert(_ request: InsertionRequest) throws -> Bool {
    guard let mailbox else { return false }
    guard let target else { receipt(request, state: .targetChanged); return false }
    guard let claimed = try mailbox.claimInsertion(request.id, target: target) else {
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
    activeClient = nil; activeHostActivationID = nil
    activeTarget = nil; activeStart = nil; pendingStart = nil
    clearStartHandshake()
    heartbeat?.invalidate()

    let replacedSelection = textDocumentProxy.selectedText?.isEmpty == false
    let shouldSubmit = submitIntent?.consume(for: claimed, current: target,
      supportsSend: textDocumentProxy.returnKeyType == .send) == true
    submitIntent = nil
    var didInsert = false
    edit {
      textDocumentProxy.insertText(claimed.text)
      if shouldSubmit, DocumentIdentity.read(from: textDocumentProxy) == claimed.target.documentID,
        textDocumentProxy.returnKeyType == .send {
        textDocumentProxy.insertText("\n")
      }
      didInsert = true
    }
    guard didInsert else {
      try? mailbox.revokeInsertion(claimed.id)
      localPhase = .error
      showNotice("输入框已断开，文字未写入；请在主应用复制结果。")
      receipt(claimed, state: .uncertain)
      return false
    }
    if !shouldSubmit, let updatedTarget = self.target {
      undoRecord = KeyboardUndoRecord(target: updatedTarget, text: claimed.text,
        before: textDocumentProxy.documentContextBeforeInput,
        after: textDocumentProxy.documentContextAfterInput,
        replacedSelection: replacedSelection)
    }
    spaceSessionID = nil; spaceFinish = nil; awaitingSpaceTranslation = false
    voiceProgress.reset()
    pendingGeneratedPreview = nil; confirmedPreviewID = nil; activeHostEpoch = nil
    localPhase = .done
    do {
      try mailbox.acknowledgeInsertion(claimed.id)
      receipt(claimed, state: .submitted)
    } catch {
      try? mailbox.revokeInsertion(claimed.id)
      localPhase = .error
      showNotice("文字可能已写入，但回执未保存；请核对输入框，不会自动重试。")
      receipt(claimed, state: .uncertain)
    }
    updateAutoCapitalization()
    refreshTypingCandidates()
    return true
  }

  private func receipt(_ request: InsertionRequest, state: InsertionState) {
    var command = VoiceCommand(kind: .insertionReceipt, sessionID: request.sessionID,
      hostEpoch: snapshot.hostEpoch, target: request.target, language: preferences.language)
    command.insertionID = request.id
    command.receipt = state
    try? mailbox?.enqueue(command)
    SharedContainer.post(SharedContainer.commandsNotification)
  }

  // MARK: - Translation & Help-Write
  private func chooseTranslation(_ id: String) {
    if awaitingSpaceTranslation {
      guard let client = spaceSessionID, client == activeClient, let target = activeTarget,
        spaceTranslationTargets.contains(where: { $0.id == id }) else { cancelSpaceVoice(); return }
      awaitingSpaceTranslation = false
      hideTranslationArc()
      var command = VoiceCommand(kind: .finishSpaceTranslation, sessionID: client,
        hostEpoch: activeHostEpoch, target: target, language: preferences.language)
      command.capabilityRevision = activeStart?.capabilityRevision
      command.spaceVoiceFinish = SpaceVoiceFinish(.translate, targetLanguage: id)
      spaceFinish = command.spaceVoiceFinish
      do {
        guard let mailbox else { throw ContractError.unavailable }
        try mailbox.enqueue(command)
        SharedContainer.post(SharedContainer.commandsNotification)
      } catch { cancelSpaceVoice() }
      refreshVoice()
      return
    }
    hideTranslationArc()
    startVoice(kind: .translation, targetLanguage: id)
  }

  private func hideTranslationArc() {
    let wasVisible = !translationArc.isHidden
    translationArc.interrupt()
    translationArc.isHidden = true
    if wasVisible { refreshVoice() }
  }

  private func confirmHelpWriteInsertion() {
    guard confirmedPreviewID == nil, let preview = pendingGeneratedPreview,
      let start = activeStart, let client = activeClient, let target,
      target == activeTarget, snapshot.isFresh(), snapshot.hostEpoch == activeHostEpoch,
      snapshot.generatedPreview == preview, snapshot.sessionID == client,
      preview.isUsable(sessionID: client, target: target), start.intent.kind == .helpWrite,
      KeyboardVoiceDelivery.disposition(start: start, echoedIntent: snapshot.activeIntent,
        confirmedHelpWrite: true) == .insert else {
      showNotice("帮写会话已失效，未插入文字。请取消后重新开始。")
      return
    }
    if send(.confirmGeneratedPreview, session: client, target: target, previewID: preview.id) {
      confirmedPreviewID = preview.id
      refreshVoice()
    }
  }

  private func undoLastInsertion() {
    guard !localPhase.isBusy, let record = undoRecord,
      record.matches(target: target, before: textDocumentProxy.documentContextBeforeInput,
        after: textDocumentProxy.documentContextAfterInput, selection: textDocumentProxy.selectedText) else {
      undoRecord = nil; refreshVoice(); return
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
    refreshVoice()
  }

  // MARK: - Returned Host Voice Handoff
  private func matchesHandoffAnchor(for handoff: HostVoiceActivation, currentTarget: InputTarget?) -> Bool {
    guard let currentTarget, let original = handoff.originalTarget, original == currentTarget,
      let anchor = handoffInputAnchor, anchor.target == currentTarget,
      anchor.before == textDocumentProxy.documentContextBeforeInput,
      anchor.after == textDocumentProxy.documentContextAfterInput,
      anchor.selection == textDocumentProxy.selectedText else {
      return false
    }
    return true
  }

  private func readReturnedHostVoice() {
    guard hasFullAccess, let mailbox,
      let value = try? mailbox.value(HostVoiceActivation.self, for: HostVoiceActivation.mailboxKey),
      value.isValid(), value.id != ignoredHostActivationID else {
      liveHostActivation = nil; returnedHostActivation = nil; return
    }
    if value.phase == .failed && value.isSilentHandoff {
      liveHostActivation = nil
      returnedHostActivation = nil
      ignoredHostActivationID = value.id
      handoffInputAnchor = nil
      voiceFailureFeedback()
      showNotice(value.message ?? "本次语音未完成，请重试。")
      return
    }
    liveHostActivation = [.starting, .recording, .processing].contains(value.phase) ? value : nil
    guard value.phase == .ready, value.text?.isEmpty == false else {
      returnedHostActivation = nil; return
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
      let returned = returnedHostActivation, let mailbox, returned.isValid(), target != nil else { return }
    deliveringReturnedInsertion = true
    defer { deliveringReturnedInsertion = false }
    // Verify original document, keyboard ownership, and cursor/selection context
    // BEFORE committing or auto-inserting so results never write to the wrong field.
    guard matchesHandoffAnchor(for: returned, currentTarget: target) else {
      returnedHostActivation = nil
      ignoredHostActivationID = returned.id
      handoffInputAnchor = nil
      showNotice("输入位置已变化，结果保留在主应用供复制。")
      refreshVoice()
      return
    }
    commitComposition()
    guard let destination = target, destination == returned.originalTarget else {
      returnedHostActivation = nil
      ignoredHostActivationID = returned.id
      handoffInputAnchor = nil
      showNotice("输入位置已变化，结果保留在主应用供复制。")
      refreshVoice()
      return
    }
    do {
      let request = try mailbox.prepareHostVoiceInsertion(returned.id, target: destination)
      let didInsert = try insert(request)
      returnedHostActivation = nil
      ignoredHostActivationID = returned.id
      handoffInputAnchor = nil
      if !didInsert {
        localPhase = .error
        showNotice("本次未再次写入；请核对输入框，结果保留在主应用供复制。")
      } else {
        clearNotice()
      }
    } catch {
      showNotice("暂时无法连接语音，请重试。")
    }
    refreshVoice()
  }

  private func stopForDestinationChange() {
    voiceProgress.reset()
    let wasSpaceSession = spaceSessionID != nil
    spaceHoldTouchActive = false
    toolbarMicHoldActive = false
    spaceVoiceOverlay.dismiss(); spaceSessionID = nil; spaceFinish = nil
    awaitingSpaceTranslation = false; submitIntent = nil
    clearPendingVoiceProbe()
    foregroundHandoffID = nil
    clearStartHandshake()
    webViewTask?.cancel(); webViewTask = nil

    if activeVoiceMode == .webViewLocal {
      voiceBackend.cancelWebViewSession()
    } else if case .webViewHostRelay = activeVoiceMode {
      // A relay detach closes the writer immediately, so always explicitly cancel
      // rather than sending .stop with a truncated PCM stream.
      voiceBackend.cancelWebViewSession()
      if let client = activeClient, let activeTarget, pendingStart == nil {
        send(.cancel, session: client, target: activeTarget)
      }
    } else {
      if let client = activeClient, let activeTarget, pendingStart == nil {
        if activeHostActivationID == client {
          ignoredHostActivationID = client
        }
        let mayFinishDictation = !wasSpaceSession && localPhase == .recording && activeStart?.intent.kind == .dictation
        send(mayFinishDictation ? .stop : .cancel, session: client, target: activeTarget)
      }
    }
    resetVoiceState(phase: .inactive)
  }

  // MARK: - Voice Presentation & Menus
  private func currentVoicePresentation() -> KeyboardVoicePresentation {
    let captureReady: Bool
    switch activeVoiceMode {
    case .webViewLocal: captureReady = localPhase == .recording
    case .webViewHostRelay: captureReady = localPhase == .recording || (snapshot.isFresh() && snapshot.sessionID == activeClient && snapshot.captureReady)
    case .hostPiP, .none: captureReady = snapshot.isFresh() && snapshot.sessionID == activeClient && snapshot.captureReady
    }
    return KeyboardVoicePresentation(phase: localPhase, hasSession: activeClient != nil || foregroundHandoffID != nil || pendingVoiceProbe != nil, captureReady: captureReady)
  }

  private func isShowingSpaceOverlay() -> Bool {
    let ownsSpace = (spaceSessionID != nil && spaceSessionID == activeClient)
      || (pendingVoiceProbe?.isSpaceHold == true)
    return ownsSpace && currentVoicePresentation() != .idle && !awaitingSpaceTranslation
  }

  private func processingVoiceStatusText() -> String {
    if activeStart?.intent.kind == .helpWrite {
      return uiText.text("正在生成内容…")
    }
    if activeStart?.intent.kind == .translation || spaceFinish?.kind == .translate {
      return uiText.text("正在翻译…")
    }
    let activeStyleID = activeStart?.intent.stylePackID ?? selectedStyleID
    let isPolishing = activeVoiceMode != .webViewLocal
      && activeStyleID.map { styleID in
        styleID != "builtin.raw"
          && (configuredCapabilities?.styles.contains(where: { $0.id == styleID }) ?? (activeStart != nil))
      } == true
    if isPolishing {
      return uiText.text("正在润色…")
    }
    return uiText.text("正在识别语音…")
  }

  private func refreshVoice() {
    if (localPhase.isBusy || pendingGeneratedPreview != nil) && candidatePanelExpanded { closeCandidatePanel() }
    if activeClient == nil, [.error, .cancelled, .done, .inactive].contains(localPhase) {
      spaceVoiceOverlay.dismiss(); spaceSessionID = nil; spaceFinish = nil; submitIntent = nil
      awaitingSpaceTranslation = false
    }

    let presentation = currentVoicePresentation()
    let showingSpace = isShowingSpaceOverlay()
    let level: Float = switch activeVoiceMode {
    case .webViewLocal, .webViewHostRelay: localPhase == .recording ? liveLevel : 0
    case .hostPiP, .none: (snapshot.isFresh() && snapshot.sessionID == activeClient && snapshot.captureReady && localPhase == .recording) ? snapshot.level : 0
    }
    let elapsedMs: UInt64 = switch activeVoiceMode {
    case .webViewLocal: liveElapsedMs
    case .webViewHostRelay: max(liveElapsedMs, snapshot.sessionID == activeClient ? snapshot.elapsedMilliseconds : 0)
    case .hostPiP, .none: snapshot.sessionID == activeClient ? snapshot.elapsedMilliseconds : 0
    }

    if showingSpace {
      spaceVoiceOverlay.update(presentation: presentation, level: level)
    } else {
      spaceVoiceOverlay.dismiss()
    }
    root.layer.opacity = showingSpace ? 0 : 1
    root.accessibilityElementsHidden = showingSpace

    // Update Mic button visual state (bottom-right key and top-bar pill)
    keyboardCanvas.micState = switch presentation {
    case .idle: .idle
    case .preparing: .preparing
    case .recording: .recording
    case .processing: .processing
    }
    updateToolbarMicAppearance(for: presentation)

    // Update live top voice strip
    let isRecording = presentation == .recording
    let isPreparingOrProcessing = presentation == .preparing || presentation == .processing
    voiceWaveform.isHidden = !isRecording
    voiceDoneButton.isHidden = !isRecording
    voiceElapsedLabel.isHidden = !isRecording
    if isPreparingOrProcessing { voiceSpinner.startAnimating() } else { voiceSpinner.stopAnimating() }

    if isRecording {
      let amplitude = CGFloat(VoiceWaveform.amplitude(rms: level))
      for (index, bar) in voiceWaveBars.enumerated() {
        let profile = 1 - CGFloat(abs(index - 5)) / 7
        bar.constant = 4 + 18 * amplitude * profile
      }
      if UIAccessibility.isReduceMotionEnabled { voiceWaveform.layoutIfNeeded() }
      else {
        UIView.animate(
          withDuration: PlatformMotion.durationWaveform,
          delay: 0,
          options: [.curveEaseOut, .beginFromCurrentState, .allowUserInteraction]
        ) {
          self.voiceWaveform.layoutIfNeeded()
        }
      }
      let totalSeconds = Int(elapsedMs / 1000)
      voiceElapsedLabel.text = String(format: "%d:%02d", totalSeconds / 60, totalSeconds % 60)
    }

    let partial = activeVoiceMode == .webViewLocal
      ? livePartialText
      : (snapshot.sessionID == activeClient ? snapshot.preview : "")
    if awaitingSpaceTranslation {
      voiceLabel.text = uiText.text("选择翻译语言")
    } else if !partial.isEmpty {
      voiceLabel.text = String(partial.suffix(100))
    } else if presentation == .processing {
      voiceLabel.text = processingVoiceStatusText()
    } else if activeStart?.intent.kind == .helpWrite && isRecording {
      voiceLabel.text = uiText.text("描述要写的内容")
    } else if let title = activeTranslationTitle, activeStart?.intent.kind == .translation, presentation != .idle {
      voiceLabel.text = title
    } else {
      voiceLabel.text = uiText.text(presentation.title)
    }

    // Help-Write preview overlay
    if let preview = pendingGeneratedPreview, previewText.text != preview.text {
      previewText.text = preview.text
    }
    previewCancel.configuration?.title = uiText.text("取消")
    insertPreview.configuration?.title = uiText.text(confirmedPreviewID == nil ? "插入" : "正在确认…")
    insertPreview.isEnabled = confirmedPreviewID == nil
    updateBodyOverlayPresentation()

    // Contextual toolbar buttons
    let canUndo = !localPhase.isBusy && undoRecord?.matches(target: target,
      before: textDocumentProxy.documentContextBeforeInput,
      after: textDocumentProxy.documentContextAfterInput,
      selection: textDocumentProxy.selectedText) == true
    undoButton.isHidden = !canUndo
    helpWriteButton.isHidden = configuredCapabilities?.canHelpWrite != true
    helpWriteButton.isEnabled = !localPhase.isBusy
    styleButton.isHidden = !proposalButton.isHidden
    updateStyleMenu()
    updateOutputLanguageMenu()
    updateHeaderPresentation()
  }

  private func updateToolbarMicAppearance(for presentation: KeyboardVoicePresentation) {
    toolbarMicButton.isHidden = preferences.voiceButtonPlacement != .toolbar
    toolbarMicButton.accessibilityLabel = uiText.text("语音输入")
    let pulseKey = "openless.toolbarMicPulse"
    let resolvedAccent = KeyboardStyle.accent.resolvedColor(with: traitCollection)
    let resolvedMicSurface = KeyboardStyle.micSurface.resolvedColor(with: traitCollection)
    let resolvedMicBorder = KeyboardStyle.micBorder.resolvedColor(with: traitCollection)
    let iconConfig = UIImage.SymbolConfiguration(pointSize: 15, weight: .semibold)

    switch presentation {
    case .idle:
      toolbarMicSpinner.stopAnimating()
      toolbarMicButton.setImage(UIImage(systemName: "mic.fill", withConfiguration: iconConfig), for: .normal)
      toolbarMicButton.tintColor = resolvedAccent
      toolbarMicButton.backgroundColor = resolvedMicSurface
      toolbarMicButton.layer.borderColor = resolvedMicBorder.cgColor
      toolbarMicButton.layer.borderWidth = 1.0
      toolbarMicButton.alpha = hasFullAccess ? 1.0 : 0.45
      toolbarMicButton.layer.removeAnimation(forKey: pulseKey)

    case .preparing:
      toolbarMicButton.setImage(nil, for: .normal)
      toolbarMicSpinner.color = resolvedAccent
      toolbarMicSpinner.startAnimating()
      toolbarMicButton.backgroundColor = resolvedAccent.withAlphaComponent(0.20)
      toolbarMicButton.layer.borderColor = resolvedMicBorder.cgColor
      toolbarMicButton.layer.borderWidth = 1.0
      toolbarMicButton.alpha = 1.0
      toolbarMicButton.layer.removeAnimation(forKey: pulseKey)

    case .recording:
      toolbarMicSpinner.stopAnimating()
      toolbarMicButton.setImage(UIImage(systemName: "stop.fill", withConfiguration: iconConfig), for: .normal)
      toolbarMicButton.tintColor = .white
      toolbarMicButton.backgroundColor = KeyboardStyle.micRecording
      toolbarMicButton.layer.borderColor = nil
      toolbarMicButton.layer.borderWidth = 0
      toolbarMicButton.alpha = 1.0
      if !UIAccessibility.isReduceMotionEnabled, toolbarMicButton.layer.animation(forKey: pulseKey) == nil {
        let pulse = CABasicAnimation(keyPath: "opacity")
        pulse.fromValue = 1.0
        pulse.toValue = 0.72
        pulse.duration = 0.65
        pulse.autoreverses = true
        pulse.repeatCount = .infinity
        pulse.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
        toolbarMicButton.layer.add(pulse, forKey: pulseKey)
      }

    case .processing:
      toolbarMicButton.setImage(nil, for: .normal)
      toolbarMicSpinner.color = resolvedAccent
      toolbarMicSpinner.startAnimating()
      toolbarMicButton.backgroundColor = resolvedAccent.withAlphaComponent(0.16)
      toolbarMicButton.layer.borderColor = resolvedMicBorder.cgColor
      toolbarMicButton.layer.borderWidth = 1.0
      toolbarMicButton.alpha = 1.0
      toolbarMicButton.layer.removeAnimation(forKey: pulseKey)
    }
  }

  private func updateStyleMenu() {
    let caps = configuredCapabilities
    guard styleButton.menu == nil || caps != styleMenuCapabilities
      || selectedStyleID != styleMenuSelection || interfacePreferences.language != styleMenuLanguage else { return }
    styleMenuCapabilities = caps
    styleMenuSelection = selectedStyleID
    styleMenuLanguage = interfacePreferences.language
    let styles = caps?.styleCatalog ?? caps?.styles ?? []
    let title = styles.first { $0.id == selectedStyleID }?.title ?? (selectedStyleID == nil ? "原文" : "模式不可用")
    styleButton.configuration?.attributedTitle = Self.attributedButtonTitle(uiText.text(title), size: 12, weight: .medium)
    styleButton.accessibilityLabel = uiText.text("选择风格")
    styleButton.accessibilityValue = uiText.text(title)
    var actions = [UIAction(title: uiText.text("原文"), state: selectedStyleID == nil ? .on : .off) { [weak self] _ in
      self?.selectedStyleID = nil; self?.clearNotice(); self?.refreshVoice()
    }]
    actions += styles.filter { $0.id != "builtin.raw" }.map { style in
      let ready = configuredCapabilities?.styles.contains(where: { $0.id == style.id }) == true
      let action = UIAction(title: style.title, state: style.id == selectedStyleID ? .on : .off) { [weak self] _ in
        guard let self else { return }
        self.selectedStyleID = style.id
        if !ready { self.showNotice("此风格需要文字模型，请在 OpenLess 中配置。") } else { self.clearNotice() }
        self.refreshVoice()
      }
      if !ready { action.subtitle = uiText.text("需设置文字模型") }
      return action
    }
    let manage = UIAction(title: uiText.text("管理风格与模型"), image: UIImage(systemName: "slider.horizontal.3")) { [weak self] _ in
      guard let url = URL(string: "openless-ios://styles") else { return }
      self?.openContainingApp(url)
    }
    styleButton.menu = UIMenu(title: uiText.text("风格"), children: [
      UIMenu(options: .displayInline, children: actions),
      UIMenu(options: .displayInline, children: [manage])
    ])
  }

  private func updateOutputLanguageMenu() {
    let targets = configuredCapabilities?.translationTargets ?? []
    let selected = preferences.translationOutputLanguage
    guard outputLanguageButton.menu == nil || targets != outputMenuTargets || selected != outputMenuSelection
      || interfacePreferences.language != outputMenuLanguage else { return }
    outputMenuTargets = targets; outputMenuSelection = selected; outputMenuLanguage = interfacePreferences.language
    let title = targets.first(where: { $0.id == selected })?.title ?? uiText.text("翻译")
    outputLanguageButton.configuration?.attributedTitle = Self.attributedButtonTitle(title, size: 12, weight: .medium)
    outputLanguageButton.accessibilityLabel = uiText.text("翻译输出语言")
    outputLanguageButton.accessibilityValue = title
    var actions: [UIMenuElement] = targets.map { option in
      UIAction(title: option.title, state: option.id == selected ? .on : .off) { [weak self] _ in
        guard let self, !self.localPhase.isBusy else { return }
        self.preferences.translationOutputLanguage = option.id
        self.savePreferences()
        self.refreshVoice()
      }
    }
    actions.append(UIAction(title: uiText.text("配置翻译"), image: UIImage(systemName: "slider.horizontal.3")) { [weak self] _ in
      guard let url = URL(string: "openless-ios://styles") else { return }
      self?.openContainingApp(url)
    })
    outputLanguageButton.menu = UIMenu(title: uiText.text("翻译输出语言"), children: actions)
  }

  // MARK: - Notices, Haptics & Containing App
  private func showNotice(_ message: String) {
    notice = message
    noticeBanner.text = uiText.text(message)
    noticeBanner.isHidden = false
    view.setNeedsLayout()
    UIAccessibility.post(notification: .announcement, argument: noticeBanner.text)
    noticeDismissTask?.cancel()
    noticeDismissTask = Task { [weak self] in
      do { try await Task.sleep(for: .seconds(4)) } catch { return }
      self?.clearNotice()
    }
  }

  private func clearNotice() {
    noticeDismissTask?.cancel()
    noticeDismissTask = nil
    guard notice != nil || !noticeBanner.isHidden else { return }
    notice = nil
    noticeBanner.text = nil
    noticeBanner.isHidden = true
    view.setNeedsLayout()
  }

  private func prepareFeedback() {
    guard preferences.haptics && hasFullAccess else { return }
    lightKeyFeedback.prepare()
    mediumKeyFeedback.prepare()
    deleteKeyFeedback.prepare()
    voiceStartFeedback.prepare()
    voiceStopFeedback.prepare()
    voiceErrorFeedback.prepare()
    selectionFeedback.prepare()
  }

  private func addButtonFeedback(_ button: UIButton, kind: FeedbackKind, event: UIControl.Event = .touchUpInside) {
    button.addAction(UIAction { [weak self] _ in self?.prepareFeedback() }, for: .touchDown)
    button.addAction(UIAction { [weak self] _ in self?.feedback(kind: kind) }, for: event)
  }

  private func feedback(kind: FeedbackKind) {
    if preferences.haptics && hasFullAccess {
      switch kind {
      case .input: lightKeyFeedback.impactOccurred(intensity: 0.72)
      case .modifier: mediumKeyFeedback.impactOccurred(intensity: 0.85)
      case .delete: deleteKeyFeedback.impactOccurred(intensity: 0.9)
      case .control: lightKeyFeedback.impactOccurred(intensity: 0.65)
      case .cursor: selectionFeedback.selectionChanged()
      }
    }
    if kind != .control && kind != .cursor, preferences.keySound, hasFullAccess {
      KeyboardClickSounds.play()
    }
  }

  private func voiceFeedback(starting: Bool) {
    guard preferences.haptics && hasFullAccess else { return }
    let generator = starting ? voiceStartFeedback : voiceStopFeedback
    generator.impactOccurred(intensity: 1.0)
  }

  private func voiceFailureFeedback() {
    guard preferences.haptics && hasFullAccess else { return }
    voiceErrorFeedback.notificationOccurred(.error)
  }

  private func dismissFromUser() {
    commitComposition()
    super.dismissKeyboard()
  }

  private func openContainingApp(_ url: URL) {
    let dispatched = urlBridge.open(url) { [weak self] accepted in
      if !accepted { self?.showNotice("请打开 OpenLess 继续录音。") }
    }
    if !dispatched { showNotice("请打开 OpenLess 继续录音。") }
  }

  private func openApp() {
    guard let url = URL(string: "openless-ios://settings") else { return }
    openContainingApp(url)
  }
}
