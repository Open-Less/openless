import AVFoundation
import Foundation
import UIKit

/// Manages AVAudioSession ownership for foreground capture, history playback,
/// and Option A PiP background keep-alive with a strictly bounded idle timeout.
@MainActor
final class NoJumpAudioSession {
  enum CaptureAdmission { case foreground, keyboard(UUID) }
  static let shared = NoJumpAudioSession()
  nonisolated static let defaultIdleKeepAliveTimeout: TimeInterval = 180

  private let driver: any KeyboardAudioSessionDriver
  private let permission: () -> Bool
  private let unlocked: () -> Bool
  private let foreground: () -> Bool
  private let idleKeepAliveTimeout: TimeInterval
  private var observers: [NSObjectProtocol] = []
  private var activationGeneration: UUID?
  private var captureToken: UUID?
  private var playbackToken: UUID?
  private var releaseTask: Task<Void, Never>?
  private var releaseRevision = UUID()
  private var idleExpiryTask: Task<Void, Never>?
  private var idleExpiryRevision = UUID()
  private var preparingPiP = false
  private var pipSettlement: Task<Void, Never>?
  private var systemInterrupted = false
  private var interruptionWatchdog: Task<Void, Never>?
  private var protectedDataUnavailable = false
  private var mediaServicesAvailable = true
  private(set) var ownsAudioSession = false
  var isBackgroundCaptureAvailable: () -> Bool = { false }
  /// Keep-alive setting. While on, the warm lease is not time-boxed, because releasing it stops PiP.
  var isKeepAliveEnabled: () -> Bool = { false }
  var onChange: (() -> Void)?
  var onInterruption: (() -> Void)?
  var onIdleExpired: (() -> Void)?

  var hasActivationIntent: Bool { activationGeneration != nil }
  var isHoldingIdleKeepAlive: Bool {
    ownsAudioSession && captureToken == nil && playbackToken == nil && !preparingPiP && idleExpiryTask != nil
  }
  var isReady: Bool {
    hasActivationIntent && permission() && unlocked() && !protectedDataUnavailable
      && !systemInterrupted && mediaServicesAvailable && playbackToken == nil
      && releaseTask == nil
      && (foreground() || (ownsAudioSession && isBackgroundCaptureAvailable()))
  }
  var generation: UUID? { isReady ? activationGeneration : nil }
  var diagnosticReport: String {
    "ready=\(isReady) activation=\(activationGeneration?.uuidString ?? "none") "
      + "pip=\(isBackgroundCaptureAvailable()) idleAudio=\(ownsAudioSession && captureToken == nil && playbackToken == nil) "
      + "idleTimer=\(idleExpiryTask != nil) capturing=\(captureToken != nil) playback=\(playbackToken != nil) "
      + "preparingPiP=\(preparingPiP) interrupted=\(systemInterrupted) "
      + "unlocked=\(unlocked() && !protectedDataUnavailable) mediaServices=\(mediaServicesAvailable) "
      + "foreground=\(foreground()) \(driver.diagnosticReport)"
  }

  private var shouldRetainWarmIdleAudio: Bool {
    hasActivationIntent && isBackgroundCaptureAvailable()
      && permission() && unlocked() && !protectedDataUnavailable
      && !systemInterrupted && mediaServicesAvailable
      && ownsAudioSession
  }

  init(driver: any KeyboardAudioSessionDriver = SystemKeyboardAudioSessionDriver(),
    permission: @escaping () -> Bool = { MicrophoneAccess.isGranted },
    unlocked: @escaping () -> Bool = { UIApplication.shared.isProtectedDataAvailable },
    foreground: @escaping () -> Bool = { UIApplication.shared.applicationState == .active },
    idleKeepAliveTimeout: TimeInterval = NoJumpAudioSession.defaultIdleKeepAliveTimeout,
    observeSystem: Bool = true) {
    self.driver = driver
    self.permission = permission
    self.unlocked = unlocked
    self.foreground = foreground
    self.idleKeepAliveTimeout = idleKeepAliveTimeout
    if observeSystem { observeNotifications() }
  }

