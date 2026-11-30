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

private enum HistoryChipFormatter {
  static let monthDay: DateFormatter = {
    let f = DateFormatter()
    f.dateFormat = "M/d"
    return f
  }()
}

struct HistoryView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var library: ProductLibrary
  var onSearchActiveChanged: (Bool) -> Void = { _ in }
  var onDetailActiveChanged: (Bool) -> Void = { _ in }

  @ObservedObject private var dialogAPI = DialogAPI.shared
  @ObservedObject private var peelCoordinator = PeelDeleteCoordinator.shared
  @StateObject private var loadGate = DelayedLoadingGate()
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.colorScheme) private var colorScheme
  @Namespace private var historyZoomNS
  @State private var query = ""
  @State private var searchOpen = false
  @State private var datePreset: HistoryDatePreset = .all
  @State private var startDate = Calendar.current.date(byAdding: .day, value: -6, to: Date()) ?? Date()
  @State private var endDate = Date()
  @State private var selectedDetailItem: CoreHistoryEntry?
  @State private var cardFrames: [String: CGRect] = [:]
  @State private var peelingCardIDs: Set<String> = []

  private var locked: Bool { library.busy || controller.snapshot.phase.isBusy }
  private var isInitialLoading: Bool { !library.hasLoaded && library.error == nil }

  private var baseEntries: [CoreHistoryEntry] {
    let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
    let raw = trimmed.isEmpty ? library.history : (library.historyQuery == query ? library.historyResults : [])
    return raw.filter { !dialogAPI.isOptimisticallyDeleted("hist-\($0.id)") }
  }

  private var entries: [CoreHistoryEntry] {
    let calendar = Calendar.current
    let now = Date()
    let todayStart = calendar.startOfDay(for: now)
    switch datePreset {
    case .all:
      return baseEntries
    case .today:
      let tomorrow = calendar.date(byAdding: .day, value: 1, to: todayStart) ?? now
      return baseEntries.filter { $0.date.map { $0 >= todayStart && $0 < tomorrow } ?? false }
    case .last7Days:
      let start = calendar.date(byAdding: .day, value: -6, to: todayStart) ?? todayStart
      return baseEntries.filter { $0.date.map { $0 >= start } ?? false }
    case .last30Days:
      let start = calendar.date(byAdding: .day, value: -29, to: todayStart) ?? todayStart
      return baseEntries.filter { $0.date.map { $0 >= start } ?? false }
    case .custom:
      let start = calendar.startOfDay(for: min(startDate, endDate))
      let end = calendar.date(byAdding: .day, value: 1, to: calendar.startOfDay(for: max(startDate, endDate))) ?? endDate
      return baseEntries.filter { $0.date.map { $0 >= start && $0 < end } ?? false }
    }
  }

  private var visiblePending: [InsertionRequest] {
    controller.pending.filter { !dialogAPI.isOptimisticallyDeleted("pending-\($0.id.uuidString)") }
  }

  private var dateChipLabel: String {
    switch datePreset {
    case .all: return ""
    case .today: return "今天"
    case .last7Days: return "近 7 天"
    case .last30Days: return "近 30 天"
    case .custom:
      let f = HistoryChipFormatter.monthDay
      return "\(f.string(from: min(startDate, endDate))) – \(f.string(from: max(startDate, endDate)))"
    }
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 14) {
        if datePreset != .all {
          activeDateChip
            .transition(.scale(scale: 0.94).combined(with: .opacity))
        }

        pendingSection

        if library.error != nil && library.hasLoaded {
          EmptyState(
            illustration: .alert,
            size: .card,
            title: "无法载入历史",
            actionTitle: "重试",
            retrying: library.loading
          ) {
            Task { await library.refresh() }
          }
          .productCard(padding: 4)
        }

        if !library.hasLoaded && library.error != nil {
          EmptyState(
            illustration: .alert,
            size: .page,
            title: "无法载入历史",
            message: "本地记录与录音未受影响，请重试。",
            actionTitle: "重试",
            actionSecondary: true,
            retrying: library.loading
          ) {
            Task { await library.refresh() }
          }
        } else if !library.hasLoaded {
          if loadGate.visible {
            CardSkeletonList(count: 3)
          }
        } else if library.history.filter({ !dialogAPI.isOptimisticallyDeleted("hist-\($0.id)") }).isEmpty && query.isEmpty && datePreset == .all {
          EmptyState(
            illustration: .history,
            size: .page,
            title: "暂无历史",
            message: "使用 OpenLess 键盘语音输入后，转写与录音会保存在这里。"
          )
          .padding(.top, 16)
        } else {
          if library.historySearchError != nil && !query.isEmpty {
            EmptyState(
              illustration: .alert,
              size: .card,
              title: "搜索暂时无法完成",
              actionTitle: "重试",
              retrying: library.historySearching
            ) {
              Task { await library.searchHistory(query) }
            }
            .productCard(padding: 4)
          }
          let trimmedSearch = query.trimmingCharacters(in: .whitespacesAndNewlines)
          let searchSettled = trimmedSearch.isEmpty
            || (library.historyQuery == query && !library.historySearching && library.historySearchError == nil)
          if entries.isEmpty && (!trimmedSearch.isEmpty || datePreset != .all) && searchSettled {
            if !trimmedSearch.isEmpty {
              EmptyState(
                illustration: .search,
                size: .page,
                title: String(format: controller.interfacePreferences.localizer.text("没有匹配“%@”的记录"), trimmedSearch),
                titleVerbatim: true,
                message: "可检查关键词或放宽日期范围。",
                actionTitle: "清空搜索",
                actionSecondary: true,
                secondaryActionTitle: datePreset != .all ? "清除筛选" : nil,
                announceNoResults: true,
                action: { query = "" },
                secondaryAction: datePreset != .all ? {
                  withAnimation(ProductMotion.resolve(ProductMotion.exit, reduce: reduceMotion)) {
                    datePreset = .all
                  }
                } : nil
              )
            } else {
              EmptyState(
                illustration: .search,
                size: .page,
                title: "所选日期内暂无记录",
                message: "切换时间范围可查看全部记录。",
                actionTitle: "清除筛选",
                actionSecondary: true,
                announceNoResults: true
              ) {
                withAnimation(ProductMotion.resolve(ProductMotion.exit, reduce: reduceMotion)) {
                  datePreset = .all
                }
              }
            }
          }
          LazyVStack(spacing: 12) {
            ForEach(Array(entries.enumerated()), id: \.element.id) { idx, item in
              HistoryCardRow(
                item: item,
                hiddenForLift: dialogAPI.liftedHiddenCardID == "hist-\(item.id)" || peelingCardIDs.contains(item.id),
                onTap: { openDetail(item) },
                onLongPress: { rect in
                  cardFrames[item.id] = rect
                  presentLongPressMenu(for: item, rect: rect, index: idx)
                },
                onFrameUpdated: { rect in cardFrames[item.id] = rect }
              )
              .peelNeighborReaction(coordinator: peelCoordinator, scope: "history", itemIndex: idx)
              .matchedCardSource(id: "hist-\(item.id)", in: historyZoomNS)
              .transition(.peelDeparture(reduceMotion: reduceMotion))
              .accessibilityIdentifier("historyEntry-\(item.id)")
            }
          }
          .animation(library.hasLoaded ? ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion) : nil, value: entries.map(\.id))
        }
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.top, 8)
      .padding(.bottom, 20)
    }
    .scrollDismissesKeyboard(.interactively)
    .refreshable { await library.refresh() }
    .overlay {
      PeelMetalOverlayView(coordinator: peelCoordinator, scope: "history")
        .ignoresSafeArea()
        .allowsHitTesting(false)
    }
    .onChange(of: isInitialLoading) { loading in
      loadGate.update(loading: loading)
    }
    .onAppear {
      loadGate.update(loading: isInitialLoading)
    }
    .safeAreaInset(edge: .bottom, spacing: 0) {
      FloatingBottomSearchBar(
        text: $query,
        isOpen: $searchOpen,
        placeholder: "搜索历史",
        searchIdentifier: "historySearchField",
        buttonIdentifier: "historySearchToggle",
        onKeyboardEditingChanged: { onSearchActiveChanged($0) },
        hapticsEnabled: controller.preferences.haptics
      )
    }
    .background(AppDesign.canvas)
    .background(
      NavigationRootObserver {
        if selectedDetailItem != nil {
          selectedDetailItem = nil
        }
        onDetailActiveChanged(false)
      }
      .frame(width: 0, height: 0)
    )
    .navigationTitle("历史")
    .navigationBarTitleDisplayMode(.large)
    .toolbar {
      ToolbarItem(placement: .topBarTrailing) {
        PhotosLiquidGlassMenuButton(
          icon: .more,
          label: "历史管理",
          identifier: "historyActions",
          insideToolbar: true,
          items: [
            DialogAPI.MenuItem(
              title: "按日期筛选",
              icon: .calendar,
              selected: datePreset != .all
            ) {
              openDateFilterSheet()
            },
            DialogAPI.MenuItem(
              title: "清空历史",
              icon: .trash,
              destructive: true,
              disabled: library.history.isEmpty || locked,
              dividerBefore: true
            ) {
              confirmClearHistory()
            },
          ]
        )
      }
    }
    .navigationDestinationCompat(item: $selectedDetailItem) { item in
      HistoryDetailView(
        summary: item,
        library: library,
        controller: controller,
        onRequestDelete: {
          selectedDetailItem = nil
          confirmDeleteEntry(item)
        }
      )
      .cardZoomNavigationTransition(sourceID: "hist-\(item.id)", in: historyZoomNS)
      .onAppear { onDetailActiveChanged(true) }
      .onDisappear {
        if selectedDetailItem?.id == item.id {
          selectedDetailItem = nil
        }
        onDetailActiveChanged(false)
      }
    }
    .onChange(of: selectedDetailItem != nil) { open in onDetailActiveChanged(open) }
    .onDisappear {
      onSearchActiveChanged(false)
      if selectedDetailItem == nil { onDetailActiveChanged(false) }
    }
    .task(id: query) {
      do { try await Task.sleep(for: .milliseconds(250)); try Task.checkCancellation() }
      catch { return }
      if !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
        await library.searchHistory(query)
      }
    }
    .onChange(of: library.history.map(\.id)) { _ in
      if !query.isEmpty { Task { await library.searchHistory(query) } }
    }
    .onAppear {
      if selectedDetailItem == nil { onDetailActiveChanged(false) }
      controller.refreshHistory()
    }
  }

  private var activeDateChip: some View {
    HStack(spacing: 6) {
      KubaiIconView(.calendar, size: 14, strokeWidth: 1.85, color: AppDesign.accent)
      Text(LocalizedStringKey(dateChipLabel))
        .font(.footnote.weight(.medium))
        .foregroundStyle(AppDesign.accent)
      Button {
        InterfaceFeedback.selectionChanged(enabled: controller.preferences.haptics)
        withAnimation(ProductMotion.resolve(ProductMotion.exit, reduce: reduceMotion)) {
          datePreset = .all
        }
      } label: {
        KubaiIconView(.xmark, size: 11, strokeWidth: 2.3, color: AppDesign.accent)
          .frame(width: 22, height: 22)
          .background(AppDesign.accent.opacity(0.14), in: Circle())
      }
      .buttonStyle(.plain)
      .accessibilityLabel("清除日期筛选")
    }
    .padding(.leading, 12)
    .padding(.trailing, 6)
    .padding(.vertical, 6)
    .background(AppDesign.accentSoft, in: Capsule())
    .accessibilityIdentifier("historyDateChip")
  }

  @ViewBuilder
  private var pendingSection: some View {
    if !visiblePending.isEmpty && query.isEmpty && datePreset == .all {
      VStack(alignment: .leading, spacing: 10) {
        Text("待确认文字")
          .font(.headline)
          .padding(.top, 4)
        ForEach(visiblePending, id: \.id) { item in
          let pid = "pending-\(item.id.uuidString)"
          VStack(alignment: .leading, spacing: 12) {
            Text(item.text)
              .font(.body)
              .lineSpacing(5)
              .textSelection(.enabled)
            Text(item.state == .uncertain ? "写入结果不确定，请检查原输入框。" : "原输入目标已改变。")
              .font(.caption)
              .foregroundStyle(AppDesign.ink2)
            HStack {
              Button("复制") {
                UIPasteboard.general.string = item.text
                InterfaceFeedback.success(enabled: controller.preferences.haptics)
                dialogAPI.showTransientNotice("已复制")
              }
              .font(.footnote.weight(.medium))
              .foregroundStyle(AppDesign.accent)
              Spacer()
              Button("移除", role: .destructive) {
                confirmDismissPending(item, pid: pid)
              }
              .font(.footnote.weight(.medium))
            }
          }
          .productCard()
          .transition(.peelDeparture(reduceMotion: reduceMotion))
        }
      }
    }
  }

  private func openDateFilterSheet() {
    dialogAPI.sheet("history.dateFilter") {
      HistoryDateFilterSheet(
        preset: $datePreset,
        startDate: $startDate,
        endDate: $endDate,
        hapticsEnabled: controller.preferences.haptics
      )
    }
  }

  private func openDetail(_ item: CoreHistoryEntry) {
    searchOpen = false
    selectedDetailItem = item
  }

  private func presentLongPressMenu(for item: CoreHistoryEntry, rect: CGRect, index: Int) {
    InterfaceFeedback.cardLifted(enabled: controller.preferences.haptics)
    dialogAPI.presentLiftedContext(
      "history.contextMenu",
      cardID: "hist-\(item.id)",
      sourceRect: rect,
      items: [
        DialogAPI.MenuItem(title: "查看详情", icon: .info) {
          openDetail(item)
        },
        DialogAPI.MenuItem(title: "复制", icon: .copy) {
          UIPasteboard.general.string = item.displayText
          InterfaceFeedback.success(enabled: controller.preferences.haptics)
          dialogAPI.showTransientNotice("已复制")
        },
        DialogAPI.MenuItem(
          title: "重新润色",
          icon: .wand,
          disabled: !library.canPolish || item.rawTranscript.isEmpty || locked
        ) {
          openDetail(item)
        },
        DialogAPI.MenuItem(
          title: "删除记录",
          icon: .trash,
          destructive: true,
          disabled: locked,
          dividerBefore: true
        ) {
          confirmDeleteEntry(item, rect: rect, index: index)
        },
      ]
    ) {
      HistoryCardContent(item: item)
    }
  }

  private func confirmDeleteEntry(_ item: CoreHistoryEntry, rect: CGRect? = nil, index: Int? = nil) {
    Task { @MainActor in
      let confirmed = await dialogAPI.confirm(
        "history.delete",
        title: "删除这条记录及其录音？",
        message: "删除后可在撤销条短暂恢复。",
        confirmTitle: "删除",
        destructive: true
      )
      guard confirmed else { return }
      let frame = rect ?? cardFrames[item.id] ?? .zero
      let idx = index ?? entries.firstIndex(where: { $0.id == item.id }) ?? 0
      let startedPeel = peelCoordinator.triggerPeel(
        itemID: "hist-\(item.id)",
        scope: "history",
        itemIndex: idx,
        frameInOverlay: frame,
        cornerRadius: AppDesign.Radius.card,
        backTint: AppDesign.accent,
        colorScheme: colorScheme,
        reduceMotion: reduceMotion,
        cardSnapshotView: HistoryCardContent(item: item)
      )
      if startedPeel {
        peelingCardIDs.insert(item.id)
        dialogAPI.scheduleUndoableDeletion(
          ids: [],
          message: "已删除记录",
          onRollback: {
            peelingCardIDs.remove(item.id)
            peelCoordinator.cancel(itemIDs: ["hist-\(item.id)"])
          }
        ) {
          await library.mutate(["action": "deleteHistory", "id": item.id])
        }
        try? await Task.sleep(for: PeelDeleteCoordinator.gapCloseDelay)
        guard peelingCardIDs.contains(item.id) else { return }
        peelingCardIDs.remove(item.id)
        withAnimation(PeelDeleteCoordinator.gapCloseSpring) {
          dialogAPI.markOptimisticallyDeleted("hist-\(item.id)")
        }
      } else {
        withAnimation(ProductMotion.easeOut(PeelDeleteCoordinator.fallbackFadeDuration)) {
          dialogAPI.scheduleUndoableDeletion(
            ids: ["hist-\(item.id)"],
            message: "已删除记录"
          ) {
            await library.mutate(["action": "deleteHistory", "id": item.id])
          }
        }
      }
    }
  }

  private func confirmClearHistory() {
    Task { @MainActor in
      let confirmed = await dialogAPI.confirm(
        "history.clear",
        title: "清空历史？",
        message: "将同时删除本地录音，删除后可在撤销条短暂恢复。",
        confirmTitle: "清空历史",
        destructive: true
      )
      guard confirmed else { return }
      let targetEntryIDs = library.history.map(\.id)
      guard !targetEntryIDs.isEmpty else { return }
      let optimisticIDs = targetEntryIDs.map { "hist-\($0)" }
      withAnimation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion)) {
        dialogAPI.scheduleUndoableDeletion(
          ids: optimisticIDs,
          message: "已清空历史"
        ) {
          await library.deleteHistoryEntries(targetEntryIDs)
        }
      }
    }
  }

  private func confirmDismissPending(_ item: InsertionRequest, pid: String) {
    Task { @MainActor in
      let confirmed = await dialogAPI.confirm(
        "history.dismissPending",
        title: "移除待确认文字？",
        message: "移除后可在撤销条恢复。",
        confirmTitle: "移除",
        destructive: true
      )
      guard confirmed else { return }
      withAnimation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion)) {
        dialogAPI.scheduleUndoableDeletion(
          ids: [pid],
          message: "已移除待确认文字"
        ) {
          controller.discardPending(item.id)
          return true
        }
      }
    }
  }
}

