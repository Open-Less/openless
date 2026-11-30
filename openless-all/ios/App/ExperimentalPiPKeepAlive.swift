// Adapted from Yoroin/GlobalRefresh-PiP (ViewController.swift VideoCall PiP lifecycle).
import AVKit
import Combine
import SwiftUI
import UIKit

final class PiPSourceView: UIView {
  var onAttach: (() -> Void)?

  override func didMoveToWindow() {
    super.didMoveToWindow()
    if window != nil { onAttach?() }
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    if window != nil && !bounds.isEmpty { onAttach?() }
  }
}

struct PiPInlineSource: UIViewRepresentable {
  let keepAlive: ExperimentalPiPKeepAlive
  func makeUIView(context: Context) -> PiPSourceView { keepAlive.sourceView }
  func updateUIView(_ uiView: PiPSourceView, context: Context) {}
}

/// Transparent 300x0.1 VideoCall Picture-in-Picture keep-alive rewritten from
/// Yoroin/GlobalRefresh-PiP: native construction, bounded readiness polling for
/// `sourceView.window != nil && isPictureInPicturePossible`, and post-start
/// coexistence/controls-hiding installed only after `didStart`.
@MainActor final class ExperimentalPiPKeepAlive: NSObject, ObservableObject {
  @Published private(set) var shouldMountSource: Bool = false
  let sourceView = PiPSourceView()

  private var controller: AVPictureInPictureController?
  private var videoCallController: AVPictureInPictureVideoCallViewController?
  private var pulseView: UIView?
  private var pulseToggle = false
  private let coexistence = PiPCoexistenceAdapter()
  private let usePrivateHooks: Bool
  private var observations: [NSKeyValueObservation] = []
  private var notifications: [NSObjectProtocol] = []
  private var startRetryTask: Task<Void, Never>?
  private var startTimeout: Task<Void, Never>?
  private var lastError: String?
  private var enabled = false
  private var explicitStop = false
  private var manualStartRequested = false
  private var starting = false
  private var inlineStartPending = false
  private var protectedDataUnavailable = false
  private var lockRecovery = PiPLockRecovery()
  private var audioPrepared = false
  private var inForeground = UIApplication.shared.applicationState == .active
  private var didEnterBackgroundWhileArmed = false
  private var contentTimer: Timer?
  private var generation = UUID()

  var onChange: (() -> Void)?
  var onPrepareStart: (() throws -> Void)?
  var onSettled: (() -> Void)?
  var onStopped: (() -> Void)?

  var isImplemented: Bool { true }
  var isSupported: Bool { AVPictureInPictureController.isPictureInPictureSupported() }
  var isPossible: Bool { controller?.isPictureInPicturePossible == true }
  var isActive: Bool { controller?.isPictureInPictureActive == true }
  var canAutoStartFromInline: Bool { controller?.canStartPictureInPictureAutomaticallyFromInline == true }
  private(set) var hiddenControlsApplied = false
  private(set) var coexistenceApplied = false
  private(set) var needsReestablish = false
  var isRecovering: Bool { enabled && (startTimeout != nil || inlineStartPending || startRetryTask != nil) }
  var isReady: Bool {
    enabled && isSupported && isActive && controller?.isPictureInPictureSuspended == false
      && !protectedDataUnavailable && UIApplication.shared.isProtectedDataAvailable
  }

  var explanation: String {
    if !enabled { return "已关闭" }
    if isReady { return "已就绪" }
    return needsReestablish || protectedDataUnavailable || lastError != nil ? "等待恢复" : "准备中…"
  }

