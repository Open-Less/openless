import Combine
import OpenLessShared
import SwiftUI
import UIKit

// MARK: - Toolbar Observable State

private extension View {
  @ViewBuilder
  func disableCompactScrollEdgeBlur() -> some View {
    if #available(iOS 26, *) {
      self.scrollEdgeEffectHidden(true, for: .all)
    } else {
      self
    }
  }
}

private struct DictusCandidateButtonStyle: ButtonStyle {
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  func makeBody(configuration: Configuration) -> some View {
    configuration.label
      .background(
        RoundedRectangle(cornerRadius: 8, style: .continuous)
          .fill(Color.primary.opacity(configuration.isPressed ? 0.10 : 0))
          .padding(.vertical, 6)
          .padding(.horizontal, 2)
      )
      .scaleEffect(configuration.isPressed && !reduceMotion ? 0.96 : 1.0)
      .animation(
        reduceMotion ? .easeOut(duration: 0.12) : .easeOut(duration: configuration.isPressed ? 0.04 : 0.14),
        value: configuration.isPressed
      )
  }
}

/// Dedicated 60Hz audio-level observable so voice meter ticks ONLY invalidate `WaveformBarsView`,
/// never re-evaluating `DictusToolbarView`, `modeMenuCapsule`, or `KeyboardCandidateDrawerView`.
@MainActor
final class KeyboardAudioMeterModel: ObservableObject {
  @Published var audioLevel: Float = 0
}

@MainActor
final class KeyboardChromeModel: ObservableObject {
  let audioMeter = KeyboardAudioMeterModel()

  @Published var preedit: String = ""
  @Published var candidates: [String] = []
  @Published var hasMoreCandidates: Bool = false
  @Published var isCandidateDrawerExpanded: Bool = false

  @Published var voicePhase: VoicePhase = .idle
  @Published var division: CGRect?
  @Published var elapsedSeconds: TimeInterval = 0
  @Published var partialText: String = ""
  @Published var statusBanner: String?

  @Published var canShowClipboard: Bool = false
  @Published var canUndoVoiceInsertion: Bool = false
  @Published var voiceButtonPlacement: VoiceButtonPlacement = .toolbar
  @Published var hasFullAccess: Bool = false

  @Published var capabilities: KeyboardVoiceCapabilities = .defaultLocal
  @Published var activeMode: VoiceIntentMode = .dictation
  @Published var activeStyleID: String = "builtin.raw"
  @Published var activeStyleTitle: String = "原文"
  @Published var selectedTranslationTarget: String = "English"
  @Published var localizer: InterfaceLocalizer = InterfaceLocalizer(language: .system)
  @Published var accentColor: AppAccentColor = .blue
  @Published var isToolbarVoiceHolding: Bool = false
  @Published var isToolbarVoiceCancelArmed: Bool = false
  @Published var isSpaceOverlayActive: Bool = false

  var audioLevel: Float {
    get { audioMeter.audioLevel }
    set { audioMeter.audioLevel = newValue }
  }

  var onSelectCandidate: (Int) -> Void = { _ in }
  var onToggleCandidateDrawer: () -> Void = {}
  var onLoadMoreCandidates: () -> Void = {}
  var onOpenClipboard: () -> Void = {}
  var onUndoVoiceInsertion: () -> Void = {}
  var onRetryPolish: () -> Void = {}
  var onInsertOriginal: () -> Void = {}
  var onDismissRecovery: () -> Void = {}
  var onSelectStyle: (String) -> Void = { _ in }
  var onSelectTranslationTarget: (String) -> Void = { _ in }
  var onOpenTranslationArc: () -> Void = {}
  var onVoiceTap: () -> Void = {}
  var onVoiceTouchDownStart: (() -> Void)?
  var onVoiceTouchUpKeepRecording: (() -> Void)?
  var onVoiceHoldBegan: () -> Void = {}
  var onVoiceHoldEnded: (Bool) -> Void = { _ in }
  var onVoiceCancelDragChanged: (Bool) -> Void = { _ in }
  var onVoiceCancel: () -> Void = {}
  var onVoiceConfirm: () -> Void = {}

