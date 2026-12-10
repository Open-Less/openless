import SwiftUI

// MARK: - L2 Style Market Screen (P07: Compact Cards, Bottom 48pt Search, Pull-to-Refresh, Zoom Detail)

struct StyleMarketScreen: View {
  @ObservedObject var content: ContentLibraryUseCase
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI
  let zoomNS: Namespace.ID

  @State private var searchQuery = ""
  @State private var installingIDs: Set<String> = []
  @State private var likingIDs: Set<String> = []

  private var installedOriginIDs: Set<String> {
    Set((content.installedStylesState.value?.packs ?? []).compactMap(\.originPackId))
  }

  private var filteredItems: [MarketStyle] {
    let items = content.marketState.value ?? []
    let q = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    guard !q.isEmpty else { return items }
    return items.filter {
      $0.name.lowercased().contains(q)
        || $0.authorLogin.lowercased().contains(q)
        || $0.tags.contains(where: { $0.lowercased().contains(q) })
    }
  }

  var body: some View {
    ZStack(alignment: .bottom) {
      ScrollView {
        VStack(alignment: .leading, spacing: 12) {
          if content.marketState.isLoading && filteredItems.isEmpty {
            SkeletonCardListView(style: .market)
          } else if let err = content.marketState.error, filteredItems.isEmpty {
            VStack(spacing: 0) {
              FlatEmptyStateView(
                icon: .alert,
                title: "无法读取风格市场",
                subtitle: err
              )
              Button {
                AppHaptics.selection()
                Task { await content.loadMarketStyles(query: searchQuery, forceRefresh: true) }
              } label: {
                Text("重试")
                  .font(.subheadline.weight(.semibold))
                  .foregroundStyle(.white)
                  .padding(.horizontal, 20)
                  .frame(height: 40)
                  .contentShape(Capsule())
                  .liquidGlassProminent(tint: AppDesign.accent)
              }
              .buttonStyle(LiquidGlassPressButtonStyle())
              .padding(.top, -24)
            }
          } else if filteredItems.isEmpty {
            FlatEmptyStateView(
              icon: .grid,
              title: "没有匹配的市场风格",
              subtitle: "试试其他关键词或下拉刷新。"
            )
          } else {
            LazyVStack(spacing: 10) {
              ForEach(filteredItems) { item in
                marketRow(item)
              }
            }
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 12)
        .padding(.bottom, AppDesign.Space.searchBarClearance + 20)
      }
      .softScrollEdges([.top, .bottom])
      .refreshable {
        await content.loadMarketStyles(query: searchQuery, forceRefresh: true)
      }

      FloatingLiquidSearchBar(text: $searchQuery, placeholder: "搜索风格") {
        Task { await content.loadMarketStyles(query: searchQuery, forceRefresh: true) }
      }
    }
    .opaqueRouteSurface()
    .navigationTitle("风格市场")
    .navigationBarTitleDisplayMode(.large)
    .task {
      if content.marketState.value == nil {
        await content.loadMarketStyles()
      }
    }
  }

  /// Compact card keeping only concise title, author/counts metadata, and install button.
  private func marketRow(_ item: MarketStyle) -> some View {
    let installed = installedOriginIDs.contains(item.id)
    let installing = installingIDs.contains(item.id)

    return RigidCardContainer {
      HStack(spacing: 12) {
        ZStack {
          RoundedRectangle(cornerRadius: AppDesign.Radius.inner, style: .continuous)
            .fill(AppDesign.accentSoft)
            .frame(width: 36, height: 36)
          KubaiLineIcon(.sparkles, size: 17, strokeWidth: 1.95)
            .foregroundStyle(AppDesign.accent)
        }

        VStack(alignment: .leading, spacing: 3) {
          Text(item.name)
            .font(.body.weight(.semibold))
            .foregroundStyle(AppDesign.ink)
            .lineLimit(1)

          HStack(spacing: 8) {
            if !item.authorLogin.isEmpty {
              Text("@\(item.authorLogin)")
                .font(.caption2)
                .foregroundStyle(AppDesign.inkTertiary)
                .lineLimit(1)
            }
            Text("↓ \(item.downloadCount)")
              .font(.caption2.monospacedDigit())
              .foregroundStyle(AppDesign.inkTertiary)
            Button {
              toggleLike(item)
            } label: {
              HStack(spacing: 3) {
                Image(systemName: item.liked == true ? "heart.fill" : "heart")
                  .font(.system(size: 11, weight: .semibold))
                  .foregroundStyle(item.liked == true ? AppDesign.danger : AppDesign.inkTertiary)
                Text("\(item.likeCount)")
                  .font(.caption2.monospacedDigit())
                  .foregroundStyle(item.liked == true ? AppDesign.danger : AppDesign.inkTertiary)
              }
              .padding(.vertical, 4)
              .padding(.horizontal, 4)
              .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(likingIDs.contains(item.id))
          }
        }

        Spacer()

        Button {
          install(item)
        } label: {
          Group {
            if installing {
              ProgressView()
                .controlSize(.small)
                .frame(width: 58, height: 30)
                .liquidGlassCapsule(interactive: false)
            } else if installed {
              Text("已安装")
                .font(.caption.weight(.semibold))
                .foregroundStyle(AppDesign.inkSecondary)
                .padding(.horizontal, 14)
                .frame(height: 30)
                .liquidGlassCapsule(interactive: true)
            } else {
              Text("安装")
                .font(.caption.weight(.semibold))
                .foregroundStyle(.white)
                .padding(.horizontal, 14)
                .frame(height: 30)
                .liquidGlassProminent(tint: AppDesign.accent)
            }
          }
          .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
          .contentShape(Rectangle())
        }
        .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
        .disabled(installing)
      }
      .padding(.horizontal, 14)
      .padding(.vertical, 12)
    }
    .zoomTransitionSource(id: "market-\(item.id)", in: zoomNS)
    .onTapGesture {
      AppHaptics.selection()
      router.push(.styleMarketDetail(item))
    }
  }

  private func install(_ item: MarketStyle) {
    installingIDs.insert(item.id)
    Task {
      defer { installingIDs.remove(item.id) }
      do {
        try await content.installMarketStyle(id: item.id)
        dialogAPI.showToast("已安装", tone: .success)
      } catch {
        dialogAPI.showToast(error.localizedDescription, tone: .error)
      }
    }
  }

  private func toggleLike(_ item: MarketStyle) {
    guard !likingIDs.contains(item.id) else { return }
    AppHaptics.selection()
    likingIDs.insert(item.id)
    Task {
      defer { likingIDs.remove(item.id) }
      do {
        try await content.toggleMarketLike(id: item.id)
      } catch {
        dialogAPI.showToast(error.localizedDescription, tone: .error)
      }
    }
  }
}

// MARK: - L3 Style Market Detail View

struct StyleMarketDetailView: View {
  let style: MarketStyle
  @ObservedObject var content: ContentLibraryUseCase
  @ObservedObject var dialogAPI: DialogAPI

  @State private var detail: MarketStyleDetail?
  @State private var loading = false
  @State private var installing = false

  private var liveSummary: MarketStyle {
    let base = content.marketState.value?.first(where: { $0.id == style.id }) ?? style
    if base.liked == nil, let detailLiked = detail?.summary.liked {
      return MarketStyle(
        id: base.id,
        name: base.name,
        description: base.description,
        authorLogin: base.authorLogin,
        version: base.version,
        baseMode: base.baseMode,
        tags: base.tags,
        likeCount: base.likeCount,
        downloadCount: base.downloadCount,
        originPackId: base.originPackId,
        originAuthorLogin: base.originAuthorLogin,
        liked: detailLiked
      )
    }
    return base
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        RigidCardContainer {
          VStack(alignment: .leading, spacing: 12) {
            Text(liveSummary.name)
              .font(.title3.weight(.bold))
              .foregroundStyle(AppDesign.ink)

            HStack(spacing: 12) {
              if !liveSummary.authorLogin.isEmpty {
                Text("@\(liveSummary.authorLogin)")
                  .font(.caption)
                  .foregroundStyle(AppDesign.inkSecondary)
              }
              Text("版本 \(liveSummary.version)")
                .font(.caption.monospacedDigit())
                .foregroundStyle(AppDesign.inkTertiary)
              Spacer()
              Button {
                AppHaptics.selection()
                Task {
                  do {
                    try await content.toggleMarketLike(id: style.id)
                  } catch {
                    dialogAPI.showToast(error.localizedDescription, tone: .error)
                  }
                }
              } label: {
                HStack(spacing: 4) {
                  Image(systemName: liveSummary.liked == true ? "heart.fill" : "heart")
                    .foregroundStyle(liveSummary.liked == true ? AppDesign.danger : AppDesign.inkSecondary)
                  Text("\(liveSummary.likeCount)")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(liveSummary.liked == true ? AppDesign.danger : AppDesign.inkSecondary)
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 5)
                .liquidGlassCapsule(
                  interactive: true,
                  tint: liveSummary.liked == true ? AppDesign.danger : nil
                )
                .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
                .contentShape(Rectangle())
              }
              .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
            }

            if !liveSummary.description.isEmpty {
              Text(liveSummary.description)
                .font(.subheadline)
                .foregroundStyle(AppDesign.inkSecondary)
                .fixedSize(horizontal: false, vertical: true)
            }

            Button {
              Task {
                installing = true
                defer { installing = false }
                do {
                  try await content.installMarketStyle(id: style.id)
                  dialogAPI.showToast("已安装", tone: .success)
                } catch {
                  dialogAPI.showToast(error.localizedDescription, tone: .error)
                }
              }
            } label: {
              HStack {
                if installing { ProgressView().tint(.white).controlSize(.small) }
                Text("安装")
                  .font(.subheadline.weight(.semibold))
              }
              .foregroundStyle(.white)
              .frame(maxWidth: .infinity)
              .frame(height: 44)
              .contentShape(Capsule())
              .liquidGlassProminent(tint: AppDesign.accent, interactive: !installing)
            }
            .buttonStyle(LiquidGlassPressButtonStyle())
            .disabled(installing)
          }
          .padding(16)
        }

        if let prompt = detail?.prompt, !prompt.isEmpty {
          VStack(alignment: .leading, spacing: 0) {
            FlatSectionHeader(title: "提示词（不受信任的展示文本）")
            RigidCardContainer {
              Text(prompt)
                .font(.footnote.monospaced())
                .foregroundStyle(AppDesign.inkSecondary)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(14)
            }
          }
        } else if loading {
          SkeletonPromptCardView()
        }
      }
      .padding(AppDesign.Space.page)
    }
    .softScrollEdges([.top, .bottom])
    .opaqueRouteSurface()
    .navigationTitle("市场详情")
    .navigationBarTitleDisplayMode(.inline)
    .task {
      loading = true
      defer { loading = false }
      detail = try? await content.getMarketStyleDetail(id: style.id)
    }
  }
}
