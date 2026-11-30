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
  var navigationTitle: String { title }
}

private enum StyleNavigationRoute: Hashable {
  case installed(String)
  case market(String)
}

/// The tab and Settings shortcut share the same native surface and Core consumer.
struct StyleLibraryView: View {
  let core: CoreBridge?
  let isBusy: Bool
  let configurationRevision: Int
  let onConfigureModels: (() -> Void)?
  var onSearchActiveChanged: (Bool) -> Void = { _ in }
  var hapticsEnabled: Bool = true

  @StateObject private var library: StyleLibrary
  @ObservedObject private var dialogAPI = DialogAPI.shared
  @Binding var section: StyleLibrarySection
  @State private var importing = false
  @State private var translationEditing = false
  @State private var marketQuery = ""
  @State private var installedQuery = ""
  @State private var searchOpen = false
  @State private var connectedCoreID: ObjectIdentifier?
  @State private var configurationRefreshPending = false
  @State private var selectedInstalledDetailID: String?
  @State private var selectedMarketItem: MarketStyle?
  @State private var marketRetrying = false
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  init(
    core: CoreBridge?,
    isBusy: Bool,
    section: Binding<StyleLibrarySection>,
    configurationRevision: Int = 0,
    onConfigureModels: (() -> Void)? = nil,
    onSearchActiveChanged: @escaping (Bool) -> Void = { _ in },
    hapticsEnabled: Bool = true
  ) {
    self._section = section
    self.core = core
    self.isBusy = isBusy
    self.configurationRevision = configurationRevision
    self.onConfigureModels = onConfigureModels
    self.onSearchActiveChanged = onSearchActiveChanged
    self.hapticsEnabled = hapticsEnabled
    _library = StateObject(wrappedValue: StyleLibrary(core: core))
  }

  private var activeSearchText: Binding<String> {
    section == .market ? $marketQuery : $installedQuery
  }

