import AVFoundation
import AVKit
import CoreGraphics
import CoreMedia
import CoreVideo
import Foundation
import OpenLessShared
import UIKit

/// Mode A PiP keep-alive controller built cleanly on `AVSampleBufferDisplayLayer` +
/// `AVPictureInPictureController` (zero private swizzling, zero VoIP entitlement).
///
/// Lifecycle goal:
/// - Keeps the OpenLess containing app alive in the background while the microphone is
///   completely released (`.playback` + `.mixWithOthers`).
/// - Automatically starts PiP when returning to the host app (`canStartPictureInPictureAutomaticallyFromInline = true`).
/// - Renders ultra-compact minimal frames ONLY on state transitions (zero idle frame timer).
/// - Requests compact presentation and recovers on media reset / unlock. iOS owns the
///   PiP window; public AVKit has no API to force the user's side-stash gesture.
@MainActor
final class PiPKeepAliveController: NSObject {
  var onStateChanged: (() -> Void)?

  private(set) var isArmed = false
  private(set) var defaultHidden = true
  private(set) var lastError: String?

  var isSupported: Bool { AVPictureInPictureController.isPictureInPictureSupported() }
  var isActive: Bool { pipController?.isPictureInPictureActive == true }
  var isPossible: Bool { pipController?.isPictureInPicturePossible == true }
  var isSuspended: Bool { pipController?.isPictureInPictureSuspended == true }

  var statusTitle: String {
    guard isSupported else { return "设备不支持画中画" }
    guard isArmed else { return "未开启" }
    if isActive && !isSuspended { return "已就绪" }
    if isPossible { return "等待退后台激活" }
    return "准备中…"
  }

  var diagnosticSummary: String {
    "pip(supported=\(isSupported), armed=\(isArmed), active=\(isActive), possible=\(isPossible), "
      + "suspended=\(isSuspended), hidden=\(defaultHidden), attached=\(hostView.window != nil), "
      + "error=\(lastError ?? "none"))"
  }

  private let hostView = PiPHostLayerView()
  private var pipController: AVPictureInPictureController?
  private var observations: [NSKeyValueObservation] = []
  private nonisolated(unsafe) var notificationTokens: [NSObjectProtocol] = []
  private var currentPhase: VoicePhase = .inactive
  private var startDebounceTask: Task<Void, Never>?
  private var playbackTimebase: CMTimebase?

  override init() {
    super.init()
    hostView.backgroundColor = .clear
    hostView.isOpaque = false
    hostView.alpha = 0.01
    hostView.isUserInteractionEnabled = false
    hostView.accessibilityElementsHidden = true
    hostView.sampleBufferLayer.videoGravity = .resizeAspectFill
    configurePlaybackTimebase()

    observeSystemLifecycle()
  }

  deinit {
    for token in notificationTokens {
      NotificationCenter.default.removeObserver(token)
    }
  }

  /// Arms PiP keep-alive and attaches the display layer to the active window so background
  /// transitions start PiP seamlessly.
  func arm(defaultHidden: Bool) {
    self.defaultHidden = defaultHidden
    isArmed = true
    lastError = nil
    attachHostViewIfNeeded()
    buildControllerIfNeeded()
    enqueueStatusFrame(for: currentPhase, forceFlush: false)
    onStateChanged?()
  }

  /// Explicitly starts PiP immediately (when user taps "Activate" or before auto-returning).
  func startIfPossible() {
    guard isArmed, isSupported else { return }
    attachHostViewIfNeeded()
    buildControllerIfNeeded()
    enqueueStatusFrame(for: currentPhase, forceFlush: false)

    guard let pipController, !pipController.isPictureInPictureActive else { return }
    if pipController.isPictureInPicturePossible {
      pipController.startPictureInPicture()
    } else {
      scheduleDebouncedStart()
    }
  }

  func updateDisplay(phase: VoicePhase, defaultHidden: Bool) {
    let visibilityChanged = self.defaultHidden != defaultHidden
    let changed = (currentPhase != phase) || visibilityChanged
    currentPhase = phase
    self.defaultHidden = defaultHidden
    guard isArmed, changed else { return }
    if visibilityChanged {
      attachHostViewIfNeeded()
    }
    enqueueStatusFrame(for: phase, forceFlush: visibilityChanged)
  }

