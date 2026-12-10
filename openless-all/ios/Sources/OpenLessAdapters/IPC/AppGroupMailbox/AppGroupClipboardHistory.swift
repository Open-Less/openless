import Foundation
import OpenLessDomain
import OpenLessShared

@MainActor
public final class AppGroupClipboardHistory: ClipboardHistoryPort {
    private var location: URL? {
        let bundle = Bundle.main
        let point = (bundle.infoDictionary?["NSExtension"] as? [String: Any])?["NSExtensionPointIdentifier"] as? String
        return AppGroupResolution.resolve(
            configured: "group.app.openless.ios", bundleIdentifier: bundle.bundleIdentifier, extensionPoint: point,
            containerURL: FileManager.default.containerURL(forSecurityApplicationGroupIdentifier:)
        )?.directory.appending(path: "openless-mailbox.sqlite3", directoryHint: .notDirectory)
    }

    public init() {}

    public func entries() -> [String] {
        guard let location, let mailbox = try? Mailbox(url: location) else { return [] }
        defer { mailbox.close(checkpoint: false) }
        return (try? mailbox.keyboardClipboardHistory().entries.map(\.text)) ?? []
    }

    public func collect(_ text: String) -> [String] {
        update { _ = $0.save(text) }
    }

    public func remove(_ text: String) -> [String] {
        update { history in
            if let entry = history.entries.first(where: { $0.text == text }) { history.remove(entry.id) }
        }
    }

    public func clear() -> [String] {
        update { $0.clear() }
    }

    private func update(_ change: (inout KeyboardClipboardHistory) -> Void) -> [String] {
        guard let location, let mailbox = try? Mailbox(url: location) else { return [] }
        defer { mailbox.close(checkpoint: false) }
        return (try? mailbox.updateKeyboardClipboardHistory(change).entries.map(\.text)) ?? []
    }
}
