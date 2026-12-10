import OpenLessApplication
import OpenLessDomain
import SwiftUI

/// Account and end-to-end encrypted sync. The sync backend is not wired yet, so the page
/// states the current connection state plainly instead of faking a session.
struct AccountScreen: View {
    let session: AppSession
    @Environment(\.dialogs) private var dialogs

    private let scopes: [(String, String)] = [
        ("风格包", "自定义润色风格及其提示词"),
        ("词典与纠错", "词库条目与纠错记录"),
        ("提供商与密钥", "模型接口配置，不含明文密钥"),
        ("历史与统计", "输入记录与节省时间统计"),
    ]

    var body: some View {
        SecondaryCanvas {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    SectionLabel(text: "账户")
                    RigidCardContainer(padding: 16) {
                        VStack(alignment: .leading, spacing: 12) {
                            HStack(spacing: 12) {
                                Circle()
                                    .fill(Tokens.Palette.brand.opacity(0.16))
                                    .frame(width: 60, height: 60)
                                    .overlay(Kubai.duo("shield").renderingMode(.original).resizable().scaledToFit().frame(width: 30, height: 30))
                                VStack(alignment: .leading, spacing: 4) {
                                    Text("未登录 GitHub")
                                        .font(.body.weight(.medium))
                                        .foregroundStyle(Tokens.Palette.textPrimary)
                                    Text("登录后可在设备间同步")
                                        .font(.footnote)
                                        .foregroundStyle(Tokens.Palette.textSecondary)
                                }
                            }
                            Button {
                                dialogs.showToast("云同步服务尚未接入")
                            } label: {
                                Text("使用 GitHub 登录")
                                    .font(.body.weight(.medium))
                                    .frame(maxWidth: .infinity)
                            }
                            .buttonStyle(.borderedProminent)
                            .controlSize(.large)
                        }
                    }

                    SectionLabel(text: "端到端加密同步")
                    RigidGroupCard {
                        HStack(spacing: 12) {
                            DuoIconTile(name: "shield")
                            VStack(alignment: .leading, spacing: 2) {
                                Text("同步状态")
                                    .font(.body)
                                    .foregroundStyle(Tokens.Palette.textPrimary)
                                Text("未开启")
                                    .font(.footnote)
                                    .foregroundStyle(Tokens.Palette.textSecondary)
                            }
                            Spacer(minLength: 8)
                            Text("未连接")
                                .font(.system(size: 17))
                                .foregroundStyle(Tokens.Palette.textSecondary)
                        }
                        .padding(.horizontal, 14)
                        .frame(minHeight: Tokens.Metric.rowMinHeight)
                    }

                    SectionLabel(text: "同步范围")
                    RigidGroupCard {
                        ForEach(Array(scopes.enumerated()), id: \.offset) { index, scope in
                            if index > 0 { CardDivider() }
                            HStack(spacing: 12) {
                                DuoIconTile(name: "notes")
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(scope.0)
                                        .font(.body)
                                        .foregroundStyle(Tokens.Palette.textPrimary)
                                    Text(scope.1)
                                        .font(.footnote)
                                        .foregroundStyle(Tokens.Palette.textSecondary)
                                }
                                Spacer(minLength: 8)
                            }
                            .padding(.horizontal, 14)
                            .frame(minHeight: Tokens.Metric.rowMinHeight)
                        }
                    }

                    Text("设备与界面设置不会同步。密钥只保存在本机，服务端无法解密内容。")
                        .font(.footnote)
                        .foregroundStyle(Tokens.Palette.textSecondary)
                        .padding(.top, 12)
                }
                .padding(.horizontal, Tokens.Metric.cardMargin)
                .padding(.bottom, 40)
            }
        }
        .navigationTitle("账户与云同步")
        .navigationBarTitleDisplayMode(.inline)
    }
}

struct TranslationScreen: View {
    let session: AppSession
    @Environment(\.dialogs) private var dialogs

    private var library: Library { session.snapshot.library }
    private var available: [TargetLanguage] { TargetLanguage.allCases.filter { !library.targets.contains($0) } }

    var body: some View {
        SecondaryCanvas {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    SectionLabel(text: "默认输出语言")
                    RigidGroupCard {
                        ForEach(Array(library.targets.enumerated()), id: \.element) { index, target in
                            if index > 0 { CardDivider() }
                            Button {
                                try? session.selectTarget(target)
                            } label: {
                                HStack(spacing: 12) {
                                    DuoIconTile(name: "translate")
                                    Text(target.code)
                                        .font(.body)
                                        .foregroundStyle(Tokens.Palette.textPrimary)
                                    Spacer(minLength: 8)
                                    if library.defaultTarget == target {
                                        Image(systemName: "checkmark")
                                            .font(.system(size: 15, weight: .semibold))
                                            .foregroundStyle(Tokens.Palette.brand)
                                    }
                                }
                                .padding(.horizontal, 14)
                                .frame(minHeight: Tokens.Metric.rowMinHeight)
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .contextMenu {
                                Button("移除", systemImage: "trash", role: .destructive) { remove(target) }
                            }
                        }
                    }

                    if !available.isEmpty {
                        SectionLabel(text: "添加语言")
                        RigidGroupCard {
                            ForEach(Array(available.enumerated()), id: \.element) { index, target in
                                if index > 0 { CardDivider() }
                                Button {
                                    try? session.addTarget(target)
                                } label: {
                                    HStack(spacing: 12) {
                                        DuoIconTile(name: "translate")
                                        Text(target.code)
                                            .font(.body)
                                            .foregroundStyle(Tokens.Palette.textPrimary)
                                        Spacer(minLength: 8)
                                        Image(systemName: "plus")
                                            .font(.system(size: 15, weight: .semibold))
                                            .foregroundStyle(Tokens.Palette.textSecondary)
                                    }
                                    .padding(.horizontal, 14)
                                    .frame(minHeight: Tokens.Metric.rowMinHeight)
                                    .contentShape(Rectangle())
                                }
                                .buttonStyle(.plain)
                            }
                        }
                    }
                }
                .padding(.horizontal, Tokens.Metric.cardMargin)
                .padding(.bottom, 40)
            }
        }
        .navigationTitle("翻译")
        .navigationBarTitleDisplayMode(.inline)
    }

    private func remove(_ target: TargetLanguage) {
        dialogs.confirm(DialogAPI.Confirmation(
            title: "移除「\(target.code)」？",
            message: "移除后可撤销一次。",
            confirmTitle: "移除",
            onConfirm: {
                guard let token = try? session.remove(.target(target)) else { return }
                dialogs.offerUndo(token: token) { try? session.restore(token) }
            }
        ))
    }
}
