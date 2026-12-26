import OpenLessShared
import SwiftUI
import UniformTypeIdentifiers

// MARK: - L2 Styles Screen (P05: Compact Minimal Cards, Edit-Mode Right Shift, Center-Lifted Long Press, Zoom Detail, ZIP Import)

struct StylesScreen: View {
  @ObservedObject var content: ContentLibraryUseCase
  @ObservedObject var providers: ProviderConfigUseCase
  @ObservedObject var router: AppRouter
  let dialogAPI: DialogAPI
  let zoomNS: Namespace.ID

  @State private var selectedIDs: Set<String> = []
  @State private var departingIDs: Set<String> = []
  @State private var importerPresented = false
  @State private var marketButtonPulse = 0
  @State private var selectButtonPulse = 0
  @State private var cardFrameRegistry = GlobalFrameRegistry()
  @State private var lastLiftedStyleID: String?
  @State private var pressedStyleID: String?
  @AccessibilityFocusState private var focusedStyleID: String?
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.appAccentColor) private var appAccentColor
  @Environment(\.adaptiveWindow) private var adaptiveWindow
  @Environment(\.scenePhase) private var scenePhase

  private var packs: [InstalledStyle] {
    content.installedStylesState.value?.packs ?? [
      InstalledStyle(id: "builtin.raw", name: "原文", description: "", kind: "builtin", baseMode: "raw", enabled: true, active: true),
    ]
  }

  private var activeStyleID: String {
    content.installedStylesState.value?.activeStylePackId ?? "builtin.raw"
  }

  private var removablePacks: [InstalledStyle] {
    packs.filter(\.canRemove)
  }

  private var inlineHeader: Bool {
    adaptiveWindow.prefersInlineTitleHeader
  }

  private var navigationTitleText: String {
    router.stylesSelectionMode ? "选择风格" : "风格"
  }


  @ViewBuilder
  private var trailingControls: some View {
    if router.stylesSelectionMode {
      if adaptiveWindow.usesSideRail {
        Button {
          AppHaptics.selection()
          exitSelectionMode()
        } label: {
          Image(systemName: "checkmark")
            .font(.system(size: 16, weight: .bold))
            .accessibilityLabel("完成选择")
        }
        .tint(AppDesign.accent)
      } else {
        Button("完成") {
          AppHaptics.selection()
          exitSelectionMode()
        }
        .font(.subheadline.weight(.semibold))
      }
    } else {
      Button {
        selectButtonPulse += 1
        AppHaptics.selection()
        enterSelectionMode()
      } label: {
        Label {
          Text("选择风格")
        } icon: {
          Image(uiImage: KubaiIconRasterizer.image(for: .checkCircle, size: 19, strokeWidth: 2.0))
            .renderingMode(.template)
        }
        .foregroundStyle(AppDesign.ink)
        .opacity(removablePacks.isEmpty ? 0.35 : 1.0)
      }
      .disabled(removablePacks.isEmpty)
      .accessibilityLabel("选择风格")
      .accessibilityIdentifier("stylesSelectButton")

      Button {
        marketButtonPulse += 1
        AppHaptics.selection()
        router.push(.styleMarket)
      } label: {
        Label {
          Text("风格市场")
        } icon: {
          Image(uiImage: KubaiIconRasterizer.image(for: .grid, size: 18, strokeWidth: 2.0))
            .renderingMode(.template)
        }
        .foregroundStyle(AppDesign.ink)
      }
      .accessibilityLabel("风格市场")
      .accessibilityIdentifier("stylesMarketButton")
    }
  }

  private var inlineHeaderRow: some View {
    let occlusion = adaptiveWindow.topOcclusionHorizontalInsets
    return HStack(spacing: 8) {
      Text(navigationTitleText)
        .font(.system(size: 30, weight: .bold))
        .foregroundStyle(AppDesign.ink)
        .lineLimit(1)
        .accessibilityAddTraits(.isHeader)
      Spacer(minLength: 8)
      // On Duo vertical rail postures, Styles actions migrate into the side rail Page Action Slot.
      if !adaptiveWindow.usesSideRail {
        HStack(spacing: 4) {
          trailingControls
            .labelStyle(.iconOnly)
            .frame(minWidth: 40, minHeight: 40)
        }
        .padding(.horizontal, router.stylesSelectionMode ? 12 : 4)
        .frame(minHeight: 44)
        .liquidGlassCapsule(interactive: false)
      }
    }
    .padding(.leading, occlusion.leading)
    .padding(.trailing, occlusion.trailing)
    .frame(minHeight: adaptiveWindow.usesCompactHeight ? 44 : 56)
    .padding(.top, adaptiveWindow.usesCompactHeight ? 4 : 8)
    .padding(.bottom, adaptiveWindow.usesCompactHeight ? 4 : 8)
  }

  var body: some View {
    let _ = appAccentColor
    ScrollViewReader { scrollProxy in
      ScrollView {
        VStack(alignment: .leading, spacing: 16) {
          Color.clear.frame(height: 0).id("stylesTopAnchor")
          DelayedSkeletonContainer(
            isLoading: content.installedStylesState.isLoading,
            hasContent: content.installedStylesState.value != nil
          ) {
            SkeletonCardListView(style: .styles)
          } content: {
            if packs.isEmpty {
              AdaptivePaneContainer {
                VStack(spacing: 0) {
                FlatEmptyStateView(
                  icon: .sparkles,
                  title: "尚无已安装风格",
                  subtitle: "前往风格市场或导入本地风格包。"
                )
                Button {
                  AppHaptics.selection()
                  router.push(.styleMarket)
                } label: {
                  Text("风格市场")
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
            } else {
              AdaptiveCardColumns(items: packs, minItemWidth: 288, itemSpacing: 16) { idx, style in
                styleRow(style)
                  .staggeredEntrance(index: idx)
                  .transition(.asymmetric(insertion: .opacity, removal: .identity))
              }
            }
          }
      }
      .padding(.top, 8)
      .padding(.bottom, adaptiveWindow.rootScrollBottomClearance)
      }
      .onChange(of: router.scrollToTopTick[.styles] ?? 0) { _ in
        withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)) {
          scrollProxy.scrollTo("stylesTopAnchor", anchor: .top)
        }
      }
    }
    .scrollContentBackground(.hidden)
    .background { PersistentAppBackground() }
    .softScrollEdges([.top, .bottom])
    .safeAreaInset(edge: .top, spacing: 0) {
      if inlineHeader {
        if let panes = adaptiveWindow.verticalPanes {
          let margin = adaptiveWindow.pageMargin
          let paneWidth = max(0, panes.left.width - 2 * margin)
          HStack(spacing: 0) {
            inlineHeaderRow
              .frame(width: paneWidth, alignment: .leading)
              .padding(.horizontal, margin)
            Color.clear.frame(height: 0)
          }
          .frame(maxWidth: .infinity, alignment: .leading)
        } else {
          let boundedWidth = adaptiveWindow.contentWidth > 0 ? adaptiveWindow.contentWidth + 2 * adaptiveWindow.pageMargin : CGFloat.infinity
          inlineHeaderRow
            .padding(.horizontal, adaptiveWindow.pageMargin)
            .frame(maxWidth: boundedWidth)
            .frame(maxWidth: .infinity)
        }
      }
    }
    .navigationTitle(adaptiveWindow.usesSideRail ? "" : navigationTitleText)
    .navigationBarTitleDisplayMode(inlineHeader ? .inline : .large)
    .toolbarBackground(adaptiveWindow.usesSideRail ? .hidden : .automatic, for: .navigationBar)
    .toolbar((inlineHeader && !adaptiveWindow.usesSideRail) ? .hidden : .visible, for: .navigationBar)
    .duoPageActionToolbar(inNavigationBar: !inlineHeader) {
      trailingControls
    }
    .ignoresSafeArea(.container, edges: adaptiveWindow.usesSideRail ? .top : [])
    .fileImporter(
      isPresented: $importerPresented,
      allowedContentTypes: [.zip],
      allowsMultipleSelection: false
    ) { result in
      handleArchiveImport(result)
    }
    .onChange(of: router.pendingImportStyleTrigger) { _ in
      if router.selectedTab == .styles {
        importerPresented = true
      }
    }
    .onChange(of: selectedIDs) { ids in
      router.stylesSelectedCount = ids.count
    }
    .onChange(of: router.stylesSelectionMode) { active in
      if !active && !selectedIDs.isEmpty {
        selectedIDs.removeAll()
        router.stylesSelectedCount = 0
      }
    }
    .onChange(of: router.centerLift?.sourceID) { activeID in
      if let activeID {
        lastLiftedStyleID = activeID
      } else if let previousID = lastLiftedStyleID {
        lastLiftedStyleID = nil
        Task { @MainActor in
          try? await Task.sleep(for: .milliseconds(60))
          focusedStyleID = previousID
        }
      }
    }
    .onAppear {
      router.onStylesBatchDelete = { confirmDeleteSelectedStyles() }
    }
    .onChange(of: scenePhase) { phase in
      guard phase == .active, router.selectedTab == .styles, content.installedStylesState.value == nil else { return }
      Task { await content.loadInstalledStyles() }
    }
    .task {
      if content.installedStylesState.value == nil {
        await content.loadInstalledStyles()
      }
    }
  }

  // MARK: - Compact Minimal Style Row (Zero Long Descriptions, Rigid Right Shift in Edit Mode)

  private func styleRow(_ style: InstalledStyle) -> some View {
    let isActive = style.id == activeStyleID
    let isSelecting = router.stylesSelectionMode
    let selected = selectedIDs.contains(style.id)
    let departing = departingIDs.contains(style.id)

    return HStack(spacing: isSelecting ? 12 : 0) {
      if isSelecting {
        Button {
          guard style.canRemove else { return }
          toggleSelection(style.id)
        } label: {
          ZStack {
            Circle()
              .strokeBorder(
                style.canRemove ? (selected ? AppDesign.accent : AppDesign.inkTertiary) : AppDesign.inkTertiary.opacity(0.3),
                lineWidth: 1.8
              )
              .background(Circle().fill(selected ? AppDesign.accent : .clear))
              .frame(width: 24, height: 24)
            if selected {
              KubaiLineIcon(.check, size: 12, strokeWidth: 2.5)
                .foregroundStyle(.white)
            }
          }
        }
        .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.90))
        .disabled(!style.canRemove)
        .accessibilityHidden(true)
        .transition(reduceMotion ? .opacity : .scale(scale: 0.72).combined(with: .opacity))
      }

      let isLiftedSource = router.centerLift?.sourceID == style.id
      let activate: () -> Void = {
        AppHaptics.selection()
        if isSelecting {
          if style.canRemove { toggleSelection(style.id) }
        } else {
          router.push(.styleDetail(style))
        }
      }
      compactStyleCard(style: style, isActive: isActive, isSelecting: isSelecting)
        .registerGlobalFrame(id: style.id, in: cardFrameRegistry)
        .opacity(isLiftedSource ? 0 : (pressedStyleID == style.id ? 0.92 : 1))
        .scaleEffect(pressedStyleID == style.id && !reduceMotion ? 0.985 : 1.0)
        .animation(
          AppDesign.Motion.resolve(.spring(response: 0.22, dampingFraction: 0.82), reduceMotion: reduceMotion),
          value: pressedStyleID == style.id
        )
        .accessibilityFocused($focusedStyleID, equals: style.id)
        .zoomTransitionSource(id: "style-\(style.id)", in: zoomNS)
        .onTapGesture(perform: activate)
        .onLongPressGesture(minimumDuration: 0.35, pressing: { isPressing in
          if isPressing {
            pressedStyleID = style.id
          } else if pressedStyleID == style.id {
            pressedStyleID = nil
          }
        }) {
          pressedStyleID = nil
          guard !isSelecting else { return }
          presentCenteredLift(for: style, isActive: isActive)
        }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
        .accessibilityAddTraits((isSelecting ? selected : isActive) ? .isSelected : [])
        .accessibilityAction { activate() }
        .accessibilityActions {
          if !isSelecting {
            Button("更多操作") { presentCenteredLift(for: style, isActive: isActive) }
            if !isActive {
              Button("使用") { activateStyle(style) }
            }
          }
        }
        .disabled(isSelecting && !style.canRemove)
    }
    .peelUpDeparture(departing)
  }

  private func compactStyleCard(style: InstalledStyle, isActive: Bool, isSelecting: Bool = false) -> some View {
    RigidCardContainer(
      strokeColor: isActive ? AppDesign.accent.opacity(0.55) : AppDesign.cardBorder,
      strokeWidth: isActive ? 1.2 : 0.5
    ) {
      HStack(spacing: 12) {
        ZStack {
          RoundedRectangle(cornerRadius: AppDesign.Radius.inner, style: .continuous)
            .fill(isActive ? AppDesign.accentSoft : AppDesign.surfaceSecondary)
            .frame(width: 36, height: 36)
          KubaiLineIcon(style.isRaw ? .doc : .sparkles, size: 17, strokeWidth: 1.95)
            .foregroundStyle(isActive ? AppDesign.accent : AppDesign.inkSecondary)
        }

        VStack(alignment: .leading, spacing: 2) {
          Text(style.name)
            .font(.body.weight(.semibold))
            .foregroundStyle(AppDesign.ink)
            .lineLimit(1)

          HStack(spacing: 6) {
            Text(style.version)
              .font(.caption2.monospacedDigit())
              .foregroundStyle(AppDesign.inkTertiary)
            if let author = style.originAuthorLogin, !author.isEmpty {
              Text("@\(author)")
                .font(.caption2)
                .foregroundStyle(AppDesign.inkTertiary)
                .lineLimit(1)
            }
          }
        }

        Spacer()

        if !isSelecting {
          ZStack(alignment: .trailing) {
            if isActive {
              HStack(spacing: 4) {
                Text("当前风格")
                  .font(.caption.weight(.semibold))
                KubaiLineIcon(.checkCircle, size: 16, strokeWidth: 2.1)
              }
              .foregroundStyle(AppDesign.accent)
              .frame(minHeight: 44, alignment: .trailing)
              .transition(.opacity)
            } else {
              Button {
                activateStyle(style)
              } label: {
                Text("使用")
                  .font(.caption.weight(.semibold))
                  .foregroundStyle(AppDesign.ink)
                  .padding(.horizontal, 12)
                  .padding(.vertical, 6)
                  .liquidGlassCapsule(interactive: true)
                  .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
                  .contentShape(Rectangle())
              }
              .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
              .transition(.opacity)
            }
          }
          .frame(minWidth: 72, minHeight: 44, alignment: .trailing)
          .animation(AppDesign.Motion.resolve(.easeOut(duration: 0.16), reduceMotion: reduceMotion), value: isActive)
        }
      }
      .frame(minHeight: 44)
      .padding(.horizontal, 14)
      .padding(.vertical, 12)
    }
  }

  // MARK: - L5 + L6 Centered Long-Press Card Lift

  private func presentCenteredLift(for style: InstalledStyle, isActive: Bool) {
    AppHaptics.impact(.medium)
    var actions: [CenterLiftMenuAction] = []
    if !isActive {
      actions.append(CenterLiftMenuAction(title: "设为当前", icon: .checkCircle) {
        activateStyle(style)
      })
    }
    actions.append(CenterLiftMenuAction(title: "查看详情", icon: .info) {
      router.push(.styleDetail(style))
    })
    if style.canRemove {
      actions.append(CenterLiftMenuAction(title: "移除", icon: .trash, isDestructive: true) {
        dialogAPI.confirm(title: "移除此风格？", confirmTitle: "移除") {
          removeStyles(ids: [style.id])
        }
      })
    }

    let sourceFrame = cardFrameRegistry.frame(for: style.id)
    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.menuOpen, reduceMotion: reduceMotion)) {
      router.centerLift = CenterLiftPresentation(
        sourceID: style.id,
        sourceFrame: sourceFrame,
        cardContent: AnyView(compactStyleCard(style: style, isActive: isActive)),
        actions: actions
      )
    }
  }

  // MARK: - Actions

  private func enterSelectionMode() {
    selectedIDs.removeAll()
    router.stylesSelectedCount = 0
    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.inScreenReorder, reduceMotion: reduceMotion)) {
      router.stylesSelectionMode = true
    }
  }

  private func exitSelectionMode() {
    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.inScreenReorder, reduceMotion: reduceMotion)) {
      router.stylesSelectionMode = false
      selectedIDs.removeAll()
      router.stylesSelectedCount = 0
    }
  }

  private func toggleSelection(_ id: String) {
    if selectedIDs.contains(id) {
      selectedIDs.remove(id)
    } else {
      selectedIDs.insert(id)
    }
  }

  private func activateStyle(_ style: InstalledStyle) {
    AppHaptics.selection()
    Task {
      do {
        try await content.setActiveStylePack(id: style.id)
        dialogAPI.showToast("已选用", tone: .success)
      } catch {
        dialogAPI.showToast(error.localizedDescription, tone: .error)
      }
    }
  }

  private func confirmDeleteSelectedStyles() {
    let ids = Array(selectedIDs)
    guard !ids.isEmpty else { return }
    dialogAPI.confirm(
      title: "移除此风格？",
      message: "将移除选中的 \(ids.count) 个风格。",
      confirmTitle: "移除"
    ) {
      removeStyles(ids: ids, exitSelection: true)
    }
  }

  private func removeStyles(ids: [String], exitSelection: Bool = false) {
    guard !ids.isEmpty else { return }
    AppHaptics.impact(.medium)
    withAnimation(AppDesign.Motion.resolve(.easeOut(duration: AppDesign.Motion.peelDuration), reduceMotion: reduceMotion)) {
      departingIDs.formUnion(ids)
    }
    Task { @MainActor in
      try? await Task.sleep(for: .milliseconds(185))
      let removedLocally = { content.removeStylePacksLocally(ids: ids) }
      withAnimation(AppDesign.Motion.resolve(.spring(response: 0.34, dampingFraction: 0.88), reduceMotion: reduceMotion)) {
        if exitSelection {
          router.stylesSelectionMode = false
          selectedIDs.removeAll()
          router.stylesSelectedCount = 0
        }
        removedLocally()
      }
      do {
        try await content.commitDeleteStylePacks(ids: ids)
        try? await Task.sleep(for: .milliseconds(60))
        dialogAPI.showToast("已移除", tone: .success)
        try? await Task.sleep(for: .milliseconds(300))
        var transaction = Transaction()
        transaction.disablesAnimations = true
        withTransaction(transaction) {
          departingIDs.subtract(ids)
        }
      } catch {
        withAnimation(AppDesign.Motion.resolve(.spring(response: 0.34, dampingFraction: 0.88), reduceMotion: reduceMotion)) {
          departingIDs.subtract(ids)
        }
        await content.loadInstalledStyles()
        dialogAPI.showToast(error.localizedDescription, tone: .error)
      }
    }
  }

  private func handleArchiveImport(_ result: Result<[URL], Error>) {
    switch result {
    case .failure(let error):
      dialogAPI.showToast(error.localizedDescription, tone: .error)
    case .success(let urls):
      guard let url = urls.first else { return }
      let jobID = "style-import"
      let filename = url.lastPathComponent
      DialogAPI.shared.upsertProgress(
        id: jobID,
        icon: .cloudUpload,
        title: "正在导入风格包",
        detail: filename,
        fraction: nil,
        delayMs: 400
      )
      Task {
        do {
          let base64 = try await Task.detached(priority: .userInitiated) {
            try StyleArchiveImport.readBoundedBase64(from: url)
          }.value
          try await content.importStyleArchive(base64: base64)
          DialogAPI.shared.completeProgress(
            id: jobID,
            title: "已导入风格包",
            detail: filename
          )
        } catch {
          DialogAPI.shared.failProgress(
            id: jobID,
            title: "风格包导入失败",
            reason: error.localizedDescription
          )
        }
      }
    }
  }
}

