import OpenLessShared
import SwiftUI
import UIKit

// MARK: - L2 History Screen (P02: Rigid Peel-Up Deletion, Native `···` Menu, Dual-Stage Multi-Select, Bottom Search)

struct HistoryScreen: View {
  @ObservedObject var content: ContentLibraryUseCase
  @ObservedObject var providers: ProviderConfigUseCase
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI
  let zoomNS: Namespace.ID

  @State private var searchQuery = ""
  @State private var selectionMode = false
  @State private var showSelectionRings = false
  @State private var selectedIDs: Set<String> = []
  @State private var departingIDs: Set<String> = []
  @State private var dateFilterSheetPresented = false
  @State private var filterFromDate: Date?
  @State private var filterToDate: Date?

  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var filteredEntries: [CoreHistoryEntry] {
    let q = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    return content.visibleHistory.filter { entry in
      if let from = filterFromDate, let date = entry.date, date < Calendar.current.startOfDay(for: from) {
        return false
      }
      if let to = filterToDate, let date = entry.date,
         let endOfDay = Calendar.current.date(byAdding: .day, value: 1, to: Calendar.current.startOfDay(for: to)),
         date >= endOfDay
      {
        return false
      }
      if q.isEmpty { return true }
      return entry.displayText.lowercased().contains(q)
        || entry.originalText.lowercased().contains(q)
    }
  }

  private struct DayGroup: Identifiable {
    let id: String
    let title: String
    let entries: [CoreHistoryEntry]
  }

  private var groupedEntries: [DayGroup] {
    let cal = Calendar.current
    var buckets: [String: (title: String, date: Date, entries: [CoreHistoryEntry])] = [:]
    for entry in filteredEntries {
      let d = entry.date ?? Date.distantPast
      let dayStart = cal.startOfDay(for: d)
      let key = dayStart.formatted(.iso8601.year().month().day())
      let title: String = {
        if cal.isDateInToday(dayStart) { return "今天" }
        if cal.isDateInYesterday(dayStart) { return "昨天" }
        return dayStart.formatted(date: .abbreviated, time: .omitted)
      }()
      var current = buckets[key] ?? (title, dayStart, [])
      current.entries.append(entry)
      buckets[key] = current
    }
    return buckets
      .sorted { $0.value.date > $1.value.date }
      .map { DayGroup(id: $0.key, title: $0.value.title, entries: $0.value.entries) }
  }

  private var hasActiveDateFilter: Bool {
    filterFromDate != nil || filterToDate != nil
  }

