import Foundation
import Testing
@testable import OpenLessShared

struct ExternalAudioBridgeTests {
  private func fixture() -> URL {
    FileManager.default.temporaryDirectory.appendingPathComponent("voice-audio-" + UUID().uuidString)
  }

  @Test func orderedChunksAreUnlinkedOnDrainAndEOFIsStable() throws {
    let root = fixture(), id = UUID()
    defer { try? FileManager.default.removeItem(at: root) }
    let writer = try ExternalAudioStreamWriter(baseDirectory: root, streamID: id)
    let reader = ExternalAudioStreamReader(baseDirectory: root, streamID: id)
    let first = Data([0, 1]), second = Data([2, 3]), last = Data([4, 5])
    #expect(try writer.writeChunk(first))
    #expect(try writer.writeChunk(second))
    let batch = reader.drainChunks()
    #expect(batch.chunks == [first, second])
    #expect(!batch.reachedEOF)
    let stream = root.appendingPathComponent(id.uuidString)
    #expect(try FileManager.default.contentsOfDirectory(atPath: stream.path).isEmpty)
    #expect(try writer.writeChunk(last))
    #expect(writer.finish())
    #expect(writer.finish())
    #expect(try !writer.writeChunk(first))
    let final = reader.drainChunks()
    #expect(final.chunks == [last])
    #expect(final.reachedEOF)
    #expect(reader.drainChunks().chunks.isEmpty)
    #expect(reader.drainChunks().reachedEOF)
    reader.cleanup()
    #expect(!FileManager.default.fileExists(atPath: stream.path))
  }

  @Test func enforcesByteAndChunkCapsAndRecoversWhenReaderDrains() throws {
    let root = fixture(), id = UUID()
    defer { try? FileManager.default.removeItem(at: root) }
    let writer = try ExternalAudioStreamWriter(baseDirectory: root, streamID: id)
    let reader = ExternalAudioStreamReader(baseDirectory: root, streamID: id)
    let limit = ExternalAudioBridge.maxChunkBytes
    let fullChunk = Data(repeating: 1, count: limit)
    #expect(try !writer.writeChunk(Data(count: limit + 1)))
    for _ in 0..<(ExternalAudioBridge.maxBufferedBytes / limit) {
      #expect(try writer.writeChunk(fullChunk))
    }
    #expect(try !writer.writeChunk(Data([0, 0])))
    #expect(reader.drainChunks().chunks.reduce(0) { $0 + $1.count } == ExternalAudioBridge.maxBufferedBytes)

    for _ in 0..<ExternalAudioBridge.maxChunks { #expect(try writer.writeChunk(Data([0, 0]))) }
    #expect(try !writer.writeChunk(Data([0, 0])))
    #expect(reader.drainChunks().chunks.count == ExternalAudioBridge.maxChunks)
    #expect(try writer.writeChunk(fullChunk))
  }

  @Test func stalePruningOnlyRemovesExpiredStreamDirectories() throws {
    let root = fixture(), expired = UUID(), fresh = UUID()
    defer { try? FileManager.default.removeItem(at: root) }
    _ = try ExternalAudioStreamWriter(baseDirectory: root, streamID: expired)
    _ = try ExternalAudioStreamWriter(baseDirectory: root, streamID: fresh)
    let oldDir = root.appendingPathComponent(expired.uuidString)
    let sibling = root.appendingPathComponent("other")
    try FileManager.default.createDirectory(at: sibling, withIntermediateDirectories: false)
    for url in [oldDir, sibling] {
      try FileManager.default.setAttributes([.modificationDate: Date().addingTimeInterval(-600)], ofItemAtPath: url.path)
    }
    ExternalAudioStreamReader.pruneStaleStreams(in: root)
    #expect(!FileManager.default.fileExists(atPath: oldDir.path))
    #expect(FileManager.default.fileExists(atPath: root.appendingPathComponent(fresh.uuidString).path))
    #expect(FileManager.default.fileExists(atPath: sibling.path))
  }
}