// MARK: - L3 Style Detail View (P06: Zoom Transition + Active Sync)

struct StyleDetailView: View {
  let style: InstalledStyle
  @ObservedObject var content: ContentLibraryUseCase
  @ObservedObject var providers: ProviderConfigUseCase
  let dialogAPI: DialogAPI
  @Environment(\.dismiss) private var dismiss

  @State private var editorPresented = false

  private var liveStyle: InstalledStyle {
    content.installedStylesState.value?.packs.first(where: { $0.id == style.id }) ?? style
  }

  private var isActive: Bool {
    content.installedStylesState.value?.activeStylePackId == liveStyle.id
  }

  var body: some View {
    ScrollView {
      AdaptivePaneContainer(maxReadableWidth: 680) {
        VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        RigidCardContainer {
          VStack(alignment: .leading, spacing: 12) {
            HStack {
              VStack(alignment: .leading, spacing: 4) {
                Text(liveStyle.name)
                  .font(.title3.weight(.bold))
                  .foregroundStyle(AppDesign.ink)
                Text("版本 \(liveStyle.version)")
                  .font(.caption.monospacedDigit())
                  .foregroundStyle(AppDesign.inkSecondary)
              }
              Spacer()
              HStack(spacing: 4) {
                Text("当前风格")
                  .font(.caption.weight(.semibold))
                Image(systemName: "checkmark.circle.fill")
                  .font(.caption.weight(.semibold))
              }
              .foregroundStyle(AppDesign.accent)
              .opacity(isActive ? 1 : 0)
              .accessibilityHidden(!isActive)
              .animation(.easeOut(duration: 0.16), value: isActive)
            }

            if !liveStyle.description.isEmpty {
              Text(liveStyle.description)
                .font(.subheadline)
                .foregroundStyle(AppDesign.inkSecondary)
                .fixedSize(horizontal: false, vertical: true)
            }

            Button {
              Task {
                do {
                  try await content.setActiveStylePack(id: liveStyle.id)
                  dialogAPI.showToast("已选用", tone: .success)
                } catch {
                  dialogAPI.showToast(error.localizedDescription, tone: .error)
                }
              }
            } label: {
              Text(isActive ? "已选用" : "设为当前")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(.white)
                .frame(maxWidth: .infinity)
                .frame(height: 44)
                .contentShape(Capsule())
                .liquidGlassProminent(
                  tint: isActive ? AppDesign.success : AppDesign.accent,
                  interactive: !isActive
                )
            }
            .buttonStyle(LiquidGlassPressButtonStyle())
            .disabled(isActive)
          }
          .padding(16)
        }

        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "详细信息")
          FlatGroupContainer {
            infoRow(title: "基础模式", value: localizedBaseMode(liveStyle.baseMode))
            if let model = liveStyle.recommendedModel, !model.isEmpty {
              FlatRowDivider()
              infoRow(title: "模型", value: model)
            }
            if let author = liveStyle.originAuthorLogin, !author.isEmpty {
              FlatRowDivider()
              infoRow(title: "作者", value: "@\(author)")
            }
          }
        }

        if !liveStyle.prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || liveStyle.canRemove {
          VStack(alignment: .leading, spacing: 0) {
            HStack {
              FlatSectionHeader(title: "提示词")
              Spacer()
              if liveStyle.canRemove {
                Button {
                  AppHaptics.selection()
                  editorPresented = true
                } label: {
                  Text("编辑")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(AppDesign.accent)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 5)
                    .liquidGlassCapsule(interactive: true, tint: AppDesign.accent)
                    .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
                    .contentShape(Rectangle())
                }
                .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
              }
            }
            RigidCardContainer {
              Text(liveStyle.prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "未填写提示词" : liveStyle.prompt)
                .font(.footnote)
                .foregroundStyle(AppDesign.inkSecondary)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(14)
            }
          }
        }

