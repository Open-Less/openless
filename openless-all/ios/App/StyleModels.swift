import Foundation
import OpenLessShared

nonisolated struct InstalledStyle: Codable, Identifiable, Equatable, Hashable, Sendable {
  let id: String
  let name: String
  let description: String
  let author: String?
  let version: String
  let kind: String
  let baseMode: String
  let prompt: String
  let selectionPrompt: String
  let voiceEditPrompt: String
  let tags: [String]
  let enabled: Bool
  let active: Bool
  let recommendedModel: String?
  let originPackId: String?
  let originAuthorLogin: String?

  var isRaw: Bool { id == "builtin.raw" }
  var canRemove: Bool { kind == "imported" || (!isRaw && !id.hasPrefix("builtin.")) }

  private enum CodingKeys: String, CodingKey {
    case id, name, description, author, version, kind, baseMode
    case prompt, selectionPrompt, voiceEditPrompt, tags
    case enabled, active, recommendedModel, originPackId, originAuthorLogin
  }

  init(
    id: String,
    name: String,
    description: String = "",
    author: String? = nil,
    version: String = "1.0.0",
    kind: String = "builtin",
    baseMode: String = "light",
    prompt: String = "",
    selectionPrompt: String = "",
    voiceEditPrompt: String = "",
    tags: [String] = [],
    enabled: Bool = true,
    active: Bool = false,
    recommendedModel: String? = nil,
    originPackId: String? = nil,
    originAuthorLogin: String? = nil
  ) {
    self.id = id
    self.name = name
    self.description = description
    self.author = author
    self.version = version
    self.kind = kind
    self.baseMode = baseMode
    self.prompt = prompt
    self.selectionPrompt = selectionPrompt
    self.voiceEditPrompt = voiceEditPrompt
    self.tags = tags
    self.enabled = enabled
    self.active = active
    self.recommendedModel = recommendedModel
    self.originPackId = originPackId
    self.originAuthorLogin = originAuthorLogin
  }

  init(from decoder: any Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    self.id = try container.decode(String.self, forKey: .id)
    self.name = try container.decode(String.self, forKey: .name)
    self.description = (try? container.decodeIfPresent(String.self, forKey: .description)) ?? ""
    self.author = try? container.decodeIfPresent(String.self, forKey: .author)
    self.version = (try? container.decodeIfPresent(String.self, forKey: .version)) ?? "1.0.0"
    self.kind = (try? container.decodeIfPresent(String.self, forKey: .kind)) ?? "builtin"
    self.baseMode = (try? container.decodeIfPresent(String.self, forKey: .baseMode)) ?? "light"
    self.prompt = (try? container.decodeIfPresent(String.self, forKey: .prompt)) ?? ""
    self.selectionPrompt = (try? container.decodeIfPresent(String.self, forKey: .selectionPrompt)) ?? ""
    self.voiceEditPrompt = (try? container.decodeIfPresent(String.self, forKey: .voiceEditPrompt)) ?? ""
    self.tags = (try? container.decodeIfPresent([String].self, forKey: .tags)) ?? []
    self.enabled = (try? container.decodeIfPresent(Bool.self, forKey: .enabled)) ?? true
    self.active = (try? container.decodeIfPresent(Bool.self, forKey: .active)) ?? false
    self.recommendedModel = try? container.decodeIfPresent(String.self, forKey: .recommendedModel)
    self.originPackId = try? container.decodeIfPresent(String.self, forKey: .originPackId)
    self.originAuthorLogin = try? container.decodeIfPresent(String.self, forKey: .originAuthorLogin)
  }

  func replacing(enabled: Bool? = nil, active: Bool? = nil) -> InstalledStyle {
    InstalledStyle(
      id: id,
      name: name,
      description: description,
      author: author,
      version: version,
      kind: kind,
      baseMode: baseMode,
      prompt: prompt,
      selectionPrompt: selectionPrompt,
      voiceEditPrompt: voiceEditPrompt,
      tags: tags,
      enabled: enabled ?? self.enabled,
      active: active ?? self.active,
      recommendedModel: recommendedModel,
      originPackId: originPackId,
      originAuthorLogin: originAuthorLogin
    )
  }
}

nonisolated struct StyleArchivePolicy: Codable, Equatable, Sendable {
  let format: String
  let maxCompressedBytes: Int
  let stagingDirectory: String

  init(format: String = "zip", maxCompressedBytes: Int = 512 * 1024, stagingDirectory: String = "") {
    self.format = format
    self.maxCompressedBytes = maxCompressedBytes
    self.stagingDirectory = stagingDirectory
  }
}

