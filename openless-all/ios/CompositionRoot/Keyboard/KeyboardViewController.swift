import OpenLessAdapters
import OpenLessDomain
import OpenLessKeyboardUI
import UIKit

final class KeyboardViewController: OpenLessInputController {
    private let predictions = KeyboardPredictions()
    private let mailbox = AppGroupMailbox()
    private let webCapture = WebViewAudioCapture(hasFullAccess: false)
    private let voiceAdapter: AutoComplementaryVoiceAdapter
    private var snapshotToken: UUID?

    override init(nibName: String?, bundle: Bundle?) {
        voiceAdapter = AutoComplementaryVoiceAdapter(mailbox: mailbox, directCapture: webCapture,
            pipeline: VoicePipelineService(credentials: KeychainStore()), hasFullAccess: { [webCapture] in webCapture.hasFullAccess })
        super.init(preferences: mailbox.readSnapshot()?.preferences.keyboard ?? KeyboardPreferences(),
                   voice: voiceAdapter, prediction: predictions, clipboardHistory: AppGroupClipboardHistory())
    }

    required init?(coder: NSCoder) {
        voiceAdapter = AutoComplementaryVoiceAdapter(mailbox: mailbox, directCapture: webCapture,
            pipeline: VoicePipelineService(credentials: KeychainStore()), hasFullAccess: { [webCapture] in webCapture.hasFullAccess })
        super.init(preferences: mailbox.readSnapshot()?.preferences.keyboard ?? KeyboardPreferences(),
                   voice: voiceAdapter, prediction: predictions, clipboardHistory: AppGroupClipboardHistory())
    }

    deinit {
        if let snapshotToken { mailbox.removeObserver(snapshotToken, for: .snapshotChanged) }
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        webCapture.hostingView = view
        snapshotToken = mailbox.observe(.snapshotChanged) { [weak self] in
            Task { @MainActor in self?.reloadSnapshot() }
        }
        requestSupplementaryLexicon { @Sendable [weak self] lexicon in
            let entries = lexicon.entries.prefix(2048).map { (input: $0.userInput, text: $0.documentText) }
            Task { @MainActor [weak self] in
                self?.predictions.updateSystemLexicon(entries)
            }
        }
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        webCapture.hasFullAccess = hasFullAccess
        reloadSnapshot()
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        session.cancelVoice()
        webCapture.releaseMemory()
    }

    override func didReceiveMemoryWarning() {
        super.didReceiveMemoryWarning()
        session.cancelVoice()
        webCapture.releaseMemory()
    }

    private func reloadSnapshot() {
        guard hasFullAccess, let snapshot = mailbox.readSnapshot() else { return }
        session.updatePreferences(snapshot.preferences.keyboard)
        predictions.updateVocabulary(snapshot.library.words)
        if let active = snapshot.library.styles.first(where: { $0.id == snapshot.library.activeStyle }) {
            session.activateStyle(active)
        }
    }
}
