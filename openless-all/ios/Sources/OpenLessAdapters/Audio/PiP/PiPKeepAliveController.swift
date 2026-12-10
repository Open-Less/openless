import AVFoundation
import AVKit
import Foundation
import OpenLessDomain
import UIKit

/// Manages hidden Picture-in-Picture background keep-alive and handles incoming Keyboard Extension
/// voice commands over `AppGroupMailbox` + Darwin notifications.
/// Strictly avoids private KVC hacks and never pushes redundant video frames while foreground idle.
@MainActor
public final class PiPKeepAliveController {
    public private(set) var isKeepAliveActive = false

    private let mailbox: AppGroupMailbox
    private let audio: any AudioCapturePort
    private let pipeline: any VoicePipelinePort
    private let snapshotProvider: () -> AppSnapshot
    private let onHistoryRecorded: (HistoryEntry) -> Void

    private let pip = NativePictureInPicture()
    private var lastCommand: String?
    private var processing: Task<Void, Never>?
    private var commandObserverToken: UUID?
    private var activeSessionID: String?
    private var activeIntent: KeyboardVoiceIntent?
    private var activeTarget: InputTarget?
    private var startedAt: Date?
    private var lastMeterPublication = 0.0

    public init(
        mailbox: AppGroupMailbox,
        audio: any AudioCapturePort = OnDemandAudioController(),
        pipeline: any VoicePipelinePort,
        snapshotProvider: @escaping () -> AppSnapshot,
        onHistoryRecorded: @escaping (HistoryEntry) -> Void
    ) {
        self.mailbox = mailbox
        self.audio = audio
        self.pipeline = pipeline
        self.snapshotProvider = snapshotProvider
        self.onHistoryRecorded = onHistoryRecorded
        pip.onStateChanged = { [weak self] in self?.publishCapabilities() }
        observeMailboxCommands()
    }

    deinit {
        if let token = commandObserverToken {
            mailbox.removeObserver(token, for: .voiceCommand)
        }
    }

    public func setEnabled(_ enabled: Bool) {
        if enabled { pip.activate(defaultHidden: true) }
        else { pip.deactivate() }
        publishCapabilities()
    }

    public func hostActivated(pip enabled: Bool) {
        setEnabled(enabled)
        pip.handleScenePhaseChanged(isForeground: true)
        processPendingMailboxCommand()
    }

    public func hostBackgrounded() {
        pip.handleScenePhaseChanged(isForeground: false)
        publishCapabilities()
    }

    /// Handles a deep-link cold-launch trigger (`openless://voice/start?session=...`) if the Main App was not running.
    public func handleDeepLink(_ url: URL) {
        guard url.scheme == "openless" else { return }
        processPendingMailboxCommand()
    }

    // MARK: - Mailbox IPC

    private func observeMailboxCommands() {
        commandObserverToken = mailbox.observe(.voiceCommand) { [weak self] in
            Task { @MainActor in
                self?.processPendingMailboxCommand()
            }
        }
    }

    public func processPendingMailboxCommand() {
        guard let command = mailbox.readVoiceCommand(), command.id != lastCommand,
              (0...180).contains(Date().timeIntervalSince1970 - command.timestamp) else { return }
        lastCommand = command.id
        switch command.kind {
        case .startRecording:
            if AVAudioApplication.shared.recordPermission == .undetermined {
                Task { @MainActor [weak self] in
                    let accepted = await AVAudioApplication.requestRecordPermission()
                    guard let self, lastCommand == command.id else { return }
                    if accepted { startRemoteSession(command) }
                    else { showMicrophoneDenied(sessionID: command.sessionID) }
                }
            } else if AVAudioApplication.shared.recordPermission == .granted {
                startRemoteSession(command)
            } else {
                showMicrophoneDenied(sessionID: command.sessionID)
            }
        case .stopRecording:
            stopRemoteSession(sessionID: command.sessionID)
        case .cancelRecording:
            cancelRemoteSession(sessionID: command.sessionID)
        case .acknowledgeInsertion:
            if activeSessionID == command.sessionID {
                activeSessionID = nil
                activeIntent = nil
                activeTarget = nil
                mailbox.clearVoiceCommand()
                mailbox.clearVoiceStatus()
            }
        }
    }

    private func showMicrophoneDenied(sessionID: String) {
        try? mailbox.writeVoiceStatus(.init(sessionID: sessionID, phase: .failed, errorMessage: "麦克风权限未开启"))
    }

