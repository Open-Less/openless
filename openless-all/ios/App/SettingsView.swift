import OpenLessShared
import SwiftUI

struct SettingsView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var accountSettings: AccountSettings
  @ObservedObject var preferences: InterfacePreferences
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI

  @State private var searchOpen = false
  @State private var query = ""
  @State private var versionTapCount = 0
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.dynamicTypeSize) private var typeSize

  private struct Row: Identifiable {
    let id: String
    let title: String
    let icon: String
    let tint: Color
    let route: AppRoute
    var value: String? = nil
    var keywords = ""
  }

  private var inputRows: [Row] {
    [
      Row(id: "voice", title: "语音设置", icon: "waveform", tint: .blue, route: .speechSettings,
          value: controller.asrTitle, keywords: "voice speech asr sensevoice apple 识别 语音增强 降噪 麦克风"),
      Row(id: "keyboard", title: "键盘设置", icon: "slider.horizontal.3", tint: .orange, route: .keyboardSettings,
          value: "\(Int((controller.preferences.keyboardScale * 100).rounded()))%", keywords: "keyboard height 反馈 音量 震动 按键声音"),
      Row(id: "typing", title: "打字设置", icon: "keyboard", tint: AppDesign.manualGreen, route: .typingSettings,
          value: controller.preferences.language.title, keywords: "typing pinyin layout 全拼 英文 翻译 自动学习"),
    ]
  }

  private var generalRows: [Row] {
    [
      Row(id: "install", title: "添加 OpenLess 键盘", icon: "keyboard.badge.ellipsis", tint: preferences.accent.foreground,
          route: .keyboardInstallation, keywords: "install full access 键盘 完全访问"),
      Row(id: "appearance", title: "界面语言与外观", icon: "circle.lefthalf.filled", tint: .indigo,
          route: .interfacePreferences, value: preferences.theme.displayTitle, keywords: "theme appearance language dark light 强调色 深色"),
    ]
  }

  private var aboutRows: [Row] {
    [
      Row(id: "help", title: "帮助中心", icon: "questionmark.circle", tint: AppDesign.teal, route: .help, keywords: "help FAQ"),
      Row(id: "release", title: "版本说明", icon: "note.text", tint: .orange, route: .releaseNotes, keywords: "release changelog 更新日志"),
      Row(id: "privacy", title: "隐私与数据", icon: "shield", tint: AppDesign.manualGreen, route: .privacy, keywords: "privacy data"),
      Row(id: "licenses", title: "开源许可", icon: "doc.text", tint: .gray, route: .licenses, keywords: "open source license"),
    ] + (controller.developerMode ? [
      Row(id: "developer", title: "开发者模式", icon: "curlybraces", tint: .indigo, route: .developerMode,
          keywords: "developer provider model API ASR LLM omni 提供商 模型"),
    ] : [])
  }

  private var filter: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 14) {
        let input = inputRows.filter(matches)
        let general = generalRows.filter(matches)
        let about = aboutRows.filter(matches)
        let showAccount = matches(text: "账户与云同步", keywords: "GitHub login account E2EE 登录 加密 \(accountSettings.status?.profileLogin ?? "")")

        if showAccount { accountCard }
        section("输入与语音", rows: input)
        section("通用", rows: general)
        section("帮助与关于", rows: about)

        if filter.isEmpty {
          versionButton
        } else if !showAccount && input.isEmpty && general.isEmpty && about.isEmpty {
          FlatEmptyStateView(icon: "magnifyingglass", title: "未找到匹配设置项", actionTitle: "清空搜索") {
            query = ""
          }
        }
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.top, 8)
      .padding(.bottom, searchOpen ? 20 : AppDesign.Space.dockClearance)
    }
    .softScrollEdges()
    .navigationTitle(searchOpen ? Text(verbatim: "") : Text("设置"))
    .navigationBarTitleDisplayMode(searchOpen ? .inline : .large)
    .toolbar {
      if searchOpen {
        ToolbarItem(placement: .principal) {
          TopLiquidSearchField(text: $query, placeholder: "搜索设置项…", onClose: toggleSearch)
            .frame(maxWidth: 520)
        }
        .toolbarGlassHidden()
      } else {
        ToolbarItem(placement: .topBarTrailing) {
          Button(action: toggleSearch) {
            ToolbarSymbol(name: "magnifyingglass", label: "搜索设置")
          }
        }
      }
    }
    .onAppear { accountSettings.setLifecycle(visible: true, foreground: true) }
    .onDisappear { accountSettings.setLifecycle(visible: false, foreground: true) }
  }

  private var accountCard: some View {
    Group {
      if let login = accountSettings.status?.profileLogin {
        Button { router.push(.account) } label: {
          HStack(spacing: 14) {
            AccountAvatar(login: login, size: 58)
            VStack(alignment: .leading, spacing: 3) {
              Text(login).font(.title3.weight(.semibold)).foregroundStyle(AppDesign.ink)
              Text(syncSummary).font(.footnote).foregroundStyle(AppDesign.inkSecondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            chevron
          }
          .flatCard()
        }
        .buttonStyle(.plain)
      } else {
        FlatEmptyStateView(icon: "lock", title: "未登录 GitHub，仅在本机保存词典与风格", actionTitle: "前往登录",
                           action: { router.push(.account) }, compact: true)
        .flatCard(padding: 0)
      }
    }
  }

  private var syncSummary: LocalizedStringKey {
    switch accountSettings.e2ee?.summaryState {
    case .locked: "云同步已锁定"
    case .unlocked where accountSettings.e2ee?.enabled == true: "GitHub 已登录 · 正在加密云同步"
    case .syncing: "正在同步…"
    case .conflict: "存在冲突待处理"
    case .error: "同步需要处理"
    default: "GitHub 已登录"
    }
  }

  @ViewBuilder
  private func section(_ title: String, rows: [Row]) -> some View {
    if !rows.isEmpty {
      VStack(alignment: .leading, spacing: 0) {
        FlatSectionHeader(title: title)
        FlatGroupContainer {
          ForEach(Array(rows.enumerated()), id: \.element.id) { index, row in
            if index > 0 { FlatRowDivider(leadingInset: 54) }
            Button {
              AppHaptics.selection()
              router.push(row.route)
            } label: {
              HStack(spacing: 10) {
                Image(systemName: row.icon)
                  .symbolRenderingMode(.hierarchical)
                  .font(.system(size: 23, weight: .medium))
                  .foregroundStyle(row.tint)
                  .frame(width: 28, height: 28)
                  .accessibilityHidden(true)
                rowText(row)
                chevron
              }
              .padding(.horizontal, 16)
              .padding(.vertical, 8)
              .frame(minHeight: 50)
              .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("settings-\(row.id)")
          }
        }
      }
    }
  }

  private func rowText(_ row: Row) -> some View {
    let layout = typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(alignment: .leading, spacing: 3))
      : AnyLayout(HStackLayout(spacing: 10))
    return layout {
      Text(LocalizedStringKey(row.title))
        .font(.callout.weight(.medium))
        .foregroundStyle(AppDesign.ink)
        .frame(maxWidth: .infinity, alignment: .leading)
      if let value = row.value {
        Text(LocalizedStringKey(value))
          .font(.footnote)
          .foregroundStyle(AppDesign.inkSecondary)
          .lineLimit(typeSize.isAccessibilitySize ? nil : 2)
      }
    }
  }

  private var chevron: some View {
    Image(systemName: "chevron.forward")
      .font(.caption.weight(.semibold))
      .foregroundStyle(AppDesign.inkTertiary)
      .accessibilityHidden(true)
  }

  private var versionButton: some View {
    Button(action: handleVersionTap) {
      Text(verbatim: "OpenLess \(Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "")")
        .font(.footnote.monospacedDigit())
        .foregroundStyle(AppDesign.inkSecondary)
        .frame(maxWidth: .infinity, minHeight: 44)
        .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .accessibilityIdentifier("appVersion")
  }

  private func matches(_ row: Row) -> Bool {
    matches(text: row.title, keywords: row.keywords)
  }

  private func matches(text: String, keywords: String) -> Bool {
    filter.isEmpty || [text, preferences.localizer.text(text), keywords].contains { $0.localizedStandardContains(filter) }
  }

  private func toggleSearch() {
    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
      searchOpen.toggle()
      if !searchOpen { query = "" }
    }
  }

  private func handleVersionTap() {
    versionTapCount += 1
    guard versionTapCount == 7 else { return }
    versionTapCount = 0
    let enable = !controller.developerMode
    dialogAPI.confirm(title: enable ? "开启开发者模式" : "退出开发者模式",
                      confirmTitle: enable ? "开启并重载" : "退出并重载", destructive: false) {
      Task { await controller.reloadDeveloperMode(enable) }
    }
  }
}

struct AccountAvatar: View {
  let login: String
  let size: CGFloat

  var body: some View {
    Circle().fill(AppDesign.accentSoft)
      .overlay {
        Text(verbatim: String(login.prefix(2)).uppercased())
          .font(.system(size: size * 0.33, weight: .semibold, design: .rounded))
          .foregroundStyle(AppDesign.accent)
      }
      .frame(width: size, height: size)
      .accessibilityHidden(true)
  }
}
