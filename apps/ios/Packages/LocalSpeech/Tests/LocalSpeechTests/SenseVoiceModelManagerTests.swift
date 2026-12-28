import Foundation
import Testing
@testable import LocalSpeech

@Suite("SenseVoice model installation")
struct SenseVoiceModelManagerTests {
  @Test("Every model mirror uses HTTPS and an immutable revision", arguments: [SenseVoiceModelFormat.coreMLANE, .onnxINT8])
  func pinnedManifest(format: SenseVoiceModelFormat) {
    #expect(format.gitRef.count == 40 && format.gitRef.allSatisfy(\.isHexDigit))
    for file in format.files {
      let urls = format.downloadURLs(for: file)
      #expect(urls.count == 2)
      for url in urls {
        #expect(url.scheme == "https")
        #expect(url.path.contains("/resolve/\(format.gitRef)/"))
      }
    }
  }

  @Test("Cancelling at initial progress cleans partial data and leaves the previous install intact")
  func cancelBeforeNetwork() async throws {
    let fm = FileManager.default
    let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? fm.removeItem(at: root) }
    let directory = root.appendingPathComponent("model")
    let staging = root.appendingPathComponent(".model.staging")
    let partial = staging.appendingPathComponent(".download.part")
    let previous = directory.appendingPathComponent("tokens.txt")
    try fm.createDirectory(at: directory, withIntermediateDirectories: true)
    try fm.createDirectory(at: staging, withIntermediateDirectories: true)
    try Data([1]).write(to: previous)
    try Data([2]).write(to: partial)
    let manager = SenseVoiceModelManager(installDirectory: directory, format: .onnxINT8)
    do {
      try await manager.downloadModel { _ in
        withUnsafeCurrentTask { $0?.cancel() }
      }
      Issue.record("Cancelled download succeeded")
    } catch SenseVoiceModelDownloadError.cancelled {}
    #expect(await !manager.isDownloading)
    #expect(try Data(contentsOf: previous) == Data([1]))
    #expect(!fm.fileExists(atPath: partial.path))
  }

  @Test("Manager and runtime require the current verification marker and exact file sizes",
        arguments: [SenseVoiceModelFormat.coreMLANE, .onnxINT8])
  func installValidation(format: SenseVoiceModelFormat) async throws {
    let fm = FileManager.default
    let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? fm.removeItem(at: root) }
    let directory = root.appendingPathComponent("model")
    let manager = SenseVoiceModelManager(installDirectory: directory, format: format)
    let runtime = SenseVoiceRuntime(downloadedModelDirectory: directory)
    // Sparse files exercise size checks without allocating or downloading a model.
    for file in format.files {
      let url = directory.appendingPathComponent(file.relativePath)
      try fm.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
      try Data().write(to: url)
      let handle = try FileHandle(forWritingTo: url)
      defer { try? handle.close() }
      try handle.truncate(atOffset: UInt64(file.expectedBytes))
    }
    #expect(await !manager.isInstalled)
    #expect(await !manager.validateInstalledModel())
    #expect(await !runtime.isModelAvailable)
    let marker = directory.appendingPathComponent(".manifest-verified")
    try Data("obsolete".utf8).write(to: marker)
    #expect(await !manager.isInstalled)
    try Data("\(format.rawValue) \(format.gitRef)\n".utf8).write(to: marker)
    #expect(await manager.isInstalled)
    #expect(await runtime.isModelAvailable)
    try await manager.downloadModel { progress in
      #expect(progress.fractionCompleted == 1)
    }

    try Data([1]).write(to: directory.appendingPathComponent(format.files[0].relativePath))
    #expect(await !manager.isInstalled)
    #expect(await !runtime.isModelAvailable)
    let staging = root.appendingPathComponent(".model.staging")
    try fm.createDirectory(at: staging, withIntermediateDirectories: true)
    try Data([1]).write(to: staging.appendingPathComponent(".download.part"))
    try await manager.deleteModel()
    #expect(!fm.fileExists(atPath: staging.path))
    #expect(!fm.fileExists(atPath: directory.path))
  }
}