        if liveStyle.canRemove {
          Button {
            dialogAPI.confirm(title: "移除此风格？", confirmTitle: "移除") {
              Task {
                do {
                  try await content.deleteStylePacks(ids: [liveStyle.id])
                  dismiss()
                } catch {
                  dialogAPI.showToast(error.localizedDescription, tone: .error)
                }
              }
            }
          } label: {
            Text("移除")
              .font(.body.weight(.semibold))
              .foregroundStyle(.white)
              .frame(maxWidth: .infinity)
              .frame(height: 48)
              .contentShape(Capsule())
              .liquidGlassProminent(tint: AppDesign.danger)
          }
          .buttonStyle(LiquidGlassPressButtonStyle())
        }
      }
      .padding(.vertical, AppDesign.Space.page)
      }
    }
    .softScrollEdges()
    .opaqueRouteSurface()
    .navigationTitle(liveStyle.name)
    .navigationBarTitleDisplayMode(.inline)
    .sheet(isPresented: $editorPresented) {
      StylePromptEditorSheet(style: liveStyle, content: content, dialogAPI: dialogAPI)
    }
  }

  private func infoRow(title: String, value: String) -> some View {
    HStack {
      Text(title)
        .font(.subheadline)
        .foregroundStyle(AppDesign.inkSecondary)
      Spacer()
      Text(value)
        .font(.subheadline)
        .foregroundStyle(AppDesign.ink)
    }
    .padding(.horizontal, 16)
    .frame(minHeight: 48)
  }

  private func localizedBaseMode(_ mode: String) -> String {
    switch mode.lowercased() {
    case "raw": return "原文"
    case "light": return "轻度润色"
    case "structured": return "清晰结构"
    case "formal": return "正式专业"
    case "polish": return "润色"
    case "translate", "translation": return "翻译"
    case "edit", "voice_edit": return "语音编辑"
    default: return mode
    }
  }
}

