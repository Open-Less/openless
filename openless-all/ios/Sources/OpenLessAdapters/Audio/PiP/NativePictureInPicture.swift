import AVFoundation
import AVKit
import CoreGraphics
import CoreMedia
import CoreVideo
import Foundation
import OpenLessShared
import UIKit

/// Public-API-only Picture-in-Picture keep-alive controller built on `AVSampleBufferDisplayLayer`
/// and `AVPictureInPictureController`.
///
/// Strict engineering invariants:
/// - Zero private KVC or private AVKit selectors (100% public API).
/// - Zero idle frame timer: draws exactly 1 compact adaptive status frame ONLY on state transitions.
/// - Cleanly recovers across `mediaServicesWereReset` and `protectedDataDidBecomeAvailable`.
@MainActor
final class NativePictureInPicture: NSObject {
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
  private var currentPhase: VoicePhase = .ready
  private var startDebounceTask: Task<Void, Never>?
  private var playbackTimebase: CMTimebase?

  override init() {
    super.init()
    hostView.backgroundColor = .clear
    hostView.isOpaque = false
    hostView.alpha = 0.001
    hostView.clipsToBounds = true
    hostView.layer.backgroundColor = UIColor.clear.cgColor
    hostView.sampleBufferLayer.backgroundColor = UIColor.clear.cgColor
    hostView.autoresizingMask = [.flexibleLeftMargin, .flexibleTopMargin]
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

  // MARK: - Public Lifecycle API

  /// Arms PiP keep-alive, attaches the sample buffer layer to the key window, and enqueues 1 status frame.
  func activate(defaultHidden: Bool = true) {
    self.defaultHidden = defaultHidden
    isArmed = true
    lastError = nil
    attachHostViewIfNeeded()
    buildControllerIfNeeded()
    enqueueStatusFrame(for: currentPhase, forceFlush: false)
    onStateChanged?()
  }

  /// Explicitly requests PiP start when transitioning out to a host app.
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

  /// Updates the minimal status dot ONLY when `phase` or `defaultHidden` actually changes.
  func updateVisualState(_ phase: VoicePhase, defaultHidden: Bool? = nil) {
    let resolvedHidden = defaultHidden ?? self.defaultHidden
    let visibilityChanged = self.defaultHidden != resolvedHidden
    let phaseChanged = self.currentPhase != phase
    currentPhase = phase
    self.defaultHidden = resolvedHidden
    guard isArmed, (phaseChanged || visibilityChanged) else { return }
    if visibilityChanged {
      attachHostViewIfNeeded()
    }
    enqueueStatusFrame(for: phase, forceFlush: visibilityChanged)
  }

  func deactivate() {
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

  func handleScenePhaseChanged(isForeground: Bool) {
    guard isArmed else { return }
    if isForeground {
      startDebounceTask?.cancel()
      startDebounceTask = nil
      attachHostViewIfNeeded()
      buildControllerIfNeeded()
      enqueueStatusFrame(for: currentPhase, forceFlush: false)
    } else if !isActive {
      enqueueStatusFrame(for: currentPhase, forceFlush: false)
      scheduleDebouncedStart()
    }
    onStateChanged?()
  }

  // MARK: - Internal Setup & Single-Frame Rendering

  private func observeSystemLifecycle() {
    let center = NotificationCenter.default
    notificationTokens.append(
      center.addObserver(
        forName: UIApplication.protectedDataDidBecomeAvailableNotification,
        object: nil,
        queue: .main
      ) { [weak self] _ in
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
    let frameSize = CGSize(width: 2, height: 2)
    hostView.frame = CGRect(
      origin: CGPoint(
        x: max(0, window.bounds.width - frameSize.width),
        y: max(0, window.bounds.height - frameSize.height)
      ),
      size: frameSize
    )
    hostView.alpha = 0.001
    hostView.clipsToBounds = true
    hostView.layer.backgroundColor = UIColor.clear.cgColor
    hostView.sampleBufferLayer.backgroundColor = UIColor.clear.cgColor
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
    guard CMTimebaseCreateWithSourceClock(
      allocator: kCFAllocatorDefault,
      sourceClock: clock,
      timebaseOut: &timebase
    ) == noErr, let timebase else {
      return
    }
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
    let size = defaultHidden ? CGSize(width: 48, height: 48) : CGSize(width: 140, height: 56)
    let interfaceStyle = hostView.window?.traitCollection.userInterfaceStyle
      ?? activeKeyWindow()?.traitCollection.userInterfaceStyle
      ?? UITraitCollection.current.userInterfaceStyle
    let isDark = interfaceStyle == .dark
    guard let buffer = makeStatusSampleBuffer(
      size: size,
      phase: phase,
      minimal: defaultHidden,
      isDark: isDark
    ) else {
      return
    }
    layer.enqueue(buffer)
    pipController?.invalidatePlaybackState()
  }

  private func makeStatusSampleBuffer(
    size: CGSize,
    phase: VoicePhase,
    minimal: Bool,
    isDark: Bool
  ) -> CMSampleBuffer? {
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
    ) == kCVReturnSuccess, let pixelBuffer else {
      return nil
    }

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
    else {
      return nil
    }

    context.setAllowsAntialiasing(true)
    context.setShouldAntialias(true)

    // Clean appearance-adaptive pill surface (soft frosted sky-white in Light, subtle graphite in Dark)
    if isDark {
      context.setFillColor(red: 28.0 / 255.0, green: 28.0 / 255.0, blue: 30.0 / 255.0, alpha: 1.0)
    } else {
      context.setFillColor(red: 242.0 / 255.0, green: 245.0 / 255.0, blue: 250.0 / 255.0, alpha: 1.0)
    }
    context.fill(CGRect(x: 0, y: 0, width: width, height: height))

    let dotColor: (CGFloat, CGFloat, CGFloat)
    switch phase {
    case .recording, .error:
      dotColor = (0.94, 0.27, 0.27)
    case .starting, .processing, .awaitingInsertion:
      dotColor = (0.24, 0.49, 1.0)
    case .inactive, .ready, .done, .cancelled:
      dotColor = (0.13, 0.77, 0.37)
    }

    let haloDiameter: CGFloat = minimal ? 20 : 24
    let haloRect = CGRect(
      x: (CGFloat(width) - haloDiameter) / 2,
      y: (CGFloat(height) - haloDiameter) / 2,
      width: haloDiameter,
      height: haloDiameter
    )
    context.setFillColor(
      red: dotColor.0,
      green: dotColor.1,
      blue: dotColor.2,
      alpha: isDark ? 0.24 : 0.16
    )
    context.fillEllipse(in: haloRect)

    let dotDiameter: CGFloat = minimal ? 10 : 14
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
    ) == noErr, let formatDesc else {
      return nil
    }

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
    ) == noErr, let sampleBuffer else {
      return nil
    }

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

extension NativePictureInPicture: AVPictureInPictureControllerDelegate {
  nonisolated func pictureInPictureControllerDidStartPictureInPicture(
    _ pictureInPictureController: AVPictureInPictureController
  ) {
    Task { @MainActor [weak self] in
      guard let self else { return }
      lastError = nil
      startDebounceTask?.cancel()
      startDebounceTask = nil
      onStateChanged?()
    }
  }

  nonisolated func pictureInPictureController(
    _ pictureInPictureController: AVPictureInPictureController,
    failedToStartPictureInPictureWithError error: Error
  ) {
    let message = error.localizedDescription
    Task { @MainActor [weak self] in
      self?.lastError = message
      self?.onStateChanged?()
    }
  }

  nonisolated func pictureInPictureControllerDidStopPictureInPicture(
    _ pictureInPictureController: AVPictureInPictureController
  ) {
    Task { @MainActor [weak self] in self?.onStateChanged?() }
  }
}

extension NativePictureInPicture: AVPictureInPictureSampleBufferPlaybackDelegate {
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
