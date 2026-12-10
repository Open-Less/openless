import OpenLessApplication
import OpenLessDomain
import SwiftUI
import UIKit

/// Overview root. The zero-data and everyday states share one skeleton: values read `0`.
struct HomeScreen: View {
    let session: AppSession
    @Environment(RootRouter.self) private var router

    private var history: [HistoryEntry] { session.snapshot.library.history }
    private var savedMinutes: Int { history.reduce(0) { $0 + $1.secondsSaved } / 60 }

    var body: some View {
        RootScroll {
            VStack(alignment: .leading, spacing: 16) {
                header
                stats
                addKeyboardCard
                carousel
            }
            .padding(.top, 8)
        }
        .navigationTitle("概览")
        .navigationBarTitleDisplayMode(.large)
        .background(AppCanvas())
    }

    private var header: some View {
        HStack(spacing: 12) {
            Kubai.brand
                .renderingMode(.original)
                .resizable().scaledToFit()
                .frame(width: 44, height: 44)
            VStack(alignment: .leading, spacing: 2) {
                Text("OpenLess")
                    .font(.title3.weight(.semibold))
                    .foregroundStyle(Tokens.Palette.textPrimary)
                Text("按住说话，松手成文")
                    .font(.footnote)
                    .foregroundStyle(Tokens.Palette.textSecondary)
            }
            Spacer(minLength: 0)
        }
    }

    private var stats: some View {
        HStack(spacing: 12) {
            Button { router.push(.history) } label: {
                StatTile(title: "总输入次数", value: "\(history.count)", unit: "次")
            }
            .buttonStyle(.plain)

            Button { router.push(.history) } label: {
                StatTile(title: "节省时间", value: "\(savedMinutes)", unit: "分钟")
            }
            .buttonStyle(.plain)
        }
    }

    private var addKeyboardCard: some View {
        Button { router.push(.addKeyboard) } label: {
            RigidCardContainer {
                HStack(spacing: 12) {
                    KubaiIcon(name: "keyboardPlus", size: 32)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("添加键盘")
                            .font(.body.weight(.medium))
                            .foregroundStyle(Tokens.Palette.textPrimary)
                        Text("在系统设置中启用 OpenLess 键盘")
                            .font(.footnote)
                            .foregroundStyle(Tokens.Palette.textSecondary)
                    }
                    Spacer(minLength: 0)
                    Image(systemName: "chevron.right")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(Tokens.Palette.textSecondary.opacity(0.6))
                }
            }
        }
        .buttonStyle(.plain)
    }

    private var carousel: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 12) {
                ForEach(FeatureCard.all) { card in
                    RigidCardContainer(padding: 16) {
                        VStack(alignment: .leading, spacing: 12) {
                            KubaiIcon(name: card.icon, size: 40)
                            Text(card.title)
                                .font(.headline)
                                .foregroundStyle(Tokens.Palette.textPrimary)
                            Text(card.subtitle)
                                .font(.footnote)
                                .foregroundStyle(Tokens.Palette.textSecondary)
                        }
                        .frame(width: 220, alignment: .leading)
                    }
                }
            }
            .scrollTargetLayout()
        }
        .scrollTargetBehavior(.viewAligned)
        .scrollClipDisabled()
    }
}

private struct FeatureCard: Identifiable {
    let id = UUID()
    let icon: String
    let title: String
    let subtitle: String

    static let all = [
        FeatureCard(icon: "micOutline", title: "按住说话键盘", subtitle: "长按麦克风说话，松手即刻转写并插入光标处。"),
        FeatureCard(icon: "sparkles", title: "场景风格润色", subtitle: "原文、轻度润色与自定义风格包，按场景一键切换。"),
        FeatureCard(icon: "shield", title: "端到端加密云同步", subtitle: "风格包与词典在设备间同步，密钥只保存在本机。"),
    ]
}

/// Add-keyboard onboarding. Opens the system Settings page for this app's keyboards.
struct AddKeyboardScreen: View {
    @Environment(\.openURL) private var openURL

    var body: some View {
        SecondaryCanvas {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    RigidCardContainer(padding: 16) {
                        VStack(alignment: .leading, spacing: 12) {
                            Kubai.duo("keyboardPlus")
                                .renderingMode(.original)
                                .resizable().scaledToFit()
                                .frame(width: 44, height: 44)
                            Text("启用 OpenLess 键盘")
                                .font(.headline)
                                .foregroundStyle(Tokens.Palette.textPrimary)
                            Text("打开系统设置 → 通用 → 键盘 → 键盘 → 添加新键盘，选择 OpenLess，并允许完全访问。")
                                .font(.footnote)
                                .foregroundStyle(Tokens.Palette.textSecondary)
                        }
                    }

                    Button {
                        if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
                    } label: {
                        Text("前往系统设置")
                            .font(.body.weight(.medium))
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.large)
                }
                .padding(Tokens.Metric.cardMargin)
            }
        }
        .navigationTitle("添加键盘")
        .navigationBarTitleDisplayMode(.inline)
    }
}
