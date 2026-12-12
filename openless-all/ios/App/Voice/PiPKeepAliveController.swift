// Adapted from Yoroin/GlobalRefresh-PiP (ViewController.swift VideoCall PiP lifecycle).
import AVKit
import Combine
import Foundation
import OpenLessShared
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
  let keepAlive: PiPKeepAliveController

  func makeUIView(context: Context) -> PiPSourceView {
    keepAlive.sourceView
  }

  func updateUIView(_ uiView: PiPSourceView, context: Context) {}
}

/// Transparent 300×0.1 VideoCall Picture-in-Picture keep-alive controller adapted from
/// Yoroin/GlobalRefresh-PiP:
/// - Native `AVPictureInPictureVideoCallViewController` with transparent 300×0.1 content and 1×1 pulse view.
/// - Bounded readiness polling for `sourceView.window != nil && !sourceView.bounds.isEmpty && isPictureInPicturePossible`.
/// - Post-start controls hiding (`_proxyControlsStyle = 5`) and coexistence (`contentType = 6`)
///   installed strictly after `didStartPictureInPicture`.
/// - Lock-screen recovery via `PiPLockRecovery`.
@MainActor
final class PiPKeepAliveController: NSObject, ObservableObject {
  @Published private(set) var shouldMountSource: Bool = false
  let sourceView = PiPSourceView()

  var onStateChanged: (() -> Void)?

  private(set) var isArmed = false
  private(set) var defaultHidden = true
  private(set) var lastError: String?
  private(set) var hiddenControlsApplied = false
  private(set) var coexistenceApplied = false
  private(set) var needsReestablish = false

  var isSupported: Bool {
    #if OPENLESS_APPSTORE
    false
    #else
    AVPictureInPictureController.isPictureInPictureSupported()
    #endif
  }
  var isActive: Bool { pipController?.isPictureInPictureActive == true }
  var isPossible: Bool { pipController?.isPictureInPicturePossible == true }
  var isSuspended: Bool { pipController?.isPictureInPictureSuspended == true }
  var isRecovering: Bool { isArmed && (startTimeoutTask != nil || startRetryTask != nil || recoveryTask != nil) }
  var isReady: Bool {
    isArmed && isSupported && isActive && !isSuspended
      && !protectedDataUnavailable && UIApplication.shared.isProtectedDataAvailable
  }

  var statusTitle: String {
    #if OPENLESS_APPSTORE
    return "此版本不支持画中画保活"
    #else
    guard isSupported else { return "设备不支持画中画" }
    guard isArmed else { return "未开启" }
    if isReady { return "已就绪" }
    if isSuspended || needsReestablish || protectedDataUnavailable || lastError != nil { return "等待恢复" }
    if isPossible && !isRecovering { return "等待退后台激活" }
    return "准备中…"
    #endif
  }

  var diagnosticSummary: String {
    "pip(route=videoCall, supported=\(isSupported), armed=\(isArmed), active=\(isActive), "
      + "ready=\(isReady), possible=\(isPossible), suspended=\(isSuspended), hidden=\(defaultHidden), "
      + "attached=\(sourceView.window != nil), mount=\(shouldMountSource), "
      + "hiddenControls=\(hiddenControlsApplied), coexistence=\(coexistenceApplied), "
      + "\(coexistence.diagnosticReport), error=\(lastError ?? "none"))"
  }

  private var pipController: AVPictureInPictureController?
  private var videoCallController: AVPictureInPictureVideoCallViewController?
  private var pulseView: UIView?
  private var pulseToggle = false
  private let coexistence = PiPCoexistenceAdapter()
  private let usePrivateHooks: Bool
  private var observations: [NSKeyValueObservation] = []
  private nonisolated(unsafe) var notificationTokens: [NSObjectProtocol] = []
  private var startRetryTask: Task<Void, Never>?
  private var startTimeoutTask: Task<Void, Never>?
  private var recoveryTask: Task<Void, Never>?
  private var recoveryAttemptsRemaining = 2
  private var startupBackgroundTask: UIBackgroundTaskIdentifier = .invalid
  private var explicitStop = false
  private var manualStartRequested = false
  private var starting = false
  private var protectedDataUnavailable = false
  private var lockRecovery = PiPLockRecovery()
  private var inForeground = UIApplication.shared.applicationState == .active
  private var didRefreshOnBackground = false
  private var currentPhase: VoicePhase = .idle
  private var generation = UUID()

