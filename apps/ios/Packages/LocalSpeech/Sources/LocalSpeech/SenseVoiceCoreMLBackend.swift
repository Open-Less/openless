import Foundation
#if canImport(CoreML)
import CoreML
#endif
#if canImport(Accelerate)
import Accelerate
#endif

#if canImport(CoreML)
protocol SenseVoiceCoreMLHandle: AnyObject, Sendable {
  func decode(
    pcmData: Data,
    language: String,
    cancellation: LocalSpeechCancellation
  ) throws -> String
}

/// Native Apple Neural Engine (ANE) SenseVoice-Small INT8 CoreML backend.
///
/// Pipeline (per FluidInference/sensevoice-small-coreml):
///   PCM16 -> Preprocess (DC/trim/gain, Kaldi x32768 scale)
///         -> SenseVoicePreprocessor.mlmodelc (FP32, CPU, ~1ms)
///         -> Enumerated bucket padding [128, 256, 512, 1024, 1800]
///         -> SenseVoiceSmall_int8.mlmodelc (INT8 weights, ANE `.cpuAndNeuralEngine`, ~12ms)
///         -> Greedy CTC decode + SentencePiece detokenize (~1-2ms)
@available(iOS 17.0, macOS 14.0, *)
final class SenseVoiceCoreMLBackend: SenseVoiceCoreMLHandle, @unchecked Sendable {
  static let preprocessorFilename = "SenseVoicePreprocessor.mlmodelc"
  static let encoderFilename = "SenseVoiceSmall_int8.mlmodelc"
  static let vocabFilename = "vocab.json"

  private static let buckets = [128, 256, 512, 1024, 1800]
  private static let minWaveformSamples = 3_200 // 0.2s @ 16kHz
  private static let maxWaveformSamples = 480_000 // 30s @ 16kHz
  private static let featureDim = 560
  private static let leadingQueryTokens = 4
  private static let textnormWithITN: Int32 = 14

  private let preprocessor: MLModel
  private let encoder: MLModel
  private let vocab: [String]
  private let tagRegex: NSRegularExpression?
  private var speechArrayPool: [Int: MLMultiArray] = [:]
  private var cachedLengthArray: MLMultiArray?
  private var cachedLangArray: MLMultiArray?
  private var cachedTextnormArray: MLMultiArray?
  private var ctcRowScratch: [Float]

  struct ModelPaths: Sendable {
    let directory: URL
    let preprocessor: URL
    let encoder: URL
    let vocab: URL
  }

  static func resolveModelPaths(in directories: [URL]) -> ModelPaths? {
    let fm = FileManager.default
    for dir in directories {
      let pre = dir.appendingPathComponent(preprocessorFilename, isDirectory: true)
      let enc = dir.appendingPathComponent(encoderFilename, isDirectory: true)
      let vocab = dir.appendingPathComponent(vocabFilename, isDirectory: false)
      var preIsDir: ObjCBool = false
      var encIsDir: ObjCBool = false
      guard fm.fileExists(atPath: pre.path, isDirectory: &preIsDir), preIsDir.boolValue,
            fm.fileExists(atPath: enc.path, isDirectory: &encIsDir), encIsDir.boolValue,
            fm.fileExists(atPath: vocab.path),
            fm.fileExists(atPath: enc.appendingPathComponent("weights/weight.bin").path)
      else {
        continue
      }
      return ModelPaths(directory: dir, preprocessor: pre, encoder: enc, vocab: vocab)
    }
    return nil
  }

