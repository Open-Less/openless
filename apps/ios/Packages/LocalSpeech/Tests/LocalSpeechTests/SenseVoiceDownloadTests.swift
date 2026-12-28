import CryptoKit
import Foundation
import Testing
@testable import LocalSpeech

// MARK: - Offline Stub URLProtocol

private struct StubResponse: Sendable {
  let statusCode: Int
  let body: Data
}

private final class StubURLProtocol: URLProtocol, @unchecked Sendable {
  typealias Handler = @Sendable (URLRequest) -> StubResponse

  private static let handlers = LockedBox<[String: Handler]>([:])

  static func register(host: String, handler: @escaping Handler) {
    handlers.withLock { $0[host] = handler }
  }

  static func unregister(host: String) {
    _ = handlers.withLock { $0.removeValue(forKey: host) }
  }

  override class func canInit(with request: URLRequest) -> Bool { true }
  override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

  override func startLoading() {
    guard let url = request.url, let host = url.host else {
      client?.urlProtocol(self, didFailWithError: URLError(.badURL))
      return
    }
    guard let handler = Self.handlers.withLock({ $0[host] }) else {
      client?.urlProtocol(self, didFailWithError: URLError(.cannotFindHost))
      return
    }

    let result = handler(request)
    guard let response = HTTPURLResponse(
      url: url,
      statusCode: result.statusCode,
      httpVersion: "HTTP/1.1",
      headerFields: ["Content-Length": String(result.body.count)]
    ) else {
      client?.urlProtocol(self, didFailWithError: URLError(.badServerResponse))
      return
    }
    client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
    if !result.body.isEmpty {
      client?.urlProtocol(self, didLoad: result.body)
    }
    client?.urlProtocolDidFinishLoading(self)
  }

  override func stopLoading() {}
}

private struct DownloadFixture {
  let root: URL
  let installDirectory: URL
  let stagingDirectory: URL
  let partialFile: URL
  let host: String

  init() {
    root = FileManager.default.temporaryDirectory.appendingPathComponent("sensevoice-dl-\(UUID().uuidString)")
    installDirectory = root.appendingPathComponent("model", isDirectory: true)
    stagingDirectory = root.appendingPathComponent(".model.staging", isDirectory: true)
    partialFile = stagingDirectory.appendingPathComponent(".download.part")
    host = "\(UUID().uuidString.lowercased()).invalid"
  }

  func makeManifest(relativePath: String, byte: UInt8, count: Int) -> (SenseVoiceManifestFile, Data) {
    let data = Data((0..<count).map { UInt8((Int(byte) + $0) & 0xFF) })
    let sha = SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
    return (SenseVoiceManifestFile(relativePath: relativePath, expectedBytes: Int64(count), sha256: sha), data)
  }

  func makeCorruptData(sameSizeAs data: Data) -> Data {
    var corrupted = data
    corrupted[0] ^= 0xFF
    return corrupted
  }

  func makeManager(
    format: SenseVoiceModelFormat = .coreMLANE,
    files: [SenseVoiceManifestFile],
    handler: @escaping StubURLProtocol.Handler
  ) -> SenseVoiceModelManager {
    StubURLProtocol.register(host: host, handler: handler)
    let testHost = host
    return SenseVoiceModelManager(
      installDirectory: installDirectory,
      format: format,
      files: files,
      downloadURLs: { file, _ in
        [
          URL(string: "https://\(testHost)/mirror1/\(file.relativePath)")!,
          URL(string: "https://\(testHost)/mirror2/\(file.relativePath)")!,
        ]
      },
      urlProtocolClasses: [StubURLProtocol.self]
    )
  }

  func cleanup() {
    StubURLProtocol.unregister(host: host)
    try? FileManager.default.removeItem(at: root)
  }

  func isRegularFile(_ url: URL) -> Bool {
    guard let attrs = try? FileManager.default.attributesOfItem(atPath: url.path) else {
      return false
    }
    return attrs[.type] as? FileAttributeType == .typeRegular
  }

  static func relativePath(from url: URL) -> String {
    let prefix = url.pathComponents[1]
    return url.path.replacingOccurrences(of: "/\(prefix)/", with: "")
  }
}

// MARK: - Tests