  func activate() async throws {
    guard foreground(), permission(), unlocked(), !protectedDataUnavailable,
      !systemInterrupted, mediaServicesAvailable, captureToken == nil, playbackToken == nil else {
      throw VoiceFailure.cancelled
    }
    if activationGeneration == nil { activationGeneration = UUID() }
    if isBackgroundCaptureAvailable() && !ownsAudioSession {
      cancelIdleRelease()
      do {
        try driver.preparePiP()
        ownsAudioSession = true
        scheduleIdleKeepAliveExpiry()
      } catch {
        ownsAudioSession = true
        releaseIdleAudio()
        throw error
      }
    }
    NSLog("OPENLESS_AUDIO_ARM %@", diagnosticReport)
    onChange?()
  }

  func admits(_ generation: UUID?) -> Bool {
    generation != nil && generation == activationGeneration && isReady
  }

  func deactivate() {
    activationGeneration = nil
    pipSettlement?.cancel(); pipSettlement = nil
    cancelIdleKeepAliveExpiry()
    preparingPiP = false
    releaseIdleAudio()
    onChange?()
  }

  func deactivate(generation: UUID) {
    guard activationGeneration == generation else { return }
    deactivate()
  }

  /// Prepares an active `.playAndRecord` session for Option A PiP startup so
  /// background keyboard captures can start without cold-starting `.playAndRecord`.
  func preparePiPStart() throws {
    guard hasActivationIntent, permission(), unlocked(), !protectedDataUnavailable,
      !systemInterrupted, mediaServicesAvailable, playbackToken == nil else { throw VoiceFailure.cancelled }
    pipSettlement?.cancel(); pipSettlement = nil
    cancelIdleKeepAliveExpiry()
    if captureToken != nil { preparingPiP = true; return }
    cancelIdleRelease()
    preparingPiP = false
    do {
      try driver.preparePiP()
      ownsAudioSession = true
      preparingPiP = true
    } catch {
      // setCategory may have succeeded before setActive failed.
      ownsAudioSession = true
      releaseIdleAudio()
      throw error
    }
  }

  func settlePiPStart(pipActive: Bool? = nil, after delay: TimeInterval = 0) {
    pipSettlement?.cancel(); pipSettlement = nil
    if delay > 0 && preparingPiP {
      pipSettlement = Task { [weak self] in
        do { try await Task.sleep(for: .seconds(delay)) } catch { return }
        self?.settlePiPStart(pipActive: pipActive)
      }
      return
    }
    preparingPiP = false
    let keepAliveActive = pipActive ?? isBackgroundCaptureAvailable()
    if hasActivationIntent && keepAliveActive
      && permission() && unlocked() && !protectedDataUnavailable
      && !systemInterrupted && mediaServicesAvailable {
      // Option A: keep the audio session warm for a strictly bounded idle window.
      if captureToken == nil && playbackToken == nil && ownsAudioSession {
        scheduleIdleKeepAliveExpiry()
      }
    } else {
      cancelIdleKeepAliveExpiry()
      releaseIdleAudio()
    }
    onChange?()
  }

  func backgroundCapabilityDidChange() {
    if !preparingPiP && !shouldRetainWarmIdleAudio {
      cancelIdleKeepAliveExpiry()
      releaseIdleAudio()
    }
    onChange?()
  }

  func foregroundChanged() {
    if !preparingPiP && !shouldRetainWarmIdleAudio {
      cancelIdleKeepAliveExpiry()
      releaseIdleAudio()
    }
    onChange?()
  }

