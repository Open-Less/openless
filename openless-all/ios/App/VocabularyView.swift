import SwiftUI

struct VocabularyView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI
  @ObservedObject var library: ProductLibrary

  @State private var filter: VocabularySource = .all
  @State private var selectedIDs: Set<String> = []
  @State private var hiddenIDs: Set<String> = []
  @State private var rowFrames: [String: CGRect] = [:]
  @State private var selectionBeforeDrag: Set<String> = []
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var visibleEntries: [CoreVocabularyEntry] {
    library.vocabulary.filter { !hiddenIDs.contains($0.id) }
  }

  private var allVisibleSelected: Bool {
    !visibleEntries.isEmpty && visibleEntries.allSatisfy { selectedIDs.contains($0.id) }
  }

  private var allPhrases: [String] {
    visibleEntries.map(\.phrase)
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.item) {
        SlidingSegmentPicker(options: VocabularySource.filters, selection: $filter) { source in
          switch source {
          case .all: "全部"
          case .learned: "自动记忆"
          case .manual: "手动添加"
          case .unknown: "未知"
          }
        }

        if let error = controller.library.vocabularyError {
          Text(error)
            .font(.footnote)
            .foregroundStyle(AppDesign.danger)
            .flatCard(padding: 12)
        }

        if controller.library.vocabularyLoading && visibleEntries.isEmpty {
          ProgressView()
            .frame(maxWidth: .infinity)
            .padding(.vertical, 48)
        } else if library.vocabularyLoaded && visibleEntries.isEmpty {
          FlatEmptyStateView(
            icon: "book.closed",
            title: filter == .all ? "还没有词条" : filter == .learned ? "暂无自动记忆词条" : "暂无手动添加词条",
            subtitle: filter == .all ? "添加人名、术语或缩写，语音识别会自动优先命中。" : nil,
            actionTitle: filter == .all ? "添加新词" : nil,
            action: filter == .all ? { openAddWord() } : nil
          )
        } else if !visibleEntries.isEmpty {
          FlatGroupContainer {
            ForEach(Array(visibleEntries.enumerated()), id: \.element.id) { index, entry in
              if index > 0 { FlatRowDivider(leadingInset: router.vocabSelectionMode ? 48 : 34) }
              wordRow(entry)
            }
          }
          .coordinateSpace(name: "vocabulary-selection")
          .onPreferenceChange(VocabularyRowFrames.self) { rowFrames = $0 }
          .simultaneousGesture(rangeSelection, including: router.vocabSelectionMode ? .all : .none)

          if controller.library.vocabulary.count < controller.library.vocabularyTotal {
            Button {
              Task {
                await controller.library.loadVocabulary(query: "", source: filter, more: true)
              }
            } label: {
              HStack {
                Spacer()
                if controller.library.vocabularyLoading {
                  ProgressView().controlSize(.small)
                } else {
                  Text("加载更多（\(controller.library.vocabulary.count)/\(controller.library.vocabularyTotal)）")
                    .font(.footnote.weight(.medium))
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
      .padding(.bottom, AppDesign.Space.dockClearance)
    }
    .softScrollEdges([.top, .bottom])
    .refreshable {
      await controller.library.loadVocabulary(query: "", source: filter, more: false)
    }
    .navigationTitle(router.vocabSelectionMode ? Text("选择词条") : Text("词典"))
    .navigationBarTitleDisplayMode(.large)
    .toolbar { vocabularyToolbar }
    .task(id: controller.coreReady) {
      guard controller.coreReady else { return }
      if !library.vocabularyLoaded || !library.vocabularyMatches(query: "", source: filter) {
        await library.loadVocabulary(query: "", source: filter)
      }
    }
    .onAppear {
      router.onVocabBatchDelete = { confirmBatchDelete() }
      router.onVocabBatchSync = { syncSelected() }
    }
    .onDisappear {
      if router.vocabSelectionMode {
        exitSelectionMode()
      }
      router.onVocabBatchDelete = nil
      router.onVocabBatchSync = nil
    }
    .onChange(of: filter) { next in
      selectedIDs.removeAll()
      router.vocabSelectedCount = 0
      Task { await controller.library.loadVocabulary(query: "", source: next, more: false) }
    }
    .onChange(of: router.pendingAddWordTrigger) { _ in
      if router.selectedTab == .vocab {
        openAddWord()
      }
    }
  }

  @ToolbarContentBuilder
  private var vocabularyToolbar: some ToolbarContent {
    ToolbarItem(placement: .topBarTrailing) {
      if router.vocabSelectionMode {
        Button {
          updateSelection(allVisibleSelected ? [] : Set(visibleEntries.map(\.id)))
        } label: {
          ToolbarSymbol(name: "checkmark", label: allVisibleSelected ? "取消全选" : "全选",
                        color: allVisibleSelected ? AppDesign.accent : AppDesign.ink)
        }
      } else {
        Button(action: openAddWord) {
          ToolbarSymbol(name: "plus", label: "添加新词", color: AppDesign.accent)
        }
        .accessibilityIdentifier("addVocabulary")
      }
    }
    if #available(iOS 26.0, *) { ToolbarSpacer(.fixed, placement: .topBarTrailing) }
    ToolbarItem(placement: .topBarTrailing) {
      if router.vocabSelectionMode {
        Button(action: exitSelectionMode) {
          ToolbarSymbol(name: "xmark", label: "退出选择")
        }
      } else {
        Button {
          AppHaptics.selection()
          dialogAPI.presentOriginMenu(anchorID: "vocab.more", width: 204, items: [
            .init(title: "选择词条", glyph: .checklist) {
              withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
                router.vocabSelectionMode = true
                updateSelection([])
              }
            },
            .init(title: "同步至键盘", glyph: .check) {
              Task {
                let success = await controller.syncVocabularyToKeyboard()
                dialogAPI.showToast(success ? "已同步词典至键盘" : "词典共享暂不可用，请刷新后重试。",
                                    tone: success ? .success : .error)
              }
            },
            .init(title: "清空词库", glyph: .trash, role: .destructive, isDividerBefore: true) {
              confirmClear()
            },
          ])
        } label: {
          ToolbarSymbol(name: "ellipsis", label: "词典菜单")
        }
        .originMenuAnchor("vocab.more", dialogAPI: dialogAPI)
      }
    }
  }

  private func wordRow(_ entry: CoreVocabularyEntry) -> some View {
    let isSelected = selectedIDs.contains(entry.id)
    return Button {
      AppHaptics.selection()
      if router.vocabSelectionMode {
        if isSelected { selectedIDs.remove(entry.id) } else { selectedIDs.insert(entry.id) }
        router.vocabSelectedCount = selectedIDs.count
      } else {
        showActions(entry)
      }
    } label: {
      HStack(spacing: 12) {
        if router.vocabSelectionMode {
          Image(systemName: isSelected ? "checkmark.circle.fill" : "circle")
            .font(.system(size: 20))
            .foregroundStyle(isSelected ? AppDesign.accent : AppDesign.inkTertiary)
            .transition(.move(edge: .leading).combined(with: .opacity))
        }

        Text(entry.phrase)
          .font(.callout)
          .foregroundStyle(entry.enabled ? AppDesign.ink : AppDesign.inkTertiary)
          .fixedSize(horizontal: false, vertical: true)

        Spacer()

        if !entry.enabled {
          Text("已停用")
            .font(.caption2.weight(.medium))
            .foregroundStyle(AppDesign.inkTertiary)
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background(Capsule().fill(AppDesign.surfaceSecondary))
        }
      }
      .padding(.horizontal, 16)
      .frame(minHeight: 48)
      .background(isSelected ? AppDesign.accentSoft : .clear)
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .accessibilityLabel(Text(verbatim: entry.phrase))
    .accessibilityAddTraits(isSelected ? .isSelected : [])
    .background {
      if router.vocabSelectionMode {
        GeometryReader { proxy in
          Color.clear.preference(key: VocabularyRowFrames.self,
                                 value: [entry.id: proxy.frame(in: .named("vocabulary-selection"))])
        }
      }
    }
    .contextMenu {
      if !router.vocabSelectionMode {
        Button {
          openEditWord(entry)
        } label: {
          Label("编辑词条", systemImage: "pencil")
        }
        Button {
          toggleEnabled(entry)
        } label: {
          Label(entry.enabled ? "停用词条" : "启用词条", systemImage: entry.enabled ? "pause.circle" : "play.circle")
        }
        Button(role: .destructive) {
          deleteSingleWithUndo(entry)
        } label: {
          Label("删除词条", systemImage: "trash")
        }
      }
    }
  }

  private func showActions(_ entry: CoreVocabularyEntry) {
    dialogAPI.presentOptions(entry.phrase, [
      .init(title: "编辑词条") { openEditWord(entry) },
      .init(title: entry.enabled ? "停用词条" : "启用词条") { toggleEnabled(entry) },
      .init(title: "删除词条", role: .destructive) { deleteSingleWithUndo(entry) },
    ])
  }

  private func updateSelection(_ ids: Set<String>) {
    selectedIDs = ids
    router.vocabSelectedCount = ids.count
  }

  private var rangeSelection: some Gesture {
    LongPressGesture(minimumDuration: 0.22)
      .sequenced(before: DragGesture(minimumDistance: 0, coordinateSpace: .named("vocabulary-selection")))
      .onChanged { value in
        switch value {
        case .first(true):
          selectionBeforeDrag = selectedIDs
        case .second(true, let drag?):
          let ids = visibleEntries.map(\.id)
          guard let start = rowFrames.first(where: { $0.value.contains(drag.startLocation) })?.key,
                let first = ids.firstIndex(of: start),
                let end = rowFrames.first(where: { $0.value.minY <= drag.location.y && $0.value.maxY >= drag.location.y })?.key,
                let last = ids.firstIndex(of: end) else { return }
          let range = Set(ids[min(first, last)...max(first, last)])
          updateSelection(selectionBeforeDrag.contains(start)
                          ? selectionBeforeDrag.subtracting(range)
                          : selectionBeforeDrag.union(range))
        default:
          break
        }
      }
  }

  private func syncSelected() {
    let ids = selectedIDs
    let entries = visibleEntries.filter { ids.contains($0.id) && $0.enabled }
    Task {
      var confirmed = 0
      for entry in entries {
        if await controller.confirmVocabularyEntry(id: entry.id, phrase: entry.phrase) { confirmed += 1 }
      }
      if confirmed == ids.count, confirmed > 0 {
        if selectedIDs == ids { exitSelectionMode() }
        dialogAPI.showToast("已同步词典至键盘", tone: .success)
      } else {
        dialogAPI.showToast("部分词条无法同步至键盘", tone: .warning)
      }
    }
  }

  private func confirmClear() {
    dialogAPI.confirm(title: "清空词库", message: "将删除全部词条，此操作不可撤销。", confirmTitle: "清空词库") {
      Task {
        let success = await library.clearVocabulary()
        await library.loadVocabulary(source: filter)
        controller.refreshVocabularyBridge()
        dialogAPI.showToast(success ? "已清空词库" : "词典暂时无法更新，请重试。", tone: success ? .success : .error)
      }
    }
  }

  private func openAddWord() {
    dialogAPI.presentWordEditor(
      title: "添加新词",
      initialPhrase: "",
      existingPhrases: allPhrases
    ) { phrase in
      if let error = await library.saveVocabulary(phrase: phrase, entryID: nil) { return error }
      await library.loadVocabulary(source: filter)
      controller.refreshVocabularyBridge()
      dialogAPI.showToast("已添加「\(phrase)」", tone: .success)
      return nil
    }
  }

  private func openEditWord(_ entry: CoreVocabularyEntry) {
    dialogAPI.presentWordEditor(
      title: "编辑词条",
      initialPhrase: entry.phrase,
      existingPhrases: allPhrases,
      editingOriginalPhrase: entry.phrase
    ) { phrase in
      if let error = await library.saveVocabulary(phrase: phrase, entryID: entry.id) { return error }
      await library.loadVocabulary(source: filter)
      controller.refreshVocabularyBridge()
      dialogAPI.showToast("已更新词条", tone: .success)
      return nil
    }
  }

  private func toggleEnabled(_ entry: CoreVocabularyEntry) {
    Task {
      let ok = await controller.library.mutate([
        "action": "setVocabularyEnabled",
        "id": entry.id,
        "enabled": !entry.enabled,
      ])
      if ok {
        await controller.library.loadVocabulary(query: "", source: filter, more: false)
        controller.refreshVocabularyBridge()
        dialogAPI.showToast(entry.enabled ? "已停用词条" : "已启用词条", tone: .info)
      }
    }
  }

  private func deleteSingleWithUndo(_ entry: CoreVocabularyEntry) {
    AppHaptics.impact(.medium)
    withAnimation(AppDesign.Motion.spring) {
      _ = hiddenIDs.insert(entry.id)
    }
    dialogAPI.scheduleUndoableDeletion(
      message: "已删除「\(entry.phrase)」",
      onUndo: {
        withAnimation(AppDesign.Motion.spring) {
          _ = hiddenIDs.remove(entry.id)
        }
      },
      onCommit: {
        Task {
          _ = await controller.library.deleteVocabularyEntries([entry.id])
          await controller.library.loadVocabulary(query: "", source: filter, more: false)
          controller.refreshVocabularyBridge()
          hiddenIDs.remove(entry.id)
        }
      }
    )
  }

  private func confirmBatchDelete() {
    let ids = Array(selectedIDs)
    guard !ids.isEmpty else { return }
    dialogAPI.confirm(
      title: "删除选中的 \(ids.count) 个词条",
      message: "删除后将同步移除键盘词典中的对应条目。",
      confirmTitle: "删除所选",
      destructive: true
    ) {
      Task {
        let ok = await controller.library.deleteVocabularyEntries(ids)
        if ok {
          await controller.library.loadVocabulary(query: "", source: filter, more: false)
          controller.refreshVocabularyBridge()
          exitSelectionMode()
          dialogAPI.showToast("已删除 \(ids.count) 个词条", tone: .success)
        }
      }
    }
  }

  private func exitSelectionMode() {
    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)) {
      router.vocabSelectionMode = false
      selectedIDs.removeAll()
      router.vocabSelectedCount = 0
    }
  }
}

private struct VocabularyRowFrames: PreferenceKey {
  static let defaultValue: [String: CGRect] = [:]

  static func reduce(value: inout [String: CGRect], nextValue: () -> [String: CGRect]) {
    value.merge(nextValue(), uniquingKeysWith: { _, current in current })
  }
}
