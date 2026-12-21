import Foundation
#if canImport(Accelerate)
import Accelerate
#endif

/// Pure PCM energy & silence-boundary splitter for long utterances.
struct SenseVoiceChunker {
  static let sampleRate = 16_000
  static let bytesPerSecond = sampleRate * 2 // 32_000 bytes/sec (16kHz Int16 mono)
  static let frameBytes = 3_200 // 100 ms window
  static let minChunkBytes = bytesPerSecond * 9 / 5 // 1.8 s before pause pre-decode
  static let minSpeculativeTailBytes = bytesPerSecond / 2 // 0.5 s minimum for speculative tail decode
  static let targetChunkBytes = bytesPerSecond * 10 // 10 s preferred chunk
  static let maxChunkBytes = bytesPerSecond * 14 // 14 s hard split ceiling
  static let silenceThreshold: Float = 0.012
  static let minPauseFrames = 2 // 200 ms natural silence pause

  /// Returns a standalone `Data` copy for a relative byte range `0..<pcm.count`,
  /// safe even when `pcm` is a non-zero-based `Data` slice (such as `wav.dropFirst(44)`).
  static func slice(_ pcm: Data, in relativeRange: Range<Int>) -> Data {
    let lower = max(0, min(relativeRange.lowerBound, pcm.count))
    let upper = max(lower, min(relativeRange.upperBound, pcm.count))
    guard upper > lower else { return Data() }
    let start = pcm.startIndex + lower
    let end = pcm.startIndex + upper
    return pcm.subdata(in: start..<end)
  }

  /// Computes normalized RMS energy `[0, 1]` for a relative byte range `0..<pcm.count`
  /// of little-endian Int16 PCM bytes without heap allocation or alignment assumptions.
  static func rmsEnergy(of pcm: Data, range: Range<Int>) -> Float {
    let clampedLower = max(0, min(range.lowerBound, pcm.count))
    let clampedUpper = max(clampedLower, min(range.upperBound, pcm.count))
    let sampleCount = (clampedUpper - clampedLower) / 2
    guard sampleCount > 0 else { return 0 }
    return pcm.withUnsafeBytes { raw in
      guard let base = raw.baseAddress else { return 0 }
      return rmsEnergy(base: base, byteOffset: clampedLower, sampleCount: sampleCount)
    }
  }

  private static func rmsEnergy(base: UnsafeRawPointer, byteOffset: Int, sampleCount: Int) -> Float {
    guard sampleCount > 0 else { return 0 }
    // 2^22 samples * (32768^2 = 2^30) = 2^52 < 2^53: exact in Double and well below UInt64.max.
    let blockSize = 1 << 22
    var totalSumSquares: Double = 0
    var remaining = sampleCount
    var offset = byteOffset
    while remaining > 0 {
      let n = min(remaining, blockSize)
      var blockSum: UInt64 = 0
      for _ in 0..<n {
        let sample = Int64(Int16(littleEndian: base.loadUnaligned(fromByteOffset: offset, as: Int16.self)))
        blockSum &+= UInt64(bitPattern: sample &* sample)
        offset &+= 2
      }
      totalSumSquares += Double(blockSum)
      remaining &-= n
    }
    return Float(sqrt(totalSumSquares / Double(sampleCount)) / 32_768.0)
  }

  /// Ignore near-silent fragments left by a pause cut. Check short windows
  /// independently so a quiet word is not averaged away by a long silent tail.
  static func hasSignal(in pcm: Data) -> Bool {
    let totalBytes = pcm.count
    guard totalBytes >= 2 else { return false }
    let window = bytesPerSecond / 50
    return pcm.withUnsafeBytes { raw in
      guard let base = raw.baseAddress else { return false }
      for start in stride(from: 0, to: totalBytes, by: window) {
        let sampleCount = (min(start + window, totalBytes) - start) / 2
        if rmsEnergy(base: base, byteOffset: start, sampleCount: sampleCount) >= 0.001 {
          return true
        }
      }
      return false
    }
  }

