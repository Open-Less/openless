import OpenLessShared
import SwiftUI
import UIKit

struct HomeView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var router: AppRouter

  @State private var heroIndex = 0

  private struct HeroSlide: Identifiable {
    let id: Int
    let title: String
    let subtitle: String
    let icon: String
    let tint: Color
  }

  private var slides: [HeroSlide] {
    [
      HeroSlide(
        id: 0,
        title: "按住说话，松手即写",
        subtitle: "在任意应用唤起键盘，自动识别并整理为自然表达",
        icon: "waveform",
        tint: AppDesign.accent
      ),
      HeroSlide(
        id: 1,
        title: "按场景切换表达风格",
        subtitle: "口语精简、正式书信与技术文档一键切换",
        icon: "sparkles",
        tint: AppDesign.teal
      ),
      HeroSlide(
        id: 2,
        title: "端到端加密云同步",
        subtitle: "个人词典与自定义风格在多设备间安全流转",
        icon: "lock.shield",
        tint: AppDesign.success
      ),
    ]
  }

  private var needsKeyboardSetup: Bool {
    !controller.groupAvailable || controller.keyboardExtensionStatus == nil
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        brandHeader

        if needsKeyboardSetup {
          keyboardSetupBanner
        }

        heroCarousel

        OverviewMetricsView(
          history: controller.library.history,
          activity: controller.library.activity,
          onOpenHistory: { router.push(.history) }
        )

        quickSettingsGrid

        recentHistorySection
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.top, 12)
      .padding(.bottom, AppDesign.Space.dockClearance)
    }
    .softScrollEdges([.top, .bottom])
    .refreshable {
      controller.refreshHistory()
    }
    .navigationBarTitleDisplayMode(.inline)
    .toolbar(.hidden, for: .navigationBar)
  }

  private var brandHeader: some View {
    HStack(spacing: 12) {
      OpenLessBrandMark(size: 36)
      VStack(alignment: .leading, spacing: 1) {
        Text("OpenLess")
          .font(.title2.weight(.bold))
          .foregroundStyle(AppDesign.ink)
        Text(controller.asrTitle)
          .font(.caption)
          .foregroundStyle(AppDesign.inkSecondary)
          .lineLimit(1)
      }
      Spacer()
    }
    .padding(.top, 4)
  }

  private var keyboardSetupBanner: some View {
    Button {
      AppHaptics.selection()
      router.push(.keyboardInstallation)
    } label: {
      HStack(spacing: 12) {
        Image(systemName: "keyboard.badge.ellipsis")
          .font(.system(size: 20, weight: .semibold))
          .foregroundStyle(AppDesign.accent)
          .frame(width: 40, height: 40)
          .background(RoundedRectangle(cornerRadius: AppDesign.Radius.tile, style: .continuous).fill(AppDesign.accentSoft))

        VStack(alignment: .leading, spacing: 2) {
          Text("启用 OpenLess 键盘")
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(AppDesign.ink)
          Text("完成添加与完全访问授权后即可随处语音输入")
            .font(.caption)
            .foregroundStyle(AppDesign.inkSecondary)
            .lineLimit(2)
        }
        Spacer()
        Text("前往开启")
          .font(.caption.weight(.semibold))
          .foregroundStyle(.white)
          .padding(.horizontal, 12)
          .padding(.vertical, 6)
          .background(Capsule().fill(AppDesign.accent))
      }
      .flatCard(padding: 14)
    }
    .buttonStyle(.plain)
  }

  private var heroCarousel: some View {
    VStack(spacing: 10) {
      TabView(selection: $heroIndex) {
        ForEach(slides) { slide in
          HStack(spacing: 14) {
            VStack(alignment: .leading, spacing: 6) {
              Text(slide.title)
                .font(.headline)
                .foregroundStyle(AppDesign.ink)
              Text(slide.subtitle)
                .font(.footnote)
                .foregroundStyle(AppDesign.inkSecondary)
                .lineLimit(2)
                .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 8)
            Image(systemName: slide.icon)
              .font(.system(size: 26, weight: .semibold))
              .foregroundStyle(slide.tint)
              .frame(width: 54, height: 54)
              .background(
                RoundedRectangle(cornerRadius: 16, style: .continuous)
                  .fill(slide.tint.opacity(0.14))
              )
          }
          .flatCard()
          .tag(slide.id)
        }
      }
      .tabViewStyle(.page(indexDisplayMode: .never))
      .frame(height: 112)

      HStack(spacing: 6) {
        ForEach(slides) { slide in
          Button {
            withAnimation(AppDesign.Motion.quickSpring) {
              heroIndex = slide.id
            }
          } label: {
            Capsule()
              .fill(heroIndex == slide.id ? AppDesign.accent : AppDesign.inkTertiary.opacity(0.5))
              .frame(width: heroIndex == slide.id ? 20 : 6, height: 6)
          }
          .buttonStyle(.plain)
        }
      }
    }
  }

  private var quickSettingsGrid: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "快捷设置")
      LazyVGrid(columns: [GridItem(.flexible(), spacing: 12), GridItem(.flexible(), spacing: 12)], spacing: 12) {
        quickCard(title: "语音设置", subtitle: "引擎与降噪", icon: "waveform.circle.fill", tint: AppDesign.accent) {
          router.push(.speechSettings)
        }
        quickCard(title: "键盘设置", subtitle: "布局与反馈", icon: "keyboard.fill", tint: AppDesign.teal) {
          router.push(.keyboardSettings)
        }
        quickCard(title: "打字设置", subtitle: "语言与词条", icon: "textformat.abc", tint: AppDesign.manualGreen) {
          router.push(.typingSettings)
        }
        quickCard(title: "添加键盘", subtitle: "三步启用", icon: "plus.circle.fill", tint: .orange) {
          router.push(.keyboardInstallation)
        }
      }
    }
  }

  private func quickCard(
    title: String,
    subtitle: String,
    icon: String,
    tint: Color,
    action: @escaping () -> Void
  ) -> some View {
    Button {
      AppHaptics.selection()
      action()
    } label: {
      VStack(alignment: .leading, spacing: 10) {
        Image(systemName: icon)
          .font(.system(size: 20, weight: .semibold))
          .foregroundStyle(tint)
          .frame(width: 38, height: 38)
          .background(RoundedRectangle(cornerRadius: AppDesign.Radius.tile, style: .continuous).fill(tint.opacity(0.14)))

        VStack(alignment: .leading, spacing: 2) {
          Text(title)
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(AppDesign.ink)
          Text(subtitle)
            .font(.caption)
            .foregroundStyle(AppDesign.inkSecondary)
            .lineLimit(1)
        }
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      .flatCard(padding: 14)
    }
    .buttonStyle(.plain)
  }

  private var recentHistorySection: some View {
    VStack(alignment: .leading, spacing: 0) {
      HStack {
        FlatSectionHeader(title: "最近记录")
        if !controller.library.history.isEmpty {
          Button {
            AppHaptics.selection()
            router.push(.history)
          } label: {
            Text("查看全部")
              .font(.footnote.weight(.medium))
              .foregroundStyle(AppDesign.accent)
          }
          .buttonStyle(.plain)
          .padding(.trailing, 6)
          .padding(.bottom, 6)
        }
      }

      if controller.library.history.isEmpty {
        FlatEmptyStateView(
          icon: "clock.arrow.circlepath",
          title: "尚无语音记录",
          subtitle: "在键盘中按住蓝麦说话，识别结果会自动沉淀在此"
        )
        .flatCard(padding: 8)
      } else {
        FlatGroupContainer {
          let recent = Array(controller.library.history.prefix(3))
          ForEach(Array(recent.enumerated()), id: \.element.id) { index, entry in
            if index > 0 { FlatRowDivider() }
            Button {
              router.push(.historyDetail(entry))
            } label: {
              HStack(alignment: .top, spacing: 10) {
                VStack(alignment: .leading, spacing: 4) {
                  Text(entry.displayText.isEmpty ? entry.statusTitle : entry.displayText)
                    .font(.subheadline)
                    .foregroundStyle(AppDesign.ink)
                    .lineLimit(2)
                    .multilineTextAlignment(.leading)

                  HStack(spacing: 8) {
                    if let date = entry.date {
                      Text(date, style: .time)
                        .font(.caption)
                        .foregroundStyle(AppDesign.inkTertiary)
                    }
                    if let ms = entry.durationMs, ms > 0 {
                      Text(HistoryFormatting.duration(ms))
                        .font(.caption)
                        .foregroundStyle(AppDesign.inkTertiary)
                    }
                  }
                }
                Spacer(minLength: 8)
                Button {
                  UIPasteboard.general.string = entry.displayText
                  AppHaptics.selection()
                  DialogAPI.shared.showToast("已复制文字", tone: .success)
                } label: {
                  Image(systemName: "doc.on.doc")
                    .font(.system(size: 14, weight: .medium))
                    .foregroundStyle(AppDesign.inkSecondary)
                    .frame(width: 34, height: 34)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
              }
              .padding(.horizontal, 16)
              .padding(.vertical, 12)
              .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
          }
        }
      }
    }
  }
}
