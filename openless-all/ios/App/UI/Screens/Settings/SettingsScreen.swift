import OpenLessShared
import SwiftUI

// MARK: - L2 Settings Root Screen (P09: iOS 26 Settings Proportions + Inline Leftward Search + Kubai Line Icons)

struct SettingsScreen: View {
  @ObservedObject var controller: AppController
  @ObservedObject var voice: VoiceSessionUseCase
  @ObservedObject var providers: ProviderConfigUseCase
  @ObservedObject var account: AccountSyncUseCase
  let router: AppRouter
  let scrollToTopTick: Int
  let zoomNS: Namespace.ID
  let search: SettingsSearchStore
  @ObservedObject private var searchFilter: SettingsSearchFilterStore
  let dialogAPI: DialogAPI

  @State private var versionTapCount = 0
  @State private var tapResetTask: Task<Void, Never>?
  @State private var rowPulses: [String: Int] = [:]
  @Namespace private var searchRowNS
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.appAccentColor) private var appAccentColor
  @Environment(\.adaptiveWindow) private var adaptiveWindow

  init(
    controller: AppController,
    voice: VoiceSessionUseCase,
    providers: ProviderConfigUseCase,
    account: AccountSyncUseCase,
    router: AppRouter,
    scrollToTopTick: Int,
    zoomNS: Namespace.ID,
    search: SettingsSearchStore,
    dialogAPI: DialogAPI
  ) {
    self.controller = controller
    self.voice = voice
    self.providers = providers
    self.account = account
    self.router = router
    self.scrollToTopTick = scrollToTopTick
    self.zoomNS = zoomNS
    self.search = search
    self._searchFilter = ObservedObject(wrappedValue: search.filter)
    self.dialogAPI = dialogAPI
  }

  private struct SettingEntry: Identifiable {
    let id: String
    let title: String
    let keywords: [String]
    let icon: KubaiLineName
    let route: AppRoute
    let value: String?
    let accessibilityID: String
  }

  private var appVersion: String {
    let short = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "1.0.0"
    let build = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "1"
    return "\(short) (\(build))"
  }

  private var trimmedQuery: String {
    searchFilter.query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
  }

  var body: some View {
    let _ = appAccentColor
    ScrollViewReader { scrollProxy in
      ScrollView {
        VStack(alignment: .leading, spacing: AppDesign.Space.section) {
          Color.clear.frame(height: 0).id("settingsTopAnchor")
          if #unavailable(iOS 18.0) {
            GeometryReader { geo in
              Color.clear.preference(
                key: SettingsLegacyScrollOffsetKey.self,
                value: geo.frame(in: .named("settingsScrollSpace")).minY
              )
            }
            .frame(height: 0)
          }
          if trimmedQuery.isEmpty {
            accountCard
              .matchedGeometryIfMotion(id: "settings-row-account", in: searchRowNS, properties: .position, reduceMotion: reduceMotion)
              .transition(.opacity)

            settingsGroup(title: "输入与文字", entries: inputEntries)
              .transition(.opacity)

            settingsGroup(title: "界面语言与外观", entries: preferenceEntries)
              .transition(.opacity)

            settingsGroup(title: "关于", entries: supportEntries)
              .transition(.opacity)

            versionFooter
              .transition(.opacity)
          } else {
            let results = allSearchableEntries.filter { entry in
              entry.title.lowercased().contains(trimmedQuery)
                || entry.keywords.contains(where: { $0.lowercased().contains(trimmedQuery) })
            }
            if results.isEmpty {
              FlatEmptyStateView(
                icon: .search,
                title: "没有匹配的设置项",
                subtitle: "试试其他搜索词。"
              )
              .padding(.top, 24)
              .transition(.opacity)
            } else {
              settingsGroup(title: "搜索", entries: results, isSearchResult: true)
                .transition(.opacity)
            }
          }
        }
        .animation(
          AppDesign.Motion.resolve(AppDesign.Motion.inScreenReorder, reduceMotion: reduceMotion),
          value: trimmedQuery
        )
        .padding(.horizontal, adaptiveWindow.pageMargin)
        .padding(.top, 8)
        .padding(.bottom, adaptiveWindow.rootScrollBottomClearance)
      }
      .scrollDismissesKeyboard(.interactively)
      .onChange(of: scrollToTopTick) { _ in
        withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)) {
          scrollProxy.scrollTo("settingsTopAnchor", anchor: .top)
        }
      }
    }
    .coordinateSpace(name: "settingsScrollSpace")
    .onPreferenceChange(SettingsLegacyScrollOffsetKey.self) { minY in
      if #unavailable(iOS 18.0) {
        let collapsed = minY < -24
        if search.titleCollapsed != collapsed {
          search.titleCollapsed = collapsed
        }
      }
    }
    .modifier(SettingsScrollCollapseObserver(isCollapsed: Binding(
      get: { search.titleCollapsed },
      set: { search.titleCollapsed = $0 }
    )))
    .scrollContentBackground(.hidden)
    .background { PersistentAppBackground() }
    .softScrollEdges([.top, .bottom])
    .navigationTitle("设置")
    .onDisappear {
      tapResetTask?.cancel()
      tapResetTask = nil
      versionTapCount = 0
    }
    .navigationBarTitleDisplayMode(.large)
    .toolbarBackground(.automatic, for: .navigationBar)
    .toolbar {
      // Only hide the inline centered "设置" title when scrolled into the top bar's search path.
      // Observing `searchFilter.hideInlineTitle` instead of `search.isOpen` guarantees ZERO
      // `SettingsScreen.body` re-evaluation when opening search at the top of Settings.
      if searchFilter.hideInlineTitle {
        ToolbarItem(placement: .principal) {
          Color.clear.frame(width: 1, height: 1)
        }
      }
    }
    .task {
      if account.status == nil {
        await account.load()
      }
    }
  }

  // MARK: - Account Profile Card (>= 88pt height, 60pt avatar badge)

  private var accountCard: some View {
    let loginName = account.status?.profileLogin
    let syncSummary: String = {
      guard let status = account.status else { return "账号登录与云同步状态" }
      if status.sync.summaryState == .locked && !status.sync.isEnabled {
        return "云端已开启 · 待解锁"
      }
      if status.sync.summaryState == .conflict {
        return "云端待恢复 · 点击查看"
      }
      if status.sync.isEnabled {
        switch status.sync.summaryState {
        case .unlocked: return "已启用 · 端到端加密同步"
        case .locked: return "已启用 · 待解锁"
        case .syncing: return "正在同步…"
        case .conflict: return "云端待恢复 · 点击查看"
        case .error: return "需要检查同步状态"
        case .disabled: return "同步未启用"
        }
      }
      return loginName == nil ? "账号登录与云同步状态" : "已登录 · 点击管理加密云同步"
    }()

    return Button {
      AppHaptics.selection()
      router.push(.account, zoomSourceID: "settings-account-card")
    } label: {
      RigidCardContainer(shadowEnabled: true) {
        HStack(spacing: 14) {
          GitHubAvatarView(
            status: account.status,
            size: 60,
            fallbackIconSize: 34
          )

          VStack(alignment: .leading, spacing: 4) {
            Text(loginName ?? "账户与同步")
              .font(.headline.weight(.semibold))
              .foregroundStyle(AppDesign.ink)
            Text(syncSummary)
              .font(.subheadline)
              .foregroundStyle(AppDesign.inkSecondary)
              .lineLimit(1)
          }

          Spacer()

          KubaiLineIcon(.chevR, size: 14)
            .foregroundStyle(AppDesign.inkTertiary)
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 88)
      }
    }
    .buttonStyle(RigidCardPressButtonStyle())
    .zoomTransitionSource(id: "settings-account-card", in: zoomNS)
    .accessibilityIdentifier("settingsAccountCard")
  }

  // MARK: - Settings Groups (Kubai Line 22pt Icons, >= 52pt Row Height, 17pt Trailing Values)

  private var activeVoiceEngineSummary: String {
    if providers.configuration.isOmni {
      return providers.configuration.activeOmni?.title ?? "全模态"
    }
    if let activeASR = providers.configuration.activeASR, !activeASR.isLocalEngine {
      return activeASR.title
    }
    if let coreLocal = LocalSpeechEngineKind.from(providerID: providers.configuration.active.asr) {
      return coreLocal == .appleSpeechAnalyzer ? "系统语音" : "本地模型"
    }
    return voice.preferences.preferredLocalEngine == .appleSpeechAnalyzer ? "系统语音" : "本地模型"
  }

  private var inputEntries: [SettingEntry] {
    [
      SettingEntry(
        id: "voice",
        title: "语音识别",
        keywords: ["语音", "voice", "pip", "画中画", "sensevoice", "apple", "speechanalyzer", "asr", "语言"],
        icon: .waveform,
        route: .speechSettings,
        value: activeVoiceEngineSummary,
        accessibilityID: "settings.voice"
      ),
      SettingEntry(
        id: "keyboard",
        title: "键盘",
        keywords: ["键盘", "keyboard", "高度", "预览", "dictus", "布局", "语音按钮"],
        icon: .keyboard,
        route: .keyboardSettings,
        value: "\(Int((voice.preferences.heightScale.factor * 100).rounded()))%",
        accessibilityID: "settings.keyboard"
      ),
      SettingEntry(
        id: "typing",
        title: "默认打字布局",
        keywords: ["打字", "typing", "拼音", "pinyin", "触感", "声音", "联想", "模糊音"],
        icon: .sliders,
        route: .typingSettings,
        value: voice.preferences.language == .chinese ? "中文全拼" : "英文键盘",
        accessibilityID: "settings.typing"
      ),
    ]
  }

  private var preferenceEntries: [SettingEntry] {
    [
      SettingEntry(
        id: "interface",
        title: "界面语言与外观",
        keywords: ["语言", "外观", "深色", "浅色", "主题", "强调色", "appearance", "language", "theme"],
        icon: .brush,
        route: .interfacePreferences,
        value: controller.interfacePreferences.appearance.displayTitle,
        accessibilityID: "settings.interface"
      ),
      SettingEntry(
        id: "developer",
        title: "开发者模式",
        keywords: ["开发者", "developer", "api", "openai", "realtime", "llm", "asr", "omni", "提供商", "模型"],
        icon: .braces,
        route: .developerMode,
        value: providers.configuration.isOmni ? "全模态" : "传统处理",
        accessibilityID: "settings.developer"
      ),
    ]
  }

  private var supportEntries: [SettingEntry] {
    [
      SettingEntry(
        id: "help",
        title: "帮助中心",
        keywords: ["帮助", "help", "完全访问", "引导"],
        icon: .help,
        route: .help,
        value: nil,
        accessibilityID: "settings.help"
      ),
      SettingEntry(
        id: "privacy",
        title: "数据与认证",
        keywords: ["隐私", "privacy", "安全", "本地"],
        icon: .shield,
        route: .privacy,
        value: nil,
        accessibilityID: "settings.privacy"
      ),
      SettingEntry(
        id: "licenses",
        title: "开源许可",
        keywords: ["许可", "license", "开源"],
        icon: .doc,
        route: .licenses,
        value: nil,
        accessibilityID: "settings.licenses"
      ),
    ]
  }

  private var allSearchableEntries: [SettingEntry] {
    inputEntries + preferenceEntries + supportEntries + [
      SettingEntry(
        id: "account",
        title: "账户与同步",
        keywords: ["账户", "同步", "sync", "github", "e2ee", "加密", "云"],
        icon: .cloud,
        route: .account,
        value: account.status?.profileLogin,
        accessibilityID: "settings.account"
      ),
    ]
  }

  private func settingsGroup(title: String, entries: [SettingEntry], isSearchResult: Bool = false) -> some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: title)
      FlatGroupContainer {
        ForEach(Array(entries.enumerated()), id: \.element.id) { idx, entry in
          let zoomID = isSearchResult ? "settings-search-\(entry.id)" : "settings-entry-\(entry.id)"
          if idx > 0 {
            FlatRowDivider(leadingInset: 57)
          }
          Button {
            rowPulses[entry.id, default: 0] += 1
            AppHaptics.selection()
            router.push(entry.route, zoomSourceID: zoomID)
          } label: {
            HStack(spacing: 13) {
              KubaiLineIcon(
                entry.icon,
                size: 22,
                strokeWidth: 1.85,
                pulseTrigger: rowPulses[entry.id] ?? 0
              )
              .foregroundStyle(AppDesign.ink)
              .frame(width: 28, height: 28)
              Text(entry.title)
                .font(.body)
                .foregroundStyle(AppDesign.ink)
                .lineLimit(1)
              Spacer(minLength: 8)
              if let value = entry.value, !value.isEmpty {
                Text(value)
                  .font(.body)
                  .foregroundStyle(AppDesign.inkSecondary)
                  .lineLimit(1)
              }
              KubaiLineIcon(.chevR, size: 13)
                .foregroundStyle(AppDesign.inkTertiary)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 52)
            .contentShape(Rectangle())
          }
          .buttonStyle(FlatRowButtonStyle())
          .zoomTransitionSource(id: zoomID, in: zoomNS)
          .matchedGeometryIfMotion(
            id: "settings-row-\(entry.id)",
            in: searchRowNS,
            properties: .position,
            reduceMotion: reduceMotion
          )
          .accessibilityIdentifier(entry.accessibilityID)
        }
      }
    }
  }

  // MARK: - Version Footer (Triple-Tap Developer Mode Toggle)

  private var versionFooter: some View {
    HStack {
      Spacer()
      Button {
        handleVersionTap()
      } label: {
        Text("OpenLess \(appVersion)")
          .font(.caption.monospacedDigit())
          .foregroundStyle(AppDesign.inkTertiary)
          .padding(.vertical, 8)
      }
      .buttonStyle(.plain)
      Spacer()
    }
  }

  private func handleVersionTap() {
    versionTapCount += 1
    tapResetTask?.cancel()
    tapResetTask = Task { @MainActor in
      do { try await Task.sleep(for: .seconds(1.5)) } catch { return }
      tapResetTask = nil
      versionTapCount = 0
    }
    guard versionTapCount >= 3 else { return }
    versionTapCount = 0
    let targetState = !controller.developerMode
    dialogAPI.confirm(
      title: targetState ? "开启开发者模式？" : "退出开发者模式？",
      message: "将重新加载应用界面和业务核心。开发者模式可配置自定义语音识别、大模型润色和全模态接口，密钥仅保存在本机钥匙串。",
      confirmTitle: targetState ? "重载并开启" : "重载并关闭",
      destructive: false
    ) {
      Task { await controller.setDeveloperMode(targetState) }
    }
  }
}

