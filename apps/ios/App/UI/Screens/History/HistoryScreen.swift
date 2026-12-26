import OpenLessShared
import SwiftUI
import UIKit

// MARK: - L2 History Screen (P02: Rigid Peel-Up Deletion, Duo Rail `···` Slot, Inline Repolish Recovery, Bottom Search)

struct HistoryScreen: View {
  @ObservedObject var content: ContentLibraryUseCase
  @ObservedObject var providers: ProviderConfigUseCase
  @ObservedObject var voice: VoiceSessionUseCase
  let router: AppRouter
  let dialogAPI: DialogAPI
  let zoomNS: Namespace.ID

  @State private var searchQuery = ""
  @State private var selectionMode = false
  @State private var showSelectionRings = false
  @State private var selectedIDs: Set<String> = []
  @State private var departingIDs: Set<String> = []
  @State private var repolishingIDs: Set<String> = []
  @State private var retryingRecoverableID: UUID?
  @State private var dateFilterSheetPresented = false
  @State private var filterFromDate: Date?
  @State private var filterToDate: Date?
  @Namespace private var bottomBarNS

  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.adaptiveWindow) private var adaptiveWindow
  @Environment(\.dynamicTypeSize) private var dynamicTypeSize
  @Environment(\.scenePhase) private var scenePhase

  init(
    content: ContentLibraryUseCase,
    providers: ProviderConfigUseCase,
    voice: VoiceSessionUseCase,
    router: AppRouter,
    dialogAPI: DialogAPI,
    zoomNS: Namespace.ID
  ) {
    _content = ObservedObject(wrappedValue: content)
    _providers = ObservedObject(wrappedValue: providers)
    _voice = ObservedObject(wrappedValue: voice)
    self.router = router
    self.dialogAPI = dialogAPI
    self.zoomNS = zoomNS
  }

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

  private var orderedRecoverableAudios: [StagedAudioClip] {
    voice.recoverableStagedAudios.sorted { $0.recordedAt > $1.recordedAt }
  }

  private var showRecoverableSection: Bool {
    !selectionMode && !voice.recoverableStagedAudios.isEmpty
  }

  private var isRecoverableRetryBusy: Bool {
    voice.phase.isBusy || retryingRecoverableID != nil
  }

  private var preferredRepolishStyleID: String? {
    let packs = (content.installedStylesState.value?.packs ?? []).filter { $0.enabled && !$0.isRaw }
    if let activeID = content.installedStylesState.value?.activeStylePackId,
       packs.contains(where: { $0.id == activeID })
    {
      return activeID
    }
    return packs.first?.id
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 14) {
        if adaptiveWindow.usesSideRail {
          railHeaderRow
        }

        AnimatedHeightReveal(isExpanded: hasActiveDateFilter) {
          AdaptivePaneContainer {
            activeDateFilterBanner
          }
        }

        AnimatedHeightReveal(isExpanded: showRecoverableSection) {
          recoverableStagedAudiosSection
        }

        DelayedSkeletonContainer(
          isLoading: content.historyState.isLoading,
          hasContent: !filteredEntries.isEmpty
        ) {
          AdaptivePaneContainer {
            SkeletonCardListView(style: .history)
          }
        } content: {
          if filteredEntries.isEmpty {
            AdaptivePaneContainer {
              FlatEmptyStateView(
                icon: .clock,
                title: "还没有识别记录",
                subtitle: searchQuery.isEmpty ? "开始说话后，历史记录会保存在本机。" : "试试其他搜索词。"
              )
            }
          } else {
            LazyVStack(alignment: .leading, spacing: selectionMode ? 10 : 18) {
              ForEach(Array(groupedEntries.enumerated()), id: \.element.id) { groupIdx, group in
                VStack(alignment: .leading, spacing: 10) {
                  AnimatedHeightReveal(isExpanded: !selectionMode) {
                    AdaptivePaneContainer {
                      Text(group.title)
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(AppDesign.inkSecondary)
                        .padding(.horizontal, 6)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                  }

                  AdaptiveCardColumns(
                    items: group.entries,
                    minItemWidth: 288,
                    itemSpacing: 12,
                    maxColumns: 2
                  ) { rowIdx, entry in
                    historyCardRow(entry)
                      .staggeredEntrance(index: groupIdx * 3 + rowIdx)
                      .transition(.asymmetric(insertion: .opacity, removal: .opacity))
                  }
                }
              }
            }
            .animation(
              AppDesign.Motion.resolve(AppDesign.Motion.inScreenReorder, reduceMotion: reduceMotion),
              value: filteredEntries.map(\.id)
            )
          }
        }
      }
      .padding(.top, adaptiveWindow.usesSideRail ? 0 : 12)
      .padding(.bottom, 16)
    }
    .scrollDismissesKeyboard(.interactively)
    .softScrollEdges([.top, .bottom])
    // Bottom 48pt Floating Search Bar morphing cleanly into multi-select action bar via shared capsule geometry
    .safeAreaInset(edge: .bottom, spacing: 0) {
      ZStack {
        if selectionMode {
          AdaptiveBottomSearchContainer {
            SelectionActionDockBar(
              selectedCount: selectedIDs.count,
              emptyTitle: "选择记录",
              morphNamespace: bottomBarNS,
              morphID: "historyBottomCapsule",
              onDelete: {
                confirmBatchDelete()
              }
            )
          }
          .transition(.opacity)
        } else {
          AdaptiveBottomSearchContainer {
            FloatingLiquidSearchBar(text: $searchQuery, placeholder: "搜索")
              .matchedGeometryIfMotion(id: "historyBottomCapsule", in: bottomBarNS, reduceMotion: reduceMotion)
              .transition(.opacity)
          }
        }
      }
      .animation(
        AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.40), reduceMotion: reduceMotion),
        value: selectionMode
      )
    }
    .onDisappear {
      showSelectionRings = false
      selectionMode = false
      selectedIDs.removeAll()
    }
    .opaqueRouteSurface()
    .navigationTitle(adaptiveWindow.usesSideRail ? "" : (selectionMode ? "选择记录" : "历史"))
    .navigationBarTitleDisplayMode(adaptiveWindow.usesSideRail ? .inline : .large)
    .toolbarBackground(adaptiveWindow.usesSideRail ? .hidden : .automatic, for: .navigationBar)
    .ignoresSafeArea(.container, edges: adaptiveWindow.usesSideRail ? .top : [])
    .duoPageActionToolbar {
      historyToolbarControl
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
    .onChange(of: scenePhase) { phase in
      guard phase == .active else { return }
      voice.pruneRecoverableStagedAudios()
      Task { await content.reloadHistoryPreservingFilter() }
    }
    .task {
      voice.pruneRecoverableStagedAudios()
      if content.historyState.value == nil {
        await content.loadHistory(query: searchQuery, fromDate: filterFromDate, toDate: filterToDate)
      } else {
        await content.reloadHistoryPreservingFilter()
      }
    }
  }

  private var railHeaderRow: some View {
    let occlusion = adaptiveWindow.topOcclusionHorizontalInsets
    return AdaptivePaneContainer {
      HStack(spacing: 8) {
        Text(selectionMode ? "选择记录" : "历史")
          .font(.system(size: 30, weight: .bold))
          .foregroundStyle(AppDesign.ink)
          .lineLimit(1)
          .accessibilityAddTraits(.isHeader)
        Spacer(minLength: 8)
      }
      .padding(.leading, occlusion.leading)
      .padding(.trailing, occlusion.trailing)
      .frame(minHeight: adaptiveWindow.usesCompactHeight ? 44 : 56)
      .padding(.top, adaptiveWindow.usesCompactHeight ? 4 : 8)
      .padding(.bottom, 4)
    }
  }

  @ViewBuilder
  private var historyToolbarControl: some View {
    if selectionMode {
      if adaptiveWindow.usesSideRail {
        Button {
          AppHaptics.selection()
          exitSelectionMode()
        } label: {
          Image(systemName: "checkmark")
            .font(.system(size: 16, weight: .bold))
            .accessibilityLabel("完成选择")
        }
        .tint(AppDesign.accent)
      } else {
        Button("完成") {
          exitSelectionMode()
        }
        .font(.subheadline.weight(.semibold))
      }
    } else {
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
        Label {
          Text("历史管理")
        } icon: {
          Image(uiImage: KubaiIconRasterizer.image(for: .more, size: 19, strokeWidth: 2.1))
            .renderingMode(.template)
        }
        .foregroundStyle(AppDesign.ink)
      }
      .accessibilityLabel("历史管理")
    }
  }

  // MARK: - Recoverable Unarchived Staged Audio

  private var recoverableStagedAudiosSection: some View {
    let items = orderedRecoverableAudios
    return VStack(alignment: .leading, spacing: 10) {
      AdaptivePaneContainer {
        VStack(alignment: .leading, spacing: 4) {
          HStack(alignment: .firstTextBaseline) {
            Text("待恢复录音")
              .font(.footnote.weight(.semibold))
              .foregroundStyle(AppDesign.inkSecondary)
              .accessibilityAddTraits(.isHeader)
            Spacer(minLength: 8)
            Text("\(items.count)")
              .font(.footnote.monospacedDigit())
              .foregroundStyle(AppDesign.inkTertiary)
          }

          Text("重试后仅保存至历史，不会直接插入原输入框，可在历史中查看或复制。")
            .font(.caption)
            .foregroundStyle(AppDesign.inkTertiary)
            .fixedSize(horizontal: false, vertical: true)

          AnimatedHeightReveal(isExpanded: isRecoverableRetryBusy) {
            Text("当前正在处理语音，完成后可重试。")
              .font(.caption)
              .foregroundStyle(.orange)
              .fixedSize(horizontal: false, vertical: true)
              .padding(.top, 2)
          }
        }
        .padding(.horizontal, 6)
        .frame(maxWidth: .infinity, alignment: .leading)
      }

      AdaptiveCardColumns(
        items: items,
        minItemWidth: 288,
        itemSpacing: 12,
        maxColumns: 2
      ) { _, item in
        recoverableAudioCard(item)
          .transition(.opacity)
      }
    }
    .animation(
      AppDesign.Motion.resolve(AppDesign.Motion.inScreenReorder, reduceMotion: reduceMotion),
      value: items.map(\.sessionID)
    )
  }

  private func recoverableAudioCard(_ item: StagedAudioClip) -> some View {
    RigidCardContainer(shadowEnabled: true) {
      VStack(alignment: .leading, spacing: 8) {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
          KubaiLineIcon(.waveform, size: 15, strokeWidth: 2.0)
            .foregroundStyle(.orange)
            .accessibilityHidden(true)

          HStack(alignment: .firstTextBaseline, spacing: 6) {
            Text(recoverableIntentTitle(item.intent))
              .font(.body.weight(.medium))
              .foregroundStyle(AppDesign.ink)
              .lineLimit(2)

            if let targetLabel = recoverableTargetLanguageLabel(item.intent) {
              Text(targetLabel)
                .font(.caption.weight(.medium))
                .foregroundStyle(AppDesign.inkSecondary)
                .lineLimit(1)
            }
          }
          .frame(maxWidth: .infinity, alignment: .leading)
        }

        recoverableAudioFooter(item)
      }
      .padding(14)
    }
  }

  @ViewBuilder
  private func recoverableAudioFooter(_ item: StagedAudioClip) -> some View {
    if dynamicTypeSize.isAccessibilitySize {
      VStack(alignment: .leading, spacing: 8) {
        Text("录制于 \(recoverableFailedTime(item.recordedAt))")
          .font(.caption.monospacedDigit())
          .foregroundStyle(AppDesign.inkTertiary)
        recoverableAudioActions(item)
      }
    } else {
      HStack(spacing: 4) {
        Text("录制于 \(recoverableFailedTime(item.recordedAt))")
          .font(.caption.monospacedDigit())
          .foregroundStyle(AppDesign.inkTertiary)
          .lineLimit(1)
        Spacer(minLength: 4)
        recoverableAudioActions(item)
      }
    }
  }

  private func recoverableAudioActions(_ item: StagedAudioClip) -> some View {
    HStack(spacing: 4) {
      Button(role: .destructive) {
        AppHaptics.selection()
        confirmDiscardRecoverableAudio(item)
      } label: {
        KubaiLineIcon(.trash, size: 15, strokeWidth: 2.0)
          .foregroundStyle(AppDesign.danger)
          .frame(width: 44, height: 44)
          .contentShape(Rectangle())
      }
      .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.90))
      .accessibilityLabel("删除未归档录音")

      WidthHoldingActionButton(
        title: "重试",
        isBusy: retryingRecoverableID == item.sessionID,
        isEnabled: !isRecoverableRetryBusy,
        style: .glass(tint: AppDesign.accent),
        height: 28,
        horizontalPadding: 12,
        font: .caption2.weight(.semibold)
      ) {
        retryRecoverableAudio(item)
      }
      .disabled(isRecoverableRetryBusy)
      .accessibilityHint("重试后仅保存至历史，不会直接插入原输入框")
    }
  }

  private func recoverableIntentTitle(_ intent: KeyboardVoiceIntent) -> LocalizedStringKey {
    switch intent.mode {
    case .dictation:
      return "未归档的听写录音"
    case .translation:
      return "未归档的翻译录音"
    }
  }

  private func recoverableTargetLanguageLabel(_ intent: KeyboardVoiceIntent) -> String? {
    guard intent.mode == .translation,
          let raw = intent.targetLanguage?.trimmingCharacters(in: .whitespacesAndNewlines),
          !raw.isEmpty,
          raw.count <= 24,
          !raw.contains("/"),
          !raw.contains("\\"),
          !raw.contains(where: \.isNewline)
    else {
      return nil
    }
    return raw
  }

  private func recoverableFailedTime(_ date: Date) -> String {
    if Calendar.current.isDateInToday(date) {
      return date.formatted(date: .omitted, time: .shortened)
    }
    return date.formatted(date: .abbreviated, time: .shortened)
  }

  private func retryRecoverableAudio(_ item: StagedAudioClip) {
    guard !isRecoverableRetryBusy else { return }
    retryingRecoverableID = item.sessionID
    Task { @MainActor in
      defer { retryingRecoverableID = nil }
      let succeeded = await voice.retryRecoverableStagedAudio(sessionID: item.sessionID)
      if succeeded {
        dialogAPI.showToast("已保存至历史", tone: .success)
      } else if voice.phase.isBusy {
        dialogAPI.showToast("当前有语音任务进行中，请稍后再试", tone: .info)
      } else if voice.recoverableStagedAudios.contains(where: { $0.audioURL == item.audioURL }) {
        dialogAPI.showToast("未能重新处理，录音仍已保留", tone: .error)
      } else {
        dialogAPI.showToast("录音已过期或不可用", tone: .info)
      }
    }
  }

  private func confirmDiscardRecoverableAudio(_ item: StagedAudioClip) {
    dialogAPI.confirm(
      title: "删除这条未归档录音？",
      message: "删除后将无法恢复这段录音，也不会生成历史记录。",
      confirmTitle: "删除",
      destructive: true
    ) {
      guard voice.recoverableStagedAudios.contains(where: { $0.sessionID == item.sessionID }) else {
        return
      }
      AppHaptics.impact(.medium)
      voice.discardRecoverableStagedAudio(sessionID: item.sessionID)
      dialogAPI.showToast("已删除未归档录音", tone: .success)
    }
  }

  // MARK: - Rigid Card Row with 3-Track Peel-Up Deletion

  private func historyCardRow(_ entry: CoreHistoryEntry) -> some View {
    let selected = selectedIDs.contains(entry.id)
    let departing = departingIDs.contains(entry.id)
    let activate: () -> Void = {
      AppHaptics.selection()
      if selectionMode { toggleSelection(entry.id) } else { router.push(.historyDetail(entry)) }
    }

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
        .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.90))
        .accessibilityHidden(true)
        .transition(reduceMotion ? .opacity : .scale(scale: 0.72).combined(with: .opacity))
      }

      RigidCardContainer(shadowEnabled: true) {
        VStack(alignment: .leading, spacing: 8) {
          Button(action: activate) {
            Text(entry.displayText.isEmpty ? "未生成文字，点按查看详情" : entry.displayText)
              .font(.body)
              .foregroundStyle(AppDesign.ink)
              .multilineTextAlignment(.leading)
              .lineLimit(3)
              .frame(maxWidth: .infinity, alignment: .leading)
              .contentShape(Rectangle())
          }
          .buttonStyle(FlatRowButtonStyle())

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
                .lineLimit(1)
            }

            Spacer(minLength: 4)

            if (entry.errorCode == "polishFailed" || entry.errorCode == "llmNotConfigured"),
               !selectionMode,
               providers.configuration.canPolish,
               let styleID = inlineRepolishStyleID(for: entry)
            {
              WidthHoldingActionButton(
                title: "重新润色",
                isBusy: repolishingIDs.contains(entry.id),
                style: .glass(tint: AppDesign.accent),
                height: 28,
                horizontalPadding: 10,
                font: .caption2.weight(.semibold)
              ) {
                triggerInlineRepolish(entry: entry, styleID: styleID)
              }
            } else if entry.hasAudioRecording == true {
              KubaiLineIcon(.waveform, size: 13, strokeWidth: 1.9)
                .foregroundStyle(AppDesign.accent)
            }
          }
          .contentShape(Rectangle())
          .onTapGesture(perform: activate)

          if let failureMessage = entry.providerFailureMessage {
            Text(failureMessage)
              .font(.caption2)
              .foregroundStyle(AppDesign.inkSecondary)
              .fixedSize(horizontal: false, vertical: true)
              .frame(maxWidth: .infinity, alignment: .leading)
          }
        }
        .padding(14)
      }
      .zoomTransitionSource(id: "history-\(entry.id)", in: zoomNS)
      .accessibilityElement(children: .combine)
      .accessibilityAddTraits(.isButton)
      .accessibilityAddTraits(selectionMode && selected ? .isSelected : [])
      .accessibilityAction { activate() }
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
    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.inScreenReorder, reduceMotion: reduceMotion)) {
      selectionMode = true
      showSelectionRings = true
    }
  }

  private func exitSelectionMode() {
    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.inScreenReorder, reduceMotion: reduceMotion)) {
      showSelectionRings = false
      selectionMode = false
      selectedIDs.removeAll()
    }
  }

  private func toggleSelection(_ id: String) {
    if selectedIDs.contains(id) {
      selectedIDs.remove(id)
    } else {
      selectedIDs.insert(id)
    }
  }

  private func peelAndDelete(ids: [String], exitSelection: Bool = false) {
    guard !ids.isEmpty else { return }
    AppHaptics.impact(.medium)
    // Register deferred deletion immediately so backgrounding during the 180ms peel
    // animation still flushes the deletion safely instead of silently dropping it.
    let pendingID = content.scheduleDeleteHistory(ids: ids, delay: nil, hideImmediately: false)
    dialogAPI.scheduleUndoableDeletion(
      message: ids.count == 1 ? "已删除记录" : "已删除 \(ids.count) 条记录",
      onUndo: {
        withAnimation(AppDesign.Motion.resolve(.spring(response: 0.34, dampingFraction: 0.88), reduceMotion: reduceMotion)) {
          departingIDs.subtract(ids)
          content.undoPendingDeletion(id: pendingID)
        }
      },
      onCommit: {
        Task { await content.commitPendingDeletion(id: pendingID) }
      }
    )
    withAnimation(AppDesign.Motion.resolve(.easeOut(duration: AppDesign.Motion.peelDuration), reduceMotion: reduceMotion)) {
      departingIDs.formUnion(ids)
    }

    Task { @MainActor in
      try? await Task.sleep(for: .milliseconds(185))
      withAnimation(AppDesign.Motion.resolve(.spring(response: 0.34, dampingFraction: 0.88), reduceMotion: reduceMotion)) {
        if exitSelection {
          showSelectionRings = false
          selectionMode = false
          selectedIDs.removeAll()
        }
        if content.pendingDeletions.contains(where: { $0.id == pendingID }) {
          content.hideScheduledHistory(ids: ids)
        }
      }
      try? await Task.sleep(for: .milliseconds(300))
      var transaction = Transaction()
      transaction.disablesAnimations = true
      withTransaction(transaction) {
        departingIDs.subtract(ids)
      }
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
      peelAndDelete(ids: ids, exitSelection: true)
    }
  }

  private func inlineRepolishStyleID(for entry: CoreHistoryEntry) -> String? {
    let packs = (content.installedStylesState.value?.packs ?? []).filter { $0.enabled && !$0.isRaw }
    if let existing = entry.stylePackId, packs.contains(where: { $0.id == existing }) {
      return existing
    }
    return preferredRepolishStyleID
  }

  private func triggerInlineRepolish(entry: CoreHistoryEntry, styleID: String) {
    guard !repolishingIDs.contains(entry.id) else { return }
    repolishingIDs.insert(entry.id)
    Task { @MainActor in
      defer { repolishingIDs.remove(entry.id) }
      do {
        _ = try await content.repolishHistory(id: entry.id, stylePackID: styleID)
        dialogAPI.showToast("已重新润色", tone: .success)
      } catch {
        dialogAPI.showToast(error.localizedDescription, tone: .error)
      }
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
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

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
        } footer: {
          FieldMessageSlot(error: errorText, lines: 2)
            .padding(.top, 4)
        }
        .listRowBackground(AppDesign.surface)
      }
      .animation(AppDesign.Motion.resolve(AppDesign.Motion.accordionOpen, reduceMotion: reduceMotion), value: enableFrom)
      .animation(AppDesign.Motion.resolve(AppDesign.Motion.accordionOpen, reduceMotion: reduceMotion), value: enableTo)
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
  let dialogAPI: DialogAPI

  @StateObject private var audioPlayer: HistoryAudioPlayer
  @State private var audioURL: URL?
  @State private var repolishedPreview: String?
  @State private var repolishError: String?
  @State private var repolishSteps: [AIProcessingStep] = []
  @State private var repolishStyleID: String?
  @State private var repolishTask: Task<Void, Never>?
  @State private var repolishing = false
  @State private var retranscribing = false
  @State private var retranscribeError: String?
  @State private var copiedSlot: String?
  @State private var copyResetTask: Task<Void, Never>?
  @Environment(\.dismiss) private var dismiss

  init(
    entry: CoreHistoryEntry,
    content: ContentLibraryUseCase,
    providers: ProviderConfigUseCase,
    audioSession: AudioSessionCoordinator,
    dialogAPI: DialogAPI
  ) {
    self.entry = entry
    self.content = content
    self.providers = providers
    self.dialogAPI = dialogAPI
    _audioPlayer = StateObject(wrappedValue: HistoryAudioPlayer(audioSession: audioSession))
  }

  private var liveEntry: CoreHistoryEntry {
    content.historyState.value?.first(where: { $0.id == entry.id }) ?? entry
  }

  private var availableStyles: [InstalledStyle] {
    (content.installedStylesState.value?.packs ?? []).filter { $0.enabled && !$0.isRaw }
  }

  var body: some View {
    ScrollView {
      AdaptivePaneContainer(maxReadableWidth: 680) {
        VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        // Processed / Final Result Card
        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "处理结果")
          RigidCardContainer {
            VStack(alignment: .leading, spacing: 12) {
              Text(liveEntry.displayText.isEmpty ? "尚未生成文字。" : liveEntry.displayText)
                .font(.body)
                .foregroundStyle(AppDesign.ink)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)

              LiquidGlassGroup(spacing: 10) {
                HStack(spacing: 10) {
                  Button {
                    copyWithFeedback(liveEntry.displayText, slot: "final")
                  } label: {
                    InlineCopyFeedbackLabel(
                      copied: copiedSlot == "final",
                      title: NSLocalizedString("复制", comment: ""),
                      copiedTitle: NSLocalizedString("已复制", comment: ""),
                      iconSize: 14
                    )
                    .foregroundStyle(copiedSlot == "final" ? AppDesign.success : AppDesign.accent)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 7)
                    .liquidGlassCapsule(
                      interactive: true,
                      tint: copiedSlot == "final" ? AppDesign.success : AppDesign.accent
                    )
                    .frame(minWidth: 44, minHeight: 44, alignment: .leading)
                    .contentShape(Rectangle())
                  }
                  .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
                  .disabled(liveEntry.displayText.isEmpty)
                  .accessibilityLabel(
                    copiedSlot == "final"
                      ? NSLocalizedString("已复制", comment: "")
                      : NSLocalizedString("复制", comment: "")
                  )

                  if providers.configuration.canPolish && !availableStyles.isEmpty {
                    Menu {
                      ForEach(availableStyles) { style in
                        Button(style.name) {
                          startRepolish(styleID: style.id, styleName: style.name)
                        }
                      }
                    } label: {
                      HStack(spacing: 5) {
                        KubaiLineIcon(.sparkles, size: 14, strokeWidth: 2.0)
                        Text("重新润色")
                          .font(.caption.weight(.semibold))
                          .lineLimit(1)
                      }
                      .foregroundStyle(AppDesign.ink)
                      .padding(.horizontal, 12)
                      .padding(.vertical, 7)
                      .liquidGlassCapsule(interactive: !repolishing)
                      .frame(minWidth: 44, minHeight: 44, alignment: .leading)
                      .contentShape(Rectangle())
                      .opacity(repolishing ? 0.55 : 1.0)
                    }
                    .disabled(repolishing)
                  }
                }
              }
            }
            .padding(16)
          }
        }

        // Re-polish Streaming AI Answer Card (Reserved Height + Progressive Steps + Stop / Copy / Retry)
        AnimatedHeightReveal(isExpanded: repolishing || repolishedPreview != nil || repolishError != nil) {
          StreamingAIAnswerCard(
            title: "重新润色",
            steps: repolishSteps,
            text: repolishedPreview ?? "",
            isStreaming: repolishing,
            errorMessage: repolishError,
            onStop: {
              repolishTask?.cancel()
              repolishTask = nil
              repolishing = false
              if repolishSteps.count >= 2 {
                repolishSteps[1].state = .failed
              }
            },
            onCopy: {
              guard let text = repolishedPreview, !text.isEmpty else { return }
              UIPasteboard.general.string = text
              dialogAPI.showToast("已复制", tone: .success)
            },
            onRetry: {
              if let styleID = repolishStyleID {
                let name = availableStyles.first(where: { $0.id == styleID })?.name ?? "当前风格"
                startRepolish(styleID: styleID, styleName: name)
              }
            }
          )
        }

        // Original Recognition Transcript
        AnimatedHeightReveal(
          isExpanded: !liveEntry.originalText.isEmpty && liveEntry.originalText != liveEntry.displayText
        ) {
          if !liveEntry.originalText.isEmpty && liveEntry.originalText != liveEntry.displayText {
            VStack(alignment: .leading, spacing: 0) {
              FlatSectionHeader(title: "识别原文")
              RigidCardContainer {
                VStack(alignment: .leading, spacing: 10) {
                  Text(liveEntry.originalText)
                    .font(.subheadline)
                    .foregroundStyle(AppDesign.inkSecondary)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                  Button {
                    copyWithFeedback(liveEntry.originalText, slot: "original")
                  } label: {
                    InlineCopyFeedbackLabel(
                      copied: copiedSlot == "original",
                      title: NSLocalizedString("复制", comment: ""),
                      copiedTitle: NSLocalizedString("已复制", comment: ""),
                      iconSize: 13
                    )
                    .foregroundStyle(copiedSlot == "original" ? AppDesign.success : AppDesign.accent)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .contentShape(Capsule())
                    .liquidGlassCapsule(
                      interactive: true,
                      tint: copiedSlot == "original" ? AppDesign.success : AppDesign.accent
                    )
                    .frame(minWidth: 44, minHeight: 44, alignment: .leading)
                  }
                  .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
                  .accessibilityLabel(
                    copiedSlot == "original"
                      ? NSLocalizedString("已复制", comment: "")
                      : NSLocalizedString("复制", comment: "")
                  )
                }
                .padding(16)
              }
            }
          }
        }

        // Retained Audio Playback & Retranscribe (Reserved on frame 0 when entry has recording -> zero 110pt jump!)
        if liveEntry.hasAudioRecording == true || audioURL != nil {
          VStack(alignment: .leading, spacing: 0) {
            FlatSectionHeader(title: "录音")
            RigidCardContainer {
              VStack(alignment: .leading, spacing: 8) {
                LiquidGlassGroup(spacing: 10) {
                  HStack(spacing: 12) {
                    Button {
                      guard let audioURL else { return }
                      AppHaptics.selection()
                      audioPlayer.togglePlay(url: audioURL)
                    } label: {
                      KubaiLineIcon(audioPlayer.isPlaying ? .stop : .play, size: 16, strokeWidth: 2.1)
                        .foregroundStyle(.white)
                        .frame(width: 40, height: 40)
                        .liquidGlassProminent(tint: AppDesign.accent, shape: Circle(), interactive: audioURL != nil)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                        .opacity(audioURL == nil ? 0.5 : 1.0)
                    }
                    .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
                    .disabled(audioURL == nil)

                    VStack(alignment: .leading, spacing: 3) {
                      Text(audioPlayer.isPlaying ? "停止播放" : "播放录音")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(AppDesign.ink)
                      // Always reserve duration line (Layout 1c) so pressing Play never jumps card height by 18pt!
                      Text(audioDurationLabel)
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(AppDesign.inkSecondary)
                        .lineLimit(1)
                        .frame(minWidth: 108, alignment: .leading)
                    }

                    Spacer()

                    if liveEntry.canExportAudio {
                      // Always reserve 44x44 share slot on frame 0 so async audioURL resolution never compresses the row.
                      if let audioURL {
                        ShareLink(item: audioURL) {
                          KubaiLineIcon(.share, size: 17, strokeWidth: 2.0)
                            .foregroundStyle(AppDesign.accent)
                            .frame(width: 36, height: 36)
                            .liquidGlassCircle(interactive: true, tint: AppDesign.accent)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                        }
                      } else {
                        KubaiLineIcon(.share, size: 17, strokeWidth: 2.0)
                          .foregroundStyle(AppDesign.accent.opacity(0.4))
                          .frame(width: 36, height: 36)
                          .liquidGlassCircle(interactive: false, tint: AppDesign.accent)
                          .frame(width: 44, height: 44)
                          .accessibilityHidden(true)
                      }
                    }

                    WidthHoldingActionButton(
                      title: "重试",
                      isBusy: retranscribing,
                      style: .glass(tint: AppDesign.accent),
                      height: 30,
                      horizontalPadding: 12,
                      font: .caption.weight(.semibold)
                    ) {
                      Task { await runRetranscribe() }
                    }
                  }
                }

                AnimatedHeightReveal(isExpanded: audioPlayer.error != nil) {
                  if let message = audioPlayer.error {
                    Text(message)
                      .font(.caption)
                      .foregroundStyle(AppDesign.danger)
                      .frame(maxWidth: .infinity, alignment: .leading)
                  }
                }

                AnimatedHeightReveal(isExpanded: !(retranscribeError ?? "").isEmpty) {
                  if let err = retranscribeError, !err.isEmpty {
                    Text(err)
                      .font(.caption)
                      .foregroundStyle(AppDesign.danger)
                      .frame(maxWidth: .infinity, alignment: .leading)
                  }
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
            detailRow(title: "状态", value: liveEntry.statusTitle)
            if let failureMessage = liveEntry.providerFailureMessage {
              FlatRowDivider()
              detailRow(title: NSLocalizedString("失败原因", comment: ""), value: failureMessage)
            }
            FlatRowDivider()
            detailRow(title: "日期", value: liveEntry.date?.formatted(date: .abbreviated, time: .shortened) ?? liveEntry.createdAt)
            if let ms = liveEntry.durationMs {
              FlatRowDivider()
              detailRow(title: "时长", value: HistoryFormatting.duration(ms))
            }
            if let provider = liveEntry.asrProvider, !provider.isEmpty {
              FlatRowDivider()
              detailRow(title: "语音识别引擎", value: localizedHistoryProviderTitle(provider))
            }
            if let llm = liveEntry.llmProvider, !llm.isEmpty {
              FlatRowDivider()
              detailRow(title: "润色模型", value: localizedHistoryProviderTitle(llm))
            }
          }
        }
      }
      .padding(.vertical, AppDesign.Space.page)
      .padding(.bottom, 24)
      }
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
            let pendingID = content.scheduleDeleteHistory(ids: [entry.id], delay: nil)
            Task { await content.commitPendingDeletion(id: pendingID) }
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
      repolishTask?.cancel()
      repolishTask = nil
      copyResetTask?.cancel()
      copyResetTask = nil
      copiedSlot = nil
      audioPlayer.stop()
    }
  }

  private func copyWithFeedback(_ text: String, slot: String) {
    guard !text.isEmpty else { return }
    AppHaptics.selection()
    UIPasteboard.general.string = text
    copiedSlot = slot
    VoiceOverAnnouncer.announce(NSLocalizedString("已复制", comment: ""))
    dialogAPI.showToast("已复制", tone: .success)
    copyResetTask?.cancel()
    copyResetTask = Task { @MainActor in
      try? await Task.sleep(for: .milliseconds(1500))
      guard !Task.isCancelled else { return }
      if copiedSlot == slot {
        copiedSlot = nil
      }
    }
  }

  private var audioDurationLabel: String {
    if audioPlayer.duration > 0 {
      return "\(Int(audioPlayer.currentTime)) 秒 / \(Int(audioPlayer.duration)) 秒"
    }
    if let ms = liveEntry.durationMs, ms > 0 {
      return "0 秒 / \(max(1, Int((Double(ms) / 1000.0).rounded()))) 秒"
    }
    return audioURL == nil ? "准备中…" : "点击播放"
  }

  private func detailRow(title: String, value: String) -> some View {
    HStack(alignment: .firstTextBaseline, spacing: 12) {
      Text(title)
        .font(.subheadline)
        .foregroundStyle(AppDesign.inkSecondary)
      Spacer(minLength: 8)
      Text(value)
        .font(.subheadline)
        .foregroundStyle(AppDesign.ink)
        .multilineTextAlignment(.trailing)
        .fixedSize(horizontal: false, vertical: true)
    }
    .padding(.horizontal, 16)
    .padding(.vertical, 10)
    .frame(minHeight: 46)
  }

  private func startRepolish(styleID: String, styleName: String) {
    repolishTask?.cancel()
    repolishStyleID = styleID
    repolishError = nil
    repolishedPreview = ""
    repolishing = true
    repolishSteps = [
      AIProcessingStep(id: "read", title: "读取历史原文", state: .done),
      AIProcessingStep(id: "polish", title: "按「\(styleName)」整理中…", state: .active),
    ]
    repolishTask = Task { @MainActor in
      defer { repolishing = false }
      do {
        let result = try await content.repolishHistory(id: entry.id, stylePackID: styleID)
        guard !Task.isCancelled else { return }
        repolishSteps[1].state = .done
        repolishedPreview = result
        VoiceOverAnnouncer.announce("重新润色完成")
      } catch is CancellationError {
        return
      } catch {
        guard !Task.isCancelled else { return }
        repolishSteps[1].state = .failed
        repolishError = error.localizedDescription
        VoiceOverAnnouncer.announce("重新润色失败")
      }
    }
  }

  private func runRetranscribe() async {
    retranscribing = true
    retranscribeError = nil
    defer { retranscribing = false }
    do {
      _ = try await content.retranscribeHistory(id: entry.id)
      dialogAPI.showToast("识别完成", tone: .success)
    } catch {
      retranscribeError = error.localizedDescription
      VoiceOverAnnouncer.announce("重新识别失败")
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
