// Ported directly from getdictus/dictus-ios (MIT License):
// DictusColors.swift, GlassModifier.swift, AnimatedMicButton.swift,
// KeyboardWaveformView.swift, RecordingOverlay.swift, ToolbarView.swift.
import OpenLessShared
import QuartzCore
import SwiftUI
import UIKit

// MARK: - Dictus Brand Colors & Glass Modifiers

extension Color {
  static let dictusAccent = Color(hex: 0x3D7EFF)
  static let dictusAccentHighlight = Color(hex: 0x6BA3FF)
  static let dictusRecording = Color(hex: 0xEF4444)
  static let dictusSuccess = Color(hex: 0x22C55E)
  static let dictusGradientStart = Color(hex: 0x6BA3FF)
  static let dictusGradientEnd = Color(hex: 0x2563EB)

  static var dictusPillIconSecondary: Color {
    Color(light: Color(white: 0.15).opacity(0.6), dark: Color.white.opacity(0.65))
  }

  init(hex: UInt, opacity: Double = 1.0) {
    self.init(
      red: Double((hex >> 16) & 0xFF) / 255.0,
      green: Double((hex >> 8) & 0xFF) / 255.0,
      blue: Double(hex & 0xFF) / 255.0,
      opacity: opacity
    )
  }

  init(light: Color, dark: Color) {
    self.init(uiColor: UIColor { traits in
      traits.userInterfaceStyle == .dark ? UIColor(dark) : UIColor(light)
    })
  }
}

struct DictusGlassModifier<S: Shape>: ViewModifier {
  let shape: S
  func body(content: Content) -> some View {
    if #available(iOS 26.0, *) {
      content.glassEffect(.regular, in: shape)
    } else {
      content.background(shape.fill(.regularMaterial))
    }
  }
}

struct DictusGlassPressStyle: ButtonStyle {
  var pressedScale: CGFloat = 0.92
  var pressedOpacity: Double = 0.85

  func makeBody(configuration: Configuration) -> some View {
    configuration.label
      .scaleEffect(configuration.isPressed ? pressedScale : 1.0)
      .opacity(configuration.isPressed ? pressedOpacity : 1.0)
      .animation(.spring(response: 0.3, dampingFraction: 0.6), value: configuration.isPressed)
  }
}

extension View {
  func dictusGlass<S: Shape>(in shape: S = RoundedRectangle(cornerRadius: 16)) -> some View {
    modifier(DictusGlassModifier(shape: shape))
  }
}

// MARK: - Dictus Dictation Status & Halo / Mic Pill

enum DictusDictationStatus: Equatable {
  case idle
  case requested
  case recording
  case transcribing
  case processing
}

struct DictusHalo: View {
  let color: Color
  let opacity: Double
  let lineWidth: CGFloat

  var body: some View {
    Capsule()
      .fill(Color.clear)
      .frame(width: 66, height: 46)
      .dictusGlass(in: Capsule())
      .overlay(
        Capsule()
          .stroke(color.opacity(opacity), lineWidth: lineWidth)
          .frame(width: 66, height: 46)
      )
  }
}

/// Dictus 56x36 blue mic pill with halo ring, supporting BOTH tap (toggle recording)
/// AND press-and-hold (hold-to-talk; drag up/left to cancel).
struct DictusMicPill: View {
  let status: DictusDictationStatus
  let enabled: Bool
  let accessibilityLabel: String
  let onTap: () -> Void
  let onHoldStart: () -> Void
  let onHoldEnd: (Bool) -> Void

  @State private var isPressed = false
  @State private var holdTriggered = false
  @State private var holdTask: Task<Void, Never>?

  private var fillColor: Color {
    if !enabled { return Color.secondary.opacity(0.35) }
    switch status {
    case .recording: return .dictusRecording
    case .transcribing, .processing: return .dictusAccentHighlight.opacity(0.55)
    case .idle, .requested: return .dictusAccent
    }
  }

  private var haloColor: Color {
    status == .recording ? .dictusRecording : .dictusAccent
  }

  var body: some View {
    ZStack {
      DictusHalo(color: enabled ? haloColor : .secondary, opacity: enabled ? 0.45 : 0.2, lineWidth: 2)
      Capsule()
        .fill(fillColor)
        .frame(width: 56, height: 36)
      if status == .requested || status == .transcribing || status == .processing {
        ProgressView()
          .progressViewStyle(.circular)
          .tint(.white)
          .scaleEffect(0.75)
      } else {
        Image(systemName: status == .recording ? "stop.fill" : "mic.fill")
          .font(.system(size: 14, weight: .semibold))
          .foregroundColor(.white)
      }
    }
    .frame(width: 66, height: 46)
    .scaleEffect(isPressed ? 0.90 : 1.0)
    .opacity(isPressed ? 0.88 : 1.0)
    .animation(.spring(response: 0.22, dampingFraction: 0.65), value: isPressed)
    .contentShape(Rectangle())
    .gesture(
      DragGesture(minimumDistance: 0)
        .onChanged { _ in
          guard !isPressed else { return }
          isPressed = true
          holdTriggered = false
          guard status == .idle else { return }
          holdTask?.cancel()
          holdTask = Task { @MainActor in
            do { try await Task.sleep(for: .milliseconds(260)) } catch { return }
            guard isPressed, !holdTriggered else { return }
            holdTriggered = true
            onHoldStart()
          }
        }
        .onEnded { value in
          holdTask?.cancel()
          holdTask = nil
          let wasHold = holdTriggered
          isPressed = false
          holdTriggered = false
          if wasHold {
            let cancelled = value.translation.height < -52 || value.translation.width < -68
            onHoldEnd(cancelled)
          } else {
            onTap()
          }
        }
    )
    .accessibilityElement(children: .ignore)
    .accessibilityAddTraits(.isButton)
    .accessibilityLabel(Text(verbatim: accessibilityLabel))
  }
}

