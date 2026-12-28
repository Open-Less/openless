import Foundation
import Testing
@testable import OpenLessShared

@Suite("StreamingStagedAudio")
struct StreamingStagedAudioTests {
  @Test("Streams incremental 16kHz Int16 chunks atomically and reads back identically")
  func streamWriteAndReadChunks() throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("ol-audio-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: dir) }

    let sessionID = UUID()
    let writer = try StreamingStagedAudio.makeWriter(in: dir, sessionID: sessionID)

    // Write 3 chunks spanning multiple flush thresholds (~48 KiB total)
    let chunkA = Data(repeating: 0x12, count: 10_000)
    let chunkB = Data(repeating: 0x34, count: 20_000)
    let chunkC = Data(repeating: 0x56, count: 18_000)
    try writer.append(chunkA)
    try writer.append(chunkB)
    try writer.append(chunkC)

    #expect(writer.writtenBytes == 48_000)
    // Part file exists prior to finish; final file does not yet exist
    #expect(FileManager.default.fileExists(atPath: writer.partURL.path))
    #expect(!FileManager.default.fileExists(atPath: writer.finalURL.path))

    let descriptor = try writer.finish()
    #expect(descriptor.sessionID == sessionID)
    #expect(descriptor.byteCount == 48_000)
    #expect(abs(descriptor.durationSeconds - 1.5) < 0.001)
    #expect(!FileManager.default.fileExists(atPath: writer.partURL.path))
    #expect(FileManager.default.fileExists(atPath: descriptor.fileURL.path))

    var reconstructed = Data()
    var readChunkCount = 0
    try StreamingStagedAudio.readChunks(from: descriptor.fileURL, chunkSize: 16_000) { data in
      reconstructed.append(data)
      readChunkCount += 1
    }
    #expect(readChunkCount == 3)
    #expect(reconstructed == chunkA + chunkB + chunkC)
    #expect(try StreamingStagedAudio.readAll(from: descriptor.fileURL) == reconstructed)
  }

  @Test("Rejects odd byte chunks, oversize writes, and path traversal filenames")
  func validationAndSafety() throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("ol-audio-val-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: dir) }

    let writer = try StreamingStagedAudio.makeWriter(in: dir, sessionID: UUID(), maxBytes: 100)
    #expect(throws: StagedAudioError.invalidFormat) {
      try writer.append(Data([0x01, 0x02, 0x03]))
    }
    #expect(throws: StagedAudioError.exceedsMaxSize) {
      try writer.append(Data(repeating: 0, count: 102))
    }
    writer.abort()
    #expect(!FileManager.default.fileExists(atPath: writer.partURL.path))
    #expect(throws: StagedAudioError.alreadyClosed) {
      try writer.append(Data([0x00, 0x00]))
    }

    #expect(StreamingStagedAudio.fileURL(in: dir, filename: "../escape.pcm") == nil)
    #expect(StreamingStagedAudio.fileURL(in: dir, filename: "sub/file.pcm") == nil)
    #expect(StreamingStagedAudio.fileURL(in: dir, filename: "invalid.txt") == nil)
    #expect(StreamingStagedAudio.fileURL(in: dir, filename: "valid-id.pcm") != nil)
    #expect(StreamingStagedAudio.fileURL(in: dir, filename: "valid-id.wav") != nil)
  }

  @Test("Zero-copy direct-to-WAV writer produces canonical 44-byte RIFF header and exact PCM")
  func directToWAVWriter() throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("ol-wav-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: dir) }

    let sid = UUID()
    let writer = try StreamingStagedAudio.makeWAVWriter(in: dir, sessionID: sid)
    let pcm = Data(repeating: 0x2A, count: 6_400)
    try writer.append(pcm)
    let desc = try writer.finish()
    #expect(desc.fileURL.pathExtension == "wav")
    #expect(desc.byteCount == 6_400)

    let raw = try Data(contentsOf: desc.fileURL)
    #expect(raw.count == 44 + 6_400)
    #expect(String(data: raw[0..<4], encoding: .ascii) == "RIFF")
    #expect(String(data: raw[8..<12], encoding: .ascii) == "WAVE")
    let dataSize = raw.withUnsafeBytes { $0.loadUnaligned(fromByteOffset: 40, as: UInt32.self).littleEndian }
    #expect(dataSize == 6_400)
    #expect(raw[44...] == pcm)
  }

  @Test("Cleans up expired staged audio files while keeping recent ones")
  func expiredCleanup() throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("ol-audio-clean-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: dir) }

    let oldWriter = try StreamingStagedAudio.makeWriter(in: dir, sessionID: UUID())
    try oldWriter.append(Data(repeating: 1, count: 3200))
    let oldDesc = try oldWriter.finish()

    let freshWriter = try StreamingStagedAudio.makeWriter(in: dir, sessionID: UUID())
    try freshWriter.append(Data(repeating: 2, count: 3200))
    let freshDesc = try freshWriter.finish()

    let past = Date().addingTimeInterval(-7200)
    let directory = oldDesc.fileURL.deletingLastPathComponent()
    let stem = UUID().uuidString.lowercased()
    for name in ["\(stem).wav", "\(stem).wav.part", "\(stem).pcm.part", "capture.txt", "private.pcm"] {
      let url = directory.appendingPathComponent(name)
      try Data([1]).write(to: url)
      try FileManager.default.setAttributes([.modificationDate: past], ofItemAtPath: url.path)
    }
    try FileManager.default.setAttributes([.modificationDate: past], ofItemAtPath: oldDesc.fileURL.path)

    let removed = StreamingStagedAudio.cleanupExpired(in: dir, olderThan: 3600)
    #expect(removed == 4)
    #expect(FileManager.default.fileExists(atPath: directory.appendingPathComponent("private.pcm").path))
    #expect(FileManager.default.fileExists(atPath: directory.appendingPathComponent("capture.txt").path))
    #expect(!FileManager.default.fileExists(atPath: oldDesc.fileURL.path))
    #expect(FileManager.default.fileExists(atPath: freshDesc.fileURL.path))
  }
}
