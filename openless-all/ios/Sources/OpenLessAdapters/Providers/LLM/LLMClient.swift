import Foundation
import OpenLessDomain

public protocol LLMProviderClient: Sendable {
    func complete(
        transcript: String,
        stylePrompt: String,
        targetLanguage: TargetLanguage?,
        provider: Provider,
        apiKey: String?,
        vocabularyHint: String?
    ) async throws -> String
}

/// OpenAI-compatible `/chat/completions` client for style polishing and real-time translation.
public struct OpenAICompatibleLLMClient: LLMProviderClient {
    private let session: URLSession

    public init(session: URLSession = .shared) {
        self.session = session
    }

    public func complete(
        transcript: String,
        stylePrompt: String,
        targetLanguage: TargetLanguage?,
        provider: Provider,
        apiKey: String?,
        vocabularyHint: String?
    ) async throws -> String {
        guard let url = Self.resolveEndpoint(provider.endpoint) else {
            throw VoicePipelineError.network("Invalid LLM endpoint: \(provider.endpoint)")
        }

        var systemParts = [stylePrompt]
        if let targetLanguage {
            systemParts.append("Translate the final result naturally into \(Self.languageName(targetLanguage)). Output ONLY the translated text without explanations.")
        } else {
            systemParts.append("Output ONLY the final polished text without explanations or markdown wrappers.")
        }
        if let hint = vocabularyHint, !hint.isEmpty {
            systemParts.append("Preferred vocabulary terms: \(hint)")
        }

        struct Message: Encodable { let role: String; let content: String }
        struct Payload: Encodable {
            let model: String
            let temperature: Double
            let messages: [Message]
        }

        let payload = Payload(
            model: provider.model,
            temperature: 0.2,
            messages: [
                Message(role: "system", content: systemParts.joined(separator: "\n")),
                Message(role: "user", content: transcript),
            ]
        )

        var request = URLRequest(url: url)
        request.httpMethod = "POST"
        request.timeoutInterval = 30
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        if let apiKey, !apiKey.isEmpty {
            request.setValue("Bearer \(apiKey)", forHTTPHeaderField: "Authorization")
        }
        request.httpBody = try JSONEncoder().encode(payload)

        let (data, response) = try await session.data(for: request)
        guard let http = response as? HTTPURLResponse, (200...299).contains(http.statusCode) else {
            let status = (response as? HTTPURLResponse)?.statusCode ?? -1
            let text = String(data: data, encoding: .utf8) ?? ""
            throw VoicePipelineError.network("LLM HTTP \(status): \(text.prefix(160))")
        }

        struct ChatResponse: Decodable {
            struct Choice: Decodable {
                struct Msg: Decodable { let content: String }
                let message: Msg
            }
            let choices: [Choice]
        }
        let decoded = try JSONDecoder().decode(ChatResponse.self, from: data)
        guard let content = decoded.choices.first?.message.content.trimmingCharacters(in: .whitespacesAndNewlines),
              !content.isEmpty else {
            throw VoicePipelineError.invalidResponse("Empty LLM completion")
        }
        return content
    }

    private static func resolveEndpoint(_ raw: String) -> URL? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let base = URL(string: trimmed) else { return nil }
        if base.path.hasSuffix("/chat/completions") { return base }
        return base.appendingPathComponent("chat/completions")
    }

    public static func languageName(_ target: TargetLanguage) -> String {
        switch target {
        case .english: "English"
        case .chinese: "Simplified Chinese"
        case .japanese: "Japanese"
        case .korean: "Korean"
        case .french: "French"
        case .german: "German"
        case .spanish: "Spanish"
        case .italian: "Italian"
        case .russian: "Russian"
        case .portuguese: "Portuguese"
        case .arabic: "Arabic"
        case .thai: "Thai"
        }
    }
}
