import OpenLessShared
import SwiftUI

// MARK: - L2 Overview (Home) Screen

struct HomeScreen: View {
  @ObservedObject var controller: AppController
  @ObservedObject var router: AppRouter

  @State private var heroIndex = 0
  @State private var trendPeriod: Int = 7
  @Environment(\.locale) private var locale

  private var library: ProductLibrary { controller.library }
  private var keyboardReady: Bool { controller.keyboardExtensionStatus?.hasFullAccess == true }

  private var totalInputCount: UInt64 {
    let fromActivity = HistoryFormatting.sum(library.activity.map(\.count))
    return max(fromActivity, UInt64(library.history.count))
  }

  private var totalCharacters: UInt64 {
    let fromActivity = HistoryFormatting.sum(library.activity.map(\.chars))
    let fromHistory = HistoryFormatting.sum(library.history.map { $0.characterCount ?? UInt64($0.finalText.unicodeScalars.count) })
    return max(fromActivity, fromHistory)
  }

  private var savedTimeText: String {
    let minutes = max(0, Int((Double(totalCharacters) / 55.0).rounded()))
    if minutes >= 60 {
      return "\(minutes / 60) 小时 \(minutes % 60) 分"
    }
    return "\(minutes) 分钟"
  }

  private var activityPoints: [ActivityPoint] {
    HistoryFormatting.series(library.activity, period: trendPeriod)
  }

