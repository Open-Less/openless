import Foundation
import Testing
@testable import OpenLessShared

@Suite("Keyboard Domain Policies & Contracts")
struct KeyboardDomainPolicyTests {
  @Test("The live key plane fills the window, scales only the keys and avoids the active fold")
  func keyboardWindowTransitions() throws {
    let keys = OpenLessKeyboardLayouts.build(language: .chinese, needsGlobe: true, voiceButtonPlacement: .bottomRow)
    let hinge = CGRect(x: 454, y: 0, width: 40, height: 669)
    let windows: [(CGFloat, CGFloat)] = [(466, 6.5), (468, 6.5), (669, 8), (951, 10)]
    for (width, margin) in windows {
      let geometry = KeyPlaneGeometry(width: width, hasSideRail: width != 669)
      let rows = keys.rows(for: .normal)
      let height = geometry.scaledKeyPlaneHeight(scale: .standard)
      let first = try #require(geometry.slots(for: rows, height: height).first)
      #expect(first.first?.cap.minX == margin)
      #expect(abs((first.last?.cap.maxX ?? 0) + margin - width) < 0.001)
      #expect(first.first?.hit.minX == 0)
      #expect(first.last?.hit.maxX == width)
      #expect(geometry.totalKeyboardHeight(scale: .standard) - height == 52)
    }
    let divided = KeyPlaneGeometry(width: 951, hasSideRail: true, division: hinge)
    for page in KeyboardPage.allCases {
      let rows = keys.rows(for: page, divided: true)
      let slots = divided.slots(for: rows, height: divided.scaledKeyPlaneHeight(scale: .compact))
      #expect(slots.count == 4)
      for (keys, row) in zip(rows, slots) {
        #expect(keys.count == row.count)
        let seam = try #require(keys.firstIndex { $0.widthUnits == 0 })
        #expect(row[seam - 1].hit.maxX == hinge.minX)
        #expect(row[seam + 1].hit.minX == hinge.maxX)
        #expect(row.last?.hit.maxX == 951)
      }
      let spaces = rows[3].filter { if case .spacebar = $0.type { return true }; return false }
      #expect(spaces.count == 2)
    }

    // Preserve Beta iPhone portrait geometry metrics (SE/mini 375, Standard 393, Pro Max 430)
    // and ensure horizontal Tabletop folds do not split key columns.
    let small = KeyPlaneGeometry(width: 375)
    #expect((small.keyHeight, small.rowPitch, small.bottomInset, small.baseKeyPlaneHeight) == (42, 54, 4, 216))
    let standard = KeyPlaneGeometry(width: 393)
    #expect((standard.keyHeight, standard.rowPitch, standard.bottomInset, standard.baseKeyPlaneHeight) == (43, 54, 3, 216))
    let large = KeyPlaneGeometry(width: 430)
    #expect((large.keyHeight, large.rowPitch, large.bottomInset, large.baseKeyPlaneHeight) == (45, 56, 5.5, 224))
    let tabletop = KeyPlaneGeometry(width: 669, division: CGRect(x: 0, y: 455, width: 669, height: 40))
    #expect(tabletop.division == nil)
    #expect(tabletop.leadingInset == 8 && tabletop.trailingInset == 8)

    let waveform = DictusCapsuleMetrics.waveformWidth(beforeDivisionAt: hinge.minX)
    #expect(DictusCapsuleMetrics.touchWidth == 64)
    #expect(8 + 64 + 10 + waveform + 10 == hinge.minX)
  }

