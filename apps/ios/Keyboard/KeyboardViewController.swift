import Combine
import OpenLessShared
import OSLog
import SwiftUI
import UIKit

@MainActor
final class KeyboardViewController: UIInputViewController {
  private static let logger = Logger(subsystem: "app.openless.ios", category: "keyboard-connection")
  private var isKeyboardPresented = false
  // MARK: - Core Controllers & State

  private let inputEngine = KeyboardInputEngine()
  private let chromeModel = KeyboardChromeModel()
  private let clipboardModel = KeyboardClipboardPanelModel()
  private let urlBridge = KeyboardOpenURLBridge()
  private var voiceCoordinator: KeyboardVoiceCoordinator!
  private var webViewCapture: WebViewAudioCapture!

  // MARK: - Orthogonal View Layers

  private let topBarContainer = UIView()
  private let keyPlaneContainer = UIView()
  private let candidateDrawerContainer = UIView()
  private let candidateDrawerBackdropView = UIVisualEffectView(effect: UIBlurEffect(style: .systemThinMaterial))
  private let clipboardContainer = UIView()
  private let clipboardBackdropView = UIVisualEffectView(effect: UIBlurEffect(style: .systemThinMaterial))
  private let translationArcView = TranslationArcView()
  private let spaceVoiceOverlay = SpaceVoiceOverlay()

  private var keyboardView: GiellaKeyboardView!
  private var toolbarHost: UIHostingController<DictusToolbarView>!
  private var candidateDrawerHost: UIHostingController<KeyboardCandidateDrawerView>?
  private var clipboardHost: UIHostingController<KeyboardClipboardPanel>?
  private var clipboardHostLanguage: AppLanguage?
  private var clipboardRefreshTask: Task<Void, Never>?
  private var clipboardRefreshToken: UInt64 = 0
  private var hasLoadedClipboardHistory = false
  private var lastObservedPasteboardChangeCount: Int?
  private var lastSyncedSystemPasteboardText: String?
  private var pendingAuthorizedPasteboardItems: (changeCount: Int, items: [String])?
  private nonisolated(unsafe) var clipboardObserverTokens: [NSObjectProtocol] = []
  private let clipboardQueue = DispatchQueue(label: "app.openless.ios.keyboard-clipboard", qos: .userInitiated)

  private var heightConstraint: NSLayoutConstraint?

  private var cancellables: Set<AnyCancellable> = []
  private nonisolated(unsafe) var lifecycleTokens: [NSObjectProtocol] = []
  private var vocabularyToken: DarwinNotificationToken?
  private var vocabularyRefreshTask: Task<Void, Never>?
  private lazy var currentTheme = DictusTheme.current(for: traitCollection)
  private var interfacePreferences = InterfacePreferences()
  private var isCandidateDrawerVisible = false
  private var isClipboardVisible = false
  private var isTranslationArcVisible = false
  private var candidateDrawerAnimator: UIViewPropertyAnimator?
  private var candidateDrawerGeneration: UInt64 = 0
  private var clipboardAnimator: UIViewPropertyAnimator?
  private var clipboardGeneration: UInt64 = 0
  private var translationArcAnimator: UIViewPropertyAnimator?
  private var translationArcGeneration: UInt64 = 0
  private var holdVoiceViaSpacebar = false
  private var cachedHostBundleID: String?
  private var hasResolvedHostBundleID = false

  // MARK: - UIInputViewController Lifecycle

  override func loadView() {
    let audioInputView = KeyboardAudioInputView(frame: .zero, inputViewStyle: .keyboard)
    audioInputView.allowsSelfSizing = true
    audioInputView.onGeometryChange = { [weak self] geometry in
      self?.applyGeometry(geometry)
    }
    inputView = audioInputView
  }

  override func viewDidLoad() {
    super.viewDidLoad()

    hasDictationKey = true
    setupVoiceStack()
    voiceCoordinator.preloadSharedStateSynchronously()
    loadInterfaceAndSharedPreferences()
    setupViewHierarchy()
    wireInputEngine()
    wireChromeCallbacks()
    wireClipboardCallbacks()
    wireVoiceCoordinator()
    updateKeyboardHeight()
    requestSystemSupplementaryLexicon()
    observeSuspensionLifecycle()
  }

  deinit {
    for token in lifecycleTokens {
      NotificationCenter.default.removeObserver(token)
    }
    for token in clipboardObserverTokens {
      NotificationCenter.default.removeObserver(token)
    }
  }

