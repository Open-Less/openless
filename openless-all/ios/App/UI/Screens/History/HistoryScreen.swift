import OpenLessShared
import SwiftUI

// MARK: - L2 History Screen

struct HistoryScreen: View {
  @ObservedObject var controller: AppController
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI
  var zoomNamespace: Namespace.ID?

  @State private var searchQuery = ""
  @State private var searchTask: Task<Void, Never>?
  @State private var selectionMode = false
  @State private var selectedIDs: Set<String> = []
  @State private var departingIDs: Set<String> = []
  @State private var softDeletedIDs: Set<String> = []

  @State private var filterSheetPresented = false
  @State private var filterActive = false
  @State private var filterStartDate = Calendar.current.date(byAdding: .day, value: -7, to: .now) ?? .now
  @State private var filterEndDate = Date.now

  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var library: ProductLibrary { controller.library }

  private var baseEntries: [CoreHistoryEntry] {
    let trimmed = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
    let raw = trimmed.isEmpty ? library.history : library.historyResults
    return HistoryFormatting.newestFirst(raw)
  }

  private var visibleEntries: [CoreHistoryEntry] {
    baseEntries.filter { entry in
      guard !softDeletedIDs.contains(entry.id) else { return false }
      guard filterActive, let date = entry.date else { return true }
      let cal = Calendar.current
      let start = cal.startOfDay(for: min(filterStartDate, filterEndDate))
      let endDay = cal.startOfDay(for: max(filterStartDate, filterEndDate))
      let end = cal.date(byAdding: .day, value: 1, to: endDay) ?? endDay
      return date >= start && date < end
    }
  }