  var showsToolbarRecordingOverlay: Bool {
    voicePhase.isBusy && !isSpaceOverlayActive
  }

  var showsCandidates: Bool {
    if case .polishFailed = voicePhase { return false }
    return !voicePhase.isBusy && (!preedit.isEmpty || !candidates.isEmpty)
  }
}

/// Scoped host observing `KeyboardAudioMeterModel` so 60Hz RMS level changes only redraw the waveform.
private struct DictusLiveRecordingOverlayHost: View {
  @ObservedObject var audioMeter: KeyboardAudioMeterModel
  let division: CGRect?
  let phase: VoicePhase
  let elapsedSeconds: TimeInterval
  let partialText: String?
  let localizer: InterfaceLocalizer
  let isHoldCancelArmed: Bool
  let onCancel: () -> Void
  let onConfirm: () -> Void

  var body: some View {
    DictusRecordingOverlayView(
      phase: phase,
      division: division,
      level: audioMeter.audioLevel,
      elapsedSeconds: elapsedSeconds,
      partialText: partialText,
      localizer: localizer,
      isHoldCancelArmed: isHoldCancelArmed,
      onCancel: onCancel,
      onConfirm: onConfirm
    )
  }
}

// MARK: - Fixed 52pt Top Toolbar (Strictly Never Overlaps UIKit Key Plane)

struct DictusToolbarView: View {
  @ObservedObject var model: KeyboardChromeModel
  let urlBridge: KeyboardOpenURLBridge
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var toolbarOverlayTransition: AnyTransition {
    if reduceMotion {
      return .opacity
    }
    return .asymmetric(
      insertion: .opacity.combined(with: .scale(scale: 0.96, anchor: .center)).combined(with: .offset(y: -3)),
      removal: .opacity
    )
  }

  private var recordingOverlayTransition: AnyTransition {
    if reduceMotion {
      return .opacity
    }
    return .asymmetric(
      insertion: .scale(scale: 0.32, anchor: .trailing).combined(with: .opacity),
      removal: .scale(scale: 0.36, anchor: .trailing).combined(with: .opacity)
    )
  }

  var body: some View {
    let recordingActive = model.showsToolbarRecordingOverlay
    ZStack {
      // Keep `idleToolbar` mounted while hold-to-talk is active so `DictusVoiceCapsuleButton`'s
      // `DragGesture.onEnded` is never destroyed mid-hold when `voicePhase` flips to `.preparing`.
      if case .polishFailed = model.voicePhase {
        recoveryToolbar
          .transition(toolbarOverlayTransition)
      } else if !recordingActive || model.isToolbarVoiceHolding {
        idleToolbar
          .opacity(recordingActive || model.showsCandidates ? 0 : 1)
          .scaleEffect(
            x: (recordingActive && !reduceMotion) ? 0.96 : 1.0,
            y: 1.0,
            anchor: .trailing
          )
          .animation(
            reduceMotion
              ? .easeOut(duration: 0.15)
              : .easeOut(duration: recordingActive ? 0.12 : 0.20),
            value: recordingActive
          )
          .allowsHitTesting(!model.showsCandidates && (!recordingActive || model.isToolbarVoiceHolding))
      }

      if recordingActive {
        DictusLiveRecordingOverlayHost(
          audioMeter: model.audioMeter,
          division: model.division,
          phase: model.voicePhase,
          elapsedSeconds: model.elapsedSeconds,
          partialText: model.partialText.isEmpty ? nil : model.partialText,
          localizer: model.localizer,
          isHoldCancelArmed: model.isToolbarVoiceCancelArmed,
          onCancel: model.onVoiceCancel,
          onConfirm: model.onVoiceConfirm
        )
        .allowsHitTesting(!model.isToolbarVoiceHolding)
        .transition(recordingOverlayTransition)
      } else if model.showsCandidates {
        candidateStrip
          .transition(toolbarOverlayTransition)
      }
    }
    .background { urlBridge.environmentCapture }
    .animation(
      reduceMotion
        ? .easeOut(duration: 0.15)
        : .timingCurve(0.32, 0.72, 0.0, 1.0, duration: 0.38),
      value: recordingActive
    )
    .animation(
      reduceMotion
        ? .easeOut(duration: 0.15)
        : .timingCurve(0.32, 0.72, 0.0, 1.0, duration: 0.22),
      value: model.showsCandidates
    )
    .frame(maxWidth: .infinity)
    .frame(height: KeyPlaneGeometry.toolbarHeight)
    .environment(\.locale, model.localizer.language.locale)
  }

