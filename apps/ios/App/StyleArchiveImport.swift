import Darwin
import Foundation

/// Bounded file reader & staging helper for ZIP style archives.
/// CoreHost owns archive extraction and manifest validation.
nonisolated enum StyleArchiveImport {
  static let maximumBytes = 512 * 1024

  nonisolated enum Failure: LocalizedError, Equatable, Sendable {
    case unsupported
    case oversized
    case invalidStaging
    case unreadable
    case writeFailed
    case cleanupFailed

    var errorDescription: String? {
      switch self {
      case .unsupported: "请选择 ZIP 风格包。"
      case .oversized: "风格包不能超过 512 KiB（或 Core 返回的更小限制）。"
      case .invalidStaging: "Core 私有导入目录不可用，请刷新后重试。"
      case .unreadable: "无法读取此文件，请重新选择文件。"
      case .writeFailed: "无法保存临时风格包；尚未发送导入请求。"
      case .cleanupFailed: "尚未发送导入请求，但临时文件清理失败；请检查应用存储。"
      }
    }
  }

  nonisolated struct Staged: Sendable {
    let url: URL
    var leaf: String { url.lastPathComponent }
    func remove() throws { try FileManager.default.removeItem(at: url) }
  }

  /// Reads a bounded ZIP archive up to `maxBytes` and returns base64-encoded bytes
  /// for the `importStyleArchive` CoreHost action.
  static func readBoundedBase64(from source: URL, maxBytes: Int = maximumBytes) throws -> String {
    try readArchive(from: source, maxBytes: maxBytes).base64EncodedString()
  }

  private static func readArchive(from source: URL, maxBytes: Int) throws -> Data {
    guard source.isFileURL, source.pathExtension.lowercased() == "zip" else {
      throw Failure.unsupported
    }
    let limit = max(0, min(maximumBytes, maxBytes))
    let scoped = source.startAccessingSecurityScopedResource()
    defer { if scoped { source.stopAccessingSecurityScopedResource() } }
    var coordinationError: NSError?
    var result: Result<Data, Error>?
    NSFileCoordinator().coordinate(readingItemAt: source, options: [], error: &coordinationError) { url in
      result = Result { try readLocalArchive(from: url, limit: limit) }
    }
    guard coordinationError == nil, let result else { throw Failure.unreadable }
    return try result.get()
  }

  private static func readLocalArchive(from source: URL, limit: Int) throws -> Data {
    let input = open(source.path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC)
    guard input >= 0 else { throw Failure.unreadable }
    defer { close(input) }

    var metadata = stat()
    guard fstat(input, &metadata) == 0, metadata.st_mode & S_IFMT == S_IFREG else {
      throw Failure.unreadable
    }
    guard metadata.st_size > 0, metadata.st_size <= limit else {
      throw metadata.st_size > limit ? Failure.oversized : Failure.unreadable
    }

    var buffer = [UInt8](repeating: 0, count: 16 * 1024)
    var collected = Data()
    collected.reserveCapacity(Int(metadata.st_size))
    while true {
      try Task.checkCancellation()
      let count = buffer.withUnsafeMutableBytes { bytes in
        Darwin.read(input, bytes.baseAddress, min(bytes.count, limit - collected.count + 1))
      }
      if count == 0 { break }
      if count < 0 {
        if errno == EINTR { continue }
        throw Failure.unreadable
      }
      guard collected.count + count <= limit else { throw Failure.oversized }
      collected.append(contentsOf: buffer[0..<count])
    }
    guard collected.starts(with: [0x50, 0x4B, 0x03, 0x04]) else { throw Failure.unsupported }
    return collected
  }

  static func stage(source: URL, policy: StyleArchivePolicy) throws -> Staged {
    guard source.isFileURL, source.pathExtension.lowercased() == "zip", policy.format == "zip" else {
      throw Failure.unsupported
    }
    guard policy.maxCompressedBytes > 0, policy.stagingDirectory.hasPrefix("/") else {
      throw Failure.invalidStaging
    }
    let archive = try readArchive(from: source, maxBytes: policy.maxCompressedBytes)
    let directory = open(policy.stagingDirectory, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)
    guard directory >= 0 else { throw Failure.invalidStaging }
    defer { close(directory) }
    let leaf = UUID().uuidString + ".zip"
    let output = openat(directory, leaf, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0o600)
    guard output >= 0 else { throw Failure.writeFailed }
    defer { close(output) }
    do {
      try archive.withUnsafeBytes { bytes in
        guard let baseAddress = bytes.baseAddress else { throw Failure.writeFailed }
        var written = 0
        while written < bytes.count {
          try Task.checkCancellation()
          let size = Darwin.write(output, baseAddress.advanced(by: written), bytes.count - written)
          if size < 0 && errno == EINTR { continue }
          guard size > 0 else { throw Failure.writeFailed }
          written += size
        }
      }
      guard fsync(output) == 0 else { throw Failure.writeFailed }
    } catch {
      guard unlinkat(directory, leaf, 0) == 0 || errno == ENOENT else { throw Failure.cleanupFailed }
      throw error
    }
    return Staged(url: URL(fileURLWithPath: policy.stagingDirectory, isDirectory: true).appendingPathComponent(leaf))
  }
}