// MARK: - Dictus 30-Bar CADisplayLink Waveform

private final class WeakDisplayLinkProxy: NSObject {
  private weak var target: KeyboardWaveformDriver?
  init(_ target: KeyboardWaveformDriver) { self.target = target }

  @objc func handleTick(_ link: CADisplayLink) {
    MainActor.assumeIsolated { [weak target] in
      if let target {
        target.handleDisplayLink(link)
      } else {
        link.invalidate()
      }
    }
  }
}

@MainActor
final class KeyboardWaveformDriver: ObservableObject {
  @Published private(set) var displayLevels: [Float] = Array(repeating: 0, count: 30)
  @Published private(set) var animation: WaveformAnimation = .still
  @Published private(set) var processingPhase: Double = 0

  private let barCount = 30
  private let smoothingFactor: Float = 0.32
  private let decayFactor: Float = 0.84
  private var status: DictusDictationStatus = .idle
  private var recentLevels: [Float] = Array(repeating: 0, count: 30)
  private var isVisible = false
  nonisolated(unsafe) private var displayLink: CADisplayLink?
  private var lastTickTime: CFTimeInterval?

  deinit {
    displayLink?.invalidate()
  }

  func pushLevel(_ rms: Float) {
    let normalized = Float(min(max(VoiceWaveform.amplitude(rms: rms), 0), 1))
    recentLevels.append(normalized)
    if recentLevels.count > barCount {
      recentLevels.removeFirst(recentLevels.count - barCount)
    }
  }

  func sync(status: DictusDictationStatus, isVisible: Bool) {
    let changed = status != self.status
    self.status = status
    self.isVisible = isVisible

    switch status {
    case .recording: animation = .micLevels
    case .transcribing: animation = .sweep
    case .processing: animation = .travellingPeak
    case .idle, .requested: animation = .still
    }

    if changed {
      processingPhase = ProcessingWaveform.centredPhase
    }
    if status == .idle || status == .requested {
      recentLevels = Array(repeating: 0, count: barCount)
      displayLevels = Array(repeating: 0, count: barCount)
    }

    let shouldRun = isVisible && animation != .still
    if shouldRun {
      if displayLink == nil {
        let proxy = WeakDisplayLinkProxy(self)
        let link = CADisplayLink(target: proxy, selector: #selector(WeakDisplayLinkProxy.handleTick(_:)))
        link.add(to: .main, forMode: .common)
        displayLink = link
      }
    } else {
      displayLink?.invalidate()
      displayLink = nil
      lastTickTime = nil
    }
  }

  fileprivate func handleDisplayLink(_ link: CADisplayLink) {
    let now = link.timestamp
    let elapsed = lastTickTime.map { now - $0 } ?? link.duration
    lastTickTime = now

    switch animation {
    case .micLevels:
      var updated = displayLevels
      for i in 0..<barCount {
        let target = i < recentLevels.count ? recentLevels[i] : 0
        let current = updated[i]
        updated[i] = target > current
          ? current + (target - current) * smoothingFactor
          : target + (current - target) * decayFactor
        if updated[i] < 0.005 { updated[i] = 0 }
      }
      displayLevels = updated
    case .sweep, .travellingPeak:
      processingPhase += ProcessingWaveform.phaseAdvance(for: animation, elapsedSeconds: elapsed)
    case .still:
      break
    }
  }

  func sweepEnergy(at index: Int, phase: Double) -> Float {
    let normalizedIndex = Double(index) / Double(max(barCount - 1, 1))
    let sineValue = sin(2 * .pi * (normalizedIndex + phase))
    return Float(0.2 + 0.25 * (sineValue + 1.0))
  }
}

struct KeyboardWaveformView: View {
  let maxHeight: CGFloat
  @ObservedObject var driver: KeyboardWaveformDriver
  @Environment(\.colorScheme) private var colorScheme

  private let barCount = 30

  var body: some View {
    HStack(spacing: 2) {
      ForEach(0..<barCount, id: \.self) { index in
        Capsule()
          .fill(barColor(at: index))
          .frame(height: barHeight(at: index))
      }
    }
    .frame(height: maxHeight)
  }

  private func barHeight(at index: Int) -> CGFloat {
    let energy: Float
    let minHeight: CGFloat
    switch driver.animation {
    case .sweep:
      energy = driver.sweepEnergy(at: index, phase: driver.processingPhase)
      minHeight = 4
    case .travellingPeak:
      energy = ProcessingWaveform.level(at: index, peakPosition: ProcessingWaveform.peakPosition(phase: driver.processingPhase))
      minHeight = 4
    case .micLevels, .still:
      energy = index < driver.displayLevels.count ? driver.displayLevels[index] : 0
      minHeight = 2
    }
    return max(minHeight + CGFloat(energy) * (maxHeight - minHeight), minHeight)
  }

