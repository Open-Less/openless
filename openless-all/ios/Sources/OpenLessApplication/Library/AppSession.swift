import Foundation
import Observation
import OpenLessDomain

public enum LibraryRemoval: Equatable {
    case history(Set<String>), words(Set<String>), styles(Set<String>), target(TargetLanguage)
}

public enum LibraryIssue: Error, Equatable {
    case wordLength, duplicateWord, invalidStyle, invalidProvider, storage
}

@MainActor @Observable public final class AppSession {
    public private(set) var snapshot: AppSnapshot
    public let sync: AccountSyncUseCase
    private let repository: any AppRepository
    private let credentials: (any ProviderCredentialStore)?
    private var undo: (id: UUID, library: Library, removal: LibraryRemoval)?

    public init(
        repository: any AppRepository,
        credentials: (any ProviderCredentialStore)? = nil,
        sync: AccountSyncUseCase = AccountSyncUseCase()
    ) {
        self.repository = repository
        self.credentials = credentials
        self.sync = sync
        self.snapshot = repository.load() ?? AppSnapshot()
    }

    public func reloadFromRepository() {
        if let loaded = repository.load(), loaded != snapshot {
            snapshot = loaded
        }
    }

    public func recordHistory(_ entries: [HistoryEntry]) throws {
        guard !entries.isEmpty else { return }
        try editLibrary { library in
            let existing = Set(library.history.map(\.id))
            let fresh = entries.filter { !existing.contains($0.id) }
            guard !fresh.isEmpty else { return }
            library.history.insert(contentsOf: fresh, at: 0)
            library.history.sort { $0.timestamp > $1.timestamp }
        }
    }

    public func applySyncedSnapshot(_ merged: AppSnapshot) throws {
        try commit(merged)
    }

    public func apiKey(for providerID: String) -> String {
        credentials?.apiKey(for: providerID) ?? ""
    }

    public func change<Value>(_ keyPath: WritableKeyPath<Preferences, Value>, to value: Value) throws {
        var next = snapshot
        next.preferences[keyPath: keyPath] = value
        try commit(next)
    }

    public func wordIssue(_ value: String, excluding id: String? = nil) -> LibraryIssue? {
        let term = value.trimmingCharacters(in: .whitespacesAndNewlines)
        guard (1...64).contains(term.count) else { return .wordLength }
        return snapshot.library.words.contains {
            $0.id != id && $0.text.compare(term, options: [.caseInsensitive, .widthInsensitive]) == .orderedSame
        } ? .duplicateWord : nil
    }

    public func saveWord(_ value: String, editing id: String?) throws {
        if let issue = wordIssue(value, excluding: id) { throw issue }
        let term = value.trimmingCharacters(in: .whitespacesAndNewlines)
        try editLibrary { library in
            if let id, let index = library.words.firstIndex(where: { $0.id == id }) {
                library.words[index].text = term
            } else if id == nil {
                library.words.insert(Word(id: UUID().uuidString, text: term), at: 0)
            }
        }
    }

    public func activateStyle(_ style: StylePack) throws {
        try editLibrary { library in
            if !library.styles.contains(where: { $0.id == style.id }) { library.styles.append(style) }
            library.activeStyle = style.id
        }
    }

    public func installStyle(_ style: StylePack) throws {
        try editLibrary { library in
            if !library.styles.contains(where: { $0.id == style.id }) { library.styles.append(style) }
        }
    }

    public var marketStyles: [StylePack] { StylePack.catalog }

    public func importStyle(data: Data) throws {
        guard data.count <= 256_000,
              let style = try? JSONDecoder().decode(StylePack.self, from: data),
              !style.id.isEmpty, (1...80).contains(style.title.trimmingCharacters(in: .whitespacesAndNewlines).count),
              !snapshot.library.styles.contains(where: { $0.id == style.id }) else { throw LibraryIssue.invalidStyle }
        try editLibrary { $0.styles.append(style) }
    }

    public func addTarget(_ target: TargetLanguage) throws {
        try editLibrary { library in
            guard !library.targets.contains(target) else { return }
            library.targets.append(target)
            if library.defaultTarget == nil { library.defaultTarget = target }
        }
    }

    public func selectTarget(_ target: TargetLanguage) throws {
        try editLibrary { if $0.targets.contains(target) { $0.defaultTarget = target } }
    }

