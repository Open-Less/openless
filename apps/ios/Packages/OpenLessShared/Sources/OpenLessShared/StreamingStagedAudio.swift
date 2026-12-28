import Foundation

public enum StagedAudioError: Error, LocalizedError, Equatable, Sendable {
  case invalidFormat
  case exceedsMaxSize
  case fileNotFound
  case invalidFilename
  case alreadyClosed
  case ioFailure(String)

  public var errorDescription: String? {
    switch self {
    case .invalidFormat:
      return "PCM audio must contain 16-bit little-endian frames (even byte count)."
    case .exceedsMaxSize:
      return "Audio recording exceeded maximum allowed duration."
    case .fileNotFound:
      return "Staged audio file was not found."
    case .invalidFilename:
      return "Staged audio filename is invalid."
    case .alreadyClosed:
      return "Staged audio writer is already closed."
    case .ioFailure(let detail):
      return "Staged audio I/O error: \(detail)"
    }
  }
}

public struct StagedAudioDescriptor: Codable, Equatable, Sendable {
  public let sessionID: UUID
  public let filename: String
  public let fileURL: URL
  public let byteCount: Int
  public let sampleRate: Int
  public let channels: Int
  public let createdAt: Date

  public var durationSeconds: TimeInterval {
    let bytesPerSecond = Double(sampleRate * channels * 2)
    guard bytesPerSecond > 0 else { return 0 }
    return Double(byteCount) / bytesPerSecond
  }

  public init(
    sessionID: UUID,
    filename: String,
    fileURL: URL,
    byteCount: Int,
    sampleRate: Int = 16_000,
    channels: Int = 1,
    createdAt: Date = Date()
  ) {
    self.sessionID = sessionID
    self.filename = filename
    self.fileURL = fileURL
    self.byteCount = byteCount
    self.sampleRate = sampleRate
    self.channels = channels
    self.createdAt = createdAt
  }
}

/// Zero-double-copy incremental writer for 16 kHz Int16 Mono PCM into App Group
/// `voice-audio/<sessionID>.pcm`. Keeps in-memory staging bounded to `flushThresholdBytes`
/// (16 KiB = ~0.5 s) so keyboard extensions stay far below JetSam memory ceilings.
public final class StreamingStagedAudioWriter: @unchecked Sendable {
  public static let flushThresholdBytes = 16_384

  public let sessionID: UUID
  public let finalURL: URL
  public let partURL: URL
  public let filename: String
  public let maxBytes: Int
  public let writesWAVHeader: Bool

  private let lock = NSLock()
  private var handle: FileHandle?
  private var stagingBuffer = Data()
  private var totalWrittenBytes = 0
  private var closed = false
  private let createdAt = Date()