private struct HistoryCardContent: View {
  let item: CoreHistoryEntry

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      HStack(alignment: .firstTextBaseline) {
        Group {
          if let date = item.date {
            Text(verbatim: date.formatted(date: .abbreviated, time: .shortened))
          } else {
            Text("时间未知")
          }
        }
        .font(.caption)
        .monospacedDigit()
        .foregroundStyle(AppDesign.ink2)
        Spacer(minLength: 8)
        if let duration = item.durationMs {
          Text(HistoryFormatting.duration(duration))
            .font(.caption)
            .monospacedDigit()
            .foregroundStyle(AppDesign.ink2)
        }
      }
      Group {
        if item.displayText.isEmpty {
          Text("暂无文字")
        } else {
          Text(verbatim: item.displayText)
        }
      }
      .font(.body)
      .lineSpacing(4)
      .lineLimit(3)
      .foregroundStyle(.primary)
      .multilineTextAlignment(.leading)
      .frame(maxWidth: .infinity, alignment: .leading)
      if item.errorCode != nil {
        HStack(spacing: 5) {
          KubaiIconView(.alert, size: 13, strokeWidth: 1.9, color: AppDesign.danger)
          Text(LocalizedStringKey(item.statusTitle))
            .font(.caption)
            .foregroundStyle(AppDesign.danger)
        }
      }
    }
    .productCard()
  }
}

