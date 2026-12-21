import AVFoundation
import Foundation
import OpenLessShared
import OSLog
import Speech

/// Single authoritative Apple iOS system permission adapter compiled into both `OpenLess`
/// and `OpenLessKeyboard` (strictly extension-safe, iOS 16+ compatible).
///
/// Guarantees:
/// - Query methods are strictly read-only: NEVER trigger TCC alerts and NEVER touch capture hardware.
/// - Active request methods are compiled for the Host App only (`OPENLESS_HOST_APP`); the keyboard
///   extension never invokes TCC prompts directly.
/// - Reconciles post-request callbacks against fresh read-only queries so denied, restricted, or
///   unanswered prompts are never coerced into `.granted`.
nonisolated struct AppleSystemPermissionProbe: PermissionProbing, Sendable {
  let mayPresent: @Sendable @MainActor () -> Bool

  init(mayPresent: @escaping @Sendable @MainActor () -> Bool = { false }) {
    self.mayPresent = mayPresent
  }

  /// Side-effect-free microphone status query using `AVAudioApplication` (iOS 17+) with
  /// `AVAudioSession` fallback (iOS 16) and read-only `AVCaptureDevice` restriction detection.
  static func currentMicrophoneStatus() -> SystemPermissionStatus {
    let recordStatus: SystemPermissionStatus
    if #available(iOS 17.0, *) {
      switch AVAudioApplication.shared.recordPermission {
      case .granted:
        return .granted
      case .denied:
        recordStatus = .denied
      case .undetermined:
        recordStatus = .notDetermined
      @unknown default:
        recordStatus = .unavailable
      }
    } else {
      #if os(iOS)
      switch AVAudioSession.sharedInstance().recordPermission {
      case .granted:
        return .granted
      case .denied:
        recordStatus = .denied
      case .undetermined:
        recordStatus = .notDetermined
      @unknown default:
        recordStatus = .unavailable
      }
      #else
      recordStatus = .unavailable
      #endif
    }

    // Read-only restriction check (parental controls / MDM) — never triggers a system prompt.
    if AVCaptureDevice.authorizationStatus(for: .audio) == .restricted {
      return .restricted
    }
    return recordStatus
  }

  /// Side-effect-free Apple Speech Recognition status query (`SFSpeechRecognizer.authorizationStatus()`).
  static func currentSpeechRecognitionStatus() -> SystemPermissionStatus {
    mapSpeechAuthorization(SFSpeechRecognizer.authorizationStatus())
  }

  static func mapSpeechAuthorization(
    _ raw: SFSpeechRecognizerAuthorizationStatus
  ) -> SystemPermissionStatus {
    switch raw {
    case .authorized:
      return .granted
    case .notDetermined:
      return .notDetermined
    case .denied:
      return .denied
    case .restricted:
      return .restricted
    @unknown default:
      return .unavailable
    }
  }

  // MARK: - PermissionProbing

  func queryMicrophoneStatus() -> SystemPermissionStatus {
    Self.currentMicrophoneStatus()
  }

  @MainActor func requestMicrophoneAuthorization() async throws -> SystemPermissionStatus {
    try Task.checkCancellation()
    #if OPENLESS_HOST_APP
    guard mayPresent() else { throw CancellationError() }
    let granted: Bool
    if #available(iOS 17.0, *) {
      granted = await AVAudioApplication.requestRecordPermission()
    } else {
      #if os(iOS)
      let session = AVAudioSession.sharedInstance()
      granted = await CallbackBridge.value { completion in
        session.requestRecordPermission(completion)
      }
      #else
      granted = false
      #endif
    }
    let reread = Self.currentMicrophoneStatus()
    return SystemPermissionReconciler.reconcileMicrophoneAfterRequest(
      callbackGranted: granted,
      rereadStatus: reread
    )
    #else
    return Self.currentMicrophoneStatus()
    #endif
  }

  func querySpeechRecognitionStatus() -> SystemPermissionStatus {
    Self.currentSpeechRecognitionStatus()
  }

  @MainActor func requestSpeechRecognitionAuthorization() async throws -> SystemPermissionStatus {
    try Task.checkCancellation()
    #if OPENLESS_HOST_APP
    guard mayPresent() else { throw CancellationError() }
    let raw = await CallbackBridge.value { completion in
      SFSpeechRecognizer.requestAuthorization(completion)
    }
    let reported = Self.mapSpeechAuthorization(raw)
    let reread = Self.currentSpeechRecognitionStatus()
    return SystemPermissionReconciler.reconcileAfterRequest(
      reportedStatus: reported,
      rereadStatus: reread
    )
    #else
    return Self.currentSpeechRecognitionStatus()
    #endif
  }

  func queryAppGroupAndKeyboardReport() async -> (
    appGroup: AppGroupReachability,
    keyboardReport: KeyboardExtensionStatus?
  ) {
    SharedContainer.probeAppGroupAndKeyboardReport()
  }
}

#if !OPENLESS_HOST_APP
/// Extension-only reporter for `UIInputViewController.hasFullAccess`.
/// Compiled exclusively outside the Host App so the Host App can never fabricate a keyboard report.
nonisolated enum KeyboardFullAccessReporter {
  private static let logger = Logger(subsystem: "app.openless.ios", category: "keyboard-permissions")

  @discardableResult
  static func reportFromExtension(
    hasFullAccess: Bool,
    now: Date = Date()
  ) -> KeyboardFullAccessStatus {
    guard hasFullAccess else {
      logger.notice("Keyboard extension hasFullAccess=false; skipping App Group write")
      return .denied(reportedAt: now)
    }
    do {
      let mailbox = try SharedContainer.sharedMailbox()
      let existing = try? mailbox.keyboardExtensionStatus()
      guard SystemPermissionReconciler.shouldWriteKeyboardExtensionHeartbeat(
        existing: existing,
        hasFullAccess: true,
        now: now
      ) else {
        return .granted(reportedAt: existing?.lastActiveAt ?? now)
      }
      let status = KeyboardExtensionStatus(hasFullAccess: true, lastActiveAt: now)
      try mailbox.writeKeyboardExtensionStatus(status)
      SharedContainer.post(.keyboardStatus)
      logger.notice("Keyboard extension hasFullAccess=true, report written")
      return .granted(reportedAt: now)
    } catch {
      logger.error(
        "Keyboard extension hasFullAccess=true, report failed: \(String(describing: error), privacy: .private) code=\((error as NSError).code)"
      )
      return .granted(reportedAt: now)
    }
  }
}
#endif
