import OpenLessShared
import SwiftUI
import UIKit

// MARK: - Dictus 56×36pt Capsule Metrics

enum DictusCapsuleMetrics {
  static let width: CGFloat = 56
  static let height: CGFloat = 36
  static let cornerRadius: CGFloat = 18
}

// MARK: - SwiftUI Dictus Voice & Action Capsules (Toolbar + Settings 1:1 Preview)

/// Dictus 56×36pt voice microphone capsule used in the 52pt keyboard toolbar and Settings preview.
/// - Idle: Dictus blue gradient (`#6BA3FF -> #2563EB`)
/// - Recording: Recording red (`#EF4444`)
/// - Processing/Preparing: Indigo-blue active spinner state
struct DictusVoiceCapsuleButton: View {
  let phase: VoicePhase
  let isEnabled: Bool
  let onTap: () -> Void
  var onTouchDownStart: (() -> Void)?
  var onTouchUpKeepRecording: (() -> Void)?
  var onHoldBegan: (() -> Void)?
  var onHoldEnded: ((_ cancelled: Bool) -> Void)?
  var onCancelDragChanged: ((Bool) -> Void)?

  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var isPressed = false
  @State private var isHolding = false
  @State private var isCancelledDrag = false
  @State private var startedOnTouchDown = false
  @State private var touchDownUptime: TimeInterval = 0
  @State private var showDelayedPreparingSpinner = false
  @State private var preparingDelayTask: Task<Void, Never>?

  var body: some View {
    capsuleBody
      .frame(width: DictusCapsuleMetrics.width, height: DictusCapsuleMetrics.height)
      .scaleEffect(isPressed && !reduceMotion ? 0.93 : 1.0)
      .opacity(isEnabled || phase.isBusy ? 1.0 : 0.45)
      .animation(reduceMotion ? nil : .spring(response: 0.22, dampingFraction: 0.72), value: isPressed)
      .animation(.easeInOut(duration: 0.16), value: phase)
      .onChange(of: phase) { newPhase in
        preparingDelayTask?.cancel()
        if newPhase == .preparing {
          showDelayedPreparingSpinner = false
          preparingDelayTask = Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(300))
            guard !Task.isCancelled else { return }
            showDelayedPreparingSpinner = true
          }
        } else {
          showDelayedPreparingSpinner = false
        }
      }
      .onDisappear {
        preparingDelayTask?.cancel()
        preparingDelayTask = nil
        showDelayedPreparingSpinner = false
      }
      .frame(minWidth: 64, minHeight: 48)
      .contentShape(Rectangle())
      .gesture(
        DragGesture(minimumDistance: 0)
          .onChanged { value in
            if !isPressed {
              isPressed = true
              touchDownUptime = ProcessInfo.processInfo.systemUptime
              // Zero-latency touch-down trigger: begin mic/liveness startup immediately on
              // finger-down (shaving 100–280ms off every press!) while still distinguishing
              // tap-to-toggle (<280ms) from hold-to-talk (>=280ms) on finger-up.
              if isEnabled, !phase.isBusy, let onTouchDownStart {
                startedOnTouchDown = true
                onTouchDownStart()
              } else {
                startedOnTouchDown = false
              }
            }
            if isHolding || startedOnTouchDown {
              let nextCancelled = value.translation.height < -44
              if nextCancelled != isCancelledDrag {
                isCancelledDrag = nextCancelled
                onCancelDragChanged?(nextCancelled)
              }
            }
          }
          .onEnded { value in
            let wasHolding = isHolding
            let didStartOnDown = startedOnTouchDown
            let heldDuration = ProcessInfo.processInfo.systemUptime - touchDownUptime
            let cancelled = isCancelledDrag || value.translation.height < -44
            let movedOffButton = abs(value.translation.width) >= 24 || abs(value.translation.height) >= 24
            if isCancelledDrag {
              onCancelDragChanged?(false)
            }
            isPressed = false
            isHolding = false
            isCancelledDrag = false
            startedOnTouchDown = false

            if didStartOnDown {
              if wasHolding || heldDuration >= VoiceGesture.holdDelay {
                onHoldEnded?(cancelled)
              } else if cancelled || movedOffButton {
                onHoldEnded?(true)
              } else {
                // Quick tap (<280ms): recording already started on touch-down; transition to tap-toggle UI!
                onTouchUpKeepRecording?()
              }
              return
            }

            if wasHolding {
              guard isEnabled || phase.isBusy else { return }
              onHoldEnded?(cancelled)
            } else if !movedOffButton {
              onTap()
            }
          }
      )
      .simultaneousGesture(
        LongPressGesture(minimumDuration: VoiceGesture.holdDelay)
          .onEnded { _ in
            if startedOnTouchDown {
              isHolding = true
              return
            }
            guard isEnabled, !phase.isBusy, onHoldBegan != nil else { return }
            isHolding = true
            onHoldBegan?()
          }
      )
      .accessibilityElement(children: .ignore)
      .accessibilityAddTraits(.isButton)
      .accessibilityIdentifier("dictus.voiceCapsule")
  }

  private var glassTintColor: Color {
    switch phase {
    case .recording:
      return isCancelledDrag ? Color.secondary : KeyboardThemeColors.recordingRedColor
    case .preparing, .processing, .inserting:
      return Color(hexRGB: 0x4F46E5)
    case .idle, .failed:
      return KeyboardThemeColors.voicePrimaryColor
    }
  }

  @ViewBuilder
  private var capsuleBody: some View {
    if #available(iOS 26.0, *) {
      capsuleSymbol
        .frame(width: DictusCapsuleMetrics.width, height: DictusCapsuleMetrics.height)
        .dictusGlassProminentCapsule(tint: glassTintColor, interactive: true)
    } else {
      ZStack {
        capsuleSurface
        capsuleSymbol
      }
      .overlay {
        Capsule().strokeBorder(
          LinearGradient(
            colors: [Color.white.opacity(0.45), Color.white.opacity(0.08)],
            startPoint: .top,
            endPoint: .bottom
          ),
          lineWidth: 0.65
        )
      }
    }
  }

  @ViewBuilder
  private var capsuleSurface: some View {
    switch phase {
    case .recording:
      Capsule()
        .fill(isCancelledDrag ? Color.secondary.opacity(0.6) : KeyboardThemeColors.recordingRedColor)
    case .preparing, .processing, .inserting:
      Capsule()
        .fill(Color(hexRGB: 0x4F46E5).opacity(0.92))
    case .idle, .failed:
      Capsule()
        .fill(KeyboardThemeColors.voiceCapsuleGradient)
    }
  }

  @ViewBuilder
  private var capsuleSymbol: some View {
    switch phase {
    case .recording:
      Image(systemName: isCancelledDrag ? "xmark" : "stop.fill")
        .font(.system(size: 14, weight: .bold))
        .foregroundStyle(.white)
    case .preparing:
      if showDelayedPreparingSpinner {
        ProgressView()
          .tint(.white)
          .scaleEffect(0.75)
      } else {
        Image(systemName: "mic.fill")
          .font(.system(size: 16, weight: .semibold))
          .foregroundStyle(.white)
      }
    case .processing, .inserting:
      ProgressView()
        .tint(.white)
        .scaleEffect(0.75)
    case .idle, .failed:
      Image(systemName: "mic.fill")
        .font(.system(size: 16, weight: .semibold))
        .foregroundStyle(.white)
    }
  }
}