  func acquireCapture(admission: CaptureAdmission) throws -> UUID {
    guard captureToken == nil, playbackToken == nil, permission(), unlocked(), !protectedDataUnavailable,
      !systemInterrupted, mediaServicesAvailable else {
      throw VoiceFailure.cancelled
    }
    switch admission {
    case .keyboard(let generation):
      guard admits(generation), isBackgroundCaptureAvailable() else { throw VoiceFailure.cancelled }
    case .foreground:
      guard foreground() else { throw VoiceFailure.cancelled }
    }
    cancelIdleRelease()
    cancelIdleKeepAliveExpiry()
    do {
      try driver.configureCapture()
      ownsAudioSession = true
      let token = UUID(); captureToken = token
      NSLog("OPENLESS_AUDIO_CAPTURE_ACQUIRE %@", diagnosticReport)
      return token
    } catch {
      ownsAudioSession = true
      if preparingPiP {
        do { try driver.preparePiP() }
        catch { preparingPiP = false; releaseIdleAudio() }
      } else {
        releaseIdleAudio()
      }
      throw error
    }
  }

  func releaseCapture(_ token: UUID) {
    guard captureToken == token else { return }
    captureToken = nil
    restoreAudioAfterCapture()
    NSLog("OPENLESS_AUDIO_CAPTURE_RELEASE %@", diagnosticReport)
    onChange?()
  }

  private func restoreAudioAfterCapture() {
    if preparingPiP {
      // Keep PiP's startup lease active while AVKit finishes transitioning.
      do { try driver.preparePiP(); return }
      catch { preparingPiP = false }
    }
    if shouldRetainWarmIdleAudio {
      // Hardware AVAudioEngine is already stopped & reset by AudioCapture.stopHardware().
      // Keep the session warm in background only for the bounded idle timeout window.
      scheduleIdleKeepAliveExpiry()
      return
    }
    cancelIdleKeepAliveExpiry()
    releaseIdleAudio()
  }

  func acquirePlayback() throws -> UUID {
    guard captureToken == nil, playbackToken == nil, !systemInterrupted,
      mediaServicesAvailable else { throw VoiceFailure.cancelled }
    cancelIdleRelease()
    cancelIdleKeepAliveExpiry()
    do {
      try driver.configurePlayback()
      ownsAudioSession = true
      preparingPiP = false
      let token = UUID(); playbackToken = token
      onChange?()
      return token
    } catch {
      ownsAudioSession = true
      releaseIdleAudio()
      throw error
    }
  }

  func releasePlayback(_ token: UUID) {
    guard playbackToken == token else { return }
    playbackToken = nil
    if shouldRetainWarmIdleAudio {
      do {
        try driver.preparePiP()
        scheduleIdleKeepAliveExpiry()
      } catch {
        releaseIdleAudio()
      }
    } else {
      releaseIdleAudio()
    }
    onChange?()
  }

  private func scheduleIdleKeepAliveExpiry() {
    cancelIdleKeepAliveExpiry()
    guard idleKeepAliveTimeout > 0 else {
      deactivate()
      onIdleExpired?()
      return
    }
    let revision = idleExpiryRevision
    let timeout = idleKeepAliveTimeout
    idleExpiryTask = Task { [weak self] in
      do { try await Task.sleep(for: .seconds(timeout)) } catch { return }
      guard let self, self.idleExpiryRevision == revision else { return }
      self.idleExpiryTask = nil
      guard self.captureToken == nil, self.playbackToken == nil, !self.preparingPiP else { return }
      guard !self.isKeepAliveEnabled() else { return }
      NSLog("OPENLESS_AUDIO_IDLE_EXPIRED timeout=%.1fs %@", timeout, self.diagnosticReport)
      self.deactivate()
      self.onIdleExpired?()
    }
  }

  private func cancelIdleKeepAliveExpiry() {
    idleExpiryRevision = UUID()
    idleExpiryTask?.cancel()
    idleExpiryTask = nil
  }

  private func releaseIdleAudio(scheduleRetry: Bool = true) {
    guard captureToken == nil, playbackToken == nil, !preparingPiP, ownsAudioSession else { return }
    do {
      try driver.release()
      ownsAudioSession = false
      cancelIdleRelease()
      NSLog("OPENLESS_AUDIO_IDLE_RELEASED %@", diagnosticReport)
    } catch {
      // Keep the ownership flag so the next release retries; never report a
      // failed release as successful or repeatedly reactivate a receiver route.
      NSLog("OPENLESS_AUDIO_RELEASE_FAILED error=%@ %@", error.localizedDescription, diagnosticReport)
      if scheduleRetry { scheduleIdleRelease() }
    }
  }