  func stop() {
    isArmed = false
    startDebounceTask?.cancel()
    startDebounceTask = nil
    if let pipController, pipController.isPictureInPictureActive {
      pipController.stopPictureInPicture()
    }
    tearDownController()
    hostView.removeFromSuperview()
    onStateChanged?()
  }

  /// Rebuilds the PiP pipeline cleanly after `AVAudioSession.mediaServicesWereResetNotification`.
  func handleMediaServicesReset() {
    guard isArmed else { return }
    tearDownController()
    hostView.sampleBufferLayer.flushAndRemoveImage()
    configurePlaybackTimebase()
    attachHostViewIfNeeded()
    buildControllerIfNeeded()
    enqueueStatusFrame(for: currentPhase, forceFlush: true)
    onStateChanged?()
  }

  /// Single unified foreground/background transition handler (no duplicate timers).
  func handleScenePhaseChanged(isForeground: Bool) {
    guard isArmed else { return }
    if isForeground {
      startDebounceTask?.cancel()
      startDebounceTask = nil
      attachHostViewIfNeeded()
      buildControllerIfNeeded()
      enqueueStatusFrame(for: currentPhase, forceFlush: false)
    } else if !isActive {
      // Automatic inline start handles the standard case; debounce one fallback attempt if still possible.
      enqueueStatusFrame(for: currentPhase, forceFlush: false)
      scheduleDebouncedStart()
    }
    onStateChanged?()
  }

  // MARK: - Internal Setup & Frame Rendering

  private func observeSystemLifecycle() {
    let center = NotificationCenter.default
    notificationTokens.append(
      center.addObserver(forName: UIApplication.protectedDataDidBecomeAvailableNotification, object: nil, queue: .main) {
        [weak self] _ in
        Task { @MainActor [weak self] in
          guard let self, self.isArmed else { return }
          self.enqueueStatusFrame(for: self.currentPhase, forceFlush: true)
          self.pipController?.invalidatePlaybackState()
          self.onStateChanged?()
        }
      }
    )
  }

  private func attachHostViewIfNeeded() {
    guard let window = activeKeyWindow() else { return }
    let frameSize = defaultHidden ? CGSize(width: 120, height: 28) : CGSize(width: 180, height: 48)
    hostView.frame = CGRect(origin: CGPoint(x: max(0, window.bounds.width - frameSize.width),
      y: window.safeAreaInsets.top), size: frameSize)
    if hostView.superview !== window {
      window.addSubview(hostView)
      window.sendSubviewToBack(hostView)
    }
  }

  private func activeKeyWindow() -> UIWindow? {
    UIApplication.shared.connectedScenes
      .compactMap { $0 as? UIWindowScene }
      .flatMap(\.windows)
      .first(where: \.isKeyWindow)
      ?? UIApplication.shared.connectedScenes
        .compactMap { $0 as? UIWindowScene }
        .flatMap(\.windows)
        .first
  }

  private func buildControllerIfNeeded() {
    guard pipController == nil, isSupported, hostView.window != nil else { return }
    let source = AVPictureInPictureController.ContentSource(
      sampleBufferDisplayLayer: hostView.sampleBufferLayer,
      playbackDelegate: self
    )
    let controller = AVPictureInPictureController(contentSource: source)
    controller.delegate = self
    controller.canStartPictureInPictureAutomaticallyFromInline = true
    controller.requiresLinearPlayback = true

    observations = [
      controller.observe(\.isPictureInPictureActive, options: [.new]) { [weak self] _, _ in
        Task { @MainActor [weak self] in self?.onStateChanged?() }
      },
      controller.observe(\.isPictureInPicturePossible, options: [.new]) { [weak self] _, _ in
        Task { @MainActor [weak self] in self?.onStateChanged?() }
      },
      controller.observe(\.isPictureInPictureSuspended, options: [.new]) { [weak self] _, _ in
        Task { @MainActor [weak self] in self?.onStateChanged?() }
      },
    ]

    pipController = controller
    controller.invalidatePlaybackState()
  }

