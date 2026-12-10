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

  private var barLayers: [CALayer] = []
  private var history: [CGFloat] = Array(repeating: 0, count: barCount)
  private var targetLevel: CGFloat = 0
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
    barColor = color
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    for bar in barLayers {
      bar.backgroundColor = color.cgColor
    }
    CATransaction.commit()
  }

  func update(rmsLevel: Float, active: Bool) {
    let normalized = CGFloat(VoiceWaveform.amplitude(rms: active ? rmsLevel : 0))
    targetLevel = normalized
    let stateChanged = (isActive != active)
    isActive = active
    if !active {
      history = Array(repeating: 0, count: Self.barCount)
      layoutBars()
      stopDisplayLink()
      return
    }
    if stateChanged || displayLink == nil {
      startDisplayLinkIfVisible()
    }
    if UIAccessibility.isReduceMotionEnabled {
      pushSample(normalized)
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
    let link = CADisplayLink(target: self, selector: #selector(handleFrame))
    link.preferredFrameRateRange = CAFrameRateRange(minimum: 20, maximum: 30, preferred: 30)
    link.add(to: .main, forMode: .common)
    displayLink = link
  }

  private func stopDisplayLink() {
    displayLink?.invalidate()
    displayLink = nil
  }

  @objc private func handleFrame() {
    guard isActive, !isHidden, window != nil else {
      stopDisplayLink()
      return
    }
    pushSample(targetLevel)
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
      let height = minHeight + (maxHeight - minHeight) * history[idx] * envelope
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
  var barColor: UIColor = KeyboardThemeColors.voicePrimaryUIColor

  func makeUIView(context: Context) -> WaveformBarsView {
    let view = WaveformBarsView()
    view.setTintColor(barColor)
    return view
  }

  func updateUIView(_ uiView: WaveformBarsView, context: Context) {
    uiView.setTintColor(barColor)
    uiView.update(rmsLevel: rmsLevel, active: isActive)
  }
}

// MARK: - Dictus Recording Overlay Bar (SwiftUI, 52pt Toolbar / Full Overlay)

/// Orthogonal Dictus recording overlay:
/// Left `×` (56×36pt glass capsule) · Center 30-bar waveform + monospaced `MM:SS` + status · Right `✓` (56×36pt green capsule).
struct DictusRecordingOverlayView: View {
  let phase: VoicePhase
  let level: Float
  let elapsedSeconds: TimeInterval
  let partialText: String?
  let localizer: InterfaceLocalizer
  let onCancel: () -> Void
  let onConfirm: () -> Void

  var body: some View {
    DictusGlassGroup(spacing: 10) {
      HStack(spacing: 10) {
        DictusRecordingActionCapsule(role: .cancel, action: onCancel)

        VStack(spacing: 2) {
          if phase == .recording {
            HStack(spacing: 8) {
              DictusWaveformView(
                rmsLevel: level,
                isActive: true,
                barColor: KeyboardThemeColors.voicePrimaryUIColor
              )
              .frame(maxWidth: .infinity)
              .frame(height: 22)

              Text(VoiceWaveform.formatTimer(seconds: elapsedSeconds))
                .font(.system(size: 12, weight: .semibold).monospacedDigit())
                .foregroundStyle(.secondary)
            }
          } else {
            HStack(spacing: 6) {
              ProgressView()
                .scaleEffect(0.75)
              Text(statusCaption)
                .font(.system(size: 13, weight: .medium))
                .foregroundStyle(.secondary)
                .lineLimit(1)
            }
          }

          if let partialText, !partialText.isEmpty {
            Text(partialText)
              .font(.system(size: 11, weight: .regular))
              .foregroundStyle(.primary)
              .lineLimit(1)
              .truncationMode(.head)
          }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 4)
        .frame(maxWidth: .infinity)
        .frame(minHeight: DictusCapsuleMetrics.height)
        .dictusGlassCapsule(interactive: false)

        DictusRecordingActionCapsule(role: .confirm, action: onConfirm)
          .opacity(phase == .recording ? 1.0 : 0.45)
          .disabled(phase != .recording)
      }
    }
    .padding(.horizontal, 8)
    .frame(height: KeyPlaneGeometry.toolbarHeight)
    .allowsHitTesting(phase.isBusy)
  }

  private var statusCaption: String {
    switch phase {
    case .preparing:
      return localizer.text("准备中…")
    case .processing, .inserting:
      return localizer.text("处理中…")
    case .recording:
      return localizer.text("录音中")
    case .idle, .failed:
      return ""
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

      statusLabel.bottomAnchor.constraint(equalTo: waveformView.topAnchor, constant: -8),
      statusLabel.leadingAnchor.constraint(equalTo: glassPanelView.contentView.leadingAnchor, constant: 16),
      statusLabel.trailingAnchor.constraint(equalTo: glassPanelView.contentView.trailingAnchor, constant: -16),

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
    isHidden = false
    isUserInteractionEnabled = true
    update(phase: .preparing, level: 0, elapsedSeconds: 0)
    updateInstruction()
  }

  func update(phase: VoicePhase, level: Float, elapsedSeconds: TimeInterval) {
    self.phase = phase
    guard phase.isBusy else {
      dismiss()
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
    statusLabel.text = localizer.text(
      phase == .preparing ? "准备中…" : (recording ? "录音中" : "处理中…")
    )
  }

  func updateDrag(offsetY: CGFloat) -> Bool {
    let previous = gesture.selection
    let isCancelZone = offsetY < -44
    gesture.move(hit: isCancelZone ? .cancel : nil, inRestArea: !isCancelZone)
    if previous != gesture.selection {
      let isCancel = gesture.selection == .cancel
      updateInstruction()
      applyGlassSurface(cancelHighlighted: isCancel)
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
      dismiss()
    }
    return action
  }

  func dismiss() {
    gesture.cancel()
    phase = .idle
    waveformView.update(rmsLevel: 0, active: false)
    applyGlassSurface(cancelHighlighted: false)
    isHidden = true
    isUserInteractionEnabled = false
  }

  private func applyGlassSurface(cancelHighlighted: Bool) {
    let isDark = traitCollection.userInterfaceStyle == .dark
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