  @Test("AdaptiveSideRailLayout keeps inline header stable while yielding rail chrome on docked keyboard")
  func sideRailDockingPreservesHeader() {
    // Duo cover (466pt, trailing rail) & split-screen (468pt, leading rail)
    for (edge, width) in [(AdaptiveSideRailEdge.trailing, CGFloat(466)), (.leading, CGFloat(468))] {
      let browsing = AdaptiveSideRailLayout(
        sideRailEdge: edge, usableWidth: width, isDockedKeyboardVisible: false
      )
      #expect(browsing.usesSideRail)
      #expect(browsing.activeSideRailEdge == edge)
      #expect(browsing.showsPageActions(inNavigationBar: false))
      #expect(!browsing.showsPageActions(inSideRail: false))
      #expect(browsing.prefersInlineTitleHeader)
      #expect(!browsing.showsInlineSearchCloseButton)

      let docked = AdaptiveSideRailLayout(
        sideRailEdge: edge, usableWidth: width, isDockedKeyboardVisible: true
      )
      // Header hierarchy stays inline so Settings/Vocabulary/History search fields never tear down,
      // while floating rail chrome and Page Action Slot toolbar items yield cleanly.
      #expect(docked.usesSideRail)
      #expect(docked.prefersInlineTitleHeader)
      #expect(docked.activeSideRailEdge == nil)
      #expect(!docked.showsPageActions())
      #expect(!docked.showsPageActions(inNavigationBar: false))
      #expect(docked.showsInlineSearchCloseButton)
    }

    // Duo inner portrait (669pt, no side rail) uses inline header + inline close button regardless of keyboard.
    let innerPortrait = AdaptiveSideRailLayout(
      sideRailEdge: nil, usableWidth: 669, isDockedKeyboardVisible: false
    )
    #expect(!innerPortrait.usesSideRail)
    #expect(innerPortrait.showsPageActions())
    #expect(!innerPortrait.showsPageActions(inNavigationBar: false))
    #expect(innerPortrait.prefersInlineTitleHeader)
    #expect(innerPortrait.showsInlineSearchCloseButton)

    // Standard iPhone portrait (393pt, no side rail) uses native large-title nav bar.
    let standardPhone = AdaptiveSideRailLayout(
      sideRailEdge: nil, usableWidth: 393, isDockedKeyboardVisible: false
    )
    #expect(!standardPhone.usesSideRail)
    #expect(!standardPhone.prefersInlineTitleHeader)
    #expect(standardPhone.showsInlineSearchCloseButton)
    #expect(standardPhone.showsPageActions(inSideRail: false))
    let phoneTyping = AdaptiveSideRailLayout(
      sideRailEdge: nil, usableWidth: 393, isDockedKeyboardVisible: true
    )
    #expect(phoneTyping.showsPageActions())
    #expect(!phoneTyping.showsPageActions(inNavigationBar: false))
  }

  @Test("VoicePhase round-trips all cases including failed(String) and legacy strings")
  func voicePhaseCodable() throws {
    let phases: [VoicePhase] = [.idle, .preparing, .recording, .processing, .inserting, .failed("mic busy")]
    for phase in phases {
      let data = try JSONEncoder().encode(phase)
      let decoded = try JSONDecoder().decode(VoicePhase.self, from: data)
      #expect(decoded == phase)
    }
    let legacy = try JSONDecoder().decode(VoicePhase.self, from: Data("\"starting\"".utf8))
    #expect(legacy == .preparing)
  }

  @Test("VoiceStartDeepLink builds and parses safely; KnownHostAppSchemes excludes state-losing hosts")
  func deepLinkAndHostReturn() throws {
    let sessionID = UUID()
    let link = VoiceStartDeepLink(
      sessionID: sessionID,
      hostBundleID: "com.tencent.xin",
      mode: .translation,
      stylePackID: "style.clean",
      targetLanguage: "English",
      stagedAudioFilename: "sample.pcm"
    )
    let url = try #require(link.makeURL())
    let parsed = try #require(VoiceStartDeepLink.parse(url))
    #expect(parsed == link)

    #expect(KnownHostAppSchemes.returnURL(forHostBundleID: "com.tencent.xin")?.absoluteString == "weixin://")
    #expect(KnownHostAppSchemes.returnURL(forHostBundleID: "com.apple.mobilesafari") == nil)
    #expect(KnownHostAppSchemes.returnURL(forHostBundleID: "com.anthropic.claude") == nil)
  }