  private func cancelIdleRelease() {
    releaseRevision = UUID()
    releaseTask?.cancel(); releaseTask = nil
  }

  private func scheduleIdleRelease() {
    guard releaseTask == nil else { return }
    let revision = releaseRevision
    releaseTask = Task { [weak self] in
      defer { if self?.releaseRevision == revision { self?.releaseTask = nil } }
      for delay in [100, 300, 900] {
        do { try await Task.sleep(for: .milliseconds(delay)) } catch { return }
        guard let self, self.releaseRevision == revision, self.captureToken == nil,
          self.playbackToken == nil, !self.preparingPiP, self.ownsAudioSession else { return }
        self.releaseIdleAudio(scheduleRetry: false)
        self.onChange?()
        if !self.ownsAudioSession { return }
      }
    }
  }

  private func observeNotifications() {
    var names: [Notification.Name] = [AVAudioSession.interruptionNotification,
      AVAudioSession.routeChangeNotification, AVAudioSession.mediaServicesWereLostNotification,
      AVAudioSession.mediaServicesWereResetNotification, UIApplication.protectedDataWillBecomeUnavailableNotification,
      UIApplication.protectedDataDidBecomeAvailableNotification]
    if #available(iOS 27, *) { names.append(AVAudioSession.didBecomeInactiveNotification) }
    for name in names {
      observers.append(NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) {
        [weak self] notification in
        let eventName = notification.name
        let type = notification.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt
        let route = notification.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt
        var appDeactivation = false
        if #available(iOS 27, *),
          let context = notification.userInfo?[AVAudioSession.deactivationContextKey] as? AVAudioSession.DeactivationContext {
          appDeactivation = context.source == .app
        }
        MainActor.assumeIsolated {
          self?.handleEvent(name: eventName, interruption: type, route: route, appDeactivation: appDeactivation)
        }
      })
    }
  }

  // Internal so tests can exercise the same notification ordering without
  // changing the user's audio devices or posting global notifications.
  func handle(_ notification: Notification) {
    var appDeactivation = false
    if #available(iOS 27, *),
      let context = notification.userInfo?[AVAudioSession.deactivationContextKey] as? AVAudioSession.DeactivationContext {
      appDeactivation = context.source == .app
    }
    handleEvent(name: notification.name,
      interruption: notification.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
      route: notification.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt,
      appDeactivation: appDeactivation)
  }

  private func handleEvent(name: Notification.Name, interruption: UInt?, route: UInt?, appDeactivation: Bool) {
    NSLog("OPENLESS_AUDIO_EVENT name=%@ %@", name.rawValue, diagnosticReport)
    if name == UIApplication.protectedDataWillBecomeUnavailableNotification {
      // Lock only blocks new starts. Releasing the warm session here stops the PiP keep-alive that depends on it.
      protectedDataUnavailable = true
      if captureToken != nil { interruptCapture() }
      onChange?()
      return
    } else if name == UIApplication.protectedDataDidBecomeAvailableNotification {
      protectedDataUnavailable = false
    } else if name == AVAudioSession.mediaServicesWereLostNotification {
      mediaServicesAvailable = false
      interruptCapture()
    } else if name == AVAudioSession.mediaServicesWereResetNotification {
      interruptCapture()
      mediaServicesAvailable = true
      systemInterrupted = false
      ownsAudioSession = false
    } else if name == AVAudioSession.interruptionNotification {
      let type = interruption
      if type == AVAudioSession.InterruptionType.began.rawValue {
        systemInterrupted = true
        interruptCapture()
        armInterruptionWatchdog()
      } else if type == AVAudioSession.InterruptionType.ended.rawValue {
        interruptionWatchdog?.cancel(); interruptionWatchdog = nil
        systemInterrupted = false
        // No automatic playback or capture: shouldResume is irrelevant to a
        // fresh, explicit keyboard request after this interruption has ended.
      }
    } else if name == AVAudioSession.routeChangeNotification {
      let reason = route
      if [AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue,
        AVAudioSession.RouteChangeReason.newDeviceAvailable.rawValue,
        AVAudioSession.RouteChangeReason.noSuitableRouteForCategory.rawValue].contains(reason ?? 0) {
        // Idle output selection in another app must never reactivate our audio.
        if captureToken != nil { interruptCapture() }
      }
    } else if #available(iOS 27, *), name == AVAudioSession.didBecomeInactiveNotification {
      if appDeactivation { return }
      ownsAudioSession = false
      interruptCapture()
    }
    if !preparingPiP && !shouldRetainWarmIdleAudio {
      cancelIdleKeepAliveExpiry()
      releaseIdleAudio()
    }
    onChange?()
  }

  private func interruptCapture() {
    pipSettlement?.cancel(); pipSettlement = nil
    cancelIdleKeepAliveExpiry()
    preparingPiP = false
    if captureToken != nil { onInterruption?() }
  }

  /// `AVAudioSession.interruptionNotification` with `.ended` is not guaranteed to arrive
  /// for every `.began` (a known system gap, worse around PiP-related audio route changes).
  /// Without this, a missed `.ended` leaves `systemInterrupted` stuck true forever, so every
  /// future `activate()`/`acquireCapture()` fails until the app is force-quit. Self-heal
  /// after a bounded wait instead of trusting the system to always tell us it's over.
  private func armInterruptionWatchdog() {
    interruptionWatchdog?.cancel()
    interruptionWatchdog = Task { [weak self] in
      do { try await Task.sleep(for: .seconds(8)) } catch { return }
      guard let self, self.systemInterrupted else { return }
      NSLog("OPENLESS_AUDIO_INTERRUPTION_WATCHDOG clearing stuck systemInterrupted %@", self.diagnosticReport)
      self.systemInterrupted = false
      self.interruptionWatchdog = nil
      self.onChange?()
    }
  }
}

