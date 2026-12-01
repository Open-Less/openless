import SwiftUI
import UIKit
import UniformTypeIdentifiers

enum StyleLibrarySection: String, CaseIterable, Identifiable {
  case library, market, translation
  var id: String { rawValue }
  var title: String {
    switch self {
    case .library: "我的风格"
    case .market: "风格市场"
    case .translation: "翻译目标"
    }
  }
  var symbol: String {
    switch self {
    case .library: "sparkles"
    case .market: "square.grid.2x2"
    case .translation: "character.bubble"
    }
  }
  var dockTitle: String {
    switch self {
    case .library: "我的风格"
    case .market: "风格市场"
    case .translation: "翻译"
    }
  }
  var navigationTitle: String { title }
}

/// The tab and Settings shortcut share the same native surface and Core consumer.
struct StyleLibraryView: View {
  let core: CoreBridge?
  let isBusy: Bool
  let configurationRevision: Int
  let onConfigureModels: (() -> Void)?
  var onSearchActiveChanged: (Bool) -> Void = { _ in }
  var onDetailActiveChanged: (Bool) -> Void = { _ in }
  var hapticsEnabled: Bool = true

  @StateObject private var library: StyleLibrary
  @Environment(\.scenePhase) private var scenePhase
  @StateObject private var marketLoadGate = DelayedLoadingGate()
  @ObservedObject private var dialogAPI = DialogAPI.shared
  @ObservedObject private var peelCoordinator = PeelDeleteCoordinator.shared
  @Binding var section: StyleLibrarySection
  @Namespace private var styleZoomNS
  @State private var importing = false
  @State private var stylesEditing = false
  @State private var pendingInlineDeleteStyleID: String? = nil
  @State private var translationEditing = false
  @State private var marketQuery = ""
  @State private var installedQuery = ""
  @State private var searchOpen = false
  @State private var connectedCoreID: ObjectIdentifier?
  @State private var configurationRefreshPending = false
  @State private var selectedInstalledDetailID: String?
  @State private var selectedMarketItem: MarketStyle?
  @State private var detailOpenID = UUID()
  @State private var detailClosedAt = Date.distantPast
  @State private var pendingDetailOpen: Task<Void, Never>?
  @State private var marketRetrying = false
  @State private var styleCardFrames: [String: CGRect] = [:]
  @State private var peelingStyleIDs: Set<String> = []
  @EnvironmentObject private var interfacePreferences: InterfacePreferences
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  init(
    core: CoreBridge?,
    isBusy: Bool,
    section: Binding<StyleLibrarySection>,
    configurationRevision: Int = 0,
    onConfigureModels: (() -> Void)? = nil,
    onSearchActiveChanged: @escaping (Bool) -> Void = { _ in },
    onDetailActiveChanged: @escaping (Bool) -> Void = { _ in },
    hapticsEnabled: Bool = true
  ) {
    self._section = section
    self.core = core
    self.isBusy = isBusy
    self.configurationRevision = configurationRevision
    self.onConfigureModels = onConfigureModels
    self.onSearchActiveChanged = onSearchActiveChanged
    self.onDetailActiveChanged = onDetailActiveChanged
    self.hapticsEnabled = hapticsEnabled
    _library = StateObject(wrappedValue: StyleLibrary(core: core))
  }

  private var visibleTranslationTargets: [String] {
    (library.translation?.orderedTargets ?? []).filter { !dialogAPI.isOptimisticallyDeleted("tr-\($0)") }
  }

  private var hasRemovableStyles: Bool {
    filteredStyles.contains(where: \.canRemove)
  }

  /// Defers a push until the previous zoom-back has settled: reopening while it is still
  /// animating left an empty page behind.
  private func openDetail(_ push: @escaping () -> Void) {
    pendingDetailOpen?.cancel()
    let present = {
      detailOpenID = UUID()
      push()
    }
    let wait = 0.45 - Date().timeIntervalSince(detailClosedAt)
    guard wait > 0 else { present(); return }
    pendingDetailOpen = Task { @MainActor in
      try? await Task.sleep(nanoseconds: UInt64(wait * 1_000_000_000))
      guard !Task.isCancelled, !hasDetailOpen else { return }
      present()
    }
  }

  private func closeDetail() {
    selectedInstalledDetailID = nil
    selectedMarketItem = nil
  }

  private var hasDetailOpen: Bool {
    switch section {
    case .library: selectedInstalledDetailID != nil
    case .market: selectedMarketItem != nil
    case .translation: false
    }
  }

  private var isMarketInitialLoading: Bool {
    section == .market
      && library.ready
      && library.marketError == nil
      && library.market.isEmpty
      && (library.marketLoading || !library.marketLoaded)
  }

