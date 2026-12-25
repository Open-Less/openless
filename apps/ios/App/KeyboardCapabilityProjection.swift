import Foundation
import OpenLessShared

/// Projects value-only voice capabilities from CoreHost provider/style/translation state
/// into `OpenLessShared.KeyboardVoiceCapabilities` for the Keyboard Extension.
/// Never crosses API keys, endpoints, or prompt bodies across the App Group boundary.
nonisolated struct KeyboardCapabilityProjection: Equatable, Sendable {
  nonisolated struct StyleEntry: Equatable, Sendable {
    let id: String
    let name: String
    let enabled: Bool
  }

  let activeProviderID: String
  let activeProviderTitle: String
  let isLocalProvider: Bool
  let canPolish: Bool
  let canTranslate: Bool
  let autoPolishEnabled: Bool
  let activeStylePackID: String?
  let styles: [StyleEntry]
  let translationTargets: [String]
  let defaultTranslationLanguage: String?

  init(
    activeProviderID: String,
    activeProviderTitle: String,
    isLocalProvider: Bool,
    canPolish: Bool,
    canTranslate: Bool,
    autoPolishEnabled: Bool,
    activeStylePackID: String?,
    styles: [StyleEntry],
    translationTargets: [String],
    defaultTranslationLanguage: String? = nil
  ) {
    self.activeProviderID = activeProviderID
    self.activeProviderTitle = activeProviderTitle
    self.isLocalProvider = isLocalProvider
    self.canPolish = canPolish
    self.canTranslate = canTranslate
    self.autoPolishEnabled = autoPolishEnabled
    self.activeStylePackID = activeStylePackID
    self.styles = styles
    self.translationTargets = translationTargets
    self.defaultTranslationLanguage = defaultTranslationLanguage
  }

  func project(now: Date = Date()) -> KeyboardVoiceCapabilities? {
    let providerID = activeProviderID.trimmingCharacters(in: .whitespacesAndNewlines)
    let sanitizedTitle = activeProviderTitle.trimmingCharacters(in: .whitespacesAndNewlines)
    // Preserve disabled/unselected snapshots instead of resurrecting a local engine.
    let providerTitle = providerID.isEmpty ? "" : (sanitizedTitle.isEmpty ? providerID : sanitizedTitle)
    let resolvedIsLocal = providerID.isEmpty ? false : isLocalProvider

    var seenStyleIDs: Set<String> = []
    var availableStyles: [KeyboardStyleOption] = []
    for style in styles where style.enabled {
      guard style.id == "builtin.raw" || canPolish else { continue }
      let cleanID = style.id.trimmingCharacters(in: .whitespacesAndNewlines)
      let cleanName = style.name.trimmingCharacters(in: .whitespacesAndNewlines)
      guard !cleanID.isEmpty, !cleanName.isEmpty, !seenStyleIDs.contains(cleanID) else { continue }
      seenStyleIDs.insert(cleanID)
      availableStyles.append(KeyboardStyleOption(id: cleanID, title: cleanName))
    }

    if !seenStyleIDs.contains("builtin.raw") {
      availableStyles.insert(KeyboardStyleOption(id: "builtin.raw", title: "原文"), at: 0)
    }

    let resolvedActiveStyle: KeyboardStyleOption = {
      if let activeID = activeStylePackID,
         let match = availableStyles.first(where: { $0.id == activeID })
      {
        return match
      }
      return availableStyles.first ?? KeyboardStyleOption(id: "builtin.raw", title: "原文")
    }()

    var seenTargets: Set<String> = []
    let cleanTargets = translationTargets.compactMap { raw -> String? in
      let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
      guard !trimmed.isEmpty, !seenTargets.contains(trimmed) else { return nil }
      seenTargets.insert(trimmed)
      return trimmed
    }

    let defaultTarget: String = {
      if let explicit = defaultTranslationLanguage?.trimmingCharacters(in: .whitespacesAndNewlines),
         !explicit.isEmpty,
         cleanTargets.contains(explicit)
      {
        return explicit
      }
      return cleanTargets.first ?? "English"
    }()

    let capabilities = KeyboardVoiceCapabilities(
      activeProviderID: providerID,
      activeProviderTitle: providerTitle,
      isLocalProvider: resolvedIsLocal,
      canPolish: canPolish,
      canTranslate: canTranslate && !cleanTargets.isEmpty,
      activeStyleID: resolvedActiveStyle.id,
      activeStyleTitle: resolvedActiveStyle.title,
      availableStyles: availableStyles,
      defaultTranslationLanguage: defaultTarget,
      translationTargets: cleanTargets,
      autoPolishEnabled: autoPolishEnabled && canPolish,
      updatedAt: now
    )
    return capabilities.isValid ? capabilities : nil
  }
}