  private func barColor(at index: Int) -> Color {
    let center = Float(barCount - 1) / 2.0
    let distance = abs(Float(index) - center) / center
    if distance < 0.4 { return .dictusGradientStart }
    let opacity = Double(1.0 - distance) * 0.9 + 0.15
    let base: Color = colorScheme == .dark ? .white : .gray
    return base.opacity(opacity)
  }
}

// MARK: - Chrome View Model

enum OpenLessKeyboardAreaMode: Equatable {
  case keys
  case candidatesExpanded
  case clipboard
  case clipboardSearch
  case recording
}

struct OpenLessStyleChoice: Identifiable, Equatable {
  let id: String
  let title: String
  let ready: Bool
}

struct OpenLessTranslationChoice: Identifiable, Equatable {
  let id: String
  let title: String
}

struct OpenLessVocabularyProposalChoice: Identifiable, Equatable {
  let id: String
  let phrase: String
}

@MainActor
final class OpenLessKeyboardChromeModel: ObservableObject {
  @Published var areaMode: OpenLessKeyboardAreaMode = .keys
  @Published var hasFullAccess: Bool = true
  @Published var dictationStatus: DictusDictationStatus = .idle
  @Published var statusMessage: String?
  @Published var partialTranscript: String = ""
  @Published var elapsedSeconds: Double = 0
  @Published var activeVoiceModeBadge: String?
  @Published var isHoldRecording: Bool = false

  @Published var candidates: [String] = []
  @Published var isComposingPinyin: Bool = false
  @Published var hasNextCandidatePage: Bool = false

  @Published var canUndoVoice: Bool = false
  @Published var voiceButtonPlacement: VoiceButtonPlacement = .toolbar

  @Published var selectedStyleID: String? = nil
  @Published var availableStyles: [OpenLessStyleChoice] = []
  @Published var selectedTranslationID: String? = nil
  @Published var translationTargets: [OpenLessTranslationChoice] = []
  @Published var canTranslate: Bool = false

  @Published var vocabularyProposals: [OpenLessVocabularyProposalChoice] = []
  @Published var interfaceLanguage: InterfaceLanguage = .system

  let waveformDriver = KeyboardWaveformDriver()
  let clipboard = KeyboardClipboardPanelModel()
  @Published var clipboardAvailable = false

  var localizer: InterfaceLocalizer { InterfaceLocalizer(language: interfaceLanguage) }
  func t(_ key: String) -> String { localizer.text(key) }

  // Callbacks wired by KeyboardViewController
  var onMicTap: () -> Void = {}
  var onOpenClipboard: () -> Void = {}
  var onMicHoldStart: () -> Void = {}
  var onMicHoldEnd: (Bool) -> Void = { _ in }
  var onRecordingCancel: () -> Void = {}
  var onRecordingStop: () -> Void = {}
  var onSelectCandidate: (Int) -> Void = { _ in }
  var onNextCandidatePage: () -> Void = {}
  var onToggleCandidatesExpanded: () -> Void = {}
  var onDismissPredictions: () -> Void = {}
  var onUndoVoice: () -> Void = {}
  var onSelectRaw: () -> Void = {}
  var onSelectStyle: (String) -> Void = { _ in }
  var onSelectTranslation: (String?) -> Void = { _ in }
  var onSwapVoicePlacement: () -> Void = {}
  var onOpenAppSettings: () -> Void = {}
  var onOpenStyleSettings: () -> Void = {}
  var onAcceptVocabularyProposal: (String) -> Void = { _ in }
  var onRejectVocabularyProposal: (String) -> Void = { _ in }
  var onDismissVocabularyProposals: () -> Void = {}

  var currentModeMenuLabel: String {
    if let trID = selectedTranslationID,
      let target = translationTargets.first(where: { $0.id == trID }) {
      return target.title
    }
    if let styleID = selectedStyleID,
      let style = availableStyles.first(where: { $0.id == styleID }) {
      return style.title
    }
    return t("原文")
  }

  var isModeAccentActive: Bool {
    selectedTranslationID != nil || selectedStyleID != nil
  }

  var modeMenuIcon: String {
    if selectedTranslationID != nil { return "character.bubble" }
    if selectedStyleID != nil { return "sparkles" }
    return "text.alignleft"
  }
}

// MARK: - Recording Overlay (Verbatim Dictus RecordingOverlay layout & 56x36 Liquid Glass pills)

struct OpenLessRecordingOverlay: View {
  @ObservedObject var model: OpenLessKeyboardChromeModel
  @Environment(\.colorScheme) private var colorScheme
  @ScaledMetric private var timerFontSize: CGFloat = 20

  private var foregroundColor: Color {
    colorScheme == .dark ? .white : Color(white: 0.15)
  }

  var body: some View {
    VStack(spacing: 0) {
      ZStack {
        topBar
        if let badge = model.activeVoiceModeBadge {
          HStack(spacing: 5) {
            Image(systemName: model.selectedTranslationID != nil ? "character.bubble" : "sparkles")
              .font(.system(size: 12, weight: .semibold))
            Text(verbatim: badge)
              .font(.system(size: 13, weight: .semibold))
              .lineLimit(1)
          }
          .foregroundColor(.dictusAccent)
          .padding(.horizontal, 12)
          .frame(height: 28)
          .background(Capsule().fill(Color.dictusAccent.opacity(0.14)))
          .offset(y: 2)
        }
      }

      VStack(spacing: 8) {
        Spacer(minLength: 0)
        KeyboardWaveformView(maxHeight: 96, driver: model.waveformDriver)
          .padding(.horizontal, 10)
        if !model.partialTranscript.isEmpty {
          Text(verbatim: String(model.partialTranscript.suffix(80)))
            .font(.footnote)
            .foregroundColor(foregroundColor.opacity(0.85))
            .lineLimit(1)
            .truncationMode(.head)
            .padding(.horizontal, 16)
        }
        Spacer(minLength: 0)
      }
      .frame(maxHeight: .infinity)

      footer
    }
    .background(Color.clear)
  }