  init(paths: ModelPaths) throws {
    let vocab: [String] = try autoreleasepool {
      let vocabData = try Data(contentsOf: paths.vocab)
      return try JSONDecoder().decode([String].self, from: vocabData)
    }
    self.vocab = vocab
    guard !self.vocab.isEmpty else {
      throw LocalSpeechError.initializationFailed
    }

    self.preprocessor = try autoreleasepool {
      let preConfig = MLModelConfiguration()
      preConfig.computeUnits = .cpuOnly
      return try MLModel(contentsOf: paths.preprocessor, configuration: preConfig)
    }

    self.encoder = try autoreleasepool {
      let encConfig = MLModelConfiguration()
      #if targetEnvironment(simulator)
      // Simulator Espresso lacks MPSGraph and ANE; `.cpuOnly` skips the failing MPSGraph
      // probe and compiles cleanly in ~1-2s instead of stalling on E5RT fallback exceptions.
      encConfig.computeUnits = .cpuOnly
      #else
      // SenseVoiceSmall_int8 FP16 activations require ANE (`.cpuAndNeuralEngine`).
      encConfig.computeUnits = .cpuAndNeuralEngine
      #endif
      encConfig.allowLowPrecisionAccumulationOnGPU = true
      return try MLModel(contentsOf: paths.encoder, configuration: encConfig)
    }

    self.tagRegex = try? NSRegularExpression(pattern: "<\\|[^|]+\\|>")
    self.ctcRowScratch = [Float](repeating: 0, count: self.vocab.count)
    // Prime CPU preprocessor + smallest primary bucket (128 frames, 0-7.7s) once and retain
    // the pooled MLMultiArrays so the first utterance reuses warm buffers immediately.
    warmupExecutionPipelines()
  }

  private func warmupExecutionPipelines() {
    // 1. Prime CPU preprocessor graph with 0.2s silence and drain output buffers immediately.
    autoreleasepool {
      if let waveArray = try? MLMultiArray(shape: [1, NSNumber(value: Self.minWaveformSamples)], dataType: .float32) {
        let ptr = waveArray.dataPointer.assumingMemoryBound(to: Float32.self)
        ptr.initialize(repeating: 0, count: Self.minWaveformSamples)
        if let preProvider = try? MLDictionaryFeatureProvider(dictionary: ["waveform": waveArray]) {
          _ = try? preprocessor.prediction(from: preProvider)
        }
      }
    }

    // Warm the smallest input shapes. Larger buffers are created on their first decode.
    #if targetEnvironment(simulator)
    let warmBuckets = [Self.buckets[0]]
    #else
    let warmBuckets = Array(Self.buckets.prefix(2))
    #endif

    let lengthArray = try? MLMultiArray(shape: [1], dataType: .int32)
    let langArray = try? MLMultiArray(shape: [1], dataType: .int32)
    let textnormArray = try? MLMultiArray(shape: [1], dataType: .int32)
    cachedLengthArray = lengthArray
    cachedLangArray = langArray
    cachedTextnormArray = textnormArray
    guard let lengthArray, let langArray, let textnormArray else { return }
    lengthArray.dataPointer.assumingMemoryBound(to: Int32.self)[0] = 16
    langArray.dataPointer.assumingMemoryBound(to: Int32.self)[0] = 0
    textnormArray.dataPointer.assumingMemoryBound(to: Int32.self)[0] = Self.textnormWithITN

    for bucket in warmBuckets {
      autoreleasepool {
        guard let speechArray = try? MLMultiArray(
          shape: [1, NSNumber(value: bucket), NSNumber(value: Self.featureDim)],
          dataType: .float32
        ) else {
          return
        }
        speechArrayPool[bucket] = speechArray
        let speechPtr = speechArray.dataPointer.assumingMemoryBound(to: Float32.self)
        speechPtr.initialize(repeating: 0, count: bucket * Self.featureDim)
        guard let provider = try? MLDictionaryFeatureProvider(dictionary: [
          "speech": speechArray,
          "speech_lengths": lengthArray,
          "language": langArray,
          "textnorm": textnormArray,
        ]) else {
          return
        }
        _ = try? encoder.prediction(from: provider)
      }
    }
  }