  private func observeSuspensionLifecycle() {
    let center = NotificationCenter.default
    let names: [Notification.Name] = [
      UIApplication.willResignActiveNotification,
      UIApplication.didEnterBackgroundNotification,
      NSNotification.Name.NSExtensionHostWillResignActive,
      NSNotification.Name.NSExtensionHostDidEnterBackground,
    ]
    for name in names {
      let token = center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
        MainActor.assumeIsolated {
          guard let self, self.isKeyboardPresented else { return }
          self.suspendClipboardRefresh()
          self.stopObservingVocabularyUpdates()
          self.voiceCoordinator.prepareForExtensionSuspension()
          SharedContainer.closeSharedMailbox(checkpoint: false)
        }
      }
      lifecycleTokens.append(token)
    }
    for name in [UIApplication.didBecomeActiveNotification, Notification.Name.NSExtensionHostDidBecomeActive] {
      lifecycleTokens.append(center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
        MainActor.assumeIsolated { self?.resumeKeyboardIfNeeded() }
      })
    }
  }

  private func resumeKeyboardIfNeeded() {
    guard isKeyboardPresented, viewIfLoaded?.window != nil else { return }
    let needsActivation = voiceCoordinator.isSuspended || chromeModel.hasFullAccess != hasFullAccess
    if needsActivation {
      loadInterfaceAndSharedPreferences()
      refreshThemeAndLayout()
      activateKeyboard()
    }
    if isClipboardVisible {
      if canShowClipboardButton {
        startObservingClipboardChanges()
        syncClipboardIfPasteboardChanged()
      } else {
        closeClipboardPanel(animated: false)
      }
    }
  }

  override func viewWillAppear(_ animated: Bool) {
    super.viewWillAppear(animated)

    hasDictationKey = true
    loadInterfaceAndSharedPreferences()
    refreshThemeAndLayout()
    updateKeyboardHeight()
    inputEngine.syncReturnKey(proxy: textDocumentProxy)
    inputEngine.textDidChange(proxy: textDocumentProxy)
    isKeyboardPresented = true
    activateKeyboard()
  }

  private func activateKeyboard() {
    chromeModel.hasFullAccess = hasFullAccess
    chromeModel.canShowClipboard = canShowClipboardButton
    voiceCoordinator.activate()
    KeyboardClickSounds.prepareForInteraction(hapticStrength: voiceCoordinator.preferences.hapticStrength)
    reportKeyboardFullAccessStatus()
    startObservingVocabularyUpdates()
  }

  override func viewDidAppear(_ animated: Bool) {
    super.viewDidAppear(animated)
    hasDictationKey = true
    resumeKeyboardIfNeeded()
  }

  override func viewWillDisappear(_ animated: Bool) {
    super.viewWillDisappear(animated)
    isKeyboardPresented = false

    keyboardView?.cancelActiveInteractions()
    keyboardView?.updateSpacebarStreamingText(nil)
    chromeModel.isToolbarVoiceHolding = false
    chromeModel.isToolbarVoiceCancelArmed = false
    chromeModel.isSpaceOverlayActive = false
    holdVoiceViaSpacebar = false
    suspendClipboardRefresh()
    spaceVoiceOverlay.dismiss(animated: false)
    hideTranslationArc()
    closeClipboardPanel(animated: false)
    unmountClipboardHost()
    lastObservedPasteboardChangeCount = nil
    lastSyncedSystemPasteboardText = nil
    pendingAuthorizedPasteboardItems = nil
    inputEngine.clearComposition()
    setCandidateDrawerVisible(false, animated: false)
    unmountCandidateDrawerHost()
    webViewCapture.teardown()
    voiceCoordinator.deactivate()
    SharedContainer.closeSharedMailbox(checkpoint: false)
    stopObservingVocabularyUpdates()
    cachedHostBundleID = nil
    hasResolvedHostBundleID = false
  }

  override func didReceiveMemoryWarning() {
    super.didReceiveMemoryWarning()

    voiceCoordinator.handleMemoryWarning()
    webViewCapture.teardown()
    inputEngine.handleMemoryWarning()
    KeyboardClickSounds.releaseGenerators()
    HostAppResolver.clearCache()
    cachedHostBundleID = nil
    hasResolvedHostBundleID = false
    if !isClipboardVisible {
      unmountClipboardHost()
    }
    if !isCandidateDrawerVisible {
      unmountCandidateDrawerHost()
    }
  }

  override func textDidChange(_ textInput: (any UITextInput)?) {
    super.textDidChange(textInput)
    let showClipboard = canShowClipboardButton
    if chromeModel.canShowClipboard != showClipboard {
      chromeModel.canShowClipboard = showClipboard
    }
    if isClipboardVisible {
      if showClipboard {
        syncClipboardIfPasteboardChanged()
      } else {
        closeClipboardPanel(animated: false)
      }
    }
    inputEngine.textDidChange(proxy: textDocumentProxy)
    voiceCoordinator.invalidateUndoIfContextChanged()
    let hasUndo = voiceCoordinator.hasValidUndo
    if chromeModel.canUndoVoiceInsertion != hasUndo {
      chromeModel.canUndoVoiceInsertion = hasUndo
    }
    _ = voiceCoordinator.tryDeliverPendingInsertionsIfNeeded()
  }

  override func traitCollectionDidChange(_ previousTraitCollection: UITraitCollection?) {
    super.traitCollectionDidChange(previousTraitCollection)
    if traitCollection.userInterfaceStyle != previousTraitCollection?.userInterfaceStyle
      || traitCollection.horizontalSizeClass != previousTraitCollection?.horizontalSizeClass
      || traitCollection.verticalSizeClass != previousTraitCollection?.verticalSizeClass
    {
      refreshThemeAndLayout()
      updateKeyboardHeight()
    }
  }

  override func viewWillTransition(to size: CGSize, with coordinator: any UIViewControllerTransitionCoordinator) {
    super.viewWillTransition(to: size, with: coordinator)
    coordinator.animate(alongsideTransition: { [weak self] _ in
      self?.view.setNeedsLayout()
    }, completion: { [weak self] _ in
      self?.refreshThemeAndLayout()
      self?.updateKeyboardHeight()
    })
  }

  // MARK: - Setup & Composition

  private func setupVoiceStack() {
    webViewCapture = WebViewAudioCapture(
      containerURLProvider: { [weak self] in
        guard self?.hasFullAccess == true else { return nil }
        return SharedContainer.containerURL
      },
      hostViewProvider: { [weak self] in self?.view }
    )

    let sharedDefaults: UserDefaults = {
      if hasFullAccess,
         let groupID = SharedContainer.location?.identifier,
         let suite = UserDefaults(suiteName: groupID)
      {
        return suite
      }
      return .standard
    }()

    voiceCoordinator = KeyboardVoiceCoordinator(
      mailboxProvider: { [weak self] in
        guard self?.hasFullAccess == true else { return nil }
        return try? SharedContainer.sharedMailbox()
      },
      sharedMemoryProvider: { [weak self] in
        guard self?.hasFullAccess == true else { return nil }
        return SharedContainer.voiceSharedMemory
      },
      livenessProvider: { [weak self] in
        guard self?.hasFullAccess == true, let probe = SharedContainer.hostLivenessProbe else { return nil }
        return LiveHostLivenessAdapter(probe: probe)
      },
      capturePort: webViewCapture,
      localTranscriber: KeyboardOnDeviceTranscriber(),
      appGroupIdentifierProvider: { [weak self] in
        guard self?.hasFullAccess == true else { return nil }
        return SharedContainer.location?.identifier
      },
      defaults: sharedDefaults
    )
    voiceCoordinator.contextProvider = self
    voiceCoordinator.urlOpener = self
  }

  private func setupViewHierarchy() {
    view.backgroundColor = .clear

    // 1. Fixed 52pt Top Toolbar (NEVER extends over UIKit key plane)
    topBarContainer.translatesAutoresizingMaskIntoConstraints = false
    topBarContainer.backgroundColor = .clear
    view.addSubview(topBarContainer)

    toolbarHost = UIHostingController(rootView: DictusToolbarView(model: chromeModel, urlBridge: urlBridge))
    toolbarHost.view.translatesAutoresizingMaskIntoConstraints = false
    toolbarHost.view.backgroundColor = .clear
    addChild(toolbarHost)
    topBarContainer.addSubview(toolbarHost.view)
    toolbarHost.view.dictusFill(superview: topBarContainer)
    toolbarHost.didMove(toParent: self)

    // 2. Pure UIKit Key Plane (Direct UITouch, zero SwiftUI gesture interception)
    keyPlaneContainer.translatesAutoresizingMaskIntoConstraints = false
    keyPlaneContainer.backgroundColor = .clear
    view.addSubview(keyPlaneContainer)

    let initialLayout = buildKeyboardLayout()
    keyboardView = GiellaKeyboardView(definition: initialLayout, theme: currentTheme)
    keyboardView.translatesAutoresizingMaskIntoConstraints = false
    keyboardView.delegate = self
    keyboardView.localizer = currentLocalizer
    keyPlaneContainer.addSubview(keyboardView)
    keyboardView.dictusFill(superview: keyPlaneContainer)

    // 3. Orthogonal Overlay Containers (strictly hidden & non-interactive when inactive)
    candidateDrawerContainer.translatesAutoresizingMaskIntoConstraints = false
    candidateDrawerContainer.backgroundColor = .clear
    candidateDrawerContainer.isOpaque = false
    candidateDrawerContainer.isHidden = true
    candidateDrawerContainer.isUserInteractionEnabled = false
    candidateDrawerBackdropView.translatesAutoresizingMaskIntoConstraints = false
    candidateDrawerBackdropView.isUserInteractionEnabled = false
    // Native iOS 26 keyboard chrome already provides the unified backdrop; hiding the opaque
    // blur view prevents harsh white seams and multi-row glass artifacts when keyPlane is hidden.
    candidateDrawerBackdropView.isHidden = true
    candidateDrawerContainer.addSubview(candidateDrawerBackdropView)
    candidateDrawerBackdropView.dictusFill(superview: candidateDrawerContainer)
    view.addSubview(candidateDrawerContainer)

    clipboardContainer.translatesAutoresizingMaskIntoConstraints = false
    clipboardContainer.backgroundColor = .clear
    clipboardContainer.isOpaque = false
    clipboardContainer.isHidden = true
    clipboardContainer.isUserInteractionEnabled = false
    clipboardBackdropView.translatesAutoresizingMaskIntoConstraints = false
    clipboardBackdropView.isUserInteractionEnabled = false
    clipboardBackdropView.isHidden = true
    clipboardBackdropView.layer.cornerRadius = 16
    clipboardBackdropView.layer.cornerCurve = .continuous
    clipboardBackdropView.clipsToBounds = true
    clipboardContainer.addSubview(clipboardBackdropView)
    clipboardBackdropView.dictusFill(superview: clipboardContainer)
    view.addSubview(clipboardContainer)

    translationArcView.translatesAutoresizingMaskIntoConstraints = false
    translationArcView.backgroundColor = .clear
    translationArcView.isHidden = true
    translationArcView.isUserInteractionEnabled = false
    translationArcView.onChoose = { [weak self] targetLang in
      guard let self else { return }
      self.hideTranslationArc()
      self.voiceCoordinator.selectTranslationTarget(targetLang)
      Task { await self.voiceCoordinator.startVoice(mode: .translation, targetLanguage: targetLang) }
    }
    translationArcView.onCancel = { [weak self] in
      self?.hideTranslationArc()
    }
    view.addSubview(translationArcView)

    spaceVoiceOverlay.translatesAutoresizingMaskIntoConstraints = false
    spaceVoiceOverlay.backgroundColor = .clear
    view.addSubview(spaceVoiceOverlay)

    NSLayoutConstraint.activate([
      topBarContainer.topAnchor.constraint(equalTo: view.topAnchor),
      topBarContainer.leadingAnchor.constraint(equalTo: view.leadingAnchor),
      topBarContainer.trailingAnchor.constraint(equalTo: view.trailingAnchor),
      topBarContainer.heightAnchor.constraint(equalToConstant: KeyPlaneGeometry.toolbarHeight),

      keyPlaneContainer.topAnchor.constraint(equalTo: topBarContainer.bottomAnchor),
      keyPlaneContainer.leadingAnchor.constraint(equalTo: view.leadingAnchor),
      keyPlaneContainer.trailingAnchor.constraint(equalTo: view.trailingAnchor),
      keyPlaneContainer.bottomAnchor.constraint(equalTo: view.bottomAnchor),

      candidateDrawerContainer.topAnchor.constraint(equalTo: topBarContainer.bottomAnchor),
      candidateDrawerContainer.leadingAnchor.constraint(equalTo: view.leadingAnchor),
      candidateDrawerContainer.trailingAnchor.constraint(equalTo: view.trailingAnchor),
      candidateDrawerContainer.bottomAnchor.constraint(equalTo: view.bottomAnchor),

      clipboardContainer.topAnchor.constraint(equalTo: view.topAnchor),
      clipboardContainer.leadingAnchor.constraint(equalTo: view.leadingAnchor),
      clipboardContainer.trailingAnchor.constraint(equalTo: view.trailingAnchor),
      clipboardContainer.bottomAnchor.constraint(equalTo: view.bottomAnchor),

      translationArcView.topAnchor.constraint(equalTo: topBarContainer.bottomAnchor),
      translationArcView.leadingAnchor.constraint(equalTo: view.leadingAnchor),
      translationArcView.trailingAnchor.constraint(equalTo: view.trailingAnchor),
      translationArcView.bottomAnchor.constraint(equalTo: view.bottomAnchor),

      spaceVoiceOverlay.topAnchor.constraint(equalTo: topBarContainer.bottomAnchor),
      spaceVoiceOverlay.leadingAnchor.constraint(equalTo: view.leadingAnchor),
      spaceVoiceOverlay.trailingAnchor.constraint(equalTo: view.trailingAnchor),
      spaceVoiceOverlay.bottomAnchor.constraint(equalTo: view.bottomAnchor),
    ])
  }

  // MARK: - Reactive Bindings

  private func wireInputEngine() {
    inputEngine.$preedit
      .sink { [weak self] value in
        guard let self, self.chromeModel.preedit != value else { return }
        self.chromeModel.preedit = value
      }
      .store(in: &cancellables)

    inputEngine.$candidates
      .sink { [weak self] list in
        guard let self, self.chromeModel.candidates != list else { return }
        self.chromeModel.candidates = list
      }
      .store(in: &cancellables)

    inputEngine.$hasMoreCandidates
      .sink { [weak self] value in
        guard let self, self.chromeModel.hasMoreCandidates != value else { return }
        self.chromeModel.hasMoreCandidates = value
      }
      .store(in: &cancellables)

    inputEngine.$isCandidateDrawerExpanded
      .sink { [weak self] expanded in
        guard let self else { return }
        if self.chromeModel.isCandidateDrawerExpanded != expanded {
          self.chromeModel.isCandidateDrawerExpanded = expanded
        }
        self.setCandidateDrawerVisible(expanded)
      }
      .store(in: &cancellables)

    inputEngine.onPageChanged = { [weak self] newPage in
      self?.keyboardView?.page = newPage
    }

    inputEngine.onReturnKeyAppearanceChanged = { [weak self] appearance in
      self?.keyboardView?.updateReturnKey(appearance)
    }

    inputEngine.onLayoutInvalidated = { [weak self] in
      self?.refreshKeyboardDefinition()
    }

    inputEngine.onLanguageChanged = { [weak self] language in
      guard let self, self.hasFullAccess else { return }
      self.voiceCoordinator.updateInputLanguage(language)
    }

    inputEngine.onDocumentMutated = { [weak self] in
      guard let self else { return }
      self.voiceCoordinator.dismissRecovery()
      self.voiceCoordinator.invalidateUndoIfContextChanged()
      self.chromeModel.canUndoVoiceInsertion = self.voiceCoordinator.hasValidUndo
    }
  }

  private func wireChromeCallbacks() {
    chromeModel.onSelectCandidate = { [weak self] index in
      guard let self else { return }
      KeyboardClickSounds.playSelectionFeedback(hapticStrength: self.voiceCoordinator.preferences.hapticStrength)
      self.inputEngine.selectCandidate(at: index, proxy: self.textDocumentProxy)
    }
    chromeModel.onToggleCandidateDrawer = { [weak self] in
      self?.inputEngine.toggleCandidateDrawer()
    }
    chromeModel.onLoadMoreCandidates = { [weak self] in
      self?.inputEngine.loadMoreCandidates()
    }
    chromeModel.onOpenClipboard = { [weak self] in
      self?.openClipboardPanel()
    }
    chromeModel.onDismissRecovery = { [weak self] in self?.voiceCoordinator.dismissRecovery() }
    chromeModel.onInsertOriginal = { [weak self] in self?.voiceCoordinator.insertOriginal() }
    chromeModel.onRetryPolish = { [weak self] in
      Task { await self?.voiceCoordinator.retryPolish() }
    }
    chromeModel.onUndoVoiceInsertion = { [weak self] in
      guard let self else { return }
      KeyboardClickSounds.playSelectionFeedback(hapticStrength: self.voiceCoordinator.preferences.hapticStrength)
      _ = self.voiceCoordinator.performUndo()
      self.chromeModel.canUndoVoiceInsertion = self.voiceCoordinator.hasValidUndo
    }
    chromeModel.onSelectStyle = { [weak self] styleID in
      guard let self else { return }
      KeyboardClickSounds.playSelectionFeedback(hapticStrength: self.voiceCoordinator.preferences.hapticStrength)
      self.voiceCoordinator.selectStyle(styleID)
    }
    chromeModel.onSelectTranslationTarget = { [weak self] language in
      guard let self else { return }
      KeyboardClickSounds.playSelectionFeedback(hapticStrength: self.voiceCoordinator.preferences.hapticStrength)
      self.voiceCoordinator.selectTranslationTarget(language)
    }
    chromeModel.onOpenTranslationArc = { [weak self] in
      self?.showTranslationArc()
    }
    chromeModel.onVoiceTap = { [weak self] in
      guard let self else { return }
      KeyboardClickSounds.playVoiceBoundaryFeedback(hapticStrength: self.voiceCoordinator.preferences.hapticStrength)
      self.voiceCoordinator.toggleVoice()
    }
    chromeModel.onVoiceTouchUpKeepRecording = { [weak self] in
      self?.chromeModel.isToolbarVoiceHolding = false
      self?.chromeModel.isToolbarVoiceCancelArmed = false
    }
    chromeModel.onVoiceHoldBegan = { [weak self] in
      guard let self else { return }
      self.chromeModel.isToolbarVoiceHolding = true
      self.chromeModel.isToolbarVoiceCancelArmed = false
      KeyboardClickSounds.playVoiceBoundaryFeedback(hapticStrength: self.voiceCoordinator.preferences.hapticStrength)
      Task { await self.voiceCoordinator.startVoice() }
    }
    chromeModel.onVoiceTouchDownStart = chromeModel.onVoiceHoldBegan
    chromeModel.onVoiceHoldEnded = { [weak self] cancelled in
      guard let self else { return }
      self.chromeModel.isToolbarVoiceHolding = false
      self.chromeModel.isToolbarVoiceCancelArmed = false
      KeyboardClickSounds.playVoiceBoundaryFeedback(hapticStrength: self.voiceCoordinator.preferences.hapticStrength)
      Task {
        if cancelled {
          await self.voiceCoordinator.cancelVoice()
        } else {
          await self.voiceCoordinator.finishVoice()
        }
      }
    }
    chromeModel.onVoiceCancelDragChanged = { [weak self] armed in
      guard let self else { return }
      if self.chromeModel.isToolbarVoiceCancelArmed != armed {
        self.chromeModel.isToolbarVoiceCancelArmed = armed
        KeyboardClickSounds.playSelectionFeedback(hapticStrength: self.voiceCoordinator.preferences.hapticStrength)
      }
    }
    chromeModel.onVoiceCancel = { [weak self] in
      guard let self else { return }
      KeyboardClickSounds.playSelectionFeedback(hapticStrength: self.voiceCoordinator.preferences.hapticStrength)
      Task { await self.voiceCoordinator.cancelVoice() }
    }
    chromeModel.onVoiceConfirm = { [weak self] in
      guard let self else { return }
      KeyboardClickSounds.playVoiceBoundaryFeedback(hapticStrength: self.voiceCoordinator.preferences.hapticStrength)
      Task { await self.voiceCoordinator.finishVoice() }
    }
  }

  private func wireVoiceCoordinator() {
    voiceCoordinator.$phase
      .sink { [weak self] phase in
        guard let self else { return }
        if !phase.isBusy {
          self.chromeModel.isToolbarVoiceHolding = false
          self.chromeModel.isToolbarVoiceCancelArmed = false
        }
        self.chromeModel.voicePhase = phase
        self.keyboardView?.updateVoiceRecording(phase == .recording)
        self.keyboardView?.updateSpacebarStreamingText(phase.isBusy ? self.voiceCoordinator.partialText : nil)
        if self.holdVoiceViaSpacebar {
          if phase.isBusy {
            self.spaceVoiceOverlay.update(
              phase: phase,
              level: self.voiceCoordinator.audioLevel,
              elapsedSeconds: self.voiceCoordinator.elapsedSeconds
            )
          } else {
            self.holdVoiceViaSpacebar = false
            self.chromeModel.isSpaceOverlayActive = false
            self.spaceVoiceOverlay.dismiss(animated: true, handoffToToolbar: false)
          }
        }
      }
      .store(in: &cancellables)

    voiceCoordinator.$audioLevel
      .sink { [weak self] level in
        guard let self else { return }
        if self.holdVoiceViaSpacebar {
          self.spaceVoiceOverlay.update(
            phase: self.voiceCoordinator.phase,
            level: level,
            elapsedSeconds: self.voiceCoordinator.elapsedSeconds
          )
        } else {
          self.chromeModel.audioMeter.audioLevel = level
        }
      }
      .store(in: &cancellables)

    voiceCoordinator.$elapsedSeconds
      .sink { [weak self] seconds in
        guard let self else { return }
        if Int(seconds) != Int(self.chromeModel.elapsedSeconds) || seconds == 0 {
          self.chromeModel.elapsedSeconds = seconds
        }
        if self.holdVoiceViaSpacebar {
          self.spaceVoiceOverlay.update(
            phase: self.voiceCoordinator.phase,
            level: self.voiceCoordinator.audioLevel,
            elapsedSeconds: seconds
          )
        }
      }
      .store(in: &cancellables)

    voiceCoordinator.$partialText
      .sink { [weak self] text in
        guard let self else { return }
        self.chromeModel.partialText = text
        self.keyboardView?.updateSpacebarStreamingText(self.voiceCoordinator.phase.isBusy ? text : nil)
      }
      .store(in: &cancellables)

    voiceCoordinator.$statusBanner
      .sink { [weak self] banner in self?.chromeModel.statusBanner = banner }
      .store(in: &cancellables)

    voiceCoordinator.$capabilities
      .sink { [weak self] caps in
        guard let self else { return }
        // IMPORTANT: Combine `@Published` emits in `willSet` BEFORE `voiceCoordinator.capabilities` updates.
        // Always compute the effective style using the incoming `caps` value (and reconciled state)
        // so reopening the keyboard never flashes or sticks on "原样"/"原文".
        self.chromeModel.capabilities = caps
        let reconciled = KeyboardStyleSelection.reconcile(
          state: self.voiceCoordinator.styleState,
          appActiveStyleID: caps.activeStyleID
        )
        let resolved = self.voiceCoordinator.resolveEffectiveStyle(capabilities: caps, state: reconciled)
        if self.chromeModel.activeStyleID != resolved.id {
          self.chromeModel.activeStyleID = resolved.id
        }
        if self.chromeModel.activeStyleTitle != resolved.title {
          self.chromeModel.activeStyleTitle = resolved.title
        }
      }
      .store(in: &cancellables)

    voiceCoordinator.$styleState
      .sink { [weak self] newState in
        guard let self else { return }
        let resolved = self.voiceCoordinator.resolveEffectiveStyle(
          capabilities: self.voiceCoordinator.capabilities,
          state: newState
        )
        if self.chromeModel.activeStyleID != resolved.id {
          self.chromeModel.activeStyleID = resolved.id
        }
        if self.chromeModel.activeStyleTitle != resolved.title {
          self.chromeModel.activeStyleTitle = resolved.title
        }
      }
      .store(in: &cancellables)

    voiceCoordinator.$activeMode
      .sink { [weak self] mode in
        guard let self, self.chromeModel.activeMode != mode else { return }
        self.chromeModel.activeMode = mode
      }
      .store(in: &cancellables)

    voiceCoordinator.$selectedTranslationTarget
      .sink { [weak self] target in
        guard let self, self.chromeModel.selectedTranslationTarget != target else { return }
        self.chromeModel.selectedTranslationTarget = target
      }
      .store(in: &cancellables)

    voiceCoordinator.$undoRecord
      .sink { [weak self] _ in
        guard let self else { return }
        self.chromeModel.canUndoVoiceInsertion = self.voiceCoordinator.hasValidUndo
      }
      .store(in: &cancellables)

    voiceCoordinator.onPreferencesChanged = { [weak self] prefs in
      guard let self else { return }
      self.inputEngine.preferences = prefs
      self.chromeModel.voiceButtonPlacement = prefs.voiceButtonPlacement
      self.keyboardView?.spaceHoldUsesRecording = prefs.longPressSpaceRecords
        || prefs.voiceButtonPlacement == .spaceLongPress
      self.refreshKeyboardDefinition()
      self.updateKeyboardHeight()
    }

    voiceCoordinator.onTextInserted = { [weak self] _ in
      guard let self else { return }
      self.inputEngine.markExternalTextInserted(proxy: self.textDocumentProxy)
      self.chromeModel.canUndoVoiceInsertion = self.voiceCoordinator.hasValidUndo
    }

    voiceCoordinator.onPrepareForHeavyVoiceProcessing = { [weak self] in
      guard let self else { return }
      KeyboardClickSounds.releaseGenerators()
      self.inputEngine.handleMemoryWarning()
      if !self.isClipboardVisible {
        self.unmountClipboardHost()
      }
      if !self.isCandidateDrawerVisible {
        self.unmountCandidateDrawerHost()
      }
    }
  }

  private func wireClipboardCallbacks() {
    clipboardModel.onClose = { [weak self] in self?.closeClipboardPanel() }
    clipboardModel.onImport = { [weak self] items in
      self?.importAuthorizedClipboardItems(items)
    }
    clipboardModel.onInsert = { [weak self] item in
      guard let self, self.isKeyboardPresented, self.isClipboardVisible else { return }
      self.closeClipboardPanel()
      self.textDocumentProxy.insertText(item.text)
      self.inputEngine.markExternalTextInserted(proxy: self.textDocumentProxy)
    }
    clipboardModel.onTogglePin = { [weak self] id in
      self?.mutateClipboardHistory { history in
        _ = history.togglePin(id)
      }
    }
    clipboardModel.onDelete = { [weak self] id in
      self?.mutateClipboardHistory { history in
        history.remove(id)
      }
    }
    clipboardModel.onClearHistory = { [weak self] keepPinned in
      self?.mutateClipboardHistory { history in
        history.clear(keepPinned: keepPinned)
      }
    }
  }

  // MARK: - Orthogonal Overlays (Strict Non-Hijacking Lifecycle)

  private func makePanelOpenTiming() -> UITimingCurveProvider {
    UICubicTimingParameters(
      controlPoint1: CGPoint(x: 0.32, y: 0.72),
      controlPoint2: CGPoint(x: 0.0, y: 1.0)
    )
  }

  private func makePanelCloseTiming() -> UITimingCurveProvider {
    UICubicTimingParameters(
      controlPoint1: CGPoint(x: 0.32, y: 0.72),
      controlPoint2: CGPoint(x: 0.0, y: 1.0)
    )
  }

  private func setCandidateDrawerVisible(_ visible: Bool, animated: Bool = true) {
    // Store explicit local state BEFORE animating: Combine `@Published` fires in `willSet`
    // before `inputEngine.isCandidateDrawerExpanded` updates.
    isCandidateDrawerVisible = visible
    candidateDrawerGeneration &+= 1
    let generation = candidateDrawerGeneration
    candidateDrawerAnimator?.stopAnimation(true)
    candidateDrawerAnimator = nil

    let reduceMotion = UIAccessibility.isReduceMotionEnabled
    if visible {
      keyboardView?.cancelActiveInteractions()
      if candidateDrawerHost == nil {
        let host = UIHostingController(rootView: KeyboardCandidateDrawerView(model: chromeModel))
        host.view.translatesAutoresizingMaskIntoConstraints = false
        host.view.backgroundColor = .clear
        addChild(host)
        candidateDrawerContainer.addSubview(host.view)
        host.view.dictusFill(superview: candidateDrawerContainer)
        candidateDrawerContainer.sendSubviewToBack(candidateDrawerBackdropView)
        host.didMove(toParent: self)
        candidateDrawerHost = host
      }
      if candidateDrawerContainer.isHidden {
        candidateDrawerContainer.alpha = 0
        candidateDrawerContainer.transform = reduceMotion
          ? .identity
          : CGAffineTransform(translationX: 0, y: -14).scaledBy(x: 0.96, y: 0.92)
      }
      candidateDrawerContainer.isHidden = false
      candidateDrawerContainer.isUserInteractionEnabled = true
      keyPlaneContainer.isUserInteractionEnabled = false

      let animator = UIViewPropertyAnimator(
        duration: reduceMotion ? 0.15 : 0.38,
        timingParameters: makePanelOpenTiming()
      )
      animator.addAnimations {
        self.candidateDrawerContainer.alpha = 1
        self.candidateDrawerContainer.transform = .identity
        self.keyPlaneContainer.alpha = 0
        if !reduceMotion {
          self.keyPlaneContainer.transform = CGAffineTransform(scaleX: 0.94, y: 0.94)
        }
      }
      animator.addCompletion { [weak self] _ in
        guard let self, self.candidateDrawerGeneration == generation, self.isCandidateDrawerVisible else { return }
        self.keyPlaneContainer.isHidden = true
        self.keyPlaneContainer.transform = .identity
      }
      candidateDrawerAnimator = animator
      animator.startAnimation()
    } else {
      candidateDrawerContainer.isUserInteractionEnabled = false
      guard animated, !candidateDrawerContainer.isHidden else {
        candidateDrawerContainer.isHidden = true
        candidateDrawerContainer.alpha = 0
        candidateDrawerContainer.transform = .identity
        updateUnderlyingLayerVisibility()
        return
      }
      if !isClipboardVisible {
        keyPlaneContainer.isHidden = false
        keyPlaneContainer.isUserInteractionEnabled = true
        if keyPlaneContainer.alpha < 0.05 {
          keyPlaneContainer.alpha = 0
          keyPlaneContainer.transform = reduceMotion ? .identity : CGAffineTransform(scaleX: 0.94, y: 0.94)
        }
      }
      let animator = UIViewPropertyAnimator(
        duration: reduceMotion ? 0.15 : 0.34,
        timingParameters: makePanelCloseTiming()
      )
      animator.addAnimations {
        self.candidateDrawerContainer.alpha = 0
        if !reduceMotion {
          self.candidateDrawerContainer.transform = CGAffineTransform(translationX: 0, y: -12).scaledBy(x: 0.96, y: 0.92)
        }
        if !self.isClipboardVisible {
          self.keyPlaneContainer.alpha = 1
          self.keyPlaneContainer.transform = .identity
        }
      }
      animator.addCompletion { [weak self] _ in
        guard let self, self.candidateDrawerGeneration == generation, !self.isCandidateDrawerVisible else { return }
        self.candidateDrawerContainer.isHidden = true
        self.candidateDrawerContainer.transform = .identity
        self.updateUnderlyingLayerVisibility()
      }
      candidateDrawerAnimator = animator
      animator.startAnimation()
    }
  }

  private func unmountCandidateDrawerHost() {
    guard let host = candidateDrawerHost else { return }
    host.willMove(toParent: nil)
    host.view.removeFromSuperview()
    host.removeFromParent()
    candidateDrawerHost = nil
  }

  private func openClipboardPanel() {
    guard isKeyboardPresented, canShowClipboardButton else { return }
    keyboardView?.cancelActiveInteractions()
    inputEngine.clearComposition()
    clipboardModel.reset()
    hasLoadedClipboardHistory = false

    clipboardGeneration &+= 1
    let generation = clipboardGeneration
    clipboardAnimator?.stopAnimation(true)
    clipboardAnimator = nil

    if clipboardHost == nil {
      let host = UIHostingController(rootView: KeyboardClipboardPanel(model: clipboardModel, localizer: currentLocalizer))
      host.view.translatesAutoresizingMaskIntoConstraints = false
      host.view.backgroundColor = .clear
      addChild(host)
      clipboardContainer.addSubview(host.view)
      host.view.dictusFill(superview: clipboardContainer)
      clipboardContainer.sendSubviewToBack(clipboardBackdropView)
      host.didMove(toParent: self)
      clipboardHost = host
      clipboardHostLanguage = interfacePreferences.language
    } else if clipboardHostLanguage != interfacePreferences.language {
      clipboardHost?.rootView = KeyboardClipboardPanel(model: clipboardModel, localizer: currentLocalizer)
      clipboardHostLanguage = interfacePreferences.language
    }

    let reduceMotion = UIAccessibility.isReduceMotionEnabled
    isClipboardVisible = true
    if clipboardContainer.isHidden {
      clipboardContainer.alpha = 0
      clipboardContainer.transform = reduceMotion
        ? .identity
        : CGAffineTransform(translationX: -14, y: -14).scaledBy(x: 0.92, y: 0.90)
    }
    clipboardContainer.isHidden = false
    clipboardContainer.isUserInteractionEnabled = true
    topBarContainer.isUserInteractionEnabled = false
    keyPlaneContainer.isUserInteractionEnabled = false

    let animator = UIViewPropertyAnimator(
      duration: reduceMotion ? 0.15 : 0.40,
      timingParameters: makePanelOpenTiming()
    )
    animator.addAnimations {
      self.clipboardContainer.alpha = 1
      self.clipboardContainer.transform = .identity
      self.topBarContainer.alpha = 0
      self.keyPlaneContainer.alpha = 0
      if !reduceMotion {
        self.keyPlaneContainer.transform = CGAffineTransform(scaleX: 0.94, y: 0.94)
      }
    }
    animator.addCompletion { [weak self] _ in
      guard let self, self.clipboardGeneration == generation, self.isClipboardVisible else { return }
      self.topBarContainer.isHidden = true
      self.keyPlaneContainer.isHidden = true
      self.keyPlaneContainer.transform = .identity
    }
    clipboardAnimator = animator
    animator.startAnimation()

    startObservingClipboardChanges()
    // Yield past the opening Core Animation commit so the panel glides immediately, then sync pasteboard + SQLite once.
    refreshClipboardAsync(delayMilliseconds: 24)
  }

  private func closeClipboardPanel(animated: Bool = true) {
    isClipboardVisible = false
    hasLoadedClipboardHistory = false
    clipboardGeneration &+= 1
    clipboardRefreshToken &+= 1
    let generation = clipboardGeneration
    stopObservingClipboardChanges()
    clipboardRefreshTask?.cancel()
    clipboardRefreshTask = nil
    clipboardAnimator?.stopAnimation(true)
    clipboardAnimator = nil
    clipboardContainer.isUserInteractionEnabled = false
    clipboardModel.reset()
    clipboardModel.currentSystemText = nil
    clipboardModel.history = KeyboardClipboardHistory()

    let reduceMotion = UIAccessibility.isReduceMotionEnabled
    guard animated, !clipboardContainer.isHidden else {
      clipboardContainer.isHidden = true
      clipboardContainer.alpha = 0
      clipboardContainer.transform = .identity
      updateUnderlyingLayerVisibility()
      return
    }
    topBarContainer.isHidden = false
    topBarContainer.isUserInteractionEnabled = true
    if topBarContainer.alpha < 0.05 {
      topBarContainer.alpha = 0
    }
    if !isCandidateDrawerVisible {
      keyPlaneContainer.isHidden = false
      keyPlaneContainer.isUserInteractionEnabled = true
      if keyPlaneContainer.alpha < 0.05 {
        keyPlaneContainer.alpha = 0
        keyPlaneContainer.transform = reduceMotion ? .identity : CGAffineTransform(scaleX: 0.94, y: 0.94)
      }
    }

    let animator = UIViewPropertyAnimator(
      duration: reduceMotion ? 0.15 : 0.34,
      timingParameters: makePanelCloseTiming()
    )
    animator.addAnimations {
      self.clipboardContainer.alpha = 0
      if !reduceMotion {
        self.clipboardContainer.transform = CGAffineTransform(translationX: -14, y: -14).scaledBy(x: 0.92, y: 0.90)
      }
      self.topBarContainer.alpha = 1
      if !self.isCandidateDrawerVisible {
        self.keyPlaneContainer.alpha = 1
        self.keyPlaneContainer.transform = .identity
      }
    }
    animator.addCompletion { [weak self] _ in
      guard let self, self.clipboardGeneration == generation, !self.isClipboardVisible else { return }
      self.clipboardContainer.isHidden = true
      self.clipboardContainer.transform = .identity
      self.updateUnderlyingLayerVisibility()
    }
    clipboardAnimator = animator
    animator.startAnimation()
  }

  private func unmountClipboardHost() {
    guard let host = clipboardHost else { return }
    host.willMove(toParent: nil)
    host.view.removeFromSuperview()
    host.removeFromParent()
    clipboardHost = nil
    clipboardHostLanguage = nil
  }

  private func updateUnderlyingLayerVisibility() {
    topBarContainer.isHidden = isClipboardVisible
    topBarContainer.alpha = isClipboardVisible ? 0 : 1
    topBarContainer.isUserInteractionEnabled = !isClipboardVisible
    let hideKeys = isCandidateDrawerVisible || isClipboardVisible
    keyPlaneContainer.isHidden = hideKeys
    keyPlaneContainer.alpha = hideKeys ? 0 : 1
    keyPlaneContainer.transform = .identity
    keyPlaneContainer.isUserInteractionEnabled = !hideKeys
    clipboardBackdropView.isHidden = true
    candidateDrawerBackdropView.isHidden = true
  }

  private func showTranslationArc() {
    guard voiceCoordinator.capabilities.canTranslate else {
      voiceCoordinator.setMode(.translation)
      return
    }
    let targets = voiceCoordinator.capabilities.translationTargets
    guard !targets.isEmpty else { return }
    translationArcGeneration &+= 1
    translationArcAnimator?.stopAnimation(true)
    translationArcAnimator = nil

    isTranslationArcVisible = true
    translationArcView.appLanguage = interfacePreferences.language
    translationArcView.backgroundColor = currentTheme.colors.surfaceBackground.withAlphaComponent(0.96)
    translationArcView.configure(
      targets: targets,
      activeLanguage: voiceCoordinator.selectedTranslationTarget,
      startGesture: false
    )
    let reduceMotion = UIAccessibility.isReduceMotionEnabled
    if translationArcView.isHidden {
      translationArcView.alpha = 0
      translationArcView.transform = reduceMotion ? .identity : CGAffineTransform(translationX: 0, y: -8).scaledBy(x: 0.96, y: 0.92)
    }
    translationArcView.isHidden = false
    translationArcView.isUserInteractionEnabled = true
    view.bringSubviewToFront(translationArcView)

    let animator = UIViewPropertyAnimator(
      duration: reduceMotion ? 0.14 : 0.24,
      timingParameters: makePanelOpenTiming()
    )
    animator.addAnimations {
      self.translationArcView.alpha = 1
      self.translationArcView.transform = .identity
    }
    translationArcAnimator = animator
    animator.startAnimation()
  }

  private func hideTranslationArc() {
    isTranslationArcVisible = false
    translationArcGeneration &+= 1
    let generation = translationArcGeneration
    translationArcAnimator?.stopAnimation(true)
    translationArcAnimator = nil
    translationArcView.interrupt()
    translationArcView.isUserInteractionEnabled = false

    let reduceMotion = UIAccessibility.isReduceMotionEnabled
    guard !translationArcView.isHidden else {
      translationArcView.alpha = 0
      translationArcView.transform = .identity
      return
    }
    let animator = UIViewPropertyAnimator(
      duration: reduceMotion ? 0.10 : 0.14,
      timingParameters: makePanelCloseTiming()
    )
    animator.addAnimations {
      self.translationArcView.alpha = 0
      if !reduceMotion {
        self.translationArcView.transform = CGAffineTransform(translationX: 0, y: -6).scaledBy(x: 0.97, y: 0.95)
      }
    }
    animator.addCompletion { [weak self] _ in
      guard let self, self.translationArcGeneration == generation, !self.isTranslationArcVisible else { return }
      self.translationArcView.isHidden = true
      self.translationArcView.transform = .identity
    }
    translationArcAnimator = animator
    animator.startAnimation()
  }

  // MARK: - Layout, Theme & Shared Data Helpers

  private var currentLocalizer: InterfaceLocalizer {
    InterfaceLocalizer(language: interfacePreferences.language)
  }

  private var canShowClipboardButton: Bool {
    hasFullAccess && textDocumentProxy.isSecureTextEntry != true
  }

  private func buildKeyboardLayout() -> KeyboardLayoutDefinition {
    let needsGlobe = needsInputModeSwitchKey
    return OpenLessKeyboardLayouts.build(
      language: inputEngine.language,
      needsGlobe: needsGlobe,
      voiceButtonPlacement: voiceCoordinator.preferences.voiceButtonPlacement,
      localizer: currentLocalizer
    )
  }

  private func refreshKeyboardDefinition() {
    keyboardView?.localizer = currentLocalizer
    keyboardView?.updateDefinition(buildKeyboardLayout())
  }

  private func refreshThemeAndLayout() {
    let resolvedStyle: UIUserInterfaceStyle
    let resolvedTraits: UITraitCollection
    switch interfacePreferences.appearance {
    case .light:
      resolvedStyle = .light
      resolvedTraits = UITraitCollection(traitsFrom: [traitCollection, UITraitCollection(userInterfaceStyle: .light)])
    case .dark:
      resolvedStyle = .dark
      resolvedTraits = UITraitCollection(traitsFrom: [traitCollection, UITraitCollection(userInterfaceStyle: .dark)])
    case .system:
      resolvedStyle = .unspecified
      resolvedTraits = traitCollection
    }
    KeyboardThemeColors.setAccentColor(interfacePreferences.accentColor)
    currentTheme = DictusTheme.current(for: resolvedTraits)
    chromeModel.localizer = currentLocalizer
    chromeModel.accentColor = interfacePreferences.accentColor
    keyboardView?.localizer = currentLocalizer
    keyboardView?.updateTheme(currentTheme)
    refreshKeyboardDefinition()
    candidateDrawerContainer.overrideUserInterfaceStyle = resolvedStyle
    candidateDrawerBackdropView.overrideUserInterfaceStyle = resolvedStyle
    clipboardContainer.overrideUserInterfaceStyle = resolvedStyle
    clipboardBackdropView.overrideUserInterfaceStyle = resolvedStyle
    translationArcView.backgroundColor = isTranslationArcVisible
      ? currentTheme.colors.surfaceBackground.withAlphaComponent(0.96)
      : .clear
    spaceVoiceOverlay.backgroundColor = .clear
  }

  private func updateKeyboardHeight() {
    guard let input = view as? KeyboardAudioInputView else { return }
    applyGeometry(input.planeGeometry)
  }

  private func applyGeometry(_ geometry: KeyPlaneGeometry) {
    guard keyboardView != nil else { return }
    keyboardView.updateGeometry(geometry)
    if chromeModel.division != geometry.division { chromeModel.division = geometry.division }
    let totalHeight = geometry.totalKeyboardHeight(scale: voiceCoordinator.preferences.heightScale)
    if let existing = heightConstraint {
      if existing.constant != totalHeight {
        existing.constant = totalHeight
      }
    } else {
      let constraint = view.heightAnchor.constraint(equalToConstant: totalHeight)
      constraint.priority = UILayoutPriority(999)
      constraint.isActive = true
      heightConstraint = constraint
    }
  }

  private func loadInterfaceAndSharedPreferences() {
    guard hasFullAccess, let mailbox = try? SharedContainer.sharedMailbox() else {
      interfacePreferences = InterfacePreferences()
      return
    }
    interfacePreferences = mailbox.interfacePreferences(hasFullAccess: true)
    if let prefs = try? mailbox.preferences() {
      inputEngine.preferences = prefs
      chromeModel.voiceButtonPlacement = prefs.voiceButtonPlacement
      keyboardView?.spaceHoldUsesRecording = prefs.longPressSpaceRecords
        || prefs.voiceButtonPlacement == .spaceLongPress
    }
  }

  private func reportKeyboardFullAccessStatus() {
    _ = KeyboardFullAccessReporter.reportFromExtension(hasFullAccess: hasFullAccess)
  }

  private func requestSystemSupplementaryLexicon() {
    OLRequestSupplementaryLexicon(self) { [weak self] pairs in
      self?.inputEngine.updateSupplementaryLexicon(pairs: pairs)
    }
  }

  private func startObservingVocabularyUpdates() {
    stopObservingVocabularyUpdates()
    guard hasFullAccess, SharedContainer.location != nil else { return }
    vocabularyToken = SharedContainer.observe(.vocabularyChanged) { [weak self] in
      self?.scheduleVocabularyRefresh()
    }
    scheduleVocabularyRefresh()
  }

  private func stopObservingVocabularyUpdates() {
    vocabularyToken?.cancel()
    vocabularyToken = nil
    vocabularyRefreshTask?.cancel()
    vocabularyRefreshTask = nil
  }

  private func scheduleVocabularyRefresh() {
    guard vocabularyToken != nil else { return }
    vocabularyRefreshTask?.cancel()
    // OLRimeSession is main-thread confined. Coalesce notifications and avoid
    // deploying during keyboard presentation or a burst of keystrokes.
    vocabularyRefreshTask = Task { @MainActor [weak self] in
      do {
        try await Task.sleep(for: .milliseconds(300))
        guard let self, self.hasFullAccess else { return }
        self.vocabularyRefreshTask = nil
        let snapshot = try SharedContainer.sharedMailbox().vocabularySnapshot()
        self.inputEngine.applyVocabularySnapshot(snapshot)
      } catch {
        // A transient read failure is not a vocabulary revocation.
        return
      }
    }
  }

  private func startObservingClipboardChanges() {
    guard clipboardObserverTokens.isEmpty else { return }
    let center = NotificationCenter.default
    let pasteboard = UIPasteboard.general
    let changedToken = center.addObserver(
      forName: UIPasteboard.changedNotification,
      object: pasteboard,
      queue: .main
    ) { [weak self] _ in
      MainActor.assumeIsolated {
        self?.handleSystemPasteboardChanged()
      }
    }
    let removedToken = center.addObserver(
      forName: UIPasteboard.removedNotification,
      object: pasteboard,
      queue: .main
    ) { [weak self] _ in
      MainActor.assumeIsolated {
        self?.handleSystemPasteboardRemoved()
      }
    }
    clipboardObserverTokens = [changedToken, removedToken]
  }

  private func stopObservingClipboardChanges() {
    guard !clipboardObserverTokens.isEmpty else { return }
    for token in clipboardObserverTokens {
      NotificationCenter.default.removeObserver(token)
    }
    clipboardObserverTokens.removeAll()
  }

  private func handleSystemPasteboardChanged() {
    guard isKeyboardPresented, isClipboardVisible, canShowClipboardButton else { return }
    syncClipboardIfPasteboardChanged()
  }

  private func handleSystemPasteboardRemoved() {
    guard isKeyboardPresented, isClipboardVisible, hasFullAccess else { return }
    lastObservedPasteboardChangeCount = UIPasteboard.general.changeCount
    lastSyncedSystemPasteboardText = nil
    pendingAuthorizedPasteboardItems = nil
    clipboardModel.currentSystemText = nil
  }

  private func syncClipboardIfPasteboardChanged() {
    guard isKeyboardPresented, isClipboardVisible, canShowClipboardButton else { return }
    let currentCount = UIPasteboard.general.changeCount
    guard pendingAuthorizedPasteboardItems != nil
      || lastObservedPasteboardChangeCount != currentCount
      || !hasLoadedClipboardHistory
    else { return }
    refreshClipboardAsync(delayMilliseconds: 0)
  }

  private nonisolated static func normalizeClipboardTexts(_ rawItems: [String]) -> [String] {
    var result: [String] = []
    var seen = Set<String>()
    for item in rawItems {
      let trimmed = item.trimmingCharacters(in: .whitespacesAndNewlines)
      if !trimmed.isEmpty, seen.insert(trimmed).inserted {
        result.append(trimmed)
      }
    }
    return result
  }

  private func readSystemPasteboardItems() -> [String] {
    let pasteboard = UIPasteboard.general
    let hasStrings = pasteboard.hasStrings
    let hasURLs = pasteboard.hasURLs
    guard hasStrings || hasURLs else { return [] }

    var items: [String] = []
    if hasStrings {
      // Read once; nil while hasStrings is true means permission was denied or pasteboard cleared.
      guard let strings = pasteboard.strings else { return [] }
      items.append(contentsOf: strings)
    }
    if hasURLs, let urls = pasteboard.urls {
      for url in urls {
        let abs = url.absoluteString
        if !abs.isEmpty {
          items.append(abs)
        }
      }
    }
    return Self.normalizeClipboardTexts(items)
  }

  private func runClipboardStorage<T: Sendable>(
    _ work: @escaping @Sendable () -> T
  ) async -> T {
    let queue = clipboardQueue
    return await withCheckedContinuation { continuation in
      queue.async {
        continuation.resume(returning: work())
      }
    }
  }

  private func refreshClipboardAsync(delayMilliseconds: Int) {
    guard isKeyboardPresented, isClipboardVisible, canShowClipboardButton else { return }
    let generation = clipboardGeneration
    clipboardRefreshToken &+= 1
    let token = clipboardRefreshToken
    clipboardRefreshTask?.cancel()
    clipboardRefreshTask = Task { @MainActor [weak self] in
      if delayMilliseconds > 0 {
        do {
          try await Task.sleep(for: .milliseconds(delayMilliseconds))
        } catch {
          return
        }
      }
      guard !Task.isCancelled,
            let self,
            self.isKeyboardPresented,
            self.isClipboardVisible,
            self.canShowClipboardButton,
            self.clipboardGeneration == generation,
            self.clipboardRefreshToken == token
      else { return }

      let currentCount = UIPasteboard.general.changeCount
      let textsToImport: [String]
      let currentSystemText: String?

      if let pending = self.pendingAuthorizedPasteboardItems, pending.changeCount == currentCount {
        self.pendingAuthorizedPasteboardItems = nil
        textsToImport = pending.items
        currentSystemText = pending.items.first
        self.lastSyncedSystemPasteboardText = currentSystemText
      } else if self.lastObservedPasteboardChangeCount != currentCount {
        // Record changeCount before reading so the system paste permission alert's
        // resign/become-active cycle never loops back into another read for the same board.
        self.lastObservedPasteboardChangeCount = currentCount
        let extracted = self.readSystemPasteboardItems()
        self.lastSyncedSystemPasteboardText = extracted.first
        if Task.isCancelled
          || !self.isKeyboardPresented
          || !self.isClipboardVisible
          || !self.canShowClipboardButton
          || self.clipboardGeneration != generation
          || self.clipboardRefreshToken != token
        {
          if !extracted.isEmpty, self.isClipboardVisible, self.clipboardGeneration == generation {
            self.pendingAuthorizedPasteboardItems = (currentCount, extracted)
          }
          return
        }
        textsToImport = extracted
        currentSystemText = extracted.first
      } else {
        textsToImport = []
        currentSystemText = self.lastSyncedSystemPasteboardText
      }

      let result = await self.runClipboardStorage {
        Self.loadClipboardHistory(importing: textsToImport)
      }

      guard !Task.isCancelled,
            self.isKeyboardPresented,
            self.isClipboardVisible,
            self.canShowClipboardButton,
            self.clipboardGeneration == generation,
            self.clipboardRefreshToken == token
      else { return }

      self.clipboardRefreshTask = nil
      self.hasLoadedClipboardHistory = true
      self.clipboardModel.currentSystemText = currentSystemText
      self.clipboardModel.history = result.history
      self.clipboardModel.feedback = nil
    }
  }

  private func importAuthorizedClipboardItems(_ items: [String]) {
    guard isKeyboardPresented, isClipboardVisible, canShowClipboardButton else { return }
    let generation = clipboardGeneration
    clipboardRefreshToken &+= 1
    let token = clipboardRefreshToken
    clipboardRefreshTask?.cancel()

    let normalized = Self.normalizeClipboardTexts(items)
    lastObservedPasteboardChangeCount = UIPasteboard.general.changeCount
    pendingAuthorizedPasteboardItems = nil

    clipboardRefreshTask = Task { @MainActor [weak self] in
      guard let self else { return }
      let result = await self.runClipboardStorage {
        Self.loadClipboardHistory(importing: normalized)
      }
      guard !Task.isCancelled,
            self.isKeyboardPresented,
            self.isClipboardVisible,
            self.canShowClipboardButton,
            self.clipboardGeneration == generation,
            self.clipboardRefreshToken == token
      else { return }

      self.clipboardRefreshTask = nil
      self.hasLoadedClipboardHistory = true
      self.clipboardModel.history = result.history
      if result.importedCount > 0 {
        self.lastSyncedSystemPasteboardText = normalized.first
        self.clipboardModel.currentSystemText = normalized.first
        self.clipboardModel.feedback = nil
      } else {
        self.clipboardModel.feedback = "当前剪贴板无有效文本"
      }
    }
  }

  private nonisolated static func loadClipboardHistory(
    importing texts: [String]
  ) -> (history: KeyboardClipboardHistory, importedCount: Int) {
    guard let mailbox = try? SharedContainer.openKeyboardClipboard() else {
      return (KeyboardClipboardHistory(), 0)
    }
    defer { mailbox.close(checkpoint: false) }
    if !texts.isEmpty {
      var savedCount = 0
      if let updated = try? mailbox.updateClipboardHistory({ history in
        for text in texts.reversed() where history.save(text) {
          savedCount += 1
        }
      }) {
        return (updated, savedCount)
      }
    }
    return ((try? mailbox.clipboardHistory()) ?? KeyboardClipboardHistory(), 0)
  }

  private nonisolated static func drainClipboardQueue(_ queue: DispatchQueue) {
    queue.sync {}
  }

  private nonisolated static func syncClipboardMutation(
    on queue: DispatchQueue,
    _ mutation: (inout KeyboardClipboardHistory) -> Void
  ) -> KeyboardClipboardHistory? {
    queue.sync {
      guard let mailbox = try? SharedContainer.openKeyboardClipboard() else { return nil }
      defer { mailbox.close(checkpoint: false) }
      return try? mailbox.updateClipboardHistory(mutation)
    }
  }

  private func suspendClipboardRefresh() {
    stopObservingClipboardChanges()
    clipboardRefreshToken &+= 1
    clipboardRefreshTask?.cancel()
    clipboardRefreshTask = nil
    // All refreshes are submitted from the main actor. Drain any work already
    // submitted so its dedicated WAL handle is closed before suspension.
    Self.drainClipboardQueue(clipboardQueue)
  }

  private func mutateClipboardHistory(_ mutation: @Sendable (inout KeyboardClipboardHistory) -> Void) {
    guard isKeyboardPresented, isClipboardVisible, hasFullAccess else { return }
    clipboardRefreshToken &+= 1
    clipboardRefreshTask?.cancel()
    clipboardRefreshTask = nil
    if let updated = Self.syncClipboardMutation(on: clipboardQueue, mutation) {
      hasLoadedClipboardHistory = true
      clipboardModel.history = updated
    }
  }
}

