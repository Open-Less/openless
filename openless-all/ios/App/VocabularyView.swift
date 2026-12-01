import OpenLessShared
import SwiftUI
import UIKit

struct VocabularyView: View {
  @ObservedObject var library: ProductLibrary
  @ObservedObject var controller: AppController
  var onSearchActiveChanged: (Bool) -> Void = { _ in }

  @ObservedObject private var dialogAPI = DialogAPI.shared
  @StateObject private var loadGate = DelayedLoadingGate()
  @State private var query = ""
  @State private var source: VocabularySource = .all
  @State private var searchOpen = false
  @State private var selectMode = false
  @State private var selectedIDs: Set<String> = []
  @State private var actionError: String?
  @State private var optimisticEnabledOverrides: [String: Bool] = [:]
  @State private var batchConfirmTask: Task<Void, Never>?
  @Namespace private var filterNS
  @GestureState private var filterDragIndex: Int? = nil
  @State private var filterTrackWidth: CGFloat = 0
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.productDockClearance) private var dockClearance

  private var locked: Bool { library.busy || controller.snapshot.phase.isBusy || !controller.coreReady }
  private var currentPage: Bool { library.vocabularyMatches(query: query, source: source) }
  private var selection: VocabularySelection { VocabularySelection(query: query, source: source) }
  private var isInitialLoading: Bool {
    controller.coreReady && !library.vocabularyLoaded && library.vocabularyError == nil
  }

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
    ScrollView {
      VStack(alignment: .leading, spacing: 18) {
        sourceFilters

        if (actionError != nil || library.vocabularyError != nil) && library.vocabularyLoaded {
          EmptyState(
            illustration: .alert,
            size: .card,
            title: "无法载入词典",
            actionTitle: "重试",
            retrying: library.vocabularyLoading
          ) {
            actionError = nil
            Task { await reload() }
          }
          .productCard(padding: 4)
          .accessibilityIdentifier("vocabularyError")
        }

        if !controller.coreReady || (!library.vocabularyLoaded && library.vocabularyError != nil) {
          EmptyState(
            illustration: .alert,
            size: .page,
            title: "无法载入词典",
            message: "已保存的词条未受影响，请重试。",
            actionTitle: "重试",
            actionSecondary: true,
            retrying: library.vocabularyLoading
          ) {
            actionError = nil
            Task { await reload() }
          }
          .accessibilityIdentifier("vocabularyError")
        } else if !library.vocabularyLoaded {
          if loadGate.visible {
            GroupedRowSkeletonList(count: 5)
          }
        } else if visibleEntries.isEmpty {
          if query.isEmpty && source == .all {
            EmptyState(
              illustration: .vocabulary,
              size: .page,
              title: "还没有词条",
              message: "添加常用人名或术语，提升语音识别与候选准确度。",
              actionTitle: "添加词条"
            ) {
              openEditor(entry: nil)
            }
            .accessibilityIdentifier("vocabularyEmpty")
          } else {
            let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmed.isEmpty {
              EmptyState(
                illustration: .search,
                size: .page,
                title: String(format: controller.interfacePreferences.localizer.text("没有匹配“%@”的词条"), trimmed),
                titleVerbatim: true,
                message: "可检查拼写，或在所有分类中查找。",
                actionTitle: "清空搜索",
                actionSecondary: true,
                secondaryActionTitle: source != .all ? "查看所有" : nil,
                announceNoResults: true,
                action: { query = "" },
                secondaryAction: source != .all ? { source = .all } : nil
              )
              .accessibilityIdentifier("vocabularyEmpty")
            } else {
              EmptyState(
                illustration: .search,
                size: .page,
                title: "当前分类下暂无词条",
                message: "切换至“所有”可查看全部词条。",
                actionTitle: "查看所有",
                actionSecondary: true,
                announceNoResults: true
              ) {
                source = .all
              }
              .accessibilityIdentifier("vocabularyEmpty")
            }
          }
        } else {
          vocabularyList
          if library.vocabulary.count < library.vocabularyTotal {
            Button {
              Task { await library.loadVocabulary(query: query, source: source, more: true) }
            } label: {
              if library.vocabularyLoading {
                HStack(spacing: 8) {
                  ProgressView()
                    .controlSize(.small)
                  Text("正在读取…")
                    .font(.footnote)
                    .foregroundStyle(AppDesign.ink2)
                }
              } else {
                Text("加载更多")
              }
            }
            .font(.subheadline.weight(.medium))
            .foregroundStyle(AppDesign.accent)
            .disabled(library.vocabularyLoading)
            .frame(maxWidth: .infinity)
            .padding(.vertical, 8)
          }
        }
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.top, 8)
      .padding(.bottom, 20)
    }
    .scrollDismissesKeyboard(.interactively)
    .refreshable { await reload() }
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
          onKeyboardEditingChanged: { onSearchActiveChanged($0) },
          hapticsEnabled: controller.preferences.haptics
        )
      }
    }
    .animation(
      ProductMotion.resolve(selectMode ? ProductMotion.enter : ProductMotion.exit, reduce: reduceMotion),
      value: selectMode
    )
    .background(AppDesign.canvas)
    .navigationTitle("词典")
    .navigationBarTitleDisplayMode(.large)
    .toolbar {
      if selectMode {
        ToolbarItemGroup(placement: .topBarTrailing) {
          Button(allVisibleSelected ? "取消全选" : "全选") {
            InterfaceFeedback.selectionChanged(enabled: controller.preferences.haptics)
            if allVisibleSelected {
              selectedIDs.removeAll()
            } else {
              selectedIDs = Set(visibleEntries.map(\.id))
            }
          }
          .foregroundStyle(AppDesign.accent)

          Button("完成") {
            exitSelectMode()
          }
          .fontWeight(.semibold)
        }
      } else {
        ToolbarItem(placement: .topBarTrailing) {
          PhotosLiquidGlassMenuButton(
            icon: .more,
            label: "词典菜单",
            identifier: "vocabularyMoreActions",
            insideToolbar: true,
            items: [
              DialogAPI.MenuItem(
                title: "选择词条",
                icon: .listCheck,
                disabled: visibleEntries.isEmpty || locked
              ) {
                withAnimation(ProductMotion.resolve(ProductMotion.enter, reduce: reduceMotion)) {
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
      }
    }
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
    .onChange(of: isInitialLoading) { loading in
      loadGate.update(loading: loading)
    }
    .onAppear {
      loadGate.update(loading: isInitialLoading)
    }
  }

  private static let manualTint = Color(red: 0.14, green: 0.66, blue: 0.36)

  private func filterTint(for filter: VocabularySource) -> Color {
    switch filter {
    case .all: AppDesign.accent
    case .learned: AppDesign.teal
    case .manual: Self.manualTint
    case .unknown: AppDesign.ink2
    }
  }

  private var activeFilterIndex: Int {
    let filters = VocabularySource.filters
    if let drag = filterDragIndex, filters.indices.contains(drag) { return drag }
    return filters.firstIndex(of: source) ?? 0
  }

  private var sourceFilters: some View {
    let filters = VocabularySource.filters
    return HStack(spacing: 2) {
      ForEach(Array(filters.enumerated()), id: \.element.id) { idx, filter in
        let active = activeFilterIndex == idx
        let tint = filterTint(for: filter)
        Button {
          guard source != filter else { return }
          InterfaceFeedback.selectionChanged(enabled: controller.preferences.haptics)
          withAnimation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion)) {
            source = filter
          }
        } label: {
          HStack(spacing: 4) {
            if filter != .all {
              KubaiIconView(
                filter == .learned ? .sparkle : .leaf,
                size: 13,
                strokeWidth: 1.9,
                color: active ? tint : tint.opacity(0.72)
              )
            }
            Text(LocalizedStringKey(filter.title))
              .font(.subheadline.weight(active ? .semibold : .medium))
              .foregroundStyle(active ? (filter == .all ? AppDesign.accent : tint) : AppDesign.ink2)
              .lineLimit(1)
              .minimumScaleFactor(0.85)
          }
          .frame(maxWidth: .infinity, minHeight: 36)
          .padding(.horizontal, 4)
          .background {
            if active {
              Capsule(style: .continuous)
                .fill(AppDesign.surface)
                .overlay(
                  Capsule(style: .continuous)
                    .strokeBorder(tint.opacity(0.24), lineWidth: 1)
                )
                .shadow(color: tint.opacity(0.14), radius: 4, x: 0, y: 1.5)
                .matchedGeometryEffect(id: "vocabFilterThumb", in: filterNS)
            }
          }
          .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(active ? .isSelected : [])
        .accessibilityIdentifier("vocabularySource-\(filter.rawValue)")
      }
    }
    .padding(4)
    .background(AppDesign.surface2, in: Capsule(style: .continuous))
    .background(
      GeometryReader { geo in
        Color.clear
          .onAppear { filterTrackWidth = geo.size.width }
          .onChange(of: geo.size.width) { filterTrackWidth = $0 }
      }
    )
    .contentShape(Capsule())
    .simultaneousGesture(
      DragGesture(minimumDistance: 6)
        .updating($filterDragIndex) { value, state, _ in
          guard filters.count > 1, filterTrackWidth > 1 else { return }
          let idx = min(max(Int(floor((value.location.x / filterTrackWidth) * CGFloat(filters.count))), 0), filters.count - 1)
          if state != idx {
            state = idx
            InterfaceFeedback.selectionChanged(enabled: controller.preferences.haptics)
          }
        }
        .onEnded { value in
          guard filters.count > 1, filterTrackWidth > 1 else { return }
          let idx = min(max(Int(floor((value.location.x / filterTrackWidth) * CGFloat(filters.count))), 0), filters.count - 1)
          let chosen = filters[idx]
          guard source != chosen else { return }
          withAnimation(ProductMotion.resolve(ProductMotion.spring, reduce: reduceMotion)) {
            source = chosen
          }
        }
    )
    .animation(
      ProductMotion.resolve(filterDragIndex != nil ? ProductMotion.settle : ProductMotion.move, reduce: reduceMotion),
      value: activeFilterIndex
    )
  }

  private var vocabularyList: some View {
    LazyVStack(spacing: 0) {
      ForEach(Array(visibleEntries.enumerated()), id: \.element.id) { index, entry in
        if index > 0 {
          Divider().padding(.leading, 56)
        }
        VocabularyEntryRow(
          entry: entry,
          effectiveEnabled: optimisticEnabledOverrides[entry.id] ?? entry.enabled,
          selectMode: selectMode,
          checked: selectedIDs.contains(entry.id),
          hiddenForLift: dialogAPI.liftedHiddenCardID == "vocab-\(entry.id)",
          onSelectToggle: {
            InterfaceFeedback.selectionChanged(enabled: controller.preferences.haptics)
            if selectedIDs.contains(entry.id) { selectedIDs.remove(entry.id) }
            else { selectedIDs.insert(entry.id) }
          },
          onLongPress: { rect in
            presentRowMenu(for: entry, rect: rect)
          }
        )
        .transition(.peelDeparture(reduceMotion: reduceMotion))
        .accessibilityIdentifier("vocabularyRow-\(entry.id)")
      }
    }
    .animation(library.vocabularyLoaded ? ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion) : nil, value: visibleEntries.map(\.id))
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
        .frame(minHeight: 38)
        .background(selectedVisibleCount == 0 ? Color(uiColor: .systemGray3) : AppDesign.danger, in: Capsule())
      }
      .buttonStyle(PressFeedbackStyle())
      .disabled(selectedVisibleCount == 0 || locked)
      .accessibilityIdentifier("vocabBatchDelete")
    }
    .padding(.horizontal, 16)
    .padding(.vertical, 10)
    .frame(minHeight: 56)
    .liquidGlass(in: Capsule(), interactive: true)
    .padding(.horizontal, AppDesign.Space.page)
    .padding(.top, 8)
    .padding(.bottom, dockClearance + 10)
  }

  // MARK: - Menus & DialogAPI Actions

  private func presentRowMenu(for entry: CoreVocabularyEntry, rect: CGRect) {
    guard !rect.isEmpty else { return }
    let enabled = optimisticEnabledOverrides[entry.id] ?? entry.enabled
    InterfaceFeedback.cardLifted(enabled: controller.preferences.haptics)
    dialogAPI.presentLiftedContext(
      "vocab.rowActions",
      cardID: "vocab-\(entry.id)",
      sourceRect: rect,
      items: [
        DialogAPI.MenuItem(title: "查看详情", icon: .info) {
          dialogAPI.sheet("vocab.detail") {
            VocabularyDetailsSheet(entry: entry)
          }
        },
        DialogAPI.MenuItem(
          title: "确认用于键盘词典",
          icon: .checkCircle,
          disabled: locked || !enabled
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
          title: enabled ? "停用词条" : "启用词条",
          icon: enabled ? .stop : .play,
          disabled: locked
        ) {
          toggleEnabledOptimistic(entry)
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
    ) {
      VocabularyEntryContent(entry: entry, effectiveEnabled: enabled)
        .groupedInsetCard()
    }
  }

  private func openEditor(entry: CoreVocabularyEntry?) {
    let title = entry == nil ? "添加到词典" : "编辑词条"
    let confirmTitle = entry == nil ? "添加" : "保存"
    let hapticsEnabled = controller.preferences.haptics
    dialogAPI.prompt(
      entry == nil ? "vocab.add" : "vocab.edit",
      title: title,
      placeholder: "输入词条",
      initialText: entry?.phrase ?? "",
      confirmTitle: confirmTitle,
      validate: { VocabularyInput.validationMessage($0) }
    ) { phrase in
      guard !locked else {
        InterfaceFeedback.error(enabled: hapticsEnabled)
        return "操作未完成，请重试。"
      }
      if await library.saveVocabulary(phrase: phrase, entryID: entry?.id) {
        InterfaceFeedback.success(enabled: hapticsEnabled)
        await reload()
        return nil
      }
      InterfaceFeedback.error(enabled: hapticsEnabled)
      return library.error ?? "保存未完成，请重试。"
    }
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
      withAnimation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion)) {
        dialogAPI.scheduleUndoableDeletion(
          ids: ["vocab-\(entry.id)"],
          message: "已删除词条"
        ) {
          let ok = await library.mutate(["action": "removeVocabulary", "id": entry.id])
          if ok { await reload() }
          return ok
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
      withAnimation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion)) {
        dialogAPI.scheduleUndoableDeletion(
          ids: ids,
          message: String(format: controller.interfacePreferences.localizer.text("已删除 %ld 个词条"), targets.count)
        ) {
          let ok = await library.deleteVocabularyEntries(targets.map(\.id))
          if ok { await reload() }
          return ok
        }
      }
    }
  }

  private func toggleEnabledOptimistic(_ entry: CoreVocabularyEntry) {
    guard !locked else { return }
    let nextEnabled = !(optimisticEnabledOverrides[entry.id] ?? entry.enabled)
    optimisticEnabledOverrides[entry.id] = nextEnabled
    Task { @MainActor in
      let ok = await library.mutate(["action": "setVocabularyEnabled", "id": entry.id, "enabled": nextEnabled])
      if ok {
        await reload()
        optimisticEnabledOverrides.removeValue(forKey: entry.id)
      } else {
        optimisticEnabledOverrides.removeValue(forKey: entry.id)
        dialogAPI.showTransientNotice("保存未完成，请重试。", isError: true)
      }
    }
  }

  private func confirmAllEntriesForKeyboard() {
    let enabledEntries = visibleEntries.filter { optimisticEnabledOverrides[$0.id] ?? $0.enabled }
    guard !enabledEntries.isEmpty else { return }
    batchConfirmTask?.cancel()
    let total = enabledEntries.count
    let progressID = dialogAPI.beginProgressNotification(
      "vocab.confirmAll",
      icon: .keyboard,
      title: "正在同步词典至键盘",
      detail: "0 / \(total)",
      progress: 0,
      onCancel: {
        batchConfirmTask?.cancel()
        dialogAPI.dismissProgressNotification()
      }
    )
    let startedAt = Date()
    batchConfirmTask = Task { @MainActor in
      var anyFailure = false
      for (idx, entry) in enabledEntries.enumerated() {
        if Task.isCancelled { return }
        if !(await controller.confirmVocabularyEntry(id: entry.id, phrase: entry.phrase)) {
          anyFailure = true
        }
        let done = idx + 1
        let elapsed = Date().timeIntervalSince(startedAt)
        let etaDetail: String
        if elapsed >= 1.0 && done < total {
          let remaining = max(1, Int((elapsed / Double(done) * Double(total - done)).rounded()))
          etaDetail = "\(done) / \(total) · ~\(remaining)s"
        } else {
          etaDetail = "\(done) / \(total)"
        }
        dialogAPI.updateProgressNotification(
          id: progressID,
          detail: etaDetail,
          progress: Double(done) / Double(total)
        )
      }
      if Task.isCancelled { return }
      if anyFailure {
        actionError = controller.errorMessage ?? "无法确认词条，请重试。"
        dialogAPI.completeProgressNotification(
          id: progressID,
          title: "部分词条未能同步",
          detail: "请稍后重试",
          failed: true
        )
      } else {
        actionError = nil
        dialogAPI.completeProgressNotification(
          id: progressID,
          title: "已同步词典至键盘",
          detail: "\(total) / \(total)"
        )
      }
    }
  }

  private func exitSelectMode() {
    withAnimation(ProductMotion.resolve(ProductMotion.exit, reduce: reduceMotion)) {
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
  let effectiveEnabled: Bool
  let selectMode: Bool
  let checked: Bool
  let hiddenForLift: Bool
  let onSelectToggle: () -> Void
  let onLongPress: (CGRect) -> Void

  @State private var frameBox = ViewFrameBox()

  var body: some View {
    Group {
      if selectMode {
        Button(action: onSelectToggle) {
          VocabularyEntryContent(entry: entry, effectiveEnabled: effectiveEnabled, checked: checked)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(checked ? .isSelected : [])
      } else {
        VocabularyEntryContent(entry: entry, effectiveEnabled: effectiveEnabled)
          .background(FrameCaptureAnchor(box: frameBox))
          .contentShape(Rectangle())
          .gesture(
            LongPressGesture(minimumDuration: 0.36)
              .exclusively(before: TapGesture())
              .onEnded { _ in showActions() }
          )
          .accessibilityElement(children: .ignore)
          .accessibilityAction { showActions() }
          .accessibilityAddTraits(.isButton)
      }
    }
    .opacity(hiddenForLift ? 0 : 1)
    .accessibilityHidden(hiddenForLift)
    .accessibilityLabel("\(entry.phrase)，\(entry.classifiedSource.title)\(effectiveEnabled ? "" : "，已停用")")
  }

  private func showActions() {
    onLongPress(frameBox.globalFrame)
  }
}

private struct VocabularyEntryContent: View {
  let entry: CoreVocabularyEntry
  let effectiveEnabled: Bool
  var checked: Bool? = nil

  var body: some View {
      HStack(alignment: .center, spacing: 14) {
        if let checked {
          ZStack {
            Circle()
              .strokeBorder(checked ? AppDesign.accent : AppDesign.separator, lineWidth: 1.8)
              .background(Circle().fill(checked ? AppDesign.accent : Color.clear))
              .frame(width: 22, height: 22)
            if checked {
              KubaiIconView(.check, size: 12, strokeWidth: 2.6, color: .white)
            }
          }
          .frame(width: 32)
        } else {
          let isLearned = entry.classifiedSource == .learned
          let tint = isLearned ? AppDesign.teal : Color(red: 0.14, green: 0.66, blue: 0.36)
          KubaiIconView(
            isLearned ? .sparkle : .leaf,
            size: 16,
            strokeWidth: 1.9,
            color: effectiveEnabled ? tint : AppDesign.ink3
          )
          .frame(width: 32, height: 32)
          .background(
            (effectiveEnabled ? tint.opacity(0.14) : AppDesign.surface2),
            in: RoundedRectangle(cornerRadius: AppDesign.Radius.icon, style: .continuous)
          )
        }

        Text(entry.phrase)
          .font(.body)
          .foregroundStyle(effectiveEnabled ? Color.primary : AppDesign.ink2)
          .multilineTextAlignment(.leading)
          .frame(maxWidth: .infinity, alignment: .leading)

        if !effectiveEnabled {
          Text("已停用")
            .font(.caption.weight(.medium))
            .foregroundStyle(AppDesign.ink2)
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background(AppDesign.surface2, in: Capsule())
        } else if checked == nil {
          let isLearned = entry.classifiedSource == .learned
          let badgeTint = isLearned ? AppDesign.teal : Color(red: 0.14, green: 0.66, blue: 0.36)
          Text(isLearned ? "自动" : "手动")
            .font(.caption2.weight(.semibold))
            .foregroundStyle(badgeTint)
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background(badgeTint.opacity(0.12), in: Capsule())
        }
      }
      .padding(.horizontal, 16)
      .padding(.vertical, 14)
      .frame(minHeight: AppDesign.rowMinHeight)
      .contentShape(Rectangle())
  }
}

private struct VocabularyDetailsSheet: View {
  let entry: CoreVocabularyEntry
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    NavigationStack {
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
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 12)
        .padding(.bottom, 28)
      }
      .background(AppDesign.canvas)
      .navigationTitle("词条详情")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .topBarTrailing) {
          Button("完成") { dismiss() }
            .fontWeight(.semibold)
            .tint(AppDesign.accent)
        }
      }
    }
    .presentationDetents([.medium, .large])
    .presentationDragIndicator(.visible)
  }

  private func detailRow(_ title: String, value: String) -> some View {
    HStack {
      Text(LocalizedStringKey(title))
        .font(.body)
        .foregroundStyle(.primary)
      Spacer()
      Text(LocalizedStringKey(value))
        .font(.body)
        .foregroundStyle(AppDesign.ink2)
        .monospacedDigit()
    }
    .padding(.horizontal, 16)
    .frame(minHeight: AppDesign.rowMinHeight)
  }
}