  func decode(
    pcmData: Data,
    language: String,
    cancellation: LocalSpeechCancellation
  ) throws -> String {
    try cancellation.check()
    // Drain waveform, preprocessor feature provider, and temporary feature MLMultiArray
    // before the encoder allocates large `ctc_logits` output buffers.
    let prepared: (speechArray: MLMultiArray, validFrames: Int)? = try autoreleasepool {
      var normalized = SenseVoiceRuntime.preprocessPCM16ToFloatSamples(pcmData)
      guard !normalized.isEmpty else { return nil }

      if normalized.count > Self.maxWaveformSamples {
        normalized = Array(normalized.prefix(Self.maxWaveformSamples))
      }
      let sampleCount = max(Self.minWaveformSamples, normalized.count)
      let waveArray = try MLMultiArray(shape: [1, NSNumber(value: sampleCount)], dataType: .float32)
      let wavePtr = waveArray.dataPointer.assumingMemoryBound(to: Float32.self)

      // Kaldi-compatible amplitude scaling (x 32768.0) matching FunASR WavFrontend.
      var scale: Float = 32_768.0
      #if canImport(Accelerate)
      normalized.withUnsafeBufferPointer { src in
        if let base = src.baseAddress {
          vDSP_vsmul(base, 1, &scale, wavePtr, 1, vDSP_Length(normalized.count))
        }
      }
      #else
      for i in 0..<normalized.count {
        wavePtr[i] = normalized[i] * scale
      }
      #endif
      if sampleCount > normalized.count {
        wavePtr.advanced(by: normalized.count).initialize(repeating: 0, count: sampleCount - normalized.count)
      }

      try cancellation.check()
      let preProvider = try MLDictionaryFeatureProvider(dictionary: ["waveform": waveArray])
      let preOutput = try preprocessor.prediction(from: preProvider)
      guard let features = preOutput.featureValue(for: "features")?.multiArrayValue,
            features.dataType == .float32,
            features.shape.count >= 3,
            features.strides.count >= 3,
            features.shape[2].intValue >= Self.featureDim
      else {
        throw LocalSpeechError.initializationFailed
      }

      let frameCount = features.shape[1].intValue
      guard frameCount > 0 else { return nil }
      let bucket = Self.buckets.first(where: { $0 >= frameCount }) ?? (Self.buckets.last ?? 1800)
      let validFrames = min(frameCount, bucket)

      let speechArray: MLMultiArray
      if let pooled = speechArrayPool[bucket] {
        speechArray = pooled
      } else {
        let created = try MLMultiArray(
          shape: [1, NSNumber(value: bucket), NSNumber(value: Self.featureDim)],
          dataType: .float32
        )
        speechArrayPool[bucket] = created
        speechArray = created
      }
      let dst = speechArray.dataPointer.assumingMemoryBound(to: Float32.self)

      let src = features.dataPointer.assumingMemoryBound(to: Float32.self)
      let strideT = features.strides[1].intValue
      let strideF = features.strides[2].intValue
      if strideF == 1 && strideT == Self.featureDim {
        dst.update(from: src, count: validFrames * Self.featureDim)
      } else {
        for t in 0..<validFrames {
          let srcRow = t * strideT
          let dstRow = t * Self.featureDim
          for f in 0..<Self.featureDim {
            dst[dstRow + f] = src[srcRow + f * strideF]
          }
        }
      }
      if bucket > validFrames {
        let tailStart = validFrames * Self.featureDim
        let tailCount = (bucket - validFrames) * Self.featureDim
        dst.advanced(by: tailStart).initialize(repeating: 0, count: tailCount)
      }

      return (speechArray, validFrames)
    }
    guard let prepared else { return "" }

    try cancellation.check()
    let primaryLangID = Self.languageEmbedIndex(for: language)
    let primaryText = try runEncoderAndDecode(
      speechArray: prepared.speechArray,
      validFrames: prepared.validFrames,
      languageID: primaryLangID,
      cancellation: cancellation
    )

    // Fast 12ms ANE retry with Chinese hint if auto-LID hallucinated Kana/Hangul or returned empty
    // on audible speech — zero model reload required!
    if language == "auto",
       SenseVoiceRuntime.shouldRetryAutoWithChineseFallback(transcript: primaryText, pcmData: pcmData)
    {
      try cancellation.check()
      let fallback = try runEncoderAndDecode(
        speechArray: prepared.speechArray,
        validFrames: prepared.validFrames,
        languageID: Self.languageEmbedIndex(for: "zh"),
        cancellation: cancellation
      )
      if !fallback.isEmpty {
        return fallback
      }
    }

    return primaryText
  }