// MARK: - GiellaKeyboardViewDelegate

extension KeyboardViewController: GiellaKeyboardViewDelegate {
  func didSwipeKey(_ key: KeyDefinition) {
    if case let .input(_, alternate) = key.type, let alternate {
      inputEngine.handleKey(KeyDefinition(type: .input(key: alternate)), proxy: textDocumentProxy)
    }
  }

  func didTriggerKey(_ key: KeyDefinition) {
    if case .voiceMic = key.type {
      KeyboardClickSounds.playVoiceBoundaryFeedback(hapticStrength: voiceCoordinator.preferences.hapticStrength)
      voiceCoordinator.toggleVoice()
      return
    }
    voiceCoordinator.dismissRecovery()
    inputEngine.handleKey(key, proxy: textDocumentProxy)
  }

  func didTriggerDoubleTap(forKey key: KeyDefinition) {
    inputEngine.handleDoubleTap(for: key)
  }

  func didTriggerHoldKey(_ key: KeyDefinition) {
    if case .languageSwitch = key.type {
      showTranslationArc()
    }
  }

  func didTriggerRepeat(_ key: KeyDefinition, wordMode: Bool) -> DictusKeyRepeatOutcome {
    guard key.type == .backspace else { return .unavailable }
    return inputEngine.handleBackspace(wordMode: wordMode, isRepeating: true, proxy: textDocumentProxy)
  }

