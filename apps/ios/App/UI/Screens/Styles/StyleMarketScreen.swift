import SwiftUI

// MARK: - L2 Style Market Screen (P07: Compact Cards, Bottom 48pt Search, State-Driven Updates, Zoom Detail)

struct StyleMarketScreen: View {
  @ObservedObject var content: ContentLibraryUseCase
  let router: AppRouter
  let dialogAPI: DialogAPI
  let zoomNS: Namespace.ID

  @State private var searchQuery = ""
  @State private var lastServerQuery = ""
  @State private var installingIDs: Set<String> = []
  @State private var failedInstallIDs: Set<String> = []
  @State private var likingIDs: Set<String> = []
  @State private var likeShakeTriggers: [String: CGFloat] = [:]
  @State private var likeErrors: [String: String] = [:]
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.adaptiveWindow) private var adaptiveWindow
  @Environment(\.scenePhase) private var scenePhase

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
    ScrollView {
      VStack(alignment: .leading, spacing: 12) {
        if adaptiveWindow.usesSideRail {
          railHeaderRow
        }
        DelayedSkeletonContainer(
          isLoading: content.marketState.isLoading,
          hasContent: !filteredItems.isEmpty || content.marketState.error != nil
        ) {
          SkeletonCardListView(style: .market)
        } content: {
          if let err = content.marketState.error, filteredItems.isEmpty {
            AdaptivePaneContainer {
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
            }
          } else if filteredItems.isEmpty {
            AdaptivePaneContainer {
              FlatEmptyStateView(
                icon: .grid,
                title: "没有匹配的市场风格",
                subtitle: "试试其他关键词。"
              )
            }
          } else {
            AdaptiveCardColumns(items: filteredItems, minItemWidth: 288, itemSpacing: 16) { index, item in
              marketRow(item)
                .staggeredEntrance(index: index)
                .transition(.opacity)
            }
            .animation(
              AppDesign.Motion.resolve(AppDesign.Motion.inScreenReorder, reduceMotion: reduceMotion),
              value: filteredItems.map(\.id)
            )
          }
        }
      }
      .padding(.top, adaptiveWindow.usesSideRail ? 0 : 12)
      .padding(.bottom, 16)
    }
    .scrollDismissesKeyboard(.interactively)
    .softScrollEdges([.top, .bottom])
    .safeAreaInset(edge: .bottom, spacing: 0) {
      AdaptiveBottomSearchContainer {
        FloatingLiquidSearchBar(text: $searchQuery, placeholder: "搜索风格") {
          Task { await content.loadMarketStyles(query: searchQuery, forceRefresh: true) }
        }
      }
    }
    .opaqueRouteSurface()
    .navigationTitle(adaptiveWindow.usesSideRail ? "" : "风格市场")
    .navigationBarTitleDisplayMode(adaptiveWindow.usesSideRail ? .inline : .large)
    .toolbarBackground(adaptiveWindow.usesSideRail ? .hidden : .automatic, for: .navigationBar)
    .ignoresSafeArea(.container, edges: adaptiveWindow.usesSideRail ? .top : [])
    .task {
      await content.loadMarketStyles()
    }
    .task(id: searchQuery) {
      let trimmed = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
      guard trimmed != lastServerQuery else { return }
      if !trimmed.isEmpty {
        try? await Task.sleep(for: .milliseconds(350))
        guard !Task.isCancelled else { return }
      }
      lastServerQuery = trimmed
      await content.loadMarketStyles(query: trimmed)
    }
    .onChange(of: scenePhase) { phase in
      guard phase == .active else { return }
      if content.marketState.value == nil || content.marketState.error != nil {
        Task { await content.loadMarketStyles(query: searchQuery, forceRefresh: content.marketState.error != nil) }
      }
    }
  }

  private var railHeaderRow: some View {
    let occlusion = adaptiveWindow.topOcclusionHorizontalInsets
    return AdaptivePaneContainer {
      HStack {
        Text("风格市场")
          .font(.system(size: 30, weight: .bold))
          .foregroundStyle(AppDesign.ink)
          .lineLimit(1)
          .accessibilityAddTraits(.isHeader)
        Spacer(minLength: 8)
      }
      .padding(.leading, occlusion.leading)
      .padding(.trailing, occlusion.trailing)
      .frame(minHeight: adaptiveWindow.usesCompactHeight ? 44 : 56)
      .padding(.top, adaptiveWindow.usesCompactHeight ? 4 : 8)
      .padding(.bottom, 4)
    }
  }

  /// Compact card keeping only concise title, author/counts metadata, and install button.
  private func marketRow(_ item: MarketStyle) -> some View {
    let installed = installedOriginIDs.contains(item.id)
    let installing = installingIDs.contains(item.id)
    let installFailed = failedInstallIDs.contains(item.id)
    let shakeValue = likeShakeTriggers[item.id] ?? 0
    let likeError = likeErrors[item.id]

    return RigidCardContainer {
      HStack(spacing: 12) {
        Button {
          AppHaptics.selection()
          router.push(.styleMarketDetail(item))
        } label: {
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

              ZStack(alignment: .leading) {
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
                    .frame(minWidth: 32, alignment: .leading)
                    .contentTransition(.numericText())
                }
                .opacity((likeError?.isEmpty ?? true) ? 1 : 0)

                if let likeError, !likeError.isEmpty {
                  Text(likeError)
                    .font(.caption2)
                    .foregroundStyle(AppDesign.danger)
                    .lineLimit(1)
                    .transition(.opacity)
                }
              }
              .animation(.easeOut(duration: 0.16), value: likeError)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
          }
          .contentShape(Rectangle())
        }
        .buttonStyle(FlatRowButtonStyle())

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
              .frame(minWidth: 20, alignment: .leading)
              .contentTransition(.numericText())
          }
          .padding(.vertical, 6)
          .padding(.horizontal, 6)
          .frame(minWidth: 44, minHeight: 44)
          .contentShape(Rectangle())
        }
        .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.92))
        .accessibilityLabel(Text(LocalizedStringKey(item.liked == true ? "取消点赞" : "点赞")))
        .accessibilityValue("\(item.likeCount)")
        .disabled(likingIDs.contains(item.id))
        .animation(.easeOut(duration: 0.32), value: item.likeCount)

        WidthHoldingActionButton(
          title: installed ? "已安装" : (installFailed ? "重试" : "安装"),
          isBusy: installing,
          style: installed
            ? .glass(tint: nil)
            : (installFailed ? .prominent(tint: AppDesign.danger) : .prominent(tint: AppDesign.accent)),
          height: 30,
          horizontalPadding: 14,
          font: .caption.weight(.semibold),
          action: { install(item) }
        )
        .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
      }
      .padding(.horizontal, 14)
      .padding(.vertical, 12)
    }
    .modifier(OptimisticShakeEffect(shakes: reduceMotion ? 0 : shakeValue))
    .zoomTransitionSource(id: "market-\(item.id)", in: zoomNS)
    .accessibilityElement(children: .contain)
    .accessibilityLabel(item.name)
    .accessibilityAction(named: "查看详情") { router.push(.styleMarketDetail(item)) }
  }

  private func install(_ item: MarketStyle) {
    failedInstallIDs.remove(item.id)
    installingIDs.insert(item.id)
    Task {
      defer { installingIDs.remove(item.id) }
      do {
        try await content.installMarketStyle(id: item.id)
        dialogAPI.showToast("已安装", tone: .success)
      } catch {
        failedInstallIDs.insert(item.id)
        dialogAPI.showToast(error.localizedDescription, tone: .error)
      }
    }
  }

  private func toggleLike(_ item: MarketStyle) {
    guard !likingIDs.contains(item.id) else { return }
    AppHaptics.selection()
    likeErrors.removeValue(forKey: item.id)
    likingIDs.insert(item.id)
    Task {
      defer { likingIDs.remove(item.id) }
      do {
        try await content.toggleMarketLike(id: item.id)
      } catch {
        likeErrors[item.id] = "点赞未保存"
        if !reduceMotion {
          withAnimation(.linear(duration: 0.36)) {
            likeShakeTriggers[item.id, default: 0] += 1
          }
        }
        dialogAPI.showToast(error.localizedDescription, tone: .error)
      }
    }
  }
}

