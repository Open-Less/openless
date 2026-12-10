import Foundation
import OpenLessAdapters
import OpenLessDomain

@MainActor
final class KeyboardPredictions: PredictionPort {
    let english = EnglishPrediction(lexicon: Bundle.main.url(forResource: "lexicon", withExtension: "sqlite3", subdirectory: "Prediction"))
    private lazy var pinyin: OLRimeSession? = {
        guard let resources = Bundle.main.url(forResource: "Rime", withExtension: nil),
              let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first else { return nil }
        let userDirectory = support.appending(path: "Rime", directoryHint: .isDirectory)
        do {
            return try OLRimeSession(sharedDataPath: resources.path, userDataPath: userDirectory.path)
        } catch {
            NSLog("Rime initialization failed: %@", error.localizedDescription)
            return nil
        }
    }()

    func englishCandidates(before context: String, prefix: String) -> [String] {
        english.candidates(before: context)
    }

    func candidates(for prefix: String, language: TypingLanguage) -> [String] {
        guard language == .pinyin, (1...64).contains(prefix.utf8.count),
              prefix.utf8.allSatisfy({ (97...122).contains($0) }), let pinyin else { return [] }
        var snapshot = pinyin.clearComposition()
        for letter in prefix.utf8 { snapshot = pinyin.processKey(Int32(letter)) }
        var seen = Set<String>()
        return snapshot.candidates.filter { seen.insert($0).inserted }
    }
}
