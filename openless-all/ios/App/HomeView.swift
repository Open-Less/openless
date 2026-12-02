import SwiftUI
import OpenLessShared

struct HomeView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var router: AppRouter
  @ObservedObject var library: ProductLibrary

  @Environment(\.dynamicTypeSize) private var typeSize
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var slide = 0

  private let slides: [(title: LocalizedStringKey, subtitle: LocalizedStringKey)] = [
    ("按住说话，松手即写", "在任意应用唤起键盘，自动识别并整理为自然表达"),
    ("按场景切换表达风格", "口语精简、正式书信与技术文档一键切换"),
    ("端到端加密云同步", "个人词典与自定义风格在多设备间安全流转"),
  ]

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 12) {
        hero

        if controller.keyboardExtensionStatus?.hasFullAccess != true {
          FlatEmptyStateView(
            icon: "lock",
            title: "未开启键盘完全访问，无法与主端同步语音和词典",
            actionTitle: "前往开启", action: { router.push(.keyboardInstallation) }, compact: true
          )
            .flatCard(padding: 0)
        }

        if library.hasLoaded && library.history.isEmpty && library.activity.isEmpty {
          FlatEmptyStateView(icon: "chart.bar.xaxis", title: "还没有输入数据", actionTitle: "开始使用",
                             action: { router.push(.keyboardInstallation) }, compact: true)
          .flatCard(padding: 0)
        } else if library.hasLoaded {
          OverviewSummaryCard(history: library.history, activity: library.activity) { router.push(.history) }
        } else if library.loading {
          ProgressView().frame(maxWidth: .infinity, minHeight: 82)
        }

        shortcuts
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.top, 4)
      .padding(.bottom, AppDesign.Space.dockClearance)
    }
    .softScrollEdges()
    .refreshable { await library.refresh() }
    .appTopBar { brand }
  }

  private var brand: some View {
    HStack(spacing: 10) {
      OpenLessBrandMark(size: 32)
      Text(verbatim: "OpenLess")
        .font(.title2.bold())
        .tracking(-0.5)
    }
    .frame(maxWidth: .infinity, minHeight: 48, alignment: .leading)
    .padding(.horizontal, 18)
    .foregroundStyle(AppDesign.ink)
    .accessibilityElement(children: .combine)
    .accessibilityAddTraits(.isHeader)
  }

  private var activeStyleTitle: String {
    guard let caps = controller.keyboardVoiceCapabilities,
          let activeID = caps.activeStyleID,
          let option = (caps.styleCatalog ?? caps.styles).first(where: { $0.id == activeID }) else {
      return "原文"
    }
    return option.title
  }

  private var hero: some View {
    VStack(spacing: 0) {
      HeroArtwork(
        slide: slide,
        preferences: controller.preferences,
        interfaceLanguage: controller.interfacePreferences.language,
        activeStyleTitle: activeStyleTitle
      )
        .frame(maxWidth: .infinity)
        .frame(height: 224, alignment: .top)
        .background { HeroSky(slide: slide) }
        .clipped()
        .contentShape(Rectangle())
        .onTapGesture { selectSlide((slide + 1) % slides.count) }
        .accessibilityHidden(true)

      let layout = typeSize.isAccessibilitySize
        ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4))
        : AnyLayout(HStackLayout(alignment: .bottom, spacing: 12))
      layout {
        slideText.frame(maxWidth: .infinity, alignment: .leading)
        slideControls
      }
      .padding(.horizontal, 18)
      .padding(.top, 15)
      .padding(.bottom, 17)
    }
    .flatCard(cornerRadius: 26, padding: 0)
    .clipShape(RoundedRectangle(cornerRadius: 26, style: .continuous))
  }

  private var slideText: some View {
    VStack(alignment: .leading, spacing: 4) {
      Text(slides[slide].title)
        .font(.headline)
        .foregroundStyle(AppDesign.ink)
        .accessibilityAddTraits(.isHeader)
      Text(slides[slide].subtitle)
        .font(.footnote)
        .foregroundStyle(AppDesign.inkSecondary)
        .fixedSize(horizontal: false, vertical: true)
    }
  }

  private var slideControls: some View {
    HStack(spacing: 0) {
      ForEach(slides.indices, id: \.self) { index in
        Button { selectSlide(index) } label: {
          Circle()
            .fill(index == slide ? AppDesign.ink : AppDesign.inkTertiary)
            .frame(width: index == slide ? 7 : 6)
            .frame(width: 14, height: 32, alignment: .bottom)
            .padding(.bottom, 4)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(Text(slides[index].title))
        .accessibilityAddTraits(index == slide ? .isSelected : [])
      }
    }
    .accessibilityElement(children: .contain)
  }

  private var shortcuts: some View {
    VStack(alignment: .leading, spacing: 8) {
      FlatSectionHeader(title: "设置")
      LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 12),
                                count: typeSize.isAccessibilitySize ? 1 : 2), spacing: 12) {
        shortcut("语音设置", icon: "mic", route: .speechSettings)
        shortcut("键盘设置", icon: "keyboard", route: .keyboardSettings)
        shortcut("打字设置", icon: "pencil", route: .typingSettings)
        shortcut("添加键盘", icon: "keyboard.badge.ellipsis", route: .keyboardInstallation)
      }
    }
  }

  private func shortcut(_ title: LocalizedStringKey, icon: String, route: AppRoute) -> some View {
    Button {
      AppHaptics.selection()
      router.push(route)
    } label: {
      VStack(alignment: .leading, spacing: 18) {
        Image(systemName: icon)
          .font(.system(size: 21, weight: .medium))
          .frame(width: 30, height: 30)
          .accessibilityHidden(true)
        HStack(spacing: 5) {
          Text(title).font(.callout.weight(.medium))
          Image(systemName: "chevron.right")
            .font(.caption2.weight(.semibold))
            .foregroundStyle(AppDesign.inkTertiary)
        }
      }
      .foregroundStyle(AppDesign.ink)
      .frame(maxWidth: .infinity, alignment: .leading)
      .padding(.horizontal, 18)
      .padding(.vertical, 16)
      .flatCard(cornerRadius: 22, padding: 0)
      .contentShape(RoundedRectangle(cornerRadius: 22))
    }
    .buttonStyle(.plain)
  }

  private func selectSlide(_ index: Int) {
    AppHaptics.selection()
    withAnimation(AppDesign.Motion.resolve(.easeInOut(duration: 0.24), reduceMotion: reduceMotion)) {
      slide = index
    }
  }
}

