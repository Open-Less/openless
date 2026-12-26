import AVFoundation
import CoreAudio
import Foundation
#if canImport(Accelerate)
import Accelerate
#endif

nonisolated enum VoiceFailure: Error, LocalizedError, Sendable {
  case permission
  case authorizationPending
  case microphonePermissionDenied
  case microphonePermissionRestricted
  case speechPermissionDenied
  case speechPermissionRestricted
  case unsupportedLanguage
  case assetsMissing
  case bufferOverflow
  case cancelled
  case format
  case recognition(String)

  var errorDescription: String? {
    switch self {
    case .permission:
      return "请先允许当前识别方式需要的麦克风和语音权限。"
    case .authorizationPending:
      return "请打开 OpenLess，在设置的语音识别页面完成系统授权。"
    case .microphonePermissionDenied:
      return "请在系统设置中允许 OpenLess 使用麦克风。"
    case .microphonePermissionRestricted:
      return "此设备受系统限制，无法使用麦克风。"
    case .speechPermissionDenied:
      return "请先在系统设置中允许 OpenLess 使用语音识别。"
    case .speechPermissionRestricted:
      return "此设备受系统限制，无法使用系统语音识别。"
    case .unsupportedLanguage:
      return "这台设备尚不支持中英混合自动识别。"
    case .assetsMissing:
      return "请先在主应用下载系统语音资源。"
    case .bufferOverflow:
      return "音频处理未能跟上输入，已停止录音，请重试。"
    case .cancelled:
      return "录音已取消。"
    case .format:
      return "当前音频设备格式不可用，请更换输入设备后重试。"
    case .recognition(let message):
      return message
    }
  }
}

/// Immutable value snapshot of an `AVAudioPCMBuffer` safe to cross actor boundaries
/// with a single direct buffer copy (zero intermediate `[Data]` / closure allocations).
nonisolated struct AudioPacket: @unchecked Sendable {
  private let ownedBuffer: AVAudioPCMBuffer

  init(ownedBuffer: AVAudioPCMBuffer) {
    self.ownedBuffer = ownedBuffer
  }

  @available(iOS 27, macOS 27, *)
  init(buffer: AVReadOnlyAudioPCMBuffer) {
    self.ownedBuffer = AVAudioPCMBuffer(copying: buffer)
  }

  init(copying buffer: AVAudioPCMBuffer) throws {
    let format = buffer.format
    let frames = buffer.frameLength
    guard format.sampleRate > 0, format.channelCount > 0, frames > 0 else {
      throw VoiceFailure.format
    }
    guard let copy = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: frames) else {
      throw VoiceFailure.format
    }
    copy.frameLength = frames
    let source = UnsafeMutableAudioBufferListPointer(buffer.mutableAudioBufferList)
    let target = UnsafeMutableAudioBufferListPointer(copy.mutableAudioBufferList)
    guard source.count == target.count else { throw VoiceFailure.format }
    for index in source.indices {
      let byteCount = Int(source[index].mDataByteSize)
      guard let from = source[index].mData,
            let to = target[index].mData,
            byteCount > 0,
            Int(target[index].mDataByteSize) >= byteCount
      else {
        throw VoiceFailure.format
      }
      to.copyMemory(from: from, byteCount: byteCount)
    }
    self.ownedBuffer = copy
  }

  func makeBuffer() throws -> AVAudioPCMBuffer {
    ownedBuffer
  }
}

