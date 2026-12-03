import SwiftUI

struct VocabularyView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI

  @State private var filter: VocabularySource = .all
  @State private var selectedIDs: Set<String> = []
  @State private var hiddenIDs: Set<String> = []
  @State private var actionEntry: CoreVocabularyEntry?
  @State private var initialized = false
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var visibleEntries: [CoreVocabularyEntry] {
    controller.library.vocabulary.filter { !hiddenIDs.contains($0.id) }
  }

  private var allPhrases: [String] {
    visibleEntries.map(\.phrase)
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.item) {
        headerBar

        SlidingSegmentPicker(options: VocabularySource.filters, selection: $filter) { source in
          switch source {
          case .all: "全部"
          case .learned: "自动"
          case .manual: "手动"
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
        } else if visibleEntries.isEmpty {
          FlatEmptyStateView(
            icon: "book.closed",
            title: filter == .all ? "词典为空" : "当前分类暂无词条",
            subtitle: "添加常用专有名词、人名或术语，可显著提升语音识别准确度",
            actionTitle: filter == .all ? "添加新词" : nil,
            action: filter == .all ? { openAddWord() } : nil
          )
          .flatCard(padding: 8)
        } else {
          FlatGroupContainer {
            ForEach(Array(visibleEntries.enumerated()), id: \.element.id) { index, entry in
              if index > 0 { FlatRowDivider(leadingInset: router.vocabSelectionMode ? 48 : 34) }
              wordRow(entry)
            }
          }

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
    .toolbar(.hidden, for: .navigationBar)
    .onAppear {
      if !initialized {
        initialized = true
        Task { await controller.library.loadVocabulary(query: "", source: filter, more: false) }
      }
      router.onVocabBatchDelete = { confirmBatchDelete() }
    }
    .onDisappear {
      if router.vocabSelectionMode {
        exitSelectionMode()
      }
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
    .confirmationDialog(
      actionEntry?.phrase ?? "",
      isPresented: Binding(
        get: { actionEntry != nil },
        set: { if !$0 { actionEntry = nil } }
      ),
      titleVisibility: .visible
    ) {
      if let entry = actionEntry {
        Button("编辑词条") {
          actionEntry = nil
          openEditWord(entry)
        }
        Button(entry.enabled ? "停用词条" : "启用词条") {
          actionEntry = nil
          toggleEnabled(entry)
        }
        Button("删除词条", role: .destructive) {
          actionEntry = nil
          deleteSingleWithUndo(entry)
        }
        Button("取消", role: .cancel) {
          actionEntry = nil
        }
      }
    }
  }

  private var headerBar: some View {
    HStack {
      Text("词典")
        .font(.largeTitle.weight(.bold))
        .foregroundStyle(AppDesign.ink)

      Spacer()

      if router.vocabSelectionMode {
        LiquidGlassGroup(spacing: 8) {
          HStack(spacing: 8) {
            Button {
              AppHaptics.selection()
              if selectedIDs.count == visibleEntries.count && !visibleEntries.isEmpty {
                selectedIDs.removeAll()
              } else {
                selectedIDs = Set(visibleEntries.map(\.id))
              }
              router.vocabSelectedCount = selectedIDs.count
            } label: {
              Text(selectedIDs.count == visibleEntries.count && !visibleEntries.isEmpty ? "取消全选" : "全选")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(AppDesign.ink)
                .padding(.horizontal, 14)
                .frame(height: 44)
            }
            .buttonStyle(.plain)
            .liquidGlassCapsule(interactive: true)

            LiquidGlassCircleButton(systemName: "checkmark", accessibilityLabel: "完成") {
              exitSelectionMode()
            }
          }
        }
      } else {
        LiquidGlassGroup(spacing: 10) {
          HStack(spacing: 10) {
            LiquidGlassCircleButton(systemName: "plus", accessibilityLabel: "添加新词") {
              openAddWord()
            }

            Menu {
              Button {
                AppHaptics.selection()
                withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
                  router.vocabSelectionMode = true
                  selectedIDs.removeAll()
                  router.vocabSelectedCount = 0
                }
              } label: {
                Label("选择词条", systemImage: "checkmark.circle")
              }

              Button {
                AppHaptics.selection()
                controller.refreshVocabularyBridge()
                dialogAPI.showToast("已同步词典至键盘", tone: .success)
              } label: {
                Label("同步至键盘", systemImage: "arrow.triangle.2.circlepath")
              }
            } label: {
              Image(systemName: "ellipsis")
                .font(.system(size: 17, weight: .semibold))
                .foregroundStyle(AppDesign.ink)
                .frame(width: 44, height: 44)
                .contentShape(Circle())
            }
            .liquidGlassCircle(interactive: true)
            .accessibilityLabel("更多词典操作")
          }
        }
      }
    }
    .padding(.top, 4)
  }

  private func wordRow(_ entry: CoreVocabularyEntry) -> some View {
    let isSelected = selectedIDs.contains(entry.id)
    return Button {
      AppHaptics.selection()
      if router.vocabSelectionMode {
        if isSelected { selectedIDs.remove(entry.id) } else { selectedIDs.insert(entry.id) }
        router.vocabSelectedCount = selectedIDs.count
      } else {
        actionEntry = entry
      }
    } label: {
      HStack(spacing: 12) {
        if router.vocabSelectionMode {
          Image(systemName: isSelected ? "checkmark.circle.fill" : "circle")
            .font(.system(size: 20))
            .foregroundStyle(isSelected ? AppDesign.accent : AppDesign.inkTertiary)
            .transition(.move(edge: .leading).combined(with: .opacity))
        }

        Circle()
          .fill(dotColor(for: entry))
          .frame(width: 8, height: 8)

        Text(entry.phrase)
          .font(.callout)
          .foregroundStyle(entry.enabled ? AppDesign.ink : AppDesign.inkTertiary)
          .lineLimit(1)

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
      .frame(minHeight: 50)
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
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

  private func dotColor(for entry: CoreVocabularyEntry) -> Color {
    guard entry.enabled else { return AppDesign.inkTertiary }
    switch entry.classifiedSource {
    case .learned: return AppDesign.accent
    case .manual: return AppDesign.manualGreen
    case .all, .unknown: return AppDesign.inkSecondary
    }
  }

  private func openAddWord() {
    dialogAPI.presentWordEditor(
      title: "添加新词",
      initialPhrase: "",
      existingPhrases: allPhrases
    ) { phrase in
      let ok = await controller.library.saveVocabulary(phrase: phrase, entryID: nil)
      if ok {
        await controller.library.loadVocabulary(query: "", source: filter, more: false)
        controller.refreshVocabularyBridge()
        dialogAPI.showToast("已添加「\(phrase)」", tone: .success)
      }
      return ok
    }
  }

  private func openEditWord(_ entry: CoreVocabularyEntry) {
    dialogAPI.presentWordEditor(
      title: "编辑词条",
      initialPhrase: entry.phrase,
      existingPhrases: allPhrases,
      editingOriginalPhrase: entry.phrase
    ) { phrase in
      let ok = await controller.library.saveVocabulary(phrase: phrase, entryID: entry.id)
      if ok {
        await controller.library.loadVocabulary(query: "", source: filter, more: false)
        controller.refreshVocabularyBridge()
        dialogAPI.showToast("已更新词条", tone: .success)
      }
      return ok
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
