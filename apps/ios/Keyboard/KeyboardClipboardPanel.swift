import Combine
import OpenLessShared
import SwiftUI
import UIKit

@MainActor
final class KeyboardClipboardPanelModel: ObservableObject {
  enum Page: Equatable {
    case list
    case preview(KeyboardClipboardItem)
    case confirmClear
  }

  @Published var history = KeyboardClipboardHistory() {
    didSet {
      orderedItems = history.orderedItems()
    }
  }
  @Published private(set) var orderedItems: [KeyboardClipboardItem] = []
  @Published var currentSystemText: String?
  @Published var page: Page = .list
  @Published var feedback: String?

  var onClose: () -> Void = {}
  var onImport: ([String]) -> Void = { _ in }
  var onInsert: (KeyboardClipboardItem) -> Void = { _ in }
  var onTogglePin: (UUID) -> Void = { _ in }
  var onDelete: (UUID) -> Void = { _ in }
  var onClearHistory: (Bool) -> Void = { _ in }

  func reset() {
    page = .list
    feedback = nil
  }
}

/// Clean full-height local App Group clipboard history panel (zero overlapping inline search bar).
struct KeyboardClipboardPanel: View {
  @ObservedObject var model: KeyboardClipboardPanelModel
  let localizer: InterfaceLocalizer
  @Namespace private var cardMorphNS
  @State private var previewControlsVisible = false
  @AccessibilityFocusState private var backButtonFocused: Bool
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var pageTransition: AnyTransition {
    if reduceMotion {
      return .opacity
    }
    return .opacity
  }

  private var panelTransitionAnimation: Animation {
    reduceMotion
      ? .easeOut(duration: 0.15)
      : .timingCurve(0.32, 0.72, 0.0, 1.0, duration: 0.40)
  }

  var body: some View {
    VStack(spacing: 6) {
      header
      ZStack {
        switch model.page {
        case .list:
          historyList
            .transition(.opacity)
        case .preview(let item):
          previewView(item)
            .transition(pageTransition)
        case .confirmClear:
          clearConfirmationView
            .transition(
              reduceMotion
                ? .opacity
                : .scale(scale: 0.94, anchor: .topTrailing).combined(with: .opacity)
            )
        }
      }
      .frame(maxWidth: .infinity, maxHeight: .infinity)
      .clipped()
    }
    .padding(.horizontal, 10)
    .padding(.top, 6)
    .padding(.bottom, 6)
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    .overlay(alignment: .bottom) {
      if let feedback = model.feedback {
        Text(verbatim: localizer.text(feedback))
          .font(.caption.weight(.medium))
          .foregroundStyle(.primary)
          .lineLimit(1)
          .padding(.horizontal, 12)
          .padding(.vertical, 6)
          .dictusGlassCapsule(interactive: false)
          .padding(.bottom, 10)
          .allowsHitTesting(false)
          .transition(.opacity)
      }
    }
    .animation(panelTransitionAnimation, value: model.page)
    .animation(.easeOut(duration: reduceMotion ? 0.15 : 0.16), value: model.feedback)
    .onChange(of: model.page) { nextPage in
      switch nextPage {
      case .preview:
        previewControlsVisible = reduceMotion
        if !reduceMotion {
          withAnimation(.easeOut(duration: 0.16).delay(0.18)) {
            previewControlsVisible = true
          }
        }
        backButtonFocused = true
      case .confirmClear:
        previewControlsVisible = false
        backButtonFocused = true
      case .list:
        previewControlsVisible = false
      }
    }
    .environment(\.locale, localizer.language.locale)
  }

