import SwiftUI

struct StyleMarketView: View {
  @ObservedObject var styleLibrary: StyleLibrary
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI
  let cards: Namespace.ID

  @State private var searchText: String
  @State private var searchTask: Task<Void, Never>?
  @State private var installingID: String?

  init(styleLibrary: StyleLibrary, router: AppRouter, dialogAPI: DialogAPI, cards: Namespace.ID) {
    self.styleLibrary = styleLibrary
    self.router = router
    self.dialogAPI = dialogAPI
    self.cards = cards
    // Preserve active query when returning from MarketStyleDetailView (fixes M14)
    _searchText = State(initialValue: styleLibrary.marketQuery)
  }

  private func isInstalled(_ style: MarketStyle) -> Bool {
    guard let packs = styleLibrary.snapshot?.packs else { return false }
    return packs.contains { $0.originPackId == style.id || $0.id == style.id }
  }

  var body: some View {
    ScrollView {
        LazyVStack(alignment: .leading, spacing: AppDesign.Space.item) {
          if let error = styleLibrary.marketError {
            VStack(spacing: 12) {
              Text(error)
                .font(.footnote)
                .foregroundStyle(AppDesign.danger)
                .multilineTextAlignment(.center)
              Button("重试") {
                Task { await styleLibrary.searchMarket(query: searchText, force: true) }
              }
              .font(.subheadline.weight(.semibold))
              .foregroundStyle(.white)
              .padding(.horizontal, 18)
              .padding(.vertical, 8)
              .background(Capsule().fill(AppDesign.accent))
            }
            .frame(maxWidth: .infinity)
            .flatCard()
          } else if styleLibrary.marketLoading && styleLibrary.market.isEmpty {
            VStack(spacing: 10) {
              ForEach(0..<4, id: \.self) { _ in
                RoundedRectangle(cornerRadius: AppDesign.Radius.card, style: .continuous)
                  .fill(AppDesign.surface)
                  .frame(height: 92)
                  .redacted(reason: .placeholder)
              }
            }
          } else if styleLibrary.market.isEmpty {
            FlatEmptyStateView(
              icon: "square.grid.2x2",
              title: searchText.isEmpty ? "暂无市场风格" : "未找到匹配风格",
              subtitle: searchText.isEmpty ? "下拉刷新重新获取风格市场列表" : "尝试更换关键词搜索"
            )
            .flatCard(padding: 8)
          } else {
            VStack(spacing: 10) {
              ForEach(styleLibrary.market) { item in
                marketCard(item)
              }
            }

            if styleLibrary.marketHasMore {
              Button {
                Task { await styleLibrary.loadMoreMarket() }
              } label: {
                HStack {
                  Spacer()
                  if styleLibrary.marketLoadingMore {
                    ProgressView().controlSize(.small)
                  } else {
                    Text("加载更多")
                      .font(.subheadline.weight(.medium))
                      .foregroundStyle(AppDesign.accent)
                  }
                  Spacer()
                }
                .padding(.vertical, 12)
              }
              .buttonStyle(.plain)
            }
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 8)
        .padding(.bottom, 14)
      }
      .softScrollEdges([.top, .bottom])
      .refreshable {
        await styleLibrary.searchMarket(query: searchText, force: true)
      }

    .appBottomBar {
      FloatingLiquidSearchBar(text: $searchText, placeholder: "搜索风格市场…") {
        triggerSearch(searchText, immediate: true)
      }
    }
    .navigationTitle("风格市场")
    .navigationBarTitleDisplayMode(.large)
    .onAppear {
      if !styleLibrary.marketLoaded || styleLibrary.marketQuery != searchText {
        Task { await styleLibrary.searchMarket(query: searchText, force: false) }
      }
    }
    .onChange(of: searchText) { value in
      triggerSearch(value, immediate: false)
    }
    .onDisappear {
      searchTask?.cancel()
    }
  }

  private func marketCard(_ item: MarketStyle) -> some View {
    let installed = isInstalled(item)
    return HStack(spacing: 12) {
      Button {
        AppHaptics.selection()
        router.push(.styleMarketDetail(item))
      } label: {
        VStack(alignment: .leading, spacing: 4) {
          Text(item.name)
            .font(.headline)
            .foregroundStyle(AppDesign.ink)
          if !item.description.isEmpty {
            Text(item.description)
              .font(.footnote)
              .foregroundStyle(AppDesign.inkSecondary)
          }
          Text("\(item.authorLogin) · \(item.downloadCount.formatted())")
            .font(.caption2)
            .foregroundStyle(AppDesign.inkSecondary)
            .padding(.top, 2)
        }
        .multilineTextAlignment(.leading)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
      }
      .buttonStyle(.plain)

      Button {
        installingID = item.id
        Task {
          defer { installingID = nil }
          let success = await styleLibrary.install(item.id, displayName: item.name)
          dialogAPI.showToast(success ? "已安装风格" : (styleLibrary.error ?? "无法安装风格"),
                              tone: success ? .success : .error)
        }
      } label: {
        Group {
          if installingID == item.id { ProgressView().controlSize(.small) }
          else { Text(installed ? "已安装" : "获取").font(.footnote.weight(.semibold)) }
        }
        .foregroundStyle(installed ? AppDesign.accent : AppDesign.ink)
        .padding(.horizontal, 14)
        .frame(minHeight: 32)
        .background(installed ? AppDesign.accentSoft : AppDesign.surfaceSecondary, in: Capsule())
        .frame(minHeight: 44)
        .contentShape(Rectangle())
      }
      .buttonStyle(.plain)
      .disabled(installed || installingID != nil || styleLibrary.blocked)
    }
    .flatCard(padding: 14)
    .cardTransitionSource("market-\(item.id)", in: cards)
  }

  private func triggerSearch(_ query: String, immediate: Bool) {
    searchTask?.cancel()
    let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
    if immediate {
      Task { await styleLibrary.searchMarket(query: trimmed, force: true) }
      return
    }
    searchTask = Task {
      try? await Task.sleep(for: .milliseconds(250))
      guard !Task.isCancelled else { return }
      await styleLibrary.searchMarket(query: trimmed, force: false)
    }
  }
}

// MARK: - Market Style Detail (L3)

struct MarketStyleDetailView: View {
  let style: MarketStyle
  @ObservedObject var styleLibrary: StyleLibrary
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI

