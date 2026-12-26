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
  @State private var inlineSearchFocusRequested = false
  @Namespace private var searchRowNS
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.appAccentColor) private var appAccentColor
  @Environment(\.adaptiveWindow) private var adaptiveWindow
  @Environment(\.scenePhase) private var scenePhase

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

  private var inlineHeader: Bool {
    adaptiveWindow.prefersInlineTitleHeader
  }

  private var pageMargin: CGFloat {
    adaptiveWindow.pageMargin
  }

  private var settingsPath: [AppRoute] {
    router.settingsDetailPath
  }

  private var splitRoute: AppRoute? {
    guard let last = settingsPath.last, last.isSettingsDetailRoute else { return nil }
    if last == .developerMode && !controller.developerMode {
      return nil
    }
    return last
  }

  private var splitRects: (catalog: CGRect, detail: CGRect)? {
    guard let route = splitRoute else { return nil }
    return adaptiveWindow.settingsSplitRects(detailMinimumWidth: route.settingsSplitMinimumDetailWidth)
  }

  private var isSplitActive: Bool {
    splitRects != nil && splitRoute != nil
  }

  private var isSinglePaneDividedDetail: Bool {
    !isSplitActive && adaptiveWindow.verticalPanes != nil && splitRoute != nil
  }

  private var searchResults: [SettingEntry] {
    allSearchableEntries.filter { entry in
      entry.title.lowercased().contains(trimmedQuery)
        || entry.keywords.contains(where: { $0.lowercased().contains(trimmedQuery) })
    }
  }

  private func routeTitle(for route: AppRoute) -> String {
    switch route {
    case .account: "账户与同步"
    case .speechSettings: "语音识别"
    case .audioEnhancement: "语音降噪与增强"
    case .keyboardSettings: "键盘"
    case .keyboardTrial: "试用键盘"
    case .keyboardInstallation: "添加键盘"
    case .typingSettings: "默认打字布局"
    case .interfacePreferences: "界面语言与外观"
    case .developerMode: "开发者模式"
    case .help: "帮助中心"
    case .releaseNotes: "版本说明"
    case .privacy: "数据与认证"
    case .licenses: "开源许可"
    default: "设置"
    }
  }

  private func isSelected(_ route: AppRoute) -> Bool {
    isSplitActive && settingsPath.last == route
  }

  private func selectRoute(_ route: AppRoute, zoomSourceID: String? = nil) {
    if route == .developerMode && !controller.developerMode {
      return
    }
    if isSplitActive {
      inlineSearchFocusRequested = false
      router.fabOpen = false
      router.centerLift = nil
      router.paths[.settings] = [route]
    } else {
      router.push(route, zoomSourceID: zoomSourceID)
    }
  }

  private func pruneDeveloperRouteIfNeeded() {
    guard var path = router.paths[.settings], path.contains(.developerMode) else { return }
    path.removeAll { $0 == .developerMode }
    router.paths[.settings] = path
  }

  // MARK: - Body

  var body: some View {
    let _ = appAccentColor
    Group {
      if isSplitActive, let rects = splitRects, let route = splitRoute {
        splitLayout(catalog: rects.catalog, detail: rects.detail, route: route)
      } else if let panes = adaptiveWindow.verticalPanes, let route = splitRoute {
        singlePaneDetailLayout(panes: panes, route: route)
      } else if let panes = adaptiveWindow.verticalPanes, adaptiveWindow.usesTwoColumnGroups {
        divisionRootLayout(panes: panes)
      } else if inlineHeader {
        inlineRootLayout
      } else {
        legacyRootLayout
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
    .navigationTitle(adaptiveWindow.usesSideRail ? "" : "设置")
    .navigationBarTitleDisplayMode(inlineHeader ? .inline : .large)
    .toolbarBackground(adaptiveWindow.usesSideRail ? .hidden : .automatic, for: .navigationBar)
    .toolbar((inlineHeader && !adaptiveWindow.usesSideRail) ? .hidden : .visible, for: .navigationBar)
    .toolbar {
      // Only hide the inline centered "设置" title when scrolled into the top bar's search path.
      if !inlineHeader, searchFilter.hideInlineTitle {
        ToolbarItem(placement: .principal) {
          Color.clear.frame(width: 1, height: 1)
        }
      }
    }
    .duoPageActionToolbar(inNavigationBar: false, inSideRail: !isSinglePaneDividedDetail) {
      railSettingsSearchButton
    }
    .ignoresSafeArea(.container, edges: adaptiveWindow.usesSideRail ? .top : [])
    .onChange(of: settingsPath.count) { count in
      if count > 0 {
        inlineSearchFocusRequested = false
      }
    }
    .onChange(of: search.isOpen) { isOpen in
      if !isOpen {
        inlineSearchFocusRequested = false
      }
    }
    .onAppear {
      if !controller.developerMode {
        pruneDeveloperRouteIfNeeded()
      }
    }
    .onChange(of: controller.developerMode) { enabled in
      if !enabled {
        pruneDeveloperRouteIfNeeded()
      }
    }
    .onChange(of: scenePhase) { phase in
      guard phase == .active, router.selectedTab == .settings else { return }
      Task {
        async let recoveryRefresh: Void = account.refreshLocalRecoveryReport()
        await account.load()
        await recoveryRefresh
      }
    }
    .onDisappear {
      tapResetTask?.cancel()
      tapResetTask = nil
      versionTapCount = 0
      inlineSearchFocusRequested = false
    }
    .task {
      async let recoveryRefresh: Void = account.refreshLocalRecoveryReport()
      if account.status == nil {
        await account.load()
      }
      await recoveryRefresh
    }
  }

  /// Duo vertical rail Page Action Slot button (`⌕` -> highlighted `×` when open).
  private var railSettingsSearchButton: some View {
    Button {
      AppHaptics.selection()
      if search.isOpen {
        inlineSearchFocusRequested = false
        withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.26), reduceMotion: reduceMotion)) {
          search.close()
        }
      } else {
        withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.28), reduceMotion: reduceMotion)) {
          search.isOpen = true
        }
        inlineSearchFocusRequested = true
      }
    } label: {
      if search.isOpen {
        Label {
          Text("关闭搜索")
        } icon: {
          Image(systemName: "xmark")
            .font(.system(size: 16, weight: .bold))
        }
      } else {
        Label {
          Text("搜索设置")
        } icon: {
          Image(uiImage: KubaiIconRasterizer.image(for: .search, size: 19, strokeWidth: 1.9))
            .renderingMode(.template)
        }
      }
    }
    .tint(search.isOpen ? AppDesign.accent : AppDesign.ink)
    .accessibilityLabel(search.isOpen ? "关闭搜索" : "搜索设置")
    .accessibilityIdentifier(search.isOpen ? "settingsSearchClose" : "settingsSearchButton")
  }

  // MARK: - Inline Header + Root Scroll (Duo / iPad)

  private var inlineRootLayout: some View {
    let width = adaptiveWindow.contentWidth
    let boundedWidth = width > 0 ? width + 2 * pageMargin : CGFloat.infinity
    let twoColumn = adaptiveWindow.usesTwoColumnGroups && trimmedQuery.isEmpty
    return VStack(spacing: 0) {
      inlineHeaderRow(availableWidth: width)
        .padding(.horizontal, pageMargin)
        .frame(maxWidth: boundedWidth)
        .frame(maxWidth: .infinity)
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
              if twoColumn {
                HStack(alignment: .top, spacing: adaptiveWindow.columnGap) {
                  VStack(alignment: .leading, spacing: AppDesign.Space.section) {
                    accountCard
                    settingsGroup(title: "输入与文字", entries: inputEntries)
                  }
                  .frame(maxWidth: .infinity, alignment: .leading)
                  VStack(alignment: .leading, spacing: AppDesign.Space.section) {
                    settingsGroup(title: "界面语言与外观", entries: preferenceEntries)
                    settingsGroup(title: "关于", entries: supportEntries)
                    versionFooter
                  }
                  .frame(maxWidth: .infinity, alignment: .leading)
                }
              } else {
                singleColumnGroups
              }
            } else {
              searchResultsContent
            }
          }
          .animation(
            AppDesign.Motion.resolve(AppDesign.Motion.inScreenReorder, reduceMotion: reduceMotion),
            value: trimmedQuery
          )
          .padding(.horizontal, pageMargin)
          .frame(maxWidth: boundedWidth)
          .frame(maxWidth: .infinity)
          .padding(.top, 0)
          .padding(.bottom, adaptiveWindow.rootScrollBottomClearance)
        }
        .scrollDismissesKeyboard(.interactively)
        .onChange(of: scrollToTopTick) { _ in
          withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)) {
            scrollProxy.scrollTo("settingsTopAnchor", anchor: .top)
          }
        }
      }
    }
  }

  // MARK: - Division-aware Root Layout (Duo half-open)

  private func divisionRootLayout(panes: (left: CGRect, right: CGRect)) -> some View {
    let seam = max(0, panes.right.minX - panes.left.maxX)
    let leftWidth = max(0, panes.left.width - 2 * pageMargin)
    let rightWidth = max(0, panes.right.width - 2 * pageMargin)
    let hasQuery = !trimmedQuery.isEmpty
    return VStack(spacing: 0) {
      HStack(spacing: 0) {
        inlineHeaderRow(availableWidth: leftWidth)
          .padding(.horizontal, pageMargin)
          .frame(width: leftWidth + 2 * pageMargin, alignment: .leading)
        Color.clear.frame(width: seam, height: 0)
        Color.clear.frame(width: panes.right.width, height: 0)
      }
      .frame(maxWidth: .infinity, alignment: .leading)

      ScrollViewReader { scrollProxy in
        ScrollView {
          HStack(alignment: .top, spacing: 0) {
            VStack(alignment: .leading, spacing: AppDesign.Space.section) {
              Color.clear.frame(height: 0).id("settingsTopAnchor")
              if hasQuery {
                searchResultsContent
              } else {
                accountCard
                settingsGroup(title: "输入与文字", entries: inputEntries)
              }
            }
            .frame(width: leftWidth, alignment: .leading)
            .padding(.horizontal, pageMargin)

            Color.clear.frame(width: seam, height: 1)

            VStack(alignment: .leading, spacing: AppDesign.Space.section) {
              if !hasQuery {
                settingsGroup(title: "界面语言与外观", entries: preferenceEntries)
                settingsGroup(title: "关于", entries: supportEntries)
                versionFooter
              }
            }
            .frame(width: rightWidth, alignment: .leading)
            .padding(.horizontal, pageMargin)
          }
          .frame(maxWidth: .infinity, alignment: .leading)
          .padding(.bottom, adaptiveWindow.rootScrollBottomClearance)
        }
        .scrollDismissesKeyboard(.interactively)
        .onChange(of: scrollToTopTick) { _ in
          withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)) {
            scrollProxy.scrollTo("settingsTopAnchor", anchor: .top)
          }
        }
      }
    }
  }

  // MARK: - Split Catalog + Detail Layout (iPad wide / Duo open)

  private func splitLayout(catalog: CGRect, detail: CGRect, route: AppRoute) -> some View {
    let gap = max(0, detail.minX - catalog.maxX)
    let leading = max(0, catalog.minX - adaptiveWindow.usableRect.minX)
    let catalogMargin = pageMargin
    let catalogWidth = max(0, catalog.width - 2 * catalogMargin)
    let detailMargin = pageMargin
    let detailContentWidth = min(max(0, detail.width - 2 * detailMargin), 680)
    return HStack(spacing: 0) {
      VStack(spacing: 0) {
        inlineHeaderRow(availableWidth: catalogWidth)
          .padding(.horizontal, catalogMargin)
          .frame(width: catalog.width, alignment: .leading)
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
                catalogGroups
              } else {
                searchResultsContent
              }
            }
            .animation(
              AppDesign.Motion.resolve(AppDesign.Motion.inScreenReorder, reduceMotion: reduceMotion),
              value: trimmedQuery
            )
            .padding(.horizontal, catalogMargin)
            .padding(.bottom, adaptiveWindow.rootScrollBottomClearance)
          }
          .scrollDismissesKeyboard(.interactively)
          .onChange(of: scrollToTopTick) { _ in
            withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)) {
              scrollProxy.scrollTo("settingsTopAnchor", anchor: .top)
            }
          }
        }
      }
      .frame(width: catalog.width, alignment: .leading)

      Color.clear.frame(width: gap, height: 1)

      VStack(spacing: 0) {
        detailHeader(route: route, margin: detailMargin)
        AppRouteView(
          route: route,
          controller: controller,
          router: router,
          dialogAPI: dialogAPI,
          zoomNS: zoomNS
        )
        .frame(maxWidth: detailContentWidth)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
      }
      .frame(width: detail.width, alignment: .leading)
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .padding(.leading, leading)
  }

  private func detailHeader(route: AppRoute, margin: CGFloat) -> some View {
    HStack(spacing: 8) {
      Button {
        AppHaptics.selection()
        router.pop()
      } label: {
        KubaiLineIcon(.chevL, size: 18, strokeWidth: 2.0)
          .foregroundStyle(AppDesign.ink)
          .frame(width: 44, height: 44)
          .contentShape(Circle())
          .liquidGlassCircle(interactive: true)
      }
      .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.94))
      .accessibilityLabel("返回")
      .accessibilityIdentifier("settingsSplitBack")

      Text(routeTitle(for: route))
        .font(.system(size: 24, weight: .bold))
        .foregroundStyle(AppDesign.ink)
        .lineLimit(1)

      Spacer(minLength: 8)
    }
    .padding(.horizontal, margin)
    .frame(minHeight: 56)
    .padding(.top, 8)
    .padding(.bottom, 12)
  }

  /// Half-open / divided window fallback: a detail that cannot fit beside the catalog is
  /// shown in the larger continuous pane so no control crosses the seam.
  private func singlePaneDetailLayout(panes: (left: CGRect, right: CGRect), route: AppRoute) -> some View {
    let margin = pageMargin
    let seam = max(0, panes.right.minX - panes.left.maxX)
    let leftContent = max(0, panes.left.width - 2 * margin)
    let rightContent = max(0, panes.right.width - 2 * margin)
    let minimum = route.settingsSplitMinimumDetailWidth
    let useLeft: Bool = {
      if leftContent >= minimum, leftContent >= rightContent { return true }
      if rightContent >= minimum, rightContent > leftContent { return false }
      return leftContent >= rightContent
    }()
    let paneContentWidth = useLeft ? leftContent : rightContent
    let detailWidth = min(paneContentWidth, 680)
    let detailPaneWidth = useLeft ? panes.left.width : panes.right.width
    return HStack(alignment: .top, spacing: 0) {
      if useLeft {
        detailPane(route: route, width: detailPaneWidth, contentWidth: detailWidth, margin: margin)
        Color.clear.frame(width: seam, height: 1)
        Color.clear.frame(width: panes.right.width, height: 0)
      } else {
        Color.clear.frame(width: panes.left.width, height: 0)
        Color.clear.frame(width: seam, height: 1)
        detailPane(route: route, width: detailPaneWidth, contentWidth: detailWidth, margin: margin)
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
  }

  private func detailPane(route: AppRoute, width: CGFloat, contentWidth: CGFloat, margin: CGFloat) -> some View {
    VStack(spacing: 0) {
      detailHeader(route: route, margin: margin)
      AppRouteView(
        route: route,
        controller: controller,
        router: router,
        dialogAPI: dialogAPI,
        zoomNS: zoomNS
      )
      .frame(maxWidth: contentWidth)
      .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
    .frame(width: width, alignment: .leading)
  }

  // MARK: - Legacy Root Layout (ordinary iPhone portrait)

  private var legacyRootLayout: some View {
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
            singleColumnGroups
          } else {
            searchResultsContent
          }
        }
        .animation(
          AppDesign.Motion.resolve(AppDesign.Motion.inScreenReorder, reduceMotion: reduceMotion),
          value: trimmedQuery
        )
        .padding(.horizontal, pageMargin)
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
  }

  // MARK: - Shared Content Builders

  private var singleColumnGroups: some View {
    VStack(alignment: .leading, spacing: AppDesign.Space.section) {
      accountCard
      settingsGroup(title: "输入与文字", entries: inputEntries)
      settingsGroup(title: "界面语言与外观", entries: preferenceEntries)
      settingsGroup(title: "关于", entries: supportEntries)
      versionFooter
    }
  }

  private var catalogGroups: some View {
    VStack(alignment: .leading, spacing: AppDesign.Space.section) {
      accountCard
      settingsGroup(title: "输入与文字", entries: inputEntries)
      settingsGroup(title: "界面语言与外观", entries: preferenceEntries)
      settingsGroup(title: "关于", entries: supportEntries)
      versionFooter
    }
  }

  @ViewBuilder
  private var searchResultsContent: some View {
    if searchResults.isEmpty {
      FlatEmptyStateView(
        icon: .search,
        title: "没有匹配的设置项",
        subtitle: "试试其他搜索词。"
      )
      .padding(.top, 24)
      .transition(.opacity)
    } else {
      settingsGroup(title: "搜索", entries: searchResults, isSearchResult: true)
        .transition(.opacity)
    }
  }

  private func inlineHeaderRow(availableWidth: CGFloat) -> some View {
    let occlusion = adaptiveWindow.topOcclusionHorizontalInsets
    return SettingsInlineTitleSearchRow(
      searchOpen: Binding(
        get: { search.isOpen },
        set: { search.isOpen = $0 }
      ),
      searchQuery: $searchFilter.query,
      focusRequested: $inlineSearchFocusRequested,
      collapsed: search.titleCollapsed || adaptiveWindow.usesCompactHeight,
      availableWidth: availableWidth,
      searchControlInRail: adaptiveWindow.usesSideRail,
      showInlineCloseButton: adaptiveWindow.showsInlineSearchCloseButton
    )
    .padding(.leading, occlusion.leading)
    .padding(.trailing, occlusion.trailing)
  }

  // MARK: - Account Profile Card (>= 88pt height, 60pt avatar badge)

  private var accountCard: some View {
    let loginName = account.status?.profileLogin
    let syncSummary: String = {
      if let recovery = account.localRecoveryReport, recovery.hasLocalIssue {
        return recovery.kind == .quarantined
          ? NSLocalizedString("已隔离异常同步状态 · 云同步已暂停", comment: "")
          : NSLocalizedString("需要恢复同步状态", comment: "")
      }
      if let ext = account.externalStatus, let provider = ext.provider {
        let providerName = provider.displayTitle
        if account.externalPausePending {
          return "\(providerName) · \(NSLocalizedString("等待暂停…", comment: ""))"
        }
        switch ext.summaryState {
        case .busy: return "\(providerName) · \(NSLocalizedString("正在同步变更…", comment: ""))"
        case .review: return "\(providerName) · \(NSLocalizedString("待审阅冲突", comment: ""))"
        case .locked: return "\(providerName) · \(NSLocalizedString("已锁定 · 待解锁", comment: ""))"
        case .enabled: return "\(providerName) · \(NSLocalizedString("已启用 · 自动同步", comment: ""))"
        case .paused: return "\(providerName) · \(NSLocalizedString("已暂停", comment: ""))"
        case .error: return "\(providerName) · \(NSLocalizedString("需要处理", comment: ""))"
        case .unconfigured: break
        }
      }
      guard let status = account.status else { return "账号登录与云同步状态" }
      let modePrefix = status.sync.isCustomServerConfigured
        ? NSLocalizedString("自建同步服务器", comment: "") + " · "
        : ""
      if !status.sync.hasUsableSyncIdentity {
        if status.sync.isCustomServerConfigured {
          return "自建同步服务器 · 待配置 Token"
        }
        return loginName == nil ? "账号登录与云同步状态" : "已登录 · 点击管理加密云同步"
      }
      if status.sync.hasStaleConsent {
        return "\(modePrefix)同步告知已更新 · 待确认"
      }
      if !status.sync.isConsentCurrent {
        return "\(modePrefix)待确认同步告知"
      }
      if status.sync.summaryState == .locked && !status.sync.isEnabled {
        return "\(modePrefix)云端已开启 · 待解锁"
      }
      if status.sync.summaryState == .conflict {
        return "\(modePrefix)云端待恢复 · 点击查看"
      }
      if status.sync.isEnabled {
        switch status.sync.summaryState {
        case .unlocked: return "\(modePrefix)已启用 · 端到端加密同步"
        case .locked: return "\(modePrefix)已启用 · 待解锁"
        case .syncing: return "\(modePrefix)正在同步…"
        case .conflict: return "\(modePrefix)云端待恢复 · 点击查看"
        case .error: return "\(modePrefix)需要检查同步状态"
        case .disabled: return "\(modePrefix)已确认 · 点击检查云端状态"
        }
      }
      if status.sync.e2ee?.hasCloudSnapshot == nil {
        return "\(modePrefix)已确认 · 点击检查云端状态"
      }
      return loginName == nil ? "\(modePrefix)点击管理加密云同步" : "已登录 · 点击管理加密云同步"
    }()
    let selected = isSelected(.account)
    let compact = isSplitActive

    return Button {
      AppHaptics.selection()
      selectRoute(.account, zoomSourceID: "settings-account-card")
    } label: {
      RigidCardContainer(shadowEnabled: true) {
        HStack(spacing: compact ? 10 : 14) {
          GitHubAvatarView(
            status: account.status,
            size: compact ? 48 : 60,
            fallbackIconSize: compact ? 26 : 34
          )

          VStack(alignment: .leading, spacing: 4) {
            Text(loginName ?? "账户与同步")
              .font(compact ? .subheadline.weight(.semibold) : .headline.weight(.semibold))
              .foregroundStyle(selected ? AppDesign.accent : AppDesign.ink)
              .lineLimit(1)
            Text(syncSummary)
              .font(compact ? .system(size: 12) : .subheadline)
              .foregroundStyle(AppDesign.inkSecondary)
              .lineLimit(compact ? 2 : 1)
          }

          Spacer(minLength: 4)

          KubaiLineIcon(.chevR, size: 14)
            .foregroundStyle(AppDesign.inkTertiary)
        }
        .padding(.horizontal, compact ? 12 : 16)
        .frame(minHeight: compact ? 76 : 88)
      }
      .overlay {
        if selected {
          RoundedRectangle(cornerRadius: 24, style: .continuous)
            .strokeBorder(AppDesign.accent.opacity(0.65), lineWidth: 1.5)
        }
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
    if let activeASR = providers.configuration.activeASR {
      if !activeASR.isLocalEngine {
        return activeASR.title
      }
      if let coreLocal = activeASR.localSpeechEngine {
        return coreLocal == .appleSpeechAnalyzer ? "系统语音" : "本地模型"
      }
      return activeASR.title
    }
    if let legacyLocal = providers.configuration.activeLocalSpeechEngine {
      return legacyLocal == .appleSpeechAnalyzer ? "系统语音" : "本地模型"
    }
    return NSLocalizedString("未启用", comment: "")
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
    var entries = [
      SettingEntry(
        id: "interface",
        title: "界面语言与外观",
        keywords: ["语言", "外观", "深色", "浅色", "主题", "强调色", "appearance", "language", "theme"],
        icon: .brush,
        route: .interfacePreferences,
        value: controller.interfacePreferences.appearance.displayTitle,
        accessibilityID: "settings.interface"
      ),
    ]
    if controller.developerMode {
      entries.append(
        SettingEntry(
          id: "developer",
          title: "开发者模式",
          keywords: ["开发者", "developer", "api", "openai", "realtime", "llm", "asr", "omni", "提供商", "模型"],
          icon: .braces,
          route: .developerMode,
          value: providers.configuration.isOmni ? "全模态" : "传统处理",
          accessibilityID: "settings.developer"
        )
      )
    }
    return entries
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
    let compact = isSplitActive
    return VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: title)
      FlatGroupContainer {
        ForEach(Array(entries.enumerated()), id: \.element.id) { idx, entry in
          let zoomID = isSearchResult ? "settings-search-\(entry.id)" : "settings-entry-\(entry.id)"
          let selected = isSelected(entry.route)
          if idx > 0 {
            FlatRowDivider(leadingInset: compact ? 44 : 57)
          }
          Button {
            rowPulses[entry.id, default: 0] += 1
            AppHaptics.selection()
            selectRoute(entry.route, zoomSourceID: zoomID)
          } label: {
            HStack(spacing: compact ? 8 : 13) {
              KubaiLineIcon(
                entry.icon,
                size: compact ? 20 : 22,
                strokeWidth: 1.85,
                pulseTrigger: rowPulses[entry.id] ?? 0
              )
              .foregroundStyle(selected ? AppDesign.accent : AppDesign.ink)
              .frame(width: compact ? 24 : 28, height: compact ? 24 : 28)
              Text(entry.title)
                .font(compact ? .system(size: 16) : .body)
                .foregroundStyle(selected ? AppDesign.accent : AppDesign.ink)
                .lineLimit(1)
                .minimumScaleFactor(compact ? 0.85 : 1.0)
              Spacer(minLength: compact ? 4 : 8)
              if let value = entry.value, !value.isEmpty {
                Text(value)
                  .font(compact ? .system(size: 13) : .body)
                  .foregroundStyle(selected ? AppDesign.accent.opacity(0.85) : AppDesign.inkSecondary)
                  .lineLimit(1)
                  .minimumScaleFactor(compact ? 0.85 : 1.0)
              }
              KubaiLineIcon(.chevR, size: compact ? 11 : 13)
                .foregroundStyle(selected ? AppDesign.accent : AppDesign.inkTertiary)
            }
            .padding(.horizontal, compact ? 12 : 16)
            .frame(minHeight: compact ? 48 : 52)
            .background {
              if selected {
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                  .fill(AppDesign.accent.opacity(0.12))
              }
            }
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
      .accessibilityIdentifier("settingsVersionFooter")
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
    tapResetTask?.cancel()
    tapResetTask = nil
    versionTapCount = 0

    guard !controller.isUpdatingDeveloperMode, !controller.hasActiveBusinessOperation else {
      dialogAPI.showToast("请等待当前操作完成。", tone: .warning)
      return
    }

    let targetState = !controller.developerMode
    dialogAPI.confirm(
      title: targetState ? "开启开发者模式？" : "退出开发者模式？",
      message: targetState
        ? "服务商配置与桌面端共用核心引擎，密钥保存在本机钥匙串，切换后立即同步至键盘。"
        : "在设置底部连续轻点三次版本号，确认开启开发者模式后，可配置 ASR、文字模型和全模态服务。密钥保存在本机 Keychain；开启模式不会自动请求模型。",
      confirmTitle: targetState ? "开启开发者模式" : "退出开发者模式",
      destructive: false
    ) {
      Task { @MainActor in
        let result = await controller.setDeveloperMode(targetState)
        switch result {
        case .updated(true):
          dialogAPI.showToast("已开启开发者模式", tone: .success)
        case .updated(false):
          pruneDeveloperRouteIfNeeded()
          dialogAPI.showToast("已关闭开发者模式", tone: .info)
        case .busy:
          dialogAPI.showToast("请等待当前操作完成。", tone: .warning)
        case .unchanged:
          break
        }
      }
    }
  }
}

// MARK: - Inline Title + Search Row (Duo cover / landscape inner / iPad)

/// Single shared row: on non-rail wide postures (`searchControlInRail == false`), title left
/// with 44×44 `⌕` button right expanding leftward. On Duo vertical rail (`searchControlInRail == true`),
/// the `⌕` / `×` toggle lives in the vertical rail Page Action Slot so the title row stays pure
/// when closed and smoothly reveals the Liquid Glass search input bar when open.
private struct SettingsInlineTitleSearchRow: View {
  @Binding var searchOpen: Bool
  @Binding var searchQuery: String
  @Binding var focusRequested: Bool
  let collapsed: Bool
  let availableWidth: CGFloat
  let searchControlInRail: Bool
  let showInlineCloseButton: Bool

  @FocusState private var searchFocused: Bool
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var rowHeight: CGFloat { collapsed ? 44 : 56 }
  private var titleSize: CGFloat { collapsed ? 22 : 30 }
  private var keepsTitleWhileSearching: Bool { availableWidth >= 560 }

  var body: some View {
    HStack(spacing: 8) {
      if !searchOpen {
        Text("设置")
          .font(.system(size: titleSize, weight: .bold))
          .foregroundStyle(AppDesign.ink)
          .lineLimit(1)
          .accessibilityAddTraits(.isHeader)
        Spacer(minLength: 8)
        if !searchControlInRail {
          Button {
            AppHaptics.selection()
            withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.28), reduceMotion: reduceMotion)) {
              searchOpen = true
            }
            focusRequested = true
          } label: {
            KubaiLineIcon(.search, size: 18, strokeWidth: 1.9)
              .foregroundStyle(AppDesign.ink)
              .frame(width: 44, height: 44)
              .contentShape(Circle())
              .liquidGlassCircle(interactive: true)
          }
          .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.94))
          .accessibilityLabel("搜索设置")
          .accessibilityIdentifier("settingsSearchButton")
        }
      } else {
        if keepsTitleWhileSearching {
          Text("设置")
            .font(.system(size: titleSize, weight: .bold))
            .foregroundStyle(AppDesign.ink)
            .lineLimit(1)
          Spacer(minLength: 8)
        }
        HStack(spacing: 8) {
          KubaiLineIcon(.search, size: 17, strokeWidth: 1.9)
            .foregroundStyle(AppDesign.inkSecondary)
          TextField("搜索设置项…", text: $searchQuery)
            .textFieldStyle(.plain)
            .font(.subheadline)
            .foregroundStyle(AppDesign.ink)
            .focused($searchFocused)
            .submitLabel(.search)
            .accessibilityIdentifier("settingsSearchField")
          if !searchQuery.isEmpty {
            Button {
              AppHaptics.selection()
              searchQuery = ""
              searchFocused = true
            } label: {
              KubaiLineIcon(.xmark, size: 11, strokeWidth: 2.4)
                .foregroundStyle(AppDesign.inkSecondary)
                .frame(width: 40, height: 40)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("清空")
            .accessibilityIdentifier("settingsSearchClear")
          }
        }
        .padding(.horizontal, 12)
        .frame(height: 44)
        .frame(maxWidth: keepsTitleWhileSearching ? 420 : .infinity)
        .contentShape(Capsule())
        .liquidGlassCapsule(interactive: true)
        .transition(.opacity.combined(with: .scale(scale: 0.96, anchor: .trailing)))

        if showInlineCloseButton {
          Button {
            AppHaptics.selection()
            closeInlineSearch()
          } label: {
            KubaiLineIcon(.xmark, size: 16, strokeWidth: 2.2)
              .foregroundStyle(AppDesign.ink)
              .frame(width: 44, height: 44)
              .contentShape(Circle())
              .liquidGlassCircle(interactive: true)
          }
          .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.94))
          .accessibilityLabel("关闭搜索")
          .accessibilityIdentifier("settingsSearchClose")
        }
      }
    }
    .frame(minHeight: rowHeight)
    .padding(.top, collapsed ? 4 : 8)
    .padding(.bottom, collapsed ? 8 : 12)
    .onEscapeKey(isEnabled: searchOpen) {
      closeInlineSearch()
    }
    .onAppear {
      if searchOpen && focusRequested {
        searchFocused = true
      }
    }
    .onChange(of: focusRequested) { requested in
      if requested {
        searchFocused = true
      } else {
        searchFocused = false
      }
    }
    .onChange(of: searchFocused) { focused in
      if !focused, focusRequested {
        focusRequested = false
      }
    }
    .onChange(of: searchOpen) { open in
      if !open {
        searchFocused = false
      }
    }
  }

  private func closeInlineSearch() {
    focusRequested = false
    searchFocused = false
    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.26), reduceMotion: reduceMotion)) {
      searchOpen = false
      searchQuery = ""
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
    .onAppear {
      if searchOpen {
        fieldContentVisible = true
      }
    }
    .onEscapeKey(isEnabled: searchOpen) {
      closeSearch()
    }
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