  var body: some View {
    VStack(spacing: 0) {
      topNavBar

      Group {
        switch section {
        case .library: installedStyles
        case .market: marketplace
        case .translation:
          StyleTranslationSettingsView(
            library: library,
            editing: $translationEditing,
            hapticsEnabled: hapticsEnabled,
            onConfigureModels: onConfigureModels
          )
        }
      }
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    }
    .background(AppDesign.canvas.ignoresSafeArea())
    .navigationTitle("")
    .toolbar(.hidden, for: .navigationBar)
    .safeAreaInset(edge: .bottom, spacing: 0) {
      if section != .translation {
        FloatingBottomSearchBar(
          text: activeSearchText,
          isOpen: $searchOpen,
          placeholder: "搜索风格",
          searchIdentifier: section == .market ? "styleMarketQuery" : "installedStyleQuery",
          buttonIdentifier: "styleSearchToggle",
          hapticsEnabled: hapticsEnabled
        )
      }
    }
    .navigationDestination(isPresented: Binding(
      get: { selectedInstalledDetailID != nil },
      set: { if !$0 { selectedInstalledDetailID = nil } }
    )) {
      if let id = selectedInstalledDetailID {
        InstalledStyleDetailView(
          library: library,
          styleID: id,
          hapticsEnabled: hapticsEnabled,
          onRemoved: { selectedInstalledDetailID = nil }
        )
      }
    }
    .navigationDestination(isPresented: Binding(
      get: { selectedMarketItem != nil },
      set: { if !$0 { selectedMarketItem = nil } }
    )) {
      if let item = selectedMarketItem {
        MarketStyleDetailView(library: library, item: item, hapticsEnabled: hapticsEnabled)
      }
    }
    .onChange(of: searchOpen) { open in onSearchActiveChanged(open) }
    .onChange(of: section) { next in
      translationEditing = false
      if next == .translation && searchOpen {
        searchOpen = false
      }
    }
    .onDisappear {
      translationEditing = false
      onSearchActiveChanged(false)
    }
    .task(id: core.map(ObjectIdentifier.init)) {
      let nextCoreID = core.map(ObjectIdentifier.init)
      if connectedCoreID != nextCoreID { library.connect(core); connectedCoreID = nextCoreID }
      library.setActivityBusy(isBusy)
      await library.load(silent: true)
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
        if (error as NSError).code != NSUserCancelledError { library.error = error.localizedDescription }
      }
    }
  }

  private var topNavBar: some View {
    HStack(spacing: 8) {
      Color.clear.frame(width: 44, height: 44)
      Spacer(minLength: 4)
      if section == .library {
        LiquidGlassCircleButton(
          icon: .plus,
          size: 38,
          iconSize: 18,
          strokeWidth: 2.1,
          disabled: library.blocked || library.snapshot == nil,
          label: "导入风格",
          identifier: "styleImportChoose"
        ) {
          importing = true
        }
      } else if section == .translation {
        LiquidGlassNavCapsule {
          Button(translationEditing ? "完成" : "编辑") {
            InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
            withAnimation(ProductMotion.resolve(ProductMotion.spring, reduce: reduceMotion)) {
              translationEditing.toggle()
            }
          }
          .font(.footnote.weight(translationEditing ? .semibold : .medium))
          .foregroundStyle(translationEditing ? AppDesign.accent : .primary)
          .padding(.horizontal, 10)
          .frame(minHeight: 36)
          .disabled(library.blocked)

          Divider().frame(height: 16)

          Button {
            openTranslationPicker()
          } label: {
            KubaiIconView(.plus, size: 17, strokeWidth: 2.1, color: .primary)
              .frame(width: 34, height: 36)
          }
          .disabled(library.blocked || library.translation == nil)
          .accessibilityLabel("添加翻译目标")
          .accessibilityIdentifier("addTranslationTarget")
        }
      } else {
        Color.clear.frame(width: 44, height: 44)
      }
    }
    .overlay {
      Text(LocalizedStringKey(section.navigationTitle))
        .font(.system(size: 17, weight: .semibold))
        .allowsHitTesting(false)
    }
    .frame(height: 44)
    .padding(.horizontal, 14)
    .padding(.vertical, 4)
  }

  private func openTranslationPicker() {
    dialogAPI.sheet("translation.picker") {
      TranslationTargetPickerView(library: library)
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
      LazyVStack(alignment: .leading, spacing: 12) {
        StyleOperationSection(library: library)
        availability

        if let snapshot = library.snapshot {
          if snapshot.packs.isEmpty {
            EmptyState(
              illustration: .history,
              title: "还没有已安装风格",
              message: "前往风格市场挑选适合的润色风格。",
              actionTitle: "逛风格市场"
            ) {
              section = .market
            }
            .accessibilityIdentifier("stylesEmpty")
          } else if filteredStyles.isEmpty {
            EmptyState(
              illustration: .search,
              title: "没有匹配的风格",
              actionTitle: "清空搜索",
              actionSecondary: true
            ) {
              installedQuery = ""
            }
          } else {
            ForEach(filteredStyles) { style in
              StyleCardRow(
                library: library,
                style: style,
                hiddenForLift: dialogAPI.liftedHiddenCardID == "style-\(style.id)",
                hapticsEnabled: hapticsEnabled,
                onTapDetail: {
                  guard !library.blocked else { return }
                  selectedInstalledDetailID = style.id
                },
                onLongPress: { rect in
                  presentStyleContextMenu(for: style, rect: rect)
                }
              )
              .transition(.peelDeparture(reduceMotion: reduceMotion))
            }
          }
        } else if library.silentReading {
          skeletonList
        } else if library.operation == nil {
          EmptyState(
            illustration: .alert,
            title: "风格库暂不可用，请稍后重试。",
            actionTitle: "重新载入",
            actionSecondary: true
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
      .padding(.bottom, 84)
    }
    .scrollDismissesKeyboard(.interactively)
    .refreshable { await library.load(silent: true) }
  }

  private func presentStyleContextMenu(for style: InstalledStyle, rect: CGRect) {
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
        selectedInstalledDetailID = style.id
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
          confirmRemoveStyle(style)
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

  private func confirmRemoveStyle(_ style: InstalledStyle) {
    Task { @MainActor in
      let confirmed = await dialogAPI.confirm(
        "style.remove",
        title: "移除此风格？",
        message: "移除后可在撤销条短暂恢复。",
        confirmTitle: "移除",
        destructive: true
      )
      guard confirmed else { return }
      withAnimation(ProductMotion.resolve(ProductMotion.settle, reduce: reduceMotion)) {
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

  // MARK: - Style Marketplace (S15 / S16)

  private var marketplace: some View {
    ScrollView {
      LazyVStack(alignment: .leading, spacing: 12) {
        availability

        if library.error != nil && library.market.isEmpty {
          EmptyState(
            illustration: .alert,
            title: "暂时无法加载风格市场",
            message: "网络连接中断，本地已安装风格不受影响。",
            actionTitle: marketRetrying ? "重试中…" : "重试",
            actionSecondary: true,
            retrying: marketRetrying
          ) {
            retryMarket()
          }
          .accessibilityIdentifier("styleMarketFailed")
        } else if !library.marketLoaded || library.marketQuery != marketQuery {
          skeletonList
        } else if library.market.isEmpty {
          EmptyState(
            illustration: .search,
            title: "没有匹配的风格",
            actionTitle: marketQuery.isEmpty ? nil : "清空搜索",
            actionSecondary: true
          ) {
            marketQuery = ""
          }
          .accessibilityIdentifier("styleMarketEmpty")
        } else {
          ForEach(library.market) { item in
            Button {
              guard !library.blocked else { return }
              selectedMarketItem = item
            } label: {
              VStack(alignment: .leading, spacing: 6) {
                Text(verbatim: StyleTextBudget.summary(item.name, limit: 100))
                  .font(.callout.weight(.semibold))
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
            .disabled(library.blocked)
            .accessibilityIdentifier("styleMarketDetail-\(item.id)")
          }
        }
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.top, 8)
      .padding(.bottom, 84)
    }
    .scrollDismissesKeyboard(.interactively)
    .task(id: marketQuery + String(describing: core.map(ObjectIdentifier.init))) {
      do {
        if !marketQuery.isEmpty { try await Task.sleep(for: .milliseconds(300)) }
        while library.blocked {
          try Task.checkCancellation()
          guard library.ready else { return }
          try await Task.sleep(for: .milliseconds(100))
        }
        try Task.checkCancellation()
        await library.searchMarket(query: marketQuery)
      } catch {}
    }
    .refreshable { await library.searchMarket(query: marketQuery) }
  }

  private func retryMarket() {
    guard !marketRetrying else { return }
    marketRetrying = true
    Task { @MainActor in
      await library.searchMarket(query: marketQuery)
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
    if !library.ready {
      Text("风格库暂不可用，请稍后重试。")
        .font(.footnote)
        .foregroundStyle(AppDesign.ink2)
        .accessibilityIdentifier("stylesUnavailable")
    }
    if let onConfigureModels, let capabilities = library.capabilities,
      !capabilities.developerMode || !capabilities.llm.canAttemptPolish {
      Button(action: onConfigureModels) {
        HStack(spacing: 10) {
          IconTile(icon: .sliders, size: 30)
          Text("设置文字模型")
            .font(.subheadline.weight(.medium))
            .foregroundStyle(.primary)
          Spacer()
          KubaiIconView(.chevR, size: 14, strokeWidth: 2, color: AppDesign.ink3)
        }
        .productCard(padding: 12)
      }
      .buttonStyle(PressFeedbackStyle())
      .disabled(library.blocked || isBusy)
      .accessibilityIdentifier("styleConfigureModels")
    }
  }
}

// MARK: - Fixed-Geometry Style Card (Zero Layout Jump Across All States)

private struct StyleCardContent: View {
  @ObservedObject var library: StyleLibrary
  let style: InstalledStyle
  var interactiveControls: Bool = true
  @Environment(\.dynamicTypeSize) private var typeSize
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var activating: Bool { library.activatingStyleID == style.id }

  var body: some View {
    Group {
      if typeSize.isAccessibilitySize {
        VStack(alignment: .leading, spacing: 10) {
          leftInfo
          actionControl
        }
      } else {
        HStack(alignment: .center, spacing: 12) {
          leftInfo
          actionControl
        }
      }
    }
    .padding(14)
    .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: AppDesign.Radius.card, style: .continuous))
    // Constant 1pt border placeholder so active state never alters card width/height
    .overlay(
      RoundedRectangle(cornerRadius: AppDesign.Radius.card, style: .continuous)
        .strokeBorder(style.active ? AppDesign.accentBorder : AppDesign.outline, lineWidth: 1)
    )
    .animation(ProductMotion.resolve(ProductMotion.quick, reduce: reduceMotion), value: style.active)
  }

  private var leftInfo: some View {
    HStack(alignment: .center, spacing: 12) {
      IconTile(icon: .sparkles, size: 36)
      VStack(alignment: .leading, spacing: 3) {
        Text(verbatim: StyleTextBudget.summary(style.name, limit: 100))
          .font(.callout.weight(.semibold))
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
      busy: activating,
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
  let hapticsEnabled: Bool
  let onTapDetail: () -> Void
  let onLongPress: (CGRect) -> Void

  @State private var cardFrame: CGRect = .zero

  var body: some View {
    StyleCardContent(library: library, style: style)
      .opacity(hiddenForLift ? 0 : 1)
      .background(
        GeometryReader { proxy in
          Color.clear
            .onAppear { cardFrame = proxy.frame(in: .global) }
            .onChange(of: proxy.frame(in: .global)) { rect in cardFrame = rect }
        }
      )
      .contentShape(RoundedRectangle(cornerRadius: AppDesign.Radius.card, style: .continuous))
      .onTapGesture { onTapDetail() }
      .onLongPressGesture(minimumDuration: 0.36) {
        onLongPress(cardFrame)
      }
      .accessibilityIdentifier("styleDetail-\(style.id)")
  }
}

struct StyleOperationSection: View {
  @ObservedObject var library: StyleLibrary
  var body: some View {
    if library.operation != nil || library.error != nil || library.notice != nil {
      VStack(alignment: .leading, spacing: 8) {
        if let operation = library.operation {
          HStack {
            ProgressView(operation).accessibilityIdentifier("stylesLoading")
            Spacer()
            if library.canCancelRead {
              Button("取消") { library.cancelRead() }
                .font(.footnote)
                .accessibilityIdentifier("stylesCancelRead")
            }
          }
        }
        if library.error != nil {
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
      .productCard(padding: 14)
    }
  }
}

// MARK: - Installed Style Detail (S13) & Prompt/Examples Subpage (S14)

private struct InstalledStyleDetailView: View {
  @ObservedObject var library: StyleLibrary
  let styleID: String
  let hapticsEnabled: Bool
  let onRemoved: () -> Void

  @ObservedObject private var dialogAPI = DialogAPI.shared
  @EnvironmentObject private var interfacePreferences: InterfacePreferences
  @State private var detail: StyleDetail?
  @State private var error: String?
  @State private var promptRouteTab: StylePromptSubpageTab?

  private var installed: InstalledStyle? {
    library.snapshot?.packs.first { $0.id == styleID }
  }

  private func load() async {
    do { detail = try await library.detail(styleID); error = nil }
    catch is CancellationError {} catch { self.error = error.localizedDescription }
  }

  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassSubpageNavBar(title: "风格详情")

      ScrollView {
        VStack(alignment: .leading, spacing: 18) {
          StyleOperationSection(library: library)
          if error != nil {
            Text("详情暂时无法载入，请重试。")
              .font(.footnote)
              .foregroundStyle(AppDesign.danger)
              .productCard(padding: 14)
              .accessibilityIdentifier("styleDetailError")
          }
          if let detail {
            VStack(alignment: .leading, spacing: 6) {
              Text(verbatim: StyleTextBudget.summary(detail.pack.name, limit: 100))
                .font(.headline)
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
                    Text("语音提示词").foregroundStyle(.primary)
                    Text(verbatim: StyleTextBudget.summary(detail.pack.prompt, limit: 80))
                      .font(.caption)
                      .foregroundStyle(AppDesign.ink2)
                      .lineLimit(2)
                  }
                  Spacer()
                  KubaiIconView(.chevR, size: 14, strokeWidth: 2, color: AppDesign.ink3)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)

              Divider().padding(.leading, 16)

              Button { promptRouteTab = .examples } label: {
                HStack(spacing: 12) {
                  VStack(alignment: .leading, spacing: 3) {
                    Text("使用示例").foregroundStyle(.primary)
                    Text(String(format: interfacePreferences.localizer.text("%ld 组输入输出示例"), detail.pack.examples.count))
                      .font(.caption)
                      .monospacedDigit()
                      .foregroundStyle(AppDesign.ink2)
                  }
                  Spacer()
                  KubaiIconView(.chevR, size: 14, strokeWidth: 2, color: AppDesign.ink3)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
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
                  .foregroundStyle(AppDesign.accent)
                  .frame(maxWidth: .infinity, minHeight: 48, alignment: .leading)
                  .padding(.horizontal, 16)
                  .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
              .disabled(library.blocked || library.capabilities?.canChangeEnabled(installed) != true)

              if installed.canRemove {
                Divider().padding(.leading, 16)
                Button(role: .destructive) {
                  confirmRemove(installed)
                } label: {
                  Text("移除此风格")
                    .foregroundStyle(AppDesign.danger)
                    .frame(maxWidth: .infinity, minHeight: 48, alignment: .leading)
                    .padding(.horizontal, 16)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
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
    .background(InteractivePopEnabler().frame(width: 0, height: 0))
    .navigationBarBackButtonHidden(true)
    .toolbar(.hidden, for: .navigationBar)
    .safeAreaInset(edge: .bottom) {
      if let installed {
        StylePrimaryAction(
          title: installed.active ? "当前使用" : "使用此风格",
          current: installed.active,
          disabled: library.blocked || installed.active || library.capabilities?.canActivate(installed) != true,
          identifier: "styleActivate-" + styleID
        ) {
          Task { await library.activate(installed) }
        }
      }
    }
    .navigationDestination(isPresented: Binding(
      get: { promptRouteTab != nil },
      set: { if !$0 { promptRouteTab = nil } }
    )) {
      if let detail, let initialTab = promptRouteTab {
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
      Text(LocalizedStringKey(title)).foregroundStyle(.primary)
      Spacer()
      Text(verbatim: value).foregroundStyle(AppDesign.ink2).monospacedDigit()
    }
    .padding(.horizontal, 16)
    .frame(minHeight: 46)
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
      onRemoved()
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

  @State private var tab: StylePromptSubpageTab = .prompt
  @EnvironmentObject private var interfacePreferences: InterfacePreferences
  @ObservedObject private var dialogAPI = DialogAPI.shared

  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassSubpageNavBar(title: tab == .examples ? "使用示例" : "语音提示词") {
        LiquidGlassCircleButton(
          icon: .copy,
          size: 38,
          iconSize: 17,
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
            EmptyState(illustration: .history, title: "暂无示例")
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
      }
    }
    .background(AppDesign.canvas)
    .background(InteractivePopEnabler().frame(width: 0, height: 0))
    .navigationBarBackButtonHidden(true)
    .toolbar(.hidden, for: .navigationBar)
    .onAppear { tab = initialTab }
  }
}

// MARK: - Market Style Detail (S16)

private struct MarketStyleDetailView: View {
  @ObservedObject var library: StyleLibrary
  let item: MarketStyle
  let hapticsEnabled: Bool

  @ObservedObject private var dialogAPI = DialogAPI.shared
  @EnvironmentObject private var interfacePreferences: InterfacePreferences
  @State private var detail: MarketStyleDetail?
  @State private var error: String?

  private var summary: MarketStyle { detail?.summary ?? item }

  private func load() async {
    do { detail = try await library.marketDetail(item.id); error = nil }
    catch is CancellationError {} catch { self.error = error.localizedDescription }
  }

  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassSubpageNavBar(title: "市场详情")

      ScrollView {
        VStack(alignment: .leading, spacing: 18) {
          StyleOperationSection(library: library)

          VStack(alignment: .leading, spacing: 6) {
            Text(verbatim: StyleTextBudget.summary(summary.name, limit: 100))
              .font(.headline)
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
            Text("详情暂时无法载入，请重试。")
              .font(.footnote)
              .foregroundStyle(AppDesign.danger)
              .productCard(padding: 14)
              .accessibilityIdentifier("styleMarketDetailError")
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
    .background(InteractivePopEnabler().frame(width: 0, height: 0))
    .navigationBarBackButtonHidden(true)
    .toolbar(.hidden, for: .navigationBar)
    .safeAreaInset(edge: .bottom) {
      StylePrimaryAction(
        title: "下载并安装",
        disabled: library.blocked,
        identifier: "styleMarketInstall"
      ) {
        Task { @MainActor in
          let confirmed = await dialogAPI.confirm(
            "style.install",
            title: "添加到风格库？",
            confirmTitle: "下载并安装"
          )
          if confirmed {
            await library.install(item.id)
          }
        }
      }
    }
    .task(id: item.id) { await load() }
  }

  private func infoRow(_ title: String, value: String) -> some View {
    HStack {
      Text(LocalizedStringKey(title)).foregroundStyle(.primary)
      Spacer()
      Text(verbatim: value).foregroundStyle(AppDesign.ink2).monospacedDigit()
    }
    .padding(.horizontal, 16)
    .frame(minHeight: 46)
  }
}

private struct StylePrimaryAction: View {
  let title: String
  var current = false
  let disabled: Bool
  let identifier: String
  let action: () -> Void

  var body: some View {
    Button(action: action) {
      HStack(spacing: 6) {
        if current {
          KubaiIconView(.check, size: 16, strokeWidth: 2.4, color: .white)
        }
        Text(LocalizedStringKey(title))
          .font(.body.weight(.semibold))
      }
      .frame(maxWidth: .infinity, minHeight: 48)
    }
    .buttonStyle(PressFeedbackStyle())
    .foregroundStyle(.white)
    .background(current ? AppDesign.success : AppDesign.accent, in: Capsule())
    .opacity(disabled && !current ? 0.45 : 1)
    .disabled(disabled)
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
