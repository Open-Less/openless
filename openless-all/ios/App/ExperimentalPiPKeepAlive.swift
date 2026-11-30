import AVKit
import AVFoundation
import Combine
import SwiftUI
import UIKit

final class PiPSourceView: UIView {
  override class var layerClass: AnyClass { AVSampleBufferDisplayLayer.self }
  var sampleBufferLayer: AVSampleBufferDisplayLayer { layer as! AVSampleBufferDisplayLayer }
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

/// Maintains a live, video-only sample-buffer source. Any audio ownership stays
/// with NoJumpAudioSession, and private AVKit enhancements are optional.
@MainActor final class ExperimentalPiPKeepAlive: NSObject, ObservableObject {
  @Published private(set) var shouldMountSource: Bool = false
  let sourceView = PiPSourceView()
  private var controller: AVPictureInPictureController?
  private let coexistence = PiPCoexistenceAdapter()
  private let usePrivateHooks: Bool
  private var observations: [NSKeyValueObservation] = []
  private var notifications: [NSObjectProtocol] = []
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
  private var foregroundStopRecoveryUsed = false
  private var contentTimer: Timer?
  private var frame: CMSampleBuffer?
  private var generation = UUID()
  var onChange: (() -> Void)?
  var onPrepareStart: (() throws -> Void)?
  var onSettled: (() -> Void)?

  var isImplemented: Bool { true }
  var isSupported: Bool { AVPictureInPictureController.isPictureInPictureSupported() }
  var isPossible: Bool { controller?.isPictureInPicturePossible == true }
  var isActive: Bool { controller?.isPictureInPictureActive == true }
  var canAutoStartFromInline: Bool { controller?.canStartPictureInPictureAutomaticallyFromInline == true }
  private(set) var hiddenControlsApplied = false
  private(set) var coexistenceApplied = false
  private(set) var needsReestablish = false
  var isRecovering: Bool { enabled && (startTimeout != nil || inlineStartPending) }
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
    "route=sampleBuffer supported=\(isSupported) active=\(isActive) ready=\(isReady) "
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
    sourceView.sampleBufferLayer.videoGravity = .resizeAspect
    sourceView.onAttach = { [weak self] in
      guard let self, self.enabled else { return }
      let created = self.controller == nil
      self.makeControllerIfNeeded()
      if created || self.manualStartRequested || self.inlineStartPending {
        self.enqueueFrame()
      }
      let wasStarting = self.starting
      self.attemptManualStart()
      if created || self.starting != wasStarting { self.onChange?() }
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

  /// Silent handoff leaves the actual start to AVKit when the app leaves inline.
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
    // Always bound the audio preparation lease from acquisition: tighter 5s
    // timeout once backgrounded/manual, 12s ceiling while awaiting foreground return.
    scheduleStartTimeout(seconds: (manually || !inForeground) ? 5 : 12)
    enqueueFrame()
    attemptManualStart()
    onChange?()
  }

  /// Releases any pending inline PiP audio preparation lease when foreground
  /// return does not happen (e.g. OLHostApplicationReturn failed/cancelled).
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