  @ViewBuilder
  private var topBar: some View {
    switch model.dictationStatus {
    case .requested:
      HStack {
        pillButton(icon: "xmark", color: .dictusPillIconSecondary, label: model.t("取消录音")) {
          model.onRecordingCancel()
        }
        Spacer()
      }
      .padding(.leading, 12)
      .padding(.trailing, 17)
      .padding(.top, 10)
      .padding(.bottom, 6)

    case .transcribing, .processing:
      HStack {
        pillButton(icon: "xmark", color: .dictusPillIconSecondary, label: model.t("取消录音")) {
          model.onRecordingCancel()
        }
        Spacer()
      }
      .padding(.leading, 12)
      .padding(.trailing, 17)
      .padding(.top, 10)
      .padding(.bottom, 6)

    default:
      HStack {
        pillButton(icon: "xmark", color: .dictusPillIconSecondary, label: model.t("取消录音")) {
          model.onRecordingCancel()
        }
        Spacer()
        if !model.isHoldRecording {
          pillButton(icon: "checkmark", color: .dictusSuccess, label: model.t("完成")) {
            model.onRecordingStop()
          }
        }
      }
      .padding(.leading, 12)
      .padding(.trailing, 17)
      .padding(.top, 10)
      .padding(.bottom, 6)
    }
  }

  @ViewBuilder
  private var footer: some View {
    switch model.dictationStatus {
    case .requested:
      Color.clear.frame(height: timerFontSize).padding(.bottom, 4)
      Text(verbatim: model.t("正在连接语音…"))
        .font(.caption)
        .foregroundColor(.dictusPillIconSecondary)
        .padding(.bottom, 8)
    case .transcribing:
      Color.clear.frame(height: timerFontSize).padding(.bottom, 4)
      Text(verbatim: model.t("正在识别语音…"))
        .font(.caption)
        .foregroundColor(.dictusPillIconSecondary)
        .padding(.bottom, 8)
    case .processing:
      Color.clear.frame(height: timerFontSize).padding(.bottom, 4)
      Text(verbatim: model.selectedTranslationID != nil ? model.t("正在翻译…") : model.t("正在润色…"))
        .font(.caption)
        .foregroundColor(.dictusPillIconSecondary)
        .padding(.bottom, 8)
    default:
      Text(verbatim: formattedTime)
        .font(.system(size: timerFontSize, weight: .medium, design: .monospaced))
        .foregroundColor(foregroundColor)
        .padding(.bottom, 4)
      Text(verbatim: model.isHoldRecording ? model.t("松开完成，上滑取消") : model.t("正在聆听…"))
        .font(.caption)
        .foregroundColor(.dictusPillIconSecondary)
        .padding(.bottom, 8)
    }
  }

  private var formattedTime: String {
    let total = max(0, Int(model.elapsedSeconds))
    return String(format: "%02d:%02d", total / 60, total % 60)
  }

  private func pillButton(icon: String, color: Color, label: String, action: @escaping () -> Void) -> some View {
    Button(action: action) {
      Image(systemName: icon)
        .font(.system(size: 18, weight: .semibold))
        .foregroundColor(color)
        .frame(width: 56, height: 36)
        .contentShape(Rectangle())
        .dictusGlass(in: Capsule())
    }
    .buttonStyle(DictusGlassPressStyle())
    .accessibilityLabel(Text(verbatim: label))
  }
}

// MARK: - Fixed 52pt Dictus Toolbar View

struct OpenLessToolbarView: View {
  static let toolbarHeight: CGFloat = 52
  @ObservedObject var model: OpenLessKeyboardChromeModel

  var body: some View {
    HStack(spacing: 8) {
      if !model.candidates.isEmpty {
        candidatesStrip
      } else {
        if model.clipboardAvailable {
          ClipboardIconButton("clipboard", title: model.t("剪贴板历史"), id: "keyboardClipboard", action: model.onOpenClipboard)
        }
        idleLeftAndCenter
        Spacer(minLength: 4)
        modeSubmenuButton
        if model.voiceButtonPlacement == .toolbar {
          DictusMicPill(
            status: model.dictationStatus,
            enabled: model.hasFullAccess,
            accessibilityLabel: model.t("语音输入"),
            onTap: model.onMicTap,
            onHoldStart: model.onMicHoldStart,
            onHoldEnd: model.onMicHoldEnd
          )
        }
      }
    }
    .padding(.horizontal, 12)
    .padding(.top, 4)
    .frame(height: Self.toolbarHeight)
  }

