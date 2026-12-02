import OpenLessShared
import SwiftUI
import UIKit

enum HistoryDatePreset: String, CaseIterable, Identifiable {
  case all, today, last7Days, last30Days, custom
  var id: String { rawValue }
  var title: String {
    switch self {
    case .all: "全部时间"
    case .today: "今天"
    case .last7Days: "近 7 天"
    case .last30Days: "近 30 天"
    case .custom: "自定义日期"
    }
  }
}

struct HistoryDateFilter: Equatable {
  var preset: HistoryDatePreset = .all
  var startDate: Date = Calendar.current.date(byAdding: .day, value: -7, to: Date()) ?? Date()
  var endDate: Date = Date()

  var isActive: Bool { preset != .all }

  func matches(_ entry: CoreHistoryEntry, now: Date = Date(), calendar: Calendar = .current) -> Bool {
    guard preset != .all else { return true }
    guard let date = entry.date else { return false }
    let startOfToday = calendar.startOfDay(for: now)
    switch preset {
    case .all:
      return true
    case .today:
      return date >= startOfToday
    case .last7Days:
      let cutoff = calendar.date(byAdding: .day, value: -6, to: startOfToday) ?? startOfToday
      return date >= cutoff
    case .last30Days:
      let cutoff = calendar.date(byAdding: .day, value: -29, to: startOfToday) ?? startOfToday
      return date >= cutoff
    case .custom:
      let low = calendar.startOfDay(for: startDate)
      let high = calendar.date(byAdding: .day, value: 1, to: calendar.startOfDay(for: endDate)) ?? endDate
      return date >= low && date < high
    }
  }
}

