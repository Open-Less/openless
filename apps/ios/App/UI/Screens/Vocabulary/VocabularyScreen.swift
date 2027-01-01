import OpenLessShared
import SwiftUI

// MARK: - L2 Vocabulary Screen (P04: Segmented Reflow, Gallery Drag Multi-Select, Native `···` Menu, Keyboard-Docked Editor)

private struct IdentifiedPhrase: Identifiable {
  let id: String
  let phrase: String
}

private struct VocabItemFramePreferenceKey: PreferenceKey {
  nonisolated(unsafe) static var defaultValue: [String: CGRect] = [:]
  static func reduce(value: inout [String: CGRect], nextValue: () -> [String: CGRect]) {
    value.merge(nextValue(), uniquingKeysWith: { _, latest in latest })
  }
}

struct VocabularyScreen: View {
  @ObservedObject var content: ContentLibraryUseCase
  @ObservedObject var router: AppRouter
  let dialogAPI: DialogAPI

  @State private var selectedSource: VocabularySource = .all
  @State private var searchQuery = ""
  @FocusState private var searchFocused: Bool
  @State private var selectedIDs: Set<String> = []
  @State private var itemFrames: [String: CGRect] = [:]
  @State private var dragSelectingMode: Bool? = nil
  @State private var dragVisitedIDs: Set<String> = []
  @State private var departingIDs: Set<String> = []
  @State private var groupEditorTarget: GroupEditorSheetTarget?
  @State private var showingCorrectionRules = false
  @State private var cardFrameRegistry = GlobalFrameRegistry()
  @State private var editingSourceID: String?
  @State private var pressedEntryID: String?
  @AccessibilityFocusState private var focusedEntryID: String?

  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.appAccentColor) private var appAccentColor
  @Environment(\.adaptiveWindow) private var adaptiveWindow
  @Environment(\.scenePhase) private var scenePhase

  private enum GroupEditorSheetTarget: Identifiable {
    case create
    case edit(CoreVocabularyGroup)

    var id: String {
      switch self {
      case .create: "create"
      case .edit(let group): "edit:\(group.id)"
      }
    }
  }

  private var activeGroup: CoreVocabularyGroup? {
    content.activeVocabularyGroup
  }

  private var inlineHeader: Bool {
    adaptiveWindow.prefersInlineTitleHeader
  }

  private var navigationTitleText: String {
    router.vocabSelectionMode ? "选择词条" : (activeGroup?.name ?? "词典")
  }

  private var filteredEntries: [CoreVocabularyEntry] {
    let q = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    return content.visibleVocabulary.filter { entry in
      if selectedSource != .all && entry.classifiedSource != selectedSource {
        return false
      }
      if q.isEmpty { return true }
      return entry.phrase.lowercased().contains(q)
    }
  }

  private var filteredGroupPhrases: [String] {
    guard let group = activeGroup else { return [] }
    let q = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    if q.isEmpty { return group.phrases }
    return group.phrases.filter { $0.lowercased().contains(q) }
  }

  var body: some View {
    let _ = appAccentColor
    ScrollViewReader { scrollProxy in
      ScrollView {
        VStack(alignment: .leading, spacing: 16) {
          Color.clear.frame(height: 0).id("vocabTopAnchor")
          if let group = activeGroup {
          if filteredGroupPhrases.isEmpty {
            AdaptivePaneContainer {
              VStack(spacing: 0) {
              FlatEmptyStateView(
                icon: .book,
                title: searchQuery.isEmpty ? "还没有词条" : "没有匹配的词条",
                subtitle: searchQuery.isEmpty ? "点击右下角加号，添加常用人名或术语。" : "试试其他来源或搜索词。"
              )
              if searchQuery.isEmpty {
                Button {
                  AppHaptics.selection()
                  openAddWordEditor()
                } label: {
                  Text("添加词条")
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
            }
          } else {
            AdaptiveCardColumns(
              items: filteredGroupPhrases.map { IdentifiedPhrase(id: $0, phrase: $0) },
              minItemWidth: 288,
              itemSpacing: 10,
              maxColumns: 2
            ) { idx, item in
              groupPhraseRow(item.phrase, in: group)
                .staggeredEntrance(index: idx)
            }
            .modifier(ListEntranceScopeModifier())
            .animation(
              AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion),
              value: filteredGroupPhrases
            )
          }
        } else {
          DelayedSkeletonContainer(
            isLoading: content.vocabularyState.isLoading,
            hasContent: !filteredEntries.isEmpty
          ) {
            SkeletonCardListView(style: .vocabulary)
          } content: {
            if filteredEntries.isEmpty {
              AdaptivePaneContainer {
                VStack(spacing: 0) {
                FlatEmptyStateView(
                  icon: .book,
                  title: searchQuery.isEmpty ? "还没有词条" : "没有匹配的词条",
                  subtitle: searchQuery.isEmpty ? "点击右下角加号，添加常用人名或术语。" : "试试其他来源或搜索词。"
                )
                if searchQuery.isEmpty {
                  Button {
                    AppHaptics.selection()
                    openAddWordEditor()
                  } label: {
                    Text("添加词条")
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
              }
            } else {
              AdaptiveCardColumns(
                items: filteredEntries,
                minItemWidth: 288,
                itemSpacing: 10,
                maxColumns: 2
              ) { idx, entry in
                vocabularyRow(entry)
                  .staggeredEntrance(index: idx)
                  .transition(.opacity)
                  .background {
                    if router.vocabSelectionMode {
                      GeometryReader { proxy in
                        Color.clear.preference(
                          key: VocabItemFramePreferenceKey.self,
                          value: [entry.id: proxy.frame(in: .named("vocabListSpace"))]
                        )
                      }
                    }
                  }
              }
              .animation(
                AppDesign.Motion.resolve(AppDesign.Motion.inScreenReorder, reduceMotion: reduceMotion),
                value: filteredEntries.map(\.id)
              )
              .coordinateSpace(name: "vocabListSpace")
              .onPreferenceChange(VocabItemFramePreferenceKey.self) { frames in
                itemFrames = frames
              }
              .simultaneousGesture(
                router.vocabSelectionMode
                  ? DragGesture(minimumDistance: 12, coordinateSpace: .named("vocabListSpace"))
                    .onChanged { value in
                      handleGalleryDragSelection(at: value.location)
                    }
                    .onEnded { _ in
                      dragSelectingMode = nil
                      dragVisitedIDs.removeAll()
                    }
                  : nil
              )
            }
          }
        }
      }
      .padding(.top, 8)
      .padding(.bottom, adaptiveWindow.rootScrollBottomClearance)
      .animation(
        AppDesign.Motion.resolve(AppDesign.Motion.easeOutDefault, reduceMotion: reduceMotion),
        value: selectedSource
      )
      .animation(
        AppDesign.Motion.resolve(AppDesign.Motion.easeOutDefault, reduceMotion: reduceMotion),
        value: content.activeVocabularyGroupID
      )
      }
      .scrollDismissesKeyboard(.interactively)
      .softScrollEdges([.top, .bottom])
      .onChange(of: router.scrollToTopTick[.vocab] ?? 0) { _ in
        withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)) {
          scrollProxy.scrollTo("vocabTopAnchor", anchor: .top)
        }
      }
    }
    .scrollContentBackground(.hidden)
    .background { PersistentAppBackground() }
    .safeAreaInset(edge: .top, spacing: 0) {
      Group {
        if let panes = adaptiveWindow.verticalPanes {
          let margin = adaptiveWindow.pageMargin
          let paneWidth = max(0, panes.left.width - 2 * margin)
          VStack(alignment: .leading, spacing: 0) {
            if inlineHeader {
              inlineHeaderRow
                .frame(width: paneWidth, alignment: .leading)
                .padding(.horizontal, margin)
            }
            fixedTopControls
              .frame(width: paneWidth)
              .padding(.horizontal, margin)
              .padding(.vertical, 6)
          }
          .frame(maxWidth: .infinity, alignment: .leading)
        } else {
          let boundedWidth = adaptiveWindow.contentWidth > 0 ? adaptiveWindow.contentWidth + 2 * adaptiveWindow.pageMargin : CGFloat.infinity
          VStack(spacing: 0) {
            if inlineHeader {
              inlineHeaderRow
                .padding(.horizontal, adaptiveWindow.pageMargin)
                .frame(maxWidth: boundedWidth)
                .frame(maxWidth: .infinity)
            }
            fixedTopControls
              .padding(.horizontal, adaptiveWindow.pageMargin)
              .frame(maxWidth: boundedWidth)
              .frame(maxWidth: .infinity)
              .padding(.vertical, 6)
          }
        }
      }
    }
    .navigationTitle(adaptiveWindow.usesSideRail ? "" : navigationTitleText)
    .navigationBarTitleDisplayMode(inlineHeader ? .inline : .large)
    .toolbarBackground(adaptiveWindow.usesSideRail ? .hidden : .automatic, for: .navigationBar)
    .toolbar((inlineHeader && !adaptiveWindow.usesSideRail) ? .hidden : .visible, for: .navigationBar)
    .duoPageActionToolbar(inNavigationBar: !inlineHeader) {
      trailingControl
    }
    .ignoresSafeArea(.container, edges: adaptiveWindow.usesSideRail ? .top : [])
    .sheet(item: $groupEditorTarget) { target in
      VocabularyGroupEditorSheet(
        editingGroup: {
          if case .edit(let group) = target { return group }
          return nil
        }(),
        builtinPresets: content.builtinVocabularyPresets,
        onSave: { id, name, phrases in
          try await content.saveVocabularyGroup(id: id, name: name, phrases: phrases, activate: true)
          dialogAPI.showToast(id == nil ? "已新建词典" : "已保存", tone: .success)
        }
      )
    }
    .sheet(isPresented: $showingCorrectionRules) {
      CorrectionRulesSheet(content: content)
    }
    .onChange(of: router.pendingAddWordTrigger) { _ in
      if router.selectedTab == .vocab {
        openAddWordEditor()
      }
    }
    .onChange(of: selectedIDs) { ids in
      router.vocabSelectedCount = ids.count
    }
    .onReceive(dialogAPI.$wordSheet.map { $0?.sourceID }.removeDuplicates()) { activeSourceID in
      if activeSourceID == nil, let previousID = editingSourceID {
        editingSourceID = nil
        Task { @MainActor in
          try? await Task.sleep(for: .milliseconds(60))
          focusedEntryID = previousID
        }
      } else {
        editingSourceID = activeSourceID
      }
    }
    .onAppear {
      router.onVocabBatchDelete = { confirmBatchDelete() }
    }
    .onChange(of: scenePhase) { phase in
      guard phase == .active, router.selectedTab == .vocab, content.vocabularyState.value == nil else { return }
      Task { await content.loadVocabulary() }
    }
    .task {
      if content.vocabularyState.value == nil {
        await content.loadVocabulary()
      }
    }
  }


  @ViewBuilder
  private var trailingControl: some View {
    if router.vocabSelectionMode {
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
      Menu {
        Menu {
          Button {
            AppHaptics.selection()
            switchVocabularyGroup(to: nil)
          } label: {
            if activeGroup == nil {
              Label("默认词典", systemImage: "checkmark")
            } else {
              Text("默认词典")
            }
          }

          ForEach(content.vocabularyGroups) { group in
            Button {
              AppHaptics.selection()
              switchVocabularyGroup(to: group.id)
            } label: {
              if activeGroup?.id == group.id {
                Label(group.name, systemImage: "checkmark")
              } else {
                Text(group.name)
              }
            }
          }

          Divider()

          Button {
            AppHaptics.selection()
            groupEditorTarget = .create
          } label: {
            Label("新建词典", systemImage: "plus")
          }
        } label: {
          Label("切换词典（\(activeGroup?.name ?? "默认词典")）", systemImage: "books.vertical")
        }

        if activeGroup == nil {
          Menu {
            ForEach(VocabularySource.filters) { source in
              Button {
                AppHaptics.selection()
                withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.easeOutDefault, reduceMotion: reduceMotion)) {
                  selectedSource = source
                }
              } label: {
                if selectedSource == source {
                  Label(source.title, systemImage: "checkmark")
                } else {
                  Text(source.title)
                }
              }
            }
          } label: {
            Label("来源：\(selectedSource.title)", systemImage: "line.3.horizontal.decrease.circle")
          }
        }

        Button {
          AppHaptics.selection()
          showingCorrectionRules = true
        } label: {
          Label("纠错规则", systemImage: "arrow.left.arrow.right")
        }

        Divider()

        if let group = activeGroup {
          Button {
            groupEditorTarget = .edit(group)
          } label: {
            Label("编辑词典", systemImage: "pencil")
          }

          Divider()

          Button(role: .destructive) {
            confirmDeleteGroup(group)
          } label: {
            Label("删除词典", systemImage: "trash")
          }
        } else {
          Button {
            enterSelectionMode()
          } label: {
            Label("选择词条", systemImage: "checkmark.circle")
          }

          Divider()

          Button(role: .destructive) {
            confirmClearVocabulary()
          } label: {
            Label("清空词库", systemImage: "trash")
          }
          .disabled(content.visibleVocabulary.isEmpty)
        }
      } label: {
        Label {
          Text("词典管理")
        } icon: {
          Image(uiImage: KubaiIconRasterizer.image(for: .more, size: 19, strokeWidth: 2.1))
            .renderingMode(.template)
        }
        .foregroundStyle(AppDesign.ink)
      }
      .accessibilityLabel("打开词条管理菜单")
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

      if activeGroup == nil && selectedSource != .all {
        Button {
          AppHaptics.selection()
          withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.easeOutDefault, reduceMotion: reduceMotion)) {
            selectedSource = .all
          }
        } label: {
          HStack(spacing: 4) {
            Text(selectedSource.title)
              .font(.caption.weight(.semibold))
            KubaiLineIcon(.xmark, size: 10, strokeWidth: 2.4)
          }
          .foregroundStyle(AppDesign.accent)
          .padding(.horizontal, 10)
          .padding(.vertical, 5)
          .background(Capsule().fill(AppDesign.accentSoft))
        }
        .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.94))
        .accessibilityLabel("清除来源筛选")
      }

      Spacer(minLength: 8)

      // On Duo vertical rail postures, `···` moves into the side rail Page Action Slot.
      if !adaptiveWindow.usesSideRail {
        trailingControl
          .labelStyle(.iconOnly)
          .frame(minWidth: 44, minHeight: 44)
          .padding(.horizontal, router.vocabSelectionMode ? 12 : 0)
          .contentShape(Capsule())
          .liquidGlassCapsule(interactive: true)
      }
    }
    .padding(.leading, occlusion.leading)
    .padding(.trailing, occlusion.trailing)
    .frame(minHeight: adaptiveWindow.usesCompactHeight ? 44 : 56)
    .padding(.top, adaptiveWindow.usesCompactHeight ? 4 : 8)
    .padding(.bottom, adaptiveWindow.usesCompactHeight ? 4 : 8)
  }

  // MARK: - Fixed Top Search Bar Only (Dictionary Switch & Source Filter Moved Into Top-Right `···` Menu)

  private var fixedTopControls: some View {
    let searchActive = searchFocused || !searchQuery.isEmpty
    return HStack(spacing: 8) {
      HStack(spacing: 8) {
        KubaiLineIcon(.search, size: 16, strokeWidth: 1.9)
          .foregroundStyle(AppDesign.inkSecondary)
        TextField("搜索词条", text: $searchQuery)
          .textFieldStyle(.plain)
          .font(.subheadline)
          .foregroundStyle(AppDesign.ink)
          .focused($searchFocused)
          .submitLabel(.search)
      }
      .padding(.leading, 14)
      .padding(.trailing, 38)
      .frame(maxWidth: .infinity)
      .frame(height: 44)
      .overlay(alignment: .trailing) {
        let showClear = !searchQuery.isEmpty && !searchFocused
        Button {
          AppHaptics.selection()
          withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.inScreenReorder, reduceMotion: reduceMotion)) {
            searchQuery = ""
          }
        } label: {
          KubaiLineIcon(.xmark, size: 11, strokeWidth: 2.3)
            .foregroundStyle(AppDesign.inkSecondary)
            .frame(width: 24, height: 24)
            .liquidGlassCircle(interactive: true)
            .frame(width: 40, height: 40)
            .contentShape(Rectangle())
        }
        .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
        .padding(.trailing, 2)
        .opacity(showClear ? 1 : 0)
        .scaleEffect(showClear || reduceMotion ? 1 : 0.85)
        .allowsHitTesting(showClear)
        .accessibilityHidden(!showClear)
        .animation(AppDesign.Motion.resolve(.easeOut(duration: 0.16), reduceMotion: reduceMotion), value: showClear)
        .accessibilityLabel("清空搜索内容")
      }
      .liquidGlassCapsule(interactive: false)

      if searchActive {
        Button {
          AppHaptics.selection()
          withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.34), reduceMotion: reduceMotion)) {
            searchQuery = ""
            searchFocused = false
          }
        } label: {
          KubaiLineIcon(.xmark, size: 16, strokeWidth: 2.2)
            .foregroundStyle(AppDesign.ink)
            .frame(width: 44, height: 44)
            .contentShape(Circle())
            .liquidGlassCircle(interactive: true)
        }
        .buttonStyle(LiquidGlassPressButtonStyle())
        .transition(
          reduceMotion
            ? .opacity
            : .asymmetric(
              insertion: .offset(x: 16).combined(with: .scale(scale: 0.92)).combined(with: .opacity),
              removal: .offset(x: 10).combined(with: .opacity)
            )
        )
        .accessibilityLabel("关闭搜索")
      }
    }
    .animation(
      AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.36), reduceMotion: reduceMotion),
      value: searchActive
    )
    .onEscapeKey(isEnabled: searchActive) {
      withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.34), reduceMotion: reduceMotion)) {
        searchQuery = ""
        searchFocused = false
      }
    }
  }

  private func groupPhraseRow(_ phrase: String, in group: CoreVocabularyGroup) -> some View {
    RigidCardContainer {
      HStack(spacing: 12) {
        Text(phrase)
          .font(.body.weight(.medium))
          .foregroundStyle(AppDesign.ink)
        Spacer()
        Button {
          AppHaptics.selection()
          dialogAPI.confirm(
            title: "删除词条？",
            message: "将从「\(group.name)」中移除「\(phrase)」。",
            confirmTitle: "删除词条"
          ) {
            Task {
              do {
                try await content.removePhraseFromActiveGroup(phrase)
                dialogAPI.showToast("已删除词条", tone: .info)
              } catch {
                dialogAPI.showToast(error.localizedDescription, tone: .error)
              }
            }
          }
        } label: {
          KubaiLineIcon(.trash, size: 15, strokeWidth: 1.9)
            .foregroundStyle(AppDesign.inkTertiary)
            .frame(width: 44, height: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.90))
      }
      .padding(.leading, 16)
      .padding(.trailing, 6)
      .frame(minHeight: 50)
    }
  }

  // MARK: - Vocabulary Row

  private func vocabularyRow(_ entry: CoreVocabularyEntry) -> some View {
    let selected = selectedIDs.contains(entry.id)
    let departing = departingIDs.contains(entry.id)
    let activate: () -> Void = {
      AppHaptics.selection()
      if router.vocabSelectionMode { toggleSelection(entry.id) } else { openEditWordEditor(entry) }
    }

    return HStack(spacing: router.vocabSelectionMode ? 12 : 0) {
      if router.vocabSelectionMode {
        ZStack {
          Circle()
            .strokeBorder(selected ? AppDesign.accent : AppDesign.inkTertiary, lineWidth: 1.8)
            .background(Circle().fill(selected ? AppDesign.accent : .clear))
            .frame(width: 24, height: 24)
          if selected {
            KubaiLineIcon(.check, size: 12, strokeWidth: 2.5)
              .foregroundStyle(.white)
          }
        }
        .transition(reduceMotion ? .opacity : .scale(scale: 0.72).combined(with: .opacity))
      }

      RigidCardContainer {
        HStack(spacing: 12) {
          VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
              Text(entry.phrase)
                .font(.body.weight(.medium))
                .foregroundStyle(entry.enabled ? AppDesign.ink : AppDesign.inkTertiary)
                .strikethrough(!entry.enabled)

              if entry.classifiedSource == .learned {
                Text("自动添加")
                  .font(.caption2.weight(.medium))
                  .foregroundStyle(AppDesign.accent)
                  .padding(.horizontal, 6)
                  .padding(.vertical, 2)
                  .background(Capsule().fill(AppDesign.accentSoft))
              }
            }

            if entry.hits > 0 {
              Text("使用次数 \(entry.hits)")
                .font(.caption2.monospacedDigit())
                .foregroundStyle(AppDesign.inkTertiary)
            }
          }

          Spacer()

          if !router.vocabSelectionMode {
            Text(entry.enabled ? "已启用" : "已停用")
              .font(.caption)
              .foregroundStyle(entry.enabled ? AppDesign.success : AppDesign.inkTertiary)
          }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .frame(minHeight: 60)
      }
      .registerGlobalFrame(id: entry.id, in: cardFrameRegistry)
      .opacity(editingSourceID == entry.id ? 0 : (pressedEntryID == entry.id ? 0.92 : 1))
      .scaleEffect(pressedEntryID == entry.id && !reduceMotion ? 0.985 : 1.0)
      .animation(
        AppDesign.Motion.resolve(.spring(response: 0.22, dampingFraction: 0.82), reduceMotion: reduceMotion),
        value: pressedEntryID == entry.id
      )
      .accessibilityFocused($focusedEntryID, equals: entry.id)
      .onTapGesture(perform: activate)
      .onLongPressGesture(minimumDuration: 0.35, pressing: { isPressing in
        if isPressing {
          pressedEntryID = entry.id
        } else if pressedEntryID == entry.id {
          pressedEntryID = nil
        }
      }) {
        pressedEntryID = nil
        AppHaptics.impact(.medium)
        if !router.vocabSelectionMode {
          enterSelectionMode(initialID: entry.id)
        }
      }
      .accessibilityElement(children: .combine)
      .accessibilityAddTraits(.isButton)
      .accessibilityAddTraits(router.vocabSelectionMode && selected ? .isSelected : [])
      .accessibilityAction { activate() }
      .accessibilityAction(named: "选择词条") {
        if router.vocabSelectionMode { toggleSelection(entry.id) } else { enterSelectionMode(initialID: entry.id) }
      }
    }
    .peelUpDeparture(departing)
  }

  // MARK: - Actions

  private func openAddWordEditor() {
    let existing = activeGroup?.phrases ?? content.visibleVocabulary.map(\.phrase)
    dialogAPI.presentWordEditor(
      title: "添加词条",
      initialPhrase: "",
      existingPhrases: existing
    ) { phrase in
      do {
        if activeGroup != nil {
          try await content.appendPhraseToActiveGroup(phrase)
        } else {
          try await content.saveVocabulary(phrase: phrase, editingID: nil, source: .manual)
        }
        dialogAPI.showToast("已添加词条", tone: .success)
        return true
      } catch {
        dialogAPI.showToast(error.localizedDescription, tone: .error)
        return false
      }
    }
  }

  private func switchVocabularyGroup(to id: String?) {
    guard content.activeVocabularyGroupID != id else { return }
    if router.vocabSelectionMode {
      exitSelectionMode()
    }
    Task {
      do {
        try await content.selectVocabularyGroup(id: id)
      } catch {
        dialogAPI.showToast(error.localizedDescription, tone: .error)
      }
    }
  }

  private func confirmDeleteGroup(_ group: CoreVocabularyGroup) {
    dialogAPI.confirm(
      title: "删除词典？",
      message: "将删除「\(group.name)」，此操作不可撤销。",
      confirmTitle: "删除"
    ) {
      Task {
        do {
          try await content.deleteVocabularyGroup(id: group.id)
          dialogAPI.showToast("已删除", tone: .info)
        } catch {
          dialogAPI.showToast(error.localizedDescription, tone: .error)
        }
      }
    }
  }

  private func openEditWordEditor(_ entry: CoreVocabularyEntry) {
    let existing = content.visibleVocabulary.map(\.phrase)
    let sourceFrame = cardFrameRegistry.frame(for: entry.id)
    editingSourceID = entry.id
    dialogAPI.presentWordEditor(
      title: "编辑词条",
      initialPhrase: entry.phrase,
      existingPhrases: existing,
      editingOriginalPhrase: entry.phrase,
      sourceID: entry.id,
      sourceFrame: sourceFrame,
      isEnabled: entry.enabled,
      onToggleEnabled: {
        Task {
          do {
            try await content.setVocabularyEnabled(id: entry.id, enabled: !entry.enabled)
          } catch {
            dialogAPI.showToast(error.localizedDescription, tone: .error)
          }
        }
      },
      onDelete: {
        dialogAPI.confirm(
          title: "删除词条？",
          message: "只删除所选词条，此操作不能撤销。",
          confirmTitle: "删除词条"
        ) {
          peelAndDelete(ids: [entry.id])
        }
      }
    ) { updatedPhrase in
      do {
        try await content.saveVocabulary(phrase: updatedPhrase, editingID: entry.id, source: entry.classifiedSource)
        dialogAPI.showToast("已保存", tone: .success)
        return true
      } catch {
        dialogAPI.showToast(error.localizedDescription, tone: .error)
        return false
      }
    }
  }

  private func enterSelectionMode(initialID: String? = nil) {
    selectedIDs = initialID.map { [$0] } ?? []
    router.vocabSelectedCount = selectedIDs.count
    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.inScreenReorder, reduceMotion: reduceMotion)) {
      router.vocabSelectionMode = true
    }
  }

  private func exitSelectionMode() {
    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.inScreenReorder, reduceMotion: reduceMotion)) {
      router.vocabSelectionMode = false
      selectedIDs.removeAll()
      router.vocabSelectedCount = 0
    }
  }

  private func toggleSelection(_ id: String) {
    if selectedIDs.contains(id) {
      selectedIDs.remove(id)
    } else {
      selectedIDs.insert(id)
    }
  }

  private func handleGalleryDragSelection(at location: CGPoint) {
    for (id, frame) in itemFrames where frame.contains(location) {
      if dragSelectingMode == nil {
        dragSelectingMode = !selectedIDs.contains(id)
      }
      guard !dragVisitedIDs.contains(id), let shouldSelect = dragSelectingMode else { continue }
      dragVisitedIDs.insert(id)
      AppHaptics.selection()
      if shouldSelect {
        selectedIDs.insert(id)
      } else {
        selectedIDs.remove(id)
      }
    }
  }

  private func peelAndDelete(ids: [String], exitSelection: Bool = false) {
    guard !ids.isEmpty else { return }
    AppHaptics.impact(.medium)
    // Register deferred deletion immediately so backgrounding during the 180ms peel
    // animation still flushes the deletion safely instead of silently dropping it.
    let pendingID = content.scheduleDeleteVocabulary(ids: ids, delay: nil, hideImmediately: false)
    dialogAPI.scheduleUndoableDeletion(
      message: ids.count == 1 ? "已删除词条" : "已删除 \(ids.count) 个词条",
      onUndo: {
        withAnimation(AppDesign.Motion.resolve(.spring(response: 0.34, dampingFraction: 0.88), reduceMotion: reduceMotion)) {
          departingIDs.subtract(ids)
          content.undoPendingDeletion(id: pendingID)
        }
      },
      onCommit: {
        Task { await content.commitPendingDeletion(id: pendingID) }
      }
    )
    withAnimation(AppDesign.Motion.resolve(.easeOut(duration: AppDesign.Motion.peelDuration), reduceMotion: reduceMotion)) {
      departingIDs.formUnion(ids)
    }

    Task { @MainActor in
      try? await Task.sleep(for: .milliseconds(185))
      withAnimation(AppDesign.Motion.resolve(.spring(response: 0.34, dampingFraction: 0.88), reduceMotion: reduceMotion)) {
        if exitSelection {
          router.vocabSelectionMode = false
          selectedIDs.removeAll()
          router.vocabSelectedCount = 0
        }
        if content.pendingDeletions.contains(where: { $0.id == pendingID }) {
          content.hideScheduledVocabulary(ids: ids)
        }
      }
      try? await Task.sleep(for: .milliseconds(300))
      var transaction = Transaction()
      transaction.disablesAnimations = true
      withTransaction(transaction) {
        departingIDs.subtract(ids)
      }
    }
  }

  private func confirmBatchDelete() {
    let ids = Array(selectedIDs)
    guard !ids.isEmpty else { return }
    dialogAPI.confirm(
      title: "删除词条？",
      message: "将删除选中的 \(ids.count) 个词条。",
      confirmTitle: "删除词条"
    ) {
      peelAndDelete(ids: ids, exitSelection: true)
    }
  }

  private func confirmClearVocabulary() {
    dialogAPI.confirm(
      title: "清空词库",
      message: "将清空全部已保存词条，此操作不可撤销。",
      confirmTitle: "删除"
    ) {
      Task {
        do {
          try await content.clearAllVocabulary()
          dialogAPI.showToast("已清空", tone: .success)
        } catch {
          dialogAPI.showToast(error.localizedDescription, tone: .error)
        }
      }
    }
  }
}