  @ViewBuilder
  private var idleLeftAndCenter: some View {
    if let message = model.statusMessage, !message.isEmpty {
      Text(verbatim: message)
        .font(.caption)
        .foregroundColor(.secondary)
        .lineLimit(2)
        .minimumScaleFactor(0.85)
        .multilineTextAlignment(.leading)
        .frame(maxWidth: .infinity, alignment: .leading)
    } else if model.canUndoVoice {
      Button(action: model.onUndoVoice) {
        HStack(spacing: 4) {
          Image(systemName: "arrow.uturn.backward")
            .font(.system(size: 12, weight: .semibold))
          Text(verbatim: model.t("撤销"))
            .font(.system(size: 13, weight: .medium))
            .lineLimit(1)
        }
        .foregroundColor(.primary)
        .padding(.horizontal, 12)
        .frame(height: 34)
        .dictusGlass(in: Capsule())
      }
      .buttonStyle(DictusGlassPressStyle())
    } else if !model.vocabularyProposals.isEmpty {
      Menu {
        ForEach(model.vocabularyProposals) { proposal in
          Menu(proposal.phrase) {
            Button(model.t("添加到词典")) { model.onAcceptVocabularyProposal(proposal.id) }
            Button(model.t("忽略")) { model.onRejectVocabularyProposal(proposal.id) }
          }
        }
        Divider()
        Button(model.t("关闭")) { model.onDismissVocabularyProposals() }
      } label: {
        HStack(spacing: 4) {
          Image(systemName: "text.badge.plus")
            .font(.system(size: 12, weight: .semibold))
          Text(verbatim: model.t("纠正建议"))
            .font(.system(size: 12, weight: .medium))
            .lineLimit(1)
        }
        .foregroundColor(.dictusAccent)
        .padding(.horizontal, 10)
        .frame(height: 34)
        .dictusGlass(in: Capsule())
      }
    } else if !model.hasFullAccess {
      Text(verbatim: model.t("需要完全访问权限"))
        .font(.caption)
        .foregroundColor(.secondary)
        .lineLimit(1)
    }
  }

  /// Unified 「原文 / 翻译」 submenu button placed directly before voice input
  /// (or at top-right when mic is swapped to keyboard bottom-right).
  private var modeSubmenuButton: some View {
    Menu {
      Menu {
        Button {
          model.onSelectRaw()
        } label: {
          HStack {
            Text(verbatim: model.t("原文"))
            if model.selectedStyleID == nil && model.selectedTranslationID == nil {
              Image(systemName: "checkmark")
            }
          }
        }
        ForEach(model.availableStyles) { style in
          Button {
            model.onSelectStyle(style.id)
          } label: {
            HStack {
              Text(verbatim: style.ready ? style.title : "\(style.title) · \(model.t("需设置文字模型"))")
              if model.selectedStyleID == style.id && model.selectedTranslationID == nil {
                Image(systemName: "checkmark")
              }
            }
          }
        }
        Divider()
        Button {
          model.onOpenStyleSettings()
        } label: {
          Label(model.t("管理风格与模型"), systemImage: "slider.horizontal.3")
        }
      } label: {
        Label(model.t("原文与润色"), systemImage: "sparkles")
      }

      Menu {
        if model.selectedTranslationID != nil {
          Button {
            model.onSelectTranslation(nil)
          } label: {
            Label(model.t("关闭翻译"), systemImage: "xmark.circle")
          }
          Divider()
        }
        ForEach(model.translationTargets) { target in
          Button {
            model.onSelectTranslation(target.id)
          } label: {
            HStack {
              Text(verbatim: target.title)
              if model.selectedTranslationID == target.id {
                Image(systemName: "checkmark")
              }
            }
          }
        }
        Divider()
        Button {
          model.onOpenStyleSettings()
        } label: {
          Label(model.t("配置翻译"), systemImage: "slider.horizontal.3")
        }
      } label: {
        Label(model.t("翻译"), systemImage: "character.bubble")
      }

      Divider()

      if !model.hasFullAccess {
        Button(action: model.onOpenClipboard) {
          Label(model.t("剪贴板历史"), systemImage: "clipboard")
        }
      }

      Button {
        model.onSwapVoicePlacement()
      } label: {
        Label(model.t("交换语音与菜单位置"), systemImage: "arrow.left.arrow.right")
      }

      Button {
        model.onOpenAppSettings()
      } label: {
        Label(model.t("打开 OpenLess"), systemImage: "gearshape")
      }
    } label: {
      HStack(spacing: 4) {
        Image(systemName: model.modeMenuIcon)
          .font(.system(size: 12, weight: .semibold))
        Text(verbatim: model.currentModeMenuLabel)
          .font(.system(size: 13, weight: .medium))
          .lineLimit(1)
        Image(systemName: "chevron.down")
          .font(.system(size: 10, weight: .semibold))
          .opacity(0.65)
      }
      .foregroundColor(model.isModeAccentActive ? .dictusAccent : .primary)
      .padding(.horizontal, 11)
      .frame(height: 36)
      .dictusGlass(in: Capsule())
    }
    .accessibilityLabel(Text(verbatim: model.t("原文与翻译")))
  }