  override convenience init() {
    #if OPENLESS_APPSTORE
    self.init(usePrivateHooks: false)
    #else
    self.init(usePrivateHooks: true)
    #endif
  }

  init(usePrivateHooks: Bool) {
    self.usePrivateHooks = usePrivateHooks
    super.init()
    sourceView.backgroundColor = .clear
    sourceView.isOpaque = false
    sourceView.isUserInteractionEnabled = false
    sourceView.accessibilityElementsHidden = true
    sourceView.onAttach = { [weak self] in
      guard let self, self.isArmed else { return }
      let created = self.pipController == nil
      self.makeControllerIfNeeded()
      if self.manualStartRequested && !self.starting && !self.isActive {
        self.requestPiPStartWhenReady(attempt: 0)
      }
      if created {
        self.onStateChanged?()
      }
    }
    observeSystemLifecycle()
  }

  deinit {
    for token in notificationTokens {
      NotificationCenter.default.removeObserver(token)
    }
  }

  // MARK: - Public Lifecycle API

  /// Arms transparent VideoCall PiP keep-alive and requests mounting of `PiPInlineSource`.
  func activate(defaultHidden: Bool = true) {
    self.defaultHidden = defaultHidden
    if isArmed {
      updateMountState()
      makeControllerIfNeeded()
      onStateChanged?()
      return
    }
    isArmed = true
    recoveryAttemptsRemaining = 2
    explicitStop = false
    needsReestablish = false
    lockRecovery.reset()
    lastError = nil
    protectedDataUnavailable = !UIApplication.shared.isProtectedDataAvailable
    makeControllerIfNeeded()
    updateMountState()
    onStateChanged?()
  }

  /// Explicitly starts PiP as soon as `sourceView` is mounted in a window and `isPictureInPicturePossible` is true.
  func startIfPossible() {
    guard isArmed, isSupported, !isActive, !protectedDataUnavailable,
      UIApplication.shared.isProtectedDataAvailable else { return }
    guard !starting, !manualStartRequested, recoveryTask == nil else { return }
    guard makeControllerIfNeeded() else { return }

    lastError = nil
    manualStartRequested = true
    beginStartupBackgroundTask()
    updateMountState()
    scheduleStartTimeout(seconds: inForeground ? 12 : 6)
    requestPiPStartWhenReady(attempt: 0)
    onStateChanged?()
  }

  /// Pulses the 1×1 transparent layer only on meaningful phase transitions without altering the 300×0.1 geometry.
  func updateVisualState(_ phase: VoicePhase, defaultHidden: Bool? = nil) {
    if let defaultHidden {
      self.defaultHidden = defaultHidden
    }
    guard currentPhase != phase else { return }
    currentPhase = phase
    guard isArmed, isActive else { return }
    pulseToggle.toggle()
    pulseView?.alpha = pulseToggle ? 0.001 : 0.002
    videoCallController?.view.layer.setNeedsDisplay()
  }

  func deactivate() {
    explicitStop = true
    isArmed = false
    didRefreshOnBackground = false
    needsReestablish = false
    lockRecovery.reset()
    recoveryTask?.cancel()
    recoveryTask = nil
    endStartupBackgroundTask()
    disposeController(stop: true)
    lastError = nil
    updateMountState()
    onStateChanged?()
  }

  func handleMediaServicesReset() {
    guard isArmed else { return }
    disposeController(stop: false)
    needsReestablish = true
    lastError = "media_services_reset"
    if makeControllerIfNeeded(), inForeground {
      startIfPossible()
    }
    updateMountState()
    onStateChanged?()
  }