  @State private var installing = false

  private var installedPack: InstalledStyle? {
    styleLibrary.snapshot?.packs.first { $0.originPackId == style.id || $0.id == style.id }
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 16) {
        VStack(alignment: .leading, spacing: 10) {
          Text(style.name)
            .font(.title2.weight(.bold))
            .foregroundStyle(AppDesign.ink)
          if !style.description.isEmpty {
            Text(style.description)
              .font(.subheadline)
              .foregroundStyle(AppDesign.inkSecondary)
          }
          HStack(spacing: 16) {
            Label(style.authorLogin, systemImage: "person")
            Label("\(style.downloadCount)", systemImage: "arrow.down.circle")
            Label("\(style.likeCount)", systemImage: "heart")
          }
          .font(.caption)
          .foregroundStyle(AppDesign.inkTertiary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .flatCard()

        FlatGroupContainer {
          Button {
            if let pack = installedPack {
              router.push(.stylePrompt(styleID: pack.id, styleName: pack.name, initialSegment: 0))
            } else {
              router.push(.marketPrompt(style))
            }
          } label: { contentRow("语音提示词", icon: "text.alignleft") }
          .buttonStyle(.plain)
          if let pack = installedPack {
            FlatRowDivider()
            Button {
              router.push(.stylePrompt(styleID: pack.id, styleName: pack.name, initialSegment: 1))
            } label: { contentRow("使用示例", icon: "text.bubble") }
            .buttonStyle(.plain)
          }
        }

        FlatGroupContainer {
          HStack {
            Text("版本").font(.subheadline).foregroundStyle(AppDesign.inkSecondary)
            Spacer()
            Text(style.version).font(.subheadline.weight(.medium)).foregroundStyle(AppDesign.ink)
          }
          .padding(.horizontal, 16)
          .frame(height: 46)
          FlatRowDivider()
          HStack {
            Text("基础模式").font(.subheadline).foregroundStyle(AppDesign.inkSecondary)
            Spacer()
            Text(style.baseMode).font(.subheadline.weight(.medium)).foregroundStyle(AppDesign.ink)
          }
          .padding(.horizontal, 16)
          .frame(height: 46)
        }

        actionButton
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges([.top, .bottom])
    .navigationTitle("风格详情")
    .navigationBarTitleDisplayMode(.inline)
  }

  private func contentRow(_ title: LocalizedStringKey, icon: String) -> some View {
    HStack(spacing: 12) {
      Label(title, systemImage: icon).font(.callout).foregroundStyle(AppDesign.ink)
      Spacer()
      Image(systemName: "chevron.forward").font(.caption).foregroundStyle(AppDesign.inkTertiary)
    }
    .padding(.horizontal, 16)
    .frame(minHeight: 50)
    .contentShape(Rectangle())
  }

  private var actionButton: some View {
    Group {
      if let pack = installedPack {
        let isActive = styleLibrary.snapshot?.activeStylePackId == pack.id || pack.active
        Button {
          AppHaptics.selection()
          Task {
            await styleLibrary.activate(pack)
            dialogAPI.showToast("已切换至「\(pack.name)」", tone: .success)
          }
        } label: {
          Text(isActive ? "当前使用" : "使用此风格")
            .font(.callout.weight(.semibold))
            .foregroundStyle(.white)
            .frame(maxWidth: .infinity)
            .frame(height: 50)
            .background(RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous).fill(isActive ? AppDesign.inkTertiary : AppDesign.accent))
        }
        .buttonStyle(.plain)
        .disabled(isActive || styleLibrary.capabilities?.canActivate(pack) != true || styleLibrary.blocked)
      } else {
        Button {
          installing = true
          Task {
            defer { installing = false }
            let ok = await styleLibrary.install(style.id, displayName: style.name)
            if ok {
              dialogAPI.showToast("已安装「\(style.name)」", tone: .success)
            } else if let err = styleLibrary.error {
              dialogAPI.showToast(err, tone: .error)
            }
          }
        } label: {
          HStack(spacing: 8) {
            if installing { ProgressView().tint(.white) }
            Text(installing ? "正在安装…" : "下载并安装")
              .font(.callout.weight(.semibold))
          }
          .foregroundStyle(.white)
          .frame(maxWidth: .infinity)
          .frame(height: 50)
          .background(RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous).fill(AppDesign.accent))
        }
        .buttonStyle(.plain)
        .disabled(installing || styleLibrary.blocked)
      }
    }
  }
}

struct MarketplacePromptView: View {
  let style: MarketStyle
  @ObservedObject var library: StyleLibrary
  @ObservedObject var dialogs: DialogAPI
  @State private var prompt: String?
  @State private var loading = true
  @State private var failure: String?

