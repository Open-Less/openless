import OpenLessShared
import SwiftUI
import UIKit

struct VocabularyView: View {
  @ObservedObject var library: ProductLibrary
  @ObservedObject var controller: AppController
  var onSearchActiveChanged: (Bool) -> Void = { _ in }

  @ObservedObject private var dialogAPI = DialogAPI.shared
  @State private var query = ""
  @State private var source: VocabularySource = .all
  @State private var searchOpen = false
  @State private var selectMode = false
  @State private var selectedIDs: Set<String> = []
  @State private var actionError: String?
  @State private var scrollOffset: CGFloat = 0
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var locked: Bool { library.busy || controller.snapshot.phase.isBusy || !controller.coreReady }
  private var currentPage: Bool { library.vocabularyMatches(query: query, source: source) }
  private var selection: VocabularySelection { VocabularySelection(query: query, source: source) }

  private var visibleEntries: [CoreVocabularyEntry] {
    library.vocabulary.filter { !dialogAPI.isOptimisticallyDeleted("vocab-\($0.id)") }
  }

  private var selectedVisibleCount: Int {
    visibleEntries.filter { selectedIDs.contains($0.id) }.count
  }

  private var allVisibleSelected: Bool {
    !visibleEntries.isEmpty && selectedVisibleCount == visibleEntries.count
  }

