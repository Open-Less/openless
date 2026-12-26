import OpenLessShared
import QuartzCore
import SwiftUI
import UIKit

// MARK: - 30-Bar CADisplayLink Live Waveform View (KEYBOARD.md §2.3)

/// High-efficiency 30-bar real-time audio level visualizer driven by `CADisplayLink`.
/// Automatically pauses and invalidates its display link whenever hidden, inactive,
/// reduced-motion is enabled, or detached from a window (zero idle GPU/CPU wakeups).
final class WaveformBarsView: UIView {
  static let barCount = 30

  @MainActor
  private final class FrameTarget: NSObject {
    weak var view: WaveformBarsView?

    @objc func tick(_ link: CADisplayLink) {
      guard let view else {
        link.invalidate()
        return
      }
      view.handleFrame(link)
    }
  }

  private var barLayers: [CALayer] = []
  private var history: [CGFloat] = Array(repeating: 0, count: barCount)
  private var displayed: [CGFloat] = Array(repeating: 0, count: barCount)
  private var targetLevel: CGFloat = 0
  private var lastSampleShiftTime: CFTimeInterval = 0
  private var breathingPhase: CGFloat = 0
  private var isBreathingOnly = false
  private nonisolated(unsafe) var displayLink: CADisplayLink?
  private var isActive = false
  private var barColor: UIColor = KeyboardThemeColors.voicePrimaryUIColor

  override init(frame: CGRect) {
    super.init(frame: frame)
    isUserInteractionEnabled = false
    isAccessibilityElement = false
    for _ in 0..<Self.barCount {
      let bar = CALayer()
      bar.backgroundColor = barColor.cgColor
      bar.cornerRadius = 1.5
      layer.addSublayer(bar)
      barLayers.append(bar)
    }
  }

  required init?(coder: NSCoder) {
    fatalError("init(coder:) is not supported")
  }

  deinit {
    displayLink?.invalidate()
  }

  func setTintColor(_ color: UIColor) {
    guard !barColor.isEqual(color) else { return }
    barColor = color
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    for bar in barLayers {
      bar.backgroundColor = color.cgColor
    }
    CATransaction.commit()
  }

  func update(rmsLevel: Float, active: Bool, breathingOnly: Bool = false) {
    let normalized = CGFloat(VoiceWaveform.amplitude(rms: (active && !breathingOnly) ? rmsLevel : 0))
    targetLevel = normalized
    isBreathingOnly = breathingOnly
    let stateChanged = (isActive != active)
    isActive = active
    if !active {
      history = Array(repeating: 0, count: Self.barCount)
      displayed = Array(repeating: 0, count: Self.barCount)
      layoutBars()
      stopDisplayLink()
      return
    }
    if stateChanged || displayLink == nil {
      lastSampleShiftTime = CACurrentMediaTime()
      startDisplayLinkIfVisible()
    }
    if UIAccessibility.isReduceMotionEnabled {
      pushSample(breathingOnly ? 0.16 : normalized)
      displayed = history
      layoutBars()
    }
  }

  override var isHidden: Bool {
    didSet {
      if isHidden {
        stopDisplayLink()
      } else {
        startDisplayLinkIfVisible()
      }
    }
  }

  override func didMoveToWindow() {
    super.didMoveToWindow()
    if window == nil {
      stopDisplayLink()
    } else {
      startDisplayLinkIfVisible()
    }
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    layoutBars()
  }

  private func startDisplayLinkIfVisible() {
    guard isActive, !isHidden, window != nil, !UIAccessibility.isReduceMotionEnabled else {
      stopDisplayLink()
      return
    }
    guard displayLink == nil else { return }
    let target = FrameTarget()
    target.view = self
    let link = CADisplayLink(target: target, selector: #selector(FrameTarget.tick(_:)))
    link.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 120, preferred: 60)
    link.add(to: .main, forMode: .common)
    displayLink = link
  }

  private func stopDisplayLink() {
    displayLink?.invalidate()
    displayLink = nil
  }