  private var recoveryToolbar: some View {
    HStack(spacing: 6) {
      HStack(spacing: 6) {
        Button(action: model.onDismissRecovery) {
          Image(systemName: "xmark")
            .frame(width: 44, height: 44)
            .contentShape(Circle())
        }
        .accessibilityLabel(Text(verbatim: model.localizer.text("取消")))
        Button(action: model.onRetryPolish) {
          Text(verbatim: model.localizer.text("重试润色"))
            .frame(maxWidth: .infinity, minHeight: 44)
            .dictusGlassCapsule()
        }
        .accessibilityHint(Text(verbatim: model.localizer.text("润色未完成，原文已保留")))
      }
      .frame(width: model.division.map { max(0, $0.minX - 12) })
      if let seam = model.division {
        Color.clear.frame(width: seam.width).allowsHitTesting(false)
      }
      Button(action: model.onInsertOriginal) {
        Text(verbatim: model.localizer.text("插入原文"))
          .frame(maxWidth: .infinity, minHeight: 44)
          .dictusGlassCapsule(tint: KeyboardThemeColors.voicePrimaryColor.opacity(0.15))
      }
      Button(action: model.onVoiceTap) {
        Image(systemName: "mic.fill")
          .foregroundStyle(.white)
          .frame(width: 44, height: 44)
          .dictusGlassProminentCapsule(tint: KeyboardThemeColors.voicePrimaryColor)
      }
      .accessibilityLabel(Text(verbatim: model.localizer.text("开始说话")))
    }
    .buttonStyle(DictusFlatPressButtonStyle())
    .font(.subheadline.weight(.semibold))
    .lineLimit(1)
    .minimumScaleFactor(0.72)
    .padding(.horizontal, 6)
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("keyboardPolishRecovery")
  }

  // MARK: - Candidate Strip (Zero Wrapping / Zero Accidental Tap on Scroll)

  private var candidateStrip: some View {
    HStack(spacing: 4) {
      if !model.preedit.isEmpty {
        Text(verbatim: model.preedit)
          .font(.system(size: 13, weight: .medium))
          .foregroundStyle(KeyboardThemeColors.voicePrimaryColor)
          .lineLimit(1)
          .truncationMode(.head)
          .frame(width: 38, alignment: .center)
          .padding(.horizontal, 6)
          .frame(height: 28)
          .dictusGlassCapsule()
      }

      if let seam = model.division {
        let count = min(model.candidates.count, max(1, Int((seam.minX - 64) / 72)))
        candidateList(0..<count)
          .frame(width: max(1, seam.minX - (model.preedit.isEmpty ? 12 : 66)))
        Color.clear.frame(width: seam.width).allowsHitTesting(false)
        candidateList(count..<model.candidates.count)
      } else {
        candidateList(model.candidates.indices)
      }

      Button(action: model.onToggleCandidateDrawer) {
        Image(systemName: "chevron.down")
          .font(.system(size: 14, weight: .semibold))
          .foregroundStyle(.primary)
          .rotationEffect(.degrees(model.isCandidateDrawerExpanded ? 180 : 0))
          .animation(
            reduceMotion ? .easeOut(duration: 0.14) : .timingCurve(0.22, 1.0, 0.36, 1.0, duration: 0.24),
            value: model.isCandidateDrawerExpanded
          )
          .frame(width: 36, height: 36)
          .dictusGlassCapsule()
          .frame(minWidth: 48, minHeight: KeyPlaneGeometry.toolbarHeight)
          .contentShape(Rectangle())
      }
      .buttonStyle(DictusFlatPressButtonStyle(pressedScale: 0.92))
      .accessibilityLabel(Text(verbatim: model.localizer.text(model.isCandidateDrawerExpanded ? "收起候选词" : "展开候选词")))
      .accessibilityIdentifier("keyboardCandidateDrawerToggle")
    }
    .padding(.leading, 8)
    .padding(.trailing, 2)
  }