  var body: some View {
    ZStack(alignment: .bottom) {
      ScrollView {
        LazyVStack(spacing: AppDesign.Space.item) {
          if !controller.pending.isEmpty {
            pendingSection
          }

          if filterActive {
            activeFilterBanner
          }

          if visibleEntries.isEmpty {
            emptyView
          } else {
            ForEach(visibleEntries) { entry in
              historyRow(for: entry)
            }
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 12)
        .padding(.bottom, AppDesign.Space.searchBarClearance + 20)
      }
      .softScrollEdges()
      .refreshable {
        controller.refreshHistory()
        let trimmed = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmed.isEmpty {
          await library.searchHistory(trimmed)
        }
      }

      if selectionMode {
        selectionBottomBar
          .transition(.move(edge: .bottom).combined(with: .opacity))
      } else {
        FloatingLiquidSearchBar(
          text: $searchQuery,
          placeholder: "搜索历史记录",
          onSubmit: { triggerSearch(immediate: true) }
        )
        .transition(.move(edge: .bottom).combined(with: .opacity))
      }
    }
    .opaqueRouteSurface()
    .navigationTitle("历史记录")
    .navigationBarTitleDisplayMode(.inline)
    .toolbar {
      if selectionMode {
        ToolbarItem(placement: .topBarTrailing) {
          Button(allVisibleSelected ? "取消全选" : "全选") {
            if allVisibleSelected {
              selectedIDs.removeAll()
            } else {
              selectedIDs = Set(visibleEntries.map(\.id))
            }
          }
        }
      } else {
        ToolbarItem(placement: .topBarTrailing) {
          moreMenu
        }
      }
    }
    .sheet(isPresented: $filterSheetPresented) {
      HistoryDateFilterSheet(
        startDate: $filterStartDate,
        endDate: $filterEndDate,
        onApply: {
          if filterStartDate > filterEndDate {
            filterEndDate = filterStartDate
          }
          filterActive = true
          filterSheetPresented = false
        },
        onClear: {
          filterActive = false
          filterSheetPresented = false
        }
      )
    }
    .onChange(of: searchQuery) { _ in
      triggerSearch(immediate: false)
    }
    .onAppear {
      controller.refreshHistory()
    }
    .onDisappear {
      searchTask?.cancel()
    }
    .animation(
      AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion),
      value: visibleEntries.map(\.id)
    )
    .animation(
      AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion),
      value: selectionMode
    )
  }

  // MARK: - Subviews

  private var moreMenu: some View {
    Menu {
      Button {
        enterSelectionMode()
      } label: {
        Label("选择记录", systemImage: "checkmark.circle")
      }
      .disabled(visibleEntries.isEmpty)

      Button {
        filterSheetPresented = true
      } label: {
        Label(filterActive ? "调整时间范围" : "按时间筛选", systemImage: "calendar")
      }

      if filterActive {
        Button {
          filterActive = false
        } label: {
          Label("清除时间筛选", systemImage: "xmark.circle")
        }
      }

      Button {
        controller.refreshHistory()
        dialogAPI.showToast("已刷新历史记录", tone: .info)
      } label: {
        Label("刷新", systemImage: "arrow.clockwise")
      }

      Divider()

      Button(role: .destructive) {
        confirmClearAll()
      } label: {
        Label("清空记录", systemImage: "trash")
      }
      .disabled(library.history.isEmpty)
    } label: {
      KubaiLineIcon(.more, size: 18, strokeWidth: 2.0)
        .foregroundStyle(AppDesign.ink)
        .frame(width: 32, height: 32)
    }
    .accessibilityLabel("更多操作")
  }

  private var pendingSection: some View {
    VStack(alignment: .leading, spacing: 8) {
      FlatSectionHeader(title: "待插入")
      ForEach(controller.pending, id: \.id) { item in
        RigidCardContainer {
          HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
              Text(item.text)
                .font(.body)
                .foregroundStyle(AppDesign.ink)
                .lineLimit(2)
              Text(item.createdAt, style: .relative)
                .font(.caption2)
                .foregroundStyle(AppDesign.inkSecondary)
            }
            Spacer(minLength: 8)
            Button("取消") {
              controller.discardPending(item.id)
            }
            .font(.subheadline.weight(.medium))
            .foregroundStyle(AppDesign.accent)
          }
          .padding(AppDesign.Space.card)
        }
      }
    }
  }

  private var activeFilterBanner: some View {
    RigidCardContainer(
      cornerRadius: AppDesign.Radius.control,
      fillColor: AppDesign.accentSoft,
      strokeColor: AppDesign.accent.opacity(0.25)
    ) {
      HStack(spacing: 8) {
        KubaiLineIcon(.clock, size: 14)
          .foregroundStyle(AppDesign.accent)
        Text("\(Self.shortDayFormatter.string(from: min(filterStartDate, filterEndDate))) – \(Self.shortDayFormatter.string(from: max(filterStartDate, filterEndDate)))")
          .font(.footnote.weight(.medium))
          .foregroundStyle(AppDesign.accent)
        Spacer(minLength: 4)
        Button("清除") {
          filterActive = false
        }
        .font(.footnote.weight(.semibold))
        .foregroundStyle(AppDesign.accent)
      }
      .padding(.horizontal, 12)
      .padding(.vertical, 8)
    }
  }

  @ViewBuilder
  private func historyRow(for entry: CoreHistoryEntry) -> some View {
    let isSelected = selectedIDs.contains(entry.id)
    let isDeparting = departingIDs.contains(entry.id)

    RigidCardContainer(
      strokeColor: isSelected ? AppDesign.accent : AppDesign.cardBorder,
      strokeWidth: isSelected ? 1.5 : 0.5,
      shadowEnabled: true
    ) {
      Button {
        if selectionMode {
          toggleSelection(entry.id)
        } else {
          router.push(.historyDetail(entry))
        }
      } label: {
        HStack(alignment: .top, spacing: 12) {
          if selectionMode {
            selectionIndicator(selected: isSelected)
              .padding(.top, 2)
          }

          VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
              Text(formattedTimestamp(entry))
                .font(.caption.weight(.medium))
                .foregroundStyle(AppDesign.inkSecondary)

              Spacer(minLength: 6)

              statusBadge(for: entry)
            }

            Text(entry.displayText.isEmpty ? entry.statusTitle : entry.displayText)
              .font(.body)
              .foregroundStyle(entry.displayText.isEmpty ? AppDesign.inkTertiary : AppDesign.ink)
              .multilineTextAlignment(.leading)
              .lineLimit(4)
              .fixedSize(horizontal: false, vertical: true)

            HStack(spacing: 12) {
              if let ms = entry.durationMs, ms > 0 {
                Text(HistoryFormatting.duration(ms))
                  .font(.caption2)
                  .foregroundStyle(AppDesign.inkTertiary)
              }
              let chars = entry.characterCount ?? UInt64(entry.displayText.unicodeScalars.count)
              if chars > 0 {
                Text("\(chars) 字")
                  .font(.caption2)
                  .foregroundStyle(AppDesign.inkTertiary)
              }
              if entry.hasAudioRecording == true {
                Label("录音", systemImage: "waveform")
                  .font(.caption2)
                  .foregroundStyle(AppDesign.accent)
              }
              Spacer(minLength: 4)
            }
          }
        }
        .padding(AppDesign.Space.card)
        .frame(maxWidth: .infinity, alignment: .leading)
      }
      .buttonStyle(.plain)
    }
    .zoomTransitionSource(id: "history-\(entry.id)", in: zoomNamespace)
    .peelUpDeparture(isDeparting)
    .contextMenu {
      if !selectionMode {
        Button {
          UIPasteboard.general.string = entry.displayText
          dialogAPI.showToast("已复制到剪贴板", tone: .success)
        } label: {
          Label("复制", systemImage: "doc.on.doc")
        }
        Button {
          router.push(.historyDetail(entry))
        } label: {
          Label("查看详情", systemImage: "doc.text")
        }
        Button {
          enterSelectionMode(initialID: entry.id)
        } label: {
          Label("多选", systemImage: "checkmark.circle")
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

  private func selectionIndicator(selected: Bool) -> some View {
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

  @ViewBuilder
  private func statusBadge(for entry: CoreHistoryEntry) -> some View {
    if let err = entry.errorCode, !err.isEmpty {
      Text(entry.statusTitle)
        .font(.caption2.weight(.medium))
        .foregroundStyle(Color.orange)
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .background(Color.orange.opacity(0.14), in: Capsule())
    } else if let mode = entry.mode, !mode.isEmpty {
      Text(localizedMode(mode))
        .font(.caption2.weight(.medium))
        .foregroundStyle(AppDesign.inkSecondary)
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .background(AppDesign.surfaceSecondary, in: Capsule())
    }
  }

  private var selectionBottomBar: some View {
    LiquidGlassGroup(spacing: 10) {
      HStack(spacing: 12) {
        Button {
          confirmDeleteSelected()
        } label: {
          KubaiLineIcon(.trash, size: 18)
            .foregroundStyle(selectedIDs.isEmpty ? AppDesign.inkTertiary : AppDesign.danger)
            .frame(width: 44, height: 44)
            .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .liquidGlassCircle(interactive: !selectedIDs.isEmpty)
        .disabled(selectedIDs.isEmpty)
        .accessibilityLabel("删除所选记录")

        Spacer(minLength: 4)

        Text("已选择 \(selectedIDs.count) 条")
          .font(.subheadline.weight(.medium))
          .foregroundStyle(AppDesign.ink)
          .padding(.horizontal, 16)
          .frame(height: 44)
          .liquidGlassCapsule()

        Spacer(minLength: 4)

        Button {
          exitSelectionMode()
        } label: {
          Text("完成")
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(AppDesign.accent)
            .padding(.horizontal, 18)
            .frame(height: 44)
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .liquidGlassCapsule(interactive: true)
      }
    }
    .padding(.horizontal, AppDesign.Space.page)
    .padding(.bottom, 12)
  }

  private var emptyView: some View {
    FlatEmptyStateView(
      icon: .clock,
      title: searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !filterActive
        ? "暂无历史记录"
        : "没有匹配的记录",
      subtitle: searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !filterActive
        ? "使用 OpenLess 语音或润色输入后，记录会保留在这里。"
        : "尝试更换关键词或清除筛选条件。"
    )
    .padding(.top, 48)
  }

  // MARK: - Actions & Helpers

  private var allVisibleSelected: Bool {
    !visibleEntries.isEmpty && visibleEntries.allSatisfy { selectedIDs.contains($0.id) }
  }

  private func enterSelectionMode(initialID: String? = nil) {
    selectionMode = true
    if let initialID {
      selectedIDs = [initialID]
    } else {
      selectedIDs.removeAll()
    }
  }

  private func exitSelectionMode() {
    selectionMode = false
    selectedIDs.removeAll()
  }

  private func toggleSelection(_ id: String) {
    if selectedIDs.contains(id) {
      selectedIDs.remove(id)
    } else {
      selectedIDs.insert(id)
    }
  }

  private func triggerSearch(immediate: Bool) {
    searchTask?.cancel()
    let trimmed = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
    if trimmed.isEmpty {
      library.clearHistorySearch()
      return
    }
    searchTask = Task {
      if !immediate {
        try? await Task.sleep(nanoseconds: 250_000_000)
        guard !Task.isCancelled else { return }
      }
      await library.searchHistory(trimmed)
    }
  }

  /// L3 3-Track Peel-Up Deletion -> rigid sibling shift -> L7 Centered Royal-Blue Undo Capsule.
  private func peelAndDeleteEntries(_ ids: [String]) {
    let targetSet = Set(ids)
    guard !targetSet.isEmpty else { return }

    dialogAPI.flushPendingDeletionImmediately()

    withAnimation(.easeOut(duration: AppDesign.Motion.peelDuration)) {
      departingIDs.formUnion(targetSet)
    }

    let peelWait: UInt64 = reduceMotion ? 100_000_000 : 220_000_000
    Task {
      try? await Task.sleep(nanoseconds: peelWait)
      withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
        softDeletedIDs.formUnion(targetSet)
        departingIDs.subtract(targetSet)
      }
      let msg = targetSet.count == 1 ? "已删除记录" : "已删除 \(targetSet.count) 条记录"
      dialogAPI.scheduleUndoableDeletion(
        message: msg,
        onUndo: {
          withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
            softDeletedIDs.subtract(targetSet)
          }
        },
        onCommit: {
          Task {
            let ok = await library.deleteHistoryEntries(Array(targetSet))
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
      title: "删除选中的 \(ids.count) 条记录？",
      message: "删除后可在撤销提示消失前恢复。",
      confirmTitle: "删除",
      destructive: true
    ) {
      exitSelectionMode()
      peelAndDeleteEntries(ids)
    }
  }

  private func confirmClearAll() {
    dialogAPI.confirm(
      title: "清空全部历史记录？",
      message: "此操作将清除本地历史记录，无法恢复。",
      confirmTitle: "清空记录",
      destructive: true
    ) {
      Task {
        let ok = await library.mutate(["action": "clearLibraryHistory"])
        dialogAPI.showToast(ok ? "已清空历史记录" : "清空失败", tone: ok ? .success : .error)
      }
    }
  }

  private func formattedTimestamp(_ entry: CoreHistoryEntry) -> String {
    guard let date = entry.date else { return entry.createdAt }
    if Calendar.current.isDateInToday(date) {
      return Self.timeFormatter.string(from: date)
    }
    return Self.dateTimeFormatter.string(from: date)
  }

  private func localizedMode(_ mode: String) -> String {
    switch mode.lowercased() {
    case "polish": "润色"
    case "translate", "translation": "翻译"
    case "dictate", "raw": "原文"
    default: mode
    }
  }

  private static let timeFormatter: DateFormatter = {
    let f = DateFormatter()
    f.locale = .current
    f.dateFormat = "HH:mm"
    return f
  }()

  private static let dateTimeFormatter: DateFormatter = {
    let f = DateFormatter()
    f.locale = .current
    f.dateFormat = "M月d日 HH:mm"
    return f
  }()

  private static let shortDayFormatter: DateFormatter = {
    let f = DateFormatter()
    f.locale = .current
    f.dateFormat = "M/d"
    return f
  }()
}

// MARK: - Date Filter Sheet

private struct HistoryDateFilterSheet: View {
  @Binding var startDate: Date
  @Binding var endDate: Date
  let onApply: () -> Void
  let onClear: () -> Void
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    NavigationStack {
      Form {
        Section {
          DatePicker("开始日期", selection: $startDate, displayedComponents: .date)
          DatePicker("结束日期", selection: $endDate, displayedComponents: .date)
        }
        Section {
          Button("应用筛选") { onApply() }
            .fontWeight(.semibold)
          Button("清除筛选", role: .destructive) { onClear() }
        }
      }
      .onChange(of: startDate) { newStart in
        if endDate < newStart { endDate = newStart }
      }
      .onChange(of: endDate) { newEnd in
        if startDate > newEnd { startDate = newEnd }
      }
      .navigationTitle("按时间筛选")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .topBarLeading) {
          Button("取消") { dismiss() }
        }
      }
    }
    .presentationDetents([.medium])
  }
}

// MARK: - L2 History Detail Screen

struct HistoryDetailScreen: View {
  let entry: CoreHistoryEntry
  @ObservedObject var controller: AppController
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI
  var zoomNamespace: Namespace.ID?

  @StateObject private var player = HistoryAudioPlayer()
  @State private var detail: CoreHistoryEntry
  @State private var audioURL: URL?
  @State private var loadingDetail = false
  @State private var repolishing = false
  @State private var detailError: String?

  private var library: ProductLibrary { controller.library }

  init(
    entry: CoreHistoryEntry,
    controller: AppController,
    router: AppRouter,
    dialogAPI: DialogAPI,
    zoomNamespace: Namespace.ID? = nil
  ) {
    self.entry = entry
    self.controller = controller
    self.router = router
    self.dialogAPI = dialogAPI
    self.zoomNamespace = zoomNamespace
    _detail = State(initialValue: entry)
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 14) {
        if let err = detailError {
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

        if detail.hasAudioRecording == true {
          audioCard
        }

        resultCard

        if !detail.originalText.isEmpty && detail.originalText != detail.displayText {
          originalCard
        }

        metadataCard
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.vertical, 16)
    }
    .opaqueRouteSurface()
    .zoomTransitionDestination(id: "history-\(entry.id)", in: zoomNamespace)
    .navigationTitle("记录详情")
    .navigationBarTitleDisplayMode(.inline)
    .toolbar {
      ToolbarItem(placement: .topBarTrailing) {
        Menu {
          Button {
            UIPasteboard.general.string = detail.displayText
            dialogAPI.showToast("已复制到剪贴板", tone: .success)
          } label: {
            Label("复制文本", systemImage: "doc.on.doc")
          }

          if library.canPolish && !library.styles.isEmpty && !detail.originalText.isEmpty {
            Menu("切换风格重新润色") {
              ForEach(library.styles) { style in
                Button(style.name) {
                  runRepolish(styleID: style.id)
                }
              }
            }
          }

          Divider()

          Button(role: .destructive) {
            confirmDelete()
          } label: {
            Label("删除此记录", systemImage: "trash")
          }
        } label: {
          KubaiLineIcon(.more, size: 18, strokeWidth: 2.0)
            .foregroundStyle(AppDesign.ink)
            .frame(width: 32, height: 32)
        }
      }
    }
    .task {
      await loadFullDetail()
    }
    .onDisappear {
      player.stop()
    }
  }

  private var audioCard: some View {
    RigidCardContainer {
      VStack(alignment: .leading, spacing: 10) {
        HStack(spacing: 12) {
          Button {
            if let url = audioURL {
              player.togglePlay(url: url)
            }
          } label: {
            HStack(spacing: 8) {
              KubaiLineIcon(player.isPlaying ? .stop : .play, size: 14, strokeWidth: 2.0)
              Text(player.isPlaying ? "停止播放" : "播放录音")
                .font(.subheadline.weight(.medium))
            }
            .foregroundStyle(.white)
            .padding(.horizontal, 14)
            .padding(.vertical, 8)
            .background(audioURL == nil ? AppDesign.inkTertiary : AppDesign.accent, in: Capsule())
          }
          .disabled(audioURL == nil)

          Spacer()

          if detail.canExportAudio, let url = audioURL {
            ShareLink(item: url) {
              Label("导出录音", systemImage: "square.and.arrow.up")
                .font(.footnote.weight(.medium))
                .foregroundStyle(AppDesign.accent)
            }
          }
        }

        if let audioErr = player.error {
          Text(audioErr)
            .font(.caption)
            .foregroundStyle(AppDesign.danger)
        } else if player.isPlaying && player.duration > 0 {
          ProgressView(value: player.currentTime, total: player.duration)
            .tint(AppDesign.accent)
        }
      }
      .padding(AppDesign.Space.card)
    }
  }

  private var resultCard: some View {
    RigidCardContainer {
      VStack(alignment: .leading, spacing: 10) {
        HStack {
          Text(detail.originalText != detail.displayText ? "最终文本" : "识别文本")
            .font(.footnote.weight(.semibold))
            .foregroundStyle(AppDesign.inkSecondary)
          Spacer()
          if repolishing {
            ProgressView()
              .scaleEffect(0.8)
          }
          ShareLink(item: detail.displayText) {
            KubaiLineIcon(.share, size: 16)
              .foregroundStyle(AppDesign.inkSecondary)
          }
          Button {
            UIPasteboard.general.string = detail.displayText
            dialogAPI.showToast("已复制", tone: .success)
          } label: {
            Text("复制")
              .font(.footnote.weight(.semibold))
              .foregroundStyle(AppDesign.accent)
          }
        }

        Text(detail.displayText.isEmpty ? detail.statusTitle : detail.displayText)
          .font(.body)
          .foregroundStyle(AppDesign.ink)
          .textSelection(.enabled)
          .fixedSize(horizontal: false, vertical: true)

        if library.canPolish && !library.styles.isEmpty && !detail.originalText.isEmpty {
          Divider().opacity(0.45)
          HStack {
            Text("重新润色")
              .font(.subheadline)
              .foregroundStyle(AppDesign.inkSecondary)
            Spacer()
            Menu {
              ForEach(library.styles) { style in
                Button(style.name) {
                  runRepolish(styleID: style.id)
                }
              }
            } label: {
              HStack(spacing: 6) {
                Text("选择风格")
                  .font(.subheadline.weight(.medium))
                KubaiLineIcon(.updown, size: 12)
              }
              .foregroundStyle(AppDesign.accent)
            }
            .disabled(repolishing)
          }
        }
      }
      .padding(AppDesign.Space.card)
    }
  }

  private var originalCard: some View {
    RigidCardContainer {
      VStack(alignment: .leading, spacing: 8) {
        HStack {
          Text("原始转写")
            .font(.footnote.weight(.semibold))
            .foregroundStyle(AppDesign.inkSecondary)
          Spacer()
          Button("复制原文") {
            UIPasteboard.general.string = detail.originalText
            dialogAPI.showToast("已复制原文", tone: .success)
          }
          .font(.footnote.weight(.medium))
          .foregroundStyle(AppDesign.accent)
        }
        Text(detail.originalText)
          .font(.callout)
          .foregroundStyle(AppDesign.inkSecondary)
          .textSelection(.enabled)
          .fixedSize(horizontal: false, vertical: true)
      }
      .padding(AppDesign.Space.card)
    }
  }

  private var metadataCard: some View {
    RigidCardContainer {
      VStack(alignment: .leading, spacing: 10) {
        metaRow("状态", value: detail.statusTitle)
        if let date = detail.date {
          metaRow("时间", value: Self.fullDateFormatter.string(from: date))
        }
        if let ms = detail.durationMs, ms > 0 {
          metaRow("语音时长", value: HistoryFormatting.duration(ms))
        }
        let chars = detail.characterCount ?? UInt64(detail.displayText.unicodeScalars.count)
        metaRow("字数", value: "\(chars) 字")
        if let asr = detail.asrModel ?? detail.asrProvider {
          metaRow("语音模型", value: asr)
        }
        if let llm = detail.llmModel ?? detail.llmProvider {
          metaRow("润色模型", value: llm)
        }
      }
      .padding(AppDesign.Space.card)
    }
  }

  private func metaRow(_ title: String, value: String) -> some View {
    HStack {
      Text(title)
        .font(.footnote)
        .foregroundStyle(AppDesign.inkSecondary)
      Spacer(minLength: 12)
      Text(value)
        .font(.footnote.weight(.medium))
        .foregroundStyle(AppDesign.ink)
        .multilineTextAlignment(.trailing)
    }
  }

  private func loadFullDetail() async {
    loadingDetail = true
    defer { loadingDetail = false }
    do {
      detail = try await library.detail(entry.id)
    } catch {
      detailError = error.localizedDescription
    }
    if detail.hasAudioRecording == true {
      audioURL = try? await library.audioURL(entry.id)
    }
  }

  private func runRepolish(styleID: String) {
    repolishing = true
    Task {
      defer { repolishing = false }
      do {
        _ = try await library.repolish(entry.id, style: styleID)
        detail = try await library.detail(entry.id)
        dialogAPI.showToast("已完成重新润色", tone: .success)
      } catch {
        dialogAPI.showToast(error.localizedDescription, tone: .error)
      }
    }
  }

  private func confirmDelete() {
    dialogAPI.confirm(
      title: "删除此历史记录？",
      message: nil,
      confirmTitle: "删除",
      destructive: true
    ) {
      Task {
        let ok = await library.deleteHistoryEntries([entry.id])
        if ok {
          router.pop()
        } else {
          dialogAPI.showToast("删除失败", tone: .error)
        }
      }
    }
  }

  private static let fullDateFormatter: DateFormatter = {
    let f = DateFormatter()
    f.locale = .current
    f.dateStyle = .medium
    f.timeStyle = .short
    return f
  }()
}