private struct HeroSky: View {
  let slide: Int
  @Environment(\.colorScheme) private var scheme

  private let palettes: [(UInt32, UInt32, UInt32)] = [
    (0x7AB8FF, 0xACD4FF, 0xE3F0FF),
    (0x86A8FF, 0xB8CAFF, 0xEAEFFF),
    (0x6CC7E8, 0xA9E1F5, 0xE6F7FC),
  ]

  var body: some View {
    if scheme == .dark {
      Color(rgb: 0x141416)
    } else {
      let (top, middle, bottom) = palettes[slide]
      LinearGradient(colors: [Color(rgb: top), Color(rgb: middle), Color(rgb: bottom)],
                     startPoint: .top, endPoint: .bottom)
        .overlay {
          RadialGradient(colors: [.white.opacity(0.68), .clear],
                         center: slide == 2 ? .bottomTrailing : .bottomLeading,
                         startRadius: 0, endRadius: 190)
        }
    }
  }
}

private struct HeroArtwork: View {
  let slide: Int
  let preferences: KeyboardPreferences
  let interfaceLanguage: InterfaceLanguage
  let activeStyleTitle: String

  var body: some View {
    Group {
      if slide == 0 {
        DictusKeyboardPreviewCard(
          scale: 1,
          placement: preferences.voiceButtonPlacement,
          language: preferences.language,
          interfaceLanguage: interfaceLanguage,
          activeModeTitle: activeStyleTitle,
          compact: true
        )
      } else {
        VStack(alignment: .leading, spacing: 10) {
          HStack(spacing: 5) {
            OpenLessBrandMark(size: 16)
            Text(slide == 1 ? "润色 · 翻译" : "个人词典").font(.system(size: 11, weight: .bold))
            Spacer(minLength: 4)
            chip(slide == 1 ? "口语精简" : "E2EE 同步", color: slide == 1 ? AppDesign.accent : AppDesign.manualGreen)
          }
          VStack(alignment: .leading, spacing: 8) {
            if slide == 1 {
              Text("呃明天三点同步一下那个设计稿").foregroundStyle(AppDesign.inkSecondary).strikethrough()
              Text("明天下午三点同步移动端设计稿。").fontWeight(.semibold)
              HStack { chip("EN 实时翻译"); chip("邮件纪要", color: AppDesign.teal) }
            } else {
              HStack { chip("OpenLess"); chip("SenseVoice") }
              HStack { chip("SwiftUI"); chip("液态玻璃") }
              Text("跨端加密同步 · 识别更精准").foregroundStyle(AppDesign.inkSecondary)
            }
          }
          .font(.system(size: 11))
          .frame(maxWidth: .infinity, alignment: .leading)
          .padding(12)
          .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: 16))
        }
        .padding(12)
        .padding(.top, 4)
        .background(AppDesign.surfaceSecondary, in: RoundedRectangle(cornerRadius: 26))
      }
    }
    .foregroundStyle(AppDesign.ink)
    .padding(.horizontal, 22)
    .frame(maxWidth: 290)
    .id(slide)
    .transition(.opacity)
  }

  private func chip(_ title: LocalizedStringKey, color: Color = AppDesign.accent) -> some View {
    Text(title)
      .font(.system(size: 10.5, weight: .semibold))
      .foregroundStyle(color)
      .padding(.horizontal, 8)
      .padding(.vertical, 3)
      .background(color.opacity(0.12), in: Capsule())
  }
}