  private func runEncoderAndDecode(
    speechArray: MLMultiArray,
    validFrames: Int,
    languageID: Int32,
    cancellation: LocalSpeechCancellation
  ) throws -> String {
    // Drain each encoder output (`ctc_logits`) and regex temporaries before returning,
    // preventing primary and Chinese-fallback logits from staying resident simultaneously.
    try autoreleasepool {
      let lengthArray: MLMultiArray
      if let cached = cachedLengthArray {
        lengthArray = cached
      } else {
        lengthArray = try MLMultiArray(shape: [1], dataType: .int32)
        cachedLengthArray = lengthArray
      }
      lengthArray.dataPointer.assumingMemoryBound(to: Int32.self)[0] = Int32(validFrames)

      let langArray: MLMultiArray
      if let cached = cachedLangArray {
        langArray = cached
      } else {
        langArray = try MLMultiArray(shape: [1], dataType: .int32)
        cachedLangArray = langArray
      }
      langArray.dataPointer.assumingMemoryBound(to: Int32.self)[0] = languageID

      let textnormArray: MLMultiArray
      if let cached = cachedTextnormArray {
        textnormArray = cached
      } else {
        textnormArray = try MLMultiArray(shape: [1], dataType: .int32)
        cachedTextnormArray = textnormArray
      }
      textnormArray.dataPointer.assumingMemoryBound(to: Int32.self)[0] = Self.textnormWithITN

      let encProvider = try MLDictionaryFeatureProvider(dictionary: [
        "speech": speechArray,
        "speech_lengths": lengthArray,
        "language": langArray,
        "textnorm": textnormArray,
      ])
      let encOutput = try encoder.prediction(from: encProvider)
      try cancellation.check()

      guard let logits = encOutput.featureValue(for: "ctc_logits")?.multiArrayValue else {
        throw LocalSpeechError.initializationFailed
      }
      return greedyCTCDecode(logits: logits, validFrames: validFrames)
    }
  }