// MARK: - L3 Style Market Detail View

struct StyleMarketDetailView: View {
  let style: MarketStyle
  @ObservedObject var content: ContentLibraryUseCase
  let dialogAPI: DialogAPI

  @State private var detail: MarketStyleDetail?
  @State private var loading = false
  @State private var detailError: String?
  @State private var installing = false
  @State private var installError: String?
  @State private var likeShakeTrigger: CGFloat = 0
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.adaptiveWindow) private var adaptiveWindow

  private var isInstalled: Bool {
    (content.installedStylesState.value?.packs ?? []).contains { $0.originPackId == style.id }
  }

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
      AdaptivePaneContainer(maxReadableWidth: 680) {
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
                    if !reduceMotion {
                      withAnimation(.linear(duration: 0.36)) {
                        likeShakeTrigger += 1
                      }
                    }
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
                    .frame(minWidth: 20, alignment: .leading)
                    .contentTransition(.numericText())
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
              .accessibilityLabel(Text(LocalizedStringKey(liveSummary.liked == true ? "取消点赞" : "点赞")))
              .accessibilityValue("\(liveSummary.likeCount)")
              .modifier(OptimisticShakeEffect(shakes: reduceMotion ? 0 : likeShakeTrigger))
              .animation(.easeOut(duration: 0.32), value: liveSummary.likeCount)
            }

            if !liveSummary.description.isEmpty {
              Text(liveSummary.description)
                .font(.subheadline)
                .foregroundStyle(AppDesign.inkSecondary)
                .fixedSize(horizontal: false, vertical: true)
            }

            WidthHoldingActionButton(
              title: isInstalled ? "已安装" : (installError != nil ? "重试" : "安装"),
              isBusy: installing,
              style: isInstalled
                ? .glass(tint: nil)
                : (installError != nil ? .prominent(tint: AppDesign.danger) : .prominent(tint: AppDesign.accent)),
              height: 44,
              horizontalPadding: 20,
              font: .subheadline.weight(.semibold),
              fullWidth: true
            ) {
              Task {
                installing = true
                installError = nil
                defer { installing = false }
                do {
                  try await content.installMarketStyle(id: style.id)
                  dialogAPI.showToast("已安装", tone: .success)
                } catch {
                  installError = error.localizedDescription
                  dialogAPI.showToast(error.localizedDescription, tone: .error)
                }
              }
            }

            AnimatedHeightReveal(isExpanded: installError != nil) {
              if let installError {
                Text(installError)
                  .font(.caption)
                  .foregroundStyle(AppDesign.danger)
                  .fixedSize(horizontal: false, vertical: true)
              }
            }
          }
          .padding(16)
        }

        DelayedSkeletonContainer(
          isLoading: loading,
          hasContent: detail != nil || detailError != nil,
          placeholderMinHeight: 150
        ) {
          SkeletonPromptCardView()
        } content: {
          if let prompt = detail?.prompt, !prompt.isEmpty {
            VStack(alignment: .leading, spacing: 0) {
              FlatSectionHeader(title: "提示词（不受信任的展示文本）")
              RigidCardContainer {
                Text(prompt)
                  .font(.footnote.monospaced())
                  .foregroundStyle(AppDesign.inkSecondary)
                  .textSelection(.enabled)
                  .frame(maxWidth: .infinity, minHeight: 96, alignment: .topLeading)
                  .padding(14)
              }
            }
          } else if let detailError {
            RigidCardContainer {
              HStack(spacing: 10) {
                Text(detailError)
                  .font(.footnote)
                  .foregroundStyle(AppDesign.danger)
                  .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 8)
                Button {
                  AppHaptics.selection()
                  Task { await loadDetail() }
                } label: {
                  Text("重试")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(AppDesign.accent)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .liquidGlassCapsule(interactive: true, tint: AppDesign.accent)
                    .frame(minWidth: 44, minHeight: 44)
                    .contentShape(Rectangle())
                }
                .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
              }
              .frame(maxWidth: .infinity, minHeight: 64)
              .padding(14)
            }
          }
        }
      }
      .padding(.vertical, AppDesign.Space.page)
      }
    }
    .softScrollEdges([.top, .bottom])
    .opaqueRouteSurface()
    .navigationTitle("市场详情")
    .navigationBarTitleDisplayMode(.inline)
    .task {
      await loadDetail()
    }
  }

  private func loadDetail() async {
    loading = true
    detailError = nil
    defer { loading = false }
    do {
      detail = try await content.getMarketStyleDetail(id: style.id)
    } catch {
      detailError = error.localizedDescription
    }
  }
}
