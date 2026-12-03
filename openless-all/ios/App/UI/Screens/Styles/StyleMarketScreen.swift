import SwiftUI

// MARK: - L2 Style Market Screen

struct StyleMarketScreen: View {
  @ObservedObject var styleLibrary: StyleLibrary
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI
  var zoomNamespace: Namespace.ID?

  @State private var searchText = ""
  @State private var searchTask: Task<Void, Never>?

  private var installedOriginIDs: Set<String> {
    Set((styleLibrary.snapshot?.packs ?? []).compactMap { $0.originPackId ?? $0.id })
  }

  var body: some View {
    ZStack(alignment: .bottom) {
      ScrollView {
        LazyVStack(spacing: 10) {
          if let err = styleLibrary.marketError, !err.isEmpty {
            RigidCardContainer(
              fillColor: Color.orange.opacity(0.12),
              strokeColor: Color.orange.opacity(0.3)
            ) {
              Text(err)
                .font(.footnote)
                .foregroundStyle(Color.orange)
                .padding(AppDesign.Space.card)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
          }

          if styleLibrary.market.isEmpty && !styleLibrary.marketLoading {
            FlatEmptyStateView(
              icon: .grid,
              title: searchText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "暂无风格" : "没有匹配的风格",
              subtitle: searchText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                ? "下拉刷新以加载风格市场内容。"
                : "尝试使用更简短的关键词搜索。"
            )
            .padding(.top, 44)
          } else {
            ForEach(styleLibrary.market) { item in
              marketCard(item)
            }

            if styleLibrary.marketHasMore {
              Button {
                Task { await styleLibrary.loadMoreMarket() }
              } label: {
                HStack(spacing: 8) {
                  if styleLibrary.marketLoadingMore {
                    ProgressView()
                      .scaleEffect(0.85)
                  }
                  Text(styleLibrary.marketLoadingMore ? "正在加载…" : "加载更多")
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(AppDesign.accent)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 12)
              }
              .buttonStyle(.plain)
            }
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 12)
        .padding(.bottom, AppDesign.Space.searchBarClearance + 20)
      }
      .softScrollEdges()
      .refreshable {
        await styleLibrary.searchMarket(query: searchText, force: true)
      }

      FloatingLiquidSearchBar(
        text: $searchText,
        placeholder: "搜索风格名称或作者",
        onSubmit: { triggerSearch(immediate: true) }
      )
    }
    .opaqueRouteSurface()
    .navigationTitle("风格市场")
    .navigationBarTitleDisplayMode(.inline)
    .onAppear {
      if searchText != styleLibrary.marketQuery {
        searchText = styleLibrary.marketQuery
      }
      if !styleLibrary.marketLoaded {
        Task { await styleLibrary.searchMarket(query: searchText, force: false) }
      }
    }
    .onChange(of: searchText) { _ in
      triggerSearch(immediate: false)
    }
    .onDisappear {
      searchTask?.cancel()
    }
  }

  /// Strictly renders concise style name + author & counters (zero long description paragraphs).
  @ViewBuilder
  private func marketCard(_ item: MarketStyle) -> some View {
    let isInstalled = installedOriginIDs.contains(item.id)

    RigidCardContainer(
      cornerRadius: AppDesign.Radius.panel,
      shadowEnabled: true
    ) {
      HStack(spacing: 12) {
        ZStack {
          RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous)
            .fill(AppDesign.accentSoft)
            .frame(width: 40, height: 40)
          KubaiLineIcon(.sparkles, size: 18)
            .foregroundStyle(AppDesign.accent)
        }

        VStack(alignment: .leading, spacing: 4) {
          Text(item.name)
            .font(.body.weight(.semibold))
            .foregroundStyle(AppDesign.ink)
            .lineLimit(1)

          HStack(spacing: 10) {
            Text("@\(item.authorLogin)")
              .font(.caption)
              .foregroundStyle(AppDesign.inkSecondary)
              .lineLimit(1)

            Text("↓ \(item.downloadCount)")
              .font(.caption)
              .foregroundStyle(AppDesign.inkTertiary)
          }
        }

        Spacer(minLength: 8)

        if isInstalled {
          Text("已安装")
            .font(.caption.weight(.semibold))
            .foregroundStyle(AppDesign.success)
            .padding(.horizontal, 11)
            .padding(.vertical, 6)
            .background(Capsule().fill(AppDesign.success.opacity(0.14)))
        } else {
          Button("添加") {
            Task {
              let ok = await styleLibrary.install(item.id, displayName: item.name)
              dialogAPI.showToast(
                ok ? "已安装「\(item.name)」" : (styleLibrary.error ?? "安装失败"),
                tone: ok ? .success : .error
              )
            }
          }
          .font(.caption.weight(.semibold))
          .foregroundStyle(.white)
          .padding(.horizontal, 14)
          .padding(.vertical, 6)
          .background(Capsule().fill(AppDesign.accent))
          .buttonStyle(.plain)
        }
      }
      .padding(.horizontal, 14)
      .padding(.vertical, 13)
      .contentShape(Rectangle())
      .onTapGesture {
        router.push(.styleMarketDetail(item))
      }
    }
    .zoomTransitionSource(id: "market-\(item.id)", in: zoomNamespace)
  }

  private func triggerSearch(immediate: Bool) {
    searchTask?.cancel()
    searchTask = Task {
      if !immediate {
        try? await Task.sleep(nanoseconds: 280_000_000)
        guard !Task.isCancelled else { return }
      }
      await styleLibrary.searchMarket(query: searchText, force: immediate)
    }
  }
}

// MARK: - L2 Market Style Detail Screen

struct MarketStyleDetailScreen: View {
  let style: MarketStyle
  @ObservedObject var styleLibrary: StyleLibrary
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI
  var zoomNamespace: Namespace.ID?