  var body: some View {
    ZStack(alignment: .bottom) {
      ScrollView {
        VStack(alignment: .leading, spacing: 14) {
          if hasActiveDateFilter {
            activeDateFilterBanner
          }

          if content.historyState.isLoading && filteredEntries.isEmpty {
            SkeletonCardListView(style: .history)
          } else if filteredEntries.isEmpty {
            FlatEmptyStateView(
              icon: .clock,
              title: "还没有识别记录",
              subtitle: searchQuery.isEmpty ? "开始说话后，历史记录会保存在本机。" : "试试其他搜索词。"
            )
          } else {
            LazyVStack(alignment: .leading, spacing: selectionMode ? 10 : 18) {
              ForEach(groupedEntries) { group in
                VStack(alignment: .leading, spacing: 10) {
                  if !selectionMode {
                    Text(group.title)
                      .font(.footnote.weight(.semibold))
                      .foregroundStyle(AppDesign.inkSecondary)
                      .padding(.horizontal, 6)
                      .transition(.opacity.combined(with: .move(edge: .top)))
                  }

                  ForEach(group.entries) { entry in
                    historyCardRow(entry)
                  }
                }
              }
            }
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 12)
        .padding(.bottom, AppDesign.Space.searchBarClearance + 24)
      }
      .softScrollEdges([.top, .bottom])
      .refreshable {
        await content.loadHistory(query: searchQuery, fromDate: filterFromDate, toDate: filterToDate)
      }

      // Bottom 48pt Floating Search Bar yielding cleanly to 3-part multi-select action bar
      if selectionMode {
        SelectionActionDockBar(
          selectedCount: selectedIDs.count,
          onDelete: {
            confirmBatchDelete()
          }
        )
        .transition(.move(edge: .bottom).combined(with: .opacity))
      } else {
        FloatingLiquidSearchBar(text: $searchQuery, placeholder: "搜索")
          .transition(.move(edge: .bottom).combined(with: .opacity))
      }
    }
    .opaqueRouteSurface()
    .navigationTitle("历史")
    .navigationBarTitleDisplayMode(.large)
    .toolbar {
      ToolbarItem(placement: .topBarTrailing) {
        if selectionMode {
          Button("完成") {
            exitSelectionMode()
          }
          .font(.subheadline.weight(.semibold))
        } else {
          // Official Native iOS 26 Liquid Glass `···` Menu
          Menu {
            Button {
              enterSelectionMode()
            } label: {
              Label("选择记录", systemImage: "checkmark.circle")
            }

            Button {
              dateFilterSheetPresented = true
            } label: {
              Label("按日期筛选", systemImage: "calendar")
            }

            Divider()

            Button(role: .destructive) {
              confirmClearHistory()
            } label: {
              Label("清空历史", systemImage: "trash")
            }
            .disabled(content.visibleHistory.isEmpty)
          } label: {
            KubaiLineIcon(.more, size: 19, strokeWidth: 2.1)
              .foregroundStyle(AppDesign.ink)
              .frame(width: 44, height: 44)
              .contentShape(Rectangle())
          }
          .accessibilityLabel("历史管理")
        }
      }
    }
    .sheet(isPresented: $dateFilterSheetPresented) {
      HistoryDateFilterSheet(
        fromDate: filterFromDate,
        toDate: filterToDate
      ) { from, to in
        filterFromDate = from
        filterToDate = to
        Task {
          await content.loadHistory(query: searchQuery, fromDate: from, toDate: to)
        }
      }
    }
    .task {
      if content.historyState.value == nil {
        await content.loadHistory()
      }
    }
  }

  // MARK: - Rigid Card Row with 3-Track Peel-Up Deletion

  private func historyCardRow(_ entry: CoreHistoryEntry) -> some View {
    let selected = selectedIDs.contains(entry.id)
    let departing = departingIDs.contains(entry.id)

    return HStack(spacing: showSelectionRings ? 12 : 0) {
      if showSelectionRings {
        Button {
          toggleSelection(entry.id)
        } label: {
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
        }
        .buttonStyle(.plain)
        .transition(.scale(scale: 0.7).combined(with: .opacity))
      }

      RigidCardContainer(shadowEnabled: true) {
        VStack(alignment: .leading, spacing: 8) {
          Text(entry.displayText.isEmpty ? "未生成文字，点按查看详情" : entry.displayText)
            .font(.body)
            .foregroundStyle(AppDesign.ink)
            .lineLimit(3)
            .frame(maxWidth: .infinity, alignment: .leading)

          HStack(spacing: 8) {
            Text(entry.date?.formatted(date: .omitted, time: .shortened) ?? entry.createdAt)
              .font(.caption.monospacedDigit())
              .foregroundStyle(AppDesign.inkTertiary)

            if let ms = entry.durationMs, ms > 0 {
              Text(HistoryFormatting.duration(ms))
                .font(.caption.monospacedDigit())
                .foregroundStyle(AppDesign.inkSecondary)
            }

            if entry.errorCode != nil {
              Text(entry.statusTitle)
                .font(.caption2.weight(.medium))
                .foregroundStyle(.orange)
            }

            Spacer()

            if entry.hasAudioRecording == true {
              KubaiLineIcon(.waveform, size: 13, strokeWidth: 1.9)
                .foregroundStyle(AppDesign.accent)
            }
          }
        }
        .padding(14)
      }
      .zoomTransitionSource(id: "history-\(entry.id)", in: zoomNS)
      .onTapGesture {
        AppHaptics.selection()
        if selectionMode {
          toggleSelection(entry.id)
        } else {
          router.push(.historyDetail(entry))
        }
      }
      .contextMenu {
        Button {
          UIPasteboard.general.string = entry.displayText
          dialogAPI.showToast("已复制", tone: .success)
        } label: {
          Label("复制", systemImage: "doc.on.doc")
        }

        Button {
          router.push(.historyDetail(entry))
        } label: {
          Label("查看详情", systemImage: "info.circle")
        }

        Button(role: .destructive) {
          peelAndDelete(ids: [entry.id])
        } label: {
          Label("删除记录", systemImage: "trash")
        }
      }
    }
    .peelUpDeparture(departing)
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion), value: showSelectionRings)
  }

  private var activeDateFilterBanner: some View {
    HStack(spacing: 8) {
      KubaiLineIcon(.calendar, size: 15, strokeWidth: 1.9)
        .foregroundStyle(AppDesign.accent)
      Text(dateFilterLabel)
        .font(.caption.weight(.medium))
        .foregroundStyle(AppDesign.ink)
      Spacer()
      Button {
        AppHaptics.selection()
        filterFromDate = nil
        filterToDate = nil
        Task { await content.loadHistory(query: searchQuery) }
      } label: {
        Text("清除")
          .font(.caption.weight(.semibold))
          .foregroundStyle(AppDesign.accent)
          .padding(.horizontal, 10)
          .padding(.vertical, 4)
          .liquidGlassCapsule(interactive: true, tint: AppDesign.accent)
          .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
          .contentShape(Rectangle())
      }
      .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
    }
    .padding(.horizontal, 14)
    .padding(.vertical, 2)
    .liquidGlassCapsule(interactive: false, tint: AppDesign.accent)
  }

  private var dateFilterLabel: String {
    let from = filterFromDate?.formatted(date: .abbreviated, time: .omitted) ?? "不限"
    let to = filterToDate?.formatted(date: .abbreviated, time: .omitted) ?? "不限"
    return "\(from) – \(to)"
  }

  // MARK: - Dual-Stage Selection & Peel-Up Deletion Orchestration

  private func enterSelectionMode() {
    selectedIDs.removeAll()
    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)) {
      selectionMode = true
    }
    Task { @MainActor in
      try? await Task.sleep(for: .milliseconds(120))
      withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
        showSelectionRings = true
      }
    }
  }

  private func exitSelectionMode() {
    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)) {
      showSelectionRings = false
    }
    Task { @MainActor in
      try? await Task.sleep(for: .milliseconds(90))
      withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)) {
        selectionMode = false
        selectedIDs.removeAll()
      }
    }
  }

  private func toggleSelection(_ id: String) {
    if selectedIDs.contains(id) {
      selectedIDs.remove(id)
    } else {
      selectedIDs.insert(id)
    }
  }

  private func peelAndDelete(ids: [String]) {
    guard !ids.isEmpty else { return }
    AppHaptics.impact(.medium)
    withAnimation(.easeOut(duration: AppDesign.Motion.peelDuration)) {
      departingIDs.formUnion(ids)
    }

    Task { @MainActor in
      // Stage 2: half-clearance (~180ms) before shifting sibling RigidCardContainers smoothly upward
      try? await Task.sleep(for: .milliseconds(180))
      let pendingID = withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
        let token = content.scheduleDeleteHistory(ids: ids)
        departingIDs.subtract(ids)
        return token
      }
      dialogAPI.scheduleUndoableDeletion(
        message: ids.count == 1 ? "已删除记录" : "已删除 \(ids.count) 条记录",
        onUndo: {
          withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
            content.undoPendingDeletion(id: pendingID)
          }
        },
        onCommit: {
          Task { await content.flushPendingDeletionsImmediately() }
        }
      )
    }
  }

  private func confirmBatchDelete() {
    let ids = Array(selectedIDs)
    guard !ids.isEmpty else { return }
    dialogAPI.confirm(
      title: "删除记录",
      message: "将删除已选中的 \(ids.count) 条记录及其录音。",
      confirmTitle: "删除"
    ) {
      exitSelectionMode()
      peelAndDelete(ids: ids)
    }
  }

  private func confirmClearHistory() {
    dialogAPI.confirm(
      title: "清空本机识别历史及其录音？",
      message: "词典和独立活动统计不会被清空。此操作不可撤销。",
      confirmTitle: "清空历史"
    ) {
      Task {
        do {
          try await content.clearAllHistory()
          dialogAPI.showToast("已清空历史", tone: .success)
        } catch {
          dialogAPI.showToast(error.localizedDescription, tone: .error)
        }
      }
    }
  }
}

