import Darwin
import Foundation
import OpenLessNativeBridge

/// Lock-free, zero-SQLite, zero-JSON 4096-byte `mmap` cross-process telemetry page
/// shared between `OpenLess` (Main App) and `OpenLessKeyboard` (Keyboard Extension).
///
/// Why this exists:
/// - Eliminates 15–30 Hz SQLite WAL writes & JSON encodes on Host `@MainActor` during recording.
/// - Eliminates 150 ms SQLite polling & `host-heartbeat.json` file opens on Keyboard `@MainActor`.
/// - Eliminates `0xDEAD10CC` SQLite file-lock hazards for live voice telemetry.
/// - The Host is the sole writer process. Keyboard readers decode a private snapshot
///   after the atomic sequence and payload reads agree on a complete write.
public final class SharedMemoryVoiceChannel: @unchecked Sendable {
  public static let defaultFilename = "voice-shm.bin"
  public static let pageSize = 4096

  private static let magicValue: UInt64 = 0x4F4C_5348_4D56_3031 // "OLSHMV01"
  private static let maxPartialUTF8Bytes = 2560
  private static let maxErrorUTF8Bytes = 512
  private static let payloadEnd = Offset.errorBytes + maxErrorUTF8Bytes
  private static let payloadBytes = payloadEnd - Offset.hostPid
  private static let writeLock = NSLock()

  // Fixed byte offsets within the 4096-byte page (all naturally aligned):
  private enum Offset {
    static let magic = 0            // UInt64 (8)
    static let seqLock = 8          // UInt64 (8)
    static let hostPid = 16         // Int32  (4)
    static let hostFlags = 20       // UInt32 (4): bit0=alive, bit1=fg, bit2=pip, bit3=captureReady
    static let hbUpdatedAt = 24     // Double (8)
    static let hbSessionUUID = 32   // 16 bytes
    static let phaseCode = 48       // UInt32 (4): 0=idle,1=preparing,2=recording,3=processing,4=inserting,5=failed
    static let audioLevel = 52      // Float32 (4)
    static let elapsedSeconds = 56  // Double (8)
    static let statusUpdatedAt = 64 // Double (8)
    static let statusSessionUUID = 72 // 16 bytes
    static let partialLen = 88      // UInt32 (4)
    static let errorLen = 92        // UInt32 (4)
    static let partialBytes = 96    // 2560 bytes -> 2656
    static let errorBytes = 2656    // 512 bytes  -> 3168
  }

  private enum HostFlag {
    static let isAlive: UInt32 = 1 << 0
    static let foreground: UInt32 = 1 << 1
    static let pipActive: UInt32 = 1 << 2
    static let captureReady: UInt32 = 1 << 3
    static let hasHeartbeat: UInt32 = 1 << 4
    static let hasStatus: UInt32 = 1 << 5
  }

  public let fileURL: URL
  private let basePointer: UnsafeMutableRawPointer

  public init?(url: URL) {
    let dir = url.deletingLastPathComponent()
    try? FileManager.default.createDirectory(
      at: dir,
      withIntermediateDirectories: true,
      attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication]
    )

    let descriptor = open(url.path, O_RDWR | O_CREAT, S_IRUSR | S_IWUSR)
    guard descriptor >= 0 else { return nil }
    // Closing releases the initialization lock. Neither process needs an open descriptor
    // or a file lock while it is suspended with a mapped page.
    defer { Darwin.close(descriptor) }
    while flock(descriptor, LOCK_EX) != 0 {
      guard errno == EINTR else { return nil }
    }

    var st = stat()
    guard fstat(descriptor, &st) == 0 else { return nil }
    if st.st_size < off_t(Self.pageSize) {
      guard ftruncate(descriptor, off_t(Self.pageSize)) == 0 else { return nil }
    }
    try? FileManager.default.setAttributes(
      [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication],
      ofItemAtPath: url.path
    )

    let mapped = mmap(nil, Self.pageSize, PROT_READ | PROT_WRITE, MAP_SHARED, descriptor, 0)
    guard let mapped, mapped != MAP_FAILED else { return nil }