private struct HistoryCardRow: View {
  let item: CoreHistoryEntry
  let hiddenForLift: Bool
  let onTap: () -> Void
  let onLongPress: (CGRect) -> Void
  var onFrameUpdated: ((CGRect) -> Void)? = nil

  @State private var frameBox = ViewFrameBox()

  var body: some View {
    HistoryCardContent(item: item)
      .opacity(hiddenForLift ? 0 : 1)
      .contentShape(RoundedRectangle(cornerRadius: AppDesign.Radius.card, style: .continuous))
      .background(FrameCaptureAnchor(box: frameBox))
      .onTapGesture { onTap() }
      .onLongPressGesture(minimumDuration: 0.36) {
        let rect = frameBox.globalFrame
        onFrameUpdated?(rect)
        onLongPress(rect)
      }
  }
}

/// Native NavigationStack sheet fixing cramped header, inactive Reset & inconsistent dividers (#19).
private struct HistoryDateFilterSheet: View {
  @Binding var preset: HistoryDatePreset
  @Binding var startDate: Date
  @Binding var endDate: Date
  let hapticsEnabled: Bool
  @Environment(\.dismiss) private var dismiss
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var draftPreset: HistoryDatePreset = .all
  @State private var draftStart = Date()
  @State private var draftEnd = Date()

