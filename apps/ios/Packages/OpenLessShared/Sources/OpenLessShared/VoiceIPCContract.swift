import Foundation

/// Cross-process command written by Keyboard Extension and consumed by Main Host App.
public struct VoiceIPCCommand: Codable, Equatable, Identifiable, Sendable {
  public static let mailboxKey = "voice.command.v3"

  public enum Action: String, Codable, Equatable, Sendable {
    case startPiP
    case stopPiP
    case cancel
    case processStagedAudio
    case retryPolish
  }

  public let id: UUID
  public let sessionID: UUID
  public let action: Action
  public let intent: KeyboardVoiceIntent
  public let stagedAudioFilename: String?
  public let retryInsertionID: UUID?
  /// A watchdog expiry releases resources but never authorizes deleting a recording.
  public let preserveStagedAudio: Bool?
  public let createdAt: Date

  public init(
    id: UUID = UUID(),
    sessionID: UUID? = nil,
    action: Action,
    intent: KeyboardVoiceIntent,
    stagedAudioFilename: String? = nil,
    retryInsertionID: UUID? = nil,
    preserveStagedAudio: Bool? = nil,
    createdAt: Date = Date()
  ) {
    self.id = id
    self.sessionID = sessionID ?? intent.sessionID
    self.action = action
    self.intent = intent
    self.stagedAudioFilename = stagedAudioFilename
    self.retryInsertionID = retryInsertionID
    self.preserveStagedAudio = preserveStagedAudio
    self.createdAt = createdAt
  }

  public static let lifetime: TimeInterval = 20

  public func isExpired(now: Date = Date(), maxAge: TimeInterval = VoiceIPCCommand.lifetime) -> Bool {
    let age = now.timeIntervalSince(createdAt)
    return age > maxAge || age < -2.0
  }
}

/// Cross-process live status written by Main Host App and observed by Keyboard Extension.
public struct VoiceHostStatus: Codable, Equatable, Sendable {
  public static let mailboxKey = "voice.hostStatus.v3"

  public var sessionID: UUID?
  public var phase: VoicePhase
  public var level: Float
  public var elapsedSeconds: TimeInterval
  public var partialText: String?
  public var errorMessage: String?
  public var updatedAt: Date

  public init(
    sessionID: UUID? = nil,
    phase: VoicePhase = .idle,
    level: Float = 0,
    elapsedSeconds: TimeInterval = 0,
    partialText: String? = nil,
    errorMessage: String? = nil,
    updatedAt: Date = Date()
  ) {
    self.sessionID = sessionID
    self.phase = phase
    self.level = level
    self.elapsedSeconds = elapsedSeconds
    self.partialText = partialText
    self.errorMessage = errorMessage
    self.updatedAt = updatedAt
  }

  public func isFresh(now: Date = Date(), maxAge: TimeInterval = 6.0) -> Bool {
    let age = now.timeIntervalSince(updatedAt)
    return age >= -2.0 && age <= maxAge
  }
}

/// Lightweight heartbeat written by Keyboard Extension whenever active with Full Access,
/// allowing the Host App onboarding checklist to verify Step 2 & Step 3 reliably.
public struct KeyboardExtensionStatus: Codable, Equatable, Sendable {
  public static let mailboxKey = "keyboard.extensionStatus.v2"

  public var hasFullAccess: Bool
  public var lastActiveAt: Date

  public init(hasFullAccess: Bool, lastActiveAt: Date = Date()) {
    self.hasFullAccess = hasFullAccess
    self.lastActiveAt = lastActiveAt
  }
}

/// Deep-link builder and parser for `openless-ios://voice/start?...` one-time cold-start handoff.
public struct VoiceStartDeepLink: Equatable, Sendable {
  public static let scheme = "openless-ios"
  public static let host = "voice"
  public static let startPath = "/start"

  public let sessionID: UUID
  public let hostBundleID: String?
  public let documentIdentifier: String?
  public let mode: VoiceIntentMode
  public let stylePackID: String?
  public let targetLanguage: String?
  public let stagedAudioFilename: String?