struct HistoryView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI
  @ObservedObject var library: ProductLibrary
  let cards: Namespace.ID

  @State private var searchText = ""
  @State private var dateFilter = HistoryDateFilter()
  @State private var selectMode = false
  @State private var showChecks = false
  @State private var selectedIDs: Set<String> = []
  @State private var hiddenIDs: Set<String> = []
  @State private var peelingIDs: Set<String> = []
  @State private var searchTask: Task<Void, Never>?
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.dynamicTypeSize) private var typeSize

  private var baseEntries: [CoreHistoryEntry] {
    let trimmed = searchText.trimmingCharacters(in: .whitespacesAndNewlines)
    if !trimmed.isEmpty {
      return library.historyQuery == trimmed ? library.historyResults : []
    }
    return controller.library.history
  }

  private var filteredEntries: [CoreHistoryEntry] {
    baseEntries.filter { !hiddenIDs.contains($0.id) && dateFilter.matches($0) }
  }

  private var groupedSections: [(title: String, entries: [CoreHistoryEntry])] {
    let calendar = Calendar.current
    var today: [CoreHistoryEntry] = []
    var yesterday: [CoreHistoryEntry] = []
    var earlier: [CoreHistoryEntry] = []
    for entry in filteredEntries {
      if let date = entry.date {
        if calendar.isDateInToday(date) {
          today.append(entry)
        } else if calendar.isDateInYesterday(date) {
          yesterday.append(entry)
        } else {
          earlier.append(entry)
        }
      } else {
        earlier.append(entry)
      }
    }
    var result: [(String, [CoreHistoryEntry])] = []
    if !today.isEmpty { result.append(("今天", today)) }
    if !yesterday.isEmpty { result.append(("昨天", yesterday)) }
    if !earlier.isEmpty { result.append(("更早", earlier)) }
    return result
  }

  var body: some View {
    ScrollView {
        LazyVStack(alignment: .leading, spacing: AppDesign.Space.item) {
          if !controller.pending.isEmpty && !selectMode {
            pendingSection
          }

          if dateFilter.isActive {
            activeFilterBanner
          }

          if library.historySearching || (library.loading && !library.hasLoaded) {
            if filteredEntries.isEmpty { ProgressView().frame(maxWidth: .infinity).padding(.vertical, 48) }
          }

          if let error = library.historySearchError ?? library.error, filteredEntries.isEmpty {
            FlatEmptyStateView(icon: "exclamationmark.circle", title: error, actionTitle: "重试") {
              if searchText.isEmpty { Task { await library.refresh() } }
              else { triggerSearch(searchText) }
            }
          } else if filteredEntries.isEmpty && !library.loading && !library.historySearching {
            FlatEmptyStateView(
              icon: searchText.isEmpty && !dateFilter.isActive ? "clock" : "magnifyingglass",
              title: searchText.isEmpty && !dateFilter.isActive ? "暂无历史记录" : "未找到匹配记录",
              subtitle: searchText.isEmpty && !dateFilter.isActive
                ? "使用 OpenLess 键盘语音输入后，转写与润色结果会显示在此"
                : "尝试调整搜索关键词或日期筛选范围"
            )
          } else {
            let headers = Dictionary(uniqueKeysWithValues: groupedSections.compactMap { section in
              section.entries.first.map { ($0.id, section.title) }
            })
            ForEach(filteredEntries) { entry in
              VStack(spacing: 8) {
                if let title = headers[entry.id], !selectMode {
                  FlatSectionHeader(title: title)
                    .transition(.opacity)
                }
                historyRow(entry)
              }
            }
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 8)
        .padding(.bottom, 14)
      }
      .softScrollEdges([.top, .bottom])
      .refreshable {
        controller.refreshHistory()
      }

    .appBottomBar {
      if selectMode {
        multiSelectBottomBar
          .transition(.move(edge: .bottom).combined(with: .opacity))
      } else {
        FloatingLiquidSearchBar(text: $searchText, placeholder: "搜索历史记录…") {
          triggerSearch(searchText)
        }
        .transition(.move(edge: .bottom).combined(with: .opacity))
      }
    }
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion), value: selectMode)
    .navigationTitle(selectMode ? Text("选择记录") : Text("历史"))
    .navigationBarTitleDisplayMode(.large)
    .toolbar { historyToolbar }
    .onChange(of: searchText) { triggerSearch($0) }
    .onAppear {
      let trimmed = searchText.trimmingCharacters(in: .whitespacesAndNewlines)
      if !trimmed.isEmpty && library.historyQuery != trimmed { triggerSearch(trimmed) }
    }
    .onDisappear { searchTask?.cancel() }
  }

  @ToolbarContentBuilder
  private var historyToolbar: some ToolbarContent {
    if selectMode {
      ToolbarItem(placement: .topBarTrailing) {
        let ids = Set(filteredEntries.map(\.id))
        let allSelected = !ids.isEmpty && ids.isSubset(of: selectedIDs)
        Button {
          AppHaptics.selection()
          selectedIDs = allSelected ? [] : ids
        } label: {
          ToolbarSymbol(name: "checkmark", label: allSelected ? "取消全选" : "全选",
                        color: allSelected ? AppDesign.accent : AppDesign.ink)
        }
      }
      if #available(iOS 26.0, *) { ToolbarSpacer(.fixed, placement: .topBarTrailing) }
    }
      ToolbarItem(placement: .topBarTrailing) {
        if selectMode {
          Button {
            setSelectionMode(false)
          } label: {
            ToolbarSymbol(name: "xmark", label: "退出选择")
          }
        } else {
          Button {
            AppHaptics.selection()
            var items: [DialogAPI.OriginMenuItem] = [
              .init(title: "选择记录", glyph: .checklist) {
                AppHaptics.selection()
                setSelectionMode(true)
              },
              .init(title: "按日期筛选", glyph: .clock) {
                dialogAPI.presentSheet {
                  HistoryDateFilterSheet(applied: $dateFilter, entries: baseEntries.filter { !hiddenIDs.contains($0.id) })
                    .presentationDetents([.medium, .large])
                }
              },
            ]
            if !controller.library.history.isEmpty {
              items.append(.init(title: "清空历史", glyph: .trash, role: .destructive, isDividerBefore: true) {
                dialogAPI.confirm(
                  title: "清空全部历史记录",
                  message: "将移除所有历史记录及关联录音，此操作不可撤销。",
                  confirmTitle: "清空历史",
                  destructive: true
                ) {
                  Task {
                    let ok = await controller.library.mutate(["action": "clearLibraryHistory"])
                    if ok {
                      dialogAPI.showToast("已清空历史记录", tone: .success)
                    }
                  }
                }
              })
            }
            dialogAPI.presentOriginMenu(anchorID: "history.more", width: 204, items: items)
          } label: {
            ToolbarSymbol(name: "ellipsis", label: "更多操作")
          }
          .originMenuAnchor("history.more", dialogAPI: dialogAPI)
        }
      }
  }

  private var pendingSection: some View {
    VStack(alignment: .leading, spacing: 8) {
      FlatSectionHeader(title: "待确认文字", trailing: "\(controller.pending.count)")
      ForEach(controller.pending, id: \.id) { item in
        VStack(alignment: .leading, spacing: 10) {
          Text(item.text)
            .font(.subheadline)
            .foregroundStyle(AppDesign.ink)
            .fixedSize(horizontal: false, vertical: true)
          HStack {
            Text(item.createdAt, style: .time)
              .font(.caption)
              .foregroundStyle(AppDesign.inkTertiary)
            Spacer()
            Button {
              UIPasteboard.general.string = item.text
              AppHaptics.selection()
              dialogAPI.showToast("已复制待确认文字", tone: .success)
            } label: {
              Label("复制", systemImage: "doc.on.doc")
                .font(.caption.weight(.medium))
                .foregroundStyle(AppDesign.accent)
            }
            .buttonStyle(.plain)

            Button {
              AppHaptics.impact(.light)
              controller.discardPending(item.id)
              dialogAPI.showToast("已移除待确认文字", tone: .info)
            } label: {
              Image(systemName: "trash")
                .font(.caption.weight(.semibold))
                .foregroundStyle(AppDesign.danger)
                .padding(.leading, 8)
            }
            .buttonStyle(.plain)
          }
        }
        .flatCard(padding: 14)
      }
    }
  }

  private var activeFilterBanner: some View {
    HStack(spacing: 8) {
      Image(systemName: "calendar")
        .font(.caption.weight(.semibold))
        .foregroundStyle(AppDesign.accent)
      Text("日期筛选：\(dateFilter.preset.title)")
        .font(.caption.weight(.medium))
        .foregroundStyle(AppDesign.ink)
      Spacer()
      Button("清除") {
        withAnimation(AppDesign.Motion.quickSpring) {
          dateFilter = HistoryDateFilter()
        }
      }
      .font(.caption.weight(.semibold))
      .foregroundStyle(AppDesign.accent)
    }
    .padding(.horizontal, 14)
    .padding(.vertical, 10)
    .background(Capsule().fill(AppDesign.accentSoft))
  }

  private func historyRow(_ entry: CoreHistoryEntry) -> some View {
    let isSelected = selectedIDs.contains(entry.id)
    return HStack(spacing: 10) {
      if showChecks {
        Button { selectOrOpen(entry) } label: {
          ToolbarSymbol(name: isSelected ? "checkmark.circle.fill" : "circle", label: "选择记录",
                        color: isSelected ? AppDesign.accent : AppDesign.inkTertiary)
            .frame(width: 34, height: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(isSelected ? .isSelected : [])
        .transition(.move(edge: .leading).combined(with: .opacity))
      }
      VStack(alignment: .leading, spacing: 3) {
        HStack(spacing: 3) {
          Button { selectOrOpen(entry) } label: {
            historyMetadata(entry)
              .frame(maxWidth: .infinity, minHeight: 36, alignment: .leading)
              .contentShape(Rectangle())
          }
          .buttonStyle(.plain)
          .accessibilityHidden(true)
          if !selectMode {
            historyIcon("doc.on.doc", label: "复制", color: AppDesign.inkSecondary) { copy(entry) }
            historyIcon("trash", label: "删除记录", color: AppDesign.danger) { confirmDelete(entry) }
          }
        }
        Button { selectOrOpen(entry) } label: {
          VStack(alignment: .leading, spacing: 7) {
            Text(entry.displayText.isEmpty ? entry.statusTitle : entry.displayText)
              .font(.callout)
              .foregroundStyle(AppDesign.ink)
              .lineLimit(typeSize.isAccessibilitySize ? nil : 3)
              .multilineTextAlignment(.leading)
            if entry.errorCode != nil {
              Label(entry.statusTitle, systemImage: "exclamationmark.circle")
                .font(.caption2.weight(.medium))
                .foregroundStyle(.orange)
            }
          }
          .frame(maxWidth: .infinity, alignment: .leading)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("historyEntry-\(entry.id)")
      }
      .padding(.horizontal, 14)
      .padding(.top, 5)
      .padding(.bottom, 14)
      .flatCard(padding: 0)
      .overlay {
        RoundedRectangle(cornerRadius: AppDesign.Radius.card).strokeBorder(isSelected ? AppDesign.accent : .clear, lineWidth: 1)
          .allowsHitTesting(false)
      }
      .cardTransitionSource("history-\(entry.id)", in: cards)
      .cardPeel(active: peelingIDs.contains(entry.id))
    }
    .zIndex(peelingIDs.contains(entry.id) ? 1 : 0)
    .contextMenu {
      if !selectMode {
        Button {
          router.push(.historyDetail(entry))
        } label: {
          Label("查看详情", systemImage: "doc.text")
        }
        Button {
          copy(entry)
        } label: {
          Label("复制", systemImage: "doc.on.doc")
        }
        Button(role: .destructive) {
          confirmDelete(entry)
        } label: {
          Label("删除记录", systemImage: "trash")
        }
      }
    }
  }

  private func historyMetadata(_ entry: CoreHistoryEntry) -> some View {
    ViewThatFits(in: .horizontal) {
      HStack(spacing: 6) { historyLabels(entry) }
      VStack(alignment: .leading, spacing: 4) { historyLabels(entry) }
    }
    .font(.caption.monospacedDigit())
    .foregroundStyle(AppDesign.inkSecondary)
  }

  @ViewBuilder
  private func historyLabels(_ entry: CoreHistoryEntry) -> some View {
    if let date = entry.date { Text(date, style: .time) }
    if let styleID = entry.stylePackId, let name = library.styles.first(where: { $0.id == styleID })?.name {
      Text(name)
        .font(.caption2.weight(.semibold))
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .background(AppDesign.surfaceSecondary, in: Capsule())
    }
    if let milliseconds = entry.durationMs, milliseconds > 0 { Text(HistoryFormatting.duration(milliseconds)) }
  }

  private func historyIcon(_ icon: String, label: LocalizedStringKey, color: Color, action: @escaping () -> Void) -> some View {
    Button(action: action) {
      Label(label, systemImage: icon)
        .labelStyle(.iconOnly)
        .font(.system(size: 14, weight: .medium))
        .foregroundStyle(color)
        .frame(width: 44, height: 44)
        .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
  }

  private func selectOrOpen(_ entry: CoreHistoryEntry) {
    AppHaptics.selection()
    if selectMode {
      if selectedIDs.contains(entry.id) { selectedIDs.remove(entry.id) }
      else { selectedIDs.insert(entry.id) }
    } else {
      router.push(.historyDetail(entry))
    }
  }

  private func copy(_ entry: CoreHistoryEntry) {
    UIPasteboard.general.string = entry.displayText
    dialogAPI.showToast("已复制", tone: .success)
  }

  private func confirmDelete(_ entry: CoreHistoryEntry) {
    dialogAPI.confirm(title: "删除此条记录", message: "关联录音也将被移除。", confirmTitle: "删除") {
      deleteWithUndo(entry)
    }
  }

  private func setSelectionMode(_ active: Bool) {
    let animation = AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)
    withAnimation(animation) {
      selectMode = active
      selectedIDs.removeAll()
      if !active || reduceMotion { showChecks = active }
    }
    guard active && !reduceMotion else { return }
    Task {
      try? await Task.sleep(for: .milliseconds(100))
      guard selectMode else { return }
      withAnimation(animation) { showChecks = true }
    }
  }

  private var multiSelectBottomBar: some View {
    SelectionActionDockBar(
      selectedCount: selectedIDs.count, emptyTitle: "选择记录",
      leadingIcon: "doc.on.doc", leadingLabel: "复制所选记录"
    ) {
          let texts = filteredEntries.filter { selectedIDs.contains($0.id) }.map(\.displayText).filter { !$0.isEmpty }
          guard !texts.isEmpty else { return }
          UIPasteboard.general.string = texts.joined(separator: "\n\n")
          AppHaptics.notify(.success)
          dialogAPI.showToast("已复制 \(texts.count) 条记录", tone: .success)
    } onDelete: {
          let targets = Array(selectedIDs)
          guard !targets.isEmpty else { return }
          dialogAPI.confirm(
            title: "删除选中的 \(targets.count) 条记录",
            message: "删除后关联录音也会一并移除。",
            confirmTitle: "删除",
            destructive: true
          ) {
            Task {
              let ok = await controller.library.deleteHistoryEntries(targets)
              if ok {
                setSelectionMode(false)
                dialogAPI.showToast("已删除 \(targets.count) 条记录", tone: .success)
              }
            }
          }
    }
  }

  private func triggerSearch(_ query: String) {
    searchTask?.cancel()
    let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
    if trimmed.isEmpty {
      controller.library.clearHistorySearch()
      return
    }
    searchTask = Task {
      try? await Task.sleep(for: .milliseconds(200))
      guard !Task.isCancelled else { return }
      await controller.library.searchHistory(trimmed)
    }
  }

  private func deleteWithUndo(_ entry: CoreHistoryEntry) {
    AppHaptics.impact(.medium)
    guard !hiddenIDs.contains(entry.id), !peelingIDs.contains(entry.id) else { return }
    if reduceMotion {
      _ = withAnimation(.easeOut(duration: 0.14)) { hiddenIDs.insert(entry.id) }
    } else {
      _ = withAnimation(AppDesign.Motion.cardPeel) { peelingIDs.insert(entry.id) }
      Task {
        try? await Task.sleep(for: .milliseconds(360))
        guard peelingIDs.remove(entry.id) != nil else { return }
        _ = withAnimation(AppDesign.Motion.spring) { hiddenIDs.insert(entry.id) }
      }
    }
    dialogAPI.scheduleUndoableDeletion(
      message: "已删除记录",
      onUndo: {
        withAnimation(AppDesign.Motion.spring) {
          _ = hiddenIDs.remove(entry.id)
          _ = peelingIDs.remove(entry.id)
        }
      },
      onCommit: {
        Task {
          let success = await library.deleteHistoryEntries([entry.id])
          if !searchText.isEmpty { await library.searchHistory(searchText.trimmingCharacters(in: .whitespacesAndNewlines)) }
          if !success { dialogAPI.showToast("无法删除记录", tone: .error) }
          hiddenIDs.remove(entry.id)
          peelingIDs.remove(entry.id)
        }
      }
    )
  }
}

// MARK: - Date Filter Sheet (Fixes M08: validates start <= end, cancels discard edits)

private struct HistoryDateFilterSheet: View {
  @Binding var applied: HistoryDateFilter
  let entries: [CoreHistoryEntry]
  @Environment(\.dismiss) private var dismiss

  @State private var draft: HistoryDateFilter

  init(applied: Binding<HistoryDateFilter>, entries: [CoreHistoryEntry]) {
    _applied = applied
    self.entries = entries
    _draft = State(initialValue: applied.wrappedValue)
  }

  private var isRangeInverted: Bool {
    guard draft.preset == .custom else { return false }
    let cal = Calendar.current
    return cal.startOfDay(for: draft.startDate) > cal.startOfDay(for: draft.endDate)
  }

  private var matchingCount: Int {
    guard !isRangeInverted else { return 0 }
    return entries.filter { draft.matches($0) }.count
  }

  var body: some View {
    NavigationStack {
      ScrollView {
        VStack(alignment: .leading, spacing: 16) {
          FlatGroupContainer {
            ForEach(Array(HistoryDatePreset.allCases.enumerated()), id: \.element.id) { index, preset in
              if index > 0 { FlatRowDivider() }
              Button {
                AppHaptics.selection()
                draft.preset = preset
              } label: {
                HStack {
                  Text(preset.title)
                    .font(.subheadline)
                    .foregroundStyle(AppDesign.ink)
                  Spacer()
                  if draft.preset == preset {
                    Image(systemName: "checkmark")
                      .font(.subheadline.weight(.semibold))
                      .foregroundStyle(AppDesign.accent)
                  }
                }
                .padding(.horizontal, 16)
                .frame(height: 48)
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
            }
          }

          if draft.preset == .custom {
            FlatGroupContainer {
              DatePicker("开始日期", selection: $draft.startDate, displayedComponents: .date)
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
              FlatRowDivider()
              DatePicker("结束日期", selection: $draft.endDate, displayedComponents: .date)
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
            }

            if isRangeInverted {
              Text("开始日期不能晚于结束日期")
                .font(.caption)
                .foregroundStyle(AppDesign.danger)
                .padding(.horizontal, 6)
            }
          }

          Text("匹配 \(matchingCount) 条记录")
            .font(.footnote)
            .foregroundStyle(AppDesign.inkSecondary)
            .padding(.horizontal, 6)
        }
        .padding(AppDesign.Space.page)
      }
      .background(AppDesign.canvas.ignoresSafeArea())
      .navigationTitle("按日期筛选")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { dismiss() }
        }
        ToolbarItem(placement: .topBarTrailing) {
          HStack(spacing: 12) {
            Button("重置") {
              draft = HistoryDateFilter()
            }
            .foregroundStyle(AppDesign.inkSecondary)

            Button("应用") {
              applied = draft
              dismiss()
            }
            .fontWeight(.semibold)
            .disabled(isRangeInverted)
          }
        }
      }
    }
  }
}

// MARK: - History Detail (L3)

struct HistoryDetailView: View {
  let entry: CoreHistoryEntry
  @ObservedObject var controller: AppController
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI

  @StateObject private var player = HistoryAudioPlayer()
  @State private var currentEntry: CoreHistoryEntry
  @State private var audioURL: URL?
  @State private var repolishing = false
  @State private var selectedStyleID: String

  init(entry: CoreHistoryEntry, controller: AppController, router: AppRouter, dialogAPI: DialogAPI) {
    self.entry = entry
    self.controller = controller
    self.router = router
    self.dialogAPI = dialogAPI
    _currentEntry = State(initialValue: entry)
    _selectedStyleID = State(initialValue: entry.stylePackId ?? controller.library.styles.first?.id ?? "builtin.raw")
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 16) {
        metaCard
        textSection(title: "处理结果", text: currentEntry.displayText)
        if !currentEntry.originalText.isEmpty && currentEntry.originalText != currentEntry.displayText {
          textSection(title: "识别原文", text: currentEntry.originalText)
        }
        if currentEntry.hasAudioRecording == true {
          audioCard
        }
        if controller.library.canPolish && !controller.library.styles.isEmpty {
          repolishCard
        }
        deleteButton
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges([.top, .bottom])
    .navigationTitle("记录详情")
    .navigationBarTitleDisplayMode(.inline)
    .task {
      if let fresh = try? await controller.library.detail(entry.id) {
        currentEntry = fresh
      }
      if currentEntry.hasAudioRecording == true {
        audioURL = try? await controller.library.audioURL(entry.id)
      }
    }
    .onDisappear {
      player.stop()
    }
  }

  private var metaCard: some View {
    HStack {
      VStack(alignment: .leading, spacing: 4) {
        Text(currentEntry.statusTitle)
          .font(.subheadline.weight(.semibold))
          .foregroundStyle(currentEntry.errorCode == nil ? AppDesign.success : .orange)
        if let date = currentEntry.date {
          Text(date.formatted(date: .abbreviated, time: .shortened))
            .font(.caption)
            .foregroundStyle(AppDesign.inkSecondary)
        }
      }
      Spacer()
      if let ms = currentEntry.durationMs, ms > 0 {
        Text(HistoryFormatting.duration(ms))
          .font(.subheadline.weight(.medium).monospacedDigit())
          .foregroundStyle(AppDesign.inkSecondary)
      }
    }
    .flatCard(padding: 14)
  }

  private func textSection(title: String, text: String) -> some View {
    VStack(alignment: .leading, spacing: 10) {
      HStack {
        Text(title)
          .font(.footnote.weight(.semibold))
          .foregroundStyle(AppDesign.inkSecondary)
        Spacer()
        Button {
          UIPasteboard.general.string = text
          AppHaptics.selection()
          dialogAPI.showToast("已复制\(title)", tone: .success)
        } label: {
          Label("复制", systemImage: "doc.on.doc")
            .font(.caption.weight(.semibold))
            .foregroundStyle(AppDesign.accent)
        }
        .buttonStyle(.plain)
      }

      Text(text.isEmpty ? "（无内容）" : text)
        .font(.body)
        .foregroundStyle(AppDesign.ink)
        .textSelection(.enabled)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
    .flatCard()
  }

  private var audioCard: some View {
    VStack(alignment: .leading, spacing: 12) {
      Text("录音")
        .font(.footnote.weight(.semibold))
        .foregroundStyle(AppDesign.inkSecondary)

      HStack(spacing: 12) {
        Button {
          guard let audioURL else { return }
          player.togglePlay(url: audioURL)
        } label: {
          HStack(spacing: 8) {
            Image(systemName: player.isPlaying ? "stop.fill" : "play.fill")
            Text(player.isPlaying ? "停止播放" : "播放录音")
              .font(.subheadline.weight(.semibold))
          }
          .foregroundStyle(.white)
          .padding(.horizontal, 16)
          .frame(height: 40)
          .background(Capsule().fill(audioURL == nil ? AppDesign.inkTertiary : AppDesign.accent))
        }
        .buttonStyle(.plain)
        .disabled(audioURL == nil)

        if player.isPlaying && player.duration > 0 {
          ProgressView(value: player.currentTime, total: player.duration)
            .tint(AppDesign.accent)
        }

        Spacer()

        if let audioURL {
          ShareLink(item: audioURL) {
            Label("导出", systemImage: "square.and.arrow.up")
              .font(.subheadline.weight(.medium))
              .foregroundStyle(AppDesign.accent)
          }
        }
      }

      if let err = player.error {
        Text(err)
          .font(.caption)
          .foregroundStyle(AppDesign.danger)
      }
    }
    .flatCard()
  }

  private var repolishCard: some View {
    VStack(alignment: .leading, spacing: 12) {
      Text("重新润色")
        .font(.footnote.weight(.semibold))
        .foregroundStyle(AppDesign.inkSecondary)

      HStack(spacing: 12) {
        Picker("风格", selection: $selectedStyleID) {
          ForEach(controller.library.styles) { style in
            Text(style.name).tag(style.id)
          }
        }
        .pickerStyle(.menu)

        Spacer()

        Button {
          repolish()
        } label: {
          if repolishing {
            ProgressView().controlSize(.small)
          } else {
            Text("重新润色")
              .font(.subheadline.weight(.semibold))
              .foregroundStyle(.white)
              .padding(.horizontal, 14)
              .frame(height: 36)
              .background(Capsule().fill(AppDesign.accent))
          }
        }
        .buttonStyle(.plain)
        .disabled(repolishing)
      }
    }
    .flatCard()
  }

  private var deleteButton: some View {
    Button(role: .destructive) {
      dialogAPI.confirm(
        title: "删除此条记录",
        message: "关联录音也将被移除。",
        confirmTitle: "删除记录",
        destructive: true
      ) {
        Task {
          let ok = await controller.library.deleteHistoryEntries([currentEntry.id])
          if ok {
            dialogAPI.showToast("已删除记录", tone: .success)
            router.pop()
          }
        }
      }
    } label: {
      Text("删除记录")
        .font(.subheadline.weight(.semibold))
        .foregroundStyle(AppDesign.danger)
        .frame(maxWidth: .infinity)
        .frame(height: 48)
        .background(
          RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous)
            .fill(AppDesign.surface)
        )
        .overlay(
          RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous)
            .strokeBorder(AppDesign.cardBorder, lineWidth: 0.5)
        )
    }
    .buttonStyle(.plain)
  }

  private func repolish() {
    repolishing = true
    Task {
      defer { repolishing = false }
      do {
        _ = try await controller.library.repolish(currentEntry.id, style: selectedStyleID)
        if let fresh = try? await controller.library.detail(currentEntry.id) {
          currentEntry = fresh
        }
        await controller.library.refresh()
        dialogAPI.showToast("已完成重新润色", tone: .success)
      } catch {
        dialogAPI.showToast(error.localizedDescription, tone: .error)
      }
    }
  }
}