  private func handleFrame(_ link: CADisplayLink) {
    guard isActive, !isHidden, window != nil, !UIAccessibility.isReduceMotionEnabled else {
      stopDisplayLink()
      return
    }
    let now = link.timestamp
    if isBreathingOnly {
      breathingPhase += 0.08
      let count = Self.barCount
      for idx in 0..<count {
        let wave = 0.10 + 0.12 * (0.5 + 0.5 * sin(breathingPhase + CGFloat(idx) * 0.38))
        displayed[idx] += (wave - displayed[idx]) * 0.25
      }
      layoutBars()
      return
    }

    // Shift sample buffer at ~22Hz (~45ms) while smoothly interpolating every bar at 60-120Hz
    // so the waveform glides fluidly instead of stair-stepping between 15Hz audio packets.
    if now - lastSampleShiftTime >= 0.045 {
      lastSampleShiftTime = now
      pushSample(targetLevel)
    }
    for idx in 0..<Self.barCount {
      displayed[idx] += (history[idx] - displayed[idx]) * 0.30
    }
    layoutBars()
  }

  private func pushSample(_ amplitude: CGFloat) {
    let previous = history.last ?? 0
    // Light exponential smoothing keeps real-time level responsive without jitter
    let smoothed = previous * 0.45 + amplitude * 0.55
    history.removeFirst()
    history.append(smoothed)
  }

  private func layoutBars() {
    guard bounds.width > 0, bounds.height > 0 else { return }
    let count = Self.barCount
    let gap: CGFloat = 2.5
    let totalGaps = gap * CGFloat(count - 1)
    let barWidth = max(2.0, min(3.5, (bounds.width - totalGaps) / CGFloat(count)))
    let totalWidth = barWidth * CGFloat(count) + totalGaps
    let startX = (bounds.width - totalWidth) / 2
    let minHeight: CGFloat = 3.0
    let maxHeight = max(minHeight, bounds.height - 2.0)

    CATransaction.begin()
    CATransaction.setDisableActions(true)
    for idx in 0..<count {
      // Gentle center-weighted envelope matching Dictus aesthetics
      let dist = abs(CGFloat(idx) - CGFloat(count - 1) / 2) / (CGFloat(count) / 2)
      let envelope = 1.0 - dist * 0.35
      let height = minHeight + (maxHeight - minHeight) * displayed[idx] * envelope
      let x = startX + CGFloat(idx) * (barWidth + gap)
      let y = (bounds.height - height) / 2
      barLayers[idx].frame = CGRect(x: x, y: y, width: barWidth, height: height)
      barLayers[idx].cornerRadius = barWidth / 2
    }
    CATransaction.commit()
  }
}

/// SwiftUI bridge for the 30-bar `CADisplayLink` real-time waveform.
struct DictusWaveformView: UIViewRepresentable {
  let rmsLevel: Float
  let isActive: Bool
  var breathingOnly: Bool = false
  var barColor: UIColor = KeyboardThemeColors.voicePrimaryUIColor

  func makeUIView(context: Context) -> WaveformBarsView {
    let view = WaveformBarsView()
    view.setTintColor(barColor)
    return view
  }

  func updateUIView(_ uiView: WaveformBarsView, context: Context) {
    uiView.setTintColor(barColor)
    uiView.update(rmsLevel: rmsLevel, active: isActive, breathingOnly: breathingOnly)
  }
}

// MARK: - Dictus Recording Overlay Bar (SwiftUI, 52pt Toolbar / Full Overlay)

/// Orthogonal Dictus recording overlay:
/// Left `×` (56×36pt glass capsule) · Center 30-bar waveform + monospaced `MM:SS` + status · Right `✓` (56×36pt green capsule).
struct DictusRecordingOverlayView: View {
  let phase: VoicePhase
  var division: CGRect? = nil
  let level: Float
  let elapsedSeconds: TimeInterval
  let partialText: String?
  let localizer: InterfaceLocalizer
  var isHoldCancelArmed: Bool = false
  let onCancel: () -> Void
  let onConfirm: () -> Void

  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var showSlowProcessingNotice = false
  @State private var slowProcessingTask: Task<Void, Never>?
  @State private var detailsVisible = false