  var diagnosticReport: String {
    "route=videoCall supported=\(isSupported) active=\(isActive) ready=\(isReady) "
      + "possible=\(isPossible) autoInline=\(canAutoStartFromInline) attached=\(sourceView.window != nil) "
      + "enabled=\(enabled) suspended=\(controller?.isPictureInPictureSuspended == true) "
      + "starting=\(starting) recovering=\(isRecovering) needsReestablish=\(needsReestablish) "
      + "hiddenControls=\(hiddenControlsApplied) coexistence=\(coexistenceApplied) \(coexistence.diagnosticReport) "
      + "protected=\(protectedDataUnavailable) error=\(lastError ?? "none") "
      + "appState=\(UIApplication.shared.applicationState.rawValue) mount=\(shouldMountSource)"
  }

  override convenience init() { self.init(usePrivateHooks: true) }

  init(usePrivateHooks: Bool) {
    self.usePrivateHooks = usePrivateHooks
    super.init()
    sourceView.backgroundColor = .clear
    sourceView.isOpaque = false
    sourceView.isUserInteractionEnabled = false
    sourceView.accessibilityElementsHidden = true
    sourceView.onAttach = { [weak self] in
      guard let self, self.enabled else { return }
      let created = self.controller == nil
      self.makeControllerIfNeeded()
      if self.manualStartRequested && !self.starting && !self.isActive {
        self.requestPiPStartWhenReady(attempt: 0)
      }
      if created { self.onChange?() }
    }
    for name in [UIApplication.protectedDataWillBecomeUnavailableNotification,
                 UIApplication.protectedDataDidBecomeAvailableNotification] {
      notifications.append(NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) {
        [weak self] notification in
        let locked = notification.name == UIApplication.protectedDataWillBecomeUnavailableNotification
        Task { @MainActor [weak self] in self?.protectedDataChanged(locked: locked) }
      })
    }
    notifications.append(NotificationCenter.default.addObserver(
      forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main) { [weak self] _ in
      Task { @MainActor [weak self] in self?.didEnterBackground() }
    })
  }

  func arm() {
    guard !enabled else { updateMountState(); return }
    enabled = true
    explicitStop = false
    lockRecovery.reset()
    lastError = nil
    protectedDataUnavailable = !UIApplication.shared.isProtectedDataAvailable
    makeControllerIfNeeded()
    updateMountState()
    onChange?()
  }

  func startIfPossible() { prepareStart(manually: true) }

  /// Silent handoff leaves the transition to AVKit when returning to the source app.
  func prepareAutomaticStart() { prepareStart(manually: false) }

  private func prepareStart(manually: Bool) {
    guard enabled, !isActive, startTimeout == nil, !protectedDataUnavailable,
      UIApplication.shared.isProtectedDataAvailable, makeControllerIfNeeded() else { return }
    lastError = nil
    manualStartRequested = manually
    inlineStartPending = !manually
    updateMountState()
    do {
      try onPrepareStart?()
      audioPrepared = true
    } catch {
      manualStartRequested = false
      inlineStartPending = false
      needsReestablish = true
      lastError = error.localizedDescription
      updateMountState()
      onChange?()
      return
    }
    scheduleStartTimeout(seconds: (manually || !inForeground) ? 6 : 12)
    if manually {
      requestPiPStartWhenReady(attempt: 0)
    }
    onChange?()
  }

  /// Releases pending inline PiP audio lease if foreground return does not happen.
  func cancelPendingPreparation(reason: String) {
    guard inlineStartPending && !isActive else { return }
    lastError = reason
    needsReestablish = true
    clearStartup()
    settleAudio()
    updateContentRefresh()
    updateMountState()
    onChange?()
  }

  /// Bounded readiness polling matching GlobalRefresh-PiP's `requestPiPStartWhenReady`:
  /// waits for `sourceView.window != nil && !sourceView.bounds.isEmpty && isPictureInPicturePossible`.
  private func requestPiPStartWhenReady(attempt: Int) {
    startRetryTask?.cancel()
    startRetryTask = nil
    guard enabled, manualStartRequested, !starting, !isActive, !protectedDataUnavailable else { return }
    let token = generation
    let delayMs: Int = attempt == 0 ? 0 : (attempt < 4 ? 50 : 150)
    startRetryTask = Task { [weak self] in
      if delayMs > 0 {
        do { try await Task.sleep(for: .milliseconds(delayMs)) } catch { return }
      }
      guard let self, self.generation == token else { return }
      self.startRetryTask = nil
      guard self.enabled, self.manualStartRequested, !self.starting, !self.isActive,
        !self.protectedDataUnavailable, let controller = self.controller else { return }

      let sourceReady = self.sourceView.window != nil && !self.sourceView.bounds.isEmpty
      if sourceReady && controller.isPictureInPicturePossible {
        self.manualStartRequested = false
        self.starting = true
        controller.startPictureInPicture()
        self.onChange?()
        return
      }
      if attempt < 12 {
        self.requestPiPStartWhenReady(attempt: attempt + 1)
      }
    }
  }

  private func scheduleStartTimeout(seconds: Int = 6) {
    startTimeout?.cancel()
    startTimeout = nil
    let token = generation
    startTimeout = Task { [weak self] in
      do { try await Task.sleep(for: .seconds(seconds)) } catch { return }
      guard let self, self.generation == token else { return }
      if self.isActive { self.started() }
      else {
        self.lastError = "picture_in_picture_start_timeout"
        self.needsReestablish = true
        self.disposeController(stop: true)
        self.onChange?()
        self.onStopped?()
      }
    }
  }

  func foregroundChanged(_ foreground: Bool) {
    let entered = foreground && !inForeground
    inForeground = foreground
    if !foreground && UIApplication.shared.applicationState == .background {
      didEnterBackgroundWhileArmed = enabled || isActive
    }
    guard enabled else {
      didEnterBackgroundWhileArmed = false
      updateContentRefresh()
      updateMountState()
      return
    }
    if foreground {
      protectedDataUnavailable = !UIApplication.shared.isProtectedDataAvailable
      didEnterBackgroundWhileArmed = false
      updateContentRefresh()
      if isActive {
        installPostStartEnhancements()
      } else if entered && !inlineStartPending {
        startIfPossible()
      }
    } else {
      if inlineStartPending && !isActive {
        scheduleStartTimeout(seconds: 5)
      }
      if isReady && UIApplication.shared.applicationState == .background {
        refreshTransparentLayer()
      }
      updateContentRefresh()
    }
    updateMountState()
    onChange?()
  }

  private func didEnterBackground() {
    inForeground = false
    if enabled || isActive {
      didEnterBackgroundWhileArmed = true
    }
    if enabled {
      if inlineStartPending && !isActive {
        scheduleStartTimeout(seconds: 5)
      }
      if isReady { refreshTransparentLayer() }
    }
    updateContentRefresh()
    updateMountState()
  }

  func stop() {
    explicitStop = true
    enabled = false
    didEnterBackgroundWhileArmed = false
    needsReestablish = false
    lockRecovery.reset()
    disposeController(stop: true)
    lastError = nil
    onChange?()
  }

  func collectDiagnostics() -> String { diagnosticReport }

  @discardableResult private func makeControllerIfNeeded() -> Bool {
    if controller != nil { return true }
    guard enabled, isSupported else { lastError = "picture_in_picture_unsupported"; return false }
    let videoCall = AVPictureInPictureVideoCallViewController()
    videoCall.preferredContentSize = CGSize(width: 300, height: 0.1)
    videoCall.view.backgroundColor = .clear
    videoCall.view.isOpaque = false
    videoCall.view.layer.backgroundColor = UIColor.clear.cgColor
    videoCall.view.layer.isOpaque = false
    videoCall.view.clipsToBounds = true
    let pulse = UIView(frame: CGRect(x: 0, y: 0, width: 1, height: 1))
    pulse.backgroundColor = UIColor(white: 1, alpha: 0.001)
    pulse.isOpaque = false
    pulse.isUserInteractionEnabled = false
    pulse.accessibilityElementsHidden = true
    videoCall.view.addSubview(pulse)

    let source = AVPictureInPictureController.ContentSource(
      activeVideoCallSourceView: sourceView,
      contentViewController: videoCall
    )
    let candidate: AVPictureInPictureController
    if usePrivateHooks {
      let built = PiPHiddenControls.makeNativeController(source: source)
      candidate = built.controller
      hiddenControlsApplied = built.hiddenControlsApplied
      _ = PiPCoexistenceAdapter.setControlsStyleIfSupported(2, on: candidate)
    } else {
      candidate = AVPictureInPictureController(contentSource: source)
      hiddenControlsApplied = false
    }
    coexistenceApplied = false
    candidate.delegate = self
    candidate.requiresLinearPlayback = true
    candidate.canStartPictureInPictureAutomaticallyFromInline = true
    videoCallController = videoCall
    pulseView = pulse
    controller = candidate
    observations = [
      candidate.observe(\.isPictureInPicturePossible, options: [.new]) { [weak self] candidate, _ in
        let identity = ObjectIdentifier(candidate)
        Task { @MainActor [weak self] in
          guard let self, self.matchesController(identity) else { return }
          if self.manualStartRequested && !self.starting && !self.isActive {
            self.requestPiPStartWhenReady(attempt: 0)
          }
          self.onChange?()
        }
      },
      candidate.observe(\.isPictureInPictureActive, options: [.new]) { [weak self] candidate, _ in
        let identity = ObjectIdentifier(candidate)
        Task { @MainActor [weak self] in self?.playbackChanged(identity) }
      },
      candidate.observe(\.isPictureInPictureSuspended, options: [.new]) { [weak self] candidate, _ in
        let identity = ObjectIdentifier(candidate)
        Task { @MainActor [weak self] in self?.playbackChanged(identity) }
      },
    ]
    return true
  }

  private func matchesController(_ identity: ObjectIdentifier) -> Bool {
    controller.map { ObjectIdentifier($0) == identity } == true
  }

  private func playbackChanged(_ identity: ObjectIdentifier) {
    guard matchesController(identity) else { return }
    if isReady { installPostStartEnhancements() }
    updateContentRefresh()
    updateMountState()
    onChange?()
  }

  private func installPostStartEnhancements() {
    guard usePrivateHooks, let controller, controller.isPictureInPictureActive else { return }
    let token = generation
    let controllerID = ObjectIdentifier(controller)
    let hidden = coexistence.maintainControlsHidden(controller: controller, resubmitAfterTransition: false)
    if hidden { hiddenControlsApplied = true }
    coexistenceApplied = true
    coexistence.schedulePostStartCoexistence(
      controller: controller,
      isStillActive: { [weak self] in
        guard Thread.isMainThread else { return false }
        return MainActor.assumeIsolated { self?.generation == token && self?.isReady == true }
      },
      onApplied: { [weak self] in
        Task { @MainActor [weak self] in
          guard let self, self.generation == token, let current = self.controller,
            ObjectIdentifier(current) == controllerID else { return }
          _ = self.coexistence.maintainControlsHidden(controller: current, resubmitAfterTransition: true)
          self.onChange?()
        }
      }
    )
  }

  private func protectedDataChanged(locked: Bool) {
    protectedDataUnavailable = locked
    updateContentRefresh()
    if locked {
      lockRecovery.didLock(generation: generation, active: isActive, recovering: isRecovering)
      if isRecovering && !isActive {
        needsReestablish = true
        disposeController(stop: true)
      }
    } else {
      let recover = lockRecovery.consumeOnUnlock(generation: generation, active: isActive)
      if enabled {
        if isActive { installPostStartEnhancements() }
        else if recover || inForeground { startIfPossible() }
      }
    }
    updateMountState()
    onChange?()
  }

  private func updateMountState() {
    let next = enabled
    if shouldMountSource != next {
      shouldMountSource = next
    }
  }

  private func updateContentRefresh() {
    let shouldRefresh = isReady && !inForeground
      && (didEnterBackgroundWhileArmed || UIApplication.shared.applicationState == .background)
    guard shouldRefresh else {
      contentTimer?.invalidate()
      contentTimer = nil
      return
    }
    guard contentTimer == nil else { return }
    let timer = Timer(timeInterval: 1, repeats: true) { [weak self] _ in
      Task { @MainActor [weak self] in
        guard let self, self.isReady, !self.inForeground,
          self.didEnterBackgroundWhileArmed || UIApplication.shared.applicationState == .background else {
          self?.contentTimer?.invalidate()
          self?.contentTimer = nil
          return
        }
        self.refreshTransparentLayer()
      }
    }
    contentTimer = timer
    RunLoop.main.add(timer, forMode: .common)
  }

  private func refreshTransparentLayer() {
    pulseToggle.toggle()
    pulseView?.alpha = pulseToggle ? 0.01 : 0.02
    videoCallController?.view.layer.setNeedsDisplay()
  }

  private func settleAudio() {
    guard audioPrepared else { return }
    audioPrepared = false
    onSettled?()
  }

  private func clearStartup() {
    startRetryTask?.cancel(); startRetryTask = nil
    startTimeout?.cancel(); startTimeout = nil
    starting = false
    manualStartRequested = false
    inlineStartPending = false
  }

  private func disposeController(stop: Bool) {
    generation = UUID()
    clearStartup()
    contentTimer?.invalidate(); contentTimer = nil
    observations.removeAll()
    let old = controller
    controller = nil
    videoCallController = nil
    pulseView = nil
    old?.delegate = nil
    old?.canStartPictureInPictureAutomaticallyFromInline = false
    if stop { old?.stopPictureInPicture() }
    coexistence.restore()
    coexistenceApplied = false
    hiddenControlsApplied = false
    settleAudio()
    updateMountState()
  }

  private func started() {
    clearStartup()
    needsReestablish = false
    lastError = nil
    installPostStartEnhancements()
    updateContentRefresh()
    updateMountState()
    settleAudio()
    NSLog("OPENLESS_PIP_STARTED %@", diagnosticReport)
    onChange?()
  }

  private func stopped(_ identity: ObjectIdentifier, error: String? = nil) {
    guard matchesController(identity) else { return }
    if enabled && !explicitStop {
      needsReestablish = true
      if !UIApplication.shared.isProtectedDataAvailable {
        lockRecovery.didLock(generation: generation, active: error == nil, recovering: isRecovering)
      }
      lockRecovery.didStop(generation: generation)
    }
    lastError = error ?? "picture_in_picture_stopped"
    disposeController(stop: false)
    NSLog("OPENLESS_PIP_STOPPED %@", diagnosticReport)
    onChange?()
    onStopped?()
  }
}

extension ExperimentalPiPKeepAlive: AVPictureInPictureControllerDelegate {
  nonisolated func pictureInPictureControllerDidStartPictureInPicture(_ controller: AVPictureInPictureController) {
    let identity = ObjectIdentifier(controller)
    Task { @MainActor [weak self] in
      guard let self, self.matchesController(identity) else { return }
      self.started()
    }
  }

  nonisolated func pictureInPictureController(_ controller: AVPictureInPictureController, failedToStartPictureInPictureWithError error: Error) {
    let identity = ObjectIdentifier(controller)
    let message = error.localizedDescription
    Task { @MainActor [weak self] in
      self?.stopped(identity, error: message)
    }
  }

  nonisolated func pictureInPictureControllerDidStopPictureInPicture(_ controller: AVPictureInPictureController) {
    let identity = ObjectIdentifier(controller)
    Task { @MainActor [weak self] in
      self?.stopped(identity)
    }
  }
}
