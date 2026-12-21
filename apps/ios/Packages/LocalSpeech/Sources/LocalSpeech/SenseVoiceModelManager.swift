import CryptoKit
import Foundation

// MARK: - On-Demand SenseVoice Model Manifest & Progress Types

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

public struct SenseVoiceManifestFile: Equatable, Sendable {
  public let relativePath: String
  public let expectedBytes: Int64
  public let sha256: String

  public init(relativePath: String, expectedBytes: Int64, sha256: String) {
    self.relativePath = relativePath
    self.expectedBytes = expectedBytes
    self.sha256 = sha256
  }
}

public enum SenseVoiceModelFormat: String, Equatable, Sendable {
  /// CoreML ANE INT8 package for iOS 17+ / macOS 14+ (~229 MiB).
  case coreMLANE
  /// Sherpa-ONNX INT8 package for iOS 16 fallback (~229 MiB).
  case onnxINT8

  public static var preferredForCurrentDevice: SenseVoiceModelFormat {
    #if canImport(CoreML)
    if #available(iOS 17.0, macOS 14.0, *) {
      return .coreMLANE
    }
    #endif
    return .onnxINT8
  }

  public var huggingFaceRepo: String {
    switch self {
    case .coreMLANE:
      return "FluidInference/sensevoice-small-coreml"
    case .onnxINT8:
      return "csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17"
    }
  }

  public var gitRef: String {
    switch self {
    case .coreMLANE:
      return "74bdbe74b2258f25b5400db72f6cbfbef7c74ded"
    case .onnxINT8:
      return "2365baeacb507f821a0c8120fcee3d484dba7a07"
    }
  }

  public var files: [SenseVoiceManifestFile] {
    switch self {
    case .coreMLANE:
      return [
        SenseVoiceManifestFile(
          relativePath: "vocab.json",
          expectedBytes: 352_064,
          sha256: "a2594fc1474e78973149cba8cd1f603ebed8c39c7decb470631f66e70ce58e97"
        ),
        SenseVoiceManifestFile(
          relativePath: "SenseVoicePreprocessor.mlmodelc/analytics/coremldata.bin",
          expectedBytes: 243,
          sha256: "5bdb0b132e48c7e852ec18eeba7e217b6cb7153e6a939ce76b5ed17242e956dd"
        ),
        SenseVoiceManifestFile(
          relativePath: "SenseVoicePreprocessor.mlmodelc/coremldata.bin",
          expectedBytes: 330,
          sha256: "e64cc73b2a9b01bad799a23874bc20dba3cf3342c23e3f60012c3e884f682944"
        ),
        SenseVoiceManifestFile(
          relativePath: "SenseVoicePreprocessor.mlmodelc/model.mil",
          expectedBytes: 15_008,
          sha256: "1b9b18be0a35b11165269b1ca071a30af736deb314d8bd82d9540c769137a70e"
        ),
        SenseVoiceManifestFile(
          relativePath: "SenseVoicePreprocessor.mlmodelc/weights/weight.bin",
          expectedBytes: 3_037_504,
          sha256: "69c630a115da5e4db36ec41662f0b776c0ef33ec6776d86f8cdaaba022518396"
        ),
        SenseVoiceManifestFile(
          relativePath: "SenseVoiceSmall_int8.mlmodelc/analytics/coremldata.bin",
          expectedBytes: 243,
          sha256: "ab5e9ee0d49e1f88838f1c2178cbe58a20dac12b50c4da803a75a54c6229845a"
        ),
        SenseVoiceManifestFile(
          relativePath: "SenseVoiceSmall_int8.mlmodelc/coremldata.bin",
          expectedBytes: 436,
          sha256: "55ef1c194e641418817d7d07f6bfbd8032571e800b81264caba37eb63a95335b"
        ),
        SenseVoiceManifestFile(
          relativePath: "SenseVoiceSmall_int8.mlmodelc/model.mil",
          expectedBytes: 1_134_696,
          sha256: "015fe7242a15eeb2fc0ca7f908ca3a09a5826b36e7d7f704803c8bbe60c1a148"
        ),
        SenseVoiceManifestFile(
          relativePath: "SenseVoiceSmall_int8.mlmodelc/weights/weight.bin",
          expectedBytes: 235_373_118,
          sha256: "dab122c65d5043cba5b47561d5c1d3a049dd123c662e802d9dbce8fdd0505a38"
        ),
      ]
    case .onnxINT8:
      return [
        SenseVoiceManifestFile(
          relativePath: "tokens.txt",
          expectedBytes: 315_894,
          sha256: "f449eb28dc567533d7fa59be34e2abca8784f771850c78a47fb731a31429a1dc"
        ),
        SenseVoiceManifestFile(
          relativePath: "model.int8.onnx",
          expectedBytes: 239_233_841,
          sha256: "c71f0ce00bec95b07744e116345e33d8cbbe08cef896382cf907bf4b51a2cd51"
        ),
      ]
    }
  }

  public var totalExpectedBytes: Int64 {
    files.reduce(0) { $0 + $1.expectedBytes }
  }

  /// Returns ordered download mirror base URLs, preferring `hf-mirror.com` in Mainland China
  /// locales and falling back automatically to `huggingface.co` (or vice versa).
  public static func orderedMirrorOrigins(locale: Locale = .current) -> [String] {
    let region: String?
    if #available(iOS 16.0, macOS 13.0, *) {
      region = locale.region?.identifier.uppercased()
    } else {
      region = locale.regionCode?.uppercased()
    }
    let preferChinaMirror = region == "CN" || locale.identifier.lowercased().hasPrefix("zh_cn") || locale.identifier.lowercased().hasPrefix("zh-hans")
    if preferChinaMirror {
      return ["https://hf-mirror.com", "https://huggingface.co"]
    }
    return ["https://huggingface.co", "https://hf-mirror.com"]
  }

  public func downloadURLs(for file: SenseVoiceManifestFile, locale: Locale = .current) -> [URL] {
    Self.orderedMirrorOrigins(locale: locale).compactMap { origin in
      URL(string: "\(origin)/\(huggingFaceRepo)/resolve/\(gitRef)/\(file.relativePath)?download=true")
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

  init(destination: URL, file: SenseVoiceManifestFile, onBytesWritten: @escaping @Sendable (Int64) -> Void) {
    self.destination = destination
    self.file = file
    self.onBytesWritten = onBytesWritten
  }

  func download(from url: URL) async throws {
    let config = URLSessionConfiguration.ephemeral
    config.timeoutIntervalForRequest = 30
    config.timeoutIntervalForResource = 600
    config.waitsForConnectivity = true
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

  private var activeDownloadTask: Task<Void, Error>?
  private var legacyVerificationTask: Task<Bool, Never>?
  private var isDeleting = false

  public init(
    installDirectory: URL,
    format: SenseVoiceModelFormat = .preferredForCurrentDevice
  ) {
    self.installDirectory = installDirectory
    self.format = format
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
    guard (try? Data(contentsOf: verificationMarker(in: directory))) == verificationStamp(for: format) else {
      return false
    }
    return format.files.allSatisfy { hasExpectedSize($0, in: directory) }
  }

  private static func hasExpectedSize(_ file: SenseVoiceManifestFile, in directory: URL) -> Bool {
    let url = directory.appendingPathComponent(file.relativePath)
    guard let attrs = try? FileManager.default.attributesOfItem(atPath: url.path),
          attrs[.type] as? FileAttributeType == .typeRegular
    else {
      return false
    }
    return (attrs[.size] as? NSNumber)?.int64Value == file.expectedBytes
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
    if Self.isVerifiedInstall(at: installDirectory, format: format) { return true }
    if let legacyVerificationTask { return await legacyVerificationTask.value }
    let directory = installDirectory
    let format = self.format
    guard format.files.allSatisfy({ Self.hasExpectedSize($0, in: directory) })
    else { return false }

    let task = Task {
      defer { legacyVerificationTask = nil }
      do {
        for file in format.files {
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
      onProgress(
        SenseVoiceModelProgress(
          bytesDownloaded: format.totalExpectedBytes,
          totalBytes: format.totalExpectedBytes,
          currentFileIndex: format.files.count,
          totalFiles: format.files.count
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

    let files = format.files
    let totalBytes = format.totalExpectedBytes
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

      let urls = format.downloadURLs(for: file, locale: locale)
      var lastErrorDetail = "未知网络错误"
      var downloadedVerified = false

      mirrorLoop: for url in urls {
        for attempt in 1...2 {
          try Task.checkCancellation()
          let baseBytes = completedBytes
          let downloader = StreamingFileDownloader(destination: partialFile, file: file) { fileBytes in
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
            let size = try partialFile.resourceValues(forKeys: [.fileSizeKey]).fileSize
            guard size.map(Int64.init) == file.expectedBytes,
                  try await Self.hashOffActor(partialFile) == file.sha256
            else {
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

  private static func verify(_ file: SenseVoiceManifestFile, in directory: URL) async throws -> Bool {
    guard hasExpectedSize(file, in: directory) else { return false }
    do {
      return try await hashOffActor(directory.appendingPathComponent(file.relativePath)) == file.sha256
    } catch is CancellationError {
      throw CancellationError()
    } catch {
      return false
    }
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