  var body: some View {
    NavigationStack {
      ScrollView {
        VStack(alignment: .leading, spacing: 16) {
          VStack(spacing: 0) {
            ForEach(Array(HistoryDatePreset.allCases.enumerated()), id: \.element.id) { index, option in
              if index > 0 { Divider().padding(.leading, 16) }
              Button {
                InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
                withAnimation(ProductMotion.resolve(ProductMotion.settle, reduce: reduceMotion)) {
                  draftPreset = option
                }
              } label: {
                HStack {
                  Text(LocalizedStringKey(option.title))
                    .font(.body)
                    .foregroundStyle(.primary)
                  Spacer()
                  if draftPreset == option {
                    KubaiIconView(.check, size: 16, strokeWidth: 2.3, color: AppDesign.accent)
                  }
                }
                .padding(.horizontal, 16)
                .frame(minHeight: AppDesign.rowMinHeight)
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
            }
          }
          .groupedInsetCard()

          if draftPreset == .custom {
            VStack(spacing: 0) {
              DatePicker("开始", selection: $draftStart, displayedComponents: .date)
                .padding(.horizontal, 16)
                .frame(minHeight: AppDesign.rowMinHeight)
              Divider().padding(.leading, 16)
              DatePicker("结束", selection: $draftEnd, displayedComponents: .date)
                .padding(.horizontal, 16)
                .frame(minHeight: AppDesign.rowMinHeight)
            }
            .font(.body)
            .groupedInsetCard()
            .transition(.opacity.combined(with: .move(edge: .top)))
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 12)
        .padding(.bottom, 24)
      }
      .background(AppDesign.canvas)
      .navigationTitle("按日期筛选")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .topBarLeading) {
          Button("重置") {
            InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
            draftPreset = .all
          }
          .foregroundStyle(draftPreset == .all ? AppDesign.ink3 : AppDesign.accent)
          .disabled(draftPreset == .all)
        }
        ToolbarItem(placement: .topBarTrailing) {
          Button("应用") {
            InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
            preset = draftPreset
            startDate = draftStart
            endDate = draftEnd
            dismiss()
          }
          .fontWeight(.semibold)
          .buttonStyle(.borderedProminent)
          .tint(AppDesign.accent)
        }
      }
    }
    .onAppear {
      draftPreset = preset
      draftStart = startDate
      draftEnd = endDate
    }
    .presentationDetents(draftPreset == .custom ? [.height(520), .large] : [.height(370), .medium])
    .presentationDragIndicator(.visible)
  }
}

