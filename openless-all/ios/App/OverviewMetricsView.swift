import Charts
import OpenLessShared
import SwiftUI
import UIKit

struct OverviewMetricsView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var library: ProductLibrary
  var onOpenHistory: () -> Void = {}
  var onOpenInstallation: () -> Void = {}

  @ObservedObject private var dialogAPI = DialogAPI.shared
  @StateObject private var loadGate = DelayedLoadingGate()
  @EnvironmentObject private var interfacePreferences: InterfacePreferences
  @Environment(\.dynamicTypeSize) private var typeSize
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var period = 7
  @State private var metric = Metric.count
  @State private var selectedChartIndex: Int?
  @State private var selectedHeatmapDay: HeatmapDayCell?
  @State private var copiedEntryID: String?
  @State private var metricMenuFrame = ViewFrameBox()
  @State private var dayToken = Calendar.current.startOfDay(for: Date())
  @State private var cachedToday = TodayMetrics(history: [])
  @State private var cachedPoints: [ActivityPoint] = []
  @State private var cachedHeatmap = AnnualHeatmapSummary(year: 2026, totalCount: 0, activeDays: 0, peakDayCount: 0, dailyAverage: 0, weeks: [])
  @State private var cachedVisibleHistoryCount = 0
  @State private var cachedRecentEntries: [CoreHistoryEntry] = []

  private enum Metric: String, CaseIterable {
    case count = "记录", characters = "字数", duration = "时长"
    func value(_ point: ActivityPoint) -> UInt64 {
      switch self {
      case .count: point.count
      case .characters: point.chars
      case .duration: point.durationMs
      }
    }
    func displayTitle(includeUnit: Bool = false) -> String {
      if self == .duration && includeUnit { return "时长（分钟）" }
      return rawValue
    }
  }

  private var localizer: InterfaceLocalizer { interfacePreferences.localizer }
  private var today: TodayMetrics { cachedToday }
  private var points: [ActivityPoint] { cachedPoints }
  private var total: UInt64 { HistoryFormatting.sum(cachedPoints.map { metric.value($0) }) }
  private var heatmap: AnnualHeatmapSummary { cachedHeatmap }
  private var recentEntries: [CoreHistoryEntry] { cachedRecentEntries }

  private var cacheFingerprint: Int {
    var hasher = Hasher()
    hasher.combine(period)
    hasher.combine(interfacePreferences.locale.identifier)
    hasher.combine(dayToken)
    hasher.combine(TimeZone.current.identifier)
    hasher.combine(library.history.count)
    for entry in library.history {
      hasher.combine(entry.id)
      hasher.combine(entry.createdAt)
      hasher.combine(entry.finalText.count)
      hasher.combine(entry.rawTranscript.count)
      hasher.combine(entry.durationMs)
    }
    hasher.combine(library.activity.count)
    for bucket in library.activity {
      hasher.combine(bucket.date)
      hasher.combine(bucket.count)
      hasher.combine(bucket.chars)
      hasher.combine(bucket.durationMs)
    }
    for deletedID in dialogAPI.optimisticDeletedIDs.sorted() {
      hasher.combine(deletedID)
    }
    return hasher.finalize()
  }

  private func recomputeAggregates() {
    let visible = library.history.filter { !dialogAPI.isOptimisticallyDeleted("hist-\($0.id)") }
    cachedVisibleHistoryCount = visible.count
    cachedRecentEntries = Array(visible.prefix(3))
    cachedToday = TodayMetrics(history: visible)
    cachedPoints = HistoryFormatting.series(library.activity, period: period)
    cachedHeatmap = HistoryFormatting.heatmap(library.activity, weekCount: 18, locale: interfacePreferences.locale)
  }

  private var dailyAverageText: String {
    guard library.hasLoaded else { return localizer.text("日均 —") }
    let divisor = Double(max(1, period))
    switch metric {
    case .count:
      let avg = Double(total) / divisor
      return String(format: localizer.text("日均 %.1f 段"), avg)
    case .characters:
      let avg = Int((Double(total) / divisor).rounded())
      return String(format: localizer.text("日均 %@ 字"), avg.formatted())
    case .duration:
      let mins = (Double(total) / 60_000.0) / divisor
      return String(format: localizer.text("日均 %.1f 分钟"), mins)
    }
  }

  private func styleName(for entry: CoreHistoryEntry) -> String? {
    guard let id = entry.stylePackId, !id.isEmpty else { return nil }
    if let match = library.styles.first(where: { $0.id == id }) { return match.name }
    if id == "builtin.raw" { return "原文" }
    return nil
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 16) {
      Text("概览")
        .font(.system(size: 20, weight: .semibold))
        .tracking(-0.3)
        .accessibilityAddTraits(.isHeader)
        .accessibilityIdentifier("overviewHeading")

      if library.error != nil {
        EmptyState(
          illustration: .alert,
          size: .card,
          title: "无法载入统计",
          actionTitle: "重试",
          retrying: library.loading
        ) {
          Task { await library.refresh() }
        }
        .productCard(padding: 4)
      }

      metricsCard
      trendChartCard
      heatmapCard
      recentHistoryCard
    }
    .onAppear {
      dayToken = Calendar.current.startOfDay(for: Date())
      recomputeAggregates()
      loadGate.update(loading: !library.hasLoaded && library.error == nil)
    }
    .onChange(of: !library.hasLoaded && library.error == nil) { loading in
      loadGate.update(loading: loading)
    }
    .onReceive(NotificationCenter.default.publisher(for: UIApplication.significantTimeChangeNotification)) { _ in
      dayToken = Calendar.current.startOfDay(for: Date())
    }
    .onChange(of: cacheFingerprint) { _ in recomputeAggregates() }
  }

  // MARK: - Today 2x2 Metrics Card

  private var metricsCard: some View {
    let tiles: [AnyView] = [
      AnyView(tile("今日字数", value: today.characters.formatted(), detail: nil, id: "overviewTodayCharacters")),
      AnyView(tile("今日时长", value: localizer.duration(seconds: Int(today.durationMs / 1000)), detail: localizer.recordCount(today.count), id: "overviewTodayDuration")),
      AnyView(tile("段均时长", value: localizer.duration(seconds: Int(today.averageDurationMs / 1000)), detail: nil, id: "overviewAverage")),
      AnyView(tile("累计记录", value: cachedVisibleHistoryCount.formatted(), detail: nil, id: "overviewRecords")),
    ]
    return Group {
      if typeSize.isAccessibilitySize {
        VStack(spacing: 0) {
          ForEach(0..<4, id: \.self) { index in
            if index > 0 { Divider().overlay(AppDesign.outline) }
            tiles[index]
          }
        }
      } else {
        VStack(spacing: 0) {
          HStack(spacing: 0) {
            tiles[0]
            Divider().overlay(AppDesign.outline)
            tiles[1]
          }
          Divider().overlay(AppDesign.outline)
          HStack(spacing: 0) {
            tiles[2]
            Divider().overlay(AppDesign.outline)
            tiles[3]
          }
        }
      }
    }
    .fixedSize(horizontal: false, vertical: true)
    .groupedInsetCard()
  }

  private func tile(_ title: String, value: String, detail: String?, id: String) -> some View {
    VStack(alignment: .leading, spacing: 6) {
      Text(LocalizedStringKey(title))
        .font(.caption)
        .foregroundStyle(AppDesign.ink2)
      Text(library.hasLoaded ? value : "—")
        .font(.system(size: 20, weight: .semibold))
        .monospacedDigit()
        .fixedSize(horizontal: false, vertical: true)
        .accessibilityIdentifier(id)
      if let detail {
        Text(detail)
          .font(.caption2)
          .monospacedDigit()
          .foregroundStyle(AppDesign.ink2)
          .fixedSize(horizontal: false, vertical: true)
      }
    }
    .frame(maxWidth: .infinity, minHeight: 62, alignment: .topLeading)
    .padding(AppDesign.Space.card)
  }

  // MARK: - 7/30 Day Trend Chart Card

  private var trendChartCard: some View {
    VStack(alignment: .leading, spacing: 14) {
      OpenLessSegmentedControl(
        items: [(7, "近 7 天"), (30, "近 30 天")],
        selection: $period,
        hapticsEnabled: controller.preferences.haptics
      )
      .accessibilityIdentifier("overviewPeriod")
      .onChange(of: period) { _ in selectedChartIndex = nil }

      HStack(alignment: .top, spacing: 8) {
        VStack(alignment: .leading, spacing: 4) {
          Text(library.hasLoaded ? (metric == .duration ? localizer.duration(seconds: Int(total / 1000)) : total.formatted()) : "—")
            .font(.system(size: 22, weight: .semibold))
            .monospacedDigit()
            .contentTransition(.numericText())
            .accessibilityIdentifier("overviewPeriodTotal")
          Text(dailyAverageText)
            .font(.caption)
            .monospacedDigit()
            .foregroundStyle(AppDesign.ink2)
        }
        Spacer(minLength: 8)
        Button {
          InterfaceFeedback.selectionChanged(enabled: controller.preferences.haptics)
          dialogAPI.menu(
            "overviewMetricMenu",
            anchor: metricMenuFrame.globalFrame,
            origin: .topTrailing,
            width: 168,
            items: Metric.allCases.map { candidate in
              DialogAPI.MenuItem(
                title: candidate.rawValue,
                selected: metric == candidate
              ) {
                withAnimation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion)) {
                  metric = candidate
                  selectedChartIndex = nil
                }
              }
            }
          )
        } label: {
          HStack(spacing: 4) {
            Text(LocalizedStringKey(metric.displayTitle(includeUnit: true)))
              .font(.subheadline.weight(.medium))
              .foregroundStyle(AppDesign.accent)
            KubaiIconView(.chevD, size: 13, strokeWidth: 2, color: AppDesign.accent)
          }
          .padding(.horizontal, 14)
          .padding(.vertical, 8)
          .background(AppDesign.accentSoft, in: Capsule(style: .continuous))
        }
        .buttonStyle(PressFeedbackStyle())
        .background(FrameCaptureAnchor(box: metricMenuFrame))
        .accessibilityLabel("统计指标")
        .accessibilityIdentifier("overviewMetricMenu")
      }

      if library.hasLoaded && total == 0 {
        EmptyState(
          illustration: .chart,
          size: .card,
          title: "暂无趋势数据",
          actionTitle: "添加键盘",
          action: onOpenInstallation
        )
      } else {
        interactiveChart
      }
    }
    .productCard()
  }

  private var interactiveChart: some View {
    Chart(Array(points.enumerated()), id: \.offset) { index, point in
      let yVal = metric == .duration ? Double(point.durationMs) / 60_000.0 : Double(metric.value(point))
      BarMark(
        x: .value("日期", point.date, unit: .day),
        y: .value(metric.rawValue, yVal)
      )
      .foregroundStyle(
        selectedChartIndex == nil || selectedChartIndex == index
          ? AppDesign.accent
          : AppDesign.accent.opacity(0.32)
      )
      .cornerRadius(4)
      .accessibilityLabel(point.date.formatted(date: .abbreviated, time: .omitted))
      .accessibilityValue(formattedPointValue(point))

      if let selectedChartIndex, selectedChartIndex == index {
        RuleMark(x: .value("选中", point.date, unit: .day))
          .foregroundStyle(AppDesign.accent.opacity(0.45))
          .lineStyle(StrokeStyle(lineWidth: 1, dash: [3, 3]))
      }
    }
    .chartXAxis {
      AxisMarks(values: .stride(by: .day, count: period == 7 ? 2 : 7)) { _ in
        AxisValueLabel(format: .dateTime.month().day())
          .font(.caption2)
      }
    }
    .chartYAxis {
      AxisMarks(position: .leading, values: .automatic(desiredCount: 3)) { _ in
        AxisGridLine(stroke: StrokeStyle(lineWidth: 0.5))
          .foregroundStyle(AppDesign.outline)
        AxisValueLabel()
          .font(.caption2)
      }
    }
    .chartOverlay { proxy in
      GeometryReader { geo in
        ZStack(alignment: .topLeading) {
          Rectangle()
            .fill(.clear)
            .contentShape(Rectangle())
            .gesture(
              DragGesture(minimumDistance: 0)
                .onChanged { value in
                  guard !points.isEmpty else { return }
                  let plotFrame = geo[proxy.plotAreaFrame]
                  let relativeX = value.location.x - plotFrame.origin.x
                  guard relativeX >= 0, relativeX <= plotFrame.width else { return }
                  let fraction = relativeX / max(1, plotFrame.width)
                  let idx = min(points.count - 1, max(0, Int(fraction * CGFloat(points.count))))
                  if selectedChartIndex != idx {
                    selectedChartIndex = idx
                    InterfaceFeedback.selectionChanged(enabled: controller.preferences.haptics)
                  }
                }
                .onEnded { _ in
                  DispatchQueue.main.asyncAfter(deadline: .now() + 1.8) {
                    withAnimation(ProductMotion.resolve(ProductMotion.exit, reduce: reduceMotion)) {
                      selectedChartIndex = nil
                    }
                  }
                }
            )

          if let idx = selectedChartIndex, points.indices.contains(idx) {
            let point = points[idx]
            let plotFrame = geo[proxy.plotAreaFrame]
            let step = plotFrame.width / CGFloat(max(1, points.count))
            let rawX = plotFrame.origin.x + step * (CGFloat(idx) + 0.5)
            let clampedX = min(max(rawX, 58), geo.size.width - 58)
            VStack(spacing: 2) {
              Text(point.date.formatted(.dateTime.month().day()))
                .font(.caption2)
                .foregroundStyle(AppDesign.ink2)
              Text(formattedPointValue(point))
                .font(.caption.weight(.semibold))
                .monospacedDigit()
                .foregroundStyle(.primary)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .liquidGlass(in: RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous))
            .position(x: clampedX, y: 18)
            .transition(.opacity)
          }
        }
      }
    }
    .frame(height: 132)
    .animation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion), value: "\(period)-\(metric.rawValue)")
    .accessibilityIdentifier("overviewActivityChart")
  }

  private func formattedPointValue(_ point: ActivityPoint) -> String {
    switch metric {
    case .count: return String(format: localizer.text("%lld 段"), Int64(point.count))
    case .characters: return String(format: localizer.text("%@ 字"), point.chars.formatted())
    case .duration: return String(format: localizer.text("%.1f 分钟"), Double(point.durationMs) / 60_000.0)
    }
  }

  // MARK: - Annual Activity Heatmap Card

  private var heatmapCard: some View {
    let total = String(format: localizer.text("%@ · %@ 次"), String(heatmap.year), heatmap.totalCount.formatted())
    let stats = [
      ("\(heatmap.activeDays)", "活跃天数"),
      ("\(heatmap.peakDayCount)", "单日最高"),
      (String(format: "%.1f", heatmap.dailyAverage), "日均次数"),
    ]
    let months = heatmap.weeks.enumerated().compactMap { index, week in
      week.monthLabel.map { (index: index, label: $0) }
    }
    return VStack(alignment: .leading, spacing: 12) {
      ViewThatFits(in: .horizontal) {
        HStack(spacing: 8) {
          heatmapTitle
          heatmapSelection
          Spacer(minLength: 4)
          heatmapTotal(total)
        }
        .fixedSize(horizontal: true, vertical: false)

        VStack(alignment: .leading, spacing: 6) {
          heatmapTitle
          heatmapTotal(total)
          heatmapSelection
        }
      }
      .frame(maxWidth: .infinity, alignment: .leading)

      let kpiLayout = typeSize.isAccessibilitySize
        ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
        : AnyLayout(HStackLayout(alignment: .top, spacing: 12))
      kpiLayout {
        ForEach(stats, id: \.1) { value, label in
          heatmapKPI(value: value, label: label)
        }
      }

      if library.hasLoaded && heatmap.totalCount == 0 {
        EmptyState(
          illustration: .clock,
          size: .card,
          title: "暂无年度活动"
        )
      } else if !heatmap.weeks.isEmpty {
        HeatmapGridLayout(monthColumns: months.map(\.index)) {
          ForEach(months, id: \.index) { month in
            Text(month.label)
              .font(.caption2)
              .foregroundStyle(AppDesign.ink2)
              .lineLimit(1)
              .minimumScaleFactor(0.7)
          }
          ForEach(heatmap.weeks) { week in
            VStack(spacing: HeatmapGridLayout.gap) {
              ForEach(week.days) { day in
                heatmapCell(day)
              }
            }
          }
        }

        HStack(spacing: 4) {
          Text("少").font(.caption2).foregroundStyle(AppDesign.ink2)
          ForEach(0..<5, id: \.self) { level in
            RoundedRectangle(cornerRadius: 2.5, style: .continuous)
              .fill(heatmapColor(level: level))
              .frame(width: 10, height: 10)
          }
          Text("多").font(.caption2).foregroundStyle(AppDesign.ink2)
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
      }
    }
    .productCard()
    .accessibilityIdentifier("overviewActivityHeatmap")
  }

  private var heatmapTitle: some View {
    Text("年度活动").font(.callout.weight(.semibold))
  }

  private func heatmapTotal(_ total: String) -> some View {
    Text(total).font(.caption).monospacedDigit().foregroundStyle(AppDesign.ink2)
  }

  @ViewBuilder private var heatmapSelection: some View {
    if let selected = selectedHeatmapDay {
      HStack(spacing: 5) {
        Text(selected.date.formatted(.dateTime.month().day()))
          .foregroundStyle(AppDesign.ink2)
        Text(String(format: localizer.text("%lld 次"), Int64(selected.count)))
          .fontWeight(.semibold)
          .foregroundStyle(AppDesign.accent)
      }
      .font(.caption2)
      .monospacedDigit()
      .padding(.horizontal, 8)
      .padding(.vertical, 3)
      .background(AppDesign.accentSoft, in: Capsule())
      .transition(.opacity)
    }
  }

  private func heatmapCell(_ day: HeatmapDayCell) -> some View {
    let shape = RoundedRectangle(cornerRadius: 3, style: .continuous)
    return Button {
      InterfaceFeedback.selectionChanged(enabled: controller.preferences.haptics)
      let nextDay = selectedHeatmapDay?.id == day.id ? nil : day
      withAnimation(ProductMotion.resolve(nextDay != nil ? ProductMotion.enter : ProductMotion.exit, reduce: reduceMotion)) {
        selectedHeatmapDay = nextDay
      }
    } label: {
      shape.fill(heatmapColor(level: day.level))
        .aspectRatio(1, contentMode: .fit)
        .overlay {
          shape.strokeBorder(selectedHeatmapDay?.id == day.id ? AppDesign.accent : Color.clear, lineWidth: 1.5)
        }
    }
    .buttonStyle(.plain)
    .accessibilityLabel(
      "\(day.date.formatted(.dateTime.month().day())) " +
      String(format: localizer.text("%lld 次"), Int64(day.count))
    )
  }

  private func heatmapKPI(value: String, label: String) -> some View {
    VStack(alignment: .leading, spacing: 2) {
      Text(value)
        .font(.headline)
        .monospacedDigit()
      Text(LocalizedStringKey(label))
        .font(.caption2)
        .foregroundStyle(AppDesign.ink2)
    }
    .frame(maxWidth: .infinity, alignment: .leading)
  }

  private func heatmapColor(level: Int) -> Color {
    switch level {
    case 0: Color.secondary.opacity(0.14)
    case 1: AppDesign.accent.opacity(0.28)
    case 2: AppDesign.accent.opacity(0.50)
    case 3: AppDesign.accent.opacity(0.76)
    default: AppDesign.accent
    }
  }

  // MARK: - Recent History Card

  private var recentHistoryCard: some View {
    VStack(alignment: .leading, spacing: 10) {
      Text("最近记录")
        .font(.callout.weight(.semibold))

      if !library.hasLoaded && library.error == nil {
        if loadGate.visible {
          VStack(alignment: .leading, spacing: 10) {
            SkeletonBar(width: 112, height: 12)
            SkeletonBar(height: 14)
            SkeletonBar(width: 184, height: 12)
          }
          .padding(.vertical, 6)
          .modifier(ShimmerModifier())
          .accessibilityHidden(true)
        }
      } else if recentEntries.isEmpty {
        EmptyState(size: .row, title: "暂无最近记录")
      } else {
        VStack(spacing: 0) {
          ForEach(Array(recentEntries.enumerated()), id: \.element.id) { index, entry in
            if index > 0 {
              Divider().overlay(AppDesign.outline).padding(.vertical, 10)
            }
            VStack(alignment: .leading, spacing: 6) {
              HStack(spacing: 8) {
                Group {
                  if let date = entry.date {
                    Text(verbatim: date.formatted(date: .abbreviated, time: .shortened))
                  } else {
                    Text("时间未知")
                  }
                }
                  .font(.caption)
                  .monospacedDigit()
                  .foregroundStyle(AppDesign.ink2)
                if let style = styleName(for: entry) {
                  Text(verbatim: style)
                    .font(.caption2.weight(.medium))
                    .foregroundStyle(AppDesign.accent)
                    .padding(.horizontal, 7)
                    .padding(.vertical, 2)
                    .background(AppDesign.accentSoft, in: Capsule())
                }
                Spacer(minLength: 4)
                Button {
                  UIPasteboard.general.string = entry.displayText
                  InterfaceFeedback.success(enabled: controller.preferences.haptics)
                  copiedEntryID = entry.id
                  DispatchQueue.main.asyncAfter(deadline: .now() + 1.6) {
                    if copiedEntryID == entry.id { copiedEntryID = nil }
                  }
                } label: {
                  KubaiIconView(
                    copiedEntryID == entry.id ? .check : .copy,
                    size: 16,
                    strokeWidth: 1.9,
                    color: copiedEntryID == entry.id ? AppDesign.success : AppDesign.accent,
                    secondaryColor: copiedEntryID == entry.id ? AppDesign.success : AppDesign.teal
                  )
                  .frame(width: 32, height: 32)
                  .contentShape(Rectangle())
                }
                .buttonStyle(PressFeedbackStyle())
                .accessibilityLabel("复制记录")
              }
              Button {
                dialogAPI.sheet("overview.recentHistoryDetail") {
                  HistoryDetailView(summary: entry, library: library, controller: controller)
                }
              } label: {
                Group {
                  if entry.displayText.isEmpty {
                    Text("暂无文字")
                  } else {
                    Text(verbatim: entry.displayText)
                  }
                }
                  .font(.subheadline)
                  .foregroundStyle(.primary)
                  .lineLimit(2)
                  .multilineTextAlignment(.leading)
                  .frame(maxWidth: .infinity, alignment: .leading)
              }
              .buttonStyle(.plain)
            }
          }
        }
      }
    }
    .productCard()
    .accessibilityIdentifier("overviewRecentHistory")
  }
}