// MARK: - Scroll Collapse Observer (Tracks When Large "设置" Title Moves Into Inline Top Bar)

private struct SettingsLegacyScrollOffsetKey: PreferenceKey {
  nonisolated(unsafe) static var defaultValue: CGFloat = 0
  static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
    value = nextValue()
  }
}

private struct SettingsScrollCollapseObserver: ViewModifier {
  @Binding var isCollapsed: Bool

  func body(content: Content) -> some View {
    if #available(iOS 18.0, *) {
      content.onScrollGeometryChange(for: Bool.self) { geo in
        geo.contentOffset.y + geo.contentInsets.top > 32
      } action: { _, collapsed in
        if isCollapsed != collapsed {
          isCollapsed = collapsed
        }
      }
    } else {
      content
    }
  }
}

// MARK: - L4 Settings Top-Bar Leftward-Expanding Liquid Glass Search Bar

/// Mounted at L4 in `RootShellView` (strictly above `NavigationStack`'s `UINavigationBar`) so
/// taps are never intercepted by UIKit's nav bar. Uses ONE persistent translucent Liquid Glass
/// capsule that smoothly widens leftward from `44pt` to full width inside `LiquidGlassGroup`
/// while the trailing `×` circle morphs out with genuine Apple iOS 26 Liquid Glass refraction.
struct SettingsTopMorphSearchBar: View {
  @Binding var searchOpen: Bool
  @Binding var searchQuery: String

