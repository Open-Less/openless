import Foundation
import OpenLessShared

/// Only public choices cross into the keyboard; never runtime prompts, vaults or endpoints.
struct KeyboardCapabilityProjection: Decodable {
  struct LLM: Decodable {
    let canAttemptPolish: Bool
    let canAttemptHelpWrite: Bool
    let canAttemptTranslation: Bool
  }
  struct Translation: Decodable {
    let targetLanguages: [String]
    let effectiveTargetLanguages: [String]
    let workingLanguages: [String]
  }
  struct Pack: Decodable { let id: String; let name: String; let enabled: Bool }
  struct Library: Decodable {
    let packs: [Pack]
    let activeStylePackId: String?
  }
  let developerMode: Bool
  let llm: LLM
  let translation: Translation
  let activeProviderType: String?
  let activeProviderTitle: String?
  let supportsCloudDirect: Bool?
  let canPolish: Bool?

  init(
    developerMode: Bool,
    llm: LLM,
    translation: Translation,
    activeProviderType: String? = nil,
    activeProviderTitle: String? = nil,
    supportsCloudDirect: Bool? = nil,
    canPolish: Bool? = nil
  ) {
    self.developerMode = developerMode
    self.llm = llm
    self.translation = translation
    self.activeProviderType = activeProviderType
    self.activeProviderTitle = activeProviderTitle
    self.supportsCloudDirect = supportsCloudDirect
    self.canPolish = canPolish
  }

  func project(styles: Library, revision: UUID) -> KeyboardVoiceCapabilities? {
    let canProcess = canPolish ?? llm.canAttemptPolish
    let targets = translation.effectiveTargetLanguages.map { KeyboardVoiceOption(id: $0, title: $0) }
    let choices = styles.packs.filter { $0.enabled && ($0.id == "builtin.raw" || canProcess) }
      .map { KeyboardVoiceOption(id: $0.id, title: $0.name) }
    let resolvedActiveStyle: String? = {
      guard let active = styles.activeStylePackId,
            choices.contains(where: { $0.id == active }) else {
        return choices.contains(where: { $0.id == "builtin.raw" }) ? "builtin.raw" : nil
      }
      return active
    }()
    var value = KeyboardVoiceCapabilities(revision: revision,
      sourceLanguage: SpeechRecognitionDefaults.automaticMixedLanguage,
      translationTargets: targets, styles: choices,
      canTranslate: llm.canAttemptTranslation && !targets.isEmpty,
      canHelpWrite: developerMode && llm.canAttemptHelpWrite,
      styleCatalog: styles.packs.filter(\.enabled).map { KeyboardVoiceOption(id: $0.id, title: $0.name) },
      activeStyleID: resolvedActiveStyle,
      activeProviderType: activeProviderType,
      activeProviderTitle: activeProviderTitle,
      supportsCloudDirect: supportsCloudDirect ?? false,
      canPolish: canProcess)
    value.supportsSpaceVoice = true
    return value.isValid ? value : nil
  }
}