  var body: some View {
    DictusGlassGroup(spacing: 10) {
      HStack(spacing: DictusCapsuleMetrics.itemSpacing) {
        DictusRecordingActionCapsule(role: .cancel, action: onCancel)
          .opacity(detailsVisible || reduceMotion ? 1 : 0)
          .offset(x: detailsVisible || reduceMotion ? 0 : 12)

        ZStack {
          if phase == .recording || phase == .preparing {
            HStack(spacing: 8) {
              DictusWaveformView(
                rmsLevel: level,
                isActive: true,
                breathingOnly: phase == .preparing,
                barColor: isHoldCancelArmed
                  ? KeyboardThemeColors.recordingRedUIColor
                  : KeyboardThemeColors.voicePrimaryUIColor
              )
              .frame(maxWidth: .infinity)
              .frame(height: 22)

              ZStack(alignment: .trailing) {
                if isHoldCancelArmed {
                  Text(localizer.text("松手取消"))
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(KeyboardThemeColors.recordingRedColor)
                    .lineLimit(1)
                    .minimumScaleFactor(0.72)
                    .transition(.opacity)
                } else if phase == .recording {
                  Text(VoiceWaveform.formatTimer(seconds: elapsedSeconds))
                    .font(.system(size: 12, weight: .semibold).monospacedDigit())
                    .foregroundStyle(.secondary)
                    .contentTransition(reduceMotion ? .identity : .numericText())
                    .animation(reduceMotion ? nil : .snappy(duration: 0.18), value: Int(elapsedSeconds))
                    .transition(.opacity)
                }
              }
              .fixedSize(horizontal: true, vertical: false)
              .animation(.easeOut(duration: 0.15), value: isHoldCancelArmed)
            }
            .opacity(detailsVisible || reduceMotion ? 1 : 0)
            .transition(.opacity)
          } else {
            HStack(spacing: 6) {
              ProgressView()
                .scaleEffect(0.75)
              Text(showSlowProcessingNotice ? localizer.text("网络较慢，仍在处理…") : "thinking")
                .font(.system(size: 13, weight: .medium))
                .foregroundStyle(.secondary)
                .lineLimit(1)
            }
            .frame(maxWidth: .infinity)
            .transition(.opacity)
          }
        }
        .animation(.easeOut(duration: 0.18), value: phase == .recording || phase == .preparing)
        .padding(.horizontal, 12)
        .frame(maxWidth: .infinity)
        .frame(height: DictusCapsuleMetrics.height)
        .dictusGlassCapsule(
          tint: isHoldCancelArmed ? KeyboardThemeColors.recordingRedColor : nil,
          interactive: false
        )

        .frame(width: division.map {
          DictusCapsuleMetrics.waveformWidth(beforeDivisionAt: $0.minX)
        })

        if let seam = division {
          Color.clear.frame(width: seam.width).allowsHitTesting(false)
          Text(verbatim: partialText ?? "")
            .font(.subheadline)
            .lineLimit(1)
            .truncationMode(.head)
            .frame(maxWidth: .infinity, alignment: .trailing)
        }

        DictusRecordingActionCapsule(
          role: .confirm,
          isHoldCancelArmed: isHoldCancelArmed,
          action: onConfirm
        )
        .opacity(phase == .recording || isHoldCancelArmed ? 1.0 : 0.45)
        .disabled(phase != .recording)
      }
    }
    .padding(.horizontal, DictusCapsuleMetrics.rowInset)
    .frame(height: KeyPlaneGeometry.toolbarHeight)
    .allowsHitTesting(phase.isBusy)
    .onAppear {
      if reduceMotion {
        detailsVisible = true
      } else {
        detailsVisible = false
        withAnimation(.easeOut(duration: 0.18).delay(0.14)) {
          detailsVisible = true
        }
      }
    }
    .onChange(of: phase) { newPhase in
      slowProcessingTask?.cancel()
      showSlowProcessingNotice = false
      if newPhase == .processing || newPhase == .inserting {
        slowProcessingTask = Task { @MainActor in
          try? await Task.sleep(for: .seconds(10))
          guard !Task.isCancelled else { return }
          showSlowProcessingNotice = true
        }
      }
    }
    .onDisappear {
      slowProcessingTask?.cancel()
      slowProcessingTask = nil
      showSlowProcessingNotice = false
      detailsVisible = false
    }
  }

}

// MARK: - UIKit SpaceVoiceOverlay (For Long-Press Spacebar Hold-to-Speak)

