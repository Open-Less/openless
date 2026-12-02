import SwiftUI

enum PrimaryTab: Int, CaseIterable, Identifiable {
  case home = 0
  case vocab = 1
  case styles = 2
  case settings = 3

  var id: Int { rawValue }

  var title: String {
    switch self {
    case .home: "概览"
    case .vocab: "词典"
    case .styles: "风格"
    case .settings: "设置"
    }
  }

  var symbol: String {
    switch self {
    case .home: "chart.bar.xaxis"
    case .vocab: "book.closed"
    case .styles: "sparkles"
    case .settings: "slider.horizontal.3"
    }
  }
}

enum FABAction: String, Identifiable {
  case market
  case translation
  case history
  case addWord
  case importStyle

  var id: String { rawValue }

  var title: String {
    switch self {
    case .market: "风格市场"
    case .translation: "翻译"
    case .history: "历史"
    case .addWord: "添加新词"
    case .importStyle: "导入风格包"
    }
  }

  var symbol: String {
    switch self {
    case .market: "square.grid.2x2"
    case .translation: "character.bubble"
    case .history: "clock"
    case .addWord: "plus"
    case .importStyle: "square.and.arrow.down"
    }
  }
}

/// 4+1 Floating Liquid Glass Bottom Dock + Standalone `+` Metaball Flyout Menu.
/// Matches `DESIGN_SPEC.navV2`:
/// - Left 4-item capsule: `[概览 | 词典 | 风格 | 设置]` (56pt height, 4pt inner padding, >= 72.8×48pt targets)
/// - Right 56×56pt circular `+` button: rotates 45° to `×`, expands Liquid Glass flyout inside shared `GlassEffectContainer`.
struct ProductDock: View {
  @Binding var selectedTab: PrimaryTab
  @Binding var fabOpen: Bool
  let onFABAction: (FABAction) -> Void