/// Dictus 56×36pt glass capsule action button used on the recording overlay (`×` cancel / `✓` confirm).
struct DictusRecordingActionCapsule: View {
  enum Role {
    case cancel
    case confirm
  }

  let role: Role
  var isHoldCancelArmed: Bool = false
  let action: () -> Void
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var symbolName: String {
    if role == .confirm && isHoldCancelArmed {
      return "xmark"
    }
    return role == .cancel ? "xmark" : "checkmark"
  }

  private var symbolColor: Color {
    if role == .confirm && isHoldCancelArmed {
      return .white
    }
    switch role {
    case .cancel:
      return Color.primary
    case .confirm:
      return colorScheme == .dark
        ? KeyboardThemeColors.confirmGreenColor
        : Color(hexRGB: 0x16A34A)
    }
  }

  var body: some View {
    Button(action: action) {
      Group {
        if role == .confirm && isHoldCancelArmed {
          Image(systemName: symbolName)
            .symbolRenderingMode(.monochrome)
            .font(.system(size: 16, weight: .bold))
            .foregroundStyle(symbolColor)
            .frame(width: DictusCapsuleMetrics.width, height: DictusCapsuleMetrics.height)
            .dictusGlassProminentCapsule(tint: KeyboardThemeColors.recordingRedColor, interactive: true)
        } else {
          Image(systemName: symbolName)
            .symbolRenderingMode(.monochrome)
            .font(.system(size: 16, weight: .bold))
            .foregroundStyle(symbolColor)
            .frame(width: DictusCapsuleMetrics.width, height: DictusCapsuleMetrics.height)
            .dictusGlassCapsule(tint: nil, interactive: true)
        }
      }
      .animation(reduceMotion ? nil : .easeOut(duration: 0.16), value: isHoldCancelArmed)
      .frame(minWidth: 64, minHeight: 48)
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .accessibilityIdentifier(role == .cancel ? "dictus.recording.cancel" : "dictus.recording.confirm")
  }
}

// MARK: - UIKit SpeakButton (Shared Control for UIKit Surfaces & Main App Voice Pad)

/// Extension-safe UIKit voice button supporting tap-to-toggle and hold-to-speak with slide-out cancel.
final class SpeakButton: UIControl {
  var onAction: ((VoiceGesture.Action) -> Void)?
  var onUnavailable: (() -> Void)?
  var interfaceLanguage: AppLanguage = .system

