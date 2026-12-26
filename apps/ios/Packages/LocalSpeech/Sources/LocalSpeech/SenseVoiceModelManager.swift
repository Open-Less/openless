import CryptoKit
import Foundation

// MARK: - Download Progress and Errors

public struct SenseVoiceModelProgress: Equatable, Sendable {
  public let bytesDownloaded: Int64
  public let totalBytes: Int64
  public let currentFileIndex: Int
  public let totalFiles: Int

  public init(
    bytesDownloaded: Int64,
    totalBytes: Int64,
    currentFileIndex: Int,
    totalFiles: Int
  ) {
    self.bytesDownloaded = max(0, bytesDownloaded)
    self.totalBytes = max(1, totalBytes)
    self.currentFileIndex = currentFileIndex
    self.totalFiles = max(1, totalFiles)
  }

  public var fractionCompleted: Double {
    min(1.0, max(0.0, Double(bytesDownloaded) / Double(totalBytes)))
  }
}

public enum SenseVoiceModelDownloadError: Error, LocalizedError, Sendable {
  case cancelled
  case invalidHTTPStatus(Int)
  case checksumMismatch(file: String)
  case allMirrorsFailed(file: String, lastError: String)
  case storageUnavailable
  case insufficientStorage

  public var errorDescription: String? {
    switch self {
    case .cancelled:
      return "已取消下载离线语音模型。"
    case .invalidHTTPStatus(let code):
      return "离线模型下载失败（HTTP \(code)），请检查网络后重试。"
    case .checksumMismatch(let file):
      return "离线模型校验未通过（\(file)），请重新下载。"
    case .allMirrorsFailed(_, let detail):
      return "离线模型下载失败：\(detail)"
    case .storageUnavailable:
      return "本机存储目录不可用，无法保存离线语音模型。"
    case .insufficientStorage:
      return "本机剩余空间不足，请清理存储空间后重试。"
    }
  }
}

// MARK: - Streaming Download Helper (Zero Memory Buffering)

private final class StreamingFileDownloader: NSObject, URLSessionDownloadDelegate, @unchecked Sendable {
  private let lock = NSLock()
  private let destination: URL
  private let file: SenseVoiceManifestFile
  private var continuation: CheckedContinuation<Void, Error>?
  private var activeTask: URLSessionDownloadTask?
  private var preserved = false
  private var cancelled = false
  private var lastReportedBytes: Int64 = 0
  private var lastReportTime: TimeInterval = 0
  private let onBytesWritten: @Sendable (Int64) -> Void
  private let urlProtocolClasses: [AnyClass]?

  init(
    destination: URL,
    file: SenseVoiceManifestFile,
    urlProtocolClasses: [AnyClass]? = nil,
    onBytesWritten: @escaping @Sendable (Int64) -> Void
  ) {
    self.destination = destination
    self.file = file
    self.urlProtocolClasses = urlProtocolClasses
    self.onBytesWritten = onBytesWritten
  }

  func download(from url: URL) async throws {
    let config = URLSessionConfiguration.ephemeral
    config.timeoutIntervalForRequest = 30
    config.timeoutIntervalForResource = 600
    config.waitsForConnectivity = true
    if let urlProtocolClasses {
      config.protocolClasses = urlProtocolClasses
    }
    let session = URLSession(configuration: config, delegate: self, delegateQueue: nil)
    defer { session.invalidateAndCancel() }

    try await withTaskCancellationHandler {
      try await withCheckedThrowingContinuation { (cont: CheckedContinuation<Void, Error>) in
        lock.lock()
        guard !cancelled else {
          lock.unlock()
          cont.resume(throwing: SenseVoiceModelDownloadError.cancelled)
          return
        }

        var request = URLRequest(url: url)
        request.setValue("OpenLess-iOS/1.0", forHTTPHeaderField: "User-Agent")
        let task = session.downloadTask(with: request)
        continuation = cont
        activeTask = task
        lock.unlock()
        task.resume()
      }
    } onCancel: {
      self.cancel()
    }
  }