  @State private var detail: MarketStyleDetail?
  @State private var loading = true
  @State private var installing = false
  @State private var loadError: String?

  private var isInstalled: Bool {
    (styleLibrary.snapshot?.packs ?? []).contains {
      $0.originPackId == style.id || $0.id == style.id
    }
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 14) {
        RigidCardContainer {
          VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .center, spacing: 12) {
              VStack(alignment: .leading, spacing: 4) {
                Text(style.name)
                  .font(.title3.weight(.bold))
                  .foregroundStyle(AppDesign.ink)
                Text("@\(style.authorLogin) · v\(style.version)")
                  .font(.footnote)
                  .foregroundStyle(AppDesign.inkSecondary)
              }
              Spacer()
            }

            HStack(spacing: 16) {
              Label("\(style.downloadCount)", systemImage: "arrow.down.circle")
              Label("\(style.likeCount)", systemImage: "heart")
            }
            .font(.caption)
            .foregroundStyle(AppDesign.inkSecondary)

            Button {
              installStyle()
            } label: {
              HStack(spacing: 8) {
                if installing {
                  ProgressView()
                    .tint(.white)
                    .scaleEffect(0.85)
                }
                Text(isInstalled ? "已添加到风格库" : (installing ? "正在添加…" : "添加到风格库"))
                  .font(.subheadline.weight(.semibold))
              }
              .foregroundStyle(isInstalled ? AppDesign.success : .white)
              .frame(maxWidth: .infinity)
              .frame(height: 44)
              .background(
                Capsule().fill(isInstalled ? AppDesign.success.opacity(0.14) : AppDesign.accent)
              )
            }
            .buttonStyle(.plain)
            .disabled(isInstalled || installing)
          }
          .padding(AppDesign.Space.card)
        }

        if let err = loadError {
          Text(err)
            .font(.footnote)
            .foregroundStyle(Color.orange)
        }

        if let desc = detail?.summary.description ?? (style.description.isEmpty ? nil : style.description),
           !desc.isEmpty
        {
          RigidCardContainer {
            VStack(alignment: .leading, spacing: 6) {
              Text("说明")
                .font(.footnote.weight(.semibold))
                .foregroundStyle(AppDesign.inkSecondary)
              Text(desc)
                .font(.body)
                .foregroundStyle(AppDesign.ink)
                .fixedSize(horizontal: false, vertical: true)
            }
            .padding(AppDesign.Space.card)
            .frame(maxWidth: .infinity, alignment: .leading)
          }
        }

        if let prompt = detail?.prompt, !prompt.isEmpty {
          RigidCardContainer {
            VStack(alignment: .leading, spacing: 8) {
              Text("提示词预览")
                .font(.footnote.weight(.semibold))
                .foregroundStyle(AppDesign.inkSecondary)
              Text(prompt)
                .font(.system(.callout, design: .monospaced))
                .foregroundStyle(AppDesign.ink)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            }
            .padding(AppDesign.Space.card)
            .frame(maxWidth: .infinity, alignment: .leading)
          }
        } else if loading {
          ProgressView()
            .frame(maxWidth: .infinity)
            .padding(.vertical, 24)
        }
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.vertical, 16)
    }
    .opaqueRouteSurface()
    .zoomTransitionDestination(id: "market-\(style.id)", in: zoomNamespace)
    .navigationTitle(style.name)
    .navigationBarTitleDisplayMode(.inline)
    .task {
      loading = true
      defer { loading = false }
      do {
        detail = try await styleLibrary.marketDetail(style.id)
      } catch {
        loadError = error.localizedDescription
      }
    }
  }

  private func installStyle() {
    installing = true
    Task {
      defer { installing = false }
      let ok = await styleLibrary.install(style.id, displayName: style.name)
      dialogAPI.showToast(
        ok ? "已添加「\(style.name)」" : (styleLibrary.error ?? "添加失败"),
        tone: ok ? .success : .error
      )
    }
  }
}
