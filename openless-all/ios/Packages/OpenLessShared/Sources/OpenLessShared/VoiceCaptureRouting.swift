import Foundation

public enum VoiceCaptureFailureKind: String, Codable, Equatable, Sendable {
  case userDeniedPermission, notAllowedByWebKit, notSupported, aborted
  case webContentTerminated, firstFrameTimeout, recognizerUnavailable, bridgeLoadFailed, invalidAudio

  public var tripsCircuitBreaker: Bool {
    self != .userDeniedPermission && self != .recognizerUnavailable
  }

  public var diagnosticCode: String {
    switch self {
    case .userDeniedPermission: "microphone.permission_denied"
    case .notAllowedByWebKit: "webkit.not_allowed"
    case .notSupported: "webkit.not_supported"
    case .aborted: "webkit.aborted"
    case .webContentTerminated: "webkit.process_terminated"
    case .firstFrameTimeout: "webkit.first_frame_timeout"
    case .recognizerUnavailable: "speech.recognizer_unavailable"
    case .bridgeLoadFailed: "webkit.bridge_load_failed"
    case .invalidAudio: "webkit.invalid_audio"
    }
  }
}

public enum VoiceCaptureErrorClassifier {
  public static func classifyJSError(name: String, message: String) -> VoiceCaptureFailureKind {
    let detail = message.lowercased()
    switch name {
    case "NotAllowedError", "PermissionDeniedError", "SecurityError":
      if ["sandbox", "policy", "insecure", "document", "context", "origin", "webkit"].contains(where: detail.contains) {
        return .notAllowedByWebKit
      }
      // WebKit also returns an ambiguous "Permission denied" for system failures.
      if name == "PermissionDeniedError" || ["denied by user", "user denied", "user disallowed",
        "user declined", "user dismissed", "user rejected"].contains(where: detail.contains) {
        return .userDeniedPermission
      }
      return .notAllowedByWebKit
    case "NotSupportedError", "NotFoundError", "OverconstrainedError": return .notSupported
    case "AbortError", "NotReadableError": return .aborted
    default: return .bridgeLoadFailed
    }
  }
}

public struct VoiceCaptureCircuitBreakerState: Codable, Equatable, Sendable {
  public static let mailboxKey = "voice.capture.circuitBreaker.v1"
  public static let defaultFailureThreshold = 2
  public var osVersionKey: String
  public var consecutiveFailures: Int
  public var isTripped: Bool
  public var lastFallbackReason: String?
  public var updatedAt: Date

  public init(osVersionKey: String = Self.currentOSVersionKey(), consecutiveFailures: Int = 0,
    isTripped: Bool = false, lastFallbackReason: String? = nil, updatedAt: Date = Date()) {
    self.osVersionKey = osVersionKey
    self.consecutiveFailures = consecutiveFailures
    self.isTripped = isTripped
    self.lastFallbackReason = lastFallbackReason
    self.updatedAt = updatedAt
  }

  public static func currentOSVersionKey() -> String {
    let system = ProcessInfo.processInfo
    let version = system.operatingSystemVersion
    let build = system.operatingSystemVersionString.split(whereSeparator: { " ()".contains($0) }).last ?? ""
    let suffix = String(build.filter { $0.isASCII && ($0.isLetter || $0.isNumber) }.prefix(24))
    return "\(version.majorVersion).\(version.minorVersion).\(version.patchVersion)-\(suffix)"
  }

  /// A tripped state only blocks WebKit for this long. WebKit success is the only reset path,
  /// and a tripped automatic route never reaches WebKit, so without this it stays on PiP for the build.
  public static let tripCooldown: TimeInterval = 600

  public func normalized(for osVersionKey: String, now: Date = Date()) -> Self {
    guard self.osVersionKey == osVersionKey else { return Self(osVersionKey: osVersionKey, updatedAt: now) }
    if isTripped, now.timeIntervalSince(updatedAt) >= Self.tripCooldown {
      return Self(osVersionKey: osVersionKey, updatedAt: now)
    }
    return self
  }

  public mutating func recordSuccess(osVersionKey: String, now: Date = Date()) {
    reset(osVersionKey: osVersionKey, now: now)
  }

  public mutating func recordFailure(_ kind: VoiceCaptureFailureKind, detail: String? = nil,
    osVersionKey: String, threshold: Int = Self.defaultFailureThreshold, now: Date = Date()) {
    self = normalized(for: osVersionKey, now: now)
    let detail = detail.map { String($0.prefix(200)) } ?? ""
    lastFallbackReason = detail.isEmpty ? kind.diagnosticCode : "\(kind.diagnosticCode): \(detail)"
    updatedAt = now
    guard kind.tripsCircuitBreaker else { return }
    consecutiveFailures = min(consecutiveFailures, Int.max - 1) + 1
    isTripped = isTripped || consecutiveFailures >= max(1, threshold)
  }

  public mutating func reset(osVersionKey: String, now: Date = Date()) {
    self = Self(osVersionKey: osVersionKey, updatedAt: now)
  }
}