// MARK: - Native Date Filter Sheet (Enforces Start Date <= End Date)

private struct HistoryDateFilterSheet: View {
  @State private var enableFrom: Bool
  @State private var enableTo: Bool
  @State private var fromDate: Date
  @State private var toDate: Date
  @State private var errorText: String?

  let onApply: (Date?, Date?) -> Void
  @Environment(\.dismiss) private var dismiss

  init(fromDate: Date?, toDate: Date?, onApply: @escaping (Date?, Date?) -> Void) {
    _enableFrom = State(initialValue: fromDate != nil)
    _enableTo = State(initialValue: toDate != nil)
    _fromDate = State(initialValue: fromDate ?? Calendar.current.date(byAdding: .day, value: -7, to: Date()) ?? Date())
    _toDate = State(initialValue: toDate ?? Date())
    self.onApply = onApply
  }

  var body: some View {
    NavigationStack {
      Form {
        Section {
          Toggle("起始日期", isOn: $enableFrom)
          if enableFrom {
            DatePicker("开始", selection: $fromDate, displayedComponents: .date)
          }
          Toggle("结束日期", isOn: $enableTo)
          if enableTo {
            DatePicker("结束", selection: $toDate, displayedComponents: .date)
          }
        }
        .listRowBackground(AppDesign.surface)
        if let errorText {
          Section {
            Text(errorText)
              .font(.footnote)
              .foregroundStyle(AppDesign.danger)
          }
          .listRowBackground(AppDesign.surface)
        }
      }
      .opaqueRouteSurface()
      .navigationTitle("按日期筛选")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("完成") {
            let start = enableFrom ? Calendar.current.startOfDay(for: fromDate) : nil
            let end = enableTo ? Calendar.current.startOfDay(for: toDate) : nil
            if let start, let end, start > end {
              errorText = ApplicationFailure.invalidDateRange.localizedDescription
              return
            }
            onApply(start, end)
            dismiss()
          }
        }
      }
    }
    .presentationDetents([.medium])
    .liquidGlassSheetPresentation()
  }
}