  private func scheduleStartTimeout(seconds: Int = 5) {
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
      if entered { foregroundStopRecoveryUsed = false }
      didEnterBackgroundWhileArmed = false
      // Stop the 1 Hz keep-alive timer whenever foregrounded (0 Hz thermal),
      // while preserving explicit `enabled` arming intent and inline source
      // readiness so subsequent departures keep Mode 2 viable without re-toggling.
      updateContentRefresh()
      if isActive { scheduleCoexistenceTransition() }
      else if entered && !inlineStartPending { startIfPossible() }
    } else {
      if inlineStartPending && !isActive {
        scheduleStartTimeout(seconds: 5)
      }
      if isReady && UIApplication.shared.applicationState == .background {
        enqueueFrame()
      } else if !isActive && controller != nil && !protectedDataUnavailable {
        enqueueFrame()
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
      if isReady { enqueueFrame() }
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
    let source = AVPictureInPictureController.ContentSource(
      sampleBufferDisplayLayer: sourceView.sampleBufferLayer, playbackDelegate: self)
    let enhanced = usePrivateHooks ? PiPHiddenControls.makeController(source: source) : nil
    let candidate = enhanced ?? AVPictureInPictureController(contentSource: source)
    hiddenControlsApplied = enhanced != nil
    coexistenceApplied = usePrivateHooks && coexistence.prepare(controller: candidate)
    candidate.delegate = self
    candidate.requiresLinearPlayback = true
    candidate.canStartPictureInPictureAutomaticallyFromInline = true
    controller = candidate
    observations = [
      candidate.observe(\.isPictureInPicturePossible, options: [.new]) { [weak self] candidate, _ in
        let identity = ObjectIdentifier(candidate)
        Task { @MainActor [weak self] in
          guard let self, self.matchesController(identity) else { return }
          self.attemptManualStart()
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
    enqueueFrame()
    return true
  }

  private func matchesController(_ identity: ObjectIdentifier) -> Bool {
    controller.map { ObjectIdentifier($0) == identity } == true
  }

  private func attemptManualStart() {
    guard enabled, manualStartRequested, !starting, !isActive, !protectedDataUnavailable,
      sourceView.window != nil, !sourceView.bounds.isEmpty, isPossible, let controller else { return }
    manualStartRequested = false
    starting = true
    controller.startPictureInPicture()
  }

  private func playbackChanged(_ identity: ObjectIdentifier) {
    guard matchesController(identity) else { return }
    if isReady { scheduleCoexistenceTransition() }
    updateContentRefresh()
    updateMountState()
    onChange?()
  }

  private func scheduleCoexistenceTransition() {
    guard coexistenceApplied else { return }
    let token = generation
    coexistence.scheduleTransition { [weak self] in
      guard Thread.isMainThread else { return false }
      return MainActor.assumeIsolated { self?.generation == token && self?.isReady == true }
    }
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
        if isActive { scheduleCoexistenceTransition() }
        else if recover || inForeground { startIfPossible() }
      }
    }
    updateMountState()
    onChange?()
  }

  private func updateMountState() {
    // Keep the inline sample-buffer view unmounted while Mode 2 is unarmed.
    // Once explicitly armed (`enabled`), retain inline mounting so AVKit can
    // start PiP automatically on every foreground->background departure.
    let next = enabled && (isActive || starting || manualStartRequested || inlineStartPending || controller != nil || !inForeground)
    if shouldMountSource != next {
      shouldMountSource = next
    }
  }

  private func updateContentRefresh() {
    // Only push periodic keep-alive sample buffers while PiP is actively
    // sustaining background execution. Foreground browsing keeps 0 Hz timers.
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
        self.enqueueFrame()
      }
    }
    contentTimer = timer
    RunLoop.main.add(timer, forMode: .common)
  }

  private func enqueueFrame() {
    let layer = sourceView.sampleBufferLayer
    if frame == nil { frame = Self.makeFrame() }
    guard let frame else { return }
    if #available(iOS 17.0, *) {
      let renderer = layer.sampleBufferRenderer
      if renderer.status == .failed { renderer.flush() }
      if renderer.isReadyForMoreMediaData { renderer.enqueue(frame) }
    } else {
      if layer.status == .failed { layer.flush() }
      if layer.isReadyForMoreMediaData { layer.enqueue(frame) }
    }
  }

