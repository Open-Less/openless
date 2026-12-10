import Foundation
import OpenLessDomain

/// Automatic complementary voice coordinator for the Keyboard Extension.
/// Routes seamlessly between:
/// 1. Direct in-extension capture (`WebViewAudioCapture` / `OnDemandAudioController`) + `VoicePipelinePort`
/// 2. Main App PiP background keep-alive host via `AppGroupMailbox` + Darwin notifications.
/// Enforces transactional `sessionID` + `InputTarget` matching and aggressive JetSam memory cleanup.
@MainActor
public final class AutoComplementaryVoiceAdapter: KeyboardVoicePort {
    private enum ActiveRoute {
        case direct(sessionID: String, intent: KeyboardVoiceIntent, target: InputTarget, startedAt: Date)
        case pipHost(sessionID: String, target: InputTarget)
    }

    private let mailbox: AppGroupMailbox
    private let directCapture: (any AudioCapturePort)?
    private let pipeline: any VoicePipelinePort
    private let hasFullAccess: () -> Bool

    private var activeRoute: ActiveRoute?
    private var statusObserverToken: UUID?
    private var levelCallback: ((Float) -> Void)?

    public init(
        mailbox: AppGroupMailbox,
        directCapture: (any AudioCapturePort)?,
        pipeline: any VoicePipelinePort,
        hasFullAccess: @escaping () -> Bool = { true }
    ) {
        self.mailbox = mailbox
        self.directCapture = directCapture
        self.pipeline = pipeline
        self.hasFullAccess = hasFullAccess
    }

    deinit {
        if let token = statusObserverToken {
            mailbox.removeObserver(token, for: .voiceStatus)
        }
    }

    public func start(
        sessionID: String,
        intent: KeyboardVoiceIntent,
        target: InputTarget,
        level: @escaping (Float) -> Void
    ) throws {
        guard activeRoute == nil else { throw AudioCaptureError.alreadyRecording }
        levelCallback = level

        let capabilities = mailbox.readCapabilities()
        let hostRecentlyActive = capabilities.map { Date().timeIntervalSince1970 - $0.updatedAt < 120 } ?? false
        let preferPiP = (capabilities?.pipKeepAliveActive == true) || hostRecentlyActive

        if !preferPiP, hasFullAccess(), let direct = directCapture, direct.isAvailable {
            do {
                try direct.start(
                    sessionID: sessionID,
                    onPCM: { _ in },
                    onLevel: { [weak self] rms in
                        Task { @MainActor [weak self] in
                            self?.levelCallback?(rms)
                        }
                    },
                    onElapsed: { _ in },
                    onFailure: { _ in }
                )
                activeRoute = .direct(sessionID: sessionID, intent: intent, target: target, startedAt: Date())
                return
            } catch {
                // Fall through to PiP host route automatically
            }
        }

        // Complementary PiP / Main App host route via App Group Mailbox
        guard hasFullAccess(), mailbox.sharesContainer else { throw AudioCaptureError.permissionDenied }
        try mailbox.writeVoiceCommand(VoiceIPCCommand(
            sessionID: sessionID,
            kind: .startRecording,
            intent: intent,
            target: target
        ))
        activeRoute = .pipHost(sessionID: sessionID, target: target)
        observeHostStatus(sessionID: sessionID)
    }

    public func finish(sessionID: String) async throws -> InsertionRequest {
        guard let route = activeRoute else { throw AudioCaptureError.notRecording }
        defer {
            activeRoute = nil
            levelCallback = nil
            stopObservingHostStatus()
        }

        switch route {
        case .direct(let activeID, let intent, let target, let startedAt):
            guard activeID == sessionID, let direct = directCapture else { throw AudioCaptureError.notRecording }
            let pcm = try await direct.stopAndDrain()
            let duration = Date().timeIntervalSince(startedAt)
            let snapshot = mailbox.readSnapshot() ?? AppSnapshot()
            let result = try await pipeline.process(
                pcm16kMono: pcm,
                durationSeconds: duration,
                intent: intent,
                snapshot: snapshot
            )
            let entry = HistoryEntry(
                id: sessionID,
                text: result.finalText,
                original: result.rawTranscript,
                timestamp: Date().timeIntervalSince1970,
                style: result.styleTitle,
                secondsSaved: result.secondsSaved
            )
            try? mailbox.appendPendingHistory(entry)
            return InsertionRequest(
                sessionID: sessionID,
                target: target,
                text: result.finalText,
                originalText: result.rawTranscript,
                styleTitle: result.styleTitle,
                secondsSaved: result.secondsSaved
            )

        case .pipHost(let activeID, _):
            guard activeID == sessionID else { throw AudioCaptureError.notRecording }
            try mailbox.writeVoiceCommand(VoiceIPCCommand(sessionID: sessionID, kind: .stopRecording))
            return try await waitForHostInsertion(sessionID: sessionID, timeoutSeconds: 20)
        }
    }

    public func claim(_ insertion: InsertionRequest) throws -> Bool {
        try mailbox.claim(insertion)
    }

    public func acknowledge(sessionID: String) {
        mailbox.acknowledge(sessionID)
        try? mailbox.writeVoiceCommand(VoiceIPCCommand(sessionID: sessionID, kind: .acknowledgeInsertion))
    }

    public func cancel(sessionID: String) {
        switch activeRoute {
        case .direct:
            directCapture?.cancel()
        case .pipHost:
            try? mailbox.writeVoiceCommand(VoiceIPCCommand(sessionID: sessionID, kind: .cancelRecording))
        case nil:
            break
        }
        activeRoute = nil
        levelCallback = nil
        stopObservingHostStatus()
    }

    public func releaseResourcesForMemoryPressure() {
        if let route = activeRoute {
            switch route {
            case .direct(let id, _, _, _): cancel(sessionID: id)
            case .pipHost(let id, _): cancel(sessionID: id)
            }
        }
        (directCapture as? WebViewAudioCapture)?.releaseMemory()
    }

    // MARK: - Host IPC Waiting

    private func observeHostStatus(sessionID: String) {
        stopObservingHostStatus()
        statusObserverToken = mailbox.observe(.voiceStatus) { [weak self] in
            Task { @MainActor in
                guard let self, let status = self.mailbox.readVoiceStatus(), status.sessionID == sessionID else { return }
                if status.phase == .recording {
                    self.levelCallback?(status.level)
                }
            }
        }
    }

    private func stopObservingHostStatus() {
        if let token = statusObserverToken {
            mailbox.removeObserver(token, for: .voiceStatus)
            statusObserverToken = nil
        }
    }

    private func waitForHostInsertion(sessionID: String, timeoutSeconds: Double) async throws -> InsertionRequest {
        let deadline = Date().addingTimeInterval(timeoutSeconds)
        while Date() < deadline {
            if let status = mailbox.readVoiceStatus(), status.sessionID == sessionID {
                switch status.phase {
                case .ready:
                    if let insertion = status.insertion { return insertion }
                    throw VoicePipelineError.invalidResponse("Missing insertion payload")
                case .failed:
                    throw VoicePipelineError.network(status.errorMessage ?? "Host voice processing failed")
                case .cancelled:
                    throw AudioCaptureError.notRecording
                case .idle, .recording, .processing:
                    break
                }
            }
            try await Task.sleep(for: .milliseconds(100))
        }
        throw VoicePipelineError.network("Timed out waiting for host voice result")
    }
}