  private func candidateList(_ range: Range<Int>) -> some View {
    ScrollViewReader { scrollProxy in
      ScrollView(.horizontal, showsIndicators: false) {
        LazyHStack(spacing: 0) {
          ForEach(range, id: \.self) { index in
            let candidate = model.candidates[index]
            Button {
              model.onSelectCandidate(index)
            } label: {
              ZStack {
                Text(verbatim: candidate)
                  .font(.system(size: 18, weight: .semibold))
                  .lineLimit(1)
                  .fixedSize(horizontal: true, vertical: false)
                  .hidden()
                  .accessibilityHidden(true)
                Text(verbatim: candidate)
                  .font(.system(size: 18, weight: index == 0 ? .semibold : .regular))
                  .foregroundStyle(.primary)
                  .lineLimit(1)
                  .fixedSize(horizontal: true, vertical: false)
              }
              .padding(.horizontal, 16)
              .frame(minWidth: 54, minHeight: KeyPlaneGeometry.toolbarHeight, maxHeight: .infinity)
              .overlay(alignment: .trailing) {
                if index < model.candidates.count - 1 {
                  Rectangle()
                    .fill(Color.primary.opacity(0.14))
                    .frame(width: 0.5, height: 18)
                }
              }
              .contentShape(Rectangle())
            }
            .buttonStyle(DictusCandidateButtonStyle())
            .id(index)
            .accessibilityIdentifier("keyboardCandidate-\(index)")
            .onAppear {
              if model.hasMoreCandidates
                && model.candidates.count < 80
                && index >= max(0, model.candidates.count - 2)
              {
                model.onLoadMoreCandidates()
              }
            }
          }
        }
        .padding(.horizontal, 2)
        .frame(minHeight: KeyPlaneGeometry.toolbarHeight)
      }
      .frame(maxWidth: .infinity, maxHeight: .infinity)
      .disableCompactScrollEdgeBlur()
      .onChange(of: model.preedit) { _ in
        if let first = range.first {
          scrollProxy.scrollTo(first, anchor: .leading)
        }
      }
    }
  }

  // MARK: - Idle Toolbar (52pt Fixed Height)

  private var idleToolbar: some View {
    DictusGlassGroup(spacing: 8) {
      HStack(spacing: 4) {
        // Reserve fixed 48pt leading slot so password-field clipboard hiding never shifts neighbors.
        Button(action: model.onOpenClipboard) {
          Image(systemName: "doc.on.clipboard")
            .font(.system(size: 15, weight: .medium))
            .foregroundStyle(.primary)
            .frame(width: 36, height: 36)
            .dictusGlassCapsule()
            .frame(minWidth: 48, minHeight: KeyPlaneGeometry.toolbarHeight)
            .contentShape(Rectangle())
        }
        .buttonStyle(DictusFlatPressButtonStyle(pressedScale: 0.92))
        .opacity(model.canShowClipboard ? 1 : 0)
        .allowsHitTesting(model.canShowClipboard)
        .accessibilityHidden(!model.canShowClipboard)
        .accessibilityLabel(Text(verbatim: model.localizer.text("剪贴板历史")))
        .accessibilityIdentifier("keyboardClipboardButton")

        if model.canUndoVoiceInsertion {
          Button(action: model.onUndoVoiceInsertion) {
            HStack(spacing: 4) {
              Image(systemName: "arrow.uturn.backward")
                .font(.system(size: 12, weight: .semibold))
              Text(verbatim: model.localizer.text("撤销"))
                .font(.system(size: 13, weight: .medium))
                .lineLimit(1)
                .fixedSize(horizontal: true, vertical: false)
            }
            .foregroundStyle(.primary)
            .padding(.horizontal, 10)
            .frame(height: 36)
            .dictusGlassCapsule()
            .frame(minWidth: 48, minHeight: KeyPlaneGeometry.toolbarHeight)
            .contentShape(Rectangle())
          }
          .buttonStyle(DictusFlatPressButtonStyle())
          .transition(.opacity)
          .accessibilityIdentifier("keyboardVoiceUndoButton")
        }

        Spacer(minLength: 4)

        modeMenuCapsule

        if model.voiceButtonPlacement == .toolbar {
          DictusVoiceCapsuleButton(
            phase: model.voicePhase,
            isEnabled: model.hasFullAccess,
            onTap: model.onVoiceTap,
            onTouchDownStart: model.onVoiceTouchDownStart,
            onTouchUpKeepRecording: model.onVoiceTouchUpKeepRecording,
            onHoldBegan: model.onVoiceHoldBegan,
            onHoldEnded: model.onVoiceHoldEnded,
            onCancelDragChanged: model.onVoiceCancelDragChanged
          )
          .accessibilityLabel(Text(verbatim: model.localizer.text("开始说话")))
        }
      }
      .animation(
        reduceMotion ? .easeOut(duration: 0.15) : .timingCurve(0.32, 0.72, 0.0, 1.0, duration: 0.24),
        value: model.canUndoVoiceInsertion
      )
    }
    .overlay(alignment: model.division == nil ? .center : .leading) {
      if let banner = model.statusBanner, !banner.isEmpty {
        Text(verbatim: model.localizer.text(banner))
          .font(.system(size: 12, weight: .medium))
          .foregroundStyle(.secondary)
          .lineLimit(2)
          .multilineTextAlignment(.center)
          .padding(.horizontal, 10)
          .padding(.vertical, 5)
          .dictusGlassCapsule(interactive: false)
          .frame(maxWidth: 240)
          .allowsHitTesting(false)
          .transition(.opacity)
      }
    }
    .animation(.easeOut(duration: reduceMotion ? 0.15 : 0.16), value: model.statusBanner)
    .padding(.horizontal, 4)
  }

