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

struct HistoryView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var library: ProductLibrary
  var onSearchActiveChanged: (Bool) -> Void = { _ in }

  @ObservedObject private var dialogAPI = DialogAPI.shared
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var query = ""
  @State private var searchOpen = false
  @State private var datePreset: HistoryDatePreset = .all
  @State private var startDate = Calendar.current.date(byAdding: .day, value: -6, to: Date()) ?? Date()
  @State private var endDate = Date()
  @State private var scrollOffset: CGFloat = 0

  private var locked: Bool { library.busy || controller.snapshot.phase.isBusy }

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
      let formatter = DateFormatter()
      formatter.dateFormat = "M/d"
      return "\(formatter.string(from: min(startDate, endDate))) – \(formatter.string(from: max(startDate, endDate)))"
    }
  }

  var body: some View {
    ZStack(alignment: .top) {
      ScrollView {
        VStack(alignment: .leading, spacing: 14) {
          ScrollOffsetTracker(coordinateSpace: "historyScroll")

          CollapsibleLargeTitleText(title: "历史", scrollOffset: scrollOffset)
            .padding(.top, 4)

          if datePreset != .all {
            activeDateChip
              .transition(.scale(scale: 0.94).combined(with: .opacity))
          }

          pendingSection

          if library.error != nil {
            HStack(spacing: 10) {
              KubaiIconView(.alert, size: 16, strokeWidth: 1.9, color: AppDesign.ink2)
              Text("历史暂时无法载入。").font(.footnote).foregroundStyle(AppDesign.ink2)
              Spacer()
              Button("重新加载") { Task { await library.refresh() } }
                .font(.footnote.weight(.semibold))
                .foregroundStyle(AppDesign.accent)
            }
            .productCard(padding: 14)
          }

          if library.loading && !library.hasLoaded {
            ProgressView("正在读取历史…")
              .frame(maxWidth: .infinity)
              .padding(.vertical, 60)
          } else if library.history.filter({ !dialogAPI.isOptimisticallyDeleted("hist-\($0.id)") }).isEmpty && library.hasLoaded && query.isEmpty && datePreset == .all {
            EmptyState(
              illustration: .history,
              title: "暂无历史"
            )
            .padding(.top, 20)
          } else {
            if library.historySearchError != nil && !query.isEmpty {
              HStack {
                Text("搜索暂时无法完成，请重试。").font(.footnote).foregroundStyle(AppDesign.ink2)
                Spacer()
                Button("重试") { Task { await library.searchHistory(query) } }
                  .font(.footnote.weight(.semibold))
              }
              .productCard(padding: 14)
            }
            if library.historySearching {
              ProgressView()
                .frame(maxWidth: .infinity)
                .padding(.vertical, 12)
            }
            if entries.isEmpty && (!query.isEmpty || datePreset != .all) && !library.historySearching {
              EmptyState(
                illustration: .search,
                title: query.isEmpty ? "所选日期范围内暂无记录" : "没有匹配的记录",
                actionTitle: query.isEmpty ? "清除筛选" : "清空搜索",
                actionSecondary: true
              ) {
                if query.isEmpty {
                  withAnimation(ProductMotion.resolve(ProductMotion.quick, reduce: reduceMotion)) {
                    datePreset = .all
                  }
                } else {
                  query = ""
                }
              }
            }
            LazyVStack(spacing: 12) {
              ForEach(entries) { item in
                HistoryCardRow(
                  item: item,
                  hiddenForLift: dialogAPI.liftedHiddenCardID == "hist-\(item.id)",
                  onTap: { openDetail(item) },
                  onLongPress: { rect in presentLongPressMenu(for: item, rect: rect) }
                )
                .transition(.peelDeparture(reduceMotion: reduceMotion))
                .accessibilityIdentifier("historyEntry-\(item.id)")
              }
            }
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 52)
        .padding(.bottom, 84)
      }
      .coordinateSpace(name: "historyScroll")
      .onPreferenceChange(ScrollOffsetPreferenceKey.self) { scrollOffset = $0 }
      .scrollDismissesKeyboard(.interactively)
      .refreshable { await library.refresh() }

      CollapsibleLargeTitleBar(title: "历史", scrollOffset: scrollOffset) {
        LiquidGlassCircleButton(
          icon: .more,
          size: 38,
          iconSize: 20,
          tint: .primary,
          label: "历史管理",
          identifier: "historyActions"
        ) { anchor in
          openMoreMenu(anchor: anchor)
        }
      }
    }
    .safeAreaInset(edge: .bottom, spacing: 0) {
      FloatingBottomSearchBar(
        text: $query,
        isOpen: $searchOpen,
        placeholder: "搜索历史",
        searchIdentifier: "historySearchField",
        buttonIdentifier: "historySearchToggle",
        hapticsEnabled: controller.preferences.haptics
      )
    }
    .background(AppDesign.canvas)
    .navigationTitle("")
    .toolbar(.hidden, for: .navigationBar)
    .onChange(of: searchOpen) { open in onSearchActiveChanged(open) }
    .onDisappear { onSearchActiveChanged(false) }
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
    .onAppear { controller.refreshHistory() }
  }

  private var activeDateChip: some View {
    HStack(spacing: 6) {
      KubaiIconView(.calendar, size: 14, strokeWidth: 1.85, color: AppDesign.accent)
      Text(LocalizedStringKey(dateChipLabel))
        .font(.footnote.weight(.medium))
        .foregroundStyle(AppDesign.accent)
      Button {
        InterfaceFeedback.selectionChanged(enabled: controller.preferences.haptics)
        withAnimation(ProductMotion.resolve(ProductMotion.quick, reduce: reduceMotion)) {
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

  private func openMoreMenu(anchor: CGRect) {
    InterfaceFeedback.selectionChanged(enabled: controller.preferences.haptics)
    dialogAPI.menu(
      "history.more",
      anchor: anchor,
      origin: .topTrailing,
      width: 220,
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
    dialogAPI.sheet("history.detail") {
      HistoryDetailView(
        summary: item,
        library: library,
        controller: controller,
        onRequestDelete: {
          confirmDeleteEntry(item)
        }
      )
    }
  }

  private func presentLongPressMenu(for item: CoreHistoryEntry, rect: CGRect) {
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
          confirmDeleteEntry(item)
        },
      ]
    ) {
      HistoryCardContent(item: item)
    }
  }

  private func confirmDeleteEntry(_ item: CoreHistoryEntry) {
    Task { @MainActor in
      let confirmed = await dialogAPI.confirm(
        "history.delete",
        title: "删除这条记录及其录音？",
        message: "删除后可在撤销条短暂恢复。",
        confirmTitle: "删除",
        destructive: true
      )
      guard confirmed else { return }
      withAnimation(ProductMotion.resolve(ProductMotion.settle, reduce: reduceMotion)) {
        dialogAPI.scheduleUndoableDeletion(
          ids: ["hist-\(item.id)"],
          message: "已删除记录"
        ) {
          await library.mutate(["action": "deleteHistory", "id": item.id])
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
      // Bind deletion strictly to the snapshot of confirmed entry IDs so any
      // new recording completed during the undo window survives intact.
      let targetEntryIDs = library.history.map(\.id)
      guard !targetEntryIDs.isEmpty else { return }
      let optimisticIDs = targetEntryIDs.map { "hist-\($0)" }
      withAnimation(ProductMotion.resolve(ProductMotion.settle, reduce: reduceMotion)) {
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
      withAnimation(ProductMotion.resolve(ProductMotion.settle, reduce: reduceMotion)) {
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

  @State private var cardFrame: CGRect = .zero

  var body: some View {
    HistoryCardContent(item: item)
      .opacity(hiddenForLift ? 0 : 1)
      .contentShape(RoundedRectangle(cornerRadius: AppDesign.Radius.card, style: .continuous))
      .background(
        GeometryReader { proxy in
          Color.clear
            .onAppear { cardFrame = proxy.frame(in: .global) }
            .onChange(of: proxy.frame(in: .global)) { rect in cardFrame = rect }
        }
      )
      .onTapGesture { onTap() }
      .onLongPressGesture(minimumDuration: 0.36) {
        onLongPress(cardFrame)
      }
  }
}

private struct HistoryDateFilterSheet: View {
  @Binding var preset: HistoryDatePreset
  @Binding var startDate: Date
  @Binding var endDate: Date
  let hapticsEnabled: Bool
  @Environment(\.dismiss) private var dismiss
  @State private var draftPreset: HistoryDatePreset = .all
  @State private var draftStart = Date()
  @State private var draftEnd = Date()

  var body: some View {
    VStack(spacing: 0) {
      HStack {
        Button("重置") {
          InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
          draftPreset = .all
        }
        .font(.subheadline)
        .foregroundStyle(AppDesign.ink2)
        Spacer()
        Text("按日期筛选")
          .font(.system(size: 17, weight: .semibold))
        Spacer()
        Button("应用") {
          InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
          preset = draftPreset
          startDate = draftStart
          endDate = draftEnd
          dismiss()
        }
        .font(.subheadline.weight(.semibold))
        .foregroundStyle(AppDesign.accent)
      }
      .padding(.horizontal, 20)
      .padding(.vertical, 16)

      ScrollView {
        VStack(alignment: .leading, spacing: 16) {
          VStack(spacing: 0) {
            ForEach(Array(HistoryDatePreset.allCases.enumerated()), id: \.element.id) { index, option in
              if index > 0 { Divider().padding(.leading, 16) }
              Button {
                InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
                draftPreset = option
              } label: {
                HStack {
                  Text(LocalizedStringKey(option.title))
                    .foregroundStyle(.primary)
                  Spacer()
                  if draftPreset == option {
                    KubaiIconView(.check, size: 16, strokeWidth: 2.3, color: AppDesign.accent)
                  }
                }
                .padding(.horizontal, 16)
                .frame(minHeight: 48)
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
            }
          }
          .groupedInsetCard()

          if draftPreset == .custom {
            VStack(spacing: 12) {
              DatePicker("开始", selection: $draftStart, displayedComponents: .date)
              Divider()
              DatePicker("结束", selection: $draftEnd, displayedComponents: .date)
            }
            .font(.subheadline)
            .productCard()
          }
        }
        .padding(.horizontal, 20)
        .padding(.bottom, 24)
      }
    }
    .background(AppDesign.canvas)
    .onAppear {
      draftPreset = preset
      draftStart = startDate
      draftEnd = endDate
    }
    .presentationDetents([.medium, .large])
    .presentationDragIndicator(.visible)
  }
}

struct HistoryDetailView: View {
  let summary: CoreHistoryEntry
  @ObservedObject var library: ProductLibrary
  @ObservedObject var controller: AppController
  var onRequestDelete: (() -> Void)? = nil

  @ObservedObject private var dialogAPI = DialogAPI.shared
  @StateObject private var player = HistoryAudioPlayer()
  @Environment(\.dismiss) private var dismiss
  @State private var entry: CoreHistoryEntry?
  @State private var audioURL: URL?
  @State private var failure: String?
  @State private var repolished: String?
  @State private var chosenStyle = ""
  @State private var rewriteTask: Task<Void, Never>?

  private var locked: Bool { library.busy || controller.snapshot.phase.isBusy }

  var body: some View {
    VStack(spacing: 0) {
      HStack {
        Color.clear.frame(width: 44, height: 44)
        Spacer()
        Text("记录详情")
          .font(.system(size: 17, weight: .semibold))
        Spacer()
        LiquidGlassCircleButton(
          icon: .check,
          size: 36,
          iconSize: 16,
          strokeWidth: 2.3,
          primaryFill: true,
          label: "完成",
          identifier: "historyDetailDone"
        ) {
          dismiss()
        }
      }
      .padding(.horizontal, 14)
      .padding(.vertical, 10)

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
              Text("暂无文字")
                .font(.subheadline)
                .foregroundStyle(AppDesign.ink2)
                .frame(maxWidth: .infinity, alignment: .leading)
                .productCard()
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

            if let repolished {
              textCard(
                controller.interfacePreferences.localizer.repolishStyle(chosenStyle),
                text: repolished,
                id: "historyRepolishedText",
                muted: false
              )
            }

            Button(role: .destructive) {
              player.stop()
              if let onRequestDelete {
                dialogAPI.dismissSheetAndThen {
                  onRequestDelete()
                }
              } else {
                let targetSummary = summary
                let targetLibrary = library
                dialogAPI.dismissSheetAndThen {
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
              }
            } label: {
              Text("删除记录")
                .font(.body.weight(.medium))
                .foregroundStyle(AppDesign.danger)
                .frame(maxWidth: .infinity, minHeight: 48, alignment: .leading)
                .padding(.horizontal, 16)
            }
            .groupedInsetCard()
            .disabled(locked)
            .accessibilityIdentifier("historyDelete")
          } else if failure == nil {
            ProgressView("正在读取原文…")
              .frame(maxWidth: .infinity)
              .padding(.vertical, 48)
          }
          if failure != nil {
            Label("操作未完成，请稍后重试。", systemImage: "exclamationmark.circle")
              .font(.footnote)
              .foregroundStyle(AppDesign.ink2)
          }
        }
        .padding(.horizontal, 20)
        .padding(.bottom, 28)
      }
    }
    .background(AppDesign.canvas)
    .presentationDragIndicator(.visible)
    .task {
      do {
        entry = try await library.detail(summary.id)
        if entry?.hasAudioRecording == true {
          do { audioURL = try await library.audioURL(summary.id) }
          catch { failure = "录音文件不存在或不可读取，文字操作仍然可用。" }
        }
      } catch is CancellationError {} catch { failure = error.localizedDescription }
    }
    .onChange(of: controller.snapshot.phase) { phase in if phase.isBusy { player.stop() } }
    .onDisappear { player.stop(); rewriteTask?.cancel() }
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
    failure = nil
    repolished = nil
    chosenStyle = style.name
    rewriteTask = Task {
      do { repolished = try await library.repolish(entry.id, style: style.id) }
      catch is CancellationError {} catch { failure = error.localizedDescription }
    }
  }
}
