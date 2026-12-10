@preconcurrency import AVFoundation
import Foundation
import OpenLessDomain

/// On-demand hardware microphone capture controller emitting canonical 16 kHz / 16-bit / Mono PCM.
/// Enforces input-format validation, a 1.2s first-PCM-frame watchdog, bounded memory, and immediate
/// microphone release upon stop or cancel.
@MainActor
public final class OnDemandAudioController: AudioCapturePort {
    public static let targetSampleRate: Double = 16_000
    public static let firstFrameTimeoutSeconds: Double = 1.2
    /// Hard cap at ~5 minutes of 16 kHz Int16 mono (~9.6 MB) to prevent unbounded memory growth.
    nonisolated public static let maxBufferBytes = 16_000 * 2 * 300

    private let engine = AVAudioEngine()
    private let buffer = CaptureBuffer()

    private final class CaptureBuffer: @unchecked Sendable {
        private let lock = NSLock()
        private var bytes = Data()
        var hasFrames: Bool { lock.withLock { !bytes.isEmpty } }
        func append(_ chunk: Data, limit: Int) {
            lock.withLock {
                if bytes.count + chunk.count <= limit { bytes.append(chunk) }
            }
        }
        func reset() -> Data {
            lock.withLock {
                let recorded = bytes
                bytes = Data()
                return recorded
            }
        }
    }

    private final class Converter: @unchecked Sendable {
        let inputRate: Double
        let output: AVAudioFormat
        let converter: AVAudioConverter

        init(inputRate: Double, output: AVAudioFormat, converter: AVAudioConverter) {
            self.inputRate = inputRate
            self.output = output
            self.converter = converter
        }

        func convert(_ input: AVAudioPCMBuffer) -> (Data, Float)? {
            let frames = AVAudioFrameCount(Double(input.frameLength) * output.sampleRate / inputRate + 32)
            guard let converted = AVAudioPCMBuffer(pcmFormat: output, frameCapacity: frames) else { return nil }
            var error: NSError?
            var provided = false
            converter.convert(to: converted, error: &error) { _, status in
                if provided { status.pointee = .noDataNow; return nil }
                provided = true
                status.pointee = .haveData
                return input
            }
            guard error == nil, converted.frameLength > 0, let channels = converted.int16ChannelData else { return nil }
            let count = Int(converted.frameLength)
            let pcm = Data(bytes: channels[0], count: count * MemoryLayout<Int16>.size)
            return (pcm, OnDemandAudioController.computeNormalizedRMS(samples: channels[0], count: count))
        }
    }
    private var isCapturing = false
    private var currentSessionID: String?
    private var startedAt: Date?
    private var watchdogTask: Task<Void, Never>?
    private var elapsedTask: Task<Void, Never>?
    private var didRetryOnce = false

    public init() {}

    public var isAvailable: Bool {
        #if os(iOS)
        return AVAudioApplication.shared.recordPermission != .denied
        #else
        return true
        #endif
    }

    public func start(
        sessionID: String,
        onPCM: @escaping @Sendable (Data) -> Void,
        onLevel: @escaping @Sendable (Float) -> Void,
        onElapsed: @escaping @Sendable (TimeInterval) -> Void,
        onFailure: @escaping @Sendable (AudioCaptureError) -> Void
    ) throws {
        guard !isCapturing else { throw AudioCaptureError.alreadyRecording }
        didRetryOnce = false
        try beginCapture(sessionID: sessionID, onPCM: onPCM, onLevel: onLevel, onElapsed: onElapsed, onFailure: onFailure)
    }

    public func stopAndDrain() async throws -> Data {
        guard isCapturing else { throw AudioCaptureError.notRecording }
        teardownEngine()
        return buffer.reset()
    }

    public func cancel() {
        teardownEngine()
        _ = buffer.reset()
    }

    // MARK: - Internal Engine Lifecycle