  private var translationSymbolName: String {
    if #available(iOS 18.0, *) {
      return "translate"
    }
    return "globe"
  }

  private var modeMenuCapsule: some View {
    Menu {
      Section(model.localizer.text("润色风格")) {
        ForEach(model.capabilities.availableStyles) { style in
          let title = style.id == "builtin.raw" || style.title == "Raw"
            ? model.localizer.text("原文")
            : style.title
          let isSelected = model.activeMode == .dictation && model.activeStyleID == style.id
          Button {
            model.onSelectStyle(style.id)
          } label: {
            if isSelected {
              if #available(iOS 26.0, *) {
                Text(verbatim: "\(title)  ✓")
              } else {
                Label(title, systemImage: "checkmark")
              }
            } else {
              Text(verbatim: title)
            }
          }
        }
      }

      if model.capabilities.canTranslate && !model.capabilities.translationTargets.isEmpty {
        Section(model.localizer.text("语音翻译")) {
          ForEach(model.capabilities.translationTargets, id: \.self) { lang in
            let display = TranslationLanguageDisplay.displayName(
              for: lang,
              language: model.localizer.language
            )
            let isSelected = model.activeMode == .translation && model.selectedTranslationTarget == lang
            Button {
              model.onSelectTranslationTarget(lang)
            } label: {
              if isSelected {
                if #available(iOS 26.0, *) {
                  Text(verbatim: "\(display)  ✓")
                } else {
                  Label(display, systemImage: "checkmark")
                }
              } else {
                Text(verbatim: display)
              }
            }
          }

          Button {
            model.onOpenTranslationArc()
          } label: {
            Label(model.localizer.text("选择翻译语言…"), systemImage: "globe")
          }
        }
      }
    } label: {
      HStack(spacing: 5) {
        Image(systemName: model.activeMode == .translation ? translationSymbolName : "sparkles")
          .font(.system(size: 12, weight: .semibold))
          .foregroundStyle(
            model.activeMode == .translation
              ? KeyboardThemeColors.voicePrimaryColor
              : .secondary
          )
          .frame(width: 14, alignment: .center)
        Text(verbatim: modePillLabel)
          .font(.system(size: 13, weight: .medium))
          .foregroundStyle(.primary)
          .lineLimit(1)
          .truncationMode(.tail)
          .frame(width: 60, alignment: .center)
        Image(systemName: "chevron.up.chevron.down")
          .font(.system(size: 9, weight: .semibold))
          .foregroundStyle(.secondary)
          .frame(width: 10, alignment: .center)
      }
      .padding(.horizontal, 10)
      .frame(width: 114, height: 36)
      .dictusGlassCapsule()
      .animation(reduceMotion ? nil : .easeOut(duration: 0.16), value: modePillLabel)
      .animation(reduceMotion ? nil : .easeOut(duration: 0.16), value: model.activeMode)
      .frame(minWidth: 114, minHeight: KeyPlaneGeometry.toolbarHeight)
      .contentShape(Rectangle())
    }
    .contentShape(Rectangle())
    .accessibilityIdentifier("keyboardModeMenu")
  }

  private var modePillLabel: String {
    if model.activeMode == .translation {
      return TranslationLanguageDisplay.displayName(
        for: model.selectedTranslationTarget,
        language: model.localizer.language
      )
    }
    if model.activeStyleID == "builtin.raw" {
      return model.localizer.text("原样")
    }
    return model.activeStyleTitle == "Raw"
      ? model.localizer.text("原文")
      : model.activeStyleTitle
  }
}