  private var candidatesStrip: some View {
    HStack(spacing: 4) {
      if !model.isComposingPinyin {
        Button(action: model.onDismissPredictions) {
          Image(systemName: "chevron.backward")
            .font(.system(size: 13, weight: .semibold))
            .foregroundColor(.secondary)
            .frame(width: 36, height: 44)
            // Without a content shape only the glyph pixels are tappable.
            .contentShape(Rectangle())
        }
        .buttonStyle(DictusGlassPressStyle())
        .accessibilityLabel(Text(verbatim: model.t("返回")))
        .accessibilityIdentifier("dismissKeyboardPredictions")
      }
      SharpCandidateStripView(
        candidates: model.candidates,
        isComposingPinyin: model.isComposingPinyin,
        hasNextPage: model.hasNextCandidatePage && model.isComposingPinyin,
        moreTitle: model.t("更多 ›"),
        onSelect: model.onSelectCandidate,
        onNextPage: model.onNextCandidatePage,
        isExpanded: model.areaMode == .candidatesExpanded,
        onToggleExpanded: model.onToggleCandidatesExpanded
      )
      .frame(maxWidth: .infinity, maxHeight: .infinity)
      Button(action: model.onToggleCandidatesExpanded) {
        Image(systemName: model.areaMode == .candidatesExpanded ? "chevron.up" : "chevron.down")
          .font(.system(size: 15, weight: .semibold))
          .foregroundColor(.secondary)
          .frame(width: 48, height: 48)
          // Whole 48pt square is the hit area, not just the chevron glyph.
          .contentShape(Rectangle())
      }
      .buttonStyle(DictusGlassPressStyle())
    }
  }
}

/// Pure UIKit horizontal candidate bar that explicitly disables iOS 26 `UIScrollView`
/// soft scroll-edge blur (`topEdgeEffect`/`bottomEdgeEffect`/`leftEdgeEffect`/`rightEdgeEffect`)
/// so candidate text renders 100% razor-sharp inside the 52pt toolbar.
private struct SharpCandidateStripView: UIViewRepresentable {
  let candidates: [String]
  let isComposingPinyin: Bool
  let hasNextPage: Bool
  let moreTitle: String
  let onSelect: (Int) -> Void
  let onNextPage: () -> Void
  let isExpanded: Bool
  let onToggleExpanded: () -> Void

  func makeUIView(context: Context) -> CandidateStripScrollView {
    CandidateStripScrollView()
  }

  func updateUIView(_ uiView: CandidateStripScrollView, context: Context) {
    uiView.configure(
      candidates: candidates,
      isComposingPinyin: isComposingPinyin,
      hasNextPage: hasNextPage,
      moreTitle: moreTitle,
      onSelect: onSelect,
      onNextPage: onNextPage
    )
    uiView.isExpanded = isExpanded
    uiView.onToggleExpanded = onToggleExpanded
  }

  @MainActor
  final class CandidateStripScrollView: UIScrollView {
    private let stack = UIStackView()
    private var renderedCandidates: [String] = []
    private var renderedComposing = false
    private var renderedHasNext = false
    private var renderedMoreTitle = ""
    private var onSelect: (Int) -> Void = { _ in }
    private var onNextPage: () -> Void = {}
    var isExpanded = false
    var onToggleExpanded: () -> Void = {}
    private var verticalGestureFired = false

    override init(frame: CGRect) {
      super.init(frame: frame)
      backgroundColor = .clear
      isOpaque = false
      showsHorizontalScrollIndicator = false
      showsVerticalScrollIndicator = false
      alwaysBounceHorizontal = true
      alwaysBounceVertical = false
      isDirectionalLockEnabled = true
      decelerationRate = .normal
      delaysContentTouches = false
      canCancelContentTouches = true
      contentInsetAdjustmentBehavior = .never
      if #available(iOS 26.0, *) {
        topEdgeEffect.isHidden = true
        bottomEdgeEffect.isHidden = true
        leftEdgeEffect.isHidden = true
        rightEdgeEffect.isHidden = true
      }

      stack.axis = .horizontal
      // Fill: every candidate button spans the full strip height (larger hit area).
      stack.alignment = .fill
      stack.spacing = 4
      stack.translatesAutoresizingMaskIntoConstraints = false
      addSubview(stack)
      NSLayoutConstraint.activate([
        stack.leadingAnchor.constraint(equalTo: contentLayoutGuide.leadingAnchor, constant: 2),
        stack.trailingAnchor.constraint(equalTo: contentLayoutGuide.trailingAnchor, constant: -2),
        stack.topAnchor.constraint(equalTo: contentLayoutGuide.topAnchor),
        stack.bottomAnchor.constraint(equalTo: contentLayoutGuide.bottomAnchor),
        stack.heightAnchor.constraint(equalTo: frameLayoutGuide.heightAnchor),
      ])

