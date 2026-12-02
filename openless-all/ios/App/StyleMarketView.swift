import SwiftUI

struct StyleMarketView: View {
  @ObservedObject var styleLibrary: StyleLibrary
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI

  @State private var searchText: String
  @State private var searchTask: Task<Void, Never>?

  init(styleLibrary: StyleLibrary, router: AppRouter, dialogAPI: DialogAPI) {
    self.styleLibrary = styleLibrary
    self.router = router
    self.dialogAPI = dialogAPI
    // Preserve active query when returning from MarketStyleDetailView (fixes M14)
    _searchText = State(initialValue: styleLibrary.marketQuery)
  }

  private func isInstalled(_ style: MarketStyle) -> Bool {
    guard let packs = styleLibrary.snapshot?.packs else { return false }
    return packs.contains { $0.originPackId == style.id || $0.id == style.id }
  }

  var body: some View {
    ZStack(alignment: .bottom) {
      ScrollView {
        VStack(alignment: .leading, spacing: AppDesign.Space.item) {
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
        .padding(.bottom, AppDesign.Space.searchBarClearance + 16)
      }
      .softScrollEdges([.top, .bottom])
      .refreshable {
        await styleLibrary.searchMarket(query: searchText, force: true)
      }

      FloatingLiquidSearchBar(text: $searchText, placeholder: "搜索风格市场…") {
        triggerSearch(searchText, immediate: true)
      }
    }
    .navigationTitle("风格市场")
    .navigationBarTitleDisplayMode(.inline)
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
    return Button {
      AppHaptics.selection()
      router.push(.styleMarketDetail(item))
    } label: {
      VStack(alignment: .leading, spacing: 8) {
        HStack(alignment: .firstTextBaseline) {
          Text(item.name)
            .font(.headline)
            .foregroundStyle(AppDesign.ink)
            .lineLimit(1)
          Spacer()
          if installed {
            Text("已安装")
              .font(.caption2.weight(.semibold))
              .foregroundStyle(AppDesign.success)
              .padding(.horizontal, 8)
              .padding(.vertical, 3)
              .background(Capsule().fill(AppDesign.success.opacity(0.14)))
          }
        }

        if !item.description.isEmpty {
          Text(item.description)
            .font(.footnote)
            .foregroundStyle(AppDesign.inkSecondary)
            .lineLimit(2)
            .multilineTextAlignment(.leading)
        }

        HStack(spacing: 14) {
          Label(item.authorLogin, systemImage: "person")
          Label("\(item.downloadCount)", systemImage: "arrow.down.circle")
          Label("\(item.likeCount)", systemImage: "heart")
        }
        .font(.caption)
        .foregroundStyle(AppDesign.inkTertiary)
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      .flatCard(padding: 15)
    }
    .buttonStyle(.plain)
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

  @State private var detail: MarketStyleDetail?
  @State private var loading = true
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

        VStack(alignment: .leading, spacing: 8) {
          FlatSectionHeader(title: "语音提示词")
          if loading && detail == nil {
            ProgressView().frame(maxWidth: .infinity).padding(.vertical, 24)
          } else {
            Text(detail?.prompt ?? "（暂无提示词预览）")
              .font(.system(.callout, design: .monospaced))
              .foregroundStyle(AppDesign.ink)
              .textSelection(.enabled)
              .frame(maxWidth: .infinity, alignment: .leading)
              .flatCard()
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
    .navigationTitle(style.name)
    .navigationBarTitleDisplayMode(.inline)
    .task {
      loading = true
      defer { loading = false }
      detail = try? await styleLibrary.marketDetail(style.id)
    }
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
        .disabled(isActive || styleLibrary.blocked)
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