/// Lightweight UIKit recording surface shown while holding the spacebar to speak.
/// Strictly disables hit-testing and stops its waveform display link whenever idle/hidden.
final class SpaceVoiceOverlay: UIView {
  var onAction: ((SpaceVoiceGesture.Action) -> Void)?

  private let glassPanelView = UIVisualEffectView()
  private let waveformView = WaveformBarsView()
  private let timerLabel = UILabel()
  private let statusLabel = UILabel()
  private let instructionLabel = UILabel()
  private var gesture = SpaceVoiceGesture()
  private var phase: VoicePhase = .idle
  private var localizer = InterfaceLocalizer(language: .system)
  private var panelAnimator: UIViewPropertyAnimator?
  private var animationGeneration: UInt64 = 0
  private var lastAppliedCancelHighlighted: Bool?
  private var lastAppliedStyle: UIUserInterfaceStyle?

  override init(frame: CGRect) {
    super.init(frame: frame)
    backgroundColor = .clear
    isOpaque = false
    isHidden = true
    isUserInteractionEnabled = false
    accessibilityIdentifier = "spaceVoiceOverlay"

    glassPanelView.isUserInteractionEnabled = false
    glassPanelView.layer.cornerRadius = 24
    glassPanelView.layer.cornerCurve = .continuous
    glassPanelView.clipsToBounds = true
    glassPanelView.translatesAutoresizingMaskIntoConstraints = false
    addSubview(glassPanelView)

    waveformView.translatesAutoresizingMaskIntoConstraints = false
    glassPanelView.contentView.addSubview(waveformView)

    timerLabel.font = .monospacedDigitSystemFont(ofSize: 13, weight: .semibold)
    timerLabel.textColor = .secondaryLabel
    timerLabel.textAlignment = .center
    timerLabel.translatesAutoresizingMaskIntoConstraints = false
    glassPanelView.contentView.addSubview(timerLabel)

    statusLabel.font = .systemFont(ofSize: 15, weight: .semibold)
    statusLabel.textColor = .label
    statusLabel.textAlignment = .center
    statusLabel.translatesAutoresizingMaskIntoConstraints = false
    glassPanelView.contentView.addSubview(statusLabel)

    instructionLabel.font = .systemFont(ofSize: 13, weight: .medium)
    instructionLabel.textColor = .secondaryLabel
    instructionLabel.textAlignment = .center
    instructionLabel.translatesAutoresizingMaskIntoConstraints = false
    glassPanelView.contentView.addSubview(instructionLabel)

    NSLayoutConstraint.activate([
      glassPanelView.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 12),
      glassPanelView.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -12),
      glassPanelView.topAnchor.constraint(equalTo: topAnchor, constant: 6),
      glassPanelView.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -6),

      waveformView.centerXAnchor.constraint(equalTo: glassPanelView.contentView.centerXAnchor),
      waveformView.centerYAnchor.constraint(equalTo: glassPanelView.contentView.centerYAnchor, constant: -10),
      waveformView.widthAnchor.constraint(equalTo: glassPanelView.contentView.widthAnchor, multiplier: 0.66),
      waveformView.heightAnchor.constraint(equalToConstant: 32),

      timerLabel.topAnchor.constraint(equalTo: waveformView.bottomAnchor, constant: 6),
      timerLabel.centerXAnchor.constraint(equalTo: glassPanelView.contentView.centerXAnchor),
      timerLabel.heightAnchor.constraint(equalToConstant: 18),

      statusLabel.bottomAnchor.constraint(equalTo: waveformView.topAnchor, constant: -8),
      statusLabel.leadingAnchor.constraint(equalTo: glassPanelView.contentView.leadingAnchor, constant: 16),
      statusLabel.trailingAnchor.constraint(equalTo: glassPanelView.contentView.trailingAnchor, constant: -16),
      statusLabel.heightAnchor.constraint(equalToConstant: 20),