    private func startRemoteSession(_ command: VoiceIPCCommand) {
        guard let intent = command.intent, let target = command.target else { return }
        if activeSessionID == command.sessionID { return }
        processing?.cancel()
        processing = nil
        audio.cancel()
        activeSessionID = command.sessionID
        activeIntent = intent
        activeTarget = target
        let startTime = Date()
        startedAt = startTime
        lastMeterPublication = 0

        let sessionID = command.sessionID
        let mailbox = self.mailbox
        do {
            try audio.start(
                sessionID: sessionID,
                onPCM: { _ in },
                onLevel: { [weak self] level in
                    Task { @MainActor [weak self] in
                        guard let self, activeSessionID == sessionID, processing == nil else { return }
                        let elapsed = Date().timeIntervalSince(startTime)
                        guard elapsed - lastMeterPublication >= 0.05 else { return }
                        lastMeterPublication = elapsed
                        try? mailbox.writeVoiceStatus(.init(sessionID: sessionID, phase: .recording,
                                                           level: level, elapsed: elapsed))
                    }
                },
                onElapsed: { _ in },
                onFailure: { [weak self] error in
                    Task { @MainActor in
                        guard let self, self.activeSessionID == sessionID else { return }
                        try? self.mailbox.writeVoiceStatus(VoiceIPCStatus(
                            sessionID: sessionID,
                            phase: .failed,
                            errorMessage: "\(error)"
                        ))
                        self.activeSessionID = nil
                    }
                }
            )
            try? mailbox.writeVoiceStatus(VoiceIPCStatus(sessionID: sessionID, phase: .recording))
        } catch {
            activeSessionID = nil
            try? mailbox.writeVoiceStatus(VoiceIPCStatus(
                sessionID: sessionID,
                phase: .failed,
                errorMessage: error.localizedDescription
            ))
        }
    }

    private func stopRemoteSession(sessionID: String) {
        guard processing == nil, activeSessionID == sessionID, let intent = activeIntent, let target = activeTarget else { return }
        let duration = Date().timeIntervalSince(startedAt ?? Date())
        let snapshot = snapshotProvider()
        try? mailbox.writeVoiceStatus(VoiceIPCStatus(sessionID: sessionID, phase: .processing))

        processing = Task { [weak self] in
            guard let self else { return }
            defer { if activeSessionID == sessionID { processing = nil } }
            do {
                let pcm = try await self.audio.stopAndDrain()
                let result = try await self.pipeline.process(
                    pcm16kMono: pcm,
                    durationSeconds: duration,
                    intent: intent,
                    snapshot: snapshot
                )
                try Task.checkCancellation()
                guard activeSessionID == sessionID else { return }
                let insertion = InsertionRequest(
                    sessionID: sessionID,
                    target: target,
                    text: result.finalText,
                    originalText: result.rawTranscript,
                    styleTitle: result.styleTitle,
                    secondsSaved: result.secondsSaved
                )
                try? self.mailbox.writeVoiceStatus(VoiceIPCStatus(
                    sessionID: sessionID,
                    phase: .ready,
                    insertion: insertion
                ))
                let entry = HistoryEntry(
                    id: sessionID,
                    text: result.finalText,
                    original: result.rawTranscript,
                    timestamp: Date().timeIntervalSince1970,
                    style: result.styleTitle,
                    secondsSaved: result.secondsSaved
                )
                self.onHistoryRecorded(entry)
            } catch {
                guard !Task.isCancelled, activeSessionID == sessionID else { return }
                processing = nil
                try? self.mailbox.writeVoiceStatus(VoiceIPCStatus(
                    sessionID: sessionID,
                    phase: .failed,
                    errorMessage: error.localizedDescription
                ))
                self.activeSessionID = nil
            }
        }
    }

    private func cancelRemoteSession(sessionID: String) {
        guard activeSessionID == sessionID else { return }
        processing?.cancel()
        processing = nil
        audio.cancel()
        activeSessionID = nil
        activeIntent = nil
        activeTarget = nil
        try? mailbox.writeVoiceStatus(VoiceIPCStatus(sessionID: sessionID, phase: .cancelled))
    }

    private func publishCapabilities() {
        isKeepAliveActive = pip.isActive && !pip.isSuspended
        let caps = LocalAppRepository.capabilities(from: snapshotProvider(), pipActive: isKeepAliveActive)
        try? mailbox.writeCapabilities(caps)
    }

}