  var body: some View {
    // Keep all 3 section NavigationStacks mounted so switching Style sections never tears down
    // navigation hierarchies, scroll positions, or triggers dock/layout flicker.
    ZStack {
      NavigationStack {
        installedStyles
          .background(AppDesign.canvas)
          .navigationTitle("我的风格")
          .navigationBarTitleDisplayMode(.large)
          .toolbar {
            if #available(iOS 26.0, *) {
              ToolbarItem(placement: .topBarTrailing) {
                stylesEditToggleButton
              }
              .sharedBackgroundVisibility(.hidden)
              if !stylesEditing {
                ToolbarItem(placement: .topBarTrailing) {
                  stylesImportButton
                }
              }
            } else {
              ToolbarItemGroup(placement: .topBarTrailing) {
                stylesEditToggleButton
                if !stylesEditing {
                  stylesImportButton
                }
              }
            }
          }
          .safeAreaInset(edge: .bottom, spacing: 0) {
            FloatingBottomSearchBar(
              text: $installedQuery,
              isOpen: $searchOpen,
              placeholder: "搜索风格",
              searchIdentifier: "installedStyleQuery",
              buttonIdentifier: "styleSearchToggle",
              onKeyboardEditingChanged: { onSearchActiveChanged($0) },
              hapticsEnabled: hapticsEnabled
            )
          }
          .navigationDestinationCompat(item: $selectedInstalledDetailID) { id in
            InstalledStyleDetailView(
              library: library,
              styleID: id,
              hapticsEnabled: hapticsEnabled,
              onClose: closeDetail
            )
            .id(detailOpenID)
            .cardZoomNavigationTransition(sourceID: "style-\(id)", in: styleZoomNS)
          }
      }
      .opacity(section == .library ? 1 : 0)
      .allowsHitTesting(section == .library)
      .accessibilityHidden(section != .library)
      .zIndex(section == .library ? 1 : 0)

      NavigationStack {
        marketplace
          .background(AppDesign.canvas)
          .navigationTitle("风格市场")
          .navigationBarTitleDisplayMode(.large)
          .safeAreaInset(edge: .bottom, spacing: 0) {
            FloatingBottomSearchBar(
              text: $marketQuery,
              isOpen: $searchOpen,
              placeholder: "搜索风格",
              searchIdentifier: "styleMarketQuery",
              buttonIdentifier: "styleSearchToggle",
              onKeyboardEditingChanged: { onSearchActiveChanged($0) },
              hapticsEnabled: hapticsEnabled
            )
          }
          .navigationDestinationCompat(item: $selectedMarketItem) { item in
            MarketStyleDetailView(library: library, item: item, hapticsEnabled: hapticsEnabled, onClose: closeDetail)
              .id(detailOpenID)
              .cardZoomNavigationTransition(sourceID: "market-\(item.id)", in: styleZoomNS)
          }
      }
      .opacity(section == .market ? 1 : 0)
      .allowsHitTesting(section == .market)
      .accessibilityHidden(section != .market)
      .zIndex(section == .market ? 1 : 0)

      NavigationStack {
        StyleTranslationSettingsView(
          library: library,
          editing: $translationEditing,
          isActive: section == .translation,
          configurationRevision: configurationRevision,
          hapticsEnabled: hapticsEnabled,
          onConfigureModels: onConfigureModels
        )
        .navigationTitle("翻译目标")
        .navigationBarTitleDisplayMode(.large)
        .toolbar {
          if #available(iOS 26.0, *) {
            ToolbarItem(placement: .topBarTrailing) {
              translationEditToggleButton
            }
            .sharedBackgroundVisibility(.hidden)
          } else {
            ToolbarItem(placement: .topBarTrailing) {
              translationEditToggleButton
            }
          }
        }
      }
      .opacity(section == .translation ? 1 : 0)
      .allowsHitTesting(section == .translation)
      .accessibilityHidden(section != .translation)
      .zIndex(section == .translation ? 1 : 0)
    }
    .onChange(of: hasDetailOpen) { open in
      if !open { detailClosedAt = Date() }
      onDetailActiveChanged(open)
    }
    .onChange(of: selectedInstalledDetailID) { id in
      if id == nil { closeDetail() }
    }
    .onChange(of: selectedMarketItem) { item in
      if item == nil { closeDetail() }
    }
    .onChange(of: section) { next in
      stylesEditing = false
      pendingInlineDeleteStyleID = nil
      translationEditing = false
      if next == .translation && searchOpen {
        searchOpen = false
      }
      onDetailActiveChanged(hasDetailOpen)
    }
    .onChange(of: hasRemovableStyles) { hasRemovable in
      if !hasRemovable && stylesEditing {
        withAnimation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion)) {
          stylesEditing = false
          pendingInlineDeleteStyleID = nil
        }
      }
    }
    .onChange(of: isMarketInitialLoading) { loading in
      marketLoadGate.update(loading: loading)
    }
    .onChange(of: visibleTranslationTargets.isEmpty) { empty in
      if empty && translationEditing { translationEditing = false }
    }
    .onAppear {
      if !hasDetailOpen { onDetailActiveChanged(false) }
      marketLoadGate.update(loading: isMarketInitialLoading)
    }
    .onDisappear {
      pendingDetailOpen?.cancel()
      closeDetail()
      stylesEditing = false
      pendingInlineDeleteStyleID = nil
      translationEditing = false
      onSearchActiveChanged(false)
      if !hasDetailOpen { onDetailActiveChanged(false) }
    }
    .task(id: "\(core.map(ObjectIdentifier.init).map(String.init(describing:)) ?? "nil")|\(isBusy)|\(section)|\(scenePhase)") {
      let nextCoreID = core.map(ObjectIdentifier.init)
      if connectedCoreID != nextCoreID { library.connect(core); connectedCoreID = nextCoreID }
      library.setActivityBusy(isBusy)
      if scenePhase == .active && !isBusy && section == .library {
        configurationRefreshPending = false
        await library.load(silent: true)
      }
    }
    .onChange(of: isBusy) { busy in
      library.setActivityBusy(busy)
      refreshConfigurationIfPossible()
    }
    .onChange(of: configurationRevision) { _ in
      configurationRefreshPending = true
      refreshConfigurationIfPossible()
    }
    .onChange(of: library.operation) { _ in refreshConfigurationIfPossible() }
    .fileImporter(isPresented: $importing, allowedContentTypes: [.zip], allowsMultipleSelection: false) { result in
      switch result {
      case .success(let urls): if let url = urls.first { library.pendingImport = url }
      case .failure(let error):
        if (error as NSError).code != NSUserCancelledError {
          library.installedError = error.localizedDescription
          library.error = error.localizedDescription
        }
      }
    }
  }

  private var stylesEditToggleButton: some View {
    TopBarEditToggleButton(
      editing: stylesEditing,
      disabled: library.blocked || (!hasRemovableStyles && !stylesEditing),
      identifier: "stylesEditToggle"
    ) {
      InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
      withAnimation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion)) {
        stylesEditing.toggle()
        pendingInlineDeleteStyleID = nil
        if stylesEditing {
          searchOpen = false
        }
      }
    }
  }

  private var stylesImportButton: some View {
    TopBarCircleButton(
      icon: .plus,
      iconSize: 21,
      strokeWidth: 2.1,
      tint: .primary,
      disabled: library.blocked || library.snapshot == nil,
      label: "导入风格",
      identifier: "styleImportChoose"
    ) {
      importing = true
    }
  }

  private var translationEditToggleButton: some View {
    TopBarEditToggleButton(
      editing: translationEditing,
      disabled: library.blocked || (visibleTranslationTargets.isEmpty && !translationEditing),
      identifier: "translationEditToggle"
    ) {
      InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
      withAnimation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion)) {
        translationEditing.toggle()
      }
    }
  }

  private func refreshConfigurationIfPossible() {
    guard configurationRefreshPending else { return }
    Task { @MainActor in
      guard configurationRefreshPending, !library.blocked else { return }
      configurationRefreshPending = false
      await library.load(silent: true)
    }
  }

  // MARK: - Installed Styles (S11 / S12)

  private var installedStyles: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 12) {
        StyleOperationSection(library: library, showErrors: false)
        availability

        if let snapshot = library.snapshot {
          if snapshot.packs.isEmpty {
            EmptyState(
              illustration: .styles,
              size: .page,
              title: "还没有已安装风格",
              message: "前往风格市场挑选或导入 ZIP 风格包。",
              actionTitle: "逛风格市场",
              secondaryActionTitle: "导入风格",
              action: { section = .market },
              secondaryAction: { importing = true }
            )
            .accessibilityIdentifier("stylesEmpty")
          } else if filteredStyles.isEmpty {
            let trimmed = installedQuery.trimmingCharacters(in: .whitespacesAndNewlines)
            EmptyState(
              illustration: .search,
              size: .page,
              title: String(format: interfacePreferences.localizer.text("没有匹配“%@”的风格"), trimmed),
              titleVerbatim: true,
              message: "可更换关键词，或去风格市场查找。",
              actionTitle: "清空搜索",
              actionSecondary: true,
              secondaryActionTitle: "去风格市场",
              announceNoResults: true,
              action: { installedQuery = "" },
              secondaryAction: {
                marketQuery = installedQuery
                section = .market
              }
            )
          } else {
            ForEach(Array(filteredStyles.enumerated()), id: \.element.id) { idx, style in
              StyleCardRow(
                library: library,
                style: style,
                hiddenForLift: dialogAPI.liftedHiddenCardID == "style-\(style.id)" || peelingStyleIDs.contains(style.id),
                editing: stylesEditing,
                showingInlineDelete: stylesEditing && pendingInlineDeleteStyleID == style.id,
                hapticsEnabled: hapticsEnabled,
                onTapDetail: {
                  guard !library.blocked, dialogAPI.liftedHiddenCardID != "style-\(style.id)" else { return }
                  searchOpen = false
                  openDetail { selectedInstalledDetailID = style.id }
                },
                onLongPress: { rect in
                  styleCardFrames[style.id] = rect
                  presentStyleContextMenu(for: style, rect: rect, index: idx)
                },
                onToggleInlineDelete: {
                  withAnimation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion)) {
                    pendingInlineDeleteStyleID = (pendingInlineDeleteStyleID == style.id) ? nil : style.id
                  }
                },
                onDismissInlineDelete: {
                  guard pendingInlineDeleteStyleID != nil else { return }
                  withAnimation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion)) {
                    pendingInlineDeleteStyleID = nil
                  }
                },
                onConfirmInlineDelete: { rect in
                  styleCardFrames[style.id] = rect
                  InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
                  withAnimation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion)) {
                    pendingInlineDeleteStyleID = nil
                  }
                  Task { @MainActor in
                    await performPeelRemoveStyle(style, rect: rect, index: idx)
                  }
                },
                onFrameUpdated: { rect in styleCardFrames[style.id] = rect }
              )
              .peelNeighborReaction(coordinator: peelCoordinator, scope: "styles", itemIndex: idx)
              .matchedCardSource(id: "style-\(style.id)", in: styleZoomNS)
              .transition(.peelDeparture(reduceMotion: reduceMotion))
            }
          }
        } else if !library.ready || library.installedError != nil {
          EmptyState(
            illustration: .alert,
            size: .page,
            title: "无法载入风格库",
            message: "本地已安装风格未丢失，请重试。",
            actionTitle: "重试",
            actionSecondary: true,
            retrying: library.localLoading
          ) {
            Task { await library.load() }
          }
          .accessibilityIdentifier("stylesRefresh")
        }

        if let source = library.pendingImport {
          VStack(alignment: .leading, spacing: 12) {
            Text(verbatim: StyleTextBudget.summary(source.lastPathComponent, limit: 120)).lineLimit(2)
            HStack {
              Button("取消", role: .cancel) { library.pendingImport = nil }
                .accessibilityIdentifier("styleImportCancel")
              Spacer()
              Button("导入") { Task { await library.importPending() } }
                .fontWeight(.semibold)
                .foregroundStyle(AppDesign.accent)
                .accessibilityIdentifier("styleImportSave")
            }
            .disabled(library.blocked)
          }
          .productCard()
        }
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.top, 8)
      .padding(.bottom, 20)
      .background {
        if stylesEditing && pendingInlineDeleteStyleID != nil {
          Color.clear
            .contentShape(Rectangle())
            .onTapGesture {
              withAnimation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion)) {
                pendingInlineDeleteStyleID = nil
              }
            }
        }
      }
      .animation(library.snapshot != nil ? ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion) : nil, value: filteredStyles.map(\.id))
      .animation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion), value: stylesEditing)
      .animation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion), value: pendingInlineDeleteStyleID)
    }
    .scrollDismissesKeyboard(.interactively)
    .refreshable { await library.load(silent: true) }
    .overlay {
      PeelMetalOverlayView(coordinator: peelCoordinator, scope: "styles")
        .ignoresSafeArea()
        .allowsHitTesting(false)
    }
  }

  private func presentStyleContextMenu(for style: InstalledStyle, rect: CGRect, index: Int) {
    InterfaceFeedback.cardLifted(enabled: hapticsEnabled)
    var items: [DialogAPI.MenuItem] = [
      DialogAPI.MenuItem(
        title: style.active ? "停用此风格" : "使用此风格",
        icon: style.active ? .stop : .check,
        disabled: library.blocked || (style.active ? library.capabilities?.canChangeEnabled(style) != true : library.capabilities?.canActivate(style) != true)
      ) {
        Task {
          if style.active {
            await library.setEnabled(style, enabled: false)
          } else {
            await library.activate(style)
          }
        }
      },
      DialogAPI.MenuItem(title: "查看详情", icon: .info, disabled: library.blocked) {
        searchOpen = false
        openDetail { selectedInstalledDetailID = style.id }
      },
      DialogAPI.MenuItem(title: "复制语音提示词", icon: .copy, disabled: library.blocked) {
        Task { @MainActor in
          if let detail = try? await library.detail(style.id) {
            UIPasteboard.general.string = detail.pack.prompt
            InterfaceFeedback.success(enabled: hapticsEnabled)
            dialogAPI.showTransientNotice("已复制语音提示词")
          }
        }
      },
    ]

    if style.canRemove {
      items.append(
        DialogAPI.MenuItem(
          title: "移除此风格",
          icon: .trash,
          destructive: true,
          disabled: library.blocked,
          dividerBefore: true
        ) {
          confirmRemoveStyle(style, rect: rect, index: index)
        }
      )
    }

    dialogAPI.presentLiftedContext(
      "style.contextMenu",
      cardID: "style-\(style.id)",
      sourceRect: rect,
      items: items
    ) {
      StyleCardContent(library: library, style: style, interactiveControls: false)
    }
  }

  private func confirmRemoveStyle(_ style: InstalledStyle, rect: CGRect? = nil, index: Int? = nil) {
    Task { @MainActor in
      let confirmed = await dialogAPI.confirm(
        "style.remove",
        title: "移除此风格？",
        message: "移除后可在撤销条短暂恢复。",
        confirmTitle: "移除",
        destructive: true
      )
      guard confirmed else { return }
      await performPeelRemoveStyle(style, rect: rect, index: index)
    }
  }

  private func performPeelRemoveStyle(_ style: InstalledStyle, rect: CGRect? = nil, index: Int? = nil) async {
    let frame = rect ?? styleCardFrames[style.id] ?? .zero
    let idx = index ?? filteredStyles.firstIndex(where: { $0.id == style.id }) ?? 0
    let startedPeel = peelCoordinator.triggerPeel(
      itemID: "style-\(style.id)",
      scope: "styles",
      itemIndex: idx,
      frameInOverlay: frame,
      cornerRadius: AppDesign.Radius.card,
      backTint: AppDesign.teal,
      colorScheme: colorScheme,
      reduceMotion: reduceMotion,
      cardSnapshotView: StyleCardContent(library: library, style: style, interactiveControls: false)
    )
    if startedPeel {
      peelingStyleIDs.insert(style.id)
      dialogAPI.scheduleUndoableDeletion(
        ids: [],
        message: "已移除风格",
        onRollback: {
          peelingStyleIDs.remove(style.id)
          peelCoordinator.cancel(itemIDs: ["style-\(style.id)"])
        }
      ) {
        await library.remove(style)
        return library.error == nil
      }
      try? await Task.sleep(for: PeelDeleteCoordinator.gapCloseDelay)
      guard peelingStyleIDs.contains(style.id) else { return }
      peelingStyleIDs.remove(style.id)
      withAnimation(PeelDeleteCoordinator.gapCloseSpring) {
        dialogAPI.markOptimisticallyDeleted("style-\(style.id)")
      }
    } else {
      withAnimation(ProductMotion.easeOut(PeelDeleteCoordinator.fallbackFadeDuration)) {
        dialogAPI.scheduleUndoableDeletion(
          ids: ["style-\(style.id)"],
          message: "已移除风格"
        ) {
          await library.remove(style)
          return library.error == nil
        }
      }
    }
  }

  // MARK: - Style Marketplace (S15 / S16 — Independent Loader + Card-Expand Zoom)

  private var marketplace: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 12) {
        availability

        if library.marketError != nil && !library.market.isEmpty {
          EmptyState(
            illustration: .alert,
            size: .card,
            title: "刷新失败，当前显示缓存内容",
            actionTitle: "重试",
            retrying: marketRetrying || library.marketLoading
          ) {
            retryMarket()
          }
          .productCard(padding: 4)
        }

        if (!library.ready || library.marketError != nil) && library.market.isEmpty {
          EmptyState(
            illustration: .alert,
            size: .page,
            title: "无法载入风格市场",
            message: "网络连接中断，本地风格不受影响。",
            actionTitle: "重试",
            actionSecondary: true,
            retrying: marketRetrying || library.marketLoading
          ) {
            retryMarket()
          }
          .accessibilityIdentifier("styleMarketFailed")
        } else if (library.marketLoading || !library.marketLoaded) && library.market.isEmpty {
          if marketLoadGate.visible {
            CardSkeletonList(count: 3)
          }
        } else if library.market.isEmpty {
          let trimmed = marketQuery.trimmingCharacters(in: .whitespacesAndNewlines)
          if !trimmed.isEmpty {
            EmptyState(
              illustration: .search,
              size: .page,
              title: String(format: interfacePreferences.localizer.text("没有匹配“%@”的风格"), trimmed),
              titleVerbatim: true,
              message: "可尝试更简短的关键词。",
              actionTitle: "清空搜索",
              actionSecondary: true,
              announceNoResults: true
            ) {
              marketQuery = ""
            }
            .accessibilityIdentifier("styleMarketEmpty")
          } else {
            EmptyState(
              illustration: .styles,
              size: .page,
              title: "风格市场暂无内容",
              message: "稍后可下拉刷新查看最新风格。",
              actionTitle: "重试",
              actionSecondary: true
            ) {
              retryMarket()
            }
            .accessibilityIdentifier("styleMarketEmpty")
          }
        } else {
          ForEach(library.market) { item in
            Button {
              guard !library.blocked else { return }
              searchOpen = false
              openDetail { selectedMarketItem = item }
            } label: {
              VStack(alignment: .leading, spacing: 6) {
                Text(verbatim: StyleTextBudget.summary(item.name, limit: 100))
                  .font(.body.weight(.semibold))
                  .foregroundStyle(.primary)
                  .lineLimit(1)
                if !item.description.isEmpty {
                  Text(verbatim: StyleTextBudget.summary(item.description))
                    .font(.subheadline)
                    .foregroundStyle(AppDesign.ink2)
                    .lineLimit(2)
                    .multilineTextAlignment(.leading)
                }
                if !item.authorLogin.isEmpty {
                  Text(verbatim: "@\(StyleTextBudget.summary(item.authorLogin, limit: 80))")
                    .font(.caption)
                    .foregroundStyle(AppDesign.ink2)
                    .padding(.top, 2)
                }
              }
              .frame(maxWidth: .infinity, alignment: .leading)
              .productCard()
            }
            .buttonStyle(PressFeedbackStyle())
            .matchedCardSource(id: "market-\(item.id)", in: styleZoomNS)
            .disabled(library.blocked)
            .accessibilityIdentifier("styleMarketDetail-\(item.id)")
          }

          if library.marketHasMore {
            Group {
              if library.marketLoadingMore {
                HStack(spacing: 8) {
                  ProgressView()
                    .controlSize(.small)
                  Text("正在加载更多…")
                    .font(.footnote)
                    .foregroundStyle(AppDesign.ink2)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 14)
              } else {
                Button {
                  Task { await library.loadMoreMarket() }
                } label: {
                  Text("加载更多")
                    .font(.footnote.weight(.medium))
                    .foregroundStyle(AppDesign.accent)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 14)
                    .contentShape(Rectangle())
                }
                .buttonStyle(PressFeedbackStyle())
                .onAppear {
                  Task { await library.loadMoreMarket() }
                }
              }
            }
            .accessibilityIdentifier("styleMarketLoadMore")
          }
        }
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.top, 8)
      .padding(.bottom, 20)
    }
    .scrollDismissesKeyboard(.interactively)
    .task(id: "\(marketQuery)|\(library.ready)|\(section == .market)") {
      guard section == .market, library.ready else { return }
      do {
        if !marketQuery.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
          try await Task.sleep(for: .milliseconds(280))
        }
        try Task.checkCancellation()
        await library.searchMarket(query: marketQuery)
      } catch {}
    }
    .refreshable {
      await library.searchMarket(query: marketQuery, force: true)
    }
  }

  private func retryMarket() {
    guard !marketRetrying else { return }
    marketRetrying = true
    Task { @MainActor in
      await library.searchMarket(query: marketQuery, force: true)
      marketRetrying = false
    }
  }

  private var skeletonList: some View {
    ForEach(0..<3, id: \.self) { _ in
      VStack(alignment: .leading, spacing: 10) {
        RoundedRectangle(cornerRadius: 4).fill(AppDesign.surface2).frame(width: 140, height: 16)
        RoundedRectangle(cornerRadius: 4).fill(AppDesign.surface2).frame(maxWidth: .infinity).frame(height: 12)
        RoundedRectangle(cornerRadius: 4).fill(AppDesign.surface2).frame(width: 100, height: 12)
      }
      .productCard()
      .redacted(reason: .placeholder)
    }
  }

  private var filteredStyles: [InstalledStyle] {
    let query = installedQuery.trimmingCharacters(in: .whitespacesAndNewlines)
    return (library.snapshot?.packs ?? []).filter {
      !dialogAPI.isOptimisticallyDeleted("style-\($0.id)")
        && (query.isEmpty || $0.name.localizedStandardContains(query) || $0.description.localizedStandardContains(query))
    }
  }

  @ViewBuilder private var availability: some View {
    if let onConfigureModels, let capabilities = library.capabilities {
      let textModelReady = capabilities.developerMode
        && capabilities.pipelineMode == "traditional"
        && capabilities.llm.configured
        && capabilities.llm.providerSupported
      if !textModelReady {
        Button(action: onConfigureModels) {
          HStack(spacing: 10) {
            IconTile(icon: .sliders, size: 30)
            Text("设置文字模型")
              .font(.subheadline.weight(.medium))
              .foregroundStyle(.primary)
            Spacer()
            KubaiIconView(.chevR, size: 15, strokeWidth: 2.1, color: AppDesign.ink3)
          }
          .productCard(padding: 12)
        }
        .buttonStyle(PressFeedbackStyle())
        .disabled(library.blocked || isBusy)
        .accessibilityIdentifier("styleConfigureModels")
      }
    }
  }
}