  var body: some View {
    ZStack(alignment: .top) {
      ScrollView {
        VStack(alignment: .leading, spacing: 20) {
          ScrollOffsetTracker(coordinateSpace: "vocabScroll")

          CollapsibleLargeTitleText(title: "词典", scrollOffset: scrollOffset)
            .padding(.top, 4)

          sourceFilters

          if actionError != nil || library.vocabularyError != nil {
            HStack(spacing: 10) {
              KubaiIconView(.alert, size: 16, strokeWidth: 1.9, color: AppDesign.ink2)
              Text("词典暂时无法更新，请重试。").font(.footnote).foregroundStyle(AppDesign.ink2)
              Spacer()
              Button("重试读取") { actionError = nil; Task { await reload() } }
                .font(.footnote.weight(.semibold))
                .foregroundStyle(AppDesign.accent)
            }
            .productCard(padding: 14)
            .accessibilityIdentifier("vocabularyError")
          }

          if !controller.coreReady || !currentPage || (library.vocabularyLoading && !library.vocabularyLoaded) {
            ProgressView("正在读取词典…")
              .frame(maxWidth: .infinity)
              .padding(.vertical, 36)
          } else if visibleEntries.isEmpty {
            if query.isEmpty && source == .all {
              EmptyState(
                illustration: .vocabulary,
                title: "还没有词条",
                message: "添加常用人名或术语",
                actionTitle: "添加词条"
              ) {
                openEditor(entry: nil)
              }
              .accessibilityIdentifier("vocabularyEmpty")
            } else {
              EmptyState(
                illustration: .search,
                title: query.isEmpty ? "当前分类下暂无词条" : "没有匹配的词条",
                actionTitle: query.isEmpty ? "查看所有" : "清空搜索",
                actionSecondary: true
              ) {
                if query.isEmpty { source = .all } else { query = "" }
              }
              .accessibilityIdentifier("vocabularyEmpty")
            }
          } else {
            vocabularyList
            if library.vocabulary.count < library.vocabularyTotal {
              Button {
                Task { await library.loadVocabulary(query: query, source: source, more: true) }
              } label: {
                if library.vocabularyLoading { ProgressView("正在读取…") } else { Text("加载更多") }
              }
              .font(.subheadline.weight(.medium))
              .foregroundStyle(AppDesign.accent)
              .disabled(library.vocabularyLoading)
              .frame(maxWidth: .infinity)
              .padding(.vertical, 8)
            } else if library.vocabularyLoading {
              ProgressView("正在刷新…").frame(maxWidth: .infinity)
            }
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 52)
        .padding(.bottom, 88)
      }
      .coordinateSpace(name: "vocabScroll")
      .onPreferenceChange(ScrollOffsetPreferenceKey.self) { scrollOffset = $0 }
      .scrollDismissesKeyboard(.interactively)
      .refreshable { await reload() }

      CollapsibleLargeTitleBar(title: "词典", scrollOffset: scrollOffset) {
        if selectMode {
          LiquidGlassNavCapsule {
            Button(allVisibleSelected ? "取消全选" : "全选") {
              InterfaceFeedback.selectionChanged(enabled: controller.preferences.haptics)
              if allVisibleSelected {
                selectedIDs.removeAll()
              } else {
                selectedIDs = Set(visibleEntries.map(\.id))
              }
            }
            .font(.footnote.weight(.medium))
            .foregroundStyle(AppDesign.accent)
            .padding(.horizontal, 10)
            .frame(minHeight: 36)

            Divider().frame(height: 16)

            Button("完成") {
              exitSelectMode()
            }
            .font(.footnote.weight(.semibold))
            .foregroundStyle(.primary)
            .padding(.horizontal, 10)
            .frame(minHeight: 36)
          }
          .accessibilityIdentifier("vocabSelectControls")
        } else {
          LiquidGlassCircleButton(
            icon: .more,
            size: 38,
            iconSize: 20,
            tint: .primary,
            label: "词典菜单",
            identifier: "vocabularyMoreActions"
          ) { anchor in
            openMoreMenu(anchor: anchor)
          }
        }
      }
    }
    .safeAreaInset(edge: .bottom, spacing: 0) {
      if selectMode {
        multiSelectBar
          .transition(.move(edge: .bottom).combined(with: .opacity))
      } else {
        FloatingBottomSearchBar(
          text: $query,
          isOpen: $searchOpen,
          placeholder: "搜索词条",
          searchIdentifier: "vocabularySearch",
          buttonIdentifier: "searchVocabulary",
          leadingButtonIcon: .plus,
          leadingButtonLabel: "添加词条",
          leadingButtonIdentifier: "addVocabulary",
          leadingButtonDisabled: locked,
          onLeadingTap: { openEditor(entry: nil) },
          hapticsEnabled: controller.preferences.haptics
        )
      }
    }
    .animation(ProductMotion.resolve(ProductMotion.spring, reduce: reduceMotion), value: selectMode)
    .background(AppDesign.canvas)
    .navigationTitle("")
    .toolbar(.hidden, for: .navigationBar)
    .onChange(of: searchOpen) { open in onSearchActiveChanged(open) }
    .onDisappear { onSearchActiveChanged(false) }
    .task(id: selection) {
      do { try await Task.sleep(for: .milliseconds(250)); try Task.checkCancellation() }
      catch { return }
      guard controller.coreReady else { return }
      await reload()
    }
    .onChange(of: controller.coreReady) { ready in
      if ready { Task { await reload() } }
    }
  }

  private var sourceFilters: some View {
    ScrollView(.horizontal, showsIndicators: false) {
      HStack(spacing: 4) {
        ForEach(VocabularySource.filters) { filter in
          let active = source == filter
          Button {
            guard source != filter else { return }
            InterfaceFeedback.selectionChanged(enabled: controller.preferences.haptics)
            withAnimation(ProductMotion.resolve(ProductMotion.spring, reduce: reduceMotion)) {
              source = filter
            }
          } label: {
            HStack(spacing: 6) {
              if filter != .all {
                KubaiIconView(
                  filter == .learned ? .sparkle : .leaf,
                  size: 15,
                  strokeWidth: 1.85,
                  color: filter == .learned ? AppDesign.teal : AppDesign.ink2
                )
              }
              Text(LocalizedStringKey(filter.title))
                .font(.subheadline.weight(active ? .semibold : .medium))
                .foregroundStyle(active ? Color.primary : AppDesign.ink2)
            }
            .fixedSize()
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
            .background {
              if active {
                Capsule()
                  .fill(AppDesign.surface)
                  .shadow(color: Color.black.opacity(0.06), radius: 3, x: 0, y: 1)
              }
            }
          }
          .buttonStyle(.plain)
          .accessibilityAddTraits(active ? .isSelected : [])
          .accessibilityIdentifier("vocabularySource-\(filter.rawValue)")
        }
      }
      .padding(4)
      .background(AppDesign.surface2, in: Capsule())
    }
  }

  private var vocabularyList: some View {
    LazyVStack(spacing: 0) {
      ForEach(Array(visibleEntries.enumerated()), id: \.element.id) { index, entry in
        if index > 0 {
          Divider().padding(.leading, 56)
        }
        VocabularyEntryRow(
          entry: entry,
          selectMode: selectMode,
          checked: selectedIDs.contains(entry.id),
          onSelectToggle: {
            InterfaceFeedback.selectionChanged(enabled: controller.preferences.haptics)
            if selectedIDs.contains(entry.id) { selectedIDs.remove(entry.id) }
            else { selectedIDs.insert(entry.id) }
          },
          onTapRow: { anchor in
            openRowMenu(for: entry, anchor: anchor)
          }
        )
        .transition(.peelDeparture(reduceMotion: reduceMotion))
        .accessibilityIdentifier("vocabularyRow-\(entry.id)")
      }
    }
    .groupedInsetCard()
  }

  private var multiSelectBar: some View {
    HStack(spacing: 12) {
      Text(String(format: controller.interfacePreferences.localizer.text("已选 %ld 项"), selectedVisibleCount))
        .font(.subheadline.weight(.medium))
        .monospacedDigit()
      Spacer()
      Button {
        confirmBatchDelete()
      } label: {
        HStack(spacing: 5) {
          KubaiIconView(.trash, size: 14, strokeWidth: 2, color: .white)
          Text("删除所选")
            .font(.subheadline.weight(.semibold))
        }
        .foregroundStyle(.white)
        .padding(.horizontal, 16)
        .frame(minHeight: 36)
        .background(selectedVisibleCount == 0 ? Color(uiColor: .systemGray3) : AppDesign.danger, in: Capsule())
      }
      .buttonStyle(PressFeedbackStyle())
      .disabled(selectedVisibleCount == 0 || locked)
      .accessibilityIdentifier("vocabBatchDelete")
    }
    .padding(.horizontal, 16)
    .padding(.vertical, 10)
    .frame(minHeight: 54)
    .liquidGlass(in: Capsule(), interactive: true)
    .padding(.horizontal, 20)
    .padding(.vertical, 10)
  }

  // MARK: - Menus & DialogAPI Actions

  private func openMoreMenu(anchor: CGRect) {
    InterfaceFeedback.selectionChanged(enabled: controller.preferences.haptics)
    dialogAPI.menu(
      "vocab.more",
      anchor: anchor,
      origin: .topTrailing,
      width: 224,
      items: [
        DialogAPI.MenuItem(
          title: "选择词条",
          icon: .listCheck,
          disabled: visibleEntries.isEmpty || locked
        ) {
          withAnimation(ProductMotion.resolve(ProductMotion.spring, reduce: reduceMotion)) {
            searchOpen = false
            selectedIDs.removeAll()
            selectMode = true
          }
        },
        DialogAPI.MenuItem(
          title: "全部确认用于键盘词典",
          icon: .checkCircle,
          disabled: visibleEntries.isEmpty || locked
        ) {
          confirmAllEntriesForKeyboard()
        },
      ]
    )
  }

  private func openRowMenu(for entry: CoreVocabularyEntry, anchor: CGRect) {
    InterfaceFeedback.selectionChanged(enabled: controller.preferences.haptics)
    dialogAPI.menu(
      "vocab.rowActions",
      anchor: anchor,
      origin: .topTrailing,
      width: 224,
      items: [
        DialogAPI.MenuItem(title: "查看详情", icon: .info) {
          dialogAPI.sheet("vocab.detail") {
            VocabularyDetailsSheet(entry: entry)
          }
        },
        DialogAPI.MenuItem(
          title: "确认用于键盘词典",
          icon: .checkCircle,
          disabled: locked || !entry.enabled
        ) {
          Task {
            if !(await controller.confirmVocabularyEntry(id: entry.id, phrase: entry.phrase)) {
              actionError = controller.errorMessage ?? "无法确认词条，请重试。"
            } else {
              actionError = nil
              dialogAPI.showTransientNotice("已确认用于键盘词典")
            }
          }
        },
        DialogAPI.MenuItem(title: "编辑词条", icon: .notes, disabled: locked) {
          openEditor(entry: entry)
        },
        DialogAPI.MenuItem(
          title: entry.enabled ? "停用词条" : "启用词条",
          icon: entry.enabled ? .stop : .play,
          disabled: locked
        ) {
          perform(["action": "setVocabularyEnabled", "id": entry.id, "enabled": !entry.enabled])
        },
        DialogAPI.MenuItem(
          title: "删除词条",
          icon: .trash,
          destructive: true,
          disabled: locked,
          dividerBefore: true
        ) {
          confirmDelete(entry)
        },
      ]
    )
  }

  private func openEditor(entry: CoreVocabularyEntry?) {
    dialogAPI.prompt(
      "vocab.edit",
      title: entry == nil ? "添加到词典" : "编辑词条",
      placeholder: "输入词条",
      initialText: entry?.phrase ?? "",
      confirmTitle: entry == nil ? "添加" : "保存",
      validate: { VocabularyInput.validationMessage($0) },
      onSubmit: { phrase in
        guard !locked else { return "操作未完成，请重试。" }
        if await library.saveVocabulary(phrase: phrase, entryID: entry?.id) {
          await reload()
          return nil
        }
        return library.error ?? "保存未完成，请重试。"
      }
    )
  }

  private func confirmDelete(_ entry: CoreVocabularyEntry) {
    Task { @MainActor in
      let confirmed = await dialogAPI.confirm(
        "vocab.delete",
        title: "删除词条？",
        message: "删除后可在撤销条短暂恢复。",
        confirmTitle: "删除",
        destructive: true
      )
      guard confirmed else { return }
      withAnimation(ProductMotion.resolve(ProductMotion.settle, reduce: reduceMotion)) {
        dialogAPI.scheduleUndoableDeletion(
          ids: ["vocab-\(entry.id)"],
          message: "已删除词条"
        ) {
          if await library.mutate(["action": "removeVocabulary", "id": entry.id]) {
            await reload()
          }
        }
      }
    }
  }

  private func confirmBatchDelete() {
    let targets = visibleEntries.filter { selectedIDs.contains($0.id) }
    guard !targets.isEmpty else { return }
    Task { @MainActor in
      let confirmed = await dialogAPI.confirm(
        "vocab.batchDelete",
        title: "删除所选词条？",
        message: "将批量删除所选词条，可在撤销条整批恢复。",
        confirmTitle: "删除所选",
        destructive: true
      )
      guard confirmed else { return }
      exitSelectMode()
      let ids = targets.map { "vocab-\($0.id)" }
      withAnimation(ProductMotion.resolve(ProductMotion.settle, reduce: reduceMotion)) {
        dialogAPI.scheduleUndoableDeletion(
          ids: ids,
          message: String(format: controller.interfacePreferences.localizer.text("已删除 %ld 个词条"), targets.count)
        ) {
          for entry in targets {
            _ = await library.mutate(["action": "removeVocabulary", "id": entry.id])
          }
          await reload()
        }
      }
    }
  }

  private func confirmAllEntriesForKeyboard() {
    let enabledEntries = visibleEntries.filter(\.enabled)
    guard !enabledEntries.isEmpty else { return }
    Task { @MainActor in
      var anyFailure = false
      for entry in enabledEntries {
        if !(await controller.confirmVocabularyEntry(id: entry.id, phrase: entry.phrase)) {
          anyFailure = true
        }
      }
      if anyFailure {
        actionError = controller.errorMessage ?? "无法确认词条，请重试。"
      } else {
        actionError = nil
        dialogAPI.showTransientNotice("已全部确认用于键盘词典")
      }
    }
  }

  private func exitSelectMode() {
    withAnimation(ProductMotion.resolve(ProductMotion.spring, reduce: reduceMotion)) {
      selectMode = false
      selectedIDs.removeAll()
    }
  }

  private func reload() async { await library.loadVocabulary(query: query, source: source) }

  private func perform(_ action: [String: Any]) {
    guard !locked else { return }
    Task {
      if await library.mutate(action) { actionError = nil; await reload() }
      else { actionError = library.error ?? "操作未完成，请重试。" }
    }
  }
}

private struct VocabularyEntryRow: View {
  let entry: CoreVocabularyEntry
  let selectMode: Bool
  let checked: Bool
  let onSelectToggle: () -> Void
  let onTapRow: (CGRect) -> Void