@Suite("SenseVoice download verification")
struct SenseVoiceDownloadTests {
  @Test("Multi-file download reuses one partial URL across distinct file sizes")
  func reusedDownloadURLWithDifferentSizes() async throws {
    let fixture = DownloadFixture()
    defer { fixture.cleanup() }

    let (file1, data1) = fixture.makeManifest(relativePath: "vocab.json", byte: 11, count: 37)
    let (file2, data2) = fixture.makeManifest(relativePath: "nested/weights.bin", byte: 53, count: 4096)
    let (file3, data3) = fixture.makeManifest(relativePath: "nested/meta.bin", byte: 97, count: 13)
    let payloads = [
      file1.relativePath: data1,
      file2.relativePath: data2,
      file3.relativePath: data3,
    ]
    let counts = LockedBox<[String: Int]>([:])

    let manager = fixture.makeManager(files: [file1, file2, file3]) { request in
      let key = DownloadFixture.relativePath(from: request.url!)
      counts.withLock { $0[key, default: 0] += 1 }
      return StubResponse(statusCode: 200, body: payloads[key]!)
    }

    let finalProgress = LockedBox<SenseVoiceModelProgress?>(nil)
    try await manager.downloadModel { progress in
      finalProgress.value = progress
    }

    #expect(counts.value == [file1.relativePath: 1, file2.relativePath: 1, file3.relativePath: 1])
    #expect(!FileManager.default.fileExists(atPath: fixture.partialFile.path))
    #expect(!FileManager.default.fileExists(atPath: fixture.stagingDirectory.path))
    #expect(await manager.isInstalled)
    #expect(await manager.validateInstalledModel())

    for (file, data) in [(file1, data1), (file2, data2), (file3, data3)] {
      let installed = fixture.installDirectory.appendingPathComponent(file.relativePath)
      #expect(fixture.isRegularFile(installed))
      #expect(try Data(contentsOf: installed) == data)
    }

    #expect(finalProgress.value?.fractionCompleted == 1.0)
    #expect(finalProgress.value?.currentFileIndex == 3)
    #expect(finalProgress.value?.totalFiles == 3)
  }

  @Test("HTTP, truncated, oversized, and SHA failures clean partial files, exhaust mirrors, and resume verified staging")
  func retryCleansPartialFileAndResumesVerifiedStaging() async throws {
    let fixture = DownloadFixture()
    defer { fixture.cleanup() }

    let (file1, data1) = fixture.makeManifest(relativePath: "first.bin", byte: 3, count: 37)
    let (file2, data2) = fixture.makeManifest(relativePath: "second.bin", byte: 9, count: 256)
    let truncated2 = Data(data2.prefix(100))
    let oversized2 = data2 + Data([0xAA])
    let corrupt2 = fixture.makeCorruptData(sameSizeAs: data2)
    let state = LockedBox<(serveValid: Bool, attempts: [String: Int], partialPresentOnRetry: [Bool])>(
      (false, [:], [])
    )

    let manager = fixture.makeManager(files: [file1, file2]) { request in
      let key = DownloadFixture.relativePath(from: request.url!)
      let (serveValid, attempt) = state.withLock { value -> (Bool, Int) in
        let next = value.attempts[key, default: 0] + 1
        value.attempts[key] = next
        if key == file2.relativePath && next > 1 {
          value.partialPresentOnRetry.append(FileManager.default.fileExists(atPath: fixture.partialFile.path))
        }
        return (value.serveValid, next)
      }

      if key == file1.relativePath {
        return StubResponse(statusCode: 200, body: data1)
      }
      if serveValid {
        return StubResponse(statusCode: 200, body: data2)
      }
      switch attempt {
      case 1: return StubResponse(statusCode: 500, body: Data())
      case 2: return StubResponse(statusCode: 200, body: truncated2)
      case 3: return StubResponse(statusCode: 200, body: oversized2)
      default: return StubResponse(statusCode: 200, body: corrupt2)
      }
    }

    do {
      try await manager.downloadModel { _ in }
      Issue.record("Expected allMirrorsFailed after exhausting 4 failing attempts")
    } catch SenseVoiceModelDownloadError.allMirrorsFailed(let file, let lastError) {
      #expect(file == file2.relativePath)
      #expect(lastError == SenseVoiceModelDownloadError.checksumMismatch(file: file2.relativePath).localizedDescription)
    }

    let firstSnapshot = state.value
    #expect(firstSnapshot.attempts == [file1.relativePath: 1, file2.relativePath: 4])
    #expect(firstSnapshot.partialPresentOnRetry == [false, false, false])
    #expect(!FileManager.default.fileExists(atPath: fixture.partialFile.path))
    #expect(!FileManager.default.fileExists(atPath: fixture.installDirectory.path))

    // Resume must skip already-verified staged file1 and download only file2.
    state.withLock {
      $0.serveValid = true
      $0.attempts.removeAll()
    }
    try await manager.downloadModel { _ in }

    #expect(state.value.attempts == [file2.relativePath: 1])
    #expect(await manager.isInstalled)
    for (file, data) in [(file1, data1), (file2, data2)] {
      let installed = fixture.installDirectory.appendingPathComponent(file.relativePath)
      #expect(fixture.isRegularFile(installed))
      #expect(try Data(contentsOf: installed) == data)
    }
  }