// MARK: - L3 History Detail View (P03: Zoom Transition, Audio Playback, Copy & Re-Polish)

struct HistoryDetailView: View {
  let entry: CoreHistoryEntry
  @ObservedObject var content: ContentLibraryUseCase
  @ObservedObject var providers: ProviderConfigUseCase
  @ObservedObject var dialogAPI: DialogAPI

  @StateObject private var audioPlayer = HistoryAudioPlayer()
  @State private var audioURL: URL?
  @State private var repolishedPreview: String?
  @State private var repolishing = false
  @State private var retranscribing = false
  @Environment(\.dismiss) private var dismiss

  private var availableStyles: [InstalledStyle] {
    (content.installedStylesState.value?.packs ?? []).filter { $0.enabled && !$0.isRaw }
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        // Processed / Final Result Card
        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "处理结果")
          RigidCardContainer {
            VStack(alignment: .leading, spacing: 12) {
              Text(entry.displayText.isEmpty ? "尚未生成文字。" : entry.displayText)
                .font(.body)
                .foregroundStyle(AppDesign.ink)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)

              LiquidGlassGroup(spacing: 10) {
                HStack(spacing: 10) {
                  Button {
                    AppHaptics.selection()
                    UIPasteboard.general.string = entry.displayText
                    dialogAPI.showToast("已复制", tone: .success)
                  } label: {
                    HStack(spacing: 5) {
                      KubaiLineIcon(.copy, size: 14, strokeWidth: 2.0)
                      Text("复制")
                        .font(.caption.weight(.semibold))
                    }
                    .foregroundStyle(AppDesign.accent)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 7)
                    .liquidGlassCapsule(interactive: true, tint: AppDesign.accent)
                    .frame(minWidth: 44, minHeight: 44, alignment: .leading)
                    .contentShape(Rectangle())
                  }
                  .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
                  .disabled(entry.displayText.isEmpty)

                  if providers.configuration.canPolish && !availableStyles.isEmpty {
                    Menu {
                      ForEach(availableStyles) { style in
                        Button(style.name) {
                          Task { await runRepolish(styleID: style.id) }
                        }
                      }
                    } label: {
                      HStack(spacing: 5) {
                        KubaiLineIcon(.sparkles, size: 14, strokeWidth: 2.0)
                        Text(repolishing ? "正在重新润色…" : "重新润色")
                          .font(.caption.weight(.semibold))
                      }
                      .foregroundStyle(AppDesign.ink)
                      .padding(.horizontal, 12)
                      .padding(.vertical, 7)
                      .liquidGlassCapsule(interactive: true)
                      .frame(minWidth: 44, minHeight: 44, alignment: .leading)
                      .contentShape(Rectangle())
                    }
                    .disabled(repolishing)
                  }
                }
              }
            }
            .padding(16)
          }
        }

        // Re-polish Preview (Non-Destructive)
        if let preview = repolishedPreview {
          VStack(alignment: .leading, spacing: 0) {
            FlatSectionHeader(title: "重新润色")
            RigidCardContainer {
              VStack(alignment: .leading, spacing: 10) {
                Text(preview)
                  .font(.body)
                  .foregroundStyle(AppDesign.ink)
                  .textSelection(.enabled)
                  .frame(maxWidth: .infinity, alignment: .leading)
                Button {
                  AppHaptics.selection()
                  UIPasteboard.general.string = preview
                  dialogAPI.showToast("已复制", tone: .success)
                } label: {
                  Text("复制")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(AppDesign.accent)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .contentShape(Capsule())
                    .liquidGlassCapsule(interactive: true, tint: AppDesign.accent)
                }
                .buttonStyle(LiquidGlassPressButtonStyle())
              }
              .padding(16)
            }
          }
        }

        // Original Recognition Transcript
        if !entry.originalText.isEmpty && entry.originalText != entry.displayText {
          VStack(alignment: .leading, spacing: 0) {
            FlatSectionHeader(title: "识别原文")
            RigidCardContainer {
              VStack(alignment: .leading, spacing: 10) {
                Text(entry.originalText)
                  .font(.subheadline)
                  .foregroundStyle(AppDesign.inkSecondary)
                  .textSelection(.enabled)
                  .frame(maxWidth: .infinity, alignment: .leading)
                Button {
                  AppHaptics.selection()
                  UIPasteboard.general.string = entry.originalText
                  dialogAPI.showToast("已复制", tone: .success)
                } label: {
                  Text("复制")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(AppDesign.accent)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .contentShape(Capsule())
                    .liquidGlassCapsule(interactive: true, tint: AppDesign.accent)
                }
                .buttonStyle(LiquidGlassPressButtonStyle())
              }
              .padding(16)
            }
          }
        }

        // Retained Audio Playback & Retranscribe
        if let audioURL {
          VStack(alignment: .leading, spacing: 0) {
            FlatSectionHeader(title: "录音")
            RigidCardContainer {
              LiquidGlassGroup(spacing: 10) {
                HStack(spacing: 12) {
                  Button {
                    AppHaptics.selection()
                    audioPlayer.togglePlay(url: audioURL)
                  } label: {
                    KubaiLineIcon(audioPlayer.isPlaying ? .stop : .play, size: 16, strokeWidth: 2.1)
                      .foregroundStyle(.white)
                      .frame(width: 40, height: 40)
                      .liquidGlassProminent(tint: AppDesign.accent, shape: Circle())
                      .frame(width: 44, height: 44)
                      .contentShape(Rectangle())
                  }
                  .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))

                  VStack(alignment: .leading, spacing: 3) {
                    Text(audioPlayer.isPlaying ? "停止播放" : "播放录音")
                      .font(.subheadline.weight(.semibold))
                      .foregroundStyle(AppDesign.ink)
                    if audioPlayer.duration > 0 {
                      Text("\(Int(audioPlayer.currentTime)) 秒 / \(Int(audioPlayer.duration)) 秒")
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(AppDesign.inkSecondary)
                    }
                  }

                  Spacer()

                  if entry.canExportAudio {
                    ShareLink(item: audioURL) {
                      KubaiLineIcon(.share, size: 17, strokeWidth: 2.0)
                        .foregroundStyle(AppDesign.accent)
                        .frame(width: 36, height: 36)
                        .liquidGlassCircle(interactive: true, tint: AppDesign.accent)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                    }
                  }

                  Button {
                    AppHaptics.selection()
                    Task { await runRetranscribe() }
                  } label: {
                    Text(retranscribing ? "识别中…" : "重试")
                      .font(.caption.weight(.semibold))
                      .foregroundStyle(AppDesign.accent)
                      .padding(.horizontal, 12)
                      .padding(.vertical, 7)
                      .liquidGlassCapsule(interactive: true, tint: AppDesign.accent)
                      .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
                      .contentShape(Rectangle())
                  }
                  .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
                  .disabled(retranscribing)
                }
              }
              .padding(14)
            }
          }
        }

        // Metadata Summary
        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "详细信息")
          FlatGroupContainer {
            detailRow(title: "状态", value: entry.statusTitle)
            FlatRowDivider()
            detailRow(title: "日期", value: entry.date?.formatted(date: .abbreviated, time: .shortened) ?? entry.createdAt)
            if let ms = entry.durationMs {
              FlatRowDivider()
              detailRow(title: "时长", value: HistoryFormatting.duration(ms))
            }
            if let provider = entry.asrProvider, !provider.isEmpty {
              FlatRowDivider()
              detailRow(title: "语音识别引擎", value: localizedHistoryProviderTitle(provider))
            }
            if let llm = entry.llmProvider, !llm.isEmpty {
              FlatRowDivider()
              detailRow(title: "润色模型", value: localizedHistoryProviderTitle(llm))
            }
          }
        }
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges()
    .opaqueRouteSurface()
    .navigationTitle("记录详情")
    .navigationBarTitleDisplayMode(.inline)
    .toolbar {
      ToolbarItem(placement: .topBarTrailing) {
        Button(role: .destructive) {
          dialogAPI.confirm(
            title: "删除这条记录及其录音？",
            confirmTitle: "删除记录"
          ) {
            _ = content.scheduleDeleteHistory(ids: [entry.id], delay: 0.2)
            Task { await content.flushPendingDeletionsImmediately() }
            dismiss()
          }
        } label: {
          KubaiLineIcon(.trash, size: 18, strokeWidth: 2.0)
            .foregroundStyle(AppDesign.danger)
            .frame(width: 44, height: 44)
            .contentShape(Rectangle())
        }
      }
    }
    .task {
      if entry.hasAudioRecording == true {
        audioURL = await content.getHistoryAudioPath(id: entry.id)
      }
    }
    .onDisappear {
      audioPlayer.stop()
    }
  }

  private func detailRow(title: String, value: String) -> some View {
    HStack {
      Text(title)
        .font(.subheadline)
        .foregroundStyle(AppDesign.inkSecondary)
      Spacer()
      Text(value)
        .font(.subheadline)
        .foregroundStyle(AppDesign.ink)
    }
    .padding(.horizontal, 16)
    .frame(minHeight: 46)
  }

  private func runRepolish(styleID: String) async {
    repolishing = true
    defer { repolishing = false }
    do {
      repolishedPreview = try await content.repolishHistory(id: entry.id, stylePackID: styleID)
    } catch {
      dialogAPI.showToast(error.localizedDescription, tone: .error)
    }
  }

  private func runRetranscribe() async {
    retranscribing = true
    defer { retranscribing = false }
    do {
      _ = try await content.retranscribeHistory(id: entry.id)
      dialogAPI.showToast("识别完成", tone: .success)
    } catch {
      dialogAPI.showToast(error.localizedDescription, tone: .error)
    }
  }

  private func localizedHistoryProviderTitle(_ providerType: String) -> String {
    switch providerType {
    case "ios-sensevoice": return "本地离线语音模型"
    case "apple-speech": return "苹果系统语音"
    case "openai-realtime": return "OpenAI 实时语音"
    case "dashscope-realtime": return "通义千问实时语音"
    case "dashscope-realtime-legacy": return "通义千问实时语音（旧版）"
    case "bailian-qwen3-realtime": return "阿里云百炼实时语音"
    case "stepfun-realtime": return "阶跃星辰实时语音"
    case "custom", "openai-compatible": return "自定义兼容接口"
    case "custom_responses": return "自定义 Responses 接口"
    case "custom_messages": return "自定义 Messages 接口"
    default: return DeveloperProvider.displayTitle(for: providerType)
    }
  }
}
