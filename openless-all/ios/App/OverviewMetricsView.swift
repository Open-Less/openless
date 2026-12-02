import SwiftUI

struct OverviewSummaryCard: View {
  let history: [CoreHistoryEntry]
  let activity: [CoreActivityDay]
  let onOpenHistory: () -> Void

  private var totalCharacters: UInt64 {
    if !activity.isEmpty { return HistoryFormatting.sum(activity.map(\.chars)) }
    return HistoryFormatting.sum(history.map { $0.characterCount ?? UInt64($0.finalText.unicodeScalars.count) })
  }

  var body: some View {
    Button(action: onOpenHistory) {
      HStack(alignment: .top, spacing: 8) {
        column("输入总字数", value: totalCharacters, unit: "字")
        column("累计记录", value: UInt64(history.count), unit: "条")
        column("节省时间", value: UInt64((Double(totalCharacters) / 55).rounded()), unit: "分钟")
      }
      .padding(.vertical, 18)
      .padding(.horizontal, 14)
      .flatCard(cornerRadius: 22, padding: 0)
    }
    .buttonStyle(.plain)
    .accessibilityHint(Text("查看历史记录"))
  }

  private func column(_ title: LocalizedStringKey, value: UInt64, unit: LocalizedStringKey) -> some View {
    VStack(spacing: 6) {
      Text(title).font(.footnote.weight(.medium)).foregroundStyle(AppDesign.inkSecondary)
      ViewThatFits(in: .horizontal) {
        HStack(alignment: .firstTextBaseline, spacing: 3) { number(value); unitLabel(unit) }
        VStack(spacing: 2) { number(value); unitLabel(unit) }
      }
    }
    .frame(maxWidth: .infinity)
    .multilineTextAlignment(.center)
    .accessibilityElement(children: .combine)
  }

  private func number(_ value: UInt64) -> some View {
    Text(value, format: .number)
      .font(.title2.bold().monospacedDigit())
      .foregroundStyle(AppDesign.ink)
      .lineLimit(1)
      .minimumScaleFactor(0.65)
  }

  private func unitLabel(_ unit: LocalizedStringKey) -> some View {
    Text(unit).font(.footnote).foregroundStyle(AppDesign.inkSecondary)
  }
}

struct OverviewMetricsView: View {
  let activity: [CoreActivityDay]

  enum Period: Int, CaseIterable, Identifiable {
    case week = 7
    case month = 30
    var id: Int { rawValue }
    var title: String { self == .week ? "近 7 天" : "近 30 天" }
  }

  enum Metric: String, CaseIterable, Identifiable {
    case count, chars, duration
    var id: String { rawValue }
    var title: String {
      switch self {
      case .count: "记录"
      case .chars: "字数"
      case .duration: "时长"
      }
    }
  }

  @State private var period: Period = .week
  @State private var metric: Metric = .count
  @Environment(\.locale) private var locale

  private var points: [ActivityPoint] {
    HistoryFormatting.series(activity, period: period.rawValue)
  }

  private var heatmap: AnnualHeatmapSummary {
    HistoryFormatting.heatmap(activity, weekCount: 18, locale: locale)
  }

  var body: some View {
    VStack(spacing: AppDesign.Space.item) {
      trendChartCard
      heatmapCard
    }
  }

  private var trendChartCard: some View {
    let values = points.map { value(for: $0) }
    let maxVal = max(1, values.max() ?? 1)
    let sumVal = values.reduce(0, +)
    let avgVal = points.isEmpty ? 0 : Double(sumVal) / Double(points.count)

    return VStack(alignment: .leading, spacing: 14) {
      HStack {
        VStack(alignment: .leading, spacing: 2) {
          Text("活动趋势")
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(AppDesign.ink)
          Text("日均 \(formattedAverage(avgVal))")
            .font(.caption)
            .foregroundStyle(AppDesign.inkSecondary)
        }
        Spacer()
        HStack(spacing: 4) {
          ForEach(Period.allCases) { item in
            let selected = period == item
            Button {
              AppHaptics.selection()
              withAnimation(AppDesign.Motion.quickSpring) { period = item }
            } label: {
              Text(item.title)
                .font(.caption.weight(selected ? .semibold : .medium))
                .foregroundStyle(selected ? .white : AppDesign.inkSecondary)
                .padding(.horizontal, 10)
                .padding(.vertical, 5)
                .background(Capsule().fill(selected ? AppDesign.accent : AppDesign.surfaceSecondary))
            }
            .buttonStyle(.plain)
          }
        }
      }

      HStack(alignment: .bottom, spacing: period == .week ? 10 : 3) {
        ForEach(points) { point in
          let v = value(for: point)
          let ratio = CGFloat(v) / CGFloat(maxVal)
          VStack(spacing: 6) {
            RoundedRectangle(cornerRadius: period == .week ? 6 : 3, style: .continuous)
              .fill(v > 0 ? AppDesign.accent : AppDesign.surfaceSecondary)
              .frame(height: max(6, ratio * 84))
              .frame(maxWidth: .infinity)
            if period == .week {
              Text(shortDayLabel(point.date))
                .font(.caption2)
                .foregroundStyle(AppDesign.inkTertiary)
                .lineLimit(1)
            }
          }
        }
      }
      .frame(height: period == .week ? 104 : 88, alignment: .bottom)

      SlidingSegmentPicker(options: Metric.allCases, selection: $metric) { LocalizedStringKey($0.title) }
    }
    .flatCard()
  }

  private var heatmapCard: some View {
    VStack(alignment: .leading, spacing: 12) {
      HStack {
        Text("\(heatmap.year) 活动热力")
          .font(.subheadline.weight(.semibold))
          .foregroundStyle(AppDesign.ink)
        Spacer()
        Text("活跃 \(heatmap.activeDays) 天 · 峰值 \(heatmap.peakDayCount)")
          .font(.caption)
          .foregroundStyle(AppDesign.inkSecondary)
      }

      ScrollView(.horizontal, showsIndicators: false) {
        HStack(alignment: .top, spacing: 4) {
          ForEach(heatmap.weeks) { week in
            VStack(spacing: 4) {
              ForEach(week.days) { day in
                RoundedRectangle(cornerRadius: 3, style: .continuous)
                  .fill(heatmapColor(level: day.level))
                  .frame(width: 12, height: 12)
              }
            }
          }
        }
        .padding(.vertical, 2)
      }
    }
    .flatCard()
  }

  private func value(for point: ActivityPoint) -> UInt64 {
    switch metric {
    case .count: point.count
    case .chars: point.chars
    case .duration: point.durationMs / 1000
    }
  }

  private func formattedAverage(_ avg: Double) -> String {
    switch metric {
    case .count: String(format: "%.1f 条", avg)
    case .chars: String(format: "%.0f 字", avg)
    case .duration: String(format: "%.0f 秒", avg)
    }
  }

  private func formattedCount(_ count: UInt64) -> String {
    let formatter = NumberFormatter()
    formatter.numberStyle = .decimal
    return formatter.string(from: NSNumber(value: count)) ?? "\(count)"
  }

  private func shortDayLabel(_ date: Date) -> String {
    let formatter = DateFormatter()
    formatter.locale = locale
    formatter.dateFormat = "E"
    return formatter.string(from: date)
  }

  private func heatmapColor(level: Int) -> Color {
    switch level {
    case 0: AppDesign.surfaceSecondary
    case 1: AppDesign.accent.opacity(0.28)
    case 2: AppDesign.accent.opacity(0.52)
    case 3: AppDesign.accent.opacity(0.76)
    default: AppDesign.accent
    }
  }
}