// MARK: - Create / Edit Vocabulary Group Sheet

private struct VocabularyGroupEditorSheet: View {
  let editingGroup: CoreVocabularyGroup?
  let builtinPresets: [CoreVocabularyGroup]
  let onSave: @MainActor (String?, String, [String]) async throws -> Void

  @State private var name: String
  @State private var phrasesText: String
  @State private var saving = false
  @State private var errorMessage: String?
  @Environment(\.dismiss) private var dismiss

  init(
    editingGroup: CoreVocabularyGroup?,
    builtinPresets: [CoreVocabularyGroup],
    onSave: @escaping @MainActor (String?, String, [String]) async throws -> Void
  ) {
    self.editingGroup = editingGroup
    self.builtinPresets = builtinPresets
    self.onSave = onSave
    _name = State(initialValue: editingGroup?.name ?? "")
    _phrasesText = State(initialValue: (editingGroup?.phrases ?? []).joined(separator: "\n"))
  }

  private var parsedPhrases: [String] {
    var seen = Set<String>()
    var result: [String] = []
    for rawLine in phrasesText.components(separatedBy: .newlines) {
      let clean = rawLine.trimmingCharacters(in: .whitespacesAndNewlines)
      guard !clean.isEmpty else { continue }
      if seen.insert(clean.lowercased()).inserted {
        result.append(clean)
      }
    }
    return result
  }