public enum VoiceCaptureRouteDecision: Equatable, Sendable {
  case wkWebViewLocalSpeech, wkWebViewHostRelay, pipDirect, pipSilentHandoff
  case unavailable(reason: String)
}

public enum LocalSpeechProbeState: String, Codable, Equatable, Sendable {
  case idle, probing, available, unavailable
}

public struct VoiceCapturePreRoutePlan: Equatable, Sendable {
  public var probeLocalSpeech: Bool
  public var probeHost: Bool
  public var canShortCircuitOnLocalSpeech: Bool

  public var needsWait: Bool { probeLocalSpeech || probeHost }

  public init(probeLocalSpeech: Bool = false, probeHost: Bool = false, canShortCircuitOnLocalSpeech: Bool = false) {
    self.probeLocalSpeech = probeLocalSpeech
    self.probeHost = probeHost
    self.canShortCircuitOnLocalSpeech = canShortCircuitOnLocalSpeech
  }

  public func isSatisfied(speechState: LocalSpeechProbeState, hostFresh: Bool) -> Bool {
    if canShortCircuitOnLocalSpeech && speechState == .available {
      return true
    }
    let speechResolved = !probeLocalSpeech || speechState == .available || speechState == .unavailable
    let hostResolved = !probeHost || hostFresh
    return speechResolved && hostResolved
  }
}

public struct VoiceCaptureRouteContext: Equatable, Sendable {
  public var preferredRoute: VoiceCaptureRoutePreference
  public var osMajorVersion: Int
  public var circuitBreaker: VoiceCaptureCircuitBreakerState
  public var intent: KeyboardVoiceIntent
  public var localSpeechReady: Bool
  public var hostLive: Bool
  public var hostBackgroundReady: Bool
  public var hostInForeground: Bool
  public var hasFullAccess: Bool

  public init(preferredRoute: VoiceCaptureRoutePreference, osMajorVersion: Int,
    circuitBreaker: VoiceCaptureCircuitBreakerState, intent: KeyboardVoiceIntent, localSpeechReady: Bool,
    hostLive: Bool, hostBackgroundReady: Bool, hostInForeground: Bool, hasFullAccess: Bool) {
    self.preferredRoute = preferredRoute
    self.osMajorVersion = osMajorVersion
    self.circuitBreaker = circuitBreaker
    self.intent = intent
    self.localSpeechReady = localSpeechReady
    self.hostLive = hostLive
    self.hostBackgroundReady = hostBackgroundReady
    self.hostInForeground = hostInForeground
    self.hasFullAccess = hasFullAccess
  }
}

public enum VoiceCaptureRouter {
  public static func decide(_ context: VoiceCaptureRouteContext) -> VoiceCaptureRouteDecision {
    guard context.hasFullAccess else { return .unavailable(reason: "full_access_required") }
    if context.preferredRoute == .wkWebView {
      return context.hostLive ? .wkWebViewHostRelay : .wkWebViewLocalSpeech
    }
    if context.preferredRoute == .automatic, context.osMajorVersion >= 26, !context.circuitBreaker.isTripped {
      let raw = context.intent.kind == .dictation && context.intent.targetLanguage == nil &&
        (context.intent.stylePackID == nil || context.intent.stylePackID == "builtin.raw")
      if raw && context.localSpeechReady { return .wkWebViewLocalSpeech }
      if context.hostLive { return .wkWebViewHostRelay }
    }
    return context.hostLive && (context.hostInForeground || context.hostBackgroundReady) ? .pipDirect : .pipSilentHandoff
  }

  public static func preRoutePlan(
    preferredRoute: VoiceCaptureRoutePreference,
    osMajorVersion: Int,
    circuitBreaker: VoiceCaptureCircuitBreakerState,
    intent: KeyboardVoiceIntent,
    speechState: LocalSpeechProbeState,
    hostFresh: Bool,
    hostPossiblyReachable: Bool,
    hasFullAccess: Bool
  ) -> VoiceCapturePreRoutePlan {
    guard hasFullAccess else { return .init() }
    let raw = intent.kind == .dictation && intent.targetLanguage == nil
      && (intent.stylePackID == nil || intent.stylePackID == "builtin.raw")
    let automaticWebKitEligible = preferredRoute == .automatic
      && osMajorVersion >= 26
      && !circuitBreaker.isTripped
    let localSpeechCanWin = automaticWebKitEligible && raw

    // Mode 1A takes priority over host liveness once on-device speech is known available.
    if localSpeechCanWin && speechState == .available {
      return .init()
    }

    let probeSpeech = localSpeechCanWin && (speechState == .idle || speechState == .probing)
    let probeHost: Bool
    if hostFresh {
      probeHost = false
    } else if preferredRoute == .wkWebView {
      probeHost = !raw || hostPossiblyReachable
    } else {
      probeHost = true
    }
    return VoiceCapturePreRoutePlan(
      probeLocalSpeech: probeSpeech,
      probeHost: probeHost,
      canShortCircuitOnLocalSpeech: localSpeechCanWin
    )
  }
}