  func didMoveCursor(_ movement: Int) {
    guard movement != 0 else { return }
    textDocumentProxy.adjustTextPosition(byCharacterOffset: movement)
  }

  func trackpadTextContext() -> (before: String, after: String) {
    (
      textDocumentProxy.documentContextBeforeInput ?? "",
      textDocumentProxy.documentContextAfterInput ?? ""
    )
  }

  func didTriggerKeyFeedback(for key: KeyDefinition) {
    if vocabularyRefreshTask != nil { scheduleVocabularyRefresh() }
    let prefs = voiceCoordinator.preferences
    KeyboardClickSounds.playKeyFeedback(
      clickEnabled: prefs.keyClickSound,
      hapticStrength: prefs.hapticStrength,
      isModifier: key.type.isSpecialKeyStyle
    )
  }

  func didBeginVoiceMicHold() {
    KeyboardClickSounds.playVoiceBoundaryFeedback(hapticStrength: voiceCoordinator.preferences.hapticStrength)
    holdVoiceViaSpacebar = keyboardView.lastVoiceHoldWasSpacebar && keyboardView.spaceHoldUsesRecording
    chromeModel.isSpaceOverlayActive = holdVoiceViaSpacebar
    if holdVoiceViaSpacebar {
      spaceVoiceOverlay.begin(language: interfacePreferences.language)
      view.bringSubviewToFront(spaceVoiceOverlay)
    }
    Task { await voiceCoordinator.startVoice() }
  }

