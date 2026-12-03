import Foundation
import OpenLessShared
import Testing
@testable import OpenLess

@MainActor struct KeyboardCapabilityProjectionTests {
  @Test func onlyImplementedConfiguredChoicesReachKeyboardAndSourceIsNotUILocale() throws {
    let styles = try JSONDecoder().decode(KeyboardCapabilityProjection.Library.self, from: Data("""
      {"packs":[{"id":"builtin.raw","name":"原文","enabled":true},{"id":"builtin.light","name":"简洁","enabled":true},{"id":"hidden","name":"Disabled","enabled":false}]}
      """.utf8))
    for enabled in [false, true] {
      let source = try JSONDecoder().decode(KeyboardCapabilityProjection.self, from: Data("""
        {"developerMode":\(enabled),"llm":{"canAttemptPolish":\(enabled),"canAttemptHelpWrite":\(enabled),"canAttemptTranslation":\(enabled)},"translation":{"targetLanguages":["English","日本語"],"effectiveTargetLanguages":["日本語"],"workingLanguages":["English"]}}
        """.utf8))
      let revision = UUID()
      let snapshot = try #require(source.project(styles: styles, revision: revision))
      #expect(snapshot.revision == revision)
      #expect(snapshot.sourceLanguage == SpeechRecognitionDefaults.automaticMixedLanguage)
      #expect(snapshot.translationTargets.map(\.id) == ["日本語"])
      #expect(snapshot.styles.map(\.id) == (enabled ? ["builtin.raw", "builtin.light"] : ["builtin.raw"]))
      #expect(snapshot.styleCatalog?.map(\.id) == ["builtin.raw", "builtin.light"])
      #expect(snapshot.allows(KeyboardVoiceIntent(stylePackID: "builtin.light")) == enabled)
      #expect(snapshot.canTranslate == enabled)
      #expect(snapshot.canHelpWrite == enabled)
      #expect(!snapshot.allows(KeyboardVoiceIntent(kind: .helpWrite, stylePackID: "builtin.light")))
    }
  }

  @Test func projectsActiveStyleWhenProcessableAndClampsWithoutCapability() throws {
    let data = Data("""
    {"packs":[{"id":"builtin.raw","name":"原文","enabled":true},{"id":"builtin.formal","name":"正式书面","enabled":true}],"activeStylePackId":"builtin.formal"}
    """.utf8)
    let library = try JSONDecoder().decode(KeyboardCapabilityProjection.Library.self, from: data)
    let readyInOrdinaryMode = try #require(KeyboardCapabilityProjection(
      developerMode: false,
      llm: .init(canAttemptPolish: true, canAttemptHelpWrite: true, canAttemptTranslation: true),
      translation: .init(targetLanguages: ["English"], effectiveTargetLanguages: ["English"], workingLanguages: [])
    ).project(styles: library, revision: UUID()))
    #expect(readyInOrdinaryMode.activeStyleID == "builtin.formal")
    #expect(readyInOrdinaryMode.canPolish)
    #expect(readyInOrdinaryMode.canTranslate)
    #expect(!readyInOrdinaryMode.canHelpWrite)

    let unready = try #require(KeyboardCapabilityProjection(
      developerMode: true,
      llm: .init(canAttemptPolish: false, canAttemptHelpWrite: false, canAttemptTranslation: false),
      translation: .init(targetLanguages: ["English"], effectiveTargetLanguages: ["English"], workingLanguages: [])
    ).project(styles: library, revision: UUID()))
    #expect(unready.activeStyleID == "builtin.raw")
    #expect(!unready.canPolish)
  }
}