// MARK: - Expandable Multi-Row Candidate Grid Drawer (Mounted ONLY when Expanded)

/// Natural wrapping row layout for expanded Chinese/English candidates.
/// Measures every word's true intrinsic width (never overflows 3+ char words into neighbors)
/// and distributes remaining row space cleanly with zero Liquid Glass fusion or backdrop corruption.
private struct CandidateFlowLayout: Layout {
  var horizontalSpacing: CGFloat = 7
  var verticalSpacing: CGFloat = 7
  var minItemWidth: CGFloat = 52

  struct Cache {
    var cachedWidth: CGFloat = -1
    var cachedSubviewCount: Int = -1
    var rows: [Row] = []
    var totalHeight: CGFloat = 0
  }

  func makeCache(subviews: Subviews) -> Cache {
    Cache()
  }

  func updateCache(_ cache: inout Cache, subviews: Subviews) {
    cache.cachedWidth = -1
    cache.cachedSubviewCount = -1
    cache.rows.removeAll(keepingCapacity: true)
    cache.totalHeight = 0
  }

  func sizeThatFits(
    proposal: ProposedViewSize,
    subviews: Subviews,
    cache: inout Cache
  ) -> CGSize {
    let maxWidth = proposal.width ?? 360
    guard maxWidth > 0, !subviews.isEmpty else { return .zero }
    let rows = resolvedRows(maxWidth: maxWidth, subviews: subviews, cache: &cache)
    return CGSize(width: maxWidth, height: cache.totalHeight > 0 || rows.isEmpty ? cache.totalHeight : computeHeight(rows))
  }

  func placeSubviews(
    in bounds: CGRect,
    proposal: ProposedViewSize,
    subviews: Subviews,
    cache: inout Cache
  ) {
    guard bounds.width > 0, !subviews.isEmpty else { return }
    let rows = resolvedRows(maxWidth: bounds.width, subviews: subviews, cache: &cache)
    var y = bounds.minY
    for row in rows {
      // Keep natural item widths across every row so appending paginated candidates never
      // retroactively expands or shifts tiles on previously rendered rows under the user's thumb.
      var x = bounds.minX
      for item in row.items {
        let finalWidth = min(bounds.width, item.width)
        subviews[item.index].place(
          at: CGPoint(x: x, y: y),
          proposal: ProposedViewSize(width: finalWidth, height: row.height)
        )
        x += finalWidth + horizontalSpacing
      }
      y += row.height + verticalSpacing
    }
  }

  private func resolvedRows(maxWidth: CGFloat, subviews: Subviews, cache: inout Cache) -> [Row] {
    if abs(cache.cachedWidth - maxWidth) < 0.5 && cache.cachedSubviewCount == subviews.count {
      return cache.rows
    }
    let rows = buildRows(maxWidth: maxWidth, subviews: subviews)
    cache.cachedWidth = maxWidth
    cache.cachedSubviewCount = subviews.count
    cache.rows = rows
    cache.totalHeight = computeHeight(rows)
    return rows
  }

  private func computeHeight(_ rows: [Row]) -> CGFloat {
    rows.reduce(CGFloat(0)) { $0 + $1.height } + CGFloat(max(0, rows.count - 1)) * verticalSpacing
  }

