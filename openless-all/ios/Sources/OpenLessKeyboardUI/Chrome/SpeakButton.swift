import SwiftUI

/// 56×36pt blue voice capsule. Tap toggles recording; hold starts on the hold threshold
/// and releases to finish, swipe up cancels.
public struct SpeakButton: View {
    public enum Mode { case idle, recording, processing }

    public var mode: Mode
    public var onTap: () -> Void
    public var onHoldBegan: () -> Void
    public var onHoldEnded: (Bool) -> Void

    @State private var isPressed = false
    @State private var holdStarted = false
    @State private var startY: CGFloat = 0
    @State private var holdTimer: Timer?

    private let holdThreshold: TimeInterval = 0.3
    private let cancelDistance: CGFloat = 48

    public init(mode: Mode, onTap: @escaping () -> Void, onHoldBegan: @escaping () -> Void, onHoldEnded: @escaping (Bool) -> Void) {
        self.mode = mode
        self.onTap = onTap
        self.onHoldBegan = onHoldBegan
        self.onHoldEnded = onHoldEnded
    }

    public var body: some View {
        ZStack {
            Capsule()
                .fill(fill)
            Image(systemName: icon)
                .font(.system(size: 17, weight: .semibold))
                .foregroundStyle(.white)
        }
        .frame(width: 56, height: 36)
        .scaleEffect(isPressed ? 0.92 : 1)
        .animation(.spring(response: 0.22, dampingFraction: 0.6), value: isPressed)
        .gesture(
            DragGesture(minimumDistance: 0)
                .onChanged { value in
                    guard !isPressed else { return }
                    isPressed = true
                    startY = value.startLocation.y
                    holdStarted = false
                    scheduleHold()
                }
                .onEnded { value in
                    isPressed = false
                    holdTimer?.invalidate()
                    holdTimer = nil
                    guard holdStarted else { onTap(); return }
                    holdStarted = false
                    onHoldEnded(startY - value.location.y > cancelDistance)
                }
        )
        .onDisappear {
            holdTimer?.invalidate()
            holdTimer = nil
        }
        .accessibilityLabel(Text("语音输入", comment: "Voice input"))
        .accessibilityAddTraits(.isButton)
    }

    private func scheduleHold() {
        holdTimer?.invalidate()
        holdTimer = Timer.scheduledTimer(withTimeInterval: holdThreshold, repeats: false) { _ in
            Task { @MainActor in
                guard isPressed, !holdStarted else { return }
                holdStarted = true
                onHoldBegan()
            }
        }
    }

    private var fill: LinearGradient {
        let base = mode == .recording ? KeyboardPalette.recordingRed : KeyboardPalette.voiceBlue
        let top = mode == .recording ? KeyboardPalette.recordingRed : KeyboardPalette.voiceHighlight
        return LinearGradient(colors: [top, base], startPoint: .top, endPoint: .bottom)
    }

    private var icon: String {
        switch mode {
        case .idle: "mic.fill"
        case .recording: "waveform"
        case .processing: "ellipsis"
        }
    }
}