    private func beginCapture(
        sessionID: String,
        onPCM: @escaping @Sendable (Data) -> Void,
        onLevel: @escaping @Sendable (Float) -> Void,
        onElapsed: @escaping @Sendable (TimeInterval) -> Void,
        onFailure: @escaping @Sendable (AudioCaptureError) -> Void
    ) throws {
        #if os(iOS)
        let session = AVAudioSession.sharedInstance()
        do {
            try session.setCategory(.playAndRecord, mode: .measurement, options: [.defaultToSpeaker, .allowBluetoothHFP, .mixWithOthers])
            try session.setActive(true, options: [])
        } catch {
            throw AudioCaptureError.engineFailed(error.localizedDescription)
        }
        #endif

        let inputNode = engine.inputNode
        let inputFormat = inputNode.outputFormat(forBus: 0)
        guard inputFormat.sampleRate > 0, inputFormat.channelCount > 0 else {
            throw AudioCaptureError.invalidAudioFormat
        }

        guard let targetFormat = AVAudioFormat(
            commonFormat: .pcmFormatInt16,
            sampleRate: Self.targetSampleRate,
            channels: 1,
            interleaved: true
        ), let converter = AVAudioConverter(from: inputFormat, to: targetFormat) else {
            throw AudioCaptureError.invalidAudioFormat
        }

        _ = buffer.reset()
        currentSessionID = sessionID
        startedAt = Date()
        isCapturing = true

        let conversion = Converter(inputRate: inputFormat.sampleRate, output: targetFormat, converter: converter)
        let buffer = self.buffer
        inputNode.installTap(onBus: 0, bufferSize: 1024, format: inputFormat) { @Sendable input, _ in
            guard let (pcm, level) = conversion.convert(input) else { return }
            buffer.append(pcm, limit: Self.maxBufferBytes)
            onPCM(pcm)
            onLevel(level)
        }

        do {
            engine.prepare()
            try engine.start()
        } catch {
            teardownEngine()
            throw AudioCaptureError.engineFailed(error.localizedDescription)
        }

        startWatchdog(sessionID: sessionID, onPCM: onPCM, onLevel: onLevel, onElapsed: onElapsed, onFailure: onFailure)
        startElapsedTicker(sessionID: sessionID, onElapsed: onElapsed)
    }

    private func startWatchdog(
        sessionID: String,
        onPCM: @escaping @Sendable (Data) -> Void,
        onLevel: @escaping @Sendable (Float) -> Void,
        onElapsed: @escaping @Sendable (TimeInterval) -> Void,
        onFailure: @escaping @Sendable (AudioCaptureError) -> Void
    ) {
        watchdogTask?.cancel()
        watchdogTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(Self.firstFrameTimeoutSeconds))
            guard !Task.isCancelled, let self, self.isCapturing, self.currentSessionID == sessionID else { return }

            let gotFrame = self.buffer.hasFrames
            guard !gotFrame else { return }

            if !self.didRetryOnce {
                self.didRetryOnce = true
                self.teardownEngine()
                do {
                    try self.beginCapture(sessionID: sessionID, onPCM: onPCM, onLevel: onLevel, onElapsed: onElapsed, onFailure: onFailure)
                } catch {
                    self.teardownEngine()
                    onFailure(.firstFrameTimeout)
                }
            } else {
                self.teardownEngine()
                onFailure(.firstFrameTimeout)
            }
        }
    }

    private func startElapsedTicker(sessionID: String, onElapsed: @escaping @Sendable (TimeInterval) -> Void) {
        elapsedTask?.cancel()
        elapsedTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(250))
                guard let self, self.isCapturing, self.currentSessionID == sessionID, let startedAt = self.startedAt else { return }
                onElapsed(Date().timeIntervalSince(startedAt))
            }
        }
    }

    private func teardownEngine() {
        watchdogTask?.cancel()
        watchdogTask = nil
        elapsedTask?.cancel()
        elapsedTask = nil
        if isCapturing { engine.inputNode.removeTap(onBus: 0) }
        if engine.isRunning {
            engine.stop()
        }
        engine.reset()
        isCapturing = false
        currentSessionID = nil
        startedAt = nil
    }

    nonisolated private static func computeNormalizedRMS(samples: UnsafePointer<Int16>, count: Int) -> Float {
        guard count > 0 else { return 0 }
        var sum: Double = 0
        for i in 0..<count {
            let v = Double(samples[i]) / Double(Int16.max)
            sum += v * v
        }
        let rms = sqrt(sum / Double(count))
        // Map typical speech RMS (~0.01...0.25) smoothly into 0...1
        return Float(min(1.0, max(0.0, rms * 4.5)))
    }
}