// MARK: - Fixed-Geometry Style Card (Zero Layout Jump Across All States)

private struct StyleCardContent: View {
  @ObservedObject var library: StyleLibrary
  let style: InstalledStyle
  var interactiveControls: Bool = true
  var hideActionControl: Bool = false
  @Environment(\.dynamicTypeSize) private var typeSize
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var activating: Bool { library.activatingStyleID == style.id }

  var body: some View {
    Group {
      if typeSize.isAccessibilitySize {
        VStack(alignment: .leading, spacing: 10) {
          leftInfo
          if !hideActionControl {
            actionControl
          }
        }
      } else {
        HStack(alignment: .center, spacing: 12) {
          leftInfo
          if !hideActionControl {
            actionControl
          }
        }
      }
    }
    .padding(14)
    .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: AppDesign.Radius.card, style: .continuous))
    .overlay(
      RoundedRectangle(cornerRadius: AppDesign.Radius.card, style: .continuous)
        .strokeBorder(style.active ? AppDesign.accentBorder : AppDesign.outline, lineWidth: 1)
    )
    .animation(ProductMotion.resolve(ProductMotion.settle, reduce: reduceMotion), value: style.active)
  }

  private var leftInfo: some View {
    HStack(alignment: .center, spacing: 12) {
      IconTile(icon: .sparkles, size: 36)
      VStack(alignment: .leading, spacing: 3) {
        Text(verbatim: StyleTextBudget.summary(style.name, limit: 100))
          .font(.body.weight(.semibold))
          .foregroundStyle(.primary)
          .lineLimit(1)
        Text(verbatim: StyleTextBudget.summary(style.description))
          .font(.footnote)
          .foregroundStyle(AppDesign.ink2)
          .lineLimit(2)
          .multilineTextAlignment(.leading)
          .frame(minHeight: 32, alignment: .topLeading)
      }
      .frame(maxWidth: .infinity, alignment: .leading)
    }
  }

  private var actionControl: some View {
    FixedActionPill(
      title: style.active ? "使用中" : "使用",
      active: style.active,
      busy: false,
      disabled: !interactiveControls || style.active || library.blocked || library.capabilities?.canActivate(style) != true,
      width: 80
    ) {
      Task { await library.activate(style) }
    }
    .accessibilityLabel(style.active ? "当前使用" : "使用此风格")
    .accessibilityIdentifier("styleUse-\(style.id)")
  }
}