nonisolated struct StyleLibrarySnapshot: Codable, Equatable, Sendable {
  let packs: [InstalledStyle]
  let activeStylePackId: String
  let archive: StyleArchivePolicy
  let editorSupported: Bool
  let updateSupported: Bool
  let repeatImportBehavior: String

  init(
    packs: [InstalledStyle],
    activeStylePackId: String,
    archive: StyleArchivePolicy = StyleArchivePolicy(),
    editorSupported: Bool = false,
    updateSupported: Bool = false,
    repeatImportBehavior: String = "copy"
  ) {
    self.packs = packs
    self.activeStylePackId = activeStylePackId
    self.archive = archive
    self.editorSupported = editorSupported
    self.updateSupported = updateSupported
    self.repeatImportBehavior = repeatImportBehavior
  }

  func replacing(packs: [InstalledStyle], activeStylePackId: String? = nil) -> StyleLibrarySnapshot {
    StyleLibrarySnapshot(
      packs: packs,
      activeStylePackId: activeStylePackId ?? self.activeStylePackId,
      archive: archive,
      editorSupported: editorSupported,
      updateSupported: updateSupported,
      repeatImportBehavior: repeatImportBehavior
    )
  }
}

nonisolated struct StyleDetail: Decodable, Sendable {
  nonisolated struct Pack: Decodable, Sendable {
    nonisolated struct Example: Decodable, Sendable {
      let title: String?
      let input: String
      let output: String
    }
    let id: String
    let name: String
    let description: String
    let author: String?
    let version: String
    let baseMode: String
    let prompt: String
    let selectionPrompt: String
    let voiceEditPrompt: String
    let examples: [Example]
    let tags: [String]
    let recommendedModel: String?
    let compatibleAppVersion: String?
  }

  nonisolated struct Runtime: Decodable, Sendable {
    let packPrompt: String
    let singleTurnPrompt: String
    let multiTurnPrompt: String
    let workingLanguages: [String]
    let previewOmitsFrontApp: Bool
  }

  let pack: Pack
  let runtime: Runtime
}

nonisolated struct StyleCapabilities: Codable, Equatable, Sendable {
  nonisolated struct LLM: Codable, Equatable, Sendable {
    let enabled: Bool
    let configured: Bool
    let providerSupported: Bool
    let providerType: String?
    let model: String
    let availability: String
    let canAttemptPolish: Bool
    let providerConfiguredAndEnabled: Bool?
    let canAttemptTranslation: Bool
    let verification: String
    let modelAvailability: String
    let entitlement: String

    var configurationDescription: String {
      switch availability {
      case "disabled": "尚未开启"
      case "requiresTraditionalPipeline": "使用音频模型"
      case "missingConfiguration": "尚未设置"
      case "unsupportedProvider": "暂不可用"
      case "configuredNotVerified": "已设置"
      default: "暂不可用"
      }
    }
  }

  let developerMode: Bool
  let pipelineMode: String
  let llm: LLM

  func canActivate(_ style: InstalledStyle) -> Bool { style.isRaw || llm.canAttemptPolish || developerMode }
  func canChangeEnabled(_ style: InstalledStyle) -> Bool { developerMode || !style.isRaw }
}

nonisolated struct MarketStyle: Codable, Identifiable, Hashable, Sendable {
  let id: String
  let name: String
  let description: String
  let authorLogin: String
  let version: String
  let baseMode: String
  let tags: [String]
  let likeCount: Int
  let downloadCount: Int
  let originPackId: String?
  let originAuthorLogin: String?
  let liked: Bool?

  init(
    id: String,
    name: String,
    description: String = "",
    authorLogin: String = "",
    version: String = "1.0.0",
    baseMode: String = "polish",
    tags: [String] = [],
    likeCount: Int = 0,
    downloadCount: Int = 0,
    originPackId: String? = nil,
    originAuthorLogin: String? = nil,
    liked: Bool? = nil
  ) {
    self.id = id
    self.name = name
    self.description = description
    self.authorLogin = authorLogin
    self.version = version
    self.baseMode = baseMode
    self.tags = tags
    self.likeCount = likeCount
    self.downloadCount = downloadCount
    self.originPackId = originPackId
    self.originAuthorLogin = originAuthorLogin
    self.liked = liked
  }
}

