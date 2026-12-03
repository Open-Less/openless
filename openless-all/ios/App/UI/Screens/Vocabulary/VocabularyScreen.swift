import SwiftUI

// MARK: - L2 Vocabulary Screen

struct VocabularyScreen: View {
  @ObservedObject var controller: AppController
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI

  @State private var selectedSource: VocabularySource = .all
  @State private var searchQuery = ""
  @State private var searchTask: Task<Void, Never>?

  @State private var selectedIDs: Set<String> = []
  @State private var rowFrames: [String: CGRect] = [:]
  @State private var dragTargetSelect: Bool?
  @State private var dragVisitedIDs: Set<String> = []

  @State private var departingIDs: Set<String> = []
  @State private var softDeletedIDs: Set<String> = []

  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var library: ProductLibrary { controller.library }

  private var visibleEntries: [CoreVocabularyEntry] {
    library.vocabulary.filter { !softDeletedIDs.contains($0.id) }
  }

  private var allSelected: Bool {
    !visibleEntries.isEmpty && visibleEntries.allSatisfy { selectedIDs.contains($0.id) }
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 14) {
        headerBar

        SlidingSegmentPicker(
          options: VocabularySource.filters,
          selection: $selectedSource,
          title: filterTitle
        )

        inlineSearchBar

        if let err = library.vocabularyError, !err.isEmpty {
          RigidCardContainer(
            fillColor: Color.orange.opacity(0.12),
            strokeColor: Color.orange.opacity(0.3)
          ) {
            Text(err)
              .font(.footnote)
              .foregroundStyle(Color.orange)
              .padding(AppDesign.Space.card)
          }
        }

        if visibleEntries.isEmpty && !library.vocabularyLoading {
          emptyState
        } else {
          LazyVStack(spacing: 10) {
            ForEach(visibleEntries) { entry in
              vocabRow(for: entry)
            }

            if library.vocabulary.count < library.vocabularyTotal {
              Button {
                Task {
                  await library.loadVocabulary(query: searchQuery, source: selectedSource, more: true)
                }
              } label: {
                HStack(spacing: 8) {
                  if library.vocabularyLoading {
                    ProgressView()
                      .scaleEffect(0.85)
                  }
                  Text(library.vocabularyLoading ? "正在加载…" : "加载更多")
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(AppDesign.accent)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 12)
              }
              .buttonStyle(.plain)
            }
          }
          .coordinateSpace(name: "vocabListSpace")
          .onPreferenceChange(VocabRowBoundsKey.self) { frames in
            rowFrames = frames
          }
          .simultaneousGesture(
            router.vocabSelectionMode
              ? DragGesture(minimumDistance: 14, coordinateSpace: .named("vocabListSpace"))
                .onChanged { value in
                  handleDragSelect(at: value.location)
                }
                .onEnded { _ in
                  dragTargetSelect = nil
                  dragVisitedIDs.removeAll()
                }
              : nil
          )
        }
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.top, 12)
      .padding(.bottom, 32)
    }
    .softScrollEdges()
    .refreshable {
      await reload(more: false)
    }
    .task {
      if library.vocabulary.isEmpty {
        await reload(more: false)
      }
    }
    .onChange(of: selectedSource) { _ in
      Task { await reload(more: false) }
    }
    .onChange(of: searchQuery) { _ in
      debounceSearch()
    }
    .onChange(of: router.pendingAddWordTrigger) { _ in
      if router.selectedTab == .vocab {
        presentAddWord()
      }
    }
    .onChange(of: selectedIDs) { newSet in
      router.vocabSelectedCount = newSet.count
    }
    .onAppear {
      wireSelectionCallbacks()
    }
    .onDisappear {
      searchTask?.cancel()
      if router.vocabSelectionMode {
        exitSelectionMode()
      }
    }
    .animation(
      AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion),
      value: visibleEntries.map(\.id)
    )
    .animation(
      AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion),
      value: router.vocabSelectionMode
    )
  }

  // MARK: - Header & Filter Controls

  private var headerBar: some View {
    HStack(alignment: .center, spacing: 10) {
      if router.vocabSelectionMode {
        Button("取消") {
          exitSelectionMode()
        }
        .font(.body)
        .foregroundStyle(AppDesign.accent)

        Spacer()

        Text("已选 \(selectedIDs.count) 项")
          .font(.headline)
          .foregroundStyle(AppDesign.ink)

        Spacer()

        Button(allSelected ? "取消全选" : "全选") {
          if allSelected {
            selectedIDs.removeAll()
          } else {
            selectedIDs = Set(visibleEntries.map(\.id))
          }
        }
        .font(.body)
        .foregroundStyle(AppDesign.accent)
      } else {
        Text("词典")
          .font(.system(size: 30, weight: .bold))
          .foregroundStyle(AppDesign.ink)

        if library.vocabularyTotal > 0 {
          Text("\(library.vocabularyTotal)")
            .font(.subheadline.weight(.medium))
            .foregroundStyle(AppDesign.inkSecondary)
            .padding(.horizontal, 9)
            .padding(.vertical, 3)
            .background(Capsule().fill(AppDesign.surfaceSecondary))
        }

        Spacer()

        HStack(spacing: 10) {
          LiquidGlassCircleButton(
            icon: .plus,
            accessibilityLabel: "添加词条",
            size: 38,
            action: presentAddWord
          )

          Menu {
            Button {
              enterSelectionMode()
            } label: {
              Label("选择词条", systemImage: "checkmark.circle")
            }
            .disabled(visibleEntries.isEmpty)

            Button {
              syncToKeyboard()
            } label: {
              Label("同步至键盘", systemImage: "keyboard")
            }

            Divider()

            Button(role: .destructive) {
              confirmClearAll()
            } label: {
              Label("清空词库", systemImage: "trash")
            }
            .disabled(library.vocabulary.isEmpty)
          } label: {
            KubaiLineIcon(.more, size: 18, strokeWidth: 2.0)
              .foregroundStyle(AppDesign.ink)
              .frame(width: 38, height: 38)
              .contentShape(Circle())
          }
          .liquidGlassCircle(interactive: true)
          .accessibilityLabel("更多词典操作")
        }
      }
    }
    .frame(minHeight: 42)
  }

  private var inlineSearchBar: some View {
    HStack(spacing: 8) {
      KubaiLineIcon(.search, size: 16)
        .foregroundStyle(AppDesign.inkSecondary)
      TextField("搜索词条", text: $searchQuery)
        .textFieldStyle(.plain)
        .font(.subheadline)
        .foregroundStyle(AppDesign.ink)
      if !searchQuery.isEmpty {
        Button {
          searchQuery = ""
        } label: {
          KubaiLineIcon(.xmark, size: 11, strokeWidth: 2.3)
            .foregroundStyle(AppDesign.inkSecondary)
            .frame(width: 22, height: 22)
            .background(Circle().fill(AppDesign.surfaceSecondary))
        }
        .buttonStyle(.plain)
      }
    }
    .padding(.horizontal, 14)
    .frame(height: 40)
    .background(Capsule().fill(AppDesign.surface))
    .overlay(Capsule().strokeBorder(AppDesign.cardBorder, lineWidth: 0.5))
  }

  // MARK: - Word Rows

  @ViewBuilder
  private func vocabRow(for entry: CoreVocabularyEntry) -> some View {
    let isSelected = selectedIDs.contains(entry.id)
    let isDeparting = departingIDs.contains(entry.id)
    let source = entry.classifiedSource

    RigidCardContainer(
      cornerRadius: AppDesign.Radius.panel,
      strokeColor: isSelected ? AppDesign.accent : AppDesign.cardBorder,
      strokeWidth: isSelected ? 1.5 : 0.5
    ) {
      Button {
        if router.vocabSelectionMode {
          toggleSelection(entry.id)
        } else {
          presentEditWord(entry)
        }
      } label: {
        HStack(spacing: 12) {
          if router.vocabSelectionMode {
            selectionCircle(selected: isSelected)
          }

          VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 8) {
              Text(entry.phrase)
                .font(.body.weight(.medium))
                .foregroundStyle(entry.enabled ? AppDesign.ink : AppDesign.inkTertiary)
                .lineLimit(2)
                .multilineTextAlignment(.leading)

              if !entry.enabled {
                Text("已停用")
                  .font(.caption2.weight(.medium))
                  .foregroundStyle(AppDesign.inkTertiary)
                  .padding(.horizontal, 6)
                  .padding(.vertical, 2)
                  .background(Capsule().fill(AppDesign.surfaceSecondary))
              }
            }

            HStack(spacing: 8) {
              Circle()
                .fill(source == .learned ? AppDesign.accent : AppDesign.manualGreen)
                .frame(width: 6, height: 6)

              Text(source == .learned ? "自动记忆" : "手动添加")
                .font(.caption)
                .foregroundStyle(AppDesign.inkSecondary)

              if entry.hits > 0 {
                Text("命中 \(entry.hits) 次")
                  .font(.caption)
                  .foregroundStyle(AppDesign.inkTertiary)
              }
            }
          }

          Spacer(minLength: 8)

          if !router.vocabSelectionMode {
            KubaiLineIcon(.chevR, size: 14)
              .foregroundStyle(AppDesign.inkTertiary)
          }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 13)
        .frame(maxWidth: .infinity, alignment: .leading)
      }
      .buttonStyle(.plain)
    }
    .background(
      GeometryReader { geo in
        Color.clear.preference(
          key: VocabRowBoundsKey.self,
          value: [entry.id: geo.frame(in: .named("vocabListSpace"))]
        )
      }
    )
    .peelUpDeparture(isDeparting)
    .contextMenu {
      if !router.vocabSelectionMode {
        Button {
          presentEditWord(entry)
        } label: {
          Label("编辑", systemImage: "pencil")
        }

        Button {
          Task {
            let ok = await library.mutate([
              "action": "setVocabularyEnabled",
              "id": entry.id,
              "enabled": !entry.enabled,
            ])
            if !ok { dialogAPI.showToast("更新失败", tone: .error) }
          }
        } label: {
          Label(entry.enabled ? "停用词条" : "启用词条", systemImage: entry.enabled ? "pause.circle" : "play.circle")
        }

        Button {
          enterSelectionMode(initialID: entry.id)
        } label: {
          Label("批量选择", systemImage: "checkmark.circle")
        }

        Divider()

        Button(role: .destructive) {
          peelAndDeleteEntries([entry.id])
        } label: {
          Label("删除", systemImage: "trash")
        }
      }
    }
  }

  private func selectionCircle(selected: Bool) -> some View {
    ZStack {
      Circle()
        .fill(selected ? AppDesign.accent : Color.clear)
        .frame(width: 22, height: 22)
      Circle()
        .strokeBorder(selected ? AppDesign.accent : AppDesign.inkTertiary, lineWidth: 1.5)
        .frame(width: 22, height: 22)
      if selected {
        KubaiLineIcon(.check, size: 12, strokeWidth: 2.3)
          .foregroundStyle(.white)
      }
    }
  }

  private var emptyState: some View {
    FlatEmptyStateView(
      icon: .book,
      title: searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "暂无词条" : "未找到匹配词条",
      subtitle: searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        ? "添加人名、专有名词或常用术语，提升识别准确度。"
        : "尝试换一个关键词或切换筛选来源。",
      actionTitle: searchQuery.isEmpty ? "添加新词" : nil,
      action: searchQuery.isEmpty ? { presentAddWord() } : nil
    )
    .padding(.top, 24)
  }

  // MARK: - Actions

  private func filterTitle(_ source: VocabularySource) -> String {
    switch source {
    case .all: "全部"
    case .learned: "自动记忆"
    case .manual: "手动添加"
    case .unknown: "其他"
    }
  }

  private func wireSelectionCallbacks() {
    router.onVocabBatchDelete = {
      confirmDeleteSelected()
    }
    router.onVocabBatchSync = {
      syncToKeyboard()
      exitSelectionMode()
    }
  }

  private func enterSelectionMode(initialID: String? = nil) {
    wireSelectionCallbacks()
    selectedIDs = initialID.map { [$0] } ?? []
    router.vocabSelectedCount = selectedIDs.count
    router.vocabSelectionMode = true
  }

  private func exitSelectionMode() {
    router.vocabSelectionMode = false
    selectedIDs.removeAll()
    router.vocabSelectedCount = 0
  }

  private func toggleSelection(_ id: String) {
    AppHaptics.selection()
    if selectedIDs.contains(id) {
      selectedIDs.remove(id)
    } else {
      selectedIDs.insert(id)
    }
  }

  private func handleDragSelect(at location: CGPoint) {
    guard let hit = rowFrames.first(where: { $0.value.contains(location) }) else { return }
    let id = hit.key
    if dragTargetSelect == nil {
      dragTargetSelect = !selectedIDs.contains(id)
    }
    guard let target = dragTargetSelect, !dragVisitedIDs.contains(id) else { return }
    dragVisitedIDs.insert(id)
    AppHaptics.selection()
    if target {
      selectedIDs.insert(id)
    } else {
      selectedIDs.remove(id)
    }
  }

  private func reload(more: Bool) async {
    await library.loadVocabulary(query: searchQuery, source: selectedSource, more: more)
  }

  private func debounceSearch() {
    searchTask?.cancel()
    searchTask = Task {
      try? await Task.sleep(nanoseconds: 250_000_000)
      guard !Task.isCancelled else { return }
      await reload(more: false)
    }
  }

  private func presentAddWord() {
    let phrases = library.vocabulary.map(\.phrase)
    dialogAPI.presentWordEditor(
      title: "添加词条",
      initialPhrase: "",
      existingPhrases: phrases
    ) { phrase in
      if let validation = VocabularyInput.validationMessage(phrase) {
        dialogAPI.showToast(validation, tone: .warning)
        return false
      }
      let ok = await library.saveVocabulary(phrase: phrase, entryID: nil) != nil
      dialogAPI.showToast(ok ? "已添加词条" : (library.vocabularyError ?? "添加失败"), tone: ok ? .success : .error)
      return ok
    }
  }

  private func presentEditWord(_ entry: CoreVocabularyEntry) {
    let phrases = library.vocabulary.map(\.phrase)
    dialogAPI.presentWordEditor(
      title: "编辑词条",
      initialPhrase: entry.phrase,
      existingPhrases: phrases,
      editingOriginalPhrase: entry.phrase,
      isEnabled: entry.enabled,
      onToggleEnabled: {
        Task {
          _ = await library.mutate([
            "action": "setVocabularyEnabled",
            "id": entry.id,
            "enabled": !entry.enabled,
          ])
        }
      },
      onDelete: {
        dialogAPI.confirm(
          title: "删除「\(entry.phrase)」？",
          message: nil,
          confirmTitle: "删除",
          destructive: true
        ) {
          peelAndDeleteEntries([entry.id])
        }
      }
    ) { phrase in
      if let validation = VocabularyInput.validationMessage(phrase) {
        dialogAPI.showToast(validation, tone: .warning)
        return false
      }
      let ok = await library.saveVocabulary(phrase: phrase, entryID: entry.id) != nil
      dialogAPI.showToast(ok ? "已更新词条" : (library.vocabularyError ?? "更新失败"), tone: ok ? .success : .error)
      return ok
    }
  }

  private func syncToKeyboard() {
    controller.refreshVocabularyBridge()
    dialogAPI.showToast("已触发词库同步", tone: .success)
  }

  private func peelAndDeleteEntries(_ ids: [String]) {
    let targetSet = Set(ids)
    guard !targetSet.isEmpty else { return }

    dialogAPI.flushPendingDeletionImmediately()

    withAnimation(.easeOut(duration: AppDesign.Motion.peelDuration)) {
      departingIDs.formUnion(targetSet)
    }

    let waitNs: UInt64 = reduceMotion ? 100_000_000 : 220_000_000
    Task {
      try? await Task.sleep(nanoseconds: waitNs)
      withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
        softDeletedIDs.formUnion(targetSet)
        departingIDs.subtract(targetSet)
      }

      let msg = targetSet.count == 1 ? "已删除词条" : "已删除 \(targetSet.count) 个词条"
      dialogAPI.scheduleUndoableDeletion(
        message: msg,
        onUndo: {
          withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
            softDeletedIDs.subtract(targetSet)
          }
        },
        onCommit: {
          Task {
            let ok = await library.deleteVocabularyEntries(Array(targetSet))
            if !ok {
              softDeletedIDs.subtract(targetSet)
              dialogAPI.showToast("删除失败", tone: .error)
            }
          }
        }
      )
    }
  }

  private func confirmDeleteSelected() {
    let ids = Array(selectedIDs)
    guard !ids.isEmpty else { return }
    dialogAPI.confirm(
      title: "删除选中的 \(ids.count) 个词条？",
      message: "删除后可在撤销提示消失前恢复。",
      confirmTitle: "删除",
      destructive: true
    ) {
      exitSelectionMode()
      peelAndDeleteEntries(ids)
    }
  }

  private func confirmClearAll() {
    let allIDs = library.vocabulary.map(\.id)
    guard !allIDs.isEmpty else { return }
    dialogAPI.confirm(
      title: "清空全部词库词条？",
      message: "将删除当前词库中的全部词条。",
      confirmTitle: "清空词库",
      destructive: true
    ) {
      Task {
        let ok = await library.deleteVocabularyEntries(allIDs)
        dialogAPI.showToast(ok ? "已清空词库" : "清空失败", tone: ok ? .success : .error)
      }
    }
  }
}

private struct VocabRowBoundsKey: PreferenceKey {
  nonisolated(unsafe) static var defaultValue: [String: CGRect] = [:]
  static func reduce(value: inout [String: CGRect], nextValue: () -> [String: CGRect]) {
    value.merge(nextValue(), uniquingKeysWith: { _, new in new })
  }
}