  private var header: some View {
    HStack(spacing: 4) {
      ZStack {
        if model.page == .list {
          iconButton(
            systemName: "xmark",
            accessibilityLabel: localizer.text("关闭"),
            identifier: "keyboardClipboardClose",
            action: model.onClose
          )
          .transition(.opacity.combined(with: .scale(scale: reduceMotion ? 1 : 0.88)))
        } else {
          iconButton(
            systemName: "chevron.backward",
            accessibilityLabel: localizer.text("返回"),
            identifier: "keyboardClipboardBack"
          ) {
            withAnimation(panelTransitionAnimation) {
              model.page = .list
            }
          }
          .accessibilityFocused($backButtonFocused)
          .transition(.opacity.combined(with: .scale(scale: reduceMotion ? 1 : 0.88)))
        }
      }
      .frame(width: 42, height: 42)

      Text(verbatim: localizer.text("系统剪贴板"))
        .font(.subheadline.weight(.semibold))
        .lineLimit(1)
        .accessibilityAddTraits(.isHeader)

      Spacer(minLength: 4)

      if model.page == .list {
        PasteButton(payloadType: String.self) { items in
          model.onImport(items)
        }
        .labelStyle(.iconOnly)
        .buttonBorderShape(.capsule)
        .tint(KeyboardThemeColors.voicePrimaryColor)
        .frame(minWidth: 42, minHeight: 42)
        .contentShape(Rectangle())
        .accessibilityLabel(Text(verbatim: localizer.text("保存当前剪贴板")))
        .accessibilityIdentifier("keyboardClipboardImport")

        Menu {
          Button(role: .destructive) {
            model.feedback = nil
            model.page = .confirmClear
          } label: {
            Label(localizer.text("清空剪贴板历史"), systemImage: "trash")
          }
          .disabled(model.history.items.isEmpty)
        } label: {
          Image(systemName: "ellipsis")
            .font(.system(size: 14, weight: .semibold))
            .foregroundStyle(.primary)
            .frame(width: 34, height: 34)
            .dictusGlassCapsule(interactive: true)
            .frame(width: 42, height: 42)
            .contentShape(Rectangle())
        }
        .accessibilityLabel(Text(verbatim: localizer.text("更多操作")))
      }
    }
    .frame(height: 42)
  }

