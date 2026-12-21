import Foundation

/// Shared display-name mapper for translation target languages, speech locales, and raw style labels.
/// Keeps canonical codes/IDs untouched for IPC and CoreHost while rendering crisp localized names.
public enum TranslationLanguageDisplay: Sendable {
  public static func displayName(
    for codeOrName: String,
    language: AppLanguage = .zhHans,
    preferredLanguages: [String] = Locale.preferredLanguages,
    currentLocale: Locale = .current
  ) -> String {
    let trimmed = codeOrName.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty else { return codeOrName }
    return knownDisplayName(
      for: trimmed,
      language: language,
      preferredLanguages: preferredLanguages,
      currentLocale: currentLocale
    ) ?? trimmed
  }

  public static func knownDisplayName(
    for codeOrName: String,
    language: AppLanguage = .zhHans,
    preferredLanguages: [String] = Locale.preferredLanguages,
    currentLocale: Locale = .current
  ) -> String? {
    let trimmed = codeOrName.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty else { return nil }
    let normalized = trimmed
      .replacingOccurrences(of: "_", with: "-")
      .lowercased()
    let isEnglish = language.resourceLanguage(
      preferredLanguages: preferredLanguages,
      currentLocale: currentLocale
    ) == "en"

    switch normalized {
    case "en", "en-us", "en-gb", "en-au", "en-ca", "english", "英语", "英文":
      return isEnglish ? "English" : "英语"
    case "zh-hans", "zh-cn", "zh-sg", "zh", "chinese", "simplified chinese", "chinese (simplified)", "中文", "简体中文":
      return isEnglish ? "Chinese (Simplified)" : "简体中文"
    case "zh-hant", "zh-tw", "zh-hk", "zh-mo", "traditional chinese", "chinese (traditional)", "繁体中文", "繁體中文":
      return isEnglish ? "Chinese (Traditional)" : "繁体中文"
    case "ja", "ja-jp", "japanese", "日本語", "日语", "日文":
      return isEnglish ? "Japanese" : "日语"
    case "ko", "ko-kr", "korean", "한국어", "韩语", "韩文":
      return isEnglish ? "Korean" : "韩语"
    case "fr", "fr-fr", "fr-ca", "french", "français", "法语", "法文":
      return isEnglish ? "French" : "法语"
    case "de", "de-de", "german", "deutsch", "德语", "德文":
      return isEnglish ? "German" : "德语"
    case "es", "es-es", "es-mx", "spanish", "español", "西班牙语":
      return isEnglish ? "Spanish" : "西班牙语"
    case "pt", "pt-br", "pt-pt", "portuguese", "português", "葡萄牙语":
      return isEnglish ? "Portuguese" : "葡萄牙语"
    case "ru", "ru-ru", "russian", "русский", "俄语":
      return isEnglish ? "Russian" : "俄语"
    case "it", "it-it", "italian", "italiano", "意大利语":
      return isEnglish ? "Italian" : "意大利语"
    case "ar", "ar-sa", "arabic", "العربية", "阿拉伯语":
      return isEnglish ? "Arabic" : "阿拉伯语"
    case "th", "th-th", "thai", "ไทย", "泰语":
      return isEnglish ? "Thai" : "泰语"
    case "vi", "vi-vn", "vietnamese", "tiếng việt", "越南语":
      return isEnglish ? "Vietnamese" : "越南语"
    case "auto", "auto (zh/en)", "中英混合自动识别":
      return isEnglish ? "Auto (ZH/EN)" : "中英混合自动识别"
    case "raw", "builtin.raw", "原文":
      return isEnglish ? "Raw" : "原文"
    default:
      return nil
    }
  }
}