private struct StyleCardRow: View {
  @ObservedObject var library: StyleLibrary
  let style: InstalledStyle
  let hiddenForLift: Bool
  let editing: Bool
  let showingInlineDelete: Bool
  let hapticsEnabled: Bool
  let onTapDetail: () -> Void
  let onLongPress: (CGRect) -> Void
  let onToggleInlineDelete: () -> Void
  let onDismissInlineDelete: () -> Void
  let onConfirmInlineDelete: (CGRect) -> Void
  var onFrameUpdated: ((CGRect) -> Void)? = nil

  @State private var frameBox = ViewFrameBox()
  @State private var pressed = false
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    HStack(alignment: .center, spacing: 8) {
      if editing && style.canRemove {
        Button {
          InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
          onToggleInlineDelete()
        } label: {
          ZStack {
            Circle()
              .fill(AppDesign.danger)
              .frame(width: 24, height: 24)
            RoundedRectangle(cornerRadius: 1.25, style: .continuous)
              .fill(.white)
              .frame(width: 12, height: 2.4)
          }
          .frame(width: 44, height: 44)
          .contentShape(Circle())
        }
        .padding(.leading, -8)
        .buttonStyle(PressFeedbackStyle(scale: 0.90))
        .disabled(library.blocked)
        .opacity(library.blocked ? 0.45 : 1)
        .accessibilityLabel("删除")
        .accessibilityIdentifier("styleEditDeleteToggle-\(style.id)")
        .transition(reduceMotion ? .opacity : .move(edge: .leading).combined(with: .opacity))
      }

      StyleCardContent(
        library: library,
        style: style,
        interactiveControls: !editing,
        hideActionControl: editing && showingInlineDelete
      )
      .background(FrameCaptureAnchor(box: frameBox))
      .contentShape(RoundedRectangle(cornerRadius: AppDesign.Radius.card, style: .continuous))
      // Same pressed look as PressFeedbackStyle; the card keeps its own tap and long press.
      .scaleEffect(pressed && !reduceMotion ? 0.965 : 1)
      .opacity(pressed ? 0.84 : 1)
      .animation(ProductMotion.resolve(pressed ? ProductMotion.press : ProductMotion.spring, reduce: reduceMotion), value: pressed)
      .onTapGesture {
        if editing {
          onDismissInlineDelete()
        } else {
          onTapDetail()
        }
      }
      .onLongPressGesture(minimumDuration: 0.36, perform: {
        guard !editing else { return }
        let rect = frameBox.globalFrame
        onFrameUpdated?(rect)
        onLongPress(rect)
      }, onPressingChanged: { pressed = $0 })
      .accessibilityIdentifier("styleDetail-\(style.id)")

      if editing && style.canRemove && showingInlineDelete {
        Button {
          let rect = frameBox.globalFrame
          onFrameUpdated?(rect)
          onConfirmInlineDelete(rect)
        } label: {
          Text("删除")
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(.white)
            .lineLimit(1)
            .fixedSize(horizontal: true, vertical: false)
            .padding(.horizontal, 16)
            .frame(minHeight: 40)
            .background(AppDesign.danger, in: Capsule())
        }
        .buttonStyle(PressFeedbackStyle(scale: 0.94))
        .disabled(library.blocked)
        .accessibilityLabel("删除")
        .accessibilityIdentifier("styleInlineDeleteConfirm-\(style.id)")
        .transition(reduceMotion ? .opacity : .move(edge: .trailing).combined(with: .opacity))
      }
    }
    .opacity(hiddenForLift ? 0 : 1)
    .animation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion), value: editing)
    .animation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion), value: showingInlineDelete)
  }
}

