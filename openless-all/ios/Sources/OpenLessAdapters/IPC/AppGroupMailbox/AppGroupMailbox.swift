import Foundation
import OpenLessDomain
import enum OpenLessShared.AppGroupResolution
import class OpenLessShared.Mailbox
import struct OpenLessShared.InputTarget
import struct OpenLessShared.InsertionRequest

/// Shared App Group container + Darwin notification mailbox between the Main App and Keyboard Extension.
/// Uses atomic file writes so neither process can ever read half-written JSON.
public final class AppGroupMailbox: @unchecked Sendable {
    public static let defaultGroupID = "group.app.openless.ios"

    public enum Signal: String, Sendable {
        case snapshotChanged = "app.openless.ios.signal.snapshot"
        case capabilitiesChanged = "app.openless.ios.signal.capabilities"
        case voiceCommand = "app.openless.ios.signal.voiceCommand"
        case voiceStatus = "app.openless.ios.signal.voiceStatus"
        case historyAppended = "app.openless.ios.signal.historyAppended"
    }

    public let groupID: String
    public let baseDirectory: URL
    public let sharesContainer: Bool
    private let lock = NSLock()
    private let encoder: JSONEncoder = {
        let e = JSONEncoder()
        e.outputFormatting = [.sortedKeys]
        return e
    }()
    private let decoder = JSONDecoder()
    private var observers: [String: [UUID: @Sendable () -> Void]] = [:]

    public init(groupID: String = AppGroupMailbox.defaultGroupID, customDirectory: URL? = nil) {
        self.groupID = groupID
        let bundle = Bundle.main
        let point = (bundle.infoDictionary?["NSExtension"] as? [String: Any])?["NSExtensionPointIdentifier"] as? String
        let location = AppGroupResolution.resolve(configured: groupID, bundleIdentifier: bundle.bundleIdentifier,
            extensionPoint: point, containerURL: FileManager.default.containerURL(forSecurityApplicationGroupIdentifier:))
        sharesContainer = location != nil || customDirectory != nil
        if let customDirectory {
            self.baseDirectory = customDirectory
        } else if let container = location?.directory {
            self.baseDirectory = container.appendingPathComponent("OpenLessMailbox", isDirectory: true)
        } else {
            let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
                ?? FileManager.default.temporaryDirectory
            self.baseDirectory = support.appendingPathComponent("OpenLessMailbox", isDirectory: true)
        }
        try? FileManager.default.createDirectory(at: baseDirectory, withIntermediateDirectories: true)
    }

    deinit {
        let center = CFNotificationCenterGetDarwinNotifyCenter()
        CFNotificationCenterRemoveEveryObserver(center, Unmanaged.passUnretained(self).toOpaque())
    }

    // MARK: - Typed Slots

    public func readSnapshot() -> AppSnapshot? { read(AppSnapshot.self, file: "snapshot.json") }
    public func writeSnapshot(_ snapshot: AppSnapshot) throws {
        try write(snapshot, file: "snapshot.json")
        post(.snapshotChanged)
    }

    public func readCapabilities() -> KeyboardVoiceCapabilities? {
        read(KeyboardVoiceCapabilities.self, file: "capabilities.json")
    }
    public func writeCapabilities(_ capabilities: KeyboardVoiceCapabilities) throws {
        try write(capabilities, file: "capabilities.json")
        post(.capabilitiesChanged)
    }

    public func readVoiceCommand() -> VoiceIPCCommand? {
        read(VoiceIPCCommand.self, file: "voice_command.json")
    }
    public func writeVoiceCommand(_ command: VoiceIPCCommand) throws {
        try write(command, file: "voice_command.json")
        post(.voiceCommand)
    }
    public func clearVoiceCommand() { remove(file: "voice_command.json") }

    public func readVoiceStatus() -> VoiceIPCStatus? {
        read(VoiceIPCStatus.self, file: "voice_status.json")
    }
    public func writeVoiceStatus(_ status: VoiceIPCStatus) throws {
        try write(status, file: "voice_status.json")
        post(.voiceStatus)
    }
    public func clearVoiceStatus() { remove(file: "voice_status.json") }