      instructionLabel.topAnchor.constraint(equalTo: timerLabel.bottomAnchor, constant: 6),
      instructionLabel.leadingAnchor.constraint(equalTo: glassPanelView.contentView.leadingAnchor, constant: 16),
      instructionLabel.trailingAnchor.constraint(equalTo: glassPanelView.contentView.trailingAnchor, constant: -16),
    ])

    applyGlassSurface(cancelHighlighted: false)

    if #available(iOS 17.0, *) {
      registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (self: Self, _) in
        self.applyGlassSurface(cancelHighlighted: self.gesture.selection == .cancel)
      }
    }
  }

  required init?(coder: NSCoder) {
    fatalError("init(coder:) is not supported")
  }

  override func traitCollectionDidChange(_ previousTraitCollection: UITraitCollection?) {
    super.traitCollectionDidChange(previousTraitCollection)
    guard #unavailable(iOS 17.0) else { return }
    if traitCollection.userInterfaceStyle != previousTraitCollection?.userInterfaceStyle {
      applyGlassSurface(cancelHighlighted: gesture.selection == .cancel)
    }
  }

  func begin(language: AppLanguage) {
    localizer = InterfaceLocalizer(language: language)
    gesture.begin()
    animationGeneration &+= 1
    panelAnimator?.stopAnimation(true)
    panelAnimator = nil
    let wasHidden = isHidden
    isHidden = false
    isUserInteractionEnabled = true
    applyGlassSurface(cancelHighlighted: false)
    update(phase: .preparing, level: 0, elapsedSeconds: 0)
    updateInstruction()
    if wasHidden {
      let reduce = UIAccessibility.isReduceMotionEnabled
      glassPanelView.alpha = 0
      glassPanelView.transform = reduce ? .identity : CGAffineTransform(translationX: 0, y: 10).scaledBy(x: 0.95, y: 0.95)
      let timing = UICubicTimingParameters(controlPoint1: CGPoint(x: 0.32, y: 0.72), controlPoint2: CGPoint(x: 0.0, y: 1.0))
      let animator = UIViewPropertyAnimator(duration: reduce ? 0.14 : 0.24, timingParameters: timing)
      animator.addAnimations {
        self.glassPanelView.alpha = 1
        self.glassPanelView.transform = .identity
      }
      panelAnimator = animator
      animator.startAnimation()
    } else {
      glassPanelView.alpha = 1
      glassPanelView.transform = .identity
    }
  }

  func update(phase: VoicePhase, level: Float, elapsedSeconds: TimeInterval) {
    self.phase = phase
    guard phase.isBusy else {
      dismiss(animated: true, handoffToToolbar: false)
      return
    }
    isHidden = false
    isUserInteractionEnabled = true
    let recording = phase == .recording
    waveformView.update(rmsLevel: level, active: recording)
    waveformView.setTintColor(
      gesture.selection == .cancel ? KeyboardThemeColors.recordingRedUIColor : KeyboardThemeColors.voicePrimaryUIColor
    )
    timerLabel.text = recording ? VoiceWaveform.formatTimer(seconds: elapsedSeconds) : ""
    statusLabel.text = phase == .preparing ? "" : (recording ? localizer.text("录音中") : "thinking")
  }

  func updateDrag(offsetY: CGFloat) -> Bool {
    let previous = gesture.selection
    let isCancelZone = offsetY < -44
    gesture.move(hit: isCancelZone ? .cancel : nil, inRestArea: !isCancelZone)
    if previous != gesture.selection {
      let isCancel = gesture.selection == .cancel
      let reduce = UIAccessibility.isReduceMotionEnabled
      if reduce {
        updateInstruction()
        applyGlassSurface(cancelHighlighted: isCancel)
      } else {
        UIView.transition(
          with: instructionLabel,
          duration: 0.16,
          options: [.transitionCrossDissolve, .allowUserInteraction]
        ) {
          self.updateInstruction()
        }
        UIView.animate(withDuration: 0.18, delay: 0, options: [.curveEaseOut, .allowUserInteraction]) {
          self.applyGlassSurface(cancelHighlighted: isCancel)
        }
      }
      waveformView.setTintColor(
        isCancel ? KeyboardThemeColors.recordingRedUIColor : KeyboardThemeColors.voicePrimaryUIColor
      )
      return true
    }
    return false
  }

  func finishDrag(offsetY: CGFloat) -> SpaceVoiceGesture.Action? {
    let isCancelZone = offsetY < -44
    let action = gesture.release(hit: isCancelZone ? .cancel : nil, inRestArea: !isCancelZone)
    if action == .cancel {
      dismiss(animated: true, handoffToToolbar: false)
    }
    return action
  }

  func dismiss(animated: Bool = false, handoffToToolbar: Bool = false) {
    gesture.cancel()
    phase = .idle
    waveformView.update(rmsLevel: 0, active: false)
    isUserInteractionEnabled = false
    animationGeneration &+= 1
    let generation = animationGeneration
    panelAnimator?.stopAnimation(true)
    panelAnimator = nil

    guard animated, !isHidden else {
      isHidden = true
      glassPanelView.alpha = 1
      glassPanelView.transform = .identity
      return
    }

    let reduce = UIAccessibility.isReduceMotionEnabled
    let timing = UICubicTimingParameters(controlPoint1: CGPoint(x: 0.32, y: 0.72), controlPoint2: CGPoint(x: 0.0, y: 1.0))
    let animator = UIViewPropertyAnimator(
      duration: reduce ? 0.12 : (handoffToToolbar ? 0.26 : 0.18),
      timingParameters: timing
    )
    animator.addAnimations {
      self.glassPanelView.alpha = 0
      if !reduce {
        if handoffToToolbar {
          // Shrink upward toward the top toolbar processing capsule so the eye tracks the handoff continuously.
          self.glassPanelView.transform = CGAffineTransform(
            translationX: 0,
            y: -max(24, self.bounds.height * 0.34)
          ).scaledBy(x: 0.78, y: 0.52)
        } else {
          self.glassPanelView.transform = CGAffineTransform(translationX: 0, y: 10).scaledBy(x: 0.94, y: 0.94)
        }
      }
    }
    animator.addCompletion { [weak self] _ in
      guard let self, self.animationGeneration == generation else { return }
      self.isHidden = true
      self.glassPanelView.alpha = 1
      self.glassPanelView.transform = .identity
    }
    panelAnimator = animator
    animator.startAnimation()
  }

  private func applyGlassSurface(cancelHighlighted: Bool) {
    let currentStyle = traitCollection.userInterfaceStyle
    if lastAppliedCancelHighlighted == cancelHighlighted && lastAppliedStyle == currentStyle {
      return
    }
    lastAppliedCancelHighlighted = cancelHighlighted
    lastAppliedStyle = currentStyle
    let isDark = currentStyle == .dark
    if #available(iOS 26.0, *) {
      let glass = UIGlassEffect(style: .regular)
      glass.isInteractive = false
      glass.tintColor = cancelHighlighted
        ? KeyboardThemeColors.recordingRedUIColor.withAlphaComponent(0.28)
        : nil
      glassPanelView.effect = glass
      glassPanelView.layer.borderWidth = 0
      glassPanelView.contentView.backgroundColor = .clear
    } else {
      glassPanelView.effect = UIBlurEffect(style: .systemUltraThinMaterial)
      glassPanelView.contentView.backgroundColor = cancelHighlighted
        ? KeyboardThemeColors.recordingRedUIColor.withAlphaComponent(isDark ? 0.22 : 0.14)
        : (isDark ? UIColor(white: 0.14, alpha: 0.45) : UIColor.white.withAlphaComponent(0.42))
      glassPanelView.layer.borderWidth = 0.75
      glassPanelView.layer.borderColor = (
        cancelHighlighted
          ? KeyboardThemeColors.recordingRedUIColor.withAlphaComponent(0.55)
          : (isDark ? UIColor.white.withAlphaComponent(0.18) : UIColor.white.withAlphaComponent(0.78))
      ).cgColor
    }
  }

  private func updateInstruction() {
    switch gesture.selection {
    case .cancel:
      instructionLabel.text = localizer.text("松手撤回本次输入")
      instructionLabel.textColor = KeyboardThemeColors.recordingRedUIColor
    case .translate:
      instructionLabel.text = localizer.text("松手翻译")
      instructionLabel.textColor = .secondaryLabel
    case .send:
      instructionLabel.text = localizer.text("松手发送")
      instructionLabel.textColor = .secondaryLabel
    case .input:
      instructionLabel.text = localizer.text("松手输入")
      instructionLabel.textColor = .secondaryLabel
    }
  }
}
