import OpenLessShared
import SwiftUI

// MARK: - L2 Overview (Home) Screen — P01 Official Design Alignment (Hero Showcase + 2x2 Settings Cards + Recent History)

struct HomeScreen: View {
  @ObservedObject var controller: AppController
  let router: AppRouter
  let scrollToTopTick: Int
  let zoomNS: Namespace.ID

  @State private var heroIndex = 0
  @State private var shortcutPulses: [String: Int] = [:]
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.appAccentColor) private var appAccentColor
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.adaptiveWindow) private var adaptiveWindow

  var body: some View {
    let _ = appAccentColor
    ScrollViewReader { scrollProxy in
      ScrollView {
        VStack(alignment: .leading, spacing: 18) {
          Color.clear.frame(height: 0).id("homeTopAnchor")
          // Official Full-Width Hero Showcase Carousel (matches Image #1)
          heroShowcaseCard

          // Settings 2x2 Clean White Shortcut Cards (includes explicit Add Keyboard card)
          settingsShortcutSection
        }
        .padding(.horizontal, adaptiveWindow.pageMargin)
        .padding(.top, 8)
        .padding(.bottom, adaptiveWindow.rootScrollBottomClearance)
      }
      .onChange(of: scrollToTopTick) { _ in
        withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)) {
          scrollProxy.scrollTo("homeTopAnchor", anchor: .top)
        }
      }
    }
    .scrollContentBackground(.hidden)
    .background { PersistentAppBackground() }
    .softScrollEdges([.top, .bottom])
    .navigationTitle("OpenLess")
    .navigationBarTitleDisplayMode(.large)
    .toolbarBackground(.automatic, for: .navigationBar)
    .toolbar {
      ToolbarItem(placement: .topBarLeading) {
        OpenLessBrandMark(size: 26)
          .accessibilityHidden(true)
      }
    }
    .refreshable {
      controller.refreshKeyboardExtensionStatus()
      await controller.content.preloadMarketStylesSilently()
    }
    .task {
      await controller.bootstrap()
      await controller.content.preloadMarketStylesSilently()
    }
  }

  // MARK: - Official Full-Width Hero Showcase Carousel (Image #1 Fidelity)

  private var heroShowcaseCard: some View {
    RigidCardContainer(cornerRadius: 26, shadowEnabled: true) {
      VStack(spacing: 0) {
        TabView(selection: $heroIndex) {
          heroSlide(
            title: "按住说话，松手即写",
            subtitle: "在任意应用唤起键盘，自动识别并整理为自然表达",
            bannerGradient: [
              Color(red: 148 / 255, green: 186 / 255, blue: 245 / 255),
              Color(red: 204 / 255, green: 224 / 255, blue: 252 / 255),
              Color(red: 238 / 255, green: 244 / 255, blue: 252 / 255),
            ],
            zoomID: "home-hero-install",
            artwork: {
              DictusKeyboardPreviewCard(
                heightScale: .compact,
                voiceButtonPlacement: .toolbar,
                longPressSpaceRecords: false,
                language: .chinese,
                activeStyleTitle: "轻度润色",
                localizer: controller.interfacePreferences.localizer
              )
              .scaleEffect(0.78)
              .frame(height: 186)
              .allowsHitTesting(false)
              .shadow(color: colorScheme == .dark ? .clear : Color.black.opacity(0.08), radius: 12, x: 0, y: 6)
            }
          ) {
            router.push(.keyboardInstallation, zoomSourceID: "home-hero-install")
          }
          .tag(0)

          heroSlide(
            title: "风格与翻译",
            subtitle: "多风格智能润色与实时语言切换",
            bannerGradient: [
              Color(red: 158 / 255, green: 196 / 255, blue: 248 / 255),
              Color(red: 214 / 255, green: 232 / 255, blue: 252 / 255),
              Color(red: 240 / 255, green: 246 / 255, blue: 253 / 255),
            ],
            zoomID: "home-hero-translation",
            artwork: {
              PolishHeroIllustration()
                .scaleEffect(1.32)
            }
          ) {
            router.push(.translation, zoomSourceID: "home-hero-translation")
          }
          .tag(1)

          heroSlide(
            title: "账户与同步",
            subtitle: "端到端加密安全跨设备同步",
            bannerGradient: [
              Color(red: 152 / 255, green: 192 / 255, blue: 248 / 255),
              Color(red: 210 / 255, green: 229 / 255, blue: 253 / 255),
              Color(red: 240 / 255, green: 246 / 255, blue: 253 / 255),
            ],
            zoomID: "home-hero-account",
            artwork: {
              CloudSyncHeroIllustration()
                .scaleEffect(1.32)
            }
          ) {
            router.push(.account, zoomSourceID: "home-hero-account")
          }
          .tag(2)
        }
        .tabViewStyle(.page(indexDisplayMode: .never))
        .frame(height: 316)
      }
      .overlay(alignment: .bottomTrailing) {
        HStack(spacing: 6) {
          ForEach(0..<3, id: \.self) { idx in
            let active = idx == heroIndex
            Capsule()
              .fill(active ? AppDesign.ink : AppDesign.inkTertiary.opacity(0.45))
              .frame(width: (active && !reduceMotion) ? 14 : 6.5, height: 6.5)
              .animation(
                AppDesign.Motion.resolve(AppDesign.Motion.inScreenReorder, reduceMotion: reduceMotion),
                value: heroIndex
              )
          }
        }
        .padding(.trailing, 20)
        .padding(.bottom, 22)
      }
    }
  }

  private func heroSlide<Artwork: View>(
    title: String,
    subtitle: String,
    bannerGradient: [Color],
    zoomID: String,
    @ViewBuilder artwork: @escaping () -> Artwork,
    action: @escaping () -> Void
  ) -> some View {
    Button {
      AppHaptics.selection()
      action()
    } label: {
      VStack(alignment: .leading, spacing: 0) {
        ZStack {
          if colorScheme == .dark {
            Color(red: 36 / 255, green: 36 / 255, blue: 39 / 255)
          } else {
            LinearGradient(
              colors: bannerGradient,
              startPoint: .top,
              endPoint: .bottom
            )
          }
          artwork()
            .padding(.horizontal, 12)
        }
        .frame(height: 204)
        .clipped()

        VStack(alignment: .leading, spacing: 6) {
          Text(title)
            .font(.system(size: 20, weight: .bold))
            .foregroundStyle(AppDesign.ink)
            .lineLimit(1)
          Text(subtitle)
            .font(.system(size: 14, weight: .regular))
            .foregroundStyle(AppDesign.inkSecondary)
            .lineLimit(2)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.trailing, 54)
        }
        .padding(.horizontal, 18)
        .padding(.vertical, 16)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(AppDesign.surface)
      }
    }
    .buttonStyle(RigidCardPressButtonStyle())
    .zoomTransitionSource(id: zoomID, in: zoomNS)
  }

  // MARK: - Settings 2x2 Clean White Shortcut Cards (Image #1 Fidelity)

  private var settingsShortcutSection: some View {
    VStack(alignment: .leading, spacing: 10) {
      Text("设置")
        .font(.system(size: 14, weight: .medium))
        .foregroundStyle(AppDesign.inkSecondary)
        .padding(.leading, 4)

      let columns = [GridItem(.flexible(), spacing: 12), GridItem(.flexible(), spacing: 12)]
      LazyVGrid(columns: columns, spacing: 12) {
        cleanShortcutCard(title: "语音设置", icon: .mic, id: "homeShortcutVoice") {
          router.push(.speechSettings, zoomSourceID: "homeShortcutVoice")
        }
        cleanShortcutCard(title: "键盘设置", icon: .keyboard, id: "homeShortcutKeyboard") {
          router.push(.keyboardSettings, zoomSourceID: "homeShortcutKeyboard")
        }
        cleanShortcutCard(title: "打字设置", icon: .pencil, id: "homeShortcutTyping") {
          router.push(.typingSettings, zoomSourceID: "homeShortcutTyping")
        }
        cleanShortcutCard(title: "添加键盘", icon: .keyboardPlus, id: "homeAddKeyboardCard") {
          router.push(.keyboardInstallation, zoomSourceID: "homeAddKeyboardCard")
        }
      }
    }
  }

  private func cleanShortcutCard(
    title: String,
    icon: KubaiLineName,
    id: String,
    action: @escaping () -> Void
  ) -> some View {
    Button {
      shortcutPulses[id, default: 0] += 1
      AppHaptics.selection()
      action()
    } label: {
      RigidCardContainer(cornerRadius: 22, shadowEnabled: true) {
        VStack(alignment: .leading, spacing: 26) {
          KubaiLineIcon(icon, size: 24, strokeWidth: 1.85, pulseTrigger: shortcutPulses[id] ?? 0)
            .foregroundStyle(AppDesign.ink)

          HStack(spacing: 6) {
            Text(title)
              .font(.system(size: 16, weight: .semibold))
              .foregroundStyle(AppDesign.ink)
              .lineLimit(1)
            KubaiLineIcon(.chevR, size: 12, strokeWidth: 2.0)
              .foregroundStyle(AppDesign.inkTertiary)
            Spacer(minLength: 0)
          }
        }
        .padding(18)
        .frame(maxWidth: .infinity, alignment: .leading)
      }
      .frame(minWidth: 44, minHeight: 44)
      .contentShape(RoundedRectangle(cornerRadius: 22, style: .continuous))
    }
    .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.97, highlightCornerRadius: 22, showPressOverlay: false))
    .zoomTransitionSource(id: id, in: zoomNS)
    .accessibilityIdentifier(id)
  }
}