  func didMoveVoiceMicHold(offsetY: CGFloat) {
    guard holdVoiceViaSpacebar else { return }
    if spaceVoiceOverlay.updateDrag(offsetY: offsetY) {
      KeyboardClickSounds.playSelectionFeedback(hapticStrength: voiceCoordinator.preferences.hapticStrength)
    }
  }

  func didEndVoiceMicHold(cancelled: Bool) {
    KeyboardClickSounds.playVoiceBoundaryFeedback(hapticStrength: voiceCoordinator.preferences.hapticStrength)
    if holdVoiceViaSpacebar {
      spaceVoiceOverlay.dismiss(animated: true, handoffToToolbar: !cancelled)
      holdVoiceViaSpacebar = false
      chromeModel.isSpaceOverlayActive = false
    }
    Task {
      if cancelled {
        await voiceCoordinator.cancelVoice()
      } else {
        await voiceCoordinator.finishVoice()
      }
    }
  }

  func didTriggerKeyboardButton(sender: UIView, forEvent event: UIEvent?) {
    if UIAccessibility.isVoiceOverRunning {
      guard let event,
            let touches = event.touches(for: sender) ?? event.allTouches,
            !touches.isEmpty
      else {
        advanceToNextInputMode()
        return
      }
      if touches.contains(where: { $0.phase == .ended }) {
        advanceToNextInputMode()
      }
      return
    }
    guard let event else {
      advanceToNextInputMode()
      return
    }
    if let touches = event.touches(for: sender) ?? event.allTouches, !touches.isEmpty {
      handleInputModeList(from: sender, with: event)
    } else {
      advanceToNextInputMode()
    }
  }
}

