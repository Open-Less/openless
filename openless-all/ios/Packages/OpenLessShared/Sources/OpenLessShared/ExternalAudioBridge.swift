import Foundation

public enum ExternalAudioBridge {
  public static let maxChunkBytes = 32 * 1024
  public static let maxBufferedBytes = 2 * 1024 * 1024
  public static let maxChunks = 128

  public static func notificationName(for groupIdentifier: String) -> String {
    groupIdentifier + ".audio.v1"
  }

  fileprivate static func chunkFiles(in directory: URL) throws -> [URL] {
    try FileManager.default.contentsOfDirectory(at: directory,
      includingPropertiesForKeys: [.isRegularFileKey, .fileSizeKey], options: [.skipsHiddenFiles])
      .filter { $0.pathExtension == "pcm" && $0.lastPathComponent.hasPrefix("seq_") }
  }
}

/// One producer per stream. The reader sees a complete file or no file at all.
public final class ExternalAudioStreamWriter: @unchecked Sendable {
  private let directory: URL
  private let lock = NSLock()
  private var sequence: UInt64 = 0
  private var closed = false

  public init(baseDirectory: URL, streamID: UUID) throws {
    let files = FileManager.default
    directory = baseDirectory.appendingPathComponent(streamID.uuidString, isDirectory: true)
    #if os(iOS)
    let protection: [FileAttributeKey: Any] = [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication]
    #else
    let protection: [FileAttributeKey: Any] = [:]
    #endif
    try files.createDirectory(at: baseDirectory, withIntermediateDirectories: true, attributes: protection)
    try files.createDirectory(at: directory, withIntermediateDirectories: false, attributes: protection)
  }

  public func writeChunk(_ pcm: Data) throws -> Bool {
    lock.lock()
    defer { lock.unlock() }
    guard !closed, !pcm.isEmpty, pcm.count <= ExternalAudioBridge.maxChunkBytes else { return false }
    let pending = try ExternalAudioBridge.chunkFiles(in: directory)
    guard pending.count < ExternalAudioBridge.maxChunks else { return false }
    var bytes = pcm.count
    for chunk in pending {
      // A concurrent reader can unlink the file between listing and stat.
      let size = (try? chunk.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0
      guard size <= ExternalAudioBridge.maxBufferedBytes - bytes else { return false }
      bytes += size
    }
    let name = String(format: "seq_%08llu.pcm", sequence)
    let destination = directory.appendingPathComponent(name)
    let temporary = directory.appendingPathComponent(name + ".tmp")
    defer { try? FileManager.default.removeItem(at: temporary) }
    try pcm.write(to: temporary)
    try FileManager.default.moveItem(at: temporary, to: destination)
    sequence += 1
    return true
  }

  @discardableResult public func finish() -> Bool {
    lock.lock()
    defer { lock.unlock() }
    let eof = directory.appendingPathComponent("eof")
    if closed { return FileManager.default.fileExists(atPath: eof.path) }
    do {
      try Data().write(to: eof, options: .atomic)
      closed = true
      return true
    } catch { return false }
  }

  public func cleanup() {
    lock.lock()
    defer { lock.unlock() }
    closed = true
    try? FileManager.default.removeItem(at: directory)
  }
}

public final class ExternalAudioStreamReader: @unchecked Sendable {
  private let directory: URL
  private let lock = NSLock()

  public init(baseDirectory: URL, streamID: UUID) {
    directory = baseDirectory.appendingPathComponent(streamID.uuidString, isDirectory: true)
  }

  public func drainChunks() -> (chunks: [Data], reachedEOF: Bool) {
    lock.lock()
    defer { lock.unlock() }
    let files = FileManager.default
    // Read the sentinel before listing so a concurrent final write can't be missed.
    let eof = files.fileExists(atPath: directory.appendingPathComponent("eof").path)
    guard let urls = try? ExternalAudioBridge.chunkFiles(in: directory) else {
      return ([], false)
    }
    var chunks: [Data] = []
    var bytes = 0
    var complete = true
    for url in urls.sorted(by: { $0.lastPathComponent < $1.lastPathComponent }).prefix(ExternalAudioBridge.maxChunks) {
      guard let attributes = try? url.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey]),
        attributes.isRegularFile == true, let size = attributes.fileSize,
        size > 0, size <= ExternalAudioBridge.maxChunkBytes else {
        complete = false
        continue
      }
      guard size <= ExternalAudioBridge.maxBufferedBytes - bytes else { return (chunks, false) }
      guard let pcm = try? Data(contentsOf: url), pcm.count == size,
        (try? files.removeItem(at: url)) != nil else {
        complete = false
        continue
      }
      chunks.append(pcm)
      bytes += size
    }
    let hasMore = urls.count > ExternalAudioBridge.maxChunks
    return (chunks, eof && complete && !hasMore)
  }

  public func cleanup() {
    lock.lock()
    defer { lock.unlock() }
    try? FileManager.default.removeItem(at: directory)
  }

  public static func pruneStaleStreams(in baseDirectory: URL, olderThan: TimeInterval = 300) {
    let files = FileManager.default
    let keys: Set<URLResourceKey> = [.isDirectoryKey, .contentModificationDateKey]
    guard let directories = try? files.contentsOfDirectory(at: baseDirectory,
      includingPropertiesForKeys: Array(keys), options: [.skipsHiddenFiles]) else { return }
    let cutoff = Date().addingTimeInterval(-max(0, olderThan))
    for directory in directories where UUID(uuidString: directory.lastPathComponent) != nil {
      guard let values = try? directory.resourceValues(forKeys: keys), values.isDirectory == true,
        let modified = values.contentModificationDate, modified < cutoff else { continue }
      try? files.removeItem(at: directory)
    }
  }
}