    func claim(_ request: OpenLessDomain.InsertionRequest) throws -> Bool {
        guard sharesContainer, let sessionID = UUID(uuidString: request.sessionID),
              let documentID = UUID(uuidString: request.target.documentID) else { return false }
        let database = try Mailbox(url: fileURL("insertions.sqlite3"))
        defer { database.close(checkpoint: false) }
        let target = OpenLessShared.InputTarget(keyboardID: sessionID, documentID: documentID, revision: 0)
        let insertion = OpenLessShared.InsertionRequest(sessionID: sessionID, target: target, text: request.text, id: sessionID)
        try database.storeInsertion(insertion)
        return try database.claimInsertion(insertion.id, target: target) != nil
    }

    func acknowledge(_ sessionID: String) {
        guard sharesContainer, let id = UUID(uuidString: sessionID),
              let database = try? Mailbox(url: fileURL("insertions.sqlite3")) else { return }
        defer { database.close(checkpoint: false) }
        try? database.acknowledgeInsertion(id)
    }

    public func readClipboard() -> [String] {
        read([String].self, file: "clipboard.json") ?? []
    }
    public func writeClipboard(_ entries: [String]) throws {
        try write(Array(entries.prefix(24)), file: "clipboard.json")
    }

    public func appendPendingHistory(_ entry: HistoryEntry) throws {
        try write(entry, file: "history-\(entry.id).json")
        post(.historyAppended)
    }

    public func drainPendingHistory() -> [HistoryEntry] {
        lock.lock()
        defer { lock.unlock() }
        guard let files = try? FileManager.default.contentsOfDirectory(atPath: baseDirectory.path) else { return [] }
        return files.filter { $0.hasPrefix("history-") && $0.hasSuffix(".json") }.compactMap { file in
            guard let entry = readUnlocked(HistoryEntry.self, file: file) else { return nil }
            removeUnlocked(file: file)
            return entry
        }
    }

    // MARK: - Darwin Notifications

    public func post(_ signal: Signal) {
        let center = CFNotificationCenterGetDarwinNotifyCenter()
        CFNotificationCenterPostNotification(center, CFNotificationName(signal.rawValue as CFString), nil, nil, true)
    }

    @discardableResult
    public func observe(_ signal: Signal, handler: @escaping @Sendable () -> Void) -> UUID {
        let token = UUID()
        lock.lock()
        let needsRegister = observers[signal.rawValue] == nil
        observers[signal.rawValue, default: [:]][token] = handler
        lock.unlock()

        if needsRegister {
            let center = CFNotificationCenterGetDarwinNotifyCenter()
            let observerPtr = Unmanaged.passUnretained(self).toOpaque()
            CFNotificationCenterAddObserver(
                center,
                observerPtr,
                { _, observer, name, _, _ in
                    guard let observer, let name else { return }
                    let mailbox = Unmanaged<AppGroupMailbox>.fromOpaque(observer).takeUnretainedValue()
                    mailbox.dispatch(signalName: name.rawValue as String)
                },
                signal.rawValue as CFString,
                nil,
                .deliverImmediately
            )
        }
        return token
    }

    public func removeObserver(_ token: UUID, for signal: Signal) {
        lock.lock()
        observers[signal.rawValue]?[token] = nil
        lock.unlock()
    }

    private func dispatch(signalName: String) {
        lock.lock()
        let handlers = observers[signalName].map { Array($0.values) } ?? []
        lock.unlock()
        for handler in handlers { handler() }
    }

    // MARK: - Atomic JSON I/O

    private func fileURL(_ name: String) -> URL {
        baseDirectory.appendingPathComponent(name)
    }

    private func read<T: Decodable>(_ type: T.Type, file: String) -> T? {
        lock.lock()
        defer { lock.unlock() }
        return readUnlocked(type, file: file)
    }

    private func readUnlocked<T: Decodable>(_ type: T.Type, file: String) -> T? {
        guard let data = try? Data(contentsOf: fileURL(file)) else { return nil }
        return try? decoder.decode(type, from: data)
    }

    private func write<T: Encodable>(_ value: T, file: String) throws {
        lock.lock()
        defer { lock.unlock() }
        try writeUnlocked(value, file: file)
    }

    private func writeUnlocked<T: Encodable>(_ value: T, file: String) throws {
        try FileManager.default.createDirectory(at: baseDirectory, withIntermediateDirectories: true)
        let data = try encoder.encode(value)
        try data.write(to: fileURL(file), options: .atomic)
    }

    private func remove(file: String) {
        lock.lock()
        defer { lock.unlock() }
        removeUnlocked(file: file)
    }

    private func removeUnlocked(file: String) {
        try? FileManager.default.removeItem(at: fileURL(file))
    }
}
