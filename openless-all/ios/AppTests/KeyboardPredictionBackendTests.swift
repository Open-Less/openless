import OpenLessShared
import Testing

struct KeyboardPredictionBackendTests {
  @Test func contractionSuggestionsPreservePronounAndSentenceCase() {
    #expect(EnglishPredictionPolicy.normalizationSuggestion(for: "im") == "I'm")
    #expect(EnglishPredictionPolicy.normalizationSuggestion(for: "cant") == "can't")
    #expect(EnglishPredictionPolicy.normalizationSuggestion(for: "recieve") == "receive")
    #expect(EnglishPredictionPolicy.matchCase(of: "dont", startsSentence: true, word: "don't") == "Don't")
  }

  @Test func personalEntriesAndDictionaryWordsTakePrecedenceOverReplacement() {
    func correction(_ word: String, personal: Bool = false, dictionary: Bool = false) -> String? {
      EnglishPredictionPolicy.autoCorrection(for: word, corrections: ["hello"],
        containsPersonalWord: personal, containsDictionaryWord: dictionary)
    }
    #expect(correction("dont") == "don't")
    #expect(correction("dont", personal: true) == nil)
    #expect(correction("cant") == nil)
    #expect(correction("open", dictionary: true) == nil)
    #expect(correction("helo") == "hello")
    #expect(correction("HELO") == nil)
  }
}