/// Card-expanded fullscreen detail page with top-right 44pt close button + native swipe/pull-down zoom return (#3, #16).
struct HistoryDetailView: View {
  let summary: CoreHistoryEntry
  @ObservedObject var library: ProductLibrary
  @ObservedObject var controller: AppController
  var onRequestDelete: (() -> Void)? = nil

  @ObservedObject private var dialogAPI = DialogAPI.shared
  @StateObject private var player = HistoryAudioPlayer()
  @StateObject private var detailLoadGate = DelayedLoadingGate()
  @Environment(\.dismiss) private var dismiss
  @State private var entry: CoreHistoryEntry?
  @State private var audioURL: URL?
  @State private var failure: String?
  @State private var loadingDetail = false
  @State private var repolished: String?
  @State private var repolishing = false
  @State private var repolishError: String?
  @State private var chosenStyle = ""
  @State private var chosenStyleObj: LibraryStyle?
  @State private var rewriteTask: Task<Void, Never>?

  private var locked: Bool { library.busy || controller.snapshot.phase.isBusy }

  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassCardExpandNavBar(title: "记录详情") {
        dismiss()
      }

      ScrollView {
        VStack(alignment: .leading, spacing: 16) {
          if let entry {
            VStack(alignment: .leading, spacing: 4) {
              Text(LocalizedStringKey(entry.statusTitle))
                .font(.subheadline.weight(.semibold))
              HStack(spacing: 6) {
                if let date = entry.date {
                  Text(verbatim: date.formatted(date: .abbreviated, time: .shortened))
                } else {
                  Text("时间未知")
                }
                if let duration = entry.durationMs {
                  Text("·")
                  Text(HistoryFormatting.duration(duration))
                }
              }
              .font(.caption)
              .monospacedDigit()
              .foregroundStyle(AppDesign.ink2)
            }

            if !entry.finalText.isEmpty {
              textCard("处理结果", text: entry.finalText, id: "historyFinalText", muted: false)
            }
            if !entry.originalText.isEmpty {
              textCard("识别原文", text: entry.originalText, id: "historyOriginalText", muted: true)
            }
            if entry.finalText.isEmpty && entry.originalText.isEmpty {
              EmptyState(size: .row, title: "本次未识别到文字")
                .groupedInsetCard()
            }

            if let audioURL {
              VStack(alignment: .leading, spacing: 12) {
                Text("录音").font(.subheadline.weight(.semibold))
                HStack(spacing: 20) {
                  Button {
                    player.toggle(audioURL)
                  } label: {
                    HStack(spacing: 6) {
                      KubaiIconView(player.playing ? .stop : .play, size: 15, color: AppDesign.accent)
                      Text(player.playing ? "停止播放" : "播放录音")
                        .font(.subheadline.weight(.medium))
                        .foregroundStyle(AppDesign.accent)
                    }
                  }
                  .disabled(locked)
                  .accessibilityIdentifier("historyPlayAudio")

                  if entry.canExportAudio {
                    ShareLink(item: audioURL) {
                      HStack(spacing: 6) {
                        KubaiIconView(.share, size: 15, color: AppDesign.accent)
                        Text("导出录音")
                          .font(.subheadline.weight(.medium))
                          .foregroundStyle(AppDesign.accent)
                      }
                    }
                    .disabled(locked)
                    .accessibilityIdentifier("historyExportAudio")
                  }
                }
                if player.error != nil {
                  Text("录音暂时无法播放。").font(.footnote).foregroundStyle(AppDesign.ink2)
                }
              }
              .frame(maxWidth: .infinity, alignment: .leading)
              .productCard()
            }

            if !entry.rawTranscript.isEmpty {
              VStack(alignment: .leading, spacing: 10) {
                Menu {
                  ForEach(library.styles) { style in
                    Button(style.name) { repolish(entry, style: style) }
                  }
                } label: {
                  HStack(spacing: 8) {
                    KubaiIconView(.wand, size: 16, strokeWidth: 1.9, color: AppDesign.accent)
                    Text(library.busy ? "正在重新润色…" : "重新润色")
                      .font(.subheadline.weight(.medium))
                      .foregroundStyle(AppDesign.accent)
                    Spacer()
                    if library.busy { ProgressView().controlSize(.small) }
                  }
                }
                .disabled(!library.canPolish || locked)
                .accessibilityIdentifier("historyRepolish")

                if !library.canPolish {
                  Text("添加文字模型后可重新润色。")
                    .font(.footnote)
                    .foregroundStyle(AppDesign.ink2)
                }
              }
              .frame(maxWidth: .infinity, alignment: .leading)
              .productCard()
            }

            if repolishing || repolished != nil || repolishError != nil {
              VStack(alignment: .leading, spacing: 12) {
                HStack(spacing: 8) {
                  Text(controller.interfacePreferences.localizer.repolishStyle(chosenStyle))
                    .font(.subheadline.weight(.semibold))
                  Spacer()
                  if repolishing {
                    Button("停止") {
                      rewriteTask?.cancel()
                      repolishing = false
                    }
                    .font(.footnote.weight(.medium))
                    .foregroundStyle(AppDesign.ink2)
                    .lineLimit(1)
                    .fixedSize(horizontal: true, vertical: false)
                  } else if let repolished {
                    if let styleObj = chosenStyleObj {
                      Button("重试") { repolish(entry, style: styleObj) }
                        .font(.footnote.weight(.medium))
                        .foregroundStyle(AppDesign.ink2)
                        .lineLimit(1)
                        .fixedSize(horizontal: true, vertical: false)
                    }
                    Button {
                      UIPasteboard.general.string = repolished
                      InterfaceFeedback.success(enabled: controller.preferences.haptics)
                      dialogAPI.showTransientNotice("已复制")
                    } label: {
                      HStack(spacing: 4) {
                        KubaiIconView(.copy, size: 13, strokeWidth: 1.9, color: AppDesign.accent)
                        Text("复制").font(.footnote.weight(.medium)).foregroundStyle(AppDesign.accent)
                      }
                    }
                  }
                }

                if repolishing {
                  VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 8) {
                      KubaiIconView(.check, size: 13, strokeWidth: 2.3, color: AppDesign.success)
                      Text("已读取原文")
                        .font(.footnote)
                        .foregroundStyle(AppDesign.ink2)
                    }
                    HStack(spacing: 8) {
                      TurningRefreshIcon(spinning: true, size: 13, color: AppDesign.accent)
                      Text("正在生成润色结果…")
                        .font(.footnote.weight(.medium))
                        .foregroundStyle(.primary)
                    }
                  }
                  .frame(maxWidth: .infinity, minHeight: 56, alignment: .topLeading)
                } else if let repolished {
                  Text(repolished)
                    .font(.body)
                    .lineSpacing(6)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .transition(.opacity)
                    .accessibilityIdentifier("historyRepolishedText")
                } else if repolishError != nil {
                  EmptyState(
                    illustration: .alert,
                    size: .card,
                    title: "润色暂时无法完成",
                    actionTitle: "重试"
                  ) {
                    if let styleObj = chosenStyleObj {
                      repolish(entry, style: styleObj)
                    }
                  }
                }
              }
              .frame(maxWidth: .infinity, minHeight: 112, alignment: .topLeading)
              .productCard()
            }

            Button(role: .destructive) {
              player.stop()
              if let onRequestDelete {
                onRequestDelete()
              } else {
                let targetSummary = summary
                let targetLibrary = library
                dismiss()
                Task { @MainActor in
                  let confirmed = await DialogAPI.shared.confirm(
                    "history.delete",
                    title: "删除这条记录及其录音？",
                    message: "删除后可在撤销条短暂恢复。",
                    confirmTitle: "删除",
                    destructive: true
                  )
                  guard confirmed else { return }
                  DialogAPI.shared.scheduleUndoableDeletion(
                    ids: ["hist-\(targetSummary.id)"],
                    message: "已删除记录"
                  ) {
                    await targetLibrary.mutate(["action": "deleteHistory", "id": targetSummary.id])
                  }
                }
              }
            } label: {
              Text("删除记录")
                .font(.body.weight(.medium))
                .foregroundStyle(AppDesign.danger)
                .frame(maxWidth: .infinity, minHeight: AppDesign.rowMinHeight, alignment: .leading)
                .padding(.horizontal, 16)
            }
            .groupedInsetCard()
            .disabled(locked)
            .accessibilityIdentifier("historyDelete")
          } else if failure != nil {
            EmptyState(
              illustration: .alert,
              size: .page,
              title: "无法载入记录详情",
              message: "原记录未丢失，请重试读取。",
              actionTitle: "重试",
              actionSecondary: true,
              retrying: loadingDetail
            ) {
              Task { await loadDetail() }
            }
          } else if detailLoadGate.visible {
            DetailSkeletonView()
          }
          if entry != nil && failure != nil {
            EmptyState(
              illustration: .alert,
              size: .card,
              title: "录音暂时无法读取",
              actionTitle: "重试",
              retrying: loadingDetail
            ) {
              Task { await loadDetail() }
            }
            .productCard(padding: 4)
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 8)
        .padding(.bottom, 32)
      }
    }
    .background(AppDesign.canvas)
    .navigationBarBackButtonHidden(true)
    .toolbar(.hidden, for: .navigationBar)
    .task { await loadDetail() }
    .onChange(of: controller.snapshot.phase) { phase in if phase.isBusy { player.stop() } }
    .onDisappear { player.stop(); rewriteTask?.cancel() }
  }

  private func loadDetail() async {
    failure = nil
    loadingDetail = true
    detailLoadGate.update(loading: entry == nil)
    defer {
      loadingDetail = false
      detailLoadGate.update(loading: false)
    }
    do {
      entry = try await library.detail(summary.id)
      if entry?.hasAudioRecording == true {
        do { audioURL = try await library.audioURL(summary.id) }
        catch { failure = "录音文件不存在或不可读取，文字操作仍然可用。" }
      }
    } catch is CancellationError {} catch { failure = error.localizedDescription }
  }

  private func textCard(_ title: String, text: String, id: String, muted: Bool) -> some View {
    VStack(alignment: .leading, spacing: 12) {
      HStack {
        Text(LocalizedStringKey(title)).font(.subheadline.weight(.semibold))
        Spacer()
        Button {
          UIPasteboard.general.string = text
          InterfaceFeedback.success(enabled: controller.preferences.haptics)
          dialogAPI.showTransientNotice("已复制")
        } label: {
          HStack(spacing: 4) {
            KubaiIconView(.copy, size: 13, strokeWidth: 1.9, color: AppDesign.accent)
            Text("复制").font(.footnote.weight(.medium)).foregroundStyle(AppDesign.accent)
          }
        }
        .accessibilityLabel(controller.interfacePreferences.localizer.copyTitle(controller.interfacePreferences.localizer.text(title)))
        .accessibilityIdentifier(id + "Copy")
      }
      Text(text)
        .font(.body)
        .lineSpacing(6)
        .foregroundStyle(muted ? AppDesign.ink2 : Color.primary)
        .textSelection(.enabled)
        .accessibilityIdentifier(id)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
    .productCard()
  }

  private func repolish(_ entry: CoreHistoryEntry, style: LibraryStyle) {
    rewriteTask?.cancel()
    repolishError = nil
    repolished = nil
    repolishing = true
    chosenStyle = style.name
    chosenStyleObj = style
    rewriteTask = Task {
      do {
        let output = try await library.repolish(entry.id, style: style.id)
        guard !Task.isCancelled else { return }
        repolished = output
        repolishing = false
      } catch is CancellationError {
        repolishing = false
      } catch {
        repolishError = error.localizedDescription
        repolishing = false
      }
    }
  }
}