  private func tearDownController() {
    observations.forEach { $0.invalidate() }
    observations.removeAll()
    pipController?.delegate = nil
    pipController = nil
  }

  private func configurePlaybackTimebase() {
    var timebase: CMTimebase?
    let clock = CMClockGetHostTimeClock()
    guard CMTimebaseCreateWithSourceClock(allocator: kCFAllocatorDefault, sourceClock: clock,
      timebaseOut: &timebase) == noErr, let timebase else { return }
    CMTimebaseSetTime(timebase, time: CMClockGetTime(clock))
    CMTimebaseSetRate(timebase, rate: 1)
    playbackTimebase = timebase
    hostView.sampleBufferLayer.controlTimebase = timebase
  }

  private func scheduleDebouncedStart() {
    startDebounceTask?.cancel()
    startDebounceTask = Task { @MainActor [weak self] in
      for _ in 0..<6 {
        do { try await Task.sleep(for: .milliseconds(120)) } catch { return }
        guard let self, self.isArmed, let controller = self.pipController else { return }
        if controller.isPictureInPictureActive { return }
        if controller.isPictureInPicturePossible {
          controller.startPictureInPicture()
          return
        }
      }
    }
  }

  private func enqueueStatusFrame(for phase: VoicePhase, forceFlush: Bool) {
    let layer = hostView.sampleBufferLayer
    if forceFlush || layer.status == .failed {
      layer.flush()
    }
    let size = defaultHidden ? CGSize(width: 120, height: 28) : CGSize(width: 180, height: 48)
    guard let buffer = makeStatusSampleBuffer(size: size, phase: phase, minimal: defaultHidden) else {
      return
    }
    layer.enqueue(buffer)
    pipController?.invalidatePlaybackState()
  }

  private func makeStatusSampleBuffer(size: CGSize, phase: VoicePhase, minimal: Bool) -> CMSampleBuffer? {
    let width = max(16, Int(size.width))
    let height = max(16, Int(size.height))
    let attrs: [CFString: Any] = [
      kCVPixelBufferCGImageCompatibilityKey: true,
      kCVPixelBufferCGBitmapContextCompatibilityKey: true,
    ]
    var pixelBuffer: CVPixelBuffer?
    guard CVPixelBufferCreate(
      kCFAllocatorDefault,
      width,
      height,
      kCVPixelFormatType_32BGRA,
      attrs as CFDictionary,
      &pixelBuffer
    ) == kCVReturnSuccess, let pixelBuffer else { return nil }

    CVPixelBufferLockBaseAddress(pixelBuffer, [])
    defer { CVPixelBufferUnlockBaseAddress(pixelBuffer, []) }

    guard let base = CVPixelBufferGetBaseAddress(pixelBuffer),
      let context = CGContext(
        data: base,
        width: width,
        height: height,
        bitsPerComponent: 8,
        bytesPerRow: CVPixelBufferGetBytesPerRow(pixelBuffer),
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGBitmapInfo.byteOrder32Little.rawValue | CGImageAlphaInfo.premultipliedFirst.rawValue
      )
    else { return nil }

    // Ultra-subtle dark pill background so tucked/stashed PiP remains completely unobtrusive.
    context.setFillColor(red: 0.08, green: 0.09, blue: 0.11, alpha: 1.0)
    context.fill(CGRect(x: 0, y: 0, width: width, height: height))

    let dotColor: (CGFloat, CGFloat, CGFloat)
    switch phase {
    case .recording: dotColor = (0.96, 0.27, 0.23)
    case .processing, .awaitingInsertion, .starting: dotColor = (0.20, 0.54, 0.98)
    default: dotColor = minimal ? (0.32, 0.35, 0.40) : (0.22, 0.78, 0.44)
    }

    let dotDiameter: CGFloat = minimal ? 8 : 12
    let dotRect = CGRect(
      x: (CGFloat(width) - dotDiameter) / 2,
      y: (CGFloat(height) - dotDiameter) / 2,
      width: dotDiameter,
      height: dotDiameter
    )
    context.setFillColor(red: dotColor.0, green: dotColor.1, blue: dotColor.2, alpha: 1.0)
    context.fillEllipse(in: dotRect)

    var formatDesc: CMVideoFormatDescription?
    guard CMVideoFormatDescriptionCreateForImageBuffer(
      allocator: kCFAllocatorDefault,
      imageBuffer: pixelBuffer,
      formatDescriptionOut: &formatDesc
    ) == noErr, let formatDesc else { return nil }

    var timing = CMSampleTimingInfo(
      duration: .invalid,
      presentationTimeStamp: CMClockGetTime(CMClockGetHostTimeClock()),
      decodeTimeStamp: .invalid
    )
    var sampleBuffer: CMSampleBuffer?
    guard CMSampleBufferCreateForImageBuffer(
      allocator: kCFAllocatorDefault,
      imageBuffer: pixelBuffer,
      dataReady: true,
      makeDataReadyCallback: nil,
      refcon: nil,
      formatDescription: formatDesc,
      sampleTiming: &timing,
      sampleBufferOut: &sampleBuffer
    ) == noErr, let sampleBuffer else { return nil }

    if let attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, createIfNecessary: true) {
      let dict = unsafeBitCast(CFArrayGetValueAtIndex(attachments, 0), to: CFMutableDictionary.self)
      CFDictionarySetValue(
        dict,
        Unmanaged.passUnretained(kCMSampleAttachmentKey_DisplayImmediately).toOpaque(),
        Unmanaged.passUnretained(kCFBooleanTrue).toOpaque()
      )
    }
    return sampleBuffer
  }
}

