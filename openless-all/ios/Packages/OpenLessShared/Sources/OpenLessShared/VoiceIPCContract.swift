import Foundation

/// Cross-process state published by the main app for PiP capture and capability discovery.
public struct VoiceHostSnapshot: Codable, Equatable, Sendable {
  public static let mailboxKey = "voice.host.snapshot.v2"
  public static let capabilitiesMailboxKey = "voice.capabilities.v2"

  public var version = 1
  public var phase: VoicePhase
  public var sessionID: UUID?
  public var captureReady: Bool
  public var pipActive: Bool
  public var hostAlive: Bool
  public var level: Float
  public var elapsedMs: UInt64
  public var partialText: String
  public var errorMessage: String?
  public var insertionID: UUID?
  public var echoedIntent: KeyboardVoiceIntent?
  public var heartbeatAt: Date

  public init(
    phase: VoicePhase = .inactive,
    sessionID: UUID? = nil,
    captureReady: Bool = false,
    pipActive: Bool = false,
    hostAlive: Bool = false,
    level: Float = 0,
    elapsedMs: UInt64 = 0,
    partialText: String = "",
    errorMessage: String? = nil,
    insertionID: UUID? = nil,
    echoedIntent: KeyboardVoiceIntent? = nil,
    heartbeatAt: Date = Date()
  ) {
    self.phase = phase
    self.sessionID = sessionID
    self.captureReady = captureReady
    self.pipActive = pipActive
    self.hostAlive = hostAlive
    self.level = level
    self.elapsedMs = elapsedMs
    self.partialText = partialText
    self.errorMessage = errorMessage
    self.insertionID = insertionID
    self.echoedIntent = echoedIntent
    self.heartbeatAt = heartbeatAt
  }

  public func isFresh(now: Date = Date(), maxAge: TimeInterval = 6.0) -> Bool {
    let delta = now.timeIntervalSince(heartbeatAt)
    return delta >= -2.0 && delta <= maxAge
  }
}

/// Cross-process command written by the keyboard extension and consumed by the main app.
public struct VoiceIPCCommand: Codable, Equatable, Sendable {
  public static let mailboxKey = "voice.command.v2"

  public enum Action: String, Codable, Sendable {
    case start
    case stop
    case cancel
    case vocabularyDecision
    case processTranscript
  }

  public var version = 1
  public let id: UUID
  public let action: Action
  public let sessionID: UUID
  public let target: InputTarget?
  public let intent: KeyboardVoiceIntent?
  public let capabilityRevision: UUID?
  public let vocabularyDecision: VocabularyDecision?
  public let rawText: String?
  /// Audio alternative to `rawText` for `processTranscript`, using the existing command tag.
  public let stagedAudio: VoiceStagedAudio?
  public let createdAt: Date

  public init(
    id: UUID = UUID(),
    action: Action,
    sessionID: UUID = UUID(),
    target: InputTarget? = nil,
    intent: KeyboardVoiceIntent? = nil,
    capabilityRevision: UUID? = nil,
    vocabularyDecision: VocabularyDecision? = nil,
    rawText: String? = nil,
    stagedAudio: VoiceStagedAudio? = nil,
    createdAt: Date = Date()
  ) {
    self.id = id
    self.action = action
    self.sessionID = sessionID
    self.target = target
    self.intent = intent
    self.capabilityRevision = capabilityRevision
    self.vocabularyDecision = vocabularyDecision
    self.rawText = rawText
    self.stagedAudio = stagedAudio
    self.createdAt = createdAt
  }

  public func isExpired(now: Date = Date(), maxAge: TimeInterval = 15.0) -> Bool {
    let age = now.timeIntervalSince(createdAt)
    return age > maxAge || age < -2.0
  }
}

/// Recording staged atomically under `voice-audio` in the App Group. The main app
/// transfers it into the same subdirectory of its private Core data directory.
public struct VoiceStagedAudio: Codable, Equatable, Sendable {
  public static let directoryName = "voice-audio"
  public static let minimumBytes = 3_200
  public static let maximumBytes = SharedContract.maxRecordingSeconds * 32_000
  public let id: UUID

  public init(id: UUID = UUID()) { self.id = id }

  /// Signed 16-bit little-endian, 16 kHz mono PCM without a file header.
  public var fileName: String { "\(id.uuidString.lowercased()).pcm" }
}