    public func remove(_ removal: LibraryRemoval) throws -> UUID {
        let previous = snapshot.library
        try editLibrary { library in
            switch removal {
            case .history(let ids): library.history.removeAll { ids.contains($0.id) }
            case .words(let ids): library.words.removeAll { ids.contains($0.id) }
            case .styles(let ids):
                library.styles.removeAll { $0.id != StylePack.original.id && ids.contains($0.id) }
                if !library.styles.contains(where: { $0.id == library.activeStyle }) { library.activeStyle = StylePack.original.id }
            case .target(let target):
                library.targets.removeAll { $0 == target }
                if target == library.defaultTarget { library.defaultTarget = library.targets.first }
            }
        }
        let id = UUID()
        undo = (id, previous, removal)
        return id
    }

    public func restore(_ id: UUID) throws {
        guard let undo, undo.id == id else { return }
        try editLibrary { library in
            switch undo.removal {
            case .history(let ids):
                let existing = Set(library.history.map(\.id))
                library.history.append(contentsOf: undo.library.history.filter { ids.contains($0.id) && !existing.contains($0.id) })
                library.history.sort { $0.timestamp > $1.timestamp }
            case .words(let ids):
                for (index, word) in undo.library.words.enumerated() where ids.contains(word.id) {
                    guard !library.words.contains(where: {
                        $0.text.compare(word.text, options: [.caseInsensitive, .widthInsensitive]) == .orderedSame
                    }) else { continue }
                    library.words.insert(word, at: min(index, library.words.count))
                }
            case .styles(let ids):
                for (index, style) in undo.library.styles.enumerated() where ids.contains(style.id) {
                    guard !library.styles.contains(where: { $0.id == style.id }) else { continue }
                    library.styles.insert(style, at: min(index, library.styles.count))
                }
            case .target(let target):
                if !library.targets.contains(target) {
                    let index = undo.library.targets.firstIndex(of: target) ?? 0
                    library.targets.insert(target, at: min(index, library.targets.count))
                }
                if library.defaultTarget == nil { library.defaultTarget = target }
            }
        }
        self.undo = nil
    }

    public func saveProvider(_ provider: Provider, apiKey: String? = nil) throws {
        guard !provider.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              let url = URL(string: provider.endpoint), url.host != nil, url.user == nil, url.password == nil,
              (provider.kind == .omni ? ["https", "wss"] : ["https", "http"]).contains(url.scheme),
              !provider.model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { throw LibraryIssue.invalidProvider }
        var next = snapshot
        if let index = next.preferences.providers.firstIndex(where: { $0.id == provider.id }) {
            let old = next.preferences.providers[index]
            if old.kind != provider.kind, next.preferences.activeProviders[old.kind] == old.id {
                next.preferences.activeProviders.removeValue(forKey: old.kind)
            }
            next.preferences.providers[index] = provider
        } else {
            next.preferences.providers.append(provider)
        }
        next.preferences.activeProviders[provider.kind] = provider.id
        if let apiKey {
            try credentials?.setAPIKey(apiKey, for: provider.id)
        }
        try commit(next)
    }

    public func removeProvider(_ provider: Provider) throws {
        var next = snapshot
        next.preferences.providers.removeAll { $0.id == provider.id }
        if next.preferences.activeProviders[provider.kind] == provider.id {
            next.preferences.activeProviders.removeValue(forKey: provider.kind)
        }
        try? credentials?.setAPIKey(nil, for: provider.id)
        try commit(next)
    }

    public func selectProvider(id: String?, kind: ProviderKind) throws {
        var next = snapshot
        if let id, !next.preferences.providers.contains(where: { $0.id == id && $0.kind == kind }) { return }
        next.preferences.activeProviders[kind] = id
        try commit(next)
    }

    public func restoreProvider(_ provider: Provider, activateIfEmpty: Bool) throws {
        var next = snapshot
        guard !next.preferences.providers.contains(where: { $0.id == provider.id }) else { return }
        next.preferences.providers.append(provider)
        if activateIfEmpty && next.preferences.activeProviders[provider.kind] == nil {
            next.preferences.activeProviders[provider.kind] = provider.id
        }
        try commit(next)
    }

    private func editLibrary(_ edit: (inout Library) -> Void) throws {
        var next = snapshot
        edit(&next.library)
        try commit(next)
    }

    private func commit(_ next: AppSnapshot) throws {
        guard next != snapshot else { return }
        do { try repository.save(next) } catch { throw LibraryIssue.storage }
        snapshot = next
    }
}