  func handleScenePhaseChanged(isForeground: Bool) {
    let entered = isForeground && !inForeground
    inForeground = isForeground
    guard isArmed else {
      updateMountState()
      return
    }
    if isForeground {
      if entered { recoveryAttemptsRemaining = 2 }
      protectedDataUnavailable = !UIApplication.shared.isProtectedDataAvailable
      didRefreshOnBackground = false
      makeControllerIfNeeded()
      if isReady {
        installPostStartEnhancements()
      } else if isSuspended {
        scheduleRecovery()
      } else if entered || needsReestablish {
        startIfPossible()
      }
    } else {
      startIfPossible()
      refreshBackgroundContentIfNeeded()
    }
    updateMountState()
    onStateChanged?()
  }

  // MARK: - Internal Setup & VideoCall PiP Lifecycle

  private func observeSystemLifecycle() {
    let center = NotificationCenter.default
    for name in [
      UIApplication.protectedDataWillBecomeUnavailableNotification,
      UIApplication.protectedDataDidBecomeAvailableNotification,
    ] {
      notificationTokens.append(
        center.addObserver(forName: name, object: nil, queue: .main) { [weak self] notification in
          let locked = notification.name == UIApplication.protectedDataWillBecomeUnavailableNotification
          Task { @MainActor [weak self] in
            self?.protectedDataChanged(locked: locked)
          }
        }
      )
    }
    notificationTokens.append(
      center.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main) {
        [weak self] _ in
        Task { @MainActor [weak self] in
          self?.didEnterBackground()
        }
      }
    )
  }

  private func didEnterBackground() {
    handleScenePhaseChanged(isForeground: false)
  }

  @discardableResult
  private func makeControllerIfNeeded() -> Bool {
    if pipController != nil { return true }
    guard isArmed, isSupported else {
      if !isSupported {
        lastError = "picture_in_picture_unsupported"
      }
      return false
    }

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
    pipController = candidate

    observations = [
      candidate.observe(\.isPictureInPicturePossible, options: [.new]) { [weak self] candidate, _ in
        let identity = ObjectIdentifier(candidate)
        Task { @MainActor [weak self] in
          guard let self, self.matchesController(identity) else { return }
          if self.manualStartRequested && !self.starting && !self.isActive {
            self.requestPiPStartWhenReady(attempt: 0)
          }
          self.onStateChanged?()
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

  /// Bounded readiness polling matching GlobalRefresh-PiP's `requestPiPStartWhenReady`:
  /// waits for `sourceView.window != nil && !sourceView.bounds.isEmpty && isPictureInPicturePossible`.
  private func requestPiPStartWhenReady(attempt: Int) {
    startRetryTask?.cancel()
    startRetryTask = nil
    guard isArmed, manualStartRequested, !starting, !isActive, !protectedDataUnavailable else { return }
    let token = generation
    let delayMs: Int = attempt == 0 ? 0 : (attempt < 4 ? 50 : 150)
    startRetryTask = Task { @MainActor [weak self] in
      if delayMs > 0 {
        do { try await Task.sleep(for: .milliseconds(delayMs)) } catch { return }
      }
      guard !Task.isCancelled, let self, self.generation == token else { return }
      self.startRetryTask = nil
      guard self.isArmed, self.manualStartRequested, !self.starting, !self.isActive,
        !self.protectedDataUnavailable, let controller = self.pipController else { return }

      let sourceReady = self.sourceView.window != nil && !self.sourceView.bounds.isEmpty
      if sourceReady && controller.isPictureInPicturePossible {
        self.manualStartRequested = false
        self.starting = true
        controller.startPictureInPicture()
        self.onStateChanged?()
        return
      }
      if attempt < 12 {
        self.requestPiPStartWhenReady(attempt: attempt + 1)
      }
    }
  }

  private func scheduleStartTimeout(seconds: Int = 6) {
    startTimeoutTask?.cancel()
    startTimeoutTask = nil
    let token = generation
    startTimeoutTask = Task { @MainActor [weak self] in
      do { try await Task.sleep(for: .seconds(seconds)) } catch { return }
      guard let self, self.generation == token else { return }
      self.startTimeoutTask = nil
      if self.isActive {
        self.started()
      } else {
        self.lastError = "picture_in_picture_start_timeout"
        self.needsReestablish = true
        if self.starting {
          self.disposeController(stop: true)
          if self.isArmed { _ = self.makeControllerIfNeeded() }
        } else {
          self.clearStartup()
        }
        self.scheduleRecovery()
        self.onStateChanged?()
      }
    }
  }

  private func matchesController(_ identity: ObjectIdentifier) -> Bool {
    pipController.map { ObjectIdentifier($0) == identity } == true
  }

  private func playbackChanged(_ identity: ObjectIdentifier) {
    guard matchesController(identity) else { return }
    if isReady {
      installPostStartEnhancements()
    } else if isSuspended && inForeground {
      scheduleRecovery()
    }
    refreshBackgroundContentIfNeeded()
    updateMountState()
    onStateChanged?()
  }

  private func installPostStartEnhancements() {
    guard usePrivateHooks, let controller = pipController, controller.isPictureInPictureActive else { return }
    let token = generation
    let controllerID = ObjectIdentifier(controller)
    let hidden = coexistence.maintainControlsHidden(controller: controller, resubmitAfterTransition: false)
    if hidden {
      hiddenControlsApplied = true
    }
    coexistenceApplied = true
    coexistence.schedulePostStartCoexistence(
      controller: controller,
      isStillActive: { [weak self] in
        guard Thread.isMainThread else { return false }
        return MainActor.assumeIsolated { self?.generation == token && self?.isReady == true }
      },
      onApplied: { [weak self] in
        Task { @MainActor [weak self] in
          guard let self, self.generation == token, let current = self.pipController,
            ObjectIdentifier(current) == controllerID else { return }
          _ = self.coexistence.maintainControlsHidden(controller: current, resubmitAfterTransition: true)
          self.onStateChanged?()
        }
      }
    )
  }

  private func protectedDataChanged(locked: Bool) {
    protectedDataUnavailable = locked
    if locked {
      didRefreshOnBackground = false
      lockRecovery.didLock(generation: generation, active: isActive, recovering: isRecovering)
      // Lock only blocks new starts. Keep the controller so a live PiP window is not torn down.
      if isRecovering && !isActive {
        needsReestablish = true
        recoveryTask?.cancel()
        recoveryTask = nil
        if starting { disposeController(stop: true) } else { clearStartup() }
        endStartupBackgroundTask()
      }
    } else {
      let recover = lockRecovery.consumeOnUnlock(generation: generation, active: isActive)
      if isArmed {
        if isActive {
          installPostStartEnhancements()
        } else if (recover || inForeground) && UIApplication.shared.applicationState == .active {
          makeControllerIfNeeded()
          startIfPossible()
        }
      }
    }
    updateMountState()
    onStateChanged?()
  }

  private func updateMountState() {
    let next = isArmed
    if shouldMountSource != next {
      shouldMountSource = next
    }
  }

  private func refreshBackgroundContentIfNeeded() {
    guard isReady, !inForeground, !didRefreshOnBackground,
      UIApplication.shared.applicationState == .background else { return }
    didRefreshOnBackground = true
    pulseToggle.toggle()
    pulseView?.alpha = pulseToggle ? 0.01 : 0.02
    videoCallController?.view.layer.setNeedsDisplay()
  }

  private func clearStartup() {
    startRetryTask?.cancel()
    startRetryTask = nil
    startTimeoutTask?.cancel()
    startTimeoutTask = nil
    starting = false
    manualStartRequested = false
  }

  private func disposeController(stop: Bool) {
    generation = UUID()
    clearStartup()
    observations.forEach { $0.invalidate() }
    observations.removeAll()
    let old = pipController
    pipController = nil
    videoCallController = nil
    pulseView = nil
    old?.delegate = nil
    old?.canStartPictureInPictureAutomaticallyFromInline = false
    if stop {
      old?.stopPictureInPicture()
    }
    coexistence.restore()
    coexistenceApplied = false
    hiddenControlsApplied = false
    updateMountState()
  }

  private func started() {
    clearStartup()
    recoveryTask?.cancel()
    recoveryTask = nil
    endStartupBackgroundTask()
    needsReestablish = false
    lastError = nil
    installPostStartEnhancements()
    refreshBackgroundContentIfNeeded()
    updateMountState()
    NSLog("OPENLESS_PIP_STARTED %@", diagnosticSummary)
    onStateChanged?()
  }

  private func scheduleRecovery() {
    guard recoveryTask == nil else { return }
    guard isArmed, !explicitStop, !protectedDataUnavailable,
          recoveryAttemptsRemaining > 0 else {
      endStartupBackgroundTask()
      return
    }
    beginStartupBackgroundTask()
    let delay = recoveryAttemptsRemaining == 2 ? 350 : 900
    recoveryTask = Task { @MainActor [weak self] in
      do { try await Task.sleep(for: .milliseconds(delay)) } catch { return }
      guard let self else { return }
      self.recoveryTask = nil
      guard self.isArmed, !self.isReady, !self.protectedDataUnavailable,
            UIApplication.shared.isProtectedDataAvailable else {
        self.endStartupBackgroundTask()
        return
      }
      self.recoveryAttemptsRemaining -= 1
      if self.isSuspended {
        // Give AVKit a chance to resume an existing window before replacing it.
        self.disposeController(stop: true)
      }
      self.startIfPossible()
      if !self.isRecovering { self.endStartupBackgroundTask() }
    }
  }

  private func beginStartupBackgroundTask() {
    guard startupBackgroundTask == .invalid else { return }
    startupBackgroundTask = UIApplication.shared.beginBackgroundTask(withName: "OpenLessPiPStartup") { [weak self] in
      Task { @MainActor [weak self] in
        guard let self else { return }
        self.endStartupBackgroundTask()
        self.recoveryTask?.cancel()
        self.recoveryTask = nil
        if !self.isActive {
          self.needsReestablish = self.isArmed
          self.disposeController(stop: true)
          self.onStateChanged?()
        }
      }
    }
  }

  private func endStartupBackgroundTask() {
    let id = startupBackgroundTask
    guard id != .invalid else { return }
    startupBackgroundTask = .invalid
    UIApplication.shared.endBackgroundTask(id)
  }

  private func stopped(_ identity: ObjectIdentifier, error: String? = nil) {
    guard matchesController(identity) else { return }
    if isArmed && !explicitStop {
      needsReestablish = true
      if !UIApplication.shared.isProtectedDataAvailable {
        lockRecovery.didLock(generation: generation, active: error == nil, recovering: isRecovering)
      }
      lockRecovery.didStop(generation: generation)
    }
    lastError = error ?? "picture_in_picture_stopped"
    disposeController(stop: false)
    scheduleRecovery()
    NSLog("OPENLESS_PIP_STOPPED %@", diagnosticSummary)
    onStateChanged?()
  }
}

extension PiPKeepAliveController: AVPictureInPictureControllerDelegate {
  nonisolated func pictureInPictureControllerDidStartPictureInPicture(
    _ pictureInPictureController: AVPictureInPictureController
  ) {
    let identity = ObjectIdentifier(pictureInPictureController)
    if Thread.isMainThread {
      MainActor.assumeIsolated {
        guard self.matchesController(identity) else { return }
        self.started()
      }
    } else {
      Task { @MainActor [weak self] in
        guard let self, self.matchesController(identity) else { return }
        self.started()
      }
    }
  }

  nonisolated func pictureInPictureController(
    _ pictureInPictureController: AVPictureInPictureController,
    failedToStartPictureInPictureWithError error: Error
  ) {
    let identity = ObjectIdentifier(pictureInPictureController)
    let message = error.localizedDescription
    Task { @MainActor [weak self] in
      self?.stopped(identity, error: message)
    }
  }

  nonisolated func pictureInPictureControllerDidStopPictureInPicture(
    _ pictureInPictureController: AVPictureInPictureController
  ) {
    let identity = ObjectIdentifier(pictureInPictureController)
    Task { @MainActor [weak self] in
      self?.stopped(identity)
    }
  }
}
