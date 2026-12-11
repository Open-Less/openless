import Foundation

/// Resolves the shared App Group container across App and Keyboard Extension processes,
/// supporting personal team re-signing (`group.<hostBundleID>`) safely via OS authorization.
public enum AppGroupResolver: Sendable {
  public static let infoPlistKey = "OLAppGroupIdentifier"
  public static let defaultIdentifier = "group.app.openless.ios"

  public struct Location: Equatable, Sendable {
    public let identifier: String
    public let directory: URL

    public init(identifier: String, directory: URL) {
      self.identifier = identifier
      self.directory = directory
    }

    public var ipcDirectoryURL: URL {
      directory.appendingPathComponent("ipc", isDirectory: true)
    }

    public var mailboxURL: URL {
      ipcDirectoryURL.appendingPathComponent("mailbox.sqlite3")
    }

    public var hostHeartbeatURL: URL {
      ipcDirectoryURL.appendingPathComponent("host-heartbeat.json")
    }

    public var voiceSharedMemoryURL: URL {
      ipcDirectoryURL.appendingPathComponent(SharedMemoryVoiceChannel.defaultFilename)
    }

    public var clipboardDirectoryURL: URL {
      directory.appendingPathComponent("keyboard-clipboard", isDirectory: true)
    }

    public var clipboardMailboxURL: URL {
      clipboardDirectoryURL.appendingPathComponent("history.sqlite3")
    }

    public var voiceAudioDirectoryURL: URL {
      directory.appendingPathComponent(StreamingStagedAudio.directoryName, isDirectory: true)
    }
  }

  public static func candidates(
    configured: String,
    bundleIdentifier: String?,
    extensionPoint: String?
  ) -> [String] {
    let base = configured.trimmingCharacters(in: .whitespacesAndNewlines)
    let fallback = base.isEmpty ? defaultIdentifier : base
    guard let bundleIdentifier, !bundleIdentifier.isEmpty else { return [fallback] }

    let hostIdentifier: String
    switch extensionPoint {
    case nil:
      hostIdentifier = bundleIdentifier
    case "com.apple.keyboard-service":
      guard bundleIdentifier.hasSuffix(".keyboard") else { return [fallback] }
      hostIdentifier = String(bundleIdentifier.dropLast(".keyboard".count))
    default:
      return [fallback]
    }

    guard !hostIdentifier.isEmpty else { return [fallback] }
    let resigned = "group." + hostIdentifier
    return resigned == fallback ? [fallback] : [fallback, resigned]
  }

  public static func resolve(
    configured: String,
    bundleIdentifier: String?,
    extensionPoint: String?,
    containerURL: (String) -> URL?
  ) -> Location? {
    for identifier in candidates(
      configured: configured,
      bundleIdentifier: bundleIdentifier,
      extensionPoint: extensionPoint
    ) {
      if let directory = containerURL(identifier) {
        return Location(identifier: identifier, directory: directory)
      }
    }
    return nil
  }

  public static func resolveCurrent(
    bundle: Bundle = .main,
    fileManager: FileManager = .default
  ) -> Location? {
    let configured = (bundle.object(forInfoDictionaryKey: infoPlistKey) as? String) ?? defaultIdentifier
    let extensionDict = bundle.object(forInfoDictionaryKey: "NSExtension") as? [String: Any]
    let extensionPoint = extensionDict?["NSExtensionPointIdentifier"] as? String
    return resolve(
      configured: configured,
      bundleIdentifier: bundle.bundleIdentifier,
      extensionPoint: extensionPoint,
      containerURL: { fileManager.containerURL(forSecurityApplicationGroupIdentifier: $0) }
    )
  }
}