  init(directoryURL: URL, sessionID: UUID, maxBytes: Int, writeWAVHeader: Bool = false) throws {
    self.sessionID = sessionID
    self.writesWAVHeader = writeWAVHeader
    self.filename = writeWAVHeader
      ? StreamingStagedAudio.wavFilename(for: sessionID)
      : StreamingStagedAudio.filename(for: sessionID)
    self.finalURL = directoryURL.appendingPathComponent(filename)
    self.partURL = directoryURL.appendingPathComponent(filename + ".part")
    self.maxBytes = maxBytes
    self.stagingBuffer.reserveCapacity(Self.flushThresholdBytes)

    try FileManager.default.createDirectory(
      at: directoryURL,
      withIntermediateDirectories: true,
      attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication]
    )
    if FileManager.default.fileExists(atPath: partURL.path) {
      try? FileManager.default.removeItem(at: partURL)
    }
    guard FileManager.default.createFile(
      atPath: partURL.path,
      contents: nil,
      attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication]
    ) else {
      throw StagedAudioError.ioFailure("create part file")
    }
    do {
      let opened = try FileHandle(forWritingTo: partURL)
      if writeWAVHeader {
        try opened.write(contentsOf: Self.makeCanonicalWAVHeader(pcmByteCount: 0))
      }
      self.handle = opened
    } catch {
      try? FileManager.default.removeItem(at: partURL)
      throw StagedAudioError.ioFailure(error.localizedDescription)
    }
  }

  deinit {
    lock.lock()
    let openHandle = handle
    handle = nil
    let shouldDelete = !closed
    lock.unlock()
    if let openHandle {
      try? openHandle.close()
    }
    if shouldDelete {
      try? FileManager.default.removeItem(at: partURL)
    }
  }

  public var writtenBytes: Int {
    lock.lock()
    defer { lock.unlock() }
    return totalWrittenBytes + stagingBuffer.count
  }

  public func append(_ pcm16kMono: Data) throws {
    guard !pcm16kMono.isEmpty else { return }
    guard pcm16kMono.count % 2 == 0 else { throw StagedAudioError.invalidFormat }

    lock.lock()
    defer { lock.unlock() }
    guard !closed, let handle else { throw StagedAudioError.alreadyClosed }
    let projected = totalWrittenBytes + stagingBuffer.count + pcm16kMono.count
    guard projected <= maxBytes else { throw StagedAudioError.exceedsMaxSize }

    if stagingBuffer.isEmpty && pcm16kMono.count >= Self.flushThresholdBytes {
      try writeLocked(pcm16kMono, to: handle)
      return
    }

    stagingBuffer.append(pcm16kMono)
    if stagingBuffer.count >= Self.flushThresholdBytes {
      try flushBufferLocked(to: handle)
    }
  }

  public func flush() throws {
    lock.lock()
    defer { lock.unlock() }
    guard !closed, let handle else { throw StagedAudioError.alreadyClosed }
    try flushBufferLocked(to: handle)
  }

  public func finish() throws -> StagedAudioDescriptor {
    lock.lock()
    defer { lock.unlock() }
    guard !closed, let handle else { throw StagedAudioError.alreadyClosed }
    do {
      try flushBufferLocked(to: handle)
      if writesWAVHeader {
        // Patch canonical RIFF/data sizes ONCE at finish so zero post-stop `.pcm -> .wav` copy is needed.
        try handle.seek(toOffset: 0)
        try handle.write(contentsOf: Self.makeCanonicalWAVHeader(pcmByteCount: UInt32(min(totalWrittenBytes, Int(UInt32.max - 36)))))
      }
      try handle.close()
      self.handle = nil
      self.closed = true
      if FileManager.default.fileExists(atPath: finalURL.path) {
        try FileManager.default.removeItem(at: finalURL)
      }
      try FileManager.default.moveItem(at: partURL, to: finalURL)
      return StagedAudioDescriptor(
        sessionID: sessionID,
        filename: filename,
        fileURL: finalURL,
        byteCount: totalWrittenBytes,
        createdAt: createdAt
      )
    } catch let error as StagedAudioError {
      cleanupLocked()
      throw error
    } catch {
      cleanupLocked()
      throw StagedAudioError.ioFailure(error.localizedDescription)
    }
  }

  public func abort() {
    lock.lock()
    defer { lock.unlock() }
    cleanupLocked()
    try? FileManager.default.removeItem(at: finalURL)
  }

  private func flushBufferLocked(to handle: FileHandle) throws {
    guard !stagingBuffer.isEmpty else { return }
    let chunk = stagingBuffer
    stagingBuffer.removeAll(keepingCapacity: true)
    try writeLocked(chunk, to: handle)
  }

  private func writeLocked(_ data: Data, to handle: FileHandle) throws {
    do {
      try handle.write(contentsOf: data)
      totalWrittenBytes += data.count
    } catch {
      throw StagedAudioError.ioFailure(error.localizedDescription)
    }
  }

  private func cleanupLocked() {
    closed = true
    stagingBuffer.removeAll(keepingCapacity: false)
    if let openHandle = handle {
      try? openHandle.close()
      handle = nil
    }
    try? FileManager.default.removeItem(at: partURL)
  }

  public static func makeCanonicalWAVHeader(pcmByteCount: UInt32) -> Data {
    let sampleRate: UInt32 = 16_000
    let channelCount: UInt16 = 1
    let bitsPerSample: UInt16 = 16
    let riffSize = 36 &+ pcmByteCount
    let byteRate = sampleRate * UInt32(channelCount) * UInt32(bitsPerSample / 8)
    let blockAlign = channelCount * (bitsPerSample / 8)
    var header = Data()
    header.reserveCapacity(44)
    header.append(contentsOf: [0x52, 0x49, 0x46, 0x46]) // RIFF
    withUnsafeBytes(of: riffSize.littleEndian) { header.append(contentsOf: $0) }
    header.append(contentsOf: [0x57, 0x41, 0x56, 0x45]) // WAVE
    header.append(contentsOf: [0x66, 0x6D, 0x74, 0x20]) // fmt 
    withUnsafeBytes(of: UInt32(16).littleEndian) { header.append(contentsOf: $0) }
    withUnsafeBytes(of: UInt16(1).littleEndian) { header.append(contentsOf: $0) }
    withUnsafeBytes(of: channelCount.littleEndian) { header.append(contentsOf: $0) }
    withUnsafeBytes(of: sampleRate.littleEndian) { header.append(contentsOf: $0) }
    withUnsafeBytes(of: byteRate.littleEndian) { header.append(contentsOf: $0) }
    withUnsafeBytes(of: blockAlign.littleEndian) { header.append(contentsOf: $0) }
    withUnsafeBytes(of: bitsPerSample.littleEndian) { header.append(contentsOf: $0) }
    header.append(contentsOf: [0x64, 0x61, 0x74, 0x61]) // data
    withUnsafeBytes(of: pcmByteCount.littleEndian) { header.append(contentsOf: $0) }
    return header
  }
}