  private func cancel() {
    lock.lock()
    cancelled = true
    let task = activeTask
    let cont = continuation
    activeTask = nil
    continuation = nil
    lock.unlock()
    task?.cancel()
    cont?.resume(throwing: SenseVoiceModelDownloadError.cancelled)
  }

  func urlSession(
    _ session: URLSession,
    task: URLSessionTask,
    willPerformHTTPRedirection response: HTTPURLResponse,
    newRequest request: URLRequest,
    completionHandler: @escaping @Sendable (URLRequest?) -> Void
  ) {
    completionHandler(request.url?.scheme?.lowercased() == "https" ? request : nil)
  }

  func urlSession(
    _ session: URLSession,
    downloadTask: URLSessionDownloadTask,
    didWriteData bytesWritten: Int64,
    totalBytesWritten: Int64,
    totalBytesExpectedToWrite: Int64
  ) {
    if totalBytesWritten > file.expectedBytes {
      finish(with: .failure(SenseVoiceModelDownloadError.checksumMismatch(file: file.relativePath)))
      downloadTask.cancel()
      return
    }

    let now = ProcessInfo.processInfo.systemUptime
    lock.lock()
    let shouldEmit = continuation != nil
      && ((now - lastReportTime >= 0.08) || (totalBytesWritten - lastReportedBytes >= 262_144))
    if shouldEmit {
      lastReportTime = now
      lastReportedBytes = totalBytesWritten
    }
    lock.unlock()
    if shouldEmit {
      onBytesWritten(totalBytesWritten)
    }
  }

  func urlSession(
    _ session: URLSession,
    downloadTask: URLSessionDownloadTask,
    didFinishDownloadingTo location: URL
  ) {
    guard let http = downloadTask.response as? HTTPURLResponse else {
      finish(with: .failure(URLError(.badServerResponse)))
      return
    }
    guard (200...299).contains(http.statusCode) else {
      finish(with: .failure(SenseVoiceModelDownloadError.invalidHTTPStatus(http.statusCode)))
      return
    }

    // Keep the move and the cancellation state under one lock so teardown
    // cannot remove staging and then have a late delegate recreate a partial file.
    lock.lock()
    guard continuation != nil else {
      lock.unlock()
      return
    }
    do {
      try FileManager.default.moveItem(at: location, to: destination)
      preserved = true
      lock.unlock()
    } catch {
      lock.unlock()
      finish(with: .failure(error))
    }
  }

  func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
    if let error {
      finish(with: .failure(error))
    } else {
      lock.lock()
      let hasFile = preserved
      lock.unlock()
      finish(with: hasFile ? .success(()) : .failure(SenseVoiceModelDownloadError.storageUnavailable))
    }
  }

  private func finish(with result: Result<Void, Error>) {
    lock.lock()
    let cont = continuation
    continuation = nil
    activeTask = nil
    lock.unlock()
    cont?.resume(with: result)
  }
}

// MARK: - SenseVoiceModelManager