    // ftruncate zero-fills a new page. Only the magic needs publishing under flock.
    let existingMagic = mapped.load(fromByteOffset: Offset.magic, as: UInt64.self)
    if existingMagic == 0 {
      mapped.storeBytes(of: Self.magicValue, toByteOffset: Offset.magic, as: UInt64.self)
    } else if existingMagic != Self.magicValue {
      munmap(mapped, Self.pageSize)
      return nil
    }
    self.fileURL = url
    self.basePointer = mapped
  }

  deinit {
    munmap(basePointer, Self.pageSize)
  }

  // MARK: - Writer API (~1-2 µs, zero SQLite, zero JSON)

  public func writeHeartbeat(_ heartbeat: HostHeartbeat) {
    withWriteTransaction { ptr in
      ptr.storeBytes(of: heartbeat.pid, toByteOffset: Offset.hostPid, as: Int32.self)
      var flags = ptr.load(fromByteOffset: Offset.hostFlags, as: UInt32.self)
      flags &= ~(HostFlag.isAlive | HostFlag.foreground | HostFlag.pipActive | HostFlag.captureReady)
      flags |= HostFlag.hasHeartbeat
      if heartbeat.isAlive { flags |= HostFlag.isAlive }
      if heartbeat.foreground { flags |= HostFlag.foreground }
      if heartbeat.pipActive { flags |= HostFlag.pipActive }
      if heartbeat.captureReady { flags |= HostFlag.captureReady }
      ptr.storeBytes(of: flags, toByteOffset: Offset.hostFlags, as: UInt32.self)
      ptr.storeBytes(of: heartbeat.updatedAt.timeIntervalSinceReferenceDate, toByteOffset: Offset.hbUpdatedAt, as: Double.self)
      Self.storeUUID(heartbeat.activeSessionID, to: ptr, at: Offset.hbSessionUUID)
    }
  }

  public func writeHostStatus(_ status: VoiceHostStatus) {
    withWriteTransaction { ptr in
      var flags = ptr.load(fromByteOffset: Offset.hostFlags, as: UInt32.self)
      flags |= HostFlag.hasStatus
      ptr.storeBytes(of: flags, toByteOffset: Offset.hostFlags, as: UInt32.self)

      let phaseCode: UInt32
      let errText: String?
      switch status.phase {
      case .idle:
        phaseCode = 0
        errText = status.errorMessage
      case .preparing:
        phaseCode = 1
        errText = status.errorMessage
      case .recording:
        phaseCode = 2
        errText = status.errorMessage
      case .processing:
        phaseCode = 3
        errText = status.errorMessage
      case .inserting, .polishFailed:
        // Recovery text travels in the transactional mailbox, never the live meter.
        phaseCode = 4
        errText = status.errorMessage
      case .failed(let msg):
        phaseCode = 5
        errText = status.errorMessage ?? msg
      }

      ptr.storeBytes(of: phaseCode, toByteOffset: Offset.phaseCode, as: UInt32.self)
      ptr.storeBytes(of: status.level, toByteOffset: Offset.audioLevel, as: Float32.self)
      ptr.storeBytes(of: status.elapsedSeconds, toByteOffset: Offset.elapsedSeconds, as: Double.self)
      ptr.storeBytes(of: status.updatedAt.timeIntervalSinceReferenceDate, toByteOffset: Offset.statusUpdatedAt, as: Double.self)
      Self.storeUUID(status.sessionID, to: ptr, at: Offset.statusSessionUUID)
      Self.storeUTF8(status.partialText, to: ptr, lenOffset: Offset.partialLen, dataOffset: Offset.partialBytes, maxBytes: Self.maxPartialUTF8Bytes)
      Self.storeUTF8(errText, to: ptr, lenOffset: Offset.errorLen, dataOffset: Offset.errorBytes, maxBytes: Self.maxErrorUTF8Bytes)
    }
  }

  // MARK: - Reader API (~1-2 µs, torn-free seqlock)

  public func readHeartbeat() -> HostHeartbeat? {
    readConsistent { ptr in
      let flags = ptr.load(fromByteOffset: Offset.hostFlags, as: UInt32.self)
      guard (flags & HostFlag.hasHeartbeat) != 0 else { return nil }
      let pid = ptr.load(fromByteOffset: Offset.hostPid, as: Int32.self)
      let updatedAt = ptr.load(fromByteOffset: Offset.hbUpdatedAt, as: Double.self)
      let sessionID = Self.loadUUID(from: ptr, at: Offset.hbSessionUUID)
      return HostHeartbeat(
        pid: pid,
        isAlive: (flags & HostFlag.isAlive) != 0,
        foreground: (flags & HostFlag.foreground) != 0,
        pipActive: (flags & HostFlag.pipActive) != 0,
        captureReady: (flags & HostFlag.captureReady) != 0,
        activeSessionID: sessionID,
        updatedAt: Date(timeIntervalSinceReferenceDate: updatedAt)
      )
    } ?? nil
  }

  public func readHostStatus() -> VoiceHostStatus? {
    readConsistent { ptr in
      let flags = ptr.load(fromByteOffset: Offset.hostFlags, as: UInt32.self)
      guard (flags & HostFlag.hasStatus) != 0 else { return nil }
      let phaseCode = ptr.load(fromByteOffset: Offset.phaseCode, as: UInt32.self)
      let level = ptr.load(fromByteOffset: Offset.audioLevel, as: Float32.self)
      let elapsed = ptr.load(fromByteOffset: Offset.elapsedSeconds, as: Double.self)
      let updatedAt = ptr.load(fromByteOffset: Offset.statusUpdatedAt, as: Double.self)
      let sessionID = Self.loadUUID(from: ptr, at: Offset.statusSessionUUID)
      let partial = Self.loadUTF8(from: ptr, lenOffset: Offset.partialLen, dataOffset: Offset.partialBytes, maxBytes: Self.maxPartialUTF8Bytes)
      let error = Self.loadUTF8(from: ptr, lenOffset: Offset.errorLen, dataOffset: Offset.errorBytes, maxBytes: Self.maxErrorUTF8Bytes)
      let phase: VoicePhase = switch phaseCode {
      case 0: .idle
      case 1: .preparing
      case 2: .recording
      case 3: .processing
      case 4: .inserting
      case 5: .failed(error ?? "")
      default: .idle
      }
      return VoiceHostStatus(
        sessionID: sessionID,
        phase: phase,
        level: level,
        elapsedSeconds: elapsed,
        partialText: partial,
        errorMessage: error,
        updatedAt: Date(timeIntervalSinceReferenceDate: updatedAt)
      )
    } ?? nil
  }

  // MARK: - Seqlock & Binary Encoding Primitives

  private func withWriteTransaction(_ body: (UnsafeMutableRawPointer) -> Void) {
    Self.writeLock.lock()
    defer { Self.writeLock.unlock() }
    let sequence = basePointer.advanced(by: Offset.seqLock)
    withUnsafeTemporaryAllocation(byteCount: Self.payloadEnd, alignment: 8) { buffer in
      let snapshot = buffer.baseAddress!
      let payload = snapshot.advanced(by: Offset.hostPid)
      if !OLReadVoicePayload(sequence, payload, Self.payloadBytes) {
        // A previous Host died mid-write. Drop its incomplete snapshot before publishing.
        memset(payload, 0, Self.payloadBytes)
      }
      body(snapshot)
      OLWriteVoicePayload(sequence, payload, Self.payloadBytes)
    }
  }

  private func readConsistent<T>(_ read: (UnsafeMutableRawPointer) -> T) -> T? {
    let sequence = basePointer.advanced(by: Offset.seqLock)
    return withUnsafeTemporaryAllocation(byteCount: Self.payloadEnd, alignment: 8) { buffer in
      let snapshot = buffer.baseAddress!
      let payload = snapshot.advanced(by: Offset.hostPid)
      for _ in 0..<8 {
        if OLReadVoicePayload(sequence, payload, Self.payloadBytes) {
          return read(snapshot)
        }
        sched_yield()
      }
      return nil
    }
  }

  private static func storeUUID(_ uuid: UUID?, to ptr: UnsafeMutableRawPointer, at offset: Int) {
    if let uuid {
      var raw = uuid.uuid
      withUnsafeBytes(of: &raw) { bytes in
        _ = memcpy(ptr.advanced(by: offset), bytes.baseAddress!, 16)
      }
    } else {
      memset(ptr.advanced(by: offset), 0, 16)
    }
  }

  private static func loadUUID(from ptr: UnsafeMutableRawPointer, at offset: Int) -> UUID? {
    var raw: uuid_t = (0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0)
    var allZero = true
    withUnsafeMutableBytes(of: &raw) { dst in
      memcpy(dst.baseAddress!, ptr.advanced(by: offset), 16)
      for byte in dst where byte != 0 {
        allZero = false
        break
      }
    }
    return allZero ? nil : UUID(uuid: raw)
  }

  private static func storeUTF8(
    _ string: String?,
    to ptr: UnsafeMutableRawPointer,
    lenOffset: Int,
    dataOffset: Int,
    maxBytes: Int
  ) {
    guard let string, !string.isEmpty else {
      ptr.storeBytes(of: UInt32(0), toByteOffset: lenOffset, as: UInt32.self)
      return
    }
    var utf8 = Array(string.utf8)
    if utf8.count > maxBytes {
      // Truncate cleanly at a UTF-8 character boundary.
      var end = maxBytes
      while end > 0 && (utf8[end] & 0xC0) == 0x80 {
        end -= 1
      }
      utf8.removeSubrange(end..<utf8.count)
    }
    let count = utf8.count
    ptr.storeBytes(of: UInt32(count), toByteOffset: lenOffset, as: UInt32.self)
    if count > 0 {
      utf8.withUnsafeBytes { src in
        _ = memcpy(ptr.advanced(by: dataOffset), src.baseAddress!, count)
      }
    }
  }

  private static func loadUTF8(
    from ptr: UnsafeMutableRawPointer,
    lenOffset: Int,
    dataOffset: Int,
    maxBytes: Int
  ) -> String? {
    let rawLen = Int(ptr.load(fromByteOffset: lenOffset, as: UInt32.self))
    guard rawLen > 0, rawLen <= maxBytes else { return nil }
    let data = Data(bytes: ptr.advanced(by: dataOffset), count: rawLen)
    return String(data: data, encoding: .utf8)
  }
}