  var body: some View {
    ScrollView {
      Group {
        if loading {
          ProgressView().frame(maxWidth: .infinity).padding(.vertical, 48)
        } else if let failure {
          FlatEmptyStateView(icon: "exclamationmark.circle", title: failure, actionTitle: "重试") {
            Task { await load() }
          }
        } else if let prompt, !prompt.isEmpty {
          Text(prompt)
            .font(.system(.callout, design: .monospaced))
            .textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading)
            .flatCard()
        } else {
          FlatEmptyStateView(icon: "text.alignleft", title: "（暂无提示词预览）")
        }
      }
      .padding(AppDesign.Space.page)
    }
    .navigationTitle("语音提示词")
    .navigationBarTitleDisplayMode(.inline)
    .softScrollEdges()
    .toolbar {
      ToolbarItem(placement: .topBarTrailing) {
        Button {
          UIPasteboard.general.string = prompt
          dialogs.showToast("已复制语音提示词", tone: .success)
        } label: { ToolbarSymbol(name: "doc.on.doc", label: "复制内容") }
          .disabled(prompt?.isEmpty != false)
      }
    }
    .task { await load() }
  }

  private func load() async {
    loading = true
    failure = nil
    defer { loading = false }
    do { prompt = try await library.marketDetail(style.id).prompt }
    catch is CancellationError {} catch { failure = error.localizedDescription }
  }
}
