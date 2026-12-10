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

@MainActor
final class KeyboardChromeModel: ObservableObject {
  @Published var preedit: String = ""
  @Published var candidates: [String] = []
  @Published var hasMoreCandidates: Bool = false
  @Published var isCandidateDrawerExpanded: Bool = false

  @Published var voicePhase: VoicePhase = .idle
  @Published var audioLevel: Float = 0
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

  var onSelectCandidate: (Int) -> Void = { _ in }
  var onToggleCandidateDrawer: () -> Void = {}
  var onLoadMoreCandidates: () -> Void = {}
  var onOpenClipboard: () -> Void = {}
  var onUndoVoiceInsertion: () -> Void = {}
  var onSelectStyle: (String) -> Void = { _ in }
  var onSelectTranslationTarget: (String) -> Void = { _ in }
  var onOpenTranslationArc: () -> Void = {}
  var onVoiceTap: () -> Void = {}
  var onVoiceHoldBegan: () -> Void = {}
  var onVoiceHoldEnded: (Bool) -> Void = { _ in }
  var onVoiceCancel: () -> Void = {}
  var onVoiceConfirm: () -> Void = {}

  var showsCandidates: Bool {
    !voicePhase.isBusy && (!preedit.isEmpty || !candidates.isEmpty)
  }
}

// MARK: - Fixed 52pt Top Toolbar (Strictly Never Overlaps UIKit Key Plane)

struct DictusToolbarView: View {
  @ObservedObject var model: KeyboardChromeModel

  var body: some View {
    Group {
      if model.voicePhase.isBusy {
        DictusRecordingOverlayView(
          phase: model.voicePhase,
          level: model.audioLevel,
          elapsedSeconds: model.elapsedSeconds,
          partialText: model.partialText.isEmpty ? nil : model.partialText,
          localizer: model.localizer,
          onCancel: model.onVoiceCancel,
          onConfirm: model.onVoiceConfirm
        )
      } else if model.showsCandidates {
        candidateStrip
      } else {
        idleToolbar
      }
    }
    .frame(maxWidth: .infinity)
    .frame(height: KeyPlaneGeometry.toolbarHeight)
    .environment(\.locale, model.localizer.language.locale)
  }

  // MARK: - Candidate Strip (Zero Wrapping / Zero Accidental Tap on Scroll)

