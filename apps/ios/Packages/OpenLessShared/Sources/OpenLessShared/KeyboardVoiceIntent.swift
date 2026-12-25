import Foundation

/// Public dictation or translation request metadata emitted by the Keyboard.
/// Never carries prompt bodies, text selections, API credentials, or diagnostics.
public struct KeyboardVoiceIntent: Codable, Equatable, Hashable, Sendable {
  public let sessionID: UUID
  public let mode: VoiceIntentMode
  public let stylePackID: String?
  public let targetLanguage: String?
  public let inputTarget: InputTarget
  public let createdAt: Date

  public init(
    sessionID: UUID = UUID(),
    mode: VoiceIntentMode = .dictation,
    stylePackID: String? = nil,
    targetLanguage: String? = nil,
    inputTarget: InputTarget = InputTarget(documentIdentifier: ""),
    createdAt: Date = Date()
  ) {
    self.sessionID = sessionID
    self.mode = mode
    self.stylePackID = stylePackID
    self.targetLanguage = targetLanguage
    self.inputTarget = inputTarget
    self.createdAt = createdAt
  }
}

public struct KeyboardStyleOption: Codable, Equatable, Hashable, Identifiable, Sendable {
  public let id: String
  public let title: String

  public init(id: String, title: String) {
    self.id = id
    self.title = title
  }
}

/// Capability snapshot published by the Main Host App into the App Group Mailbox
/// whenever active ASR/LLM/Omni provider, style packs, or translation targets change.
/// Contains zero API keys or secrets.
public struct KeyboardVoiceCapabilities: Codable, Equatable, Sendable {
  public static let mailboxKey = "voice.capabilities.v3"

  public let activeProviderID: String
  public let activeProviderTitle: String
  public let isLocalProvider: Bool
  public let canPolish: Bool
  public let canTranslate: Bool
  public let activeStyleID: String
  public let activeStyleTitle: String
  public let availableStyles: [KeyboardStyleOption]
  public let defaultTranslationLanguage: String
  public let translationTargets: [String]
  public let autoPolishEnabled: Bool
  public let updatedAt: Date

  public init(
    activeProviderID: String,
    activeProviderTitle: String,
    isLocalProvider: Bool,
    canPolish: Bool,
    canTranslate: Bool,
    activeStyleID: String,
    activeStyleTitle: String,
    availableStyles: [KeyboardStyleOption],
    defaultTranslationLanguage: String,
    translationTargets: [String],
    autoPolishEnabled: Bool,
    updatedAt: Date = Date()
  ) {
    self.activeProviderID = activeProviderID
    self.activeProviderTitle = activeProviderTitle
    self.isLocalProvider = isLocalProvider
    self.canPolish = canPolish
    self.canTranslate = canTranslate
    self.activeStyleID = activeStyleID
    self.activeStyleTitle = activeStyleTitle
    self.availableStyles = availableStyles
    self.defaultTranslationLanguage = defaultTranslationLanguage
    self.translationTargets = translationTargets
    self.autoPolishEnabled = autoPolishEnabled
    self.updatedAt = updatedAt
  }

  public static var defaultLocal: KeyboardVoiceCapabilities {
    KeyboardVoiceCapabilities(
      activeProviderID: LocalSpeechEngineKind.appleSpeechAnalyzer.providerID,
      activeProviderTitle: "Apple 语音识别",
      isLocalProvider: true,
      canPolish: false,
      canTranslate: false,
      activeStyleID: "builtin.raw",
      activeStyleTitle: "原文",
      availableStyles: [KeyboardStyleOption(id: "builtin.raw", title: "原文")],
      defaultTranslationLanguage: "English",
      translationTargets: ["English", "简体中文", "日本語"],
      autoPolishEnabled: false
    )
  }

  public var hasActiveProvider: Bool {
    !activeProviderID.isEmpty
  }

  public var isValid: Bool {
    let providerValid: Bool
    if activeProviderID.isEmpty {
      // Explicit disabled/unselected snapshot: ID/Title are empty and isLocalProvider must be false.
      providerValid = activeProviderTitle.isEmpty && !isLocalProvider
    } else {
      providerValid = activeProviderID.utf8.count <= 128
        && !activeProviderTitle.isEmpty
        && activeProviderTitle.utf8.count <= 160
    }
    guard providerValid,
          availableStyles.count <= 256,
          translationTargets.count <= 128,
          Set(availableStyles.map(\.id)).count == availableStyles.count
    else {
      return false
    }
    return availableStyles.allSatisfy {
      !$0.id.isEmpty && $0.id.utf8.count <= 128 && !$0.title.isEmpty && $0.title.utf8.count <= 160
        && !$0.id.contains(where: \.isNewline) && !$0.title.contains(where: \.isNewline)
    }
  }

  public func allows(_ intent: KeyboardVoiceIntent) -> Bool {
    guard isValid, hasActiveProvider else { return false }
    if let style = intent.stylePackID,
       !style.isEmpty,
       style != "builtin.raw",
       !availableStyles.contains(where: { $0.id == style })
    {
      return false
    }
    switch intent.mode {
    case .dictation:
      return true
    case .translation:
      guard canTranslate else { return false }
      let target = intent.targetLanguage ?? defaultTranslationLanguage
      return !target.isEmpty && (translationTargets.isEmpty || translationTargets.contains(target))
    }
  }
}
