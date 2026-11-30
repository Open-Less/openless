import Foundation

/// The same replacement policy is used for keyboard predictions and their offline tests.
public enum EnglishPredictionPolicy {
  nonisolated private static let normalizations = [
    "im": "I'm", "dont": "don't", "cant": "can't", "wont": "won't",
    "didnt": "didn't", "isnt": "isn't", "arent": "aren't", "wasnt": "wasn't",
    "werent": "weren't", "hasnt": "hasn't", "havent": "haven't", "couldnt": "couldn't",
    "wouldnt": "wouldn't", "shouldnt": "shouldn't", "ive": "I've", "id": "I'd",
    "ill": "I'll", "youre": "you're", "youve": "you've", "youll": "you'll",
    "theyre": "they're", "theyve": "they've", "weve": "we've", "thats": "that's",
    "whats": "what's", "hes": "he's", "shes": "she's", "lets": "let's",
    "teh": "the", "recieve": "receive", "seperate": "separate",
  ]
  nonisolated private static let ambiguousContractions: Set<String> = ["cant", "wont", "id", "ill", "lets"]

  nonisolated public static func normalizationSuggestion(for key: String) -> String? { normalizations[key] }

  nonisolated public static func normalized(_ word: String) -> String {
    word.replacingOccurrences(of: "’", with: "'")
      .folding(options: [.caseInsensitive, .diacriticInsensitive], locale: Locale(identifier: "en_US"))
  }

  nonisolated public static func isWordCharacter(_ character: Character) -> Bool {
    character == "'" || character == "’" || character.isLetter && character.unicodeScalars.allSatisfy {
      $0.isASCII || (0x00c0...0x024f).contains($0.value) || (0x0300...0x036f).contains($0.value)
    }
  }

  /// The caller supplies dictionary membership and guesses for a misspelled word.
  nonisolated public static func autoCorrection(for word: String, corrections: [String],
    containsPersonalWord: Bool, containsDictionaryWord: Bool) -> String? {
    let key = normalized(word)
    guard (2...32).contains(key.count), word != word.uppercased(),
      key == word.lowercased(), !ambiguousContractions.contains(key),
      !containsPersonalWord, !containsDictionaryWord else { return nil }
    return normalizations[key] ?? corrections.prefix(4).first {
      !$0.isEmpty && $0.utf8.count <= 64 && $0.allSatisfy(isWordCharacter) && normalized($0) != key
    }
  }

  nonisolated public static func matchCase(of prefix: String, startsSentence: Bool, word: String) -> String {
    if prefix.count > 1 && prefix == prefix.uppercased() { return word.uppercased() }
    if startsSentence || prefix.first?.isUppercase == true {
      return word.prefix(1).uppercased() + word.dropFirst()
    }
    return word == "i" ? "I" : word
  }
}