struct StyleOperationSection: View {
  @ObservedObject var library: StyleLibrary
  var showErrors: Bool = true
  var inListRow: Bool = false

  private var visibleError: String? {
    showErrors ? (library.installedError ?? library.error) : nil
  }

  var body: some View {
    if library.operation != nil || visibleError != nil || library.notice != nil {
      let content = VStack(alignment: .leading, spacing: 8) {
        if let operation = library.operation {
          HStack(spacing: 8) {
            ProgressView()
              .controlSize(.small)
            Text(LocalizedStringKey(operation))
              .font(.footnote)
              .foregroundStyle(AppDesign.ink2)
              .lineLimit(2)
            Spacer(minLength: 4)
            if library.canCancelRead {
              Button("取消") { library.cancelRead() }
                .font(.footnote.weight(.medium))
                .foregroundStyle(AppDesign.accent)
                .lineLimit(1)
                .fixedSize(horizontal: true, vertical: false)
                .buttonStyle(.plain)
                .accessibilityIdentifier("stylesCancelRead")
            }
          }
          .accessibilityIdentifier("stylesLoading")
        }
        if visibleError != nil {
          Text("暂时未能完成，请稍后重试。")
            .font(.footnote)
            .foregroundStyle(AppDesign.ink2)
            .lineLimit(2)
            .accessibilityIdentifier("stylesError")
        }
        if let notice = library.notice {
          Text(LocalizedStringKey(notice))
            .font(.footnote)
            .foregroundStyle(AppDesign.ink2)
            .lineLimit(3)
            .accessibilityIdentifier("stylesNotice")
        }
      }
      .frame(maxWidth: .infinity, alignment: .leading)

      if inListRow {
        content
      } else {
        content.productCard(padding: 14)
      }
    }
  }
}

