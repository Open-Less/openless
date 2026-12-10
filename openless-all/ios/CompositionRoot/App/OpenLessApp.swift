import AVFoundation
import LocalSpeech
import OpenLessAdapters
import OpenLessAppUI
import OpenLessApplication
import OpenLessDomain
import SwiftUI

/// Composition root for the OpenLess iOS Main App.
/// Assembles App Group IPC, Keychain credentials, E2EE cloud sync, Voice pipeline, and PiP keep-alive.
@MainActor
private final class AppRuntime {
    let mailbox: AppGroupMailbox
    let keychain: KeychainStore
    let session: AppSession
    let pipController: PiPKeepAliveController
    private var historyObserverToken: UUID?

    init() {
        let mailbox = AppGroupMailbox()
        let keychain = KeychainStore()
        let repository = LocalAppRepository(mailbox: mailbox)
        let core = CoreRuntime()
        let account = CoreEncryptedAccount { action, payload in
            try await core.send(action, payload: payload)
        }
        let syncUseCase = AccountSyncUseCase(service: account)
        let session = AppSession(repository: repository, credentials: keychain, sync: syncUseCase)
        let model = SenseVoiceRuntime(bundleModelDirectory: Bundle.main.url(forResource: "SenseVoice", withExtension: nil))
        let pipeline = VoicePipelineService(credentials: keychain, localTranscription: { pcm in
            let cancellation = LocalSpeechCancellation()
            return try await withTaskCancellationHandler {
                try await model.transcribePCM16(pcm, language: "auto", cancellation: cancellation)
            } onCancel: {
                cancellation.cancel()
            }
        })

        self.mailbox = mailbox
        self.keychain = keychain
        self.session = session
        self.pipController = PiPKeepAliveController(
            mailbox: mailbox,
            pipeline: pipeline,
            snapshotProvider: { [weak session] in session?.snapshot ?? AppSnapshot() },
            onHistoryRecorded: { [weak session] entry in
                try? session?.recordHistory([entry])
            }
        )

        // Publish initial capabilities into App Group Mailbox so Keyboard Extension is immediately synced
        try? mailbox.writeSnapshot(session.snapshot)
        try? mailbox.writeCapabilities(LocalAppRepository.capabilities(from: session.snapshot))
        drainKeyboardHistory()

        historyObserverToken = mailbox.observe(.historyAppended) { [weak self] in
            Task { @MainActor in
                self?.drainKeyboardHistory()
            }
        }
    }

    deinit {
        if let token = historyObserverToken {
            mailbox.removeObserver(token, for: .historyAppended)
        }
    }

    func drainKeyboardHistory() {
        let entries = mailbox.drainPendingHistory()
        if !entries.isEmpty {
            try? session.recordHistory(entries)
        }
    }
}

@main struct OpenLessApp: App {
    @State private var runtime = AppRuntime()
    @Environment(\.scenePhase) private var scenePhase

    var body: some Scene {
        WindowGroup {
            OpenLessRoot(session: runtime.session)
                .onOpenURL { url in
                    runtime.pipController.handleDeepLink(url)
                }
                .onChange(of: scenePhase, initial: true) { _, phase in
                    if phase == .active {
                        runtime.drainKeyboardHistory()
                        runtime.pipController.hostActivated(pip: runtime.session.snapshot.preferences.pipEnabled)
                    } else if phase == .background {
                        runtime.pipController.hostBackgrounded()
                    }
                }
                .onChange(of: runtime.session.snapshot.preferences.pipEnabled) { _, enabled in
                    runtime.pipController.setEnabled(enabled)
                }
        }
    }
}

@MainActor private final class CoreRuntime {
    private var bridge: CoreBridge?

    func send(_ action: String, payload: [String: Any]) async throws -> Data {
        if bridge == nil {
            let directory = try FileManager.default.url(for: .applicationSupportDirectory, in: .userDomainMask,
                appropriateFor: nil, create: true).appending(path: "OpenLessCore", directoryHint: .isDirectory)
            bridge = try CoreBridge(dataDirectory: directory)
        }
        guard let bridge else { throw CocoaError(.fileNoSuchFile) }
        return try await bridge.send(action: action, payload: payload)
    }
}