      // A second DragGesture layered on top of this scroll view raced its own pan
      // recognizer for the same touches, so expand/collapse worked only sometimes
      // and the horizontal scroll itself got flaky. Add a target to the scroll
      // view's own panGestureRecognizer instead: no second recognizer, no race.
      panGestureRecognizer.addTarget(self, action: #selector(handlePan(_:)))
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func touchesShouldCancel(in view: UIView) -> Bool {
      true
    }

    @objc private func handlePan(_ recognizer: UIPanGestureRecognizer) {
      switch recognizer.state {
      case .began:
        verticalGestureFired = false
      case .changed:
        guard !verticalGestureFired else { return }
        let translation = recognizer.translation(in: self)
        guard abs(translation.y) > abs(translation.x) else { return }
        let shouldToggle = isExpanded ? translation.y > 24 : translation.y < -24
        guard shouldToggle else { return }
        verticalGestureFired = true
        onToggleExpanded()
      default:
        break
      }
    }

    func configure(
      candidates: [String],
      isComposingPinyin: Bool,
      hasNextPage: Bool,
      moreTitle: String,
      onSelect: @escaping (Int) -> Void,
      onNextPage: @escaping () -> Void
    ) {
      self.onSelect = onSelect
      self.onNextPage = onNextPage

      guard renderedCandidates != candidates
        || renderedComposing != isComposingPinyin
        || renderedHasNext != hasNextPage
        || renderedMoreTitle != moreTitle else { return }

      let listChanged = renderedCandidates != candidates
      renderedCandidates = candidates
      renderedComposing = isComposingPinyin
      renderedHasNext = hasNextPage
      renderedMoreTitle = moreTitle

      for view in stack.arrangedSubviews {
        stack.removeArrangedSubview(view)
        view.removeFromSuperview()
      }

      let accent = UIColor(red: 61.0 / 255.0, green: 126.0 / 255.0, blue: 1.0, alpha: 1.0)
      for (index, word) in candidates.enumerated() {
        let button = UIButton(type: .system)
        let isPrimary = (index == 0 && isComposingPinyin)
        var config = UIButton.Configuration.plain()
        config.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 12, bottom: 0, trailing: 12)
        var attributed = AttributedString(word)
        attributed.font = UIFont.systemFont(ofSize: 18, weight: isPrimary ? .semibold : .regular)
        attributed.foregroundColor = isPrimary ? accent : UIColor.label
        config.attributedTitle = attributed
        // One line only: without this a multi-character word is squeezed to one
        // character of width and wraps into a vertical column.
        config.titleLineBreakMode = .byClipping
        button.configuration = config
        button.titleLabel?.numberOfLines = 1
        button.setContentCompressionResistancePriority(.required, for: .horizontal)
        button.setContentHuggingPriority(.required, for: .horizontal)
        button.widthAnchor.constraint(greaterThanOrEqualToConstant: 44).isActive = true
        button.addAction(UIAction { [weak self] _ in
          self?.onSelect(index)
        }, for: .touchUpInside)
        stack.addArrangedSubview(button)
      }

      if hasNextPage {
        let moreButton = UIButton(type: .system)
        var config = UIButton.Configuration.plain()
        config.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 10, bottom: 0, trailing: 10)
        var attributed = AttributedString(moreTitle)
        attributed.font = UIFont.systemFont(ofSize: 15, weight: .medium)
        attributed.foregroundColor = accent
        config.attributedTitle = attributed
        config.titleLineBreakMode = .byClipping
        moreButton.configuration = config
        moreButton.titleLabel?.numberOfLines = 1
        moreButton.setContentCompressionResistancePriority(.required, for: .horizontal)
        moreButton.setContentHuggingPriority(.required, for: .horizontal)
        moreButton.addAction(UIAction { [weak self] _ in
          self?.onNextPage()
        }, for: .touchUpInside)
        stack.addArrangedSubview(moreButton)
      }

      if listChanged {
        setContentOffset(.zero, animated: false)
      }
    }
  }
}

// MARK: - Root SwiftUI Chrome (Keeps Toolbar Mounted for Hold-to-Talk Touch Continuity)

struct OpenLessKeyboardChrome: View {
  @ObservedObject var model: OpenLessKeyboardChromeModel

  var body: some View {
    ZStack(alignment: .top) {
      // Keep the toolbar mounted during hold-to-talk so DragGesture never loses touchesEnded.
      if model.areaMode != .clipboard && model.areaMode != .clipboardSearch {
        VStack(spacing: 0) {
          OpenLessToolbarView(model: model)
          if model.areaMode == .candidatesExpanded {
            expandedCandidatesGrid
          }
        }
        .opacity(model.areaMode == .recording ? 0 : 1)
        .allowsHitTesting(model.areaMode == .keys || model.areaMode == .candidatesExpanded)
        .accessibilityHidden(model.areaMode != .keys && model.areaMode != .candidatesExpanded)
      }

      if model.areaMode == .recording {
        OpenLessRecordingOverlay(model: model)
          .frame(maxWidth: .infinity, maxHeight: .infinity)
      }
      if model.areaMode == .clipboard {
        KeyboardClipboardPanel(model: model.clipboard, localizer: model.localizer)
      } else if model.areaMode == .clipboardSearch {
        KeyboardClipboardSearchBar(model: model.clipboard, localizer: model.localizer)
      }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    .background(Color.clear)
  }

  private var expandedCandidatesGrid: some View {
    SharpExpandedCandidatesGridView(
      candidates: model.candidates,
      isComposingPinyin: model.isComposingPinyin,
      hasNextPage: model.hasNextCandidatePage && model.isComposingPinyin,
      moreTitle: model.t("更多 ›"),
      onSelect: model.onSelectCandidate,
      onNextPage: model.onNextCandidatePage
    )
    .frame(maxWidth: .infinity, maxHeight: .infinity)
  }
}

/// Pure UIKit vertical candidate grid disabling iOS 26 scroll-edge blur and scrollbars.
private struct SharpExpandedCandidatesGridView: UIViewRepresentable {
  let candidates: [String]
  let isComposingPinyin: Bool
  let hasNextPage: Bool
  let moreTitle: String
  let onSelect: (Int) -> Void
  let onNextPage: () -> Void

  func makeUIView(context: Context) -> ExpandedCandidatesScrollView {
    ExpandedCandidatesScrollView()
  }