// MARK: - Installed Style Detail (S13 — Card-Expand Fullscreen) & Prompt/Examples Subpage (S14 — Standard Push)

private struct InstalledStyleDetailView: View {
  @ObservedObject var library: StyleLibrary
  let styleID: String
  let hapticsEnabled: Bool
  let onClose: () -> Void

  @ObservedObject private var dialogAPI = DialogAPI.shared
  @StateObject private var loadGate = DelayedLoadingGate()
  @EnvironmentObject private var interfacePreferences: InterfacePreferences
  @State private var detail: StyleDetail?
  @State private var error: String?
  @State private var loading = false
  @State private var promptRouteTab: StylePromptSubpageTab?

  private var installed: InstalledStyle? {
    library.snapshot?.packs.first { $0.id == styleID }
  }

  private func load() async {
    loading = true
    loadGate.update(loading: detail == nil)
    defer { loading = false; loadGate.update(loading: false) }
    do { detail = try await library.detail(styleID); error = nil }
    catch is CancellationError {} catch { self.error = error.localizedDescription }
  }

  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassCardExpandNavBar(title: "风格详情") {
        onClose()
      }

      ScrollView {
        VStack(alignment: .leading, spacing: 18) {
          StyleOperationSection(library: library)
          if detail == nil && error != nil {
            EmptyState(
              illustration: .alert,
              size: .page,
              title: "无法载入风格详情",
              message: "风格内容未受影响，请重试。",
              actionTitle: "重试",
              actionSecondary: true,
              retrying: loading
            ) {
              Task { await load() }
            }
            .accessibilityIdentifier("styleDetailError")
          } else if detail == nil && loadGate.visible {
            DetailSkeletonView()
          }
          if let detail {
            VStack(alignment: .leading, spacing: 6) {
              Text(verbatim: StyleTextBudget.summary(detail.pack.name, limit: 100))
                .font(.title3.weight(.semibold))
              if !detail.pack.description.isEmpty {
                Text(verbatim: detail.pack.description)
                  .font(.subheadline)
                  .foregroundStyle(AppDesign.ink2)
              }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .productCard()

            SettingsCard(title: "内容") {
              Button { promptRouteTab = .prompt } label: {
                HStack(spacing: 12) {
                  VStack(alignment: .leading, spacing: 3) {
                    Text("语音提示词").font(.body).foregroundStyle(.primary)
                    Text(verbatim: StyleTextBudget.summary(detail.pack.prompt, limit: 80))
                      .font(.caption)
                      .foregroundStyle(AppDesign.ink2)
                      .lineLimit(2)
                  }
                  Spacer()
                  KubaiIconView(.chevR, size: 15, strokeWidth: 2.1, color: AppDesign.ink3)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                .frame(minHeight: AppDesign.rowMinHeight)
                .contentShape(Rectangle())
              }
              .buttonStyle(RowPressStyle())

              Divider().padding(.leading, 16)

              Button { promptRouteTab = .examples } label: {
                HStack(spacing: 12) {
                  VStack(alignment: .leading, spacing: 3) {
                    Text("使用示例").font(.body).foregroundStyle(.primary)
                    Text(String(format: interfacePreferences.localizer.text("%ld 组输入输出示例"), detail.pack.examples.count))
                      .font(.caption)
                      .monospacedDigit()
                      .foregroundStyle(AppDesign.ink2)
                  }
                  Spacer()
                  KubaiIconView(.chevR, size: 15, strokeWidth: 2.1, color: AppDesign.ink3)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                .frame(minHeight: AppDesign.rowMinHeight)
                .contentShape(Rectangle())
              }
              .buttonStyle(RowPressStyle())
            }

            SettingsCard(title: "信息") {
              infoRow("版本", value: detail.pack.version)
              Divider().padding(.leading, 16)
              infoRow("基础模式", value: detail.pack.baseMode)
              if let author = detail.pack.author, !author.isEmpty {
                Divider().padding(.leading, 16)
                infoRow("作者", value: author)
              }
              if let model = detail.pack.recommendedModel, !model.isEmpty {
                Divider().padding(.leading, 16)
                infoRow("推荐模型", value: model)
              }
            }
          }

          if let installed {
            VStack(spacing: 0) {
              Button {
                Task { await library.setEnabled(installed, enabled: !installed.enabled) }
              } label: {
                Text(installed.enabled ? "停用此风格" : "启用此风格")
                  .font(.body)
                  .foregroundStyle(AppDesign.accent)
                  .frame(maxWidth: .infinity, minHeight: AppDesign.rowMinHeight, alignment: .leading)
                  .padding(.horizontal, 16)
                  .contentShape(Rectangle())
              }
              .buttonStyle(RowPressStyle())
              .disabled(library.blocked || library.capabilities?.canChangeEnabled(installed) != true)

              if installed.canRemove {
                Divider().padding(.leading, 16)
                Button(role: .destructive) {
                  confirmRemove(installed)
                } label: {
                  Text("移除此风格")
                    .font(.body)
                    .foregroundStyle(AppDesign.danger)
                    .frame(maxWidth: .infinity, minHeight: AppDesign.rowMinHeight, alignment: .leading)
                    .padding(.horizontal, 16)
                    .contentShape(Rectangle())
                }
                .buttonStyle(RowPressStyle())
                .disabled(library.blocked)
              }
            }
            .groupedInsetCard()
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 8)
        .padding(.bottom, 28)
      }
      .refreshable { await load() }
    }
    .background(AppDesign.canvas)
    .navigationBarBackButtonHidden(true)
    .toolbar(.hidden, for: .navigationBar)
    .safeAreaInset(edge: .bottom) {
      if let installed {
        StylePrimaryAction(
          title: installed.active ? "当前使用" : "使用此风格",
          current: installed.active,
          disabled: library.blocked || installed.active,
          busy: library.activatingStyleID == installed.id,
          hapticsEnabled: hapticsEnabled,
          identifier: "styleActivate-" + styleID
        ) {
          if library.capabilities?.canActivate(installed) == false {
            DialogAPI.shared.showTransientNotice("请在开发者模式中配置文字模型后使用此风格。", isError: true)
          } else {
            Task { await library.activate(installed) }
          }
        }
      }
    }
    .navigationDestinationCompat(item: $promptRouteTab) { initialTab in
      if let detail {
        StylePromptExamplesView(
          detail: detail,
          initialTab: initialTab,
          hapticsEnabled: hapticsEnabled
        )
      }
    }
    .task { await load() }
  }

  private func infoRow(_ title: String, value: String) -> some View {
    HStack {
      Text(LocalizedStringKey(title)).font(.body).foregroundStyle(.primary)
      Spacer()
      Text(verbatim: value).font(.body).foregroundStyle(AppDesign.ink2).monospacedDigit()
    }
    .padding(.horizontal, 16)
    .frame(minHeight: AppDesign.rowMinHeight)
  }

  private func confirmRemove(_ style: InstalledStyle) {
    Task { @MainActor in
      let confirmed = await dialogAPI.confirm(
        "style.remove",
        title: "移除此风格？",
        message: "移除后可在撤销条短暂恢复。",
        confirmTitle: "移除",
        destructive: true
      )
      guard confirmed else { return }
      onClose()
      dialogAPI.scheduleUndoableDeletion(
        ids: ["style-\(style.id)"],
        message: "已移除风格"
      ) {
        await library.remove(style)
        return library.error == nil
      }
    }
  }
}

private enum StylePromptSubpageTab: String, Hashable {
  case prompt, examples
}

private struct StylePromptExamplesView: View {
  let detail: StyleDetail
  let initialTab: StylePromptSubpageTab
  let hapticsEnabled: Bool

  @State private var tab: StylePromptSubpageTab
  @EnvironmentObject private var interfacePreferences: InterfacePreferences
  @ObservedObject private var dialogAPI = DialogAPI.shared
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  init(detail: StyleDetail, initialTab: StylePromptSubpageTab, hapticsEnabled: Bool) {
    self.detail = detail
    self.initialTab = initialTab
    self.hapticsEnabled = hapticsEnabled
    _tab = State(initialValue: initialTab)
  }

  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassSubpageNavBar(title: tab == .examples ? "使用示例" : "语音提示词") {
        LiquidGlassCircleButton(
          icon: .copy,
          size: 44,
          iconSize: 18,
          tint: .primary,
          label: "复制内容"
        ) {
          let content: String
          if tab == .prompt {
            content = detail.pack.prompt
          } else {
            content = detail.pack.examples.map { "\($0.input)\n→ \($0.output)" }.joined(separator: "\n\n")
          }
          UIPasteboard.general.string = content
          InterfaceFeedback.success(enabled: hapticsEnabled)
          dialogAPI.showTransientNotice("已复制")
        }
      }

      ScrollView {
        VStack(alignment: .leading, spacing: 16) {
          OpenLessSegmentedControl(
            items: [(.prompt, "语音提示词"), (.examples, "使用示例")],
            selection: $tab,
            hapticsEnabled: hapticsEnabled
          )

          if tab == .prompt {
            VStack(alignment: .leading, spacing: 10) {
              HStack {
                Text("语音提示词").font(.subheadline.weight(.semibold))
                Spacer()
                Text(verbatim: "v\(detail.pack.version)")
                  .font(.caption)
                  .monospacedDigit()
                  .foregroundStyle(AppDesign.ink2)
              }
              Text(verbatim: detail.pack.prompt.isEmpty ? "（空）" : detail.pack.prompt)
                .font(.body)
                .lineSpacing(5)
                .textSelection(.enabled)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .productCard()

            if !detail.pack.selectionPrompt.isEmpty {
              VStack(alignment: .leading, spacing: 8) {
                Text("选区提示词").font(.subheadline.weight(.semibold))
                Text(verbatim: detail.pack.selectionPrompt)
                  .font(.subheadline)
                  .foregroundStyle(AppDesign.ink2)
                  .textSelection(.enabled)
              }
              .frame(maxWidth: .infinity, alignment: .leading)
              .productCard()
            }

            if !detail.pack.voiceEditPrompt.isEmpty {
              VStack(alignment: .leading, spacing: 8) {
                Text("语音编辑提示词").font(.subheadline.weight(.semibold))
                Text(verbatim: detail.pack.voiceEditPrompt)
                  .font(.subheadline)
                  .foregroundStyle(AppDesign.ink2)
                  .textSelection(.enabled)
              }
              .frame(maxWidth: .infinity, alignment: .leading)
              .productCard()
            }
          } else if detail.pack.examples.isEmpty {
            EmptyState(
              illustration: .notes,
              size: .page,
              title: "暂无使用示例",
              message: "此风格未附带输入输出示例。"
            )
          } else {
            ForEach(Array(detail.pack.examples.enumerated()), id: \.offset) { idx, example in
              VStack(alignment: .leading, spacing: 10) {
                Text(example.title ?? String(format: interfacePreferences.localizer.text("示例 %ld"), idx + 1))
                  .font(.caption.weight(.semibold))
                  .foregroundStyle(AppDesign.ink2)
                VStack(alignment: .leading, spacing: 4) {
                  Text("口述原文").font(.caption).foregroundStyle(AppDesign.ink2)
                  Text(verbatim: example.input).font(.subheadline).foregroundStyle(AppDesign.ink2)
                }
                Divider()
                VStack(alignment: .leading, spacing: 4) {
                  Text("润色输出").font(.caption).foregroundStyle(AppDesign.accent)
                  Text(verbatim: example.output).font(.body)
                }
              }
              .frame(maxWidth: .infinity, alignment: .leading)
              .productCard()
            }
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 8)
        .padding(.bottom, 28)
        .animation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion), value: tab)
      }
    }
    .background(AppDesign.canvas)
  }
}