/// Pure PCM utilities for 16 kHz / Int16 / Mono standardization and level metering.
nonisolated enum AudioPCM: Sendable {
  static let targetSampleRate: Double = 16_000
  static let targetChannels: AVAudioChannelCount = 1
  static let bytesPerSecond: Int = 32_000

  static func makeTargetFormat() -> AVAudioFormat? {
    AVAudioFormat(
      commonFormat: .pcmFormatInt16,
      sampleRate: targetSampleRate,
      channels: targetChannels,
      interleaved: true
    )
  }

  /// Computes normalized linear RMS `[0, 1]` from little-endian Int16 PCM bytes using NEON vDSP.
  static func rmsLevel(pcm16kMono data: Data) -> Float {
    var scratch: [Float] = []
    return rmsLevel(pcm16kMono: data, scratch: &scratch)
  }

  fileprivate static func rmsLevel(pcm16kMono data: Data, scratch: inout [Float]) -> Float {
    let sampleCount = data.count / 2
    guard sampleCount > 0 else { return 0 }
    #if canImport(Accelerate)
    if scratch.count < sampleCount {
      scratch = [Float](repeating: 0, count: sampleCount)
    }
    data.withUnsafeBytes { raw in
      guard let base = raw.baseAddress else { return }
      if Int(bitPattern: base).isMultiple(of: MemoryLayout<Int16>.alignment) {
        vDSP_vflt16(base.assumingMemoryBound(to: Int16.self), 1, &scratch, 1, vDSP_Length(sampleCount))
      } else {
        for index in 0..<sampleCount {
          scratch[index] = Float(raw.loadUnaligned(fromByteOffset: index * 2, as: Int16.self))
        }
      }
    }
    var rms: Float = 0
    vDSP_rmsqv(scratch, 1, &rms, vDSP_Length(sampleCount))
    return min(1.0, rms / 32_768.0)
    #else
    var sumSquares: Double = 0
    data.withUnsafeBytes { raw in
      for i in 0..<sampleCount {
        let sample = Int16(littleEndian: raw.loadUnaligned(fromByteOffset: i * 2, as: Int16.self))
        let normalized = Double(sample) / 32768.0
        sumSquares += normalized * normalized
      }
    }
    return Float(min(1.0, sqrt(sumSquares / Double(sampleCount))))
    #endif
  }

  /// Wraps raw 16 kHz Int16 Mono PCM bytes in an `AVAudioPCMBuffer`.
  static func makeBuffer(from pcm16kMono: Data, format: AVAudioFormat) throws -> AVAudioPCMBuffer {
    guard !pcm16kMono.isEmpty,
          pcm16kMono.count % 2 == 0,
          let buffer = AVAudioPCMBuffer(
            pcmFormat: format,
            frameCapacity: AVAudioFrameCount(pcm16kMono.count / 2)
          ),
          let pointer = buffer.int16ChannelData?[0]
    else {
      throw VoiceFailure.format
    }
    buffer.frameLength = buffer.frameCapacity
    pcm16kMono.copyBytes(to: UnsafeMutableRawBufferPointer(start: pointer, count: pcm16kMono.count))
    return buffer
  }
}