// MARK: - KeyboardVoiceContextProviding & KeyboardVoiceURLOpening

extension KeyboardViewController: KeyboardVoiceContextProviding, KeyboardVoiceURLOpening {
  func currentInputTarget() -> InputTarget {
    currentInputTarget(includeHostBundle: false)
  }

  func currentInputTarget(includeHostBundle: Bool) -> InputTarget {
    let docID = DocumentIdentity.read(from: textDocumentProxy)?.uuidString ?? ""
    let hostBundle: String?
    if includeHostBundle {
      if !hasResolvedHostBundleID {
        cachedHostBundleID = HostAppResolver.resolveCurrentHostBundleID(for: self)
        hasResolvedHostBundleID = true
      }
      hostBundle = cachedHostBundleID
    } else {
      hostBundle = cachedHostBundleID
    }
    let selection = textDocumentProxy.selectedText.flatMap { text in
      text.isEmpty ? nil : InputTarget.contextHash(text)
    }
    return InputTarget(
      documentIdentifier: docID,
      beforeHash: InputTarget.contextHash(textDocumentProxy.documentContextBeforeInput),
      afterHash: InputTarget.followingContextHash(textDocumentProxy.documentContextAfterInput),
      selectionHash: selection,
      hostBundleHint: hostBundle
    )
  }

  func currentBeforeContext() -> String? {
    textDocumentProxy.documentContextBeforeInput
  }

  func currentAfterContext() -> String? {
    textDocumentProxy.documentContextAfterInput
  }

  func currentSelectedText() -> String? {
    textDocumentProxy.selectedText
  }

  func insertVoiceText(_ text: String) {
    textDocumentProxy.insertText(text)
    inputEngine.markExternalTextInserted(proxy: textDocumentProxy)
  }

  func deleteCharactersBackward(_ count: Int) {
    for _ in 0..<max(0, count) {
      textDocumentProxy.deleteBackward()
    }
  }

  func openVoiceURL(_ url: URL) async -> Bool {
    await withCheckedContinuation { continuation in
      urlBridge.open(url, from: self) { accepted in
        continuation.resume(returning: accepted)
      }
    }
  }
}
