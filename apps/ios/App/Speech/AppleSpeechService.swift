import Foundation
import OpenLessShared
import Speech

@MainActor
protocol AppleSpeechBackend: AnyObject {
  var sessionID: String? { get }
  func start(
    id: String,
    localeIdentifier: String?,
    scriptPreference: ChineseScriptPreference,
    hotwords: [String],
    onPartial: @escaping @MainActor @Sendable (String) -> Void,
    onFailure: @escaping @MainActor @Sendable (String) -> Void
  ) async throws
  func consume(_ data: Data, id: String) throws
  func finish(id: String) async throws -> (text: String, duration: UInt64)
  func cancel(id: String?) async
}

/// Dispatches Apple on-device speech recognition across iOS 26+ (`SpeechAnalyzer` ANE)
/// and iOS 16–25 (`SFSpeechRecognizer` offline mode) with unified dynamic locale resolution.
final class AppleSpeechService {
  private var backend: (any AppleSpeechBackend)?

  static func authorizationStatus() -> SFSpeechRecognizerAuthorizationStatus {
    SFSpeechRecognizer.authorizationStatus()
  }

  static func requestSpeechAuthorization() async -> SFSpeechRecognizerAuthorizationStatus {
    await CallbackBridge.value { completion in
      SFSpeechRecognizer.requestAuthorization(completion)
    }
  }

  static func assetStatus(
    localeIdentifier: String? = nil,
    scriptPreference: ChineseScriptPreference = .simplified
  ) async -> AppleSpeechAssetStatus {
    if #available(iOS 26, *) {
      return await ModernAppleSpeechService.assetStatus(
        localeIdentifier: localeIdentifier,
        scriptPreference: scriptPreference
      )
    }
    return LegacyAppleSpeechService.assetStatus(
      localeIdentifier: localeIdentifier,
      scriptPreference: scriptPreference
    )
  }

  static func prepareAssets(
    localeIdentifier: String? = nil,
    scriptPreference: ChineseScriptPreference = .simplified,
    allowDownload: Bool,
    onProgress: (@MainActor @Sendable (Double) -> Void)? = nil
  ) async throws {
    if #available(iOS 26, *) {
      try await ModernAppleSpeechService.prepareAssets(
        localeIdentifier: localeIdentifier,
        scriptPreference: scriptPreference,
        allowDownload: allowDownload,
        onProgress: onProgress
      )
    } else {
      try LegacyAppleSpeechService.prepare(
        localeIdentifier: localeIdentifier,
        scriptPreference: scriptPreference
      )
      onProgress?(1.0)
    }
  }

  func start(
    id: String,
    localeIdentifier: String? = nil,
    scriptPreference: ChineseScriptPreference = .simplified,
    hotwords: [String] = [],
    onPartial: @escaping @MainActor @Sendable (String) -> Void,
    onFailure: @escaping @MainActor @Sendable (String) -> Void
  ) async throws {
    guard backend == nil else { throw ContractError.invalidTransition }
    let current: any AppleSpeechBackend
    if #available(iOS 26, *) {
      current = ModernAppleSpeechService()
    } else {
      current = LegacyAppleSpeechService()
    }
    backend = current
    do {
      try await current.start(
        id: id,
        localeIdentifier: localeIdentifier,
        scriptPreference: scriptPreference,
        hotwords: hotwords,
        onPartial: onPartial,
        onFailure: onFailure
      )
    } catch {
      if backend === current { backend = nil }
      await current.cancel(id: id)
      throw error
    }
  }

  func consume(_ data: Data, id: String) throws {
    guard let backend else { throw VoiceFailure.cancelled }
    try backend.consume(data, id: id)
  }

  func finish(id: String) async throws -> (text: String, duration: UInt64) {
    guard let current = backend else { throw VoiceFailure.cancelled }
    do {
      let result = try await current.finish(id: id)
      if backend === current { backend = nil }
      return result
    } catch {
      if backend === current { backend = nil }
      await current.cancel(id: id)
      throw error
    }
  }

  func cancel(id: String? = nil) async {
    guard let current = backend, id == nil || current.sessionID == id else { return }
    backend = nil
    await current.cancel(id: id)
  }
}