  struct RowItem {
    let index: Int
    let width: CGFloat
    let height: CGFloat
  }

  struct Row {
    var items: [RowItem] = []
    var width: CGFloat = 0
    var height: CGFloat = 0
  }

  private func buildRows(maxWidth: CGFloat, subviews: Subviews) -> [Row] {
    var rows: [Row] = []
    var current = Row()
    for index in subviews.indices {
      let measured = subviews[index].sizeThatFits(.unspecified)
      let itemWidth = min(maxWidth, max(minItemWidth, ceil(measured.width)))
      let itemHeight = max(38, ceil(measured.height))
      let neededWidth = current.items.isEmpty ? itemWidth : current.width + horizontalSpacing + itemWidth

      if !current.items.isEmpty && neededWidth > maxWidth {
        rows.append(current)
        current = Row()
      }
      let nextWidth = current.items.isEmpty ? itemWidth : current.width + horizontalSpacing + itemWidth
      current.items.append(RowItem(index: index, width: itemWidth, height: itemHeight))
      current.width = nextWidth
      current.height = max(current.height, itemHeight)
    }
    if !current.items.isEmpty {
      rows.append(current)
    }
    return rows
  }
}

private struct CandidateTileButtonStyle: ButtonStyle {
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  func makeBody(configuration: Configuration) -> some View {
    let restingFill = colorScheme == .dark
      ? Color.white.opacity(0.14)
      : Color.white.opacity(0.84)
    let pressedFill = colorScheme == .dark
      ? Color.white.opacity(0.24)
      : Color(red: 220 / 255, green: 224 / 255, blue: 232 / 255)
    let borderStroke = colorScheme == .dark
      ? Color.white.opacity(0.10)
      : Color.black.opacity(0.06)

    configuration.label
      .background {
        RoundedRectangle(cornerRadius: 10, style: .continuous)
          .fill(configuration.isPressed ? pressedFill : restingFill)
      }
      .overlay {
        RoundedRectangle(cornerRadius: 10, style: .continuous)
          .strokeBorder(borderStroke, lineWidth: 0.5)
      }
      .scaleEffect(configuration.isPressed && !reduceMotion ? 0.96 : 1.0)
      .animation(.easeOut(duration: reduceMotion ? 0.12 : 0.12), value: configuration.isPressed)
  }
}

struct KeyboardCandidateDrawerView: View {
  @ObservedObject var model: KeyboardChromeModel
  @Environment(\.colorScheme) private var colorScheme

  var body: some View {
    VStack(spacing: 0) {
      Rectangle()
        .fill(colorScheme == .dark ? Color.white.opacity(0.12) : Color.black.opacity(0.08))
        .frame(height: 0.5)

      ScrollView(.vertical, showsIndicators: true) {
        CandidateFlowLayout(horizontalSpacing: 7, verticalSpacing: 7, minItemWidth: 60) {
          ForEach(Array(model.candidates.enumerated()), id: \.offset) { index, candidate in
            Button {
              model.onSelectCandidate(index)
            } label: {
              ZStack {
                Text(verbatim: candidate)
                  .font(.system(size: 18, weight: .semibold))
                  .lineLimit(1)
                  .fixedSize(horizontal: true, vertical: false)
                  .hidden()
                  .accessibilityHidden(true)
                Text(verbatim: candidate)
                  .font(.system(size: 18, weight: index == 0 ? .semibold : .regular))
                  .foregroundStyle(.primary)
                  .lineLimit(1)
                  .fixedSize(horizontal: true, vertical: false)
              }
              .padding(.horizontal, 14)
              .frame(minHeight: 44)
              .frame(maxWidth: .infinity)
              .contentShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
            }
            .buttonStyle(CandidateTileButtonStyle())
            .onAppear {
              if model.hasMoreCandidates && index >= model.candidates.count - 6 {
                model.onLoadMoreCandidates()
              }
            }
          }
        }
        .padding(.horizontal, 10)
        .padding(.top, 8)
        .padding(.bottom, 12)
      }
      .disableCompactScrollEdgeBlur()
      .clipped()
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
  }
}