extension PiPKeepAliveController: AVPictureInPictureControllerDelegate {
  func pictureInPictureControllerDidStartPictureInPicture(_ pictureInPictureController: AVPictureInPictureController) {
    lastError = nil
    startDebounceTask?.cancel()
    startDebounceTask = nil
    onStateChanged?()
  }

  func pictureInPictureController(
    _ pictureInPictureController: AVPictureInPictureController,
    failedToStartPictureInPictureWithError error: Error
  ) {
    lastError = error.localizedDescription
    onStateChanged?()
  }

  func pictureInPictureControllerDidStopPictureInPicture(_ pictureInPictureController: AVPictureInPictureController) {
    onStateChanged?()
  }
}

extension PiPKeepAliveController: AVPictureInPictureSampleBufferPlaybackDelegate {
  nonisolated func pictureInPictureController(
    _ pictureInPictureController: AVPictureInPictureController,
    setPlaying playing: Bool
  ) {
    Task { @MainActor [weak self] in
      self?.pipController?.invalidatePlaybackState()
    }
  }

  nonisolated func pictureInPictureControllerTimeRangeForPlayback(
    _ pictureInPictureController: AVPictureInPictureController
  ) -> CMTimeRange {
    CMTimeRange(start: .zero, duration: .positiveInfinity)
  }

  nonisolated func pictureInPictureControllerIsPlaybackPaused(
    _ pictureInPictureController: AVPictureInPictureController
  ) -> Bool {
    false
  }

  nonisolated func pictureInPictureController(
    _ pictureInPictureController: AVPictureInPictureController,
    didTransitionToRenderSize newRenderSize: CMVideoDimensions
  ) {
    Task { @MainActor [weak self] in
      guard let self, self.isArmed else { return }
      self.enqueueStatusFrame(for: self.currentPhase, forceFlush: false)
    }
  }

  nonisolated func pictureInPictureController(
    _ pictureInPictureController: AVPictureInPictureController,
    skipByInterval skipInterval: CMTime,
    completion completionHandler: @escaping () -> Void
  ) {
    completionHandler()
  }
}

private final class PiPHostLayerView: UIView {
  override class var layerClass: AnyClass { AVSampleBufferDisplayLayer.self }
  var sampleBufferLayer: AVSampleBufferDisplayLayer {
    layer as! AVSampleBufferDisplayLayer
  }
}