  private let capsuleView = UIView()
  private let glassBackgroundView = UIVisualEffectView()
  private let iconView = UIImageView(image: UIImage(systemName: "mic.fill"))
  private let spinner = UIActivityIndicatorView(style: .medium)
  private var phase: VoicePhase = .idle
  private var available = true
  private var pressInside = true
  private var gesture = VoiceGesture()
  private var holdTimer: Timer?
  private var preparingSpinnerWorkItem: DispatchWorkItem?

  override init(frame: CGRect) {
    super.init(frame: frame)
    isAccessibilityElement = true
    accessibilityTraits = .button
    accessibilityIdentifier = "speakButton"

    capsuleView.isUserInteractionEnabled = false
    capsuleView.layer.cornerRadius = DictusCapsuleMetrics.cornerRadius
    capsuleView.layer.cornerCurve = .continuous
    capsuleView.clipsToBounds = true
    capsuleView.translatesAutoresizingMaskIntoConstraints = false
    addSubview(capsuleView)

    glassBackgroundView.isUserInteractionEnabled = false
    glassBackgroundView.translatesAutoresizingMaskIntoConstraints = false
    capsuleView.addSubview(glassBackgroundView)

    iconView.contentMode = .scaleAspectFit
    iconView.tintColor = .white
    iconView.translatesAutoresizingMaskIntoConstraints = false
    capsuleView.addSubview(iconView)

    spinner.color = .white
    spinner.hidesWhenStopped = true
    spinner.translatesAutoresizingMaskIntoConstraints = false
    capsuleView.addSubview(spinner)

    NSLayoutConstraint.activate([
      capsuleView.centerXAnchor.constraint(equalTo: centerXAnchor),
      capsuleView.centerYAnchor.constraint(equalTo: centerYAnchor),
      capsuleView.widthAnchor.constraint(equalToConstant: DictusCapsuleMetrics.width),
      capsuleView.heightAnchor.constraint(equalToConstant: DictusCapsuleMetrics.height),
      glassBackgroundView.leadingAnchor.constraint(equalTo: capsuleView.leadingAnchor),
      glassBackgroundView.trailingAnchor.constraint(equalTo: capsuleView.trailingAnchor),
      glassBackgroundView.topAnchor.constraint(equalTo: capsuleView.topAnchor),
      glassBackgroundView.bottomAnchor.constraint(equalTo: capsuleView.bottomAnchor),
      iconView.centerXAnchor.constraint(equalTo: capsuleView.centerXAnchor),
      iconView.centerYAnchor.constraint(equalTo: capsuleView.centerYAnchor),
      iconView.widthAnchor.constraint(equalToConstant: 18),
      iconView.heightAnchor.constraint(equalToConstant: 20),
      spinner.centerXAnchor.constraint(equalTo: capsuleView.centerXAnchor),
      spinner.centerYAnchor.constraint(equalTo: capsuleView.centerYAnchor),
    ])

    configure(phase: .idle, available: true)
  }

  required init?(coder: NSCoder) {
    fatalError("init(coder:) is not supported")
  }

  override var intrinsicContentSize: CGSize {
    CGSize(width: DictusCapsuleMetrics.width, height: DictusCapsuleMetrics.height)
  }

  func configure(phase: VoicePhase, available: Bool) {
    self.phase = phase
    self.available = available

    preparingSpinnerWorkItem?.cancel()
    preparingSpinnerWorkItem = nil
    let localizer = InterfaceLocalizer(language: interfaceLanguage)
    let tint: UIColor
    switch phase {
    case .recording:
      tint = KeyboardThemeColors.recordingRedUIColor
      iconView.image = UIImage(systemName: "stop.fill")
      iconView.isHidden = false
      spinner.stopAnimating()
      accessibilityLabel = localizer.text("结束录音")
    case .preparing:
      tint = UIColor(hexRGB: 0x4F46E5)
      // Delay preparing spinner by 300ms so hot mic starts (20–180ms) never flash a spinner.
      iconView.image = UIImage(systemName: "mic.fill")
      iconView.isHidden = false
      spinner.stopAnimating()
      let item = DispatchWorkItem { [weak self] in
        guard let self, self.phase == .preparing else { return }
        self.iconView.isHidden = true
        self.spinner.startAnimating()
      }
      preparingSpinnerWorkItem = item
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.3, execute: item)
      accessibilityLabel = localizer.text("准备中…")
    case .processing, .inserting:
      tint = UIColor(hexRGB: 0x4F46E5)
      iconView.isHidden = true
      spinner.startAnimating()
      accessibilityLabel = localizer.text("处理中…")
    case .idle, .failed:
      tint = KeyboardThemeColors.voicePrimaryUIColor
      iconView.image = UIImage(systemName: "mic.fill")
      iconView.isHidden = false
      spinner.stopAnimating()
      accessibilityLabel = localizer.text("开始说话")
    }