  var body: some View {
    NavigationStack {
      ZStack {
        PersistentAppBackground()
        ScrollView {
          VStack(alignment: .leading, spacing: AppDesign.Space.section) {
            VStack(alignment: .leading, spacing: 0) {
              FlatSectionHeader(title: "词典名称")
              FlatGroupContainer {
                TextField("例如：编程、工作", text: $name)
                  .font(.body)
                  .foregroundStyle(AppDesign.ink)
                  .padding(.horizontal, 16)
                  .frame(minHeight: 50)
              }
            }

            if !builtinPresets.isEmpty {
              VStack(alignment: .leading, spacing: 0) {
                FlatSectionHeader(title: "预设词库")
                ScrollView(.horizontal, showsIndicators: false) {
                  HStack(spacing: 8) {
                    ForEach(builtinPresets) { preset in
                      Button {
                        AppHaptics.selection()
                        if name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                          name = preset.name
                        }
                        let merged = parsedPhrases + preset.phrases
                        var seen = Set<String>()
                        let unique = merged.filter { seen.insert($0.lowercased()).inserted }
                        phrasesText = unique.joined(separator: "\n")
                      } label: {
                        Text(preset.name)
                          .font(.subheadline.weight(.medium))
                          .foregroundStyle(AppDesign.ink)
                          .padding(.horizontal, 12)
                          .frame(height: 36)
                          .contentShape(Capsule())
                          .liquidGlassCapsule(interactive: true)
                      }
                      .buttonStyle(LiquidGlassPressButtonStyle())
                    }
                  }
                  .padding(.vertical, 2)
                }
              }
            }

            VStack(alignment: .leading, spacing: 0) {
              FlatSectionHeader(title: "词条列表")
              FlatGroupContainer {
                TextEditor(text: $phrasesText)
                  .font(.body)
                  .foregroundStyle(AppDesign.ink)
                  .scrollContentBackground(.hidden)
                  .frame(minHeight: 180)
                  .padding(12)
              }
            }

            FieldMessageSlot(error: errorMessage)
              .padding(.horizontal, 6)
          }
          .padding(AppDesign.Space.page)
        }
      }
      .navigationTitle(editingGroup == nil ? "新建词典" : "编辑词典")
      .navigationBarTitleDisplayMode(.inline)
      .toolbarBackground(.hidden, for: .navigationBar)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("保存") {
            let trimmedName = name.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmedName.isEmpty else {
              errorMessage = "请输入词典名称"
              return
            }
            saving = true
            errorMessage = nil
            Task {
              do {
                try await onSave(editingGroup?.id, trimmedName, parsedPhrases)
                dismiss()
              } catch {
                errorMessage = error.localizedDescription
                saving = false
              }
            }
          }
          .disabled(saving || name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
      }
    }
    .liquidGlassSheetPresentation()
  }
}