  private var candidateStrip: some View {
    HStack(spacing: 4) {
      if !model.preedit.isEmpty {
        Text(verbatim: model.preedit)
          .font(.system(size: 13, weight: .medium))
          .foregroundStyle(KeyboardThemeColors.voicePrimaryColor)
          .lineLimit(1)
          .fixedSize(horizontal: true, vertical: false)
          .padding(.horizontal, 8)
          .frame(height: 28)
          .dictusGlassCapsule()
      }

      ScrollView(.horizontal, showsIndicators: false) {
        LazyHStack(spacing: 0) {
          ForEach(Array(model.candidates.enumerated()), id: \.offset) { index, candidate in
            Button {
              model.onSelectCandidate(index)
            } label: {
              Text(verbatim: candidate)
                .font(.system(size: 18, weight: index == 0 ? .semibold : .regular))
                .foregroundStyle(.primary)
                .lineLimit(1)
                .fixedSize(horizontal: true, vertical: false)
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
            .buttonStyle(.plain)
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

      Button(action: model.onToggleCandidateDrawer) {
        Image(systemName: model.isCandidateDrawerExpanded ? "chevron.up" : "chevron.down")
          .font(.system(size: 14, weight: .semibold))
          .foregroundStyle(.primary)
          .frame(width: 36, height: 36)
          .dictusGlassCapsule()
          .frame(minWidth: 48, minHeight: KeyPlaneGeometry.toolbarHeight)
          .contentShape(Rectangle())
      }
      .buttonStyle(.plain)
      .accessibilityLabel(Text(verbatim: model.localizer.text(model.isCandidateDrawerExpanded ? "收起候选词" : "展开候选词")))
      .accessibilityIdentifier("keyboardCandidateDrawerToggle")
    }
    .padding(.leading, 8)
    .padding(.trailing, 2)
  }

  // MARK: - Idle Toolbar (52pt Fixed Height)

  private var idleToolbar: some View {
    DictusGlassGroup(spacing: 8) {
      HStack(spacing: 4) {
        if model.canShowClipboard {
          Button(action: model.onOpenClipboard) {
            Image(systemName: "doc.on.clipboard")
              .font(.system(size: 15, weight: .medium))
              .foregroundStyle(.primary)
              .frame(width: 36, height: 36)
              .dictusGlassCapsule()
              .frame(minWidth: 48, minHeight: KeyPlaneGeometry.toolbarHeight)
              .contentShape(Rectangle())
          }
          .buttonStyle(.plain)
          .accessibilityLabel(Text(verbatim: model.localizer.text("剪贴板历史")))
          .accessibilityIdentifier("keyboardClipboardButton")
        }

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
          .buttonStyle(.plain)
          .accessibilityIdentifier("keyboardVoiceUndoButton")
        }

        if let banner = model.statusBanner, !banner.isEmpty {
          Text(verbatim: model.localizer.text(banner))
            .font(.system(size: 12, weight: .medium))
            .foregroundStyle(.secondary)
            .lineLimit(1)
            .truncationMode(.tail)
        }

        Spacer(minLength: 4)

        modeMenuCapsule

        if model.voiceButtonPlacement == .toolbar {
          DictusVoiceCapsuleButton(
            phase: model.voicePhase,
            isEnabled: model.hasFullAccess,
            onTap: model.onVoiceTap,
            onHoldBegan: model.onVoiceHoldBegan,
            onHoldEnded: model.onVoiceHoldEnded
          )
          .accessibilityLabel(Text(verbatim: model.localizer.text("开始说话")))
        }
      }
    }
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
        Text(verbatim: modePillLabel)
          .font(.system(size: 13, weight: .medium))
          .foregroundStyle(.primary)
          .lineLimit(1)
          .fixedSize(horizontal: true, vertical: false)
        Image(systemName: "chevron.up.chevron.down")
          .font(.system(size: 9, weight: .semibold))
          .foregroundStyle(.secondary)
      }
      .padding(.horizontal, 11)
      .frame(height: 36)
      .dictusGlassCapsule()
      .frame(minWidth: 48, minHeight: KeyPlaneGeometry.toolbarHeight)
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

  func sizeThatFits(
    proposal: ProposedViewSize,
    subviews: Subviews,
    cache: inout ()
  ) -> CGSize {
    let maxWidth = proposal.width ?? 360
    guard maxWidth > 0, !subviews.isEmpty else { return .zero }
    let rows = buildRows(maxWidth: maxWidth, subviews: subviews)
    let totalHeight = rows.reduce(CGFloat(0)) { acc, row in
      acc + row.height
    } + CGFloat(max(0, rows.count - 1)) * verticalSpacing
    return CGSize(width: maxWidth, height: totalHeight)
  }

  func placeSubviews(
    in bounds: CGRect,
    proposal: ProposedViewSize,
    subviews: Subviews,
    cache: inout ()
  ) {
    guard bounds.width > 0, !subviews.isEmpty else { return }
    let rows = buildRows(maxWidth: bounds.width, subviews: subviews)
    var y = bounds.minY
    for (rowIndex, row) in rows.enumerated() {
      let totalSpacing = horizontalSpacing * CGFloat(max(0, row.items.count - 1))
      let naturalRowWidth = row.items.reduce(CGFloat(0)) { $0 + $1.width } + totalSpacing
      // Distribute leftover row width evenly on full/wrapped rows so edges stay aligned like native iOS Pinyin;
      // keep the last incomplete row naturally left-aligned if it only has 1-2 short items.
      let isLastRow = rowIndex == rows.count - 1
      let extraPerItem: CGFloat = (!isLastRow || naturalRowWidth > bounds.width * 0.68)
        ? max(0, (bounds.width - naturalRowWidth) / CGFloat(row.items.count))
        : 0

      var x = bounds.minX
      for item in row.items {
        let finalWidth = min(bounds.width, item.width + extraPerItem)
        subviews[item.index].place(
          at: CGPoint(x: x, y: y),
          proposal: ProposedViewSize(width: finalWidth, height: row.height)
        )
        x += finalWidth + horizontalSpacing
      }
      y += row.height + verticalSpacing
    }
  }

  private struct RowItem {
    let index: Int
    let width: CGFloat
    let height: CGFloat
  }

  private struct Row {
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
      .scaleEffect(configuration.isPressed ? 0.96 : 1.0)
      .animation(.easeOut(duration: 0.12), value: configuration.isPressed)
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
              Text(verbatim: candidate)
                .font(.system(size: 18, weight: index == 0 ? .semibold : .regular))
                .foregroundStyle(.primary)
                .lineLimit(1)
                .fixedSize(horizontal: true, vertical: false)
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