@MainActor
protocol KeyboardAudioSessionDriver {
  var diagnosticReport: String { get }
  func preparePiP() throws
  func configureCapture() throws
  func configurePlayback() throws
  func release() throws
}

@MainActor
struct SystemKeyboardAudioSessionDriver: KeyboardAudioSessionDriver {
  private var session: AVAudioSession { .sharedInstance() }
  private var playAndRecordOptions: AVAudioSession.CategoryOptions {
    let bluetooth: AVAudioSession.CategoryOptions
    if #available(iOS 26, *) { bluetooth = .allowBluetoothHFP }
    else { bluetooth = .allowBluetooth }
    return [.mixWithOthers, .defaultToSpeaker, bluetooth, .allowBluetoothA2DP]
  }
  var diagnosticReport: String {
    "category=\(session.category.rawValue) mode=\(session.mode.rawValue) options=\(session.categoryOptions.rawValue) "
      + "routeIn=\(session.currentRoute.inputs.map { $0.portType.rawValue }.joined(separator: ",")) "
      + "routeOut=\(session.currentRoute.outputs.map { $0.portType.rawValue }.joined(separator: ",")) volume=\(session.outputVolume)"
  }
  func preparePiP() throws {
    try session.setCategory(.playAndRecord, mode: .default, options: playAndRecordOptions)
    try? session.setAllowHapticsAndSystemSoundsDuringRecording(true)
    try session.setActive(true)
  }
  func configureCapture() throws {
    try session.setCategory(.playAndRecord, mode: .measurement, options: playAndRecordOptions)
    try? session.setAllowHapticsAndSystemSoundsDuringRecording(true)
    try session.setActive(true)
  }
  func configurePlayback() throws {
    try session.setCategory(.playback, mode: .spokenAudio, options: [.duckOthers])
    try session.setActive(true)
  }
  func release() throws {
    try session.setActive(false, options: .notifyOthersOnDeactivation)
    // Remove receiver/HFP category semantics while retaining PiP eligibility.
    // Do not call overrideOutputAudioPort: the user's route stays theirs.
    try session.setCategory(.playback, mode: .default, options: [.mixWithOthers])
  }
}
