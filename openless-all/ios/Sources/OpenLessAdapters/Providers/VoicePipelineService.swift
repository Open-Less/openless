import Foundation
import OpenLessDomain

/// End-to-end voice processing pipeline:
/// `16 kHz Int16 Mono PCM` -> WAV -> (Omni direct OR ASR -> optional LLM polish / translation).
/// Respects the user's active ASR/LLM/Omni provider selection immediately on every invocation.
public struct VoicePipelineService: VoicePipelinePort {
    private let credentials: any ProviderCredentialStore
    private let asrClient: any ASRProviderClient
    private let llmClient: any LLMProviderClient
    private let omniClient: any OmniProviderClient
    private let localTranscription: (@Sendable (Data) async throws -> String)?
    private let appleSpeech: AppleSpeechASRClient

    public init(
        credentials: any ProviderCredentialStore,
        asrClient: any ASRProviderClient = OpenAICompatibleASRClient(),
        llmClient: any LLMProviderClient = OpenAICompatibleLLMClient(),
        omniClient: any OmniProviderClient = OpenAICompatibleOmniClient(),
        appleSpeech: AppleSpeechASRClient = AppleSpeechASRClient(),
        localTranscription: (@Sendable (Data) async throws -> String)? = nil
    ) {
        self.credentials = credentials
        self.asrClient = asrClient
        self.llmClient = llmClient
        self.omniClient = omniClient
        self.appleSpeech = appleSpeech
        self.localTranscription = localTranscription
    }

    public func process(
        pcm16kMono: Data,
        durationSeconds: TimeInterval,
        intent: KeyboardVoiceIntent,
        snapshot: AppSnapshot
    ) async throws -> VoiceProcessingResult {
        guard !pcm16kMono.isEmpty else { throw VoicePipelineError.emptyAudio }

        let wavData = WAVEncoder.encode(pcm16kMono: pcm16kMono)
        let prefs = snapshot.preferences
        let style = snapshot.library.styles.first(where: { $0.id == intent.stylePackID }) ?? .original
        let vocabHint = Self.vocabularyHint(from: snapshot.library.words)

        // 1. Direct Omni pipeline if selected and an active Omni provider exists
        if prefs.pipeline == .omni, let omniProvider = activeProvider(.omni, in: prefs) {
            let apiKey = credentials.apiKey(for: omniProvider.id)
            let output = try await omniClient.transcribeAndProcess(
                pcm16kMono: pcm16kMono,
                stylePrompt: style.prompt,
                targetLanguage: intent.targetLanguage,
                provider: omniProvider,
                apiKey: apiKey,
                vocabularyHint: vocabHint
            )
            let saved = Self.estimateSecondsSaved(text: output, speakingDuration: durationSeconds)
            return VoiceProcessingResult(
                rawTranscript: output,
                finalText: output,
                styleTitle: intent.targetLanguage.map { "翻译 · \($0.code)" } ?? style.title,
                secondsSaved: saved
            )
        }

        // 2. ASR step: active cloud ASR provider if configured, otherwise on-device Apple Speech
        let transcript: String
        if let asrProvider = activeProvider(.asr, in: prefs) {
            let apiKey = credentials.apiKey(for: asrProvider.id)
            transcript = try await asrClient.transcribe(
                wavData: wavData,
                provider: asrProvider,
                apiKey: apiKey,
                vocabularyHint: vocabHint
            )
        } else if prefs.engine == .senseVoice, let localTranscription {
            transcript = try await localTranscription(pcm16kMono)
        } else if prefs.engine == .apple {
            transcript = try await appleSpeech.transcribe(wavData: wavData)
        } else {
            throw VoicePipelineError.missingProvider(.asr)
        }
        guard !transcript.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            throw VoicePipelineError.invalidResponse("No speech detected")
        }

        // 3. Post-processing (Style Polish / Real-time Translation) if LLM provider is available
        let wantsPostProcess = intent.targetLanguage != nil
            || style.id != StylePack.original.id
            || prefs.automaticPolish
            || prefs.pipeline == .llm

        var finalText = transcript
        if wantsPostProcess, let llmProvider = activeProvider(.llm, in: prefs), !transcript.isEmpty {
            let apiKey = credentials.apiKey(for: llmProvider.id)
            finalText = try await llmClient.complete(
                transcript: transcript,
                stylePrompt: style.prompt,
                targetLanguage: intent.targetLanguage,
                provider: llmProvider,
                apiKey: apiKey,
                vocabularyHint: vocabHint
            )
        }

        let styleTitle = intent.targetLanguage.map { "翻译 · \($0.code)" } ?? style.title
        let saved = Self.estimateSecondsSaved(text: finalText, speakingDuration: durationSeconds)
        return VoiceProcessingResult(
            rawTranscript: transcript,
            finalText: finalText,
            styleTitle: styleTitle,
            secondsSaved: saved
        )
    }

    private func activeProvider(_ kind: ProviderKind, in prefs: Preferences) -> Provider? {
        guard let id = prefs.activeProviders[kind] else { return nil }
        return prefs.providers.first(where: { $0.id == id && $0.kind == kind })
    }

    private static func vocabularyHint(from words: [Word]) -> String? {
        let top = words.prefix(40).map(\.text).filter { !$0.isEmpty }
        return top.isEmpty ? nil : top.joined(separator: ", ")
    }

    /// Estimates typing time saved relative to speaking time (~3.2 chars/sec mobile typing baseline).
    public static func estimateSecondsSaved(text: String, speakingDuration: TimeInterval) -> Int {
        let typingEstimate = Double(text.count) / 3.2
        return max(1, Int(round(max(0, typingEstimate - max(0, speakingDuration)))))
    }
}