  private var historyList: some View {
    let items = model.orderedItems
    return Group {
      if items.isEmpty {
        VStack(spacing: 4) {
          Spacer(minLength: 6)
          Text(verbatim: localizer.text("当前系统剪贴板为空"))
            .font(.subheadline)
            .foregroundStyle(.secondary)
          Text(verbatim: localizer.text("打开此处会自动读取系统剪贴板并保留历史记录"))
            .font(.caption)
            .foregroundStyle(.tertiary)
          Spacer(minLength: 6)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
      } else {
        ScrollView(.vertical, showsIndicators: true) {
          LazyVStack(spacing: 6) {
            ForEach(items) { item in
              clipboardRow(item)
                .transition(.opacity)
            }
          }
          .padding(.vertical, 2)
          .animation(
            reduceMotion ? .easeOut(duration: 0.15) : .easeInOut(duration: 0.28),
            value: items.map(\.id)
          )
        }
      }
    }
  }

  private func clipboardRow(_ item: KeyboardClipboardItem) -> some View {
    HStack(spacing: 6) {
      Button {
        model.onInsert(item)
      } label: {
        let isCurrentSystem: Bool = {
          guard let sys = model.currentSystemText else { return false }
          return sys == item.text.trimmingCharacters(in: .whitespacesAndNewlines)
        }()
        HStack(spacing: 8) {
          // Fixed 14pt leading status indicator column so pin/current badge changes never reflow text.
          ZStack {
            if item.isPinned {
              Image(systemName: "pin.fill")
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(KeyboardThemeColors.voicePrimaryColor)
            } else if isCurrentSystem {
              Circle()
                .fill(KeyboardThemeColors.voicePrimaryColor)
                .frame(width: 7, height: 7)
                .accessibilityLabel(Text(verbatim: localizer.text("当前")))
            }
          }
          .frame(width: 14, height: 14)

          Text(verbatim: item.text)
            .font(.subheadline)
            .foregroundStyle(.primary)
            .lineLimit(2)
            .multilineTextAlignment(.leading)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.vertical, 8)
        .padding(.leading, 10)
        .padding(.trailing, 4)
        .contentShape(Rectangle())
      }
      .buttonStyle(DictusFlatPressButtonStyle(pressedScale: 0.985, pressedOpacity: 0.78))

      HStack(spacing: 2) {
        Button {
          withAnimation(panelTransitionAnimation) {
            model.page = .preview(item)
          }
        } label: {
          Image(systemName: "eye")
            .font(.system(size: 13, weight: .medium))
            .foregroundStyle(.secondary)
            .frame(width: 32, height: 32)
            .background(
              Circle()
                .fill(colorScheme == .dark ? Color.white.opacity(0.10) : Color.black.opacity(0.05))
            )
            .frame(width: 42, height: 42)
            .contentShape(Rectangle())
        }
        .buttonStyle(DictusFlatPressButtonStyle(pressedScale: 0.90))
        .accessibilityLabel(Text(verbatim: localizer.text("预览")))

        Button {
          model.onDelete(item.id)
        } label: {
          Image(systemName: "trash")
            .font(.system(size: 13, weight: .medium))
            .foregroundStyle(.secondary)
            .frame(width: 32, height: 32)
            .background(
              Circle()
                .fill(colorScheme == .dark ? Color.white.opacity(0.10) : Color.black.opacity(0.05))
            )
            .frame(width: 42, height: 42)
            .contentShape(Rectangle())
        }
        .buttonStyle(DictusFlatPressButtonStyle(pressedScale: 0.90))
        .accessibilityLabel(Text(verbatim: localizer.text("删除")))
      }
    }
    .padding(.trailing, 4)
    .background {
      if reduceMotion {
        RoundedRectangle(cornerRadius: 14, style: .continuous)
          .fill(colorScheme == .dark ? Color(white: 0.16) : Color(white: 0.98))
      } else {
        RoundedRectangle(cornerRadius: 14, style: .continuous)
          .fill(colorScheme == .dark ? Color(white: 0.16) : Color(white: 0.98))
          .matchedGeometryEffect(id: "clip-card-\(item.id)", in: cardMorphNS)
      }
    }
    .overlay {
      RoundedRectangle(cornerRadius: 14, style: .continuous)
        .strokeBorder(
          colorScheme == .dark ? Color.white.opacity(0.10) : Color.black.opacity(0.06),
          lineWidth: 0.5
        )
    }
  }

  private func previewView(_ item: KeyboardClipboardItem) -> some View {
    VStack(spacing: 8) {
      ScrollView(.vertical, showsIndicators: true) {
        Text(verbatim: item.text)
          .font(.body)
          .foregroundStyle(.primary)
          .frame(maxWidth: .infinity, alignment: .leading)
          .padding(12)
      }
      // Strictly opaque surface matched to the tapped list card's geometry so the card expands smoothly into preview.
      .background {
        if reduceMotion {
          RoundedRectangle(cornerRadius: 14, style: .continuous)
            .fill(colorScheme == .dark ? Color(white: 0.16) : Color(white: 0.98))
        } else {
          RoundedRectangle(cornerRadius: 14, style: .continuous)
            .fill(colorScheme == .dark ? Color(white: 0.16) : Color(white: 0.98))
            .matchedGeometryEffect(id: "clip-card-\(item.id)", in: cardMorphNS)
        }
      }
      .overlay {
        RoundedRectangle(cornerRadius: 14, style: .continuous)
          .strokeBorder(
            colorScheme == .dark ? Color.white.opacity(0.10) : Color.black.opacity(0.06),
            lineWidth: 0.5
          )
      }
      .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))

      DictusGlassGroup(spacing: 8) {
        HStack(spacing: 8) {
          Button {
            model.onTogglePin(item.id)
            if let updated = model.history.items.first(where: { $0.id == item.id }) {
              model.page = .preview(updated)
            }
          } label: {
            // Reserve max width across Pin/Unpin (置顶/取消置顶) so Delete never shifts under the thumb.
            ZStack {
              Label(localizer.text("取消置顶"), systemImage: "pin.slash")
                .font(.subheadline.weight(.medium))
                .hidden()
                .accessibilityHidden(true)

              Label(
                localizer.text(item.isPinned ? "取消置顶" : "置顶"),
                systemImage: item.isPinned ? "pin.slash" : "pin"
              )
              .font(.subheadline.weight(.medium))
            }
            .padding(.horizontal, 12)
            .frame(height: 36)
            .contentShape(Capsule())
            .dictusGlassCapsule(interactive: true)
          }
          .buttonStyle(DictusFlatPressButtonStyle())

          Button(role: .destructive) {
            model.onDelete(item.id)
            withAnimation(panelTransitionAnimation) {
              model.page = .list
            }
          } label: {
            Label(localizer.text("删除"), systemImage: "trash")
              .font(.subheadline.weight(.medium))
              .foregroundStyle(
                colorScheme == .dark
                  ? Color(hexRGB: 0xFCA5A5)
                  : Color(hexRGB: 0xDC2626)
              )
              .padding(.horizontal, 12)
              .frame(height: 36)
              .contentShape(Capsule())
              .dictusGlassCapsule(tint: KeyboardThemeColors.recordingRedColor, interactive: true)
          }
          .buttonStyle(DictusFlatPressButtonStyle())

          Spacer()

          Button {
            model.onInsert(item)
            model.page = .list
          } label: {
            Text(verbatim: localizer.text("插入"))
              .font(.subheadline.weight(.semibold))
              .foregroundStyle(.white)
              .padding(.horizontal, 16)
              .frame(height: 36)
              .contentShape(Capsule())
              .dictusGlassProminentCapsule(tint: KeyboardThemeColors.voicePrimaryColor, interactive: true)
          }
          .buttonStyle(DictusFlatPressButtonStyle())
        }
      }
      .opacity(previewControlsVisible || reduceMotion ? 1 : 0)
      .offset(y: previewControlsVisible || reduceMotion ? 0 : 6)
    }
  }

  private var clearConfirmationView: some View {
    VStack(spacing: 12) {
      Spacer(minLength: 4)
      Text(verbatim: localizer.text("确定清空本地剪贴板历史？"))
        .font(.subheadline.weight(.semibold))
        .multilineTextAlignment(.center)
      Text(verbatim: localizer.text("仅清空本机剪贴板记录，不影响系统剪贴板。"))
        .font(.caption)
        .foregroundStyle(.secondary)
        .multilineTextAlignment(.center)
      DictusGlassGroup(spacing: 10) {
        HStack(spacing: 10) {
          Button {
            model.page = .list
          } label: {
            Text(verbatim: localizer.text("取消"))
              .font(.subheadline.weight(.medium))
              .padding(.horizontal, 16)
              .frame(height: 36)
              .contentShape(Capsule())
              .dictusGlassCapsule(interactive: true)
          }
          .buttonStyle(DictusFlatPressButtonStyle())

          Button(role: .destructive) {
            model.onClearHistory(false)
            model.page = .list
          } label: {
            Text(verbatim: localizer.text("全部清空"))
              .font(.subheadline.weight(.semibold))
              .foregroundStyle(.white)
              .padding(.horizontal, 16)
              .frame(height: 36)
              .contentShape(Capsule())
              .dictusGlassProminentCapsule(tint: KeyboardThemeColors.recordingRedColor, interactive: true)
          }
          .buttonStyle(DictusFlatPressButtonStyle())
        }
      }
      Spacer(minLength: 4)
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
  }

  private func iconButton(
    systemName: String,
    accessibilityLabel: String,
    identifier: String,
    action: @escaping () -> Void
  ) -> some View {
    Button(action: action) {
      Image(systemName: systemName)
        .font(.system(size: 14, weight: .semibold))
        .foregroundStyle(.primary)
        .frame(width: 34, height: 34)
        .dictusGlassCapsule(interactive: true)
        .frame(width: 42, height: 42)
        .contentShape(Rectangle())
    }
    .buttonStyle(DictusFlatPressButtonStyle(pressedScale: 0.92))
    .accessibilityLabel(Text(verbatim: accessibilityLabel))
    .accessibilityIdentifier(identifier)
  }
}