  private func greedyCTCDecode(logits: MLMultiArray, validFrames: Int) -> String {
    guard logits.shape.count >= 3, logits.strides.count >= 3 else { return "" }
    let totalFrames = logits.shape[1].intValue
    let vocabSize = min(logits.shape[2].intValue, vocab.count)
    let startFrame = Self.leadingQueryTokens
    let endFrame = min(validFrames + Self.leadingQueryTokens, totalFrames)
    guard endFrame > startFrame, vocabSize > 0 else { return "" }

    let strideT = logits.strides[1].intValue
    let strideV = logits.strides[2].intValue
    guard strideT > 0, strideV > 0 else { return "" }
    var tokenIDs: [Int] = []
    tokenIDs.reserveCapacity(endFrame - startFrame)
    var previousToken = -1

    switch logits.dataType {
    case .float16:
      let rawBase = logits.dataPointer
      #if canImport(Accelerate)
      if strideV == 1 {
        // Hardware NEON SIMD Float16 -> Float32 row conversion + vDSP_maxvi argmax using
        // pre-allocated `ctcRowScratch` (zero heap allocation per decode!).
        if ctcRowScratch.count < vocabSize {
          ctcRowScratch = [Float](repeating: 0, count: vocabSize)
        }
        ctcRowScratch.withUnsafeMutableBufferPointer { dstBuf in
          guard let dstBase = dstBuf.baseAddress else { return }
          for t in startFrame..<endFrame {
            let rowPtr = rawBase.advanced(by: t * strideT * MemoryLayout<UInt16>.stride)
            var srcImg = vImage_Buffer(
              data: rowPtr,
              height: 1,
              width: vImagePixelCount(vocabSize),
              rowBytes: vocabSize * MemoryLayout<UInt16>.stride
            )
            var dstImg = vImage_Buffer(
              data: dstBase,
              height: 1,
              width: vImagePixelCount(vocabSize),
              rowBytes: vocabSize * MemoryLayout<Float>.stride
            )
            vImageConvert_Planar16FtoPlanarF(&srcImg, &dstImg, 0)
            var maxVal: Float = 0
            var maxIndex: vDSP_Length = 0
            vDSP_maxvi(dstBase, 1, &maxVal, &maxIndex, vDSP_Length(vocabSize))
            let bestIdx = Int(maxIndex)
            if bestIdx != previousToken {
              if bestIdx != 0 {
                tokenIDs.append(bestIdx)
              }
              previousToken = bestIdx
            }
          }
        }
      } else {
        let ptr = rawBase.assumingMemoryBound(to: Float16.self)
        for t in startFrame..<endFrame {
          let rowBase = t * strideT
          var bestIdx = 0
          var bestVal = ptr[rowBase]
          for v in 1..<vocabSize {
            let val = ptr[rowBase + v * strideV]
            if val > bestVal {
              bestVal = val
              bestIdx = v
            }
          }
          if bestIdx != previousToken {
            if bestIdx != 0 {
              tokenIDs.append(bestIdx)
            }
            previousToken = bestIdx
          }
        }
      }
      #else
      let ptr = rawBase.assumingMemoryBound(to: Float16.self)
      for t in startFrame..<endFrame {
        let rowBase = t * strideT
        var bestIdx = 0
        var bestVal = ptr[rowBase]
        if strideV == 1 {
          for v in 1..<vocabSize {
            let val = ptr[rowBase + v]
            if val > bestVal {
              bestVal = val
              bestIdx = v
            }
          }
        } else {
          for v in 1..<vocabSize {
            let val = ptr[rowBase + v * strideV]
            if val > bestVal {
              bestVal = val
              bestIdx = v
            }
          }
        }
        if bestIdx != previousToken {
          if bestIdx != 0 {
            tokenIDs.append(bestIdx)
          }
          previousToken = bestIdx
        }
      }
      #endif

    case .float32:
      let ptr = logits.dataPointer.assumingMemoryBound(to: Float32.self)
      for t in startFrame..<endFrame {
        let rowBase = t * strideT
        let bestIdx: Int
        #if canImport(Accelerate)
        if strideV == 1 {
          var maxVal: Float = 0
          var maxIndex: vDSP_Length = 0
          vDSP_maxvi(ptr.advanced(by: rowBase), 1, &maxVal, &maxIndex, vDSP_Length(vocabSize))
          bestIdx = Int(maxIndex)
        } else {
          var idx = 0
          var bestVal = ptr[rowBase]
          for v in 1..<vocabSize {
            let val = ptr[rowBase + v * strideV]
            if val > bestVal { bestVal = val; idx = v }
          }
          bestIdx = idx
        }
        #else
        var idx = 0
        var bestVal = ptr[rowBase]
        for v in 1..<vocabSize {
          let val = ptr[rowBase + v * strideV]
          if val > bestVal { bestVal = val; idx = v }
        }
        bestIdx = idx
        #endif
        if bestIdx != previousToken {
          if bestIdx != 0 {
            tokenIDs.append(bestIdx)
          }
          previousToken = bestIdx
        }
      }

    default:
      return ""
    }

    guard !tokenIDs.isEmpty else { return "" }
    var raw = ""
    raw.reserveCapacity(tokenIDs.count * 4)
    for id in tokenIDs where id < vocab.count {
      raw.append(vocab[id])
    }
    var text = raw.replacingOccurrences(of: "\u{2581}", with: " ")
    if let regex = tagRegex {
      let range = NSRange(location: 0, length: (text as NSString).length)
      text = regex.stringByReplacingMatches(in: text, options: [], range: range, withTemplate: "")
    }
    return text.trimmingCharacters(in: .whitespacesAndNewlines)
  }

  private static func languageEmbedIndex(for normalizedLanguage: String) -> Int32 {
    switch normalizedLanguage {
    case "zh": return 3
    case "en": return 4
    case "yue": return 7
    case "ja": return 11
    case "ko": return 12
    default: return 0 // auto
    }
  }
}
#endif