nonisolated struct MarketStyleDetail: Decodable, Sendable {
  let summary: MarketStyle
  let prompt: String
  let state: String

  private enum CodingKeys: String, CodingKey { case prompt, state }

  init(summary: MarketStyle, prompt: String, state: String) {
    self.summary = summary
    self.prompt = prompt
    self.state = state
  }

  init(from decoder: any Decoder) throws {
    summary = try MarketStyle(from: decoder)
    let container = try decoder.container(keyedBy: CodingKeys.self)
    prompt = (try? container.decode(String.self, forKey: .prompt)) ?? ""
    state = (try? container.decode(String.self, forKey: .state)) ?? "published"
  }
}

nonisolated struct StyleTranslationConfiguration: Codable, Equatable, Sendable {
  nonisolated struct Language: Codable, Identifiable, Equatable, Hashable, Sendable {
    let code: String
    let nativeName: String
    var id: String { code }
  }

  let catalog: [Language]
  let targetLanguage: String
  let targetLanguages: [String]?
  let workingLanguages: [String]
  let maxTargets: Int
  let multipleTargetsSupported: Bool
  let targetOrderingSupported: Bool
  let providerLanguageSupport: String
  let effective: Bool

  var orderedTargets: [String] {
    if let targetLanguages, !targetLanguages.isEmpty { return targetLanguages }
    return targetLanguage.isEmpty ? [] : [targetLanguage]
  }

  init(
    catalog: [Language] = Self.defaultCatalog,
    targetLanguage: String = "English",
    targetLanguages: [String]? = ["English"],
    workingLanguages: [String] = ["简体中文", "English"],
    maxTargets: Int = 8,
    multipleTargetsSupported: Bool = true,
    targetOrderingSupported: Bool = true,
    providerLanguageSupport: String = "catalog",
    effective: Bool = true
  ) {
    self.catalog = catalog
    self.targetLanguage = targetLanguage
    self.targetLanguages = targetLanguages
    self.workingLanguages = workingLanguages
    self.maxTargets = maxTargets
    self.multipleTargetsSupported = multipleTargetsSupported
    self.targetOrderingSupported = targetOrderingSupported
    self.providerLanguageSupport = providerLanguageSupport
    self.effective = effective
  }

  func replacing(orderedTargets: [String], targetLanguage: String? = nil) -> StyleTranslationConfiguration {
    let nextDefault: String
    if let targetLanguage {
      nextDefault = targetLanguage
    } else if orderedTargets.contains(self.targetLanguage) {
      nextDefault = self.targetLanguage
    } else {
      nextDefault = orderedTargets.first ?? ""
    }
    return StyleTranslationConfiguration(
      catalog: catalog,
      targetLanguage: nextDefault,
      targetLanguages: orderedTargets,
      workingLanguages: workingLanguages,
      maxTargets: maxTargets,
      multipleTargetsSupported: multipleTargetsSupported,
      targetOrderingSupported: targetOrderingSupported,
      providerLanguageSupport: providerLanguageSupport,
      effective: effective
    )
  }

  func displayName(for code: String, language: AppLanguage = .zhHans) -> String {
    let trimmed = code.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty else { return code }
    if let known = TranslationLanguageDisplay.knownDisplayName(for: trimmed, language: language) {
      return known
    }
    if let entry = catalog.first(where: {
      $0.code.caseInsensitiveCompare(trimmed) == .orderedSame
        || $0.nativeName.caseInsensitiveCompare(trimmed) == .orderedSame
    }) {
      return TranslationLanguageDisplay.knownDisplayName(for: entry.code, language: language)
        ?? TranslationLanguageDisplay.knownDisplayName(for: entry.nativeName, language: language)
        ?? entry.nativeName
    }
    return trimmed
  }

  /// Canonical catalog fallback matching `openless-core/contract/language-catalog.json` native names.
  static let defaultCatalog: [Language] = [
    Language(code: "en", nativeName: "English"),
    Language(code: "zh-Hans", nativeName: "简体中文"),
    Language(code: "zh-Hant", nativeName: "繁体中文"),
    Language(code: "ja", nativeName: "日本語"),
    Language(code: "ko", nativeName: "한국어"),
    Language(code: "fr", nativeName: "Français"),
    Language(code: "de", nativeName: "Deutsch"),
    Language(code: "es", nativeName: "Español"),
    Language(code: "pt", nativeName: "Português"),
    Language(code: "ru", nativeName: "Русский"),
  ]
}