/// Loss-free off-main actor resampler converting arbitrary hardware capture formats
/// into canonical 16 kHz / 16-bit signed little-endian Mono PCM with zero-alloc inline RMS.
actor PCMWorker {
  private let cachedTargetFormat: AVAudioFormat? = AudioPCM.makeTargetFormat()
  private var converter: AVAudioConverter?
  private var scratch: [AVAudioPCMBuffer] = []
  private var rmsFloatScratch: [Float] = []

  func convertWithLevel(_ packet: AudioPacket) throws -> (pcm: Data, level: Float) {
    let pcm = try convert(packet)
    guard !pcm.isEmpty else { return (pcm, 0) }
    return (pcm, AudioPCM.rmsLevel(pcm16kMono: pcm, scratch: &rmsFloatScratch))
  }

  private func outputBuffer(format: AVAudioFormat, capacity: AVAudioFrameCount) throws -> AVAudioPCMBuffer {
    if let output = scratch.first(where: { $0.format == format && $0.frameCapacity == capacity }) {
      output.frameLength = 0
      return output
    }
    guard let output = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: capacity) else {
      throw VoiceFailure.format
    }
    if scratch.count == 2 { scratch.removeFirst() }
    scratch.append(output)
    return output
  }

  func convert(_ packet: AudioPacket) throws -> Data {
    let input = try packet.makeBuffer()
    let inputFormat = input.format
    guard inputFormat.sampleRate > 0,
          input.frameLength > 0,
          let outputFormat = cachedTargetFormat
    else {
      throw VoiceFailure.format
    }
    if converter?.inputFormat != inputFormat {
      converter = AVAudioConverter(from: inputFormat, to: outputFormat)
    }
    guard let converter else { throw VoiceFailure.format }
    let capacity = AVAudioFrameCount(
      ceil(Double(input.frameLength) * AudioPCM.targetSampleRate / inputFormat.sampleRate) + 32
    )
    var cursor: AVAudioFrameCount = 0
    var invalidInput = false
    var retainedInput: AVAudioPCMBuffer?
    var pcm = Data()

    // Drain `.haveData` completely so variable-size hardware packets never lose samples
    // across fractional sample-rate ratios (such as 44.1 kHz -> 16 kHz).
    for _ in 0..<8 {
      let output = try outputBuffer(format: outputFormat, capacity: capacity)
      var error: NSError?
      let status = converter.convert(to: output, error: &error) { requested, flag in
        if cursor == input.frameLength {
          flag.pointee = .noDataNow
          return nil
        }
        let frames = min(AVAudioFrameCount(requested), input.frameLength - cursor)
        guard frames > 0 else {
          invalidInput = true
          flag.pointee = .noDataNow
          return nil
        }
        flag.pointee = .haveData
        if cursor == 0 && frames == input.frameLength {
          cursor = input.frameLength
          return input
        }
        guard let slice = AVAudioPCMBuffer(pcmFormat: inputFormat, frameCapacity: frames) else {
          invalidInput = true
          flag.pointee = .noDataNow
          return nil
        }
        slice.frameLength = frames
        let source = UnsafeMutableAudioBufferListPointer(input.mutableAudioBufferList)
        let target = UnsafeMutableAudioBufferListPointer(slice.mutableAudioBufferList)
        let stride = Int(inputFormat.streamDescription.pointee.mBytesPerFrame)
        let offset = Int(cursor) * stride
        let count = Int(frames) * stride
        guard stride > 0, source.count == target.count else {
          invalidInput = true
          flag.pointee = .noDataNow
          return nil
        }
        for index in source.indices {
          guard let from = source[index].mData,
                let to = target[index].mData,
                offset + count <= Int(source[index].mDataByteSize),
                count <= Int(target[index].mDataByteSize)
          else {
            invalidInput = true
            flag.pointee = .noDataNow
            return nil
          }
          to.copyMemory(from: from.advanced(by: offset), byteCount: count)
        }
        cursor += frames
        retainedInput = slice
        return slice
      }
      withExtendedLifetime(retainedInput) {}
      guard !invalidInput else { throw VoiceFailure.format }
      if let error { throw error }
      guard status != .error else { throw VoiceFailure.format }
      if output.frameLength > 0, let bytes = output.int16ChannelData?[0] {
        pcm.append(UnsafeBufferPointer(start: bytes, count: Int(output.frameLength)))
      }
      if status == .inputRanDry || status == .endOfStream || output.frameLength == 0 {
        guard cursor == input.frameLength else { throw VoiceFailure.format }
        return pcm
      }
    }
    throw VoiceFailure.format
  }

  func finish() throws -> [Data] {
    guard let converter else { return [] }
    var tail: [Data] = []
    for _ in 0..<8 {
      let output = try outputBuffer(format: converter.outputFormat, capacity: 2048)
      var error: NSError?
      let status = converter.convert(to: output, error: &error) { _, flag in
        flag.pointee = .endOfStream
        return nil
      }
      if let error { throw error }
      guard status != .error else { throw VoiceFailure.format }
      if output.frameLength > 0, let bytes = output.int16ChannelData?[0] {
        tail.append(Data(bytes: bytes, count: Int(output.frameLength) * 2))
      }
      if status == .endOfStream || output.frameLength == 0 {
        return tail
      }
    }
    throw VoiceFailure.format
  }
}
