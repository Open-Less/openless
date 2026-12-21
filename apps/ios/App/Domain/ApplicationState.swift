import Foundation

/// Channel-scoped async load container.
/// Retains the last confirmed snapshot while refreshing or reporting an error so
/// sibling tabs and screens never block or clear each other.
struct ApplicationLoadState<Value> {
  var value: Value?
  var isLoading = false
  var error: String?
  var revision: UInt64 = 0
}

nonisolated enum ApplicationFailure: Error, LocalizedError, Sendable {
  case busy
  case invalidVocabulary
  case duplicateVocabulary
  case emptyResult
  case invalidAudio
  case expired
  case coreUnavailable
  case invalidDateRange

  var errorDescription: String? {
    switch self {
    case .busy: "请等待当前操作完成。"
    case .invalidVocabulary: "词条无效，请检查长度和内容。"
    case .duplicateVocabulary: "词典中已存在相同词条。"
    case .emptyResult: "未收到处理结果，请重试。"
    case .invalidAudio: "录音数据无效，请重新录音。"
    case .expired: "请求已过期，请重试。"
    case .coreUnavailable: "共享核心尚未就绪，请稍后重试。"
    case .invalidDateRange: "开始日期不能晚于结束日期。"
    }
  }
}
