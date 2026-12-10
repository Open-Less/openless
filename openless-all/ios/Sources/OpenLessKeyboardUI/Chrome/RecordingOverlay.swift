import SwiftUI
import UIKit

/// 30-bar level meter driven by CADisplayLink.
@MainActor final class WaveformModel: ObservableObject {
    @Published private(set) var bars: [CGFloat] = Array(repeating: 0.12, count: 30)
    var level: Float = 0

    private var link: CADisplayLink?
    private var phase: CGFloat = 0

    func start() {
        guard link == nil else { return }
        let proxy = DisplayLinkProxy { [weak self] in self?.tick() }
        let displayLink = CADisplayLink(target: proxy, selector: #selector(DisplayLinkProxy.fire))
        displayLink.preferredFrameRateRange = CAFrameRateRange(minimum: 30, maximum: 60, preferred: 60)
        displayLink.add(to: .main, forMode: .common)
        link = displayLink
    }

    func stop() {
        link?.invalidate()
        link = nil
    }

    private func tick() {
        phase += 0.35
        let target = CGFloat(min(1, max(0, level)))
        for index in bars.indices {
            let wave = (sin(phase + CGFloat(index) * 0.55) + 1) / 2
            let desired = max(0.12, min(1, target * (0.45 + wave * 0.75)))
            bars[index] += (desired - bars[index]) * 0.35
        }
    }
}

private final class DisplayLinkProxy {
    private let handler: () -> Void
    init(_ handler: @escaping () -> Void) { self.handler = handler }
    @objc func fire() { handler() }
}

/// Recording overlay: cancel ×, 30-bar waveform with MM:SS timer, confirm ✓.
public struct RecordingOverlay: View {
    public var startedAt: Date
    public var statusText: String
    private let level: () -> Float
    public var onCancel: () -> Void
    public var onConfirm: () -> Void

    @StateObject private var waveform = WaveformModel()
    @State private var elapsed: TimeInterval = 0
    private let ticker = Timer.publish(every: 0.5, on: .main, in: .common).autoconnect()

    public init(startedAt: Date, level: @escaping () -> Float = { 0 }, statusText: String, onCancel: @escaping () -> Void, onConfirm: @escaping () -> Void) {
        self.startedAt = startedAt
        self.level = level
        self.statusText = statusText
        self.onCancel = onCancel
        self.onConfirm = onConfirm
    }

    public var body: some View {
        HStack(spacing: 12) {
            capsuleButton(systemName: "xmark", tint: KeyboardPalette.keyText, action: onCancel)
                .accessibilityLabel(Text("取消", comment: "Cancel recording"))

            VStack(spacing: 4) {
                WaveformBars(bars: waveform.bars)
                    .frame(height: 26)
                HStack(spacing: 6) {
                    Text(timeString)
                        .font(.system(size: 13, weight: .medium).monospacedDigit())
                    Text(statusText)
                        .font(.system(size: 13))
                        .foregroundStyle(.secondary)
                }
            }
            .frame(maxWidth: .infinity)

            capsuleButton(systemName: "checkmark", tint: KeyboardPalette.confirmGreen, action: onConfirm)
                .accessibilityLabel(Text("完成", comment: "Finish recording"))
        }
        .padding(.horizontal, 8)
        .frame(height: 52)
        .onAppear { waveform.start() }
        .onDisappear { waveform.stop() }
        .onReceive(ticker) { _ in
            elapsed = Date().timeIntervalSince(startedAt)
            waveform.level = level()
        }
    }

    private var timeString: String {
        let total = Int(max(0, elapsed))
        return String(format: "%02d:%02d", total / 60, total % 60)
    }

    private func capsuleButton(systemName: String, tint: Color, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: systemName)
                .font(.system(size: 16, weight: .semibold))
                .foregroundStyle(tint)
                .frame(width: 56, height: 36)
                .glassEffect(.regular, in: Capsule())
        }
        .buttonStyle(.plain)
    }
}

private struct WaveformBars: View {
    let bars: [CGFloat]

    var body: some View {
        GeometryReader { proxy in
            let gap: CGFloat = 2
            let width = (proxy.size.width - gap * CGFloat(bars.count - 1)) / CGFloat(bars.count)
            HStack(alignment: .center, spacing: gap) {
                ForEach(Array(bars.enumerated()), id: \.offset) { _, value in
                    Capsule()
                        .fill(KeyboardPalette.voiceBlue)
                        .frame(width: max(1, width), height: max(3, proxy.size.height * value))
                }
            }
            .frame(maxHeight: .infinity, alignment: .center)
        }
    }
}