  public init(
    sessionID: UUID,
    hostBundleID: String? = nil,
    documentIdentifier: String? = nil,
    mode: VoiceIntentMode = .dictation,
    stylePackID: String? = nil,
    targetLanguage: String? = nil,
    stagedAudioFilename: String? = nil
  ) {
    self.sessionID = sessionID
    self.hostBundleID = Self.validatedBundleID(hostBundleID)
    self.documentIdentifier = documentIdentifier.flatMap { value in
      let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
      return trimmed.isEmpty ? nil : String(trimmed.prefix(128))
    }
    self.mode = mode
    self.stylePackID = stylePackID
    self.targetLanguage = targetLanguage
    self.stagedAudioFilename = stagedAudioFilename
  }

  public func makeURL() -> URL? {
    var components = URLComponents()
    components.scheme = Self.scheme
    components.host = Self.host
    components.path = Self.startPath
    var items: [URLQueryItem] = [
      URLQueryItem(name: "session", value: sessionID.uuidString),
      URLQueryItem(name: "mode", value: mode.rawValue),
    ]
    if let hostBundleID {
      items.append(URLQueryItem(name: "host", value: hostBundleID))
    }
    if let documentIdentifier, !documentIdentifier.isEmpty {
      items.append(URLQueryItem(name: "doc", value: documentIdentifier))
    }
    if let stylePackID, !stylePackID.isEmpty {
      items.append(URLQueryItem(name: "style", value: stylePackID))
    }
    if let targetLanguage, !targetLanguage.isEmpty {
      items.append(URLQueryItem(name: "targetLang", value: targetLanguage))
    }
    if let stagedAudioFilename, !stagedAudioFilename.isEmpty {
      items.append(URLQueryItem(name: "audio", value: stagedAudioFilename))
    }
    components.queryItems = items
    return components.url
  }

  public static func parse(_ url: URL) -> VoiceStartDeepLink? {
    guard url.scheme == scheme,
          url.host == host,
          url.path == startPath,
          let components = URLComponents(url: url, resolvingAgainstBaseURL: false)
    else {
      return nil
    }
    let query = Dictionary(
      (components.queryItems ?? []).compactMap { item -> (String, String)? in
        guard let value = item.value else { return nil }
        return (item.name, value)
      },
      uniquingKeysWith: { _, latest in latest }
    )
    guard let rawSession = query["session"], let sessionID = UUID(uuidString: rawSession) else {
      return nil
    }
    let mode = query["mode"].flatMap(VoiceIntentMode.init(rawValue:)) ?? .dictation
    return VoiceStartDeepLink(
      sessionID: sessionID,
      hostBundleID: query["host"],
      documentIdentifier: query["doc"],
      mode: mode,
      stylePackID: query["style"],
      targetLanguage: query["targetLang"],
      stagedAudioFilename: query["audio"]
    )
  }

  public static func validatedBundleID(_ raw: String?) -> String? {
    guard let raw, !raw.isEmpty, raw.count <= 255, raw.contains(".") else { return nil }
    let allowed = CharacterSet(
      charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789.-"
    )
    guard raw.unicodeScalars.allSatisfy({ allowed.contains($0) }) else { return nil }
    return raw
  }
}

/// Public URL scheme allowlist for safely returning to known host apps without relying on private APIs.
/// Apps whose URL schemes destroy active compose state (such as Safari or Claude) are deliberately excluded.
public enum KnownHostAppSchemes: Sendable {
  public static let stateLosingBundleIDs: Set<String> = [
    "com.apple.mobilesafari",
    "com.anthropic.claude",
    "com.apple.SafariViewService",
    "com.apple.mobilesms.compose",
  ]

  public static let schemesByBundleID: [String: String] = [
    // Apple built-in apps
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
    else {
      return nil
    }
    return URL(string: scheme)
  }
}
