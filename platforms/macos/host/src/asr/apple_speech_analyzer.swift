// C entry points for SpeechAnalyzer + SpeechTranscriber (macOS 26+). Both block
// the calling worker and never retain `context` after they return.
import AVFoundation
import Foundation
import Speech

// Mirrored by `Outcome` in apple_speech/analyzer.rs.
private let ok: Int32 = 0
private let unsupported: Int32 = 1
private let modelMissing: Int32 = 2
private let stopped: Int32 = 3
private let failed: Int32 = 4

private final class Box: @unchecked Sendable {
    var status = failed
    var text = ""
}

// Xcode before 26 has no SpeechAnalyzer SDK; those builds keep the old engine.
#if compiler(>=6.2)
@available(macOS 26.0, *)
private func transcriber(_ identifier: String?) async -> SpeechTranscriber? {
    let requested = identifier.map(Locale.init(identifier:)) ?? .current
    guard SpeechTranscriber.isAvailable,
          let locale = await SpeechTranscriber.supportedLocale(equivalentTo: requested)
    else { return nil }
    return SpeechTranscriber(locale: locale, preset: .transcription)
}

/// Reserves the module's locale, giving up the oldest one at the system limit.
/// Nil means the model is already on this Mac.
@available(macOS 26.0, *)
private func installation(_ module: SpeechTranscriber) async throws -> AssetInstallationRequest? {
    let reserved = await AssetInventory.reservedLocales
    if reserved.count >= AssetInventory.maximumReservedLocales, let oldest = reserved.first,
       !module.selectedLocales.contains(where: reserved.contains) {
        _ = await AssetInventory.release(reservedLocale: oldest)
    }
    return try await AssetInventory.assetInstallationRequest(supporting: [module])
}

@available(macOS 26.0, *)
private func transcribe(_ buffer: AVAudioPCMBuffer, _ locale: String?, _ box: Box) async throws {
    guard let module = await transcriber(locale) else { box.status = unsupported; return }
    // A model already on this Mac reports `.supported` until this app reserves
    // its locale; the request reserves it and is nil when nothing is missing.
    if await AssetInventory.status(forModules: [module]) != .installed,
       try await installation(module) != nil {
        box.status = modelMissing
        return
    }
    guard let format = await SpeechAnalyzer.bestAvailableAudioFormat(
        compatibleWith: [module], considering: buffer.format) else { box.status = unsupported; return }
    let input = try convert(buffer, to: format)
    let analyzer = SpeechAnalyzer(modules: [module])
    let results = Task {
        var text = ""
        for try await result in module.results where result.isFinal {
            text += String(result.text.characters)
        }
        return text
    }
    try await withTaskCancellationHandler {
        let stream = AsyncStream<AnalyzerInput> { $0.yield(AnalyzerInput(buffer: input)); $0.finish() }
        if let end = try await analyzer.analyzeSequence(stream) {
            try await analyzer.finalizeAndFinish(through: end)
        } else {
            await analyzer.cancelAndFinishNow()
        }
        box.text = try await results.value
    } onCancel: {
        results.cancel()
        Task { await analyzer.cancelAndFinishNow() }
    }
    box.status = ok
}

private func convert(_ source: AVAudioPCMBuffer, to format: AVAudioFormat) throws -> AVAudioPCMBuffer {
    if source.format == format { return source }
    let frames = Double(source.frameLength) * format.sampleRate / source.format.sampleRate
    guard let converter = AVAudioConverter(from: source.format, to: format),
          let output = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(frames) + 1024)
    else { throw CocoaError(.featureUnsupported) }
    var supplied = false
    var error: NSError?
    converter.convert(to: output, error: &error) { _, status in
        status.pointee = supplied ? .endOfStream : .haveData
        defer { supplied = true }
        return supplied ? nil : source
    }
    if let error { throw error }
    return output
}

@available(macOS 26.0, *)
private func install(_ locale: String?, _ progress: Progress, _ box: Box) async throws {
    guard let module = await transcriber(locale) else { box.status = unsupported; return }
    if let request = try await installation(module) {
        progress.addChild(request.progress, withPendingUnitCount: 100)
        try await request.downloadAndInstall()
    }
    box.status = ok
}
#endif

/// Runs `work`, calling `tick` on this thread until it ends; false cancels.
private func wait(_ box: Box, tick: () -> Bool, _ work: @escaping @Sendable () async throws -> Void) {
    let done = DispatchSemaphore(value: 0)
    let task = Task.detached {
        do { try await work() } catch { box.status = failed; box.text = error.localizedDescription }
        done.signal()
    }
    while done.wait(timeout: .now() + .milliseconds(50)) == .timedOut {
        if !tick() {
            // The worker owns its own state, so a stuck analyzer cannot block us.
            task.cancel()
            return
        }
    }
}

/// `output` receives the transcript on `ok` or a message on `failed`; free() it.
@_cdecl("openless_speech_analyzer_transcribe")
public func speechAnalyzerTranscribe(
    _ locale: UnsafePointer<CChar>?, _ samples: UnsafePointer<Int16>, _ count: Int,
    _ context: UnsafeMutableRawPointer, _ proceed: @convention(c) (UnsafeMutableRawPointer) -> Bool,
    _ output: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>
) -> Int32 {
    #if compiler(>=6.2)
    guard #available(macOS 26.0, *),
          let format = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 16_000, channels: 1, interleaved: true),
          let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(count)),
          let channel = buffer.int16ChannelData?[0] else { return unsupported }
    channel.update(from: samples, count: count)
    buffer.frameLength = AVAudioFrameCount(count)
    let identifier = locale.map { String(cString: $0) }
    let box = Box()
    var running = true
    nonisolated(unsafe) let audio = buffer
    wait(box, tick: { running = proceed(context); return running }) {
        try await transcribe(audio, identifier, box)
    }
    guard running else { return stopped }
    output.pointee = strdup(box.text)
    return box.status
    #else
    return unsupported
    #endif
}

/// Downloads the locale's model if needed, reporting 0...1 to `report`.
@_cdecl("openless_speech_analyzer_install")
public func speechAnalyzerInstall(
    _ locale: UnsafePointer<CChar>?, _ context: UnsafeMutableRawPointer,
    _ report: @convention(c) (UnsafeMutableRawPointer, Double) -> Void,
    _ output: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>
) -> Int32 {
    #if compiler(>=6.2)
    guard #available(macOS 26.0, *) else { return unsupported }
    let identifier = locale.map { String(cString: $0) }
    let progress = Progress(totalUnitCount: 100)
    let box = Box()
    wait(box, tick: { report(context, progress.fractionCompleted); return true }) {
        try await install(identifier, progress, box)
    }
    output.pointee = strdup(box.text)
    return box.status
    #else
    return unsupported
    #endif
}
