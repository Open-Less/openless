import Foundation
import OpenLessDomain
import Speech

/// Encodes canonical 16 kHz / 16-bit / Mono PCM into a standard RIFF WAV container.
public enum WAVEncoder {
    public static func encode(pcm16kMono: Data, sampleRate: UInt32 = 16_000, channels: UInt16 = 1, bitsPerSample: UInt16 = 16) -> Data {
        var header = Data(capacity: 44 + pcm16kMono.count)
        let dataSize = UInt32(pcm16kMono.count)
        let chunkSize = 36 &+ dataSize
        let byteRate = sampleRate &* UInt32(channels) &* UInt32(bitsPerSample / 8)
        let blockAlign = channels &* (bitsPerSample / 8)

        func appendUInt32(_ value: UInt32) {
            var le = value.littleEndian
            withUnsafeBytes(of: &le) { header.append(contentsOf: $0) }
        }
        func appendUInt16(_ value: UInt16) {
            var le = value.littleEndian
            withUnsafeBytes(of: &le) { header.append(contentsOf: $0) }
        }

        header.append(contentsOf: "RIFF".utf8)
        appendUInt32(chunkSize)
        header.append(contentsOf: "WAVE".utf8)
        header.append(contentsOf: "fmt ".utf8)
        appendUInt32(16) // PCM subchunk size
        appendUInt16(1)  // PCM format
        appendUInt16(channels)
        appendUInt32(sampleRate)
        appendUInt32(byteRate)
        appendUInt16(blockAlign)
        appendUInt16(bitsPerSample)
        header.append(contentsOf: "data".utf8)
        appendUInt32(dataSize)
        header.append(pcm16kMono)
        return header
    }
}

public protocol ASRProviderClient: Sendable {
    func transcribe(wavData: Data, provider: Provider, apiKey: String?, vocabularyHint: String?) async throws -> String
}

/// OpenAI-compatible `/audio/transcriptions` multipart HTTP client.
public struct OpenAICompatibleASRClient: ASRProviderClient {
    private let session: URLSession

    public init(session: URLSession = .shared) {
        self.session = session
    }

    public func transcribe(wavData: Data, provider: Provider, apiKey: String?, vocabularyHint: String?) async throws -> String {
        guard let url = Self.resolveEndpoint(provider.endpoint) else {
            throw VoicePipelineError.network("Invalid ASR endpoint: \(provider.endpoint)")
        }

        let boundary = "OpenLessBoundary-\(UUID().uuidString)"
        var request = URLRequest(url: url)
        request.httpMethod = "POST"
        request.timeoutInterval = 30
        request.setValue("multipart/form-data; boundary=\(boundary)", forHTTPHeaderField: "Content-Type")
        if let apiKey, !apiKey.isEmpty {
            request.setValue("Bearer \(apiKey)", forHTTPHeaderField: "Authorization")
        }

        var body = Data()
        func appendField(name: String, value: String) {
            body.append(contentsOf: "--\(boundary)\r\n".utf8)
            body.append(contentsOf: "Content-Disposition: form-data; name=\"\(name)\"\r\n\r\n".utf8)
            body.append(contentsOf: "\(value)\r\n".utf8)
        }

        appendField(name: "model", value: provider.model)
        if let hint = vocabularyHint, !hint.isEmpty {
            appendField(name: "prompt", value: hint)
        }

        body.append(contentsOf: "--\(boundary)\r\n".utf8)
        body.append(contentsOf: "Content-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\n".utf8)
        body.append(contentsOf: "Content-Type: audio/wav\r\n\r\n".utf8)
        body.append(wavData)
        body.append(contentsOf: "\r\n--\(boundary)--\r\n".utf8)
        request.httpBody = body

        let (data, response) = try await session.data(for: request)
        guard let http = response as? HTTPURLResponse, (200...299).contains(http.statusCode) else {
            let status = (response as? HTTPURLResponse)?.statusCode ?? -1
            let text = String(data: data, encoding: .utf8) ?? ""
            throw VoicePipelineError.network("ASR HTTP \(status): \(text.prefix(160))")
        }

        struct ASRResponse: Decodable { let text: String }
        if let decoded = try? JSONDecoder().decode(ASRResponse.self, from: data) {
            return decoded.text.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        if let plain = String(data: data, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines), !plain.isEmpty {
            return plain
        }
        throw VoicePipelineError.invalidResponse("Empty ASR response")
    }

    private static func resolveEndpoint(_ raw: String) -> URL? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let base = URL(string: trimmed) else { return nil }
        if base.path.hasSuffix("/audio/transcriptions") { return base }
        return base.appendingPathComponent("audio/transcriptions")
    }
}

/// On-device Apple Speech fallback for offline transcription when no cloud ASR is selected.
public struct AppleSpeechASRClient: Sendable {
    public init() {}

    @MainActor public func transcribe(wavData: Data, locale: Locale = .current) async throws -> String {
        let authorization = await withCheckedContinuation { continuation in
            SFSpeechRecognizer.requestAuthorization { @Sendable value in continuation.resume(returning: value) }
        }
        guard authorization == .authorized else {
            throw VoicePipelineError.localEngineUnavailable("Speech recognition permission denied")
        }
        guard let recognizer = SFSpeechRecognizer(locale: locale), recognizer.isAvailable,
              recognizer.supportsOnDeviceRecognition else {
            throw VoicePipelineError.localEngineUnavailable("Apple on-device speech recognition is unavailable")
        }
        let tempURL = FileManager.default.temporaryDirectory.appending(path: "ol-\(UUID().uuidString).wav")
        try wavData.write(to: tempURL, options: .atomic)
        defer { try? FileManager.default.removeItem(at: tempURL) }

        let request = SFSpeechURLRecognitionRequest(url: tempURL)
        request.shouldReportPartialResults = false
        request.requiresOnDeviceRecognition = true
        let pending = AppleSpeechPending()
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                pending.continuation = continuation
                if Task.isCancelled { pending.finish(.failure(CancellationError())); return }
                pending.task = recognizer.recognitionTask(with: request) { @Sendable result, error in
                    let message = error?.localizedDescription
                    let text = result.flatMap { $0.isFinal ? $0.bestTranscription.formattedString : nil }
                    Task { @MainActor in
                        if let text { pending.finish(.success(text.trimmingCharacters(in: .whitespacesAndNewlines))) }
                        else if let message { pending.finish(.failure(VoicePipelineError.localEngineUnavailable(message))) }
                    }
                }
                pending.timer = Task { @MainActor in
                    do { try await Task.sleep(for: .seconds(30)) } catch { return }
                    pending.finish(.failure(VoicePipelineError.localEngineUnavailable("Speech recognition timed out")))
                }
            }
        } onCancel: {
            Task { @MainActor in pending.finish(.failure(CancellationError())) }
        }
    }
}

@MainActor private final class AppleSpeechPending {
    var continuation: CheckedContinuation<String, any Error>?
    var task: SFSpeechRecognitionTask?
    var timer: Task<Void, Never>?

    func finish(_ result: Result<String, any Error>) {
        guard let continuation else { return }
        self.continuation = nil
        timer?.cancel()
        timer = nil
        task?.cancel()
        task = nil
        continuation.resume(with: result)
    }
}