  func updateUIView(_ uiView: ExpandedCandidatesScrollView, context: Context) {
    uiView.configure(
      candidates: candidates,
      isComposingPinyin: isComposingPinyin,
      hasNextPage: hasNextPage,
      moreTitle: moreTitle,
      onSelect: onSelect,
      onNextPage: onNextPage
    )
  }

  @MainActor
  final class ExpandedCandidatesScrollView: UIScrollView {
    private let rowsStack = UIStackView()
    private var renderedCandidates: [String] = []
    private var renderedComposing = false
    private var renderedHasNext = false
    private var renderedMoreTitle = ""
    private var onSelect: (Int) -> Void = { _ in }
    private var onNextPage: () -> Void = {}

    override init(frame: CGRect) {
      super.init(frame: frame)
      backgroundColor = .clear
      isOpaque = false
      showsVerticalScrollIndicator = false
      showsHorizontalScrollIndicator = false
      alwaysBounceVertical = true
      delaysContentTouches = false
      canCancelContentTouches = true
      contentInsetAdjustmentBehavior = .never
      if #available(iOS 26.0, *) {
        topEdgeEffect.isHidden = true
        bottomEdgeEffect.isHidden = true
        leftEdgeEffect.isHidden = true
        rightEdgeEffect.isHidden = true
      }

      rowsStack.axis = .vertical
      rowsStack.spacing = 6
      rowsStack.alignment = .fill
      rowsStack.translatesAutoresizingMaskIntoConstraints = false
      addSubview(rowsStack)
      NSLayoutConstraint.activate([
        rowsStack.topAnchor.constraint(equalTo: contentLayoutGuide.topAnchor, constant: 6),
        rowsStack.bottomAnchor.constraint(equalTo: contentLayoutGuide.bottomAnchor, constant: -8),
        rowsStack.leadingAnchor.constraint(equalTo: contentLayoutGuide.leadingAnchor, constant: 10),
        rowsStack.trailingAnchor.constraint(equalTo: contentLayoutGuide.trailingAnchor, constant: -10),
        rowsStack.widthAnchor.constraint(equalTo: frameLayoutGuide.widthAnchor, constant: -20),
      ])
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override func touchesShouldCancel(in view: UIView) -> Bool {
      true
    }

    func configure(
      candidates: [String],
      isComposingPinyin: Bool,
      hasNextPage: Bool,
      moreTitle: String,
      onSelect: @escaping (Int) -> Void,
      onNextPage: @escaping () -> Void
    ) {
      self.onSelect = onSelect
      self.onNextPage = onNextPage

      guard renderedCandidates != candidates
        || renderedComposing != isComposingPinyin
        || renderedHasNext != hasNextPage
        || renderedMoreTitle != moreTitle else { return }

      let listChanged = renderedCandidates != candidates
      renderedCandidates = candidates
      renderedComposing = isComposingPinyin
      renderedHasNext = hasNextPage
      renderedMoreTitle = moreTitle

      for view in rowsStack.arrangedSubviews {
        rowsStack.removeArrangedSubview(view)
        view.removeFromSuperview()
      }

      let columns = candidates.allSatisfy({ $0.count <= 4 }) ? 4 : 2
      let accent = UIColor(red: 61.0 / 255.0, green: 126.0 / 255.0, blue: 1.0, alpha: 1.0)
      var allItems: [(title: String, isPrimary: Bool, isMore: Bool, index: Int)] = candidates.enumerated().map {
        ($0.element, $0.offset == 0 && isComposingPinyin, false, $0.offset)
      }
      if hasNextPage {
        allItems.append((moreTitle, true, true, -1))
      }

      var cursor = 0
      while cursor < allItems.count {
        let row = UIStackView()
        row.axis = .horizontal
        row.distribution = .fillEqually
        row.spacing = 6
        let end = min(cursor + columns, allItems.count)
        for item in allItems[cursor..<end] {
          let button = UIButton(type: .system)
          var config = UIButton.Configuration.filled()
          config.baseBackgroundColor = UIColor.label.withAlphaComponent(0.06)
          config.cornerStyle = .medium
          config.contentInsets = NSDirectionalEdgeInsets(top: 0, leading: 6, bottom: 0, trailing: 6)
          var attributed = AttributedString(item.title)
          attributed.font = UIFont.systemFont(ofSize: item.isMore ? 16 : 18, weight: item.isPrimary ? .semibold : .regular)
          attributed.foregroundColor = item.isPrimary ? accent : UIColor.label
          config.attributedTitle = attributed
          config.titleLineBreakMode = .byTruncatingTail
          button.configuration = config
          button.titleLabel?.numberOfLines = 1
          button.heightAnchor.constraint(equalToConstant: 42).isActive = true
          button.addAction(UIAction { [weak self] _ in
            if item.isMore {
              self?.onNextPage()
            } else {
              self?.onSelect(item.index)
            }
          }, for: .touchUpInside)
          row.addArrangedSubview(button)
        }
        let remainder = columns - (end - cursor)
        if remainder > 0 {
          for _ in 0..<remainder {
            let spacer = UIView()
            spacer.isUserInteractionEnabled = false
            row.addArrangedSubview(spacer)
          }
        }
        rowsStack.addArrangedSubview(row)
        cursor = end
      }

      if listChanged {
        setContentOffset(.zero, animated: false)
      }
    }
  }
}