  @State private var rowFrame: CGRect = .zero

  var body: some View {
    Button {
      if selectMode { onSelectToggle() }
      else { onTapRow(rowFrame) }
    } label: {
      HStack(alignment: .center, spacing: 14) {
        if selectMode {
          ZStack {
            Circle()
              .strokeBorder(checked ? AppDesign.accent : AppDesign.separator, lineWidth: 1.8)
              .background(Circle().fill(checked ? AppDesign.accent : Color.clear))
              .frame(width: 22, height: 22)
            if checked {
              KubaiIconView(.check, size: 12, strokeWidth: 2.6, color: .white)
            }
          }
          .frame(width: 24)
        } else {
          KubaiIconView(
            entry.classifiedSource == .learned ? .sparkle : .leaf,
            size: 17,
            strokeWidth: 1.85,
            color: entry.classifiedSource == .learned ? AppDesign.teal : AppDesign.ink2
          )
          .frame(width: 24)
        }

        Text(entry.phrase)
          .font(.body)
          .foregroundStyle(.primary)
          .multilineTextAlignment(.leading)
          .frame(maxWidth: .infinity, alignment: .leading)

        if !entry.enabled {
          Text("已停用")
            .font(.caption)
            .foregroundStyle(AppDesign.ink2)
        }
      }
      .padding(.horizontal, 18)
      .padding(.vertical, 16)
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .background(
      GeometryReader { proxy in
        Color.clear
          .onAppear { rowFrame = proxy.frame(in: .global) }
          .onChange(of: proxy.frame(in: .global)) { rect in rowFrame = rect }
      }
    )
    .accessibilityLabel("\(entry.phrase)，\(entry.classifiedSource.title)\(entry.enabled ? "" : "，已停用")")
  }
}

private struct VocabularyDetailsSheet: View {
  let entry: CoreVocabularyEntry
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    VStack(spacing: 0) {
      HStack {
        Color.clear.frame(width: 44, height: 44)
        Spacer()
        Text("词条详情").font(.system(size: 17, weight: .semibold))
        Spacer()
        LiquidGlassCircleButton(
          icon: .check,
          size: 36,
          iconSize: 16,
          strokeWidth: 2.3,
          primaryFill: true,
          label: "完成"
        ) {
          dismiss()
        }
      }
      .padding(.horizontal, 14)
      .padding(.vertical, 10)

      ScrollView {
        VStack(alignment: .leading, spacing: 20) {
          SettingsCard(title: "词条") {
            Text(entry.phrase)
              .font(.title3.weight(.semibold))
              .textSelection(.enabled)
              .padding(16)
              .frame(maxWidth: .infinity, alignment: .leading)
          }

          SettingsCard(title: "详细信息") {
            detailRow("添加方式", value: entry.classifiedSource.title)
            Divider().padding(.leading, 16)
            detailRow("状态", value: entry.enabled ? "已启用" : "已停用")
            Divider().padding(.leading, 16)
            detailRow("使用次数", value: entry.hits.formatted())
            if let date = HistoryFormatting.date(entry.createdAt) {
              Divider().padding(.leading, 16)
              detailRow("添加时间", value: date.formatted(date: .numeric, time: .shortened))
            }
            if let note = entry.note, !note.isEmpty {
              Divider().padding(.leading, 16)
              Text(note)
                .font(.footnote)
                .foregroundStyle(AppDesign.ink2)
                .textSelection(.enabled)
                .padding(16)
            }
          }
        }
        .padding(.horizontal, 20)
        .padding(.bottom, 28)
      }
    }
    .background(AppDesign.canvas)
    .presentationDetents([.medium, .large])
    .presentationDragIndicator(.visible)
  }

  private func detailRow(_ title: String, value: String) -> some View {
    HStack {
      Text(LocalizedStringKey(title))
        .foregroundStyle(.primary)
      Spacer()
      Text(LocalizedStringKey(value))
        .foregroundStyle(AppDesign.ink2)
        .monospacedDigit()
    }
    .padding(.horizontal, 16)
    .frame(minHeight: 46)
  }
}
