import OpenLessApplication
import OpenLessDomain
import SwiftUI

struct SettingsScreen: View {
    let session: AppSession
    @Environment(RootRouter.self) private var router
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    @State private var searching = false
    @State private var query = ""
    @FocusState private var searchFocused: Bool

    private var rows: [SettingsEntry] { SettingsEntry.all }
    private var matches: [SettingsEntry] {
        guard !query.isEmpty else { return rows }
        return rows.filter { $0.title.localizedCaseInsensitiveContains(query) }
    }

    var body: some View {
        RootScroll {
            VStack(alignment: .leading, spacing: 0) {
                if !searching { accountCard }
                ForEach(grouped) { section in
                    SectionLabel(text: section.title)
                    RigidGroupCard {
                        ForEach(Array(section.entries.enumerated()), id: \.element.id) { index, entry in
                            if index > 0 { CardDivider() }
                            Button { router.push(entry.route) } label: { SettingRow(icon: entry.icon, title: entry.title, value: entry.value(session)) }
                                .buttonStyle(.plain)
                        }
                    }
                }
            }
            .padding(.top, 8)
        }
        .navigationTitle("设置")
        .navigationBarTitleDisplayMode(.large)
        .background(AppCanvas())
        .toolbar { searchToolbar }
        .animation(reduceMotion ? .none : .snappy, value: searching)
    }

    private var accountCard: some View {
        Button { router.push(.account) } label: {
            RigidCardContainer(padding: 14) {
                HStack(spacing: 14) {
                    Circle()
                        .fill(Tokens.Palette.brand.opacity(0.16))
                        .frame(width: 60, height: 60)
                        .overlay(
                            Kubai.duo("shield")
                                .renderingMode(.original)
                                .resizable().scaledToFit()
                                .frame(width: 30, height: 30)
                        )
                    VStack(alignment: .leading, spacing: 4) {
                        Text("未登录 GitHub")
                            .font(.body.weight(.medium))
                            .foregroundStyle(Tokens.Palette.textPrimary)
                        Text("端到端加密云同步未开启")
                            .font(.footnote)
                            .foregroundStyle(Tokens.Palette.textSecondary)
                    }
                    Spacer(minLength: 0)
                    Image(systemName: "chevron.right")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(Tokens.Palette.textSecondary.opacity(0.6))
                }
                .frame(minHeight: 88)
            }
        }
        .buttonStyle(.plain)
    }

    @ToolbarContentBuilder private var searchToolbar: some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) {
            HStack(spacing: 8) {
                HStack(spacing: 6) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 15, weight: .medium))
                        .foregroundStyle(Tokens.Palette.textSecondary)
                    if searching {
                        TextField("搜索设置", text: $query)
                            .textFieldStyle(.plain)
                            .font(.system(size: 17))
                            .focused($searchFocused)
                            .submitLabel(.search)
                    }
                }
                .padding(.horizontal, searching ? 14 : 0)
                .frame(width: searching ? 210 : Tokens.Metric.touchTarget, height: Tokens.Metric.touchTarget)
                .glassEffect(.regular, in: searching ? AnyShape(Capsule()) : AnyShape(Circle()))
                .contentShape(Rectangle())
                .onTapGesture {
                    guard !searching else { return }
                    withAnimation { searching = true }
                    searchFocused = true
                }

                if searching {
                    Button {
                        withAnimation {
                            searching = false
                            query = ""
                        }
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(Tokens.Palette.textPrimary)
                            .frame(width: Tokens.Metric.touchTarget, height: Tokens.Metric.touchTarget)
                            .glassEffect(.regular, in: Circle())
                    }
                    .buttonStyle(.plain)
                    .transition(.scale.combined(with: .opacity))
                }
            }
        }
    }

    private var grouped: [SettingsGroup] {
        guard searching else { return SettingsEntry.sections }
        return matches.isEmpty ? [] : [SettingsGroup(title: "搜索结果", entries: matches)]
    }

    struct SettingsGroup: Identifiable {
        let title: String
        let entries: [SettingsEntry]
        var id: String { title }
    }
}

struct SettingsEntry: Identifiable, Hashable {
    let id: String
    let icon: String
    let title: String
    let route: Route
    let value: @MainActor (AppSession) -> String?

    static func == (lhs: SettingsEntry, rhs: SettingsEntry) -> Bool { lhs.id == rhs.id }
    func hash(into hasher: inout Hasher) { hasher.combine(id) }

    @MainActor static let all: [SettingsEntry] = [
        SettingsEntry(id: "keyboard", icon: "keyboardPlus", title: "键盘设置", route: .keyboardSettings) { _ in nil },
        SettingsEntry(id: "voice", icon: "waveform", title: "语音设置", route: .voiceSettings) { _ in nil },
        SettingsEntry(id: "typing", icon: "doc", title: "打字设置", route: .typingSettings) { _ in nil },
        SettingsEntry(id: "appearance", icon: "appearance", title: "界面语言与外观", route: .appearance) { session in
            switch session.snapshot.preferences.theme {
            case .system: "跟随系统"
            case .light: "浅色"
            case .dark: "深色"
            }
        },
        SettingsEntry(id: "account", icon: "shield", title: "账户与云同步", route: .account) { _ in "未登录" },
        SettingsEntry(id: "developer", icon: "braces", title: "开发者模式", route: .developer) { session in
            session.snapshot.preferences.providers.isEmpty ? "未配置" : "\(session.snapshot.preferences.providers.count) 个提供商"
        },
        SettingsEntry(id: "information", icon: "help", title: "关于与帮助", route: .information) { _ in nil },
    ]

    @MainActor static let sections: [SettingsScreen.SettingsGroup] = [
        SettingsScreen.SettingsGroup(title: "输入", entries: Array(all[0...2])),
        SettingsScreen.SettingsGroup(title: "外观", entries: [all[3]]),
        SettingsScreen.SettingsGroup(title: "账户", entries: [all[4]]),
        SettingsScreen.SettingsGroup(title: "高级", entries: Array(all[5...6])),
    ]
}