/// Deterministic routing policy for when the keyboard must stay in-place vs perform
/// a single cold-start jump to activate PiP keep-alive.
public enum VoiceJumpPolicy: Sendable {
  /// Maximum time the keyboard waits for a warm background ACK over Darwin notifications
  /// before falling back to a single cold-start URL launch.
  public static let warmAckTimeoutSeconds: TimeInterval = 0.45

  /// Ceiling for the main app to wait for active recording before auto-returning to the host app
  /// (stays comfortably inside iOS's ~300 ms foreground `open()` window).
  public static let hostReturnRecordingCeilingMs: Int = 240

  /// Heartbeat staleness threshold once a remote recording session is active.
  public static let activeSessionStaleSeconds: TimeInterval = 6.0

  /// Extended grace threshold right after a cold-start URL handoff while the host transitions back.
  public static let coldStartGraceSeconds: TimeInterval = 15.0

  public enum Decision: Equatable, Sendable {
    case webView, awaitWarmHost, pipHost, openHostApp, unavailable
  }

  public static func decision(
    webViewAvailable: Bool,
    requestedSessionID: UUID,
    acknowledgedSessionID: UUID?,
    warmAckTimedOut: Bool,
    hasAttemptedColdStart: Bool = false
  ) -> Decision {
    if webViewAvailable { return .webView }
    if acknowledgedSessionID == requestedSessionID { return .pipHost }
    if !warmAckTimedOut { return .awaitWarmHost }
    return hasAttemptedColdStart ? .unavailable : .openHostApp
  }

  /// Compatibility for callers that still select a legacy mode.
  public static func shouldOpenHostApp(
    mode: VoiceCaptureMode,
    requestedSessionID: UUID,
    acknowledgedSessionID: UUID?,
    warmAckTimedOut: Bool
  ) -> Bool {
    decision(
      webViewAvailable: mode == .webViewOnDemand,
      requestedSessionID: requestedSessionID,
      acknowledgedSessionID: acknowledgedSessionID,
      warmAckTimedOut: warmAckTimedOut
    ) == .openHostApp
  }
}

/// Deep-link builder and parser for `openless-ios://voice/start?...` cold-start activation.
public struct VoiceStartDeepLink: Equatable, Sendable {
  public static let scheme = "openless-ios"
  public static let host = "voice"
  public static let startPath = "/start"

  public let sessionID: UUID
  public let hostBundleID: String?
  public let intent: KeyboardVoiceIntent
  public let mode: VoiceCaptureMode

  public init(
    sessionID: UUID,
    hostBundleID: String? = nil,
    intent: KeyboardVoiceIntent = KeyboardVoiceIntent(),
    mode: VoiceCaptureMode = .pipOnDemand
  ) {
    self.sessionID = sessionID
    self.hostBundleID = Self.validatedBundleID(hostBundleID)
    self.intent = intent
    self.mode = mode
  }

  public func makeURL() -> URL? {
    var components = URLComponents()
    components.scheme = Self.scheme
    components.host = Self.host
    components.path = Self.startPath
    var items: [URLQueryItem] = [
      URLQueryItem(name: "session", value: sessionID.uuidString),
      URLQueryItem(name: "mode", value: mode.rawValue),
      URLQueryItem(name: "intent", value: intent.kind.rawValue),
    ]
    if let hostBundleID {
      items.append(URLQueryItem(name: "host", value: hostBundleID))
    }
    if let style = intent.stylePackID, !style.isEmpty {
      items.append(URLQueryItem(name: "style", value: style))
    }
    if let targetLang = intent.targetLanguage, !targetLang.isEmpty {
      items.append(URLQueryItem(name: "targetLang", value: targetLang))
    }
    components.queryItems = items
    return components.url
  }

  public static func parse(_ url: URL) -> VoiceStartDeepLink? {
    guard url.scheme == scheme, url.host == host, url.path == startPath,
      let components = URLComponents(url: url, resolvingAgainstBaseURL: false)
    else { return nil }
    let query = Dictionary(
      (components.queryItems ?? []).compactMap { item -> (String, String)? in
        guard let value = item.value else { return nil }
        return (item.name, value)
      },
      uniquingKeysWith: { _, latest in latest }
    )
    guard let sessionRaw = query["session"], let sessionID = UUID(uuidString: sessionRaw) else {
      return nil
    }
    let kind = query["intent"].flatMap(KeyboardVoiceIntent.Kind.init(rawValue:)) ?? .dictation
    let style = query["style"]
    let targetLang = query["targetLang"]
    let mode = query["mode"].flatMap(VoiceCaptureMode.init(rawValue:)) ?? .pipOnDemand
    return VoiceStartDeepLink(
      sessionID: sessionID,
      hostBundleID: query["host"],
      intent: KeyboardVoiceIntent(kind: kind, targetLanguage: targetLang, stylePackID: style),
      mode: mode
    )
  }