  private static func makeFrame() -> CMSampleBuffer? {
    var pixelBuffer: CVPixelBuffer?
    let settings: [String: Any] = [kCVPixelBufferIOSurfacePropertiesKey as String: [String: Any]()]
    let attributes = settings as CFDictionary
    guard CVPixelBufferCreate(kCFAllocatorDefault, 16, 16, kCVPixelFormatType_32BGRA, attributes, &pixelBuffer) == kCVReturnSuccess,
      let pixelBuffer, CVPixelBufferLockBaseAddress(pixelBuffer, []) == kCVReturnSuccess else { return nil }
    if let address = CVPixelBufferGetBaseAddress(pixelBuffer) {
      memset(address, 0, CVPixelBufferGetDataSize(pixelBuffer))
    }
    CVPixelBufferUnlockBaseAddress(pixelBuffer, [])
    var format: CMVideoFormatDescription?
    guard CMVideoFormatDescriptionCreateForImageBuffer(allocator: kCFAllocatorDefault, imageBuffer: pixelBuffer,
      formatDescriptionOut: &format) == noErr, let format else { return nil }
    var timing = CMSampleTimingInfo(duration: .invalid,
      presentationTimeStamp: .zero, decodeTimeStamp: .invalid)
    var sample: CMSampleBuffer?
    guard CMSampleBufferCreateReadyWithImageBuffer(allocator: kCFAllocatorDefault, imageBuffer: pixelBuffer,
      formatDescription: format, sampleTiming: &timing, sampleBufferOut: &sample) == noErr,
      let sample, let attachments = CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: true),
      CFArrayGetCount(attachments) > 0,
      let first = CFArrayGetValueAtIndex(attachments, 0) else { return nil }
    let dictionary = unsafeBitCast(first, to: CFMutableDictionary.self)
    CFDictionarySetValue(dictionary,
      Unmanaged.passUnretained(kCMSampleAttachmentKey_DisplayImmediately).toOpaque(),
      Unmanaged.passUnretained(kCFBooleanTrue).toOpaque())
    return sample
  }

  private func settleAudio() {
    guard audioPrepared else { return }
    audioPrepared = false
    onSettled?()
  }

  private func clearStartup() {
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
    old?.delegate = nil
    old?.canStartPictureInPictureAutomaticallyFromInline = false
    if stop { old?.stopPictureInPicture() }
    coexistence.restore()
    coexistenceApplied = false
    hiddenControlsApplied = false
    let layer = sourceView.sampleBufferLayer
    if #available(iOS 17.0, *) { layer.sampleBufferRenderer.flush() }
    else { layer.flushAndRemoveImage() }
    frame = nil
    settleAudio()
    updateMountState()
  }

  private func started() {
    clearStartup()
    needsReestablish = false
    lastError = nil
    scheduleCoexistenceTransition()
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
    if error == nil, needsReestablish, inForeground, !foregroundStopRecoveryUsed {
      foregroundStopRecoveryUsed = true
      startIfPossible()
    }
  }

  isolated deinit {
    contentTimer?.invalidate()
    notifications.forEach(NotificationCenter.default.removeObserver)
  }
}

extension ExperimentalPiPKeepAlive: AVPictureInPictureControllerDelegate {
  nonisolated func pictureInPictureControllerDidStartPictureInPicture(_ controller: AVPictureInPictureController) {
    let identity = ObjectIdentifier(controller)
    Task { @MainActor [weak self] in
      guard let self, self.matchesController(identity), self.enabled else { return }
      self.started()
    }
  }

  nonisolated func pictureInPictureControllerDidStopPictureInPicture(_ controller: AVPictureInPictureController) {
    let identity = ObjectIdentifier(controller)
    Task { @MainActor [weak self] in self?.stopped(identity) }
  }

  nonisolated func pictureInPictureController(_ controller: AVPictureInPictureController,
    failedToStartPictureInPictureWithError error: Error) {
    let identity = ObjectIdentifier(controller), detail = error.localizedDescription
    Task { @MainActor [weak self] in self?.stopped(identity, error: detail) }
  }

  nonisolated func pictureInPictureController(_ controller: AVPictureInPictureController,
    restoreUserInterfaceForPictureInPictureStopWithCompletionHandler completionHandler: @escaping (Bool) -> Void) {
    completionHandler(false)
  }
}

extension ExperimentalPiPKeepAlive: AVPictureInPictureSampleBufferPlaybackDelegate {
  nonisolated func pictureInPictureController(_ controller: AVPictureInPictureController, setPlaying playing: Bool) {}
  nonisolated func pictureInPictureControllerTimeRangeForPlayback(_ controller: AVPictureInPictureController) -> CMTimeRange {
    CMTimeRange(start: .zero, duration: .positiveInfinity)
  }
  nonisolated func pictureInPictureControllerIsPlaybackPaused(_ controller: AVPictureInPictureController) -> Bool { false }
  nonisolated func pictureInPictureControllerShouldProhibitBackgroundAudioPlayback(_ controller: AVPictureInPictureController) -> Bool { true }
  nonisolated func pictureInPictureController(_ controller: AVPictureInPictureController, didTransitionToRenderSize newRenderSize: CMVideoDimensions) {}
  nonisolated func pictureInPictureController(_ controller: AVPictureInPictureController, skipByInterval skipInterval: CMTime,
    completion: @escaping () -> Void) { completion() }
}
