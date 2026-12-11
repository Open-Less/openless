import Foundation
import Testing
@testable import OpenLessShared

@Suite("SpeechAudioEnhancer & ChineseScriptConverter")
struct SpeechAudioEnhancerAndScriptTests {
  @Test("ChineseScriptConverter defaults to Simplified and respects Traditional, English, and Japanese")
  func chineseScriptConversionAndGuards() {
    let traditional = "使用 SwiftUI 開發 OpenLess 語音識別與後處理，繁體中文測試。"
    let simplified = ChineseScriptConverter.apply(
      to: traditional,
      preference: .simplified,
      mode: .dictation,
      recognizedLocale: "auto"
    )
    #expect(simplified.contains("使用 SwiftUI 开发 OpenLess 语音识别与后处理"))
    #expect(simplified.contains("简体") == false)
    #expect(simplified.contains("繁体中文测试"))

    let backToTraditional = ChineseScriptConverter.apply(
      to: "开发语音识别与后处理测试",
      preference: .traditional,
      mode: .dictation,
      recognizedLocale: "auto"
    )
    #expect(backToTraditional.contains("開發") || backToTraditional.contains("語音"))

    // Japanese dictation must preserve Japanese Kanji untouched even under Simplified preference.
    let japanese = "音声認識のテスト開發"
    let preservedJa = ChineseScriptConverter.apply(
      to: japanese,
      preference: .simplified,
      mode: .dictation,
      recognizedLocale: "ja-JP"
    )
    #expect(preservedJa == japanese)

    // Explicit Traditional Chinese translation target overrides Simplified dictation preference.
    let transTW = ChineseScriptConverter.apply(
      to: "语音识别测试",
      preference: .simplified,
      mode: .translation,
      targetLanguage: "繁體中文"
    )
    #expect(transTW.contains("語音") || transTW.contains("測試"))
  }

  @Test("KeyboardPreferences defaults chineseScriptPreference to simplified on legacy JSON")
  func keyboardPreferencesLegacyScriptDefault() throws {
    let legacyJSON = #"{"version":2,"preferredLocalEngine":"ios-sensevoice","preferredSpeechLocale":"auto"}"#
    let decoded = try JSONDecoder().decode(KeyboardPreferences.self, from: Data(legacyJSON.utf8))
    #expect(decoded.chineseScriptPreference == .simplified)
  }

  @Test("SpeechAudioEnhancer suppresses low-frequency rumble & stationary noise while preserving vocal band")
  func enhancerSuppressesNoiseAndPreservesVoice() {
    let sampleRate = 16_000.0
    let totalSamples = 16_000 // 1.0 second
    var pcm = Data(capacity: totalSamples * 2)

    // Deterministic pseudo-random stationary background noise + 45 Hz rumble,
    // with a 1 kHz vocal-band tone burst in the second half [0.5s .. 1.0s].
    var rng: UInt64 = 0x1234_5678_9ABC_DEF0
    for i in 0..<totalSamples {
      rng = rng &* 6364136223846793005 &+ 1442695040888963407
      let white = (Float((rng >> 33) & 0xFFFF) / 32768.0 - 1.0) * 0.04
      let t = Double(i) / sampleRate
      let rumble = Float(sin(2.0 * Double.pi * 45.0 * t)) * 0.12
      let voice: Float = i >= totalSamples / 2 ? Float(sin(2.0 * Double.pi * 1_000.0 * t)) * 0.25 : 0.0
      let sample = max(-0.98, min(0.98, white + rumble + voice))
      var int16 = Int16(sample * 32_767.0).littleEndian
      withUnsafeBytes(of: &int16) { pcm.append(contentsOf: $0) }
    }

    let enhanced = SpeechAudioEnhancer.enhancePCM16kMono(pcm)
    #expect(enhanced.count == pcm.count)

    let rawFloats = SpeechAudioEnhancer.decodeInt16ToFloat(pcm)
    let enhFloats = SpeechAudioEnhancer.decodeInt16ToFloat(enhanced)

    // Measure SNR improvement: ratio of voice-region RMS to noise-only-region RMS.
    func rms(_ slice: ArraySlice<Float>) -> Float {
      let sum = slice.reduce(Float(0)) { $0 + $1 * $1 }
      return sqrt(sum / Float(max(1, slice.count)))
    }
    let rawNoiseRMS = rms(rawFloats[1_600..<6_400])
    let rawVoiceRMS = rms(rawFloats[9_600..<14_400])
    let enhNoiseRMS = rms(enhFloats[1_600..<6_400])
    let enhVoiceRMS = rms(enhFloats[9_600..<14_400])

    let rawSNR = rawVoiceRMS / max(1e-6, rawNoiseRMS)
    let enhSNR = enhVoiceRMS / max(1e-6, enhNoiseRMS)
    #expect(enhSNR > rawSNR * 2.5)
    #expect(enhVoiceRMS > 0.05)
  }
}
