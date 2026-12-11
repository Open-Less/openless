import AVFoundation
import Foundation
import OpenLessShared
import Speech

/// Pure on-device Apple recognizer fallback for iOS 16–25 (`SFSpeechRecognizer`).
/// Enforces `requiresOnDeviceRecognition = true` so audio is never silently uploaded to Apple servers,
/// resolves dynamic locales across Simplified/Traditional Chinese, English, Japanese, and Korean,
/// and streams volatile partial results via `onPartial`.
final class LegacyAppleSpeechService: AppleSpeechBackend {
  private var recognizer: SFSpeechRecognizer?
  private var request: SFSpeechAudioBufferRecognitionRequest?
  private let cachedTargetFormat: AVAudioFormat? = AudioPCM.makeTargetFormat()
  private var recognitionTask: SFSpeechRecognitionTask?
  private var completion: CheckedContinuation<Void, Error>?
  private var finalDeadline: Task<Void, Never>?
  private var transcript = ""
  private var lastFailure: String?
  private var finalReceived = false
  private var finishing = false
  private var failureReported = false
  private var receivedBytes: UInt64 = 0
  private(set) var sessionID: String?

  private static func resolveOnDeviceRecognizer(
    localeIdentifier: String?,
    scriptPreference: ChineseScriptPreference = .simplified
  ) -> SFSpeechRecognizer? {
    let candidates = SpeechLocaleResolver.candidateLocales(
      preferred: localeIdentifier,
      scriptPreference: scriptPreference
    )
    for locale in candidates {
      if let recognizer = SFSpeechRecognizer(locale: locale), recognizer.supportsOnDeviceRecognition {
        return recognizer
      }
    }
    return nil
  }

  static func assetStatus(
    localeIdentifier: String?,
    scriptPreference: ChineseScriptPreference = .simplified
  ) -> AppleSpeechAssetStatus {
    guard let recognizer = resolveOnDeviceRecognizer(
      localeIdentifier: localeIdentifier,
      scriptPreference: scriptPreference
    ) else {
      return .unsupported
    }
    return recognizer.isAvailable ? .installed : .unsupported
  }

  static func prepare(
    localeIdentifier: String?,
    scriptPreference: ChineseScriptPreference = .simplified
  ) throws {
    guard let recognizer = resolveOnDeviceRecognizer(
      localeIdentifier: localeIdentifier,
      scriptPreference: scriptPreference
    ) else {
      throw VoiceFailure.unsupportedLanguage
    }
    guard recognizer.isAvailable else {
      throw VoiceFailure.recognition("系统语音识别暂不可用，请稍后重试。")
    }
  }

  func start(
    id: String,
    localeIdentifier: String?,
    scriptPreference: ChineseScriptPreference = .simplified,
    hotwords: [String] = [],
    onPartial: @escaping @MainActor @Sendable (String) -> Void,
    onFailure: @escaping @MainActor @Sendable (String) -> Void
  ) async throws {
    guard sessionID == nil else { throw ContractError.invalidTransition }
    try Self.prepare(localeIdentifier: localeIdentifier, scriptPreference: scriptPreference)
    guard let recognizer = Self.resolveOnDeviceRecognizer(
      localeIdentifier: localeIdentifier,
      scriptPreference: scriptPreference
    ) else {
      throw VoiceFailure.unsupportedLanguage
    }

    let request = SFSpeechAudioBufferRecognitionRequest()
    request.requiresOnDeviceRecognition = true
    request.shouldReportPartialResults = true
    request.taskHint = .dictation
    if !hotwords.isEmpty {
      request.contextualStrings = Array(hotwords.prefix(100))
    }
    if #available(iOS 16, *) {
      request.addsPunctuation = true
    }

    self.recognizer = recognizer
    self.request = request
    transcript = ""
    receivedBytes = 0
    finalReceived = false
    finishing = false
    failureReported = false
    lastFailure = nil
    sessionID = id

    recognitionTask = recognizer.recognitionTask(with: request) { @Sendable [weak self] result, error in
      let text = result?.bestTranscription.formattedString
      let isFinal = result?.isFinal == true
      let errorText = error?.localizedDescription
      Task { @MainActor [weak self] in
        guard let self, self.sessionID == id else { return }
        if let text {
          self.transcript = text
          onPartial(text)
        }
        if isFinal {
          self.finalReceived = true
          self.resolveWaiter()
        } else if let errorText {
          self.lastFailure = errorText
          self.resolveWaiter(error: VoiceFailure.recognition(errorText))
          if !self.finishing && !self.failureReported {
            self.failureReported = true
            onFailure(errorText)
          }
        }
      }
    }
  }

  func consume(_ data: Data, id: String) throws {
    guard sessionID == id, let request else { throw VoiceFailure.cancelled }
    if let lastFailure { throw VoiceFailure.recognition(lastFailure) }
    guard !finalReceived else {
      throw VoiceFailure.recognition("系统识别会话已结束，请重新开始。")
    }
    guard let format = cachedTargetFormat ?? AudioPCM.makeTargetFormat() else { throw VoiceFailure.format }
    let buffer = try AudioPCM.makeBuffer(from: data, format: format)
    receivedBytes += UInt64(data.count)
    request.append(buffer)
  }

  func finish(id: String) async throws -> (text: String, duration: UInt64) {
    guard sessionID == id, !finishing else { throw VoiceFailure.cancelled }
    if let lastFailure { throw VoiceFailure.recognition(lastFailure) }
    finishing = true
    request?.endAudio()

    if !finalReceived {
      try await withTaskCancellationHandler {
        try await withCheckedThrowingContinuation { continuation in
          completion = continuation
          finalDeadline = Task { [weak self] in
            do { try await Task.sleep(for: .seconds(8)) } catch { return }
            guard let self, self.sessionID == id else { return }
            self.resolveWaiter(error: VoiceFailure.recognition("系统识别结束超时，请重试。"))
          }
        }
      } onCancel: { [weak self] in
        Task { @MainActor in await self?.cancel(id: id) }
      }
    }

    guard sessionID == id else { throw VoiceFailure.cancelled }
    if Task.isCancelled {
      await cancel(id: id)
      throw CancellationError()
    }
    let result = (text: transcript, duration: receivedBytes * 1000 / UInt64(AudioPCM.bytesPerSecond))
    await cancel(id: id)
    return result
  }

  func cancel(id: String? = nil) async {
    if let id, id != sessionID { return }
    sessionID = nil
    resolveWaiter(error: VoiceFailure.cancelled)
    recognitionTask?.cancel()
    recognitionTask = nil
    request = nil
    recognizer = nil
    transcript = ""
    receivedBytes = 0
    finishing = false
    failureReported = false
    finalReceived = false
    lastFailure = nil
  }

  private func resolveWaiter(error: Error? = nil) {
    finalDeadline?.cancel()
    finalDeadline = nil
    let waiter = completion
    completion = nil
    if let error {
      waiter?.resume(throwing: error)
    } else {
      waiter?.resume()
    }
  }
}