// MARK: - Market Style Detail (S16 — Card-Expand Fullscreen Zoom Transition)

private struct MarketStyleDetailView: View {
  @ObservedObject var library: StyleLibrary
  let item: MarketStyle
  let hapticsEnabled: Bool
  let onClose: () -> Void

  @ObservedObject private var dialogAPI = DialogAPI.shared
  @StateObject private var loadGate = DelayedLoadingGate()
  @EnvironmentObject private var interfacePreferences: InterfacePreferences
  @State private var detail: MarketStyleDetail?
  @State private var error: String?
  @State private var loading = false

  private var summary: MarketStyle { detail?.summary ?? item }

  private func load() async {
    loading = true
    loadGate.update(loading: detail == nil)
    defer { loading = false; loadGate.update(loading: false) }
    do { detail = try await library.marketDetail(item.id); error = nil }
    catch is CancellationError {} catch { self.error = error.localizedDescription }
  }

  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassCardExpandNavBar(title: "市场详情") {
        onClose()
      }

      ScrollView {
        VStack(alignment: .leading, spacing: 18) {
          StyleOperationSection(library: library)

          VStack(alignment: .leading, spacing: 6) {
            Text(verbatim: StyleTextBudget.summary(summary.name, limit: 100))
              .font(.title3.weight(.semibold))
            if !summary.description.isEmpty {
              Text(verbatim: summary.description)
                .font(.subheadline)
                .foregroundStyle(AppDesign.ink2)
            }
            Text("@\(summary.authorLogin) · \(interfacePreferences.localizer.marketplaceCounts(downloads: summary.downloadCount, likes: summary.likeCount))")
              .font(.caption)
              .monospacedDigit()
              .foregroundStyle(AppDesign.ink2)
              .padding(.top, 4)
          }
          .frame(maxWidth: .infinity, alignment: .leading)
          .productCard()

          if error != nil {
            EmptyState(
              illustration: .alert,
              size: .card,
              title: "无法载入风格详情",
              actionTitle: "重试",
              retrying: loading
            ) {
              Task { await load() }
            }
            .productCard(padding: 4)
            .accessibilityIdentifier("styleMarketDetailError")
          } else if detail == nil && loadGate.visible {
            CardSkeletonList(count: 1)
          }

          if let detail {
            SettingsCard(title: "内容") {
              VStack(alignment: .leading, spacing: 6) {
                Text("提示词").font(.subheadline.weight(.semibold))
                Text(verbatim: detail.prompt)
                  .font(.subheadline)
                  .foregroundStyle(AppDesign.ink2)
                  .textSelection(.enabled)
              }
              .frame(maxWidth: .infinity, alignment: .leading)
              .padding(16)
            }
          }

          SettingsCard(title: "信息") {
            infoRow("版本", value: summary.version)
            Divider().padding(.leading, 16)
            infoRow("基础模式", value: summary.baseMode)
            Divider().padding(.leading, 16)
            infoRow("作者", value: summary.authorLogin)
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 8)
        .padding(.bottom, 28)
      }
      .refreshable { await load() }
    }
    .background(AppDesign.canvas)
    .navigationBarBackButtonHidden(true)
    .toolbar(.hidden, for: .navigationBar)
    .safeAreaInset(edge: .bottom) {
      if let installed = library.snapshot?.packs.first(where: { $0.originPackId == item.id || $0.id == item.id }) {
        StylePrimaryAction(
          title: installed.active ? "当前使用" : "使用此风格",
          current: installed.active,
          disabled: library.blocked || installed.active,
          busy: library.activatingStyleID == installed.id,
          hapticsEnabled: hapticsEnabled,
          identifier: "styleMarketUseInstalled"
        ) {
          if library.capabilities?.canActivate(installed) == false {
            DialogAPI.shared.showTransientNotice("请在开发者模式中配置文字模型后使用此风格。", isError: true)
          } else {
            Task { await library.activate(installed) }
          }
        }
      } else {
        StylePrimaryAction(
          title: "下载并安装",
          disabled: library.blocked,
          busy: library.operation != nil,
          hapticsEnabled: hapticsEnabled,
          identifier: "styleMarketInstall"
        ) {
          Task { @MainActor in
            let confirmed = await dialogAPI.confirm(
              "style.install",
              title: "添加到风格库？",
              confirmTitle: "下载并安装"
            )
            if confirmed {
              let installed = await library.install(item.id, displayName: summary.name)
              if installed { InterfaceFeedback.success(enabled: hapticsEnabled) }
            }
          }
        }
      }
    }
    .task(id: item.id) { await load() }
  }

  private func infoRow(_ title: String, value: String) -> some View {
    HStack {
      Text(LocalizedStringKey(title)).font(.body).foregroundStyle(.primary)
      Spacer()
      Text(verbatim: value).font(.body).foregroundStyle(AppDesign.ink2).monospacedDigit()
    }
    .padding(.horizontal, 16)
    .frame(minHeight: AppDesign.rowMinHeight)
  }
}