  @Namespace private var dockNS
  @Namespace private var fabNS
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.colorScheme) private var colorScheme

  private var contextualAction: FABAction? {
    switch selectedTab {
    case .vocab: .addWord
    case .styles: .importStyle
    case .home, .settings: nil
    }
  }

  private var menuItems: [FABAction] {
    var list: [FABAction] = []
    if let ctx = contextualAction {
      list.append(ctx)
    }
    list.append(contentsOf: [.market, .translation, .history])
    return list
  }

  var body: some View {
    ZStack(alignment: .bottomTrailing) {
      if fabOpen {
        Color.black.opacity(colorScheme == .dark ? 0.36 : 0.14)
          .ignoresSafeArea()
          .transition(.opacity)
          .onTapGesture {
            closeFAB()
          }
      }

      VStack(alignment: .trailing, spacing: 12) {
        LiquidGlassGroup(spacing: 16) {
          VStack(alignment: .trailing, spacing: 12) {
            if fabOpen {
              fabFlyoutMenu
                .liquidGlassID("fab-menu", in: fabNS)
                .transition(.scale(scale: 0.35, anchor: .bottomTrailing).combined(with: .opacity))
            }

            HStack(spacing: 12) {
              primaryCapsule
              fabButton
                .liquidGlassID("fab-trigger", in: fabNS)
            }
          }
        }
      }
      .padding(.horizontal, 14)
      .padding(.bottom, 8)
    }
    .animation(
      AppDesign.Motion.resolve(fabOpen ? AppDesign.Motion.menuOpen : AppDesign.Motion.menuClose, reduceMotion: reduceMotion),
      value: fabOpen
    )
  }

  private var primaryCapsule: some View {
    HStack(spacing: 2) {
      ForEach(PrimaryTab.allCases) { tab in
        let isSelected = selectedTab == tab
        Button {
          AppHaptics.selection()
          if fabOpen { fabOpen = false }
          withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
            selectedTab = tab
          }
        } label: {
          VStack(spacing: 3) {
            Image(systemName: tab.symbol)
              .font(.system(size: 18, weight: isSelected ? .semibold : .medium))
            Text(tab.title)
              .font(.system(size: 10.5, weight: isSelected ? .semibold : .medium))
              .lineLimit(1)
              .minimumScaleFactor(0.85)
          }
          .foregroundStyle(isSelected ? AppDesign.accent : AppDesign.inkSecondary)
          .frame(maxWidth: .infinity)
          .frame(height: 48)
          .background {
            if isSelected {
              Capsule()
                .fill(
                  colorScheme == .dark
                    ? Color.white.opacity(0.14)
                    : Color(red: 120 / 255, green: 120 / 255, blue: 128 / 255).opacity(0.14)
                )
                .matchedGeometryEffect(id: "dock-selection-pill", in: dockNS)
            }
          }
          .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(tab.title)
        .accessibilityAddTraits(isSelected ? [.isSelected] : [])
      }
    }
    .padding(4)
    .frame(height: 56)
    .liquidGlassCapsule(interactive: true)
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("primaryDock")
  }

  private var fabButton: some View {
    Button {
      AppHaptics.impact(.light)
      withAnimation(AppDesign.Motion.resolve(fabOpen ? AppDesign.Motion.menuClose : AppDesign.Motion.menuOpen, reduceMotion: reduceMotion)) {
        fabOpen.toggle()
      }
    } label: {
      Image(systemName: "plus")
        .font(.system(size: 22, weight: .semibold))
        .foregroundStyle(fabOpen ? AppDesign.ink : AppDesign.accent)
        .rotationEffect(.degrees(fabOpen ? 45 : 0))
        .frame(width: 56, height: 56)
        .contentShape(Circle())
    }
    .buttonStyle(.plain)
    .liquidGlassCircle(interactive: true)
    .accessibilityLabel(fabOpen ? "关闭快捷菜单" : "打开快捷菜单")
    .accessibilityIdentifier("dockFAB")
  }

  private var fabFlyoutMenu: some View {
    VStack(spacing: 2) {
      ForEach(Array(menuItems.enumerated()), id: \.element.id) { index, item in
        if index == 1 && contextualAction != nil {
          Rectangle()
            .fill(AppDesign.separator.opacity(0.4))
            .frame(height: 0.5)
            .padding(.horizontal, 14)
            .padding(.vertical, 4)
        }
        Button {
          AppHaptics.selection()
          closeFAB()
          onFABAction(item)
        } label: {
          HStack(spacing: 12) {
            Image(systemName: item.symbol)
              .font(.system(size: 16, weight: .semibold))
              .foregroundStyle(index == 0 && contextualAction != nil ? AppDesign.accent : AppDesign.ink)
              .frame(width: 22)
            Text(item.title)
              .font(.callout.weight(.medium))
              .foregroundStyle(AppDesign.ink)
            Spacer(minLength: 16)
          }
          .padding(.horizontal, 16)
          .frame(height: 48)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
      }
    }
    .padding(.vertical, 6)
    .frame(width: 204)
    .liquidGlass(in: RoundedRectangle(cornerRadius: 26, style: .continuous), interactive: true)
  }

  private func closeFAB() {
    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.menuClose, reduceMotion: reduceMotion)) {
      fabOpen = false
    }
  }
}

/// Contextual floating bottom bar replacing the 4+1 Dock during multi-select mode (Vocabulary).
struct SelectionActionDockBar: View {
  let selectedCount: Int
  let onDelete: () -> Void

  var body: some View {
    HStack(spacing: 12) {
      Text("已选 \(selectedCount) 项")
        .font(.subheadline.weight(.semibold))
        .foregroundStyle(AppDesign.ink)
        .padding(.leading, 8)
      Spacer()
      Button {
        AppHaptics.impact(.medium)
        onDelete()
      } label: {
        HStack(spacing: 6) {
          Image(systemName: "trash")
            .font(.system(size: 15, weight: .semibold))
          Text("删除所选")
            .font(.subheadline.weight(.semibold))
        }
        .foregroundStyle(.white)
        .padding(.horizontal, 18)
        .frame(height: 44)
        .background(Capsule().fill(selectedCount > 0 ? AppDesign.danger : AppDesign.inkTertiary))
      }
      .buttonStyle(.plain)
      .disabled(selectedCount == 0)
    }
    .padding(.horizontal, 12)
    .frame(height: 56)
    .liquidGlassCapsule(interactive: true)
    .padding(.horizontal, 14)
    .padding(.bottom, 8)
  }
}