  @Test("Shared verifier handles reused URL rewrites and rejects symlinks in verify, pre-install, and staging")
  func sharedVerificationReusedURLAndRejectsSymlinks() async throws {
    let fixture = DownloadFixture()
    defer { fixture.cleanup() }

    let fm = FileManager.default
    try fm.createDirectory(at: fixture.root, withIntermediateDirectories: true)

    let (fileA, dataA) = fixture.makeManifest(relativePath: "a.bin", byte: 13, count: 37)
    let (fileB, dataB) = fixture.makeManifest(relativePath: "b.bin", byte: 29, count: 512)
    let corruptB = fixture.makeCorruptData(sameSizeAs: dataB)

    // Reuse one URL instance after priming URL.resourceValues(.fileSizeKey).
    let reusable = fixture.root.appendingPathComponent("reusable.part")
    try dataA.write(to: reusable)
    #expect(try reusable.resourceValues(forKeys: [.fileSizeKey]).fileSize == dataA.count)
    #expect(SenseVoiceModelManager.hasExpectedSize(fileA, at: reusable))
    #expect(try await SenseVoiceModelManager.verify(fileA, at: reusable))

    try fm.removeItem(at: reusable)
    try dataB.write(to: reusable)
    #expect(SenseVoiceModelManager.hasExpectedSize(fileB, at: reusable))
    #expect(try await SenseVoiceModelManager.verify(fileB, at: reusable))
    #expect(!SenseVoiceModelManager.hasExpectedSize(fileA, at: reusable))
    #expect(try await !SenseVoiceModelManager.verify(fileA, at: reusable))

    // Same size, wrong hash.
    try fm.removeItem(at: reusable)
    try corruptB.write(to: reusable)
    #expect(SenseVoiceModelManager.hasExpectedSize(fileB, at: reusable))
    #expect(try await !SenseVoiceModelManager.verify(fileB, at: reusable))

    // Symlink to a valid regular file must be rejected.
    let realTarget = fixture.root.appendingPathComponent("real-b.bin")
    try dataB.write(to: realTarget)
    try fm.removeItem(at: reusable)
    try fm.createSymbolicLink(at: reusable, withDestinationURL: realTarget)
    #expect(!SenseVoiceModelManager.hasExpectedSize(fileB, at: reusable))
    #expect(try await !SenseVoiceModelManager.verify(fileB, at: reusable))

    // Pre-installed directory rejects symlinks even when the verification marker matches.
    let preinstalled = fixture.root.appendingPathComponent("preinstalled", isDirectory: true)
    try fm.createDirectory(at: preinstalled, withIntermediateDirectories: true)
    let preA = preinstalled.appendingPathComponent(fileA.relativePath)
    let preB = preinstalled.appendingPathComponent(fileB.relativePath)
    try dataA.write(to: preA)
    try fm.createSymbolicLink(at: preB, withDestinationURL: realTarget)
    let marker = preinstalled.appendingPathComponent(".manifest-verified")
    try Data("\(SenseVoiceModelFormat.coreMLANE.rawValue) \(SenseVoiceModelFormat.coreMLANE.gitRef)\n".utf8)
      .write(to: marker)

    let preinstallManager = SenseVoiceModelManager(
      installDirectory: preinstalled,
      format: .coreMLANE,
      files: [fileA, fileB],
      downloadURLs: { _, _ in [] },
      urlProtocolClasses: [StubURLProtocol.self]
    )
    #expect(!SenseVoiceModelManager.isVerifiedInstall(at: preinstalled, format: .coreMLANE, files: [fileA, fileB]))
    #expect(await !preinstallManager.isInstalled)
    #expect(await !preinstallManager.validateInstalledModel())

    // Legacy pre-install (no marker): wrong hash fails without writing marker; valid files pass.
    try fm.removeItem(at: marker)
    try fm.removeItem(at: preB)
    try corruptB.write(to: preB)
    #expect(await !preinstallManager.validateInstalledModel())
    #expect(!fm.fileExists(atPath: marker.path))
    try fm.removeItem(at: preB)
    try dataB.write(to: preB)
    #expect(await preinstallManager.validateInstalledModel())
    #expect(fm.fileExists(atPath: marker.path))

    // Staging pre-scan rejects symlinked staged file, skips valid regular file, and removes symlinked .download.part.
    try fm.createDirectory(at: fixture.stagingDirectory, withIntermediateDirectories: true)
    let externalA = fixture.root.appendingPathComponent("external-a.bin")
    let sentinel = fixture.root.appendingPathComponent("sentinel.bin")
    try dataA.write(to: externalA)
    try Data([0x7F]).write(to: sentinel)
    try fm.createSymbolicLink(
      at: fixture.stagingDirectory.appendingPathComponent(fileA.relativePath),
      withDestinationURL: externalA
    )
    try dataB.write(to: fixture.stagingDirectory.appendingPathComponent(fileB.relativePath))
    try fm.createSymbolicLink(at: fixture.partialFile, withDestinationURL: sentinel)

    let requests = LockedBox<[String]>([])
    let stagingManager = fixture.makeManager(files: [fileA, fileB]) { request in
      let key = DownloadFixture.relativePath(from: request.url!)
      requests.withLock { $0.append(key) }
      return StubResponse(statusCode: 200, body: key == fileA.relativePath ? dataA : dataB)
    }

    try await stagingManager.downloadModel { _ in }

    #expect(requests.value == [fileA.relativePath])
    #expect(try Data(contentsOf: externalA) == dataA)
    #expect(try Data(contentsOf: sentinel) == Data([0x7F]))
    for (file, data) in [(fileA, dataA), (fileB, dataB)] {
      let installed = fixture.installDirectory.appendingPathComponent(file.relativePath)
      #expect(fixture.isRegularFile(installed))
      #expect(try Data(contentsOf: installed) == data)
    }
  }
}