private struct StylePromptEditorSheet: View {
  let style: InstalledStyle
  @ObservedObject var content: ContentLibraryUseCase
  let dialogAPI: DialogAPI
  @Environment(\.dismiss) private var dismiss

  @State private var name: String
  @State private var baseMode: String
  @State private var prompt: String
  @State private var saving = false

  init(style: InstalledStyle, content: ContentLibraryUseCase, dialogAPI: DialogAPI) {
    self.style = style
    self.content = content
    self.dialogAPI = dialogAPI
    _name = State(initialValue: style.name)
    _baseMode = State(initialValue: style.baseMode)
    _prompt = State(initialValue: style.prompt)
  }

  var body: some View {
    NavigationStack {
      Form {
        Section("名称") {
          TextField("名称", text: $name)
        }
        .listRowBackground(AppDesign.surface)

        Section("基础模式") {
          Picker("基础模式", selection: $baseMode) {
            Text("原文").tag("raw")
            Text("轻度润色").tag("light")
            Text("清晰结构").tag("structured")
            Text("正式专业").tag("formal")
          }
          .pickerStyle(.menu)
        }
        .listRowBackground(AppDesign.surface)

        Section("提示词") {
          TextEditor(text: $prompt)
            .font(.footnote)
            .frame(minHeight: 180)
        }
        .listRowBackground(AppDesign.surface)
      }
      .opaqueRouteSurface()
      .navigationTitle("编辑")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("保存") {
            Task { await save() }
          }
          .disabled(saving || name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
      }
    }
    .liquidGlassSheetPresentation()
  }

  private func save() async {
    saving = true
    defer { saving = false }
    do {
      _ = try await content.saveStylePack(
        id: style.id,
        name: name,
        description: style.description,
        baseMode: baseMode,
        prompt: prompt,
        enabled: style.enabled,
        activate: false
      )
      dialogAPI.showToast("已保存", tone: .success)
      dismiss()
    } catch {
      dialogAPI.showToast(error.localizedDescription, tone: .error)
    }
  }
}
