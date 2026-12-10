import OpenLessAdapters
import OpenLessDomain
import OpenLessKeyboardUI
import UIKit

final class KeyboardViewController: OpenLessInputController {
    private let predictions = KeyboardPredictions()

    init() {
        super.init(preferences: KeyboardPreferences(), voice: nil, prediction: predictions, clipboardHistory: AppGroupClipboardHistory())
    }

    required init?(coder: NSCoder) {
        super.init(preferences: KeyboardPreferences(), voice: nil, prediction: predictions, clipboardHistory: AppGroupClipboardHistory())
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        requestSupplementaryLexicon { @Sendable [weak self] lexicon in
            let entries = lexicon.entries.prefix(2048).map { (input: $0.userInput, text: $0.documentText) }
            Task { @MainActor [weak self] in
                self?.predictions.english.setSupplementaryEntries(entries)
            }
        }
    }
}