/// Namespace for creating, streaming, and expiring staged 16 kHz Int16 PCM files
/// under `<appGroup>/voice-audio/<sessionID>.pcm`.
public enum StreamingStagedAudio: Sendable {
  public static let directoryName = "voice-audio"
  public static let retention: TimeInterval = 3600
  public static let minimumBytes = 3_200 // 100 ms at 16 kHz Int16 Mono
  public static let maximumBytes = SharedContract.maxRecordingSeconds * 32_000

  public static func filename(for sessionID: UUID) -> String {
    "\(sessionID.uuidString.lowercased()).pcm"
  }

  public static func wavFilename(for sessionID: UUID) -> String {
    "\(sessionID.uuidString.lowercased()).wav"
  }

  public static func directoryURL(in containerURL: URL) -> URL {
    containerURL.appendingPathComponent(directoryName, isDirectory: true)
  }

  public static func fileURL(in containerURL: URL, sessionID: UUID) -> URL {
    directoryURL(in: containerURL).appendingPathComponent(filename(for: sessionID))
  }

  /// Validates a single-component `.pcm` or `.wav` filename to block path traversal across processes.
  public static func fileURL(in containerURL: URL, filename: String) -> URL? {
    guard filename.count <= 128,
          filename.first != ".",
          !filename.contains("\0"),
          !filename.contains(where: \.isNewline),
          !filename.dropLast(4).trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
          filename.hasSuffix(".pcm") || filename.hasSuffix(".wav"),
          !filename.contains("/"),
          !filename.contains("\\"),
          !filename.contains("..")
    else {
      return nil
    }
    return directoryURL(in: containerURL).appendingPathComponent(filename)
  }

  public static func makeWriter(
    in containerURL: URL,
    sessionID: UUID,
    maxBytes: Int = maximumBytes
  ) throws -> StreamingStagedAudioWriter {
    try StreamingStagedAudioWriter(
      directoryURL: directoryURL(in: containerURL),
      sessionID: sessionID,
      maxBytes: maxBytes,
      writeWAVHeader: false
    )
  }