private struct StylePrimaryAction: View {
  let title: String
  var current = false
  let disabled: Bool
  var busy = false
  var hapticsEnabled = true
  let identifier: String
  let action: () -> Void

  var body: some View {
    Button {
      InterfaceFeedback.expansionChanged(enabled: hapticsEnabled)
      action()
    } label: {
      HStack(spacing: 6) {
        if busy {
          ProgressView().tint(.white).controlSize(.small)
        } else if current {
          KubaiIconView(.check, size: 16, strokeWidth: 2.4, color: .white)
        }
        Text(LocalizedStringKey(title))
          .font(.body.weight(.semibold))
          .lineLimit(1)
          .minimumScaleFactor(0.8)
      }
      .foregroundStyle(.white)
      .frame(maxWidth: .infinity, minHeight: 50)
      // Background lives inside the label so the whole capsule scales and dims on press.
      .background(current ? AppDesign.success : AppDesign.accent, in: Capsule())
      .contentShape(Capsule())
    }
    .buttonStyle(PressFeedbackStyle(scale: 0.96))
    .opacity((disabled || busy) && !current ? 0.55 : 1)
    .disabled(disabled || busy)
    .animation(.easeOut(duration: 0.18), value: busy)
    .accessibilityIdentifier(identifier)
    .padding(.horizontal, AppDesign.Space.page)
    .padding(.vertical, 10)
    .background(
      LinearGradient(
        colors: [AppDesign.canvas.opacity(0), AppDesign.canvas.opacity(0.95), AppDesign.canvas],
        startPoint: .top,
        endPoint: .bottom
      )
      .ignoresSafeArea(edges: .bottom)
    )
  }
}

private enum StyleTextBudget {
  struct Page {
    let text: String
    let end: String.Index
    let hasNext: Bool
  }
  static func summary(_ value: String, limit: Int = 160) -> String {
    let text = page(value, from: value.unicodeScalars.startIndex, limit: limit, lines: 2)
    return text.text + (text.hasNext ? "…" : "")
  }
  static func page(_ value: String, from start: String.Index,
    limit: Int = 1200, lines: Int = 24) -> Page {
    let scalars = value.unicodeScalars
    var end = start
    var units = 0
    var breaks = 0
    while end < scalars.endIndex {
      let scalar = scalars[end]
      let size = scalar.value > 0xffff ? 2 : 1
      guard units + size <= limit else { break }
      units += size
      scalars.formIndex(after: &end)
      if [0x0a, 0x0b, 0x0c, 0x0d, 0x85, 0x2028, 0x2029].contains(scalar.value) {
        breaks += 1
        if breaks >= lines { break }
      }
    }
    return Page(text: String(scalars[start..<end]), end: end, hasNext: end < scalars.endIndex)
  }
}