  public static func validatedBundleID(_ raw: String?) -> String? {
    guard let raw, !raw.isEmpty, raw.count <= 255, raw.contains(".") else { return nil }
    let allowed = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789.-")
    guard raw.unicodeScalars.allSatisfy({ allowed.contains($0) }) else { return nil }
    return raw
  }
}

/// Maps host application bundle identifiers to safe resume URLs that return the user
/// without discarding their active screen or opening a new compose sheet.
///
/// Hosts whose URL schemes destroy active state (such as Safari or Claude) are deliberately
/// excluded so the caller falls back to system back-navigation or a manual swipe prompt.
public enum KnownHostAppSchemes: Sendable {
  public static let stateLosingBundleIDs: Set<String> = [
    "com.apple.mobilesafari",
    "com.anthropic.claude",
    "com.apple.SafariViewService",
    "com.apple.mobilesms.compose",
  ]

  public static let schemesByBundleID: [String: String] = [
    // Apple built-in apps (verified resume schemes)
    "com.apple.mobilenotes": "mobilenotes://",
    "com.apple.MobileSMS": "ichat://",
    "com.apple.mobilemail": "message://",
    "com.apple.reminders": "x-apple-reminderkit://",
    "com.apple.Pages": "pages://",
    "com.apple.Numbers": "numbers://",
    "com.apple.Keynote": "keynote://",
    // Chinese mainstream messaging & productivity apps
    "com.tencent.xin": "weixin://",
    "com.tencent.ww": "wxwork://",
    "com.tencent.mqq": "mqq://",
    "com.tencent.tim": "tim://",
    "com.bytedance.ee.lark": "lark://",
    "com.larksuite.suite": "lark://",
    "com.laiwang.DingTalk": "dingtalk://",
    "com.xingin.discover": "xhsdiscover://",
    "com.sina.weibo": "sinaweibo://",
    "com.zhihu.ios": "zhihu://",
    "tv.danmaku.bilianime": "bilibili://",
    "com.ss.iphone.ugc.Aweme": "snssdk1128://",
    "com.taobao.taobao4iphone": "taobao://",
    "com.alipay.iphoneclient": "alipay://",
    // Global messaging, email, notes & AI apps
    "net.whatsapp.WhatsApp": "whatsapp-consumer://",
    "net.whatsapp.WhatsAppSMB": "whatsapp://",
    "com.telegram.telegram-ios": "tg://",
    "ph.telegra.Telegraph": "tg://",
    "app.swiftgram.ios": "sg://",
    "com.tinyspeck.chatlyio": "slack://open",
    "com.hammerandchisel.discord": "discord://",
    "com.google.Gmail": "googlegmail://",
    "com.readdle.smartemail": "readdle-spark://",
    "com.microsoft.Office.Outlook": "ms-outlook://",
    "com.openai.chat": "chatgpt://",
    "notion.id": "notion://",
    "md.obsidian": "obsidian://",
    "com.atebits.Tweetie2": "twitter://",
    "com.burbn.instagram": "instagram://",
    "com.github.stormbreaker.prod": "github://",
  ]

  public static func returnURL(forHostBundleID bundleID: String?) -> URL? {
    guard let bundleID = VoiceStartDeepLink.validatedBundleID(bundleID),
      !stateLosingBundleIDs.contains(bundleID),
      let scheme = schemesByBundleID[bundleID]
    else { return nil }
    return URL(string: scheme)
  }
}

/// Lightweight heartbeat written by the keyboard extension whenever it is active with Full Access,
/// allowing the containing app's installation checklist to verify Step 2 & Step 3 reliably.
public struct KeyboardExtensionStatus: Codable, Equatable, Sendable {
  public static let mailboxKey = "keyboard.status.v1"

  public var hasFullAccess: Bool
  public var lastActiveAt: Date

  public init(hasFullAccess: Bool, lastActiveAt: Date = Date()) {
    self.hasFullAccess = hasFullAccess
    self.lastActiveAt = lastActiveAt
  }
}