  /// Returns true when the trailing `frames` × 100ms of `pcm` are below `silenceThreshold`.
  static func hasTrailingSilence(in pcm: Data, frames: Int = minPauseFrames) -> Bool {
    guard frames > 0 else { return false }
    let trailingBytes = frames * frameBytes
    guard pcm.count >= trailingBytes else { return false }
    let tailStart = pcm.count - trailingBytes
    for i in 0..<frames {
      let fStart = tailStart + i * frameBytes
      if rmsEnergy(of: pcm, range: fStart..<(fStart + frameBytes)) >= silenceThreshold {
        return false
      }
    }
    return true
  }

  // Offsets are relative to the uncommitted suffix. Each call scans only
  // new complete frames. The caller removes all returned bytes in one pass.
  private var scanned = 0
  private var pauseFrames = 0
  private var heardSpeech = false

  mutating func completedRanges(in pcm: Data) -> [Range<Int>] {
    var ranges: [Range<Int>] = []
    var start = 0
    while scanned + Self.frameBytes <= pcm.count {
      let end = scanned + Self.frameBytes
      if Self.rmsEnergy(of: pcm, range: scanned..<end) < Self.silenceThreshold {
        pauseFrames += 1
      } else {
        heardSpeech = true
        pauseFrames = 0
      }
      scanned = end
      let cut: Int
      if heardSpeech && pauseFrames >= Self.minPauseFrames && end - start >= Self.minChunkBytes {
        cut = end
      } else if end - start >= Self.maxChunkBytes {
        // Bound each model invocation even when one large callback contains
        // several sentences or minutes of queued sound.
        cut = Self.lowestEnergyCut(
          in: pcm,
          searchStart: start + Self.targetChunkBytes - 2 * Self.bytesPerSecond,
          searchEnd: end
        )
      } else {
        continue
      }
      ranges.append(start..<cut)
      start = cut
      scanned = cut
      pauseFrames = 0
      heardSpeech = false
    }
    scanned -= start
    return ranges
  }

  static func splitForBatchDecode(_ pcm: Data) -> [Range<Int>] {
    var splitter = Self()
    var ranges = splitter.completedRanges(in: pcm)
    let tail = ranges.last?.upperBound ?? 0
    if tail < pcm.count { ranges.append(tail..<pcm.count) }
    return ranges
  }

  private static func lowestEnergyCut(in pcm: Data, searchStart: Int, searchEnd: Int) -> Int {
    let alignedStart = max(0, searchStart - (searchStart % 2))
    let alignedEnd = min(pcm.count, searchEnd - (searchEnd % 2))
    var bestOffset = alignedEnd
    var bestEnergy = Float.greatestFiniteMagnitude

    var offset = alignedStart
    while offset + frameBytes <= alignedEnd {
      let energy = rmsEnergy(of: pcm, range: offset..<(offset + frameBytes))
      if energy < bestEnergy {
        bestEnergy = energy
        bestOffset = offset + frameBytes / 2
      }
      offset += frameBytes
    }
    return bestOffset - (bestOffset % 2)
  }

  /// Joins decoded text segments naturally across CJK and Latin scripts.
  static func joinSegments(_ segments: [String]) -> String {
    var result = ""
    for raw in segments {
      let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
      guard !trimmed.isEmpty else { continue }
      if !result.isEmpty,
         let lastScalar = result.unicodeScalars.last,
         let firstScalar = trimmed.unicodeScalars.first,
         isASCIIWordScalar(firstScalar),
         isASCIIWordScalar(lastScalar) || (".!?".unicodeScalars.contains(lastScalar) && CharacterSet.uppercaseLetters.contains(firstScalar))
      {
        result += " "
      }
      result += trimmed
    }
    return result
  }

  private static func isASCIIWordScalar(_ scalar: UnicodeScalar) -> Bool {
    scalar.isASCII && CharacterSet.alphanumerics.contains(scalar)
  }
}