/// Measures the seven rows at their actual column width and keeps month labels in a separate row.
private struct HeatmapGridLayout: Layout {
  static let gap: CGFloat = 3
  let monthColumns: [Int]

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    let size = columnSize(width: proposal.width, count: subviews.count - monthColumns.count)
    return CGSize(width: size.width, height: headerHeight(subviews) + 4 + 7 * size.cell + 6 * Self.gap)
  }

  func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
    let size = columnSize(width: bounds.width, count: subviews.count - monthColumns.count)
    let step = size.cell + Self.gap
    let labels = subviews.prefix(monthColumns.count)
    let header = headerHeight(subviews)
    var right = bounds.width
    // Pack from the trailing edge so even a label on the last week stays inside the card.
    for (label, column) in zip(labels, monthColumns).reversed() {
      let width = min(label.sizeThatFits(.unspecified).width, bounds.width / CGFloat(monthColumns.count) - 2)
      let x = max(0, min(CGFloat(column) * step, right - width))
      label.place(at: CGPoint(x: bounds.minX + x, y: bounds.minY), anchor: .topLeading,
                  proposal: ProposedViewSize(width: max(0, width), height: header))
      right = x - 2
    }
    for (index, column) in subviews.dropFirst(monthColumns.count).enumerated() {
      column.place(at: CGPoint(x: bounds.minX + CGFloat(index) * step, y: bounds.minY + header + 4),
                   anchor: .topLeading, proposal: ProposedViewSize(width: size.cell, height: nil))
    }
  }

  private func headerHeight(_ subviews: Subviews) -> CGFloat {
    subviews.prefix(monthColumns.count).map { $0.sizeThatFits(.unspecified).height }.max() ?? 0
  }

  private func columnSize(width: CGFloat?, count: Int) -> (width: CGFloat, cell: CGFloat) {
    let gaps = CGFloat(max(0, count - 1)) * Self.gap
    let ideal = CGFloat(count) * 14 + gaps
    let width = min(width ?? ideal, CGFloat(count) * 24 + gaps)
    let cell = max(0, floor((width - gaps) / CGFloat(max(1, count))))
    return (width, cell)
  }
}