/// Manages on-demand downloading, streaming SHA-256 verification, atomic installation,
/// cancellation, and clean removal of the SenseVoice-Small offline model (~229 MiB).
public actor SenseVoiceModelManager {
  public let installDirectory: URL
  public let format: SenseVoiceModelFormat

  private let manifestFiles: [SenseVoiceManifestFile]
  private let downloadURLsProvider: (@Sendable (SenseVoiceManifestFile, Locale) -> [URL])?
  private let sessionProtocolClasses: [AnyClass]?
  private var activeDownloadTask: Task<Void, Error>?
  private var legacyVerificationTask: Task<Bool, Never>?
  private var isDeleting = false

  public init(
    installDirectory: URL,
    format: SenseVoiceModelFormat = .preferredForCurrentDevice
  ) {
    self.installDirectory = installDirectory
    self.format = format
    self.manifestFiles = format.files
    self.downloadURLsProvider = nil
    self.sessionProtocolClasses = nil
  }

  init(
    installDirectory: URL,
    format: SenseVoiceModelFormat,
    files: [SenseVoiceManifestFile],
    downloadURLs: @escaping @Sendable (SenseVoiceManifestFile, Locale) -> [URL],
    urlProtocolClasses: [AnyClass]
  ) {
    self.installDirectory = installDirectory
    self.format = format
    self.manifestFiles = files
    self.downloadURLsProvider = downloadURLs
    self.sessionProtocolClasses = urlProtocolClasses
  }

  private var stagingDirectory: URL {
    installDirectory
      .deletingLastPathComponent()
      .appendingPathComponent(".\(installDirectory.lastPathComponent).staging", isDirectory: true)
  }

  public var isDownloading: Bool { activeDownloadTask != nil }

  public var isInstalled: Bool {
    get async { await validateInstalledModel() }
  }

  static func isVerifiedInstall(at directory: URL, format: SenseVoiceModelFormat) -> Bool {
    isVerifiedInstall(at: directory, format: format, files: format.files)
  }

  static func isVerifiedInstall(
    at directory: URL,
    format: SenseVoiceModelFormat,
    files: [SenseVoiceManifestFile]
  ) -> Bool {
    guard (try? Data(contentsOf: verificationMarker(in: directory))) == verificationStamp(for: format) else {
      return false
    }
    return files.allSatisfy { hasExpectedSize($0, in: directory) }
  }

  static func hasExpectedSize(_ file: SenseVoiceManifestFile, at url: URL) -> Bool {
    // Use attributesOfItem instead of URL.resourceValues: Foundation caches resourceValues
    // per URL instance (stale size on reused download paths), and lstat rejects symlinks.
    guard let attrs = try? FileManager.default.attributesOfItem(atPath: url.path),
          attrs[.type] as? FileAttributeType == .typeRegular
    else {
      return false
    }
    return (attrs[.size] as? NSNumber)?.int64Value == file.expectedBytes
  }

  private static func hasExpectedSize(_ file: SenseVoiceManifestFile, in directory: URL) -> Bool {
    hasExpectedSize(file, at: directory.appendingPathComponent(file.relativePath))
  }

  private static func verificationMarker(in directory: URL) -> URL {
    directory.appendingPathComponent(".manifest-verified")
  }

  private static func verificationStamp(for format: SenseVoiceModelFormat) -> Data {
    Data("\(format.rawValue) \(format.gitRef)\n".utf8)
  }

  /// Existing installations predate the marker. Recheck them once before accepting them.
  public func validateInstalledModel() async -> Bool {
    guard !isDeleting else { return false }
    if Self.isVerifiedInstall(at: installDirectory, format: format, files: manifestFiles) { return true }
    if let legacyVerificationTask { return await legacyVerificationTask.value }
    let directory = installDirectory
    let format = self.format
    let files = manifestFiles
    guard files.allSatisfy({ Self.hasExpectedSize($0, in: directory) })
    else { return false }

    let task = Task {
      defer { legacyVerificationTask = nil }
      do {
        for file in files {
          guard try await Self.verify(file, in: directory) else { return false }
        }
        try Task.checkCancellation()
        try Self.verificationStamp(for: format).write(to: Self.verificationMarker(in: directory), options: .atomic)
        return true
      } catch {
        return false
      }
    }
    legacyVerificationTask = task
    return await task.value
  }

  /// Total disk bytes currently occupied by the installed model (0 if not installed).
  public func installedSizeBytes() -> Int64 {
    let fm = FileManager.default
    guard fm.fileExists(atPath: installDirectory.path),
          let enumerator = fm.enumerator(
            at: installDirectory,
            includingPropertiesForKeys: [.isRegularFileKey, .fileSizeKey],
            options: [.skipsHiddenFiles]
          )
    else {
      return 0
    }
    var total: Int64 = 0
    for case let url as URL in enumerator {
      if let values = try? url.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey]),
         values.isRegularFile == true,
         let size = values.fileSize
      {
        total += Int64(size)
      }
    }
    return total
  }

  /// Downloads all model files into staging with mirror fallback + streaming SHA-256 verification,
  /// skipping any already-verified staged files, then atomically promotes into `installDirectory`.
  public func downloadModel(
    locale: Locale = .current,
    onProgress: @escaping @Sendable (SenseVoiceModelProgress) -> Void
  ) async throws {
    try Task.checkCancellation()
    guard !isDeleting else { throw SenseVoiceModelDownloadError.cancelled }
    if let existing = activeDownloadTask {
      try await existing.value
      try Task.checkCancellation()
      return
    }

    let task = Task<Void, Error> {
      defer { activeDownloadTask = nil }
      do {
        try await performDownload(locale: locale, onProgress: onProgress)
      } catch is CancellationError {
        throw SenseVoiceModelDownloadError.cancelled
      }
    }
    activeDownloadTask = task
    try await withTaskCancellationHandler {
      try await task.value
    } onCancel: {
      task.cancel()
    }
  }

  public func cancelDownload() async {
    guard let task = activeDownloadTask else { return }
    task.cancel()
    _ = await task.result
  }

  /// Stops all writers before removing installed and staged files.
  public func deleteModel() async throws {
    guard !isDeleting else { throw SenseVoiceModelDownloadError.cancelled }
    isDeleting = true
    defer { isDeleting = false }

    legacyVerificationTask?.cancel()
    await cancelDownload()
    _ = await legacyVerificationTask?.value

    let fm = FileManager.default
    if fm.fileExists(atPath: installDirectory.path) {
      try fm.removeItem(at: installDirectory)
    }
    if fm.fileExists(atPath: stagingDirectory.path) {
      try fm.removeItem(at: stagingDirectory)
    }
  }

  // MARK: - Internal Pipeline

  private func performDownload(
    locale: Locale,
    onProgress: @escaping @Sendable (SenseVoiceModelProgress) -> Void
  ) async throws {
    try Task.checkCancellation()
    // Register the download before suspending for legacy verification so delete/cancel
    // cannot return and leave a pending request free to recreate the model.
    let installed = await validateInstalledModel()
    try Task.checkCancellation()
    if installed {
      let totalBytes = manifestFiles.reduce(0) { $0 + $1.expectedBytes }
      onProgress(
        SenseVoiceModelProgress(
          bytesDownloaded: totalBytes,
          totalBytes: totalBytes,
          currentFileIndex: manifestFiles.count,
          totalFiles: manifestFiles.count
        )
      )
      return
    }
    let fm = FileManager.default
    let parentDir = installDirectory.deletingLastPathComponent()
    try fm.createDirectory(at: parentDir, withIntermediateDirectories: true)
    try fm.createDirectory(at: stagingDirectory, withIntermediateDirectories: true)

    let partialFile = stagingDirectory.appendingPathComponent(".download.part")
    try? fm.removeItem(at: partialFile)
    defer { try? fm.removeItem(at: partialFile) }

    let files = manifestFiles
    let totalBytes = files.reduce(0) { $0 + $1.expectedBytes }
    var completedBytes: Int64 = 0

    // Pre-scan staging for already verified files (free resume after transient drops).
    var verifiedPaths = Set<String>()
    for file in files {
      if try await Self.verify(file, in: stagingDirectory) {
        verifiedPaths.insert(file.relativePath)
        completedBytes += file.expectedBytes
      }
    }

    if completedBytes < totalBytes {
      // URLSession and staging may both hold a copy during a download.
      let resources = try parentDir.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey])
      let filesystem = try fm.attributesOfFileSystem(forPath: parentDir.path)
      let available = resources.volumeAvailableCapacityForImportantUsage
        ?? (filesystem[.systemFreeSize] as? NSNumber)?.int64Value
      let required = 2 * (totalBytes - completedBytes) + 64 * 1_048_576
      guard let available, available >= required else {
        throw SenseVoiceModelDownloadError.insufficientStorage
      }
    }

    onProgress(
      SenseVoiceModelProgress(
        bytesDownloaded: completedBytes,
        totalBytes: totalBytes,
        currentFileIndex: verifiedPaths.count,
        totalFiles: files.count
      )
    )

    for (index, file) in files.enumerated() {
      try Task.checkCancellation()
      if verifiedPaths.contains(file.relativePath) {
        continue
      }

      let stagedFile = stagingDirectory.appendingPathComponent(file.relativePath)
      try fm.createDirectory(at: stagedFile.deletingLastPathComponent(), withIntermediateDirectories: true)

      let urls = downloadURLsProvider?(file, locale) ?? format.downloadURLs(for: file, locale: locale)
      var lastErrorDetail = "未知网络错误"
      var downloadedVerified = false

      mirrorLoop: for url in urls {
        for attempt in 1...2 {
          try Task.checkCancellation()
          let baseBytes = completedBytes
          let downloader = StreamingFileDownloader(
            destination: partialFile,
            file: file,
            urlProtocolClasses: sessionProtocolClasses
          ) { fileBytes in
            onProgress(
              SenseVoiceModelProgress(
                bytesDownloaded: baseBytes + fileBytes,
                totalBytes: totalBytes,
                currentFileIndex: index + 1,
                totalFiles: files.count
              )
            )
          }
          do {
            defer { try? fm.removeItem(at: partialFile) }
            try await downloader.download(from: url)
            guard try await Self.verify(file, at: partialFile) else {
              throw SenseVoiceModelDownloadError.checksumMismatch(file: file.relativePath)
            }

            try Task.checkCancellation()
            try? fm.removeItem(at: stagedFile)
            try fm.moveItem(at: partialFile, to: stagedFile)
            downloadedVerified = true
            break mirrorLoop
          } catch {
            try Task.checkCancellation()
            if case SenseVoiceModelDownloadError.cancelled = error { throw error }
            lastErrorDetail = error.localizedDescription
          }
          if attempt < 2 {
            try await Task.sleep(for: .milliseconds(500))
          }
        }
      }

      guard downloadedVerified else {
        throw SenseVoiceModelDownloadError.allMirrorsFailed(
          file: file.relativePath,
          lastError: lastErrorDetail
        )
      }

      completedBytes += file.expectedBytes
      onProgress(
        SenseVoiceModelProgress(
          bytesDownloaded: completedBytes,
          totalBytes: totalBytes,
          currentFileIndex: index + 1,
          totalFiles: files.count
        )
      )
    }

    try Task.checkCancellation()

    try Self.verificationStamp(for: format).write(to: Self.verificationMarker(in: stagingDirectory), options: .atomic)

    // Set the backup exclusion on staging so it is present from the moment of installation.
    var resourceValues = URLResourceValues()
    resourceValues.isExcludedFromBackup = true
    var staging = stagingDirectory
    try? staging.setResourceValues(resourceValues)
    if fm.fileExists(atPath: installDirectory.path) {
      _ = try fm.replaceItemAt(installDirectory, withItemAt: staging, options: .usingNewMetadataOnly)
    } else {
      try fm.moveItem(at: staging, to: installDirectory)
    }

    onProgress(
      SenseVoiceModelProgress(
        bytesDownloaded: totalBytes,
        totalBytes: totalBytes,
        currentFileIndex: files.count,
        totalFiles: files.count
      )
    )
  }

  static func verify(_ file: SenseVoiceManifestFile, at url: URL) async throws -> Bool {
    guard hasExpectedSize(file, at: url) else { return false }
    do {
      return try await hashOffActor(url) == file.sha256
    } catch is CancellationError {
      throw CancellationError()
    } catch {
      return false
    }
  }

  private static func verify(_ file: SenseVoiceManifestFile, in directory: URL) async throws -> Bool {
    try await verify(file, at: directory.appendingPathComponent(file.relativePath))
  }

  private static func hashOffActor(_ url: URL) async throws -> String {
    let task = Task.detached(priority: .utility) { try sha256Hex(ofFileAt: url) }
    return try await withTaskCancellationHandler {
      try await task.value
    } onCancel: {
      task.cancel()
    }
  }

  /// Streaming SHA-256 checksum over a disk file using 256 KiB chunks (zero memory spike).
  public static func sha256Hex(ofFileAt url: URL) throws -> String {
    let handle = try FileHandle(forReadingFrom: url)
    defer { try? handle.close() }
    var hasher = SHA256()
    while true {
      try Task.checkCancellation()
      let chunk = try autoreleasepool { () -> Data? in
        try handle.read(upToCount: 256 * 1024)
      }
      guard let chunk, !chunk.isEmpty else { break }
      hasher.update(data: chunk)
    }
    return hasher.finalize().map { String(format: "%02x", $0) }.joined()
  }
}
