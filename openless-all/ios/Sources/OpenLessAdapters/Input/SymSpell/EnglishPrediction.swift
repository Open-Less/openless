import Foundation

@MainActor
public final class EnglishPrediction {
    private let engine: KeyboardPredictionEngine

    public init(lexicon: URL?) {
        engine = KeyboardPredictionEngine(url: lexicon)
    }

    public func setSupplementaryEntries(_ entries: [(input: String, text: String)]) {
        engine.setSupplementaryEntries(entries.prefix(2048).map { .init(input: $0.input, text: $0.text) })
    }

    public func candidates(before context: String) -> [String] {
        engine.englishCandidates(for: .parse(String(context.suffix(512))))
    }
}