  /// Creates a zero-copy direct-to-WAV writer (`<sessionID>.wav`) that writes the 44-byte RIFF
  /// header once at open and patches sizes once at finish — eliminating post-stop `.pcm -> .wav` copies.
  public static func makeWAVWriter(
    in containerURL: URL,
    sessionID: UUID,
    maxBytes: Int = maximumBytes
  ) throws -> StreamingStagedAudioWriter {
    try StreamingStagedAudioWriter(
      directoryURL: directoryURL(in: containerURL),
      sessionID: sessionID,
      maxBytes: maxBytes,
      writeWAVHeader: true
    )
  }

  /// Reads a staged PCM file sequentially in bounded chunks without mapping the full audio into RAM.
  public static func readChunks(
    from url: URL,
    chunkSize: Int = 32_000,
    handler: (Data) throws -> Void
  ) throws {
    let alignedChunkSize = max(2, chunkSize - (chunkSize % 2))
    guard FileManager.default.fileExists(atPath: url.path) else {
      throw StagedAudioError.fileNotFound
    }
    let handle: FileHandle
    do {
      handle = try FileHandle(forReadingFrom: url)
    } catch {
      throw StagedAudioError.ioFailure(error.localizedDescription)
    }
    defer { try? handle.close() }

    while true {
      let chunk: Data?
      do {
        chunk = try handle.read(upToCount: alignedChunkSize)
      } catch {
        throw StagedAudioError.ioFailure(error.localizedDescription)
      }
      guard let data = chunk, !data.isEmpty else { break }
      try handler(data)
    }
  }

  public static func readAll(from url: URL, maxBytes: Int = maximumBytes) throws -> Data {
    guard FileManager.default.fileExists(atPath: url.path) else {
      throw StagedAudioError.fileNotFound
    }
    let attrs = try FileManager.default.attributesOfItem(atPath: url.path)
    let size = (attrs[.size] as? NSNumber)?.intValue ?? 0
    guard size <= maxBytes else { throw StagedAudioError.exceedsMaxSize }
    let data = try Data(contentsOf: url, options: .mappedIfSafe)
    guard data.count % 2 == 0 else { throw StagedAudioError.invalidFormat }
    return data
  }

  public static func remove(at url: URL) {
    try? FileManager.default.removeItem(at: url)
  }

  @discardableResult
  public static func cleanupExpired(
    in containerURL: URL,
    olderThan maxAge: TimeInterval = retention,
    now: Date = Date()
  ) -> Int {
    let dir = directoryURL(in: containerURL)
    let fm = FileManager.default
    guard (try? fm.attributesOfItem(atPath: dir.path)[.type]) as? FileAttributeType == .typeDirectory,
          let contents = try? fm.contentsOfDirectory(
            at: dir, includingPropertiesForKeys: [.contentModificationDateKey, .isRegularFileKey, .isSymbolicLinkKey],
            options: [.skipsHiddenFiles]
          ) else { return 0 }

    var removedCount = 0
    for item in contents {
      let name = item.lastPathComponent
      let filename = name.hasSuffix(".part") ? String(name.dropLast(5)) : name
      guard UUID(uuidString: String(filename.dropLast(4))) != nil,
            fileURL(in: containerURL, filename: filename) != nil,
            let values = try? item.resourceValues(forKeys: [.contentModificationDateKey, .isRegularFileKey, .isSymbolicLinkKey]),
            values.isRegularFile == true, values.isSymbolicLink == false,
            let modified = values.contentModificationDate, now.timeIntervalSince(modified) > maxAge else { continue }
      do {
        try fm.removeItem(at: item)
        removedCount += 1
      } catch {
        continue
      }
    }
    return removedCount
  }
}