  @Test("EnglishPredictionPolicy normalizes contractions, preserves ambiguous words, and matches case")
  func englishPredictionPolicy() {
    #expect(EnglishPredictionPolicy.normalizationSuggestion(for: "im") == "I'm")
    #expect(EnglishPredictionPolicy.normalizationSuggestion(for: "dont") == "don't")

    #expect(
      EnglishPredictionPolicy.autoCorrection(
        for: "dont",
        corrections: [],
        containsPersonalWord: false,
        containsDictionaryWord: false
      ) == "don't"
    )
    // Ambiguous contractions like "cant" or "ill" are never auto-replaced
    #expect(
      EnglishPredictionPolicy.autoCorrection(
        for: "ill",
        corrections: ["I'll"],
        containsPersonalWord: false,
        containsDictionaryWord: false
      ) == nil
    )
    #expect(EnglishPredictionPolicy.matchCase(of: "HE", startsSentence: false, word: "hello") == "HELLO")
    #expect(EnglishPredictionPolicy.matchCase(of: "h", startsSentence: true, word: "hello") == "Hello")
    #expect(EnglishPredictionPolicy.matchCase(of: "i", startsSentence: false, word: "i") == "I")
  }

  @Test("TranscriptAccumulator replaces volatile timestamps while preserving finalized segments")
  func transcriptAccumulator() {
    var acc = TranscriptAccumulator()
    acc.apply(.init(start: 0.0, end: 1.2, text: "ni", isFinal: false))
    #expect(acc.text == "ni")
    acc.apply(.init(start: 0.0, end: 1.5, text: "你好", isFinal: true))
    #expect(acc.text == "你好")
    // Stale volatile inside finalized range must be ignored
    acc.apply(.init(start: 0.2, end: 1.0, text: "wrong", isFinal: false))
    #expect(acc.text == "你好")
    acc.apply(.init(start: 1.5, end: 2.8, text: "世界", isFinal: false))
    #expect(acc.text == "你好世界")
  }

  @Test("KeyboardUndoRecord verifies matching document and context hashes")
  func undoRecordSafety() throws {
    let target = InputTarget(documentIdentifier: "doc-42")
    let now = Date()
    let undo = try #require(
      KeyboardUndoRecord(
        target: target,
        insertedText: "Hello world",
        beforeContextAfterInsertion: "Say: Hello world",
        afterContextAfterInsertion: "!",
        createdAt: now
      )
    )
    #expect(undo.characterCount == 11)
    #expect(
      undo.matches(
        target: target,
        beforeContext: "Say: Hello world",
        afterContext: "!",
        selectedText: nil,
        now: now.addingTimeInterval(5)
      )
    )
    #expect(
      !undo.matches(
        target: target,
        beforeContext: "Say: Hello world edited",
        afterContext: "!",
        selectedText: nil,
        now: now.addingTimeInterval(5)
      )
    )
    #expect(
      !undo.matches(
        target: target,
        beforeContext: "Say: Hello world",
        afterContext: "!",
        selectedText: nil,
        now: now.addingTimeInterval(60)
      )
    )
  }

  @Test("VocabularySnapshot validates integrity and rejects duplicates or control chars")
  func vocabularySnapshotValidation() throws {
    let valid = VocabularySnapshot(
      generation: 3,
      entries: [
        ConfirmedVocabularyEntry(id: "1", phrase: "OpenLess", confirmationGeneration: 1),
        ConfirmedVocabularyEntry(id: "2", phrase: "雾凇拼音", confirmationGeneration: 3),
      ]
    )
    try valid.validate()
    #expect(valid.words == ["OpenLess", "雾凇拼音"])

    let badControl = VocabularySnapshot(
      generation: 1,
      entries: [ConfirmedVocabularyEntry(id: "1", phrase: "bad\nword", confirmationGeneration: 1)]
    )
    #expect(throws: VocabularyValidation.invalid) {
      try badControl.validate()
    }
  }

  @Test("InterfacePreferences and VoiceGesture behave deterministically")
  func interfaceAndGesturePolicies() {
    #expect(AppLanguage.system.resourceLanguage(preferredLanguages: ["zh-Hans-CN"]) == "zh-Hans")
    #expect(AppLanguage.system.resourceLanguage(preferredLanguages: ["zh-Hant-TW"]) == "zh-Hans")
    #expect(AppLanguage.system.resourceLanguage(preferredLanguages: ["zh-HK"]) == "zh-Hans")
    #expect(AppLanguage.system.resourceLanguage(preferredLanguages: ["zh-SG"]) == "zh-Hans")
    #expect(
      AppLanguage.system.resourceLanguage(
        preferredLanguages: ["zh-Hans-CN", "en-CN"],
        currentLocale: Locale(identifier: "en_CN")
      ) == "zh-Hans"
    )
    #expect(AppLanguage.system.resourceLanguage(preferredLanguages: ["en-US"]) == "en")
    #expect(
      AppLanguage.system.resourceLanguage(
        preferredLanguages: ["fr-FR"],
        currentLocale: Locale(identifier: "en_US")
      ) == "en"
    )
    #expect(
      AppLanguage.system.resourceLanguage(
        preferredLanguages: ["fr-FR"],
        currentLocale: Locale(identifier: "zh_CN")
      ) == "zh-Hans"
    )

    #expect(
      AppLanguage.system.resolvedLocale(preferredLanguages: ["zh-Hant-TW"]).identifier == "zh-Hans"
    )
    #expect(
      AppLanguage.system.resolvedLocale(preferredLanguages: ["zh-HK"]).identifier == "zh-Hans"
    )
    #expect(
      AppLanguage.system.resolvedLocale(preferredLanguages: ["zh-Hans-CN"]).identifier == "zh-Hans"
    )
    #expect(
      AppLanguage.system.resolvedLocale(preferredLanguages: ["en-US"]).identifier == "en"
    )
    #expect(AppLanguage.system.locale.identifier == AppLanguage.system.resourceLanguage())

    var gesture = VoiceGesture()
    gesture.down(at: 10.0, phase: .idle)
    #expect(gesture.tick(at: 10.1) == nil)
    #expect(gesture.tick(at: 10.35) == .start)
    #expect(gesture.up(phase: .recording, inside: true) == .stop)

    gesture.down(at: 20.0, phase: .idle)
    #expect(gesture.up(phase: .idle, inside: true) == .start)

    #expect(VoiceWaveform.amplitude(rms: 0) == 0)
    #expect(VoiceWaveform.amplitude(rms: 0.25) > 0.5)
    #expect(VoiceWaveform.formatTimer(seconds: 65) == "01:05")
  }

  @Test("TranslationLanguageDisplay localizes codes and aliases in Chinese and English")
  func translationLanguageDisplayNames() {
    #expect(TranslationLanguageDisplay.displayName(for: "en", language: .zhHans) == "英语")
    #expect(TranslationLanguageDisplay.displayName(for: "English", language: .zhHans) == "英语")
    #expect(TranslationLanguageDisplay.displayName(for: "zh-Hans", language: .zhHans) == "简体中文")
    #expect(TranslationLanguageDisplay.displayName(for: "zh", language: .zhHans) == "简体中文")
    #expect(TranslationLanguageDisplay.displayName(for: "Chinese", language: .zhHans) == "简体中文")
    #expect(TranslationLanguageDisplay.displayName(for: "Simplified Chinese", language: .zhHans) == "简体中文")
    #expect(TranslationLanguageDisplay.displayName(for: "zh-Hant", language: .zhHans) == "繁体中文")
    #expect(TranslationLanguageDisplay.displayName(for: "Traditional Chinese", language: .zhHans) == "繁体中文")
    #expect(TranslationLanguageDisplay.displayName(for: "ja", language: .zhHans) == "日语")
    #expect(TranslationLanguageDisplay.displayName(for: "日本語", language: .zhHans) == "日语")
    #expect(TranslationLanguageDisplay.displayName(for: "ko", language: .zhHans) == "韩语")
    #expect(TranslationLanguageDisplay.displayName(for: "한국어", language: .zhHans) == "韩语")
    #expect(TranslationLanguageDisplay.displayName(for: "fr", language: .zhHans) == "法语")
    #expect(TranslationLanguageDisplay.displayName(for: "Français", language: .zhHans) == "法语")
    #expect(TranslationLanguageDisplay.displayName(for: "de", language: .zhHans) == "德语")
    #expect(TranslationLanguageDisplay.displayName(for: "Deutsch", language: .zhHans) == "德语")
    #expect(TranslationLanguageDisplay.displayName(for: "es", language: .zhHans) == "西班牙语")
    #expect(TranslationLanguageDisplay.displayName(for: "Español", language: .zhHans) == "西班牙语")
    #expect(TranslationLanguageDisplay.displayName(for: "pt", language: .zhHans) == "葡萄牙语")
    #expect(TranslationLanguageDisplay.displayName(for: "Português", language: .zhHans) == "葡萄牙语")
    #expect(TranslationLanguageDisplay.displayName(for: "ru", language: .zhHans) == "俄语")
    #expect(TranslationLanguageDisplay.displayName(for: "Русский", language: .zhHans) == "俄语")
    #expect(TranslationLanguageDisplay.displayName(for: "it", language: .zhHans) == "意大利语")
    #expect(TranslationLanguageDisplay.displayName(for: "Italiano", language: .zhHans) == "意大利语")
    #expect(TranslationLanguageDisplay.displayName(for: "ar", language: .zhHans) == "阿拉伯语")
    #expect(TranslationLanguageDisplay.displayName(for: "th", language: .zhHans) == "泰语")
    #expect(TranslationLanguageDisplay.displayName(for: "vi", language: .zhHans) == "越南语")
    #expect(TranslationLanguageDisplay.displayName(for: "auto", language: .zhHans) == "中英混合自动识别")
    #expect(TranslationLanguageDisplay.displayName(for: "Raw", language: .zhHans) == "原文")

    #expect(TranslationLanguageDisplay.displayName(for: "en", language: .en) == "English")
    #expect(TranslationLanguageDisplay.displayName(for: "zh-Hans", language: .en) == "Chinese (Simplified)")
    #expect(TranslationLanguageDisplay.displayName(for: "zh-Hant", language: .en) == "Chinese (Traditional)")
    #expect(TranslationLanguageDisplay.displayName(for: "ja", language: .en) == "Japanese")
    #expect(TranslationLanguageDisplay.displayName(for: "ko", language: .en) == "Korean")
    #expect(TranslationLanguageDisplay.displayName(for: "fr", language: .en) == "French")
    #expect(TranslationLanguageDisplay.displayName(for: "de", language: .en) == "German")
    #expect(TranslationLanguageDisplay.displayName(for: "es", language: .en) == "Spanish")
    #expect(TranslationLanguageDisplay.displayName(for: "pt", language: .en) == "Portuguese")
    #expect(TranslationLanguageDisplay.displayName(for: "ru", language: .en) == "Russian")
    #expect(TranslationLanguageDisplay.displayName(for: "it", language: .en) == "Italian")
    #expect(TranslationLanguageDisplay.displayName(for: "ar", language: .en) == "Arabic")
    #expect(TranslationLanguageDisplay.displayName(for: "th", language: .en) == "Thai")
    #expect(TranslationLanguageDisplay.displayName(for: "vi", language: .en) == "Vietnamese")
    #expect(TranslationLanguageDisplay.displayName(for: "Raw", language: .en) == "Raw")
    #expect(TranslationLanguageDisplay.displayName(for: "CustomLang", language: .zhHans) == "CustomLang")

    // System language resolves cleanly according to preferredLanguages
    #expect(
      TranslationLanguageDisplay.displayName(
        for: "English",
        language: .system,
        preferredLanguages: ["zh-Hant-HK"]
      ) == "英语"
    )
    #expect(
      TranslationLanguageDisplay.displayName(
        for: "ja",
        language: .system,
        preferredLanguages: ["en-US"]
      ) == "Japanese"
    )

    // Default local capabilities use Chinese "原文" while preserving builtin.raw ID
    let caps = KeyboardVoiceCapabilities.defaultLocal
    #expect(caps.activeStyleID == "builtin.raw")
    #expect(caps.activeStyleTitle == "原文")
    #expect(caps.availableStyles.first?.title == "原文")
  }

  @Test("KeyboardStyleSelection persists style, active mode, translation target, and resolves effective style")
  func styleAndModePersistenceRoundTrip() throws {
    let suiteName = "app.openless.ios.test.style.\(UUID().uuidString)"
    let defaults = try #require(UserDefaults(suiteName: suiteName))
    defer { defaults.removePersistentDomain(forName: suiteName) }

    let savedState = KeyboardStyleSelection.State(
      selectedStyleID: "custom.doubao",
      explicitRaw: false,
      lastSyncedAppStyleID: "builtin.light"
    )
    KeyboardStyleSelection.saveState(savedState, to: defaults)
    KeyboardStyleSelection.saveMode(.translation, to: defaults)
    KeyboardStyleSelection.saveTranslationTarget("en", to: defaults)

    #expect(KeyboardStyleSelection.loadState(from: defaults) == savedState)
    #expect(KeyboardStyleSelection.loadMode(from: defaults) == .translation)
    #expect(KeyboardStyleSelection.loadTranslationTarget(from: defaults) == "en")

    let caps = KeyboardVoiceCapabilities(
      activeProviderID: "volc",
      activeProviderTitle: "豆包",
      isLocalProvider: false,
      canPolish: true,
      canTranslate: true,
      activeStyleID: "builtin.light",
      activeStyleTitle: "轻松整理",
      availableStyles: [
        .init(id: "builtin.raw", title: "原文"),
        .init(id: "builtin.light", title: "轻松整理"),
        .init(id: "custom.doubao", title: "豆包润色"),
      ],
      defaultTranslationLanguage: "en",
      translationTargets: ["en", "ja"],
      autoPolishEnabled: true
    )
    let resolved = KeyboardStyleSelection.resolveEffectiveStyle(state: savedState, capabilities: caps)
    #expect(resolved.id == "custom.doubao")
    #expect(resolved.title == "豆包润色")

    let override = KeyboardSelectionOverride(mode: .translation, stylePackID: "custom.doubao", targetLanguage: "English")
    let decoded = try JSONDecoder().decode(KeyboardSelectionOverride.self, from: JSONEncoder().encode(override))
    #expect(decoded.id == override.id)
    #expect(decoded.mode == .translation)
    #expect(decoded.stylePackID == "custom.doubao")
    #expect(decoded.targetLanguage == "English")

    // Legacy payload without `id` still decodes cleanly.
    let legacyJSON = #"{"mode":"dictation","stylePackID":"builtin.light","updatedAt":1000}"#.data(using: .utf8)!
    let legacyDecoded = try JSONDecoder().decode(KeyboardSelectionOverride.self, from: legacyJSON)
    #expect(legacyDecoded.mode == .dictation)
    #expect(legacyDecoded.stylePackID == "builtin.light")

    // Default translation targets use canonical "简体中文" (never legacy "中文").
    #expect(KeyboardVoiceCapabilities.defaultLocal.translationTargets.contains("简体中文"))
    #expect(!KeyboardVoiceCapabilities.defaultLocal.translationTargets.contains("中文"))
  }

  @Test("Disabled capabilities snapshot stays valid, rejects intents, and forbids mismatched flags")
  func disabledCapabilitiesContract() throws {
    let disabled = KeyboardVoiceCapabilities(
      activeProviderID: "",
      activeProviderTitle: "",
      isLocalProvider: false,
      canPolish: false,
      canTranslate: false,
      activeStyleID: "builtin.raw",
      activeStyleTitle: "原文",
      availableStyles: [.init(id: "builtin.raw", title: "原文")],
      defaultTranslationLanguage: "English",
      translationTargets: ["English"],
      autoPolishEnabled: false
    )
    #expect(disabled.isValid)
    #expect(!disabled.hasActiveProvider)
    #expect(!disabled.allows(KeyboardVoiceIntent(mode: .dictation)))

    let decoded = try JSONDecoder().decode(KeyboardVoiceCapabilities.self, from: JSONEncoder().encode(disabled))
    #expect(decoded.activeProviderID == "")
    #expect(decoded.activeProviderTitle == "")
    #expect(!decoded.isLocalProvider)
    #expect(decoded.isValid)

    let badTitle = KeyboardVoiceCapabilities(
      activeProviderID: "",
      activeProviderTitle: "Apple",
      isLocalProvider: false,
      canPolish: false,
      canTranslate: false,
      activeStyleID: "builtin.raw",
      activeStyleTitle: "原文",
      availableStyles: [.init(id: "builtin.raw", title: "原文")],
      defaultTranslationLanguage: "English",
      translationTargets: ["English"],
      autoPolishEnabled: false
    )
    #expect(!badTitle.isValid)

    let badLocal = KeyboardVoiceCapabilities(
      activeProviderID: "",
      activeProviderTitle: "",
      isLocalProvider: true,
      canPolish: false,
      canTranslate: false,
      activeStyleID: "builtin.raw",
      activeStyleTitle: "原文",
      availableStyles: [.init(id: "builtin.raw", title: "原文")],
      defaultTranslationLanguage: "English",
      translationTargets: ["English"],
      autoPolishEnabled: false
    )
    #expect(!badLocal.isValid)
  }
}
