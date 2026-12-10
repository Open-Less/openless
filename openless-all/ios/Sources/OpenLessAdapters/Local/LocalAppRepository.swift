import Foundation
import OpenLessDomain

/// Persists `AppSnapshot` into the shared App Group Mailbox (with UserDefaults fallback)
/// and publishes refreshed `KeyboardVoiceCapabilities` on every save so the Keyboard Extension
/// picks up provider/style/preference changes immediately.
public struct LocalAppRepository: AppRepository {
    private let defaults: UserDefaults
    private let mailbox: AppGroupMailbox?
    private let key = "OpenLess.AppSnapshot.v1"

    public init(defaults: UserDefaults = .standard, mailbox: AppGroupMailbox? = nil) {
        self.defaults = defaults
        self.mailbox = mailbox
    }

    public func load() -> AppSnapshot? {
        if let mailbox, let shared = mailbox.readSnapshot() {
            return shared
        }
        guard let data = defaults.data(forKey: key) else { return nil }
        return try? JSONDecoder().decode(AppSnapshot.self, from: data)
    }

    public func save(_ snapshot: AppSnapshot) throws {
        let data = try JSONEncoder().encode(snapshot)
        defaults.set(data, forKey: key)
        if let mailbox {
            try mailbox.writeSnapshot(snapshot)
            try mailbox.writeCapabilities(Self.capabilities(from: snapshot))
        }
    }

    public static func capabilities(from snapshot: AppSnapshot, pipActive: Bool = false) -> KeyboardVoiceCapabilities {
        let prefs = snapshot.preferences
        func providerName(_ kind: ProviderKind) -> String? {
            guard let id = prefs.activeProviders[kind] else { return nil }
            return prefs.providers.first(where: { $0.id == id && $0.kind == kind })?.name
        }
        let asrName = providerName(.asr)
        let llmName = providerName(.llm)
        let omniName = providerName(.omni)
        return KeyboardVoiceCapabilities(
            engine: prefs.engine,
            pipeline: prefs.pipeline,
            hasActiveASR: asrName != nil || prefs.engine == .apple || prefs.engine == .senseVoice,
            hasActiveLLM: llmName != nil,
            hasActiveOmni: omniName != nil,
            activeASRName: asrName,
            activeLLMName: llmName,
            activeOmniName: omniName,
            pipKeepAliveActive: pipActive,
            automaticPolish: prefs.automaticPolish,
            updatedAt: Date().timeIntervalSince1970
        )
    }
}