  private var heatmap: AnnualHeatmapSummary {
    HistoryFormatting.heatmap(library.activity, weekCount: 16, locale: locale)
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        topBrandHeader

        heroShowcaseCarousel

        // Explicit keyboard setup entry (consistent across first-launch and active states)
        addKeyboardBanner

        // Strictly 2-Column Stats Card (总输入次数 & 节省时间)
        statsCard

        // 2x2 Quick Shortcuts Grid
        shortcutsGrid

        // Activity Trend & Heatmap
        trendAndHeatmapSection

        // Recent History
        recentHistorySection
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.top, 12)
      .padding(.bottom, 32)
    }
    .softScrollEdges()
    .refreshable {
      controller.refreshHistory()
    }
  }

  // MARK: - Header

  private var topBrandHeader: some View {
    HStack(spacing: 10) {
      OpenLessVectorLogo(size: 32)
      Text("OpenLess")
        .font(.system(size: 26, weight: .bold))
        .foregroundStyle(AppDesign.ink)

      Spacer()

      Button {
        router.push(.keyboardInstallation)
      } label: {
        HStack(spacing: 6) {
          Circle()
            .fill(keyboardReady ? AppDesign.success : Color.orange)
            .frame(width: 7, height: 7)
          Text(keyboardReady ? "键盘已就绪" : "添加键盘")
            .font(.caption.weight(.semibold))
            .foregroundStyle(keyboardReady ? AppDesign.inkSecondary : AppDesign.accent)
        }
        .padding(.horizontal, 12)
        .frame(height: 32)
        .background(Capsule().fill(keyboardReady ? AppDesign.surface : AppDesign.accentSoft))
        .overlay(Capsule().strokeBorder(AppDesign.cardBorder, lineWidth: 0.5))
      }
      .buttonStyle(.plain)
    }
  }

  // MARK: - Hero Carousel

  private var heroShowcaseCarousel: some View {
    VStack(spacing: 8) {
      TabView(selection: $heroIndex) {
        heroSlide(
          title: "OpenLess 键盘",
          subtitle: "原生布局与流式语音输入协同",
          illustration: { KeyboardHeroIllustration() }
        ) {
          router.push(.keyboardInstallation)
        }
        .tag(0)

        heroSlide(
          title: "即时润色与翻译",
          subtitle: "支持多风格改写与常用语言切换",
          illustration: { PolishHeroIllustration() }
        ) {
          router.push(.translation)
        }
        .tag(1)

        heroSlide(
          title: "端到端加密云同步",
          subtitle: "词典与个人风格安全跨设备同步",
          illustration: { CloudSyncHeroIllustration() }
        ) {
          router.push(.account)
        }
        .tag(2)
      }
      .tabViewStyle(.page(indexDisplayMode: .never))
      .frame(height: 136)

      HStack(spacing: 6) {
        ForEach(0..<3, id: \.self) { idx in
          Capsule()
            .fill(heroIndex == idx ? AppDesign.accent : AppDesign.inkTertiary.opacity(0.45))
            .frame(width: heroIndex == idx ? 16 : 6, height: 6)
            .animation(AppDesign.Motion.quickSpring, value: heroIndex)
        }
      }
      .frame(maxWidth: .infinity)
    }
  }

  private func heroSlide<Illustration: View>(
    title: String,
    subtitle: String,
    @ViewBuilder illustration: @escaping () -> Illustration,
    action: @escaping () -> Void
  ) -> some View {
    Button(action: action) {
      RigidCardContainer(shadowEnabled: true) {
        HStack(spacing: 12) {
          VStack(alignment: .leading, spacing: 6) {
            Text(title)
              .font(.headline.weight(.bold))
              .foregroundStyle(AppDesign.ink)
            Text(subtitle)
              .font(.footnote)
              .foregroundStyle(AppDesign.inkSecondary)
              .lineLimit(2)
              .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            HStack(spacing: 4) {
              Text("立即查看")
                .font(.caption.weight(.semibold))
              KubaiLineIcon(.chevR, size: 11, strokeWidth: 2.2)
            }
            .foregroundStyle(AppDesign.accent)
          }
          .frame(maxWidth: .infinity, alignment: .leading)

          illustration()
        }
        .padding(AppDesign.Space.card)
        .frame(height: 128)
      }
    }
    .buttonStyle(.plain)
  }

  // MARK: - Add Keyboard Entry

  private var addKeyboardBanner: some View {
    Button {
      router.push(.keyboardInstallation)
    } label: {
      RigidCardContainer(
        cornerRadius: AppDesign.Radius.panel,
        fillColor: keyboardReady ? AppDesign.surface : AppDesign.accentSoft,
        strokeColor: keyboardReady ? AppDesign.cardBorder : AppDesign.accent.opacity(0.35)
      ) {
        HStack(spacing: 12) {
          ZStack {
            RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous)
              .fill(AppDesign.accent.opacity(0.14))
              .frame(width: 40, height: 40)
            KubaiLineIcon(.keyboardPlus, size: 20)
              .foregroundStyle(AppDesign.accent)
          }
          VStack(alignment: .leading, spacing: 2) {
            Text("添加键盘")
              .font(.body.weight(.semibold))
              .foregroundStyle(AppDesign.ink)
            Text(keyboardReady ? "已启用完全访问权限，查看安装与试用" : "前往系统设置启用 OpenLess 键盘并开启完全访问")
              .font(.caption)
              .foregroundStyle(AppDesign.inkSecondary)
              .lineLimit(1)
          }
          Spacer()
          KubaiLineIcon(.chevR, size: 14)
            .foregroundStyle(AppDesign.inkTertiary)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
      }
    }
    .buttonStyle(.plain)
  }

  // MARK: - 2-Column Stats Card

  private var statsCard: some View {
    Button {
      AppHaptics.selection()
      router.push(.history)
    } label: {
      RigidCardContainer(shadowEnabled: true) {
        VStack(alignment: .leading, spacing: 14) {
          HStack {
            Text("输入概览")
              .font(.subheadline.weight(.semibold))
              .foregroundStyle(AppDesign.ink)
            Spacer()
            HStack(spacing: 4) {
              Text("历史记录")
                .font(.caption.weight(.medium))
              KubaiLineIcon(.chevR, size: 12)
            }
            .foregroundStyle(AppDesign.inkSecondary)
          }

          HStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 4) {
              Text("总输入次数")
                .font(.caption)
                .foregroundStyle(AppDesign.inkSecondary)
              Text("\(totalInputCount)")
                .font(.system(size: 28, weight: .bold, design: .rounded))
                .foregroundStyle(AppDesign.ink)
                .contentTransition(.numericText())
            }
            .frame(maxWidth: .infinity, alignment: .leading)

            Rectangle()
              .fill(AppDesign.separator.opacity(0.5))
              .frame(width: 0.5, height: 42)
              .padding(.horizontal, 14)

            VStack(alignment: .leading, spacing: 4) {
              Text("节省时间")
                .font(.caption)
                .foregroundStyle(AppDesign.inkSecondary)
              Text(savedTimeText)
                .font(.system(size: 28, weight: .bold, design: .rounded))
                .foregroundStyle(AppDesign.accent)
                .lineLimit(1)
                .minimumScaleFactor(0.7)
                .contentTransition(.numericText())
            }
            .frame(maxWidth: .infinity, alignment: .leading)
          }
        }
        .padding(AppDesign.Space.card)
      }
    }
    .buttonStyle(.plain)
  }

  // MARK: - 2x2 Quick Shortcuts

  private var shortcutsGrid: some View {
    VStack(alignment: .leading, spacing: 10) {
      FlatSectionHeader(title: "快捷入口")
      LazyVGrid(
        columns: [
          GridItem(.flexible(), spacing: 10),
          GridItem(.flexible(), spacing: 10),
        ],
        spacing: 10
      ) {
        shortcutTile(icon: .grid, title: "风格市场", tint: AppDesign.accent) {
          router.push(.styleMarket)
        }
        shortcutTile(icon: .translate, title: "翻译设置", tint: AppDesign.teal) {
          router.push(.translation)
        }
        shortcutTile(icon: .keyboard, title: "试用键盘", tint: AppDesign.manualGreen) {
          router.push(.keyboardTrial)
        }
        shortcutTile(icon: .mic, title: "语音设置", tint: Color.indigo) {
          router.push(.speechSettings)
        }
      }
    }
  }

  private func shortcutTile(
    icon: KubaiLineName,
    title: String,
    tint: Color,
    action: @escaping () -> Void
  ) -> some View {
    Button {
      AppHaptics.selection()
      action()
    } label: {
      RigidCardContainer(cornerRadius: AppDesign.Radius.panel) {
        HStack(spacing: 12) {
          ZStack {
            RoundedRectangle(cornerRadius: AppDesign.Radius.inner, style: .continuous)
              .fill(tint.opacity(0.14))
              .frame(width: 34, height: 34)
            KubaiLineIcon(icon, size: 17, strokeWidth: 1.9)
              .foregroundStyle(tint)
          }
          Text(title)
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(AppDesign.ink)
          Spacer(minLength: 4)
        }
        .padding(12)
      }
    }
    .buttonStyle(.plain)
  }

  // MARK: - Trend Chart & Annual Heatmap

  private var trendAndHeatmapSection: some View {
    VStack(spacing: AppDesign.Space.item) {
      RigidCardContainer {
        VStack(alignment: .leading, spacing: 12) {
          HStack {
            Text("近期趋势")
              .font(.subheadline.weight(.semibold))
              .foregroundStyle(AppDesign.ink)
            Spacer()
            Picker("周期", selection: $trendPeriod) {
              Text("7 天").tag(7)
              Text("30 天").tag(30)
            }
            .pickerStyle(.segmented)
            .frame(width: 120)
          }

          let maxCount = max(1, activityPoints.map(\.count).max() ?? 1)
          HStack(alignment: .bottom, spacing: trendPeriod == 7 ? 10 : 3) {
            ForEach(activityPoints) { point in
              let ratio = CGFloat(point.count) / CGFloat(maxCount)
              RoundedRectangle(cornerRadius: 3, style: .continuous)
                .fill(point.count > 0 ? AppDesign.accent : AppDesign.surfaceSecondary)
                .frame(maxWidth: .infinity)
                .frame(height: max(4, 54 * ratio))
            }
          }
          .frame(height: 58, alignment: .bottom)
        }
        .padding(AppDesign.Space.card)
      }

      RigidCardContainer {
        VStack(alignment: .leading, spacing: 10) {
          HStack {
            Text("\(heatmap.year) 活跃度")
              .font(.subheadline.weight(.semibold))
              .foregroundStyle(AppDesign.ink)
            Spacer()
            Text("活跃 \(heatmap.activeDays) 天 · 共 \(heatmap.totalCount) 次")
              .font(.caption)
              .foregroundStyle(AppDesign.inkSecondary)
          }

          HStack(spacing: 3) {
            ForEach(heatmap.weeks) { week in
              VStack(spacing: 3) {
                ForEach(week.days) { day in
                  RoundedRectangle(cornerRadius: 2.5, style: .continuous)
                    .fill(heatmapColor(level: day.level))
                    .frame(height: 11)
                }
              }
              .frame(maxWidth: .infinity)
            }
          }
        }
        .padding(AppDesign.Space.card)
      }
    }
  }

  private func heatmapColor(level: Int) -> Color {
    switch level {
    case 1: AppDesign.accent.opacity(0.26)
    case 2: AppDesign.accent.opacity(0.50)
    case 3: AppDesign.accent.opacity(0.76)
    case 4...: AppDesign.accent
    default: AppDesign.surfaceSecondary
    }
  }

  // MARK: - Recent History

  private var recentHistorySection: some View {
    let recent = Array(HistoryFormatting.newestFirst(library.history).prefix(3))
    return VStack(alignment: .leading, spacing: 10) {
      HStack {
        FlatSectionHeader(title: "最近记录")
        Spacer()
        Button("全部") {
          router.push(.history)
        }
        .font(.footnote.weight(.medium))
        .foregroundStyle(AppDesign.accent)
        .padding(.bottom, 6)
      }

      if recent.isEmpty {
        RigidCardContainer {
          HStack(spacing: 12) {
            KubaiLineIcon(.clock, size: 18)
              .foregroundStyle(AppDesign.inkTertiary)
            Text("使用语音输入后，最近记录会显示在这里。")
              .font(.subheadline)
              .foregroundStyle(AppDesign.inkSecondary)
            Spacer()
          }
          .padding(AppDesign.Space.card)
        }
      } else {
        ForEach(recent) { entry in
          Button {
            router.push(.historyDetail(entry))
          } label: {
            RigidCardContainer {
              VStack(alignment: .leading, spacing: 6) {
                Text(entry.displayText.isEmpty ? entry.statusTitle : entry.displayText)
                  .font(.subheadline)
                  .foregroundStyle(AppDesign.ink)
                  .lineLimit(2)
                  .multilineTextAlignment(.leading)

                if let date = entry.date {
                  Text(date, style: .relative)
                    .font(.caption2)
                    .foregroundStyle(AppDesign.inkTertiary)
                }
              }
              .padding(AppDesign.Space.card)
              .frame(maxWidth: .infinity, alignment: .leading)
            }
          }
          .buttonStyle(.plain)
        }
      }
    }
  }
}