extension SenseVoiceRuntime {
  /// Removes DC offset, trims excessive dead silence while keeping natural 150ms margins,
  /// and gently peak-normalizes quiet microphone PCM so SenseVoice LID and decoding
  /// receive consistent speech dynamics without clipping or boosting pure noise.
  public static func preprocessPCM16ToFloatSamples(_ pcm: Data) -> [Float] {
    let sampleCount = pcm.count / 2
    guard sampleCount > 0 else { return [] }

    var samples = [Float](repeating: 0, count: sampleCount)
    var peak: Float = 0

    #if canImport(Accelerate)
    pcm.withUnsafeBytes { raw in
      guard let base = raw.baseAddress else { return }
      // Int16 little-endian -> Float32 normalized to [-1, 1] via NEON vDSP.
      if Int(bitPattern: base) % MemoryLayout<Int16>.alignment == 0 {
        let int16Ptr = base.assumingMemoryBound(to: Int16.self)
        vDSP_vflt16(int16Ptr, 1, &samples, 1, vDSP_Length(sampleCount))
      } else {
        for idx in 0..<sampleCount {
          let value = Int16(littleEndian: raw.loadUnaligned(fromByteOffset: idx * 2, as: Int16.self))
          samples[idx] = Float(value)
        }
      }
    }
    var invScale: Float = 1.0 / 32_768.0
    vDSP_vsmul(samples, 1, &invScale, &samples, 1, vDSP_Length(sampleCount))

    // 1. Remove DC offset & find peak amplitude in two vectorized passes
    var mean: Float = 0
    vDSP_meanv(samples, 1, &mean, vDSP_Length(sampleCount))
    var negMean = -mean
    vDSP_vsadd(samples, 1, &negMean, &samples, 1, vDSP_Length(sampleCount))
    vDSP_maxmgv(samples, 1, &peak, vDSP_Length(sampleCount))
    #else
    var sum: Double = 0
    pcm.withUnsafeBytes { raw in
      for idx in 0..<sampleCount {
        let value = Int16(littleEndian: raw.loadUnaligned(fromByteOffset: idx * 2, as: Int16.self))
        let f = Float(value) / 32768.0
        samples[idx] = f
        sum += Double(f)
      }
    }
    let mean = Float(sum / Double(sampleCount))
    for idx in 0..<sampleCount {
      let centered = samples[idx] - mean
      samples[idx] = centered
      let absVal = abs(centered)
      if absVal > peak { peak = absVal }
    }
    #endif

    // Pure silence floor guard
    guard peak > 0.002 else { return samples }

    // 2. Trim excessive leading/trailing dead silence while preserving 150ms margins
    let window = 320 // 20 ms at 16 kHz
    let margin = 2_400 // 150 ms at 16 kHz
    let activeThreshold: Float = max(0.008, peak * 0.04)
    var firstActive = 0
    var lastActive = sampleCount
    if sampleCount > window * 8 {
      var foundStart = false
      var offset = 0
      samples.withUnsafeBufferPointer { buf in
        guard let base = buf.baseAddress else { return }
        while offset < sampleCount {
          let end = min(sampleCount, offset + window)
          var winPeak: Float = 0
          #if canImport(Accelerate)
          vDSP_maxmgv(base.advanced(by: offset), 1, &winPeak, vDSP_Length(end - offset))
          #else
          for i in offset..<end {
            let a = abs(base[i])
            if a > winPeak { winPeak = a }
          }
          #endif
          if winPeak >= activeThreshold {
            if !foundStart {
              firstActive = offset
              foundStart = true
            }
            lastActive = end
          }
          offset = end
        }
      }
      if foundStart {
        let trimmedStart = max(0, firstActive - margin)
        let trimmedEnd = min(sampleCount, lastActive + margin)
        if trimmedEnd > trimmedStart && (trimmedStart > 0 || trimmedEnd < sampleCount) {
          samples = Array(samples[trimmedStart..<trimmedEnd])
        }
      }
    }

    // 3. Gentle gain normalization for quiet captures (target peak ~0.72, max 10x boost)
    if peak > 0.004 && peak < 0.35 {
      var gain = min(10.0, 0.72 / peak)
      #if canImport(Accelerate)
      var low: Float = -0.98
      var high: Float = 0.98
      let count = vDSP_Length(samples.count)
      vDSP_vsmul(samples, 1, &gain, &samples, 1, count)
      vDSP_vclip(samples, 1, &low, &high, &samples, 1, count)
      #else
      for idx in 0..<samples.count {
        samples[idx] = max(-0.98, min(0.98, samples[idx] * gain))
      }
      #endif
    }

    return samples
  }
}