  @State private var focusTask: Task<Void, Never>?
  @State private var fieldContentVisible = false
  @FocusState private var searchFocused: Bool
  @AccessibilityFocusState private var accessibilityFocusTarget: SearchA11yFocus?
  @Namespace private var searchGlassNS
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private enum SearchA11yFocus: Hashable {
    case openButton
    case textField
  }

  private var openAnimation: Animation {
    AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.38), reduceMotion: reduceMotion)
  }

  private var closeAnimation: Animation {
    AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.34), reduceMotion: reduceMotion)
  }

  var body: some View {
    LiquidGlassGroup(spacing: 10) {
      HStack(spacing: 10) {
        HStack(spacing: searchOpen ? 8 : 0) {
          KubaiLineIcon(
            .search,
            size: 18,
            strokeWidth: 1.9
          )
          .foregroundStyle(searchOpen ? AppDesign.inkSecondary : AppDesign.ink)

          if searchOpen {
            TextField("搜索设置项…", text: $searchQuery)
              .textFieldStyle(.plain)
              .font(.subheadline)
              .foregroundStyle(AppDesign.ink)
              .focused($searchFocused)
              .accessibilityFocused($accessibilityFocusTarget, equals: .textField)
              .submitLabel(.search)
              .accessibilityIdentifier("settingsSearchField")
              .opacity(fieldContentVisible || reduceMotion ? 1 : 0)
              .transition(.opacity)

            let showClear = !searchQuery.isEmpty
            Button {
              AppHaptics.selection()
              withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.inScreenReorder, reduceMotion: reduceMotion)) {
                searchQuery = ""
              }
            } label: {
              KubaiLineIcon(.xmark, size: 11, strokeWidth: 2.4)
                .foregroundStyle(AppDesign.inkSecondary)
                .frame(width: 24, height: 24)
                .liquidGlassCircle(interactive: true)
                .frame(width: 40, height: 40)
                .contentShape(Rectangle())
            }
            .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
            .padding(.trailing, -8)
            .opacity(showClear && (fieldContentVisible || reduceMotion) ? 1 : 0)
            .scaleEffect(showClear || reduceMotion ? 1 : 0.85)
            .allowsHitTesting(showClear)
            .accessibilityHidden(!showClear)
            .animation(AppDesign.Motion.resolve(.easeOut(duration: 0.16), reduceMotion: reduceMotion), value: showClear)
            .accessibilityLabel("清空")
          }
        }
        .padding(.horizontal, searchOpen ? 14 : 0)
        .frame(maxWidth: searchOpen ? .infinity : 44)
        .frame(height: 44)
        .contentShape(Capsule())
        .liquidGlassCapsule(interactive: true)
        .liquidGlassID("settingsSearch.pill", in: searchGlassNS)
        .overlay {
          if !searchOpen {
            Button {
              AppHaptics.selection()
              openSearch()
            } label: {
              Color.clear
                .frame(width: 44, height: 44)
                .contentShape(Circle())
            }
            .buttonStyle(.plain)
            .accessibilityFocused($accessibilityFocusTarget, equals: .openButton)
            .accessibilityLabel("搜索设置")
            .accessibilityIdentifier("settingsSearchButton")
          }
        }

        if searchOpen {
          Button {
            AppHaptics.selection()
            closeSearch()
          } label: {
            KubaiLineIcon(.xmark, size: 18, strokeWidth: 2.2)
              .foregroundStyle(AppDesign.ink)
              .frame(width: 44, height: 44)
              .contentShape(Circle())
              .liquidGlassCircle(interactive: true)
          }
          .buttonStyle(LiquidGlassPressButtonStyle())
          .liquidGlassID("settingsSearch.close", in: searchGlassNS)
          .transition(
            reduceMotion
              ? .opacity
              : .asymmetric(
                insertion: .offset(x: 16).combined(with: .scale(scale: 0.92)).combined(with: .opacity),
                removal: .offset(x: 10).combined(with: .opacity)
              )
          )
          .accessibilityLabel("关闭搜索")
          .accessibilityIdentifier("settingsSearchClose")
        }
      }
      .frame(maxWidth: .infinity, alignment: .trailing)
    }
    .frame(height: 44)
    .onChange(of: searchOpen) { isOpen in
      if !isOpen {
        focusTask?.cancel()
        focusTask = nil
        searchFocused = false
        withAnimation(.easeOut(duration: 0.10)) {
          fieldContentVisible = false
        }
      } else if !fieldContentVisible {
        withAnimation(reduceMotion ? AppDesign.Motion.reduceMotionFade : .easeOut(duration: 0.18).delay(0.15)) {
          fieldContentVisible = true
        }
      }
    }
    .onDisappear {
      focusTask?.cancel()
      focusTask = nil
    }
  }

  private func openSearch() {
    focusTask?.cancel()
    fieldContentVisible = reduceMotion
    withAnimation(openAnimation) {
      searchOpen = true
    }
    if !reduceMotion {
      withAnimation(.easeOut(duration: 0.18).delay(0.15)) {
        fieldContentVisible = true
      }
    }
    if reduceMotion {
      searchFocused = true
      accessibilityFocusTarget = .textField
    } else {
      // Defer software keyboard IPC slightly until the Liquid Glass capsule finishes its
      // primary leftward expansion so Metal refraction runs at a locked 120Hz without hitching.
      focusTask = Task { @MainActor in
        try? await Task.sleep(for: .milliseconds(175))
        guard !Task.isCancelled, searchOpen else { return }
        searchFocused = true
        accessibilityFocusTarget = .textField
      }
    }
  }

  private func closeSearch() {
    focusTask?.cancel()
    focusTask = nil
    searchFocused = false
    withAnimation(.easeOut(duration: reduceMotion ? 0.12 : 0.10)) {
      fieldContentVisible = false
    }
    withAnimation(closeAnimation) {
      searchQuery = ""
      searchOpen = false
    }
    Task { @MainActor in
      try? await Task.sleep(for: .milliseconds(60))
      guard !searchOpen else { return }
      accessibilityFocusTarget = .openButton
    }
  }
}
