import Foundation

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