    capsuleView.backgroundColor = .clear
    if #available(iOS 26.0, *) {
      let glass = UIGlassEffect(style: .regular)
      glass.isInteractive = true
      glass.tintColor = tint
      glassBackgroundView.effect = glass
      glassBackgroundView.contentView.backgroundColor = tint.withAlphaComponent(0.28)
      capsuleView.layer.borderWidth = 0
    } else {
      glassBackgroundView.effect = UIBlurEffect(style: .systemUltraThinMaterial)
      glassBackgroundView.contentView.backgroundColor = tint.withAlphaComponent(0.84)
      capsuleView.layer.borderWidth = 0.7
      capsuleView.layer.borderColor = UIColor.white.withAlphaComponent(0.38).cgColor
    }

    capsuleView.alpha = (available || phase.isBusy || onUnavailable != nil) ? 1.0 : 0.45
    accessibilityTraits = (available || phase == .recording || phase == .preparing || onUnavailable != nil)
      ? .button : [.button, .notEnabled]
  }

  override func beginTracking(_ touch: UITouch, with event: UIEvent?) -> Bool {
    guard available || phase == .recording || phase == .preparing || onUnavailable != nil else {
      return false
    }
    pressInside = true
    gesture.down(at: ProcessInfo.processInfo.systemUptime, phase: phase)
    animateScale(0.93)

    holdTimer?.invalidate()
    holdTimer = Timer.scheduledTimer(withTimeInterval: VoiceGesture.holdDelay, repeats: false) { [weak self] _ in
      MainActor.assumeIsolated {
        guard let self, self.available, self.pressInside else { return }
        if let action = self.gesture.tick(at: ProcessInfo.processInfo.systemUptime) {
          self.onAction?(action)
        }
      }
    }
    if let holdTimer {
      RunLoop.main.add(holdTimer, forMode: .common)
    }
    return true
  }

  override func continueTracking(_ touch: UITouch, with event: UIEvent?) -> Bool {
    let point = touch.location(in: self)
    pressInside = bounds.insetBy(dx: -16, dy: -20).contains(point)
    capsuleView.alpha = pressInside ? 0.85 : 0.45
    return true
  }

  override func endTracking(_ touch: UITouch?, with event: UIEvent?) {
    holdTimer?.invalidate()
    holdTimer = nil
    animateScale(1.0)
    capsuleView.alpha = (available || phase.isBusy || onUnavailable != nil) ? 1.0 : 0.45

    let inside = touch.map { bounds.insetBy(dx: -16, dy: -20).contains($0.location(in: self)) } ?? false
    if !available && !phase.isBusy {
      _ = gesture.cancel()
      if inside { onUnavailable?() }
      return
    }
    if let action = gesture.up(phase: phase, inside: inside) {
      onAction?(action)
    }
  }

  override func cancelTracking(with event: UIEvent?) {
    holdTimer?.invalidate()
    holdTimer = nil
    animateScale(1.0)
    capsuleView.alpha = (available || phase.isBusy || onUnavailable != nil) ? 1.0 : 0.45
    if let action = gesture.cancel() {
      onAction?(action)
    }
  }

  override func didMoveToWindow() {
    super.didMoveToWindow()
    if window == nil {
      holdTimer?.invalidate()
      holdTimer = nil
      preparingSpinnerWorkItem?.cancel()
      preparingSpinnerWorkItem = nil
      _ = gesture.cancel()
      spinner.stopAnimating()
    }
  }

  private func animateScale(_ scale: CGFloat) {
    guard !UIAccessibility.isReduceMotionEnabled else {
      capsuleView.transform = .identity
      return
    }
    UIView.animate(
      withDuration: 0.16,
      delay: 0,
      usingSpringWithDamping: 0.72,
      initialSpringVelocity: 0.4,
      options: [.allowUserInteraction, .beginFromCurrentState]
    ) {
      self.capsuleView.transform = scale == 1.0 ? .identity : CGAffineTransform(scaleX: scale, y: scale)
    }
  }
}
