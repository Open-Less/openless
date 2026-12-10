import Foundation
import OpenLessDomain

public protocol OmniProviderClient: Sendable {
    func transcribeAndProcess(
        pcm16kMono: Data, stylePrompt: String, targetLanguage: TargetLanguage?,
        provider: Provider, apiKey: String?, vocabularyHint: String?
    ) async throws -> String
}

public struct OpenAICompatibleOmniClient: OmniProviderClient {
    private let session: URLSession

    public init(session: URLSession = .shared) { self.session = session }

    public func transcribeAndProcess(
        pcm16kMono: Data, stylePrompt: String, targetLanguage: TargetLanguage?,
        provider: Provider, apiKey: String?, vocabularyHint: String?
    ) async throws -> String {
        guard pcm16kMono.count.isMultiple(of: 2), !pcm16kMono.isEmpty else { throw VoicePipelineError.emptyAudio }
        guard let url = Self.endpoint(provider.endpoint, model: provider.model) else {
            throw VoicePipelineError.network("Invalid realtime endpoint")
        }
        var request = URLRequest(url: url, timeoutInterval: 45)
        if let apiKey, !apiKey.isEmpty { request.setValue("Bearer \(apiKey)", forHTTPHeaderField: "Authorization") }
        let socket = session.webSocketTask(with: request)
        socket.maximumMessageSize = 512 * 1024
        socket.resume()
        defer { socket.cancel(with: .normalClosure, reason: nil) }

        let target = targetLanguage.map { "Translate the transcript into \(OpenAICompatibleLLMClient.languageName($0))." } ?? "Transcribe the audio."
        let instruction = [target, stylePrompt, vocabularyHint.map { "Preferred vocabulary: \($0)" } ?? "", "Return only the finished text."].joined(separator: "\n")
        return try await withThrowingTaskGroup(of: String.self) { group in
            group.addTask {
                try await Self.send([
                    "type": "session.update",
                    "session": [
                        "type": "realtime", "output_modalities": ["text"], "instructions": instruction,
                        "audio": ["input": ["format": ["type": "audio/pcm", "rate": 24_000], "turn_detection": NSNull()]],
                    ],
                ], to: socket)
                var ready = false
                while !ready {
                    let event = try await Self.receive(from: socket)
                    ready = event["type"] as? String == "session.updated"
                }
                for start in stride(from: 0, to: pcm16kMono.count, by: 3_200) {
                    let input = pcm16kMono[start..<min(start + 3_200, pcm16kMono.count)]
                    try await Self.send(["type": "input_audio_buffer.append", "audio": Self.resample(input).base64EncodedString()], to: socket)
                }
                try await Self.send(["type": "input_audio_buffer.commit"], to: socket)
                try await Self.send(["type": "response.create"], to: socket)
                var text = ""
                while true {
                    let event = try await Self.receive(from: socket)
                    switch event["type"] as? String {
                    case "response.output_text.delta", "response.text.delta":
                        text.append(event["delta"] as? String ?? "")
                        guard text.utf8.count <= 128 * 1024 else { throw VoicePipelineError.invalidResponse("Realtime response exceeds size limit") }
                    case "response.done":
                        let result = text.trimmingCharacters(in: .whitespacesAndNewlines)
                        let response = event["response"] as? [String: Any]
                        guard response?["status"] as? String == "completed", !result.isEmpty else {
                            throw VoicePipelineError.invalidResponse("Realtime response ended without text")
                        }
                        return result
                    default: break
                    }
                }
            }
            group.addTask {
                try await Task.sleep(for: .seconds(45))
                socket.cancel(with: .goingAway, reason: nil)
                throw VoicePipelineError.network("Realtime request timed out")
            }
            defer { group.cancelAll(); socket.cancel(with: .normalClosure, reason: nil) }
            guard let result = try await group.next() else { throw VoicePipelineError.invalidResponse("Empty realtime response") }
            return result
        }
    }

    private static func endpoint(_ raw: String, model: String) -> URL? {
        guard var url = URLComponents(string: raw.trimmingCharacters(in: .whitespacesAndNewlines)),
              let scheme = url.scheme, ["https", "wss"].contains(scheme), url.host != nil,
              url.user == nil, url.password == nil else { return nil }
        url.scheme = "wss"
        let path = url.path.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        url.path = path.isEmpty ? "/v1/realtime" : "/" + (path.hasSuffix("realtime") ? path : path + "/realtime")
        url.queryItems = (url.queryItems ?? []).filter { $0.name != "model" } + [URLQueryItem(name: "model", value: model)]
        return url.url
    }

    private static func send(_ object: [String: Any], to socket: URLSessionWebSocketTask) async throws {
        let data = try JSONSerialization.data(withJSONObject: object)
        try await socket.send(.string(String(decoding: data, as: UTF8.self)))
    }

    private static func receive(from socket: URLSessionWebSocketTask) async throws -> [String: Any] {
        let data: Data
        switch try await socket.receive() {
        case .data(let payload): data = payload
        case .string(let message): data = Data(message.utf8)
        @unknown default: throw VoicePipelineError.invalidResponse("Unsupported realtime message")
        }
        guard let payload = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw VoicePipelineError.invalidResponse("Invalid realtime JSON")
        }
        guard payload["type"] as? String != "error" else {
            let error = payload["error"] as? [String: Any]
            let code = error?["code"] as? String ?? "server_error"
            throw VoicePipelineError.network("Realtime error: \(code)")
        }
        return payload
    }

    private static func resample(_ pcm: Data.SubSequence) -> Data {
        let bytes = Array(pcm)
        var output = Data(capacity: bytes.count * 3 / 2)
        let frames = bytes.count / 2
        func sample(_ index: Int) -> Int {
            Int(Int16(bitPattern: UInt16(bytes[index * 2]) | UInt16(bytes[index * 2 + 1]) << 8))
        }
        for frame in 0..<(frames * 3 / 2) {
            let index = (frame * 2) / 3
            let fraction = (frame * 2) % 3
            let blended = (sample(index) * (3 - fraction) + sample(min(index + 1, frames - 1)) * fraction) / 3
            let bits = UInt16(bitPattern: Int16(blended))
            output.append(UInt8(truncatingIfNeeded: bits))
            output.append(UInt8(truncatingIfNeeded: bits >> 8))
        }
        return output
    }
}
