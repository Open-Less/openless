import OpenLessShared
import SwiftUI

struct SettingsView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var accountSettings: AccountSettings
  @ObservedObject var styleLibrary: StyleLibrary
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI

  @State private var searchOpen = false
  @State private var searchQuery = ""
  @State private var versionTapCount = 0
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private struct SearchableItem: Identifiable {
    let id: String
    let title: String
    let keywords: [String]
    let icon: String
    let tint: Color
    let route: AppRoute
  }

  private var allSearchableItems: [SearchableItem] {
    var items: [SearchableItem] = [
      SearchableItem(id: "account", title: "账户与云同步", keywords: ["github", "sync", "e2ee", "account", "云同步", "账户", "加密"], icon: "person.crop.circle.fill", tint: AppDesign.accent, route: .account),
      SearchableItem(id: "speech", title: "语音设置", keywords: ["voice", "speech", "asr", "sensevoice", "apple", "语音", "识别", "降噪", "音频"], icon: "waveform.circle.fill", tint: AppDesign.accent, route: .speechSettings),
      SearchableItem(id: "audio", title: "语音增强", keywords: ["dsp", "rnnoise", "purevox", "agc", "eq", "降噪", "增益", "均衡器"], icon: "slider.vertical.3", tint: AppDesign.teal, route: .audioEnhancement),
      SearchableItem(id: "keyboard", title: "键盘设置", keywords: ["keyboard", "height", "haptics", "sound", "dictus", "键盘", "高度", "反馈", "按键音"], icon: "keyboard.fill", tint: AppDesign.teal, route: .keyboardSettings),
      SearchableItem(id: "install", title: "添加 OpenLess 键盘", keywords: ["install", "setup", "access", "添加键盘", "完全访问"], icon: "plus.circle.fill", tint: .orange, route: .keyboardInstallation),
      SearchableItem(id: "typing", title: "打字设置", keywords: ["typing", "pinyin", "layout", "translation", "打字", "全拼", "翻译"], icon: "textformat.abc", tint: AppDesign.manualGreen, route: .typingSettings),
      SearchableItem(id: "appearance", title: "界面语言与外观", keywords: ["language", "theme", "dark", "light", "english", "语言", "外观", "深色", "浅色"], icon: "paintbrush.fill", tint: .purple, route: .interfacePreferences),
      SearchableItem(id: "help", title: "帮助中心", keywords: ["help", "faq", "帮助"], icon: "questionmark.circle.fill", tint: AppDesign.accent, route: .help),
      SearchableItem(id: "release", title: "版本说明", keywords: ["release", "changelog", "版本"], icon: "doc.text.fill", tint: AppDesign.inkSecondary, route: .releaseNotes),
      SearchableItem(id: "privacy", title: "隐私与数据", keywords: ["privacy", "data", "隐私", "数据"], icon: "hand.raised.fill", tint: AppDesign.success, route: .privacy),
      SearchableItem(id: "licenses", title: "开源许可", keywords: ["license", "open source", "开源", "许可"], icon: "doc.plaintext.fill", tint: AppDesign.inkSecondary, route: .licenses),
    ]
    if controller.developerMode {
      items.append(
        SearchableItem(id: "dev", title: "开发者模式", keywords: ["developer", "provider", "api", "llm", "asr", "omni", "开发者", "提供商", "模型"], icon: "wrench.and.screwdriver.fill", tint: .orange, route: .developerMode)
      )
    }
    return items
  }

  private var filteredItems: [SearchableItem] {
    let q = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    guard !q.isEmpty else { return allSearchableItems }
    return allSearchableItems.filter { item in
      item.title.lowercased().contains(q) || item.keywords.contains { $0.lowercased().contains(q) }
    }
  }

  private var appVersionText: String {
    let short = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0.1.0"
    let build = Bundle.main.infoDictionary?["CFBundleVersion"] as? String ?? "1"
    return "\(short) (\(build))"
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        headerBar

        if searchOpen && !searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
          searchResultsList
        } else {
          accountHeaderCard
          voiceAndInputSection
          generalSection
          helpAndAboutSection
          if controller.developerMode {
            advancedSection
          }
        }
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.top, 8)
      .padding(.bottom, AppDesign.Space.dockClearance)
    }
    .softScrollEdges([.top, .bottom])
    .toolbar(.hidden, for: .navigationBar)
    .onAppear {
      accountSettings.setLifecycle(visible: true, foreground: true)
    }
    .onDisappear {
      accountSettings.setLifecycle(visible: false, foreground: true)
    }
  }

  private var headerBar: some View {
    Group {
      if searchOpen {
        TopLiquidSearchField(text: $searchQuery, placeholder: "搜索设置…") {
          withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
            searchOpen = false
          }
        }
      } else {
        HStack {
          Text("设置")
            .font(.largeTitle.weight(.bold))
            .foregroundStyle(AppDesign.ink)
          Spacer()
          LiquidGlassCircleButton(systemName: "magnifyingglass", accessibilityLabel: "搜索设置") {
            withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
              searchOpen = true
            }
          }
        }
      }
    }
    .padding(.top, 4)
  }

  private var searchResultsList: some View {
    Group {
      if filteredItems.isEmpty {
        FlatEmptyStateView(icon: "magnifyingglass", title: "未找到匹配设置项")
          .flatCard(padding: 8)
      } else {
        FlatGroupContainer {
          ForEach(Array(filteredItems.enumerated()), id: \.element.id) { index, item in
            if index > 0 { FlatRowDivider(leadingInset: 54) }
            settingsRow(title: item.title, subtitle: nil, icon: item.icon, tint: item.tint) {
              router.push(item.route)
            }
          }
        }
      }
    }
  }

  private var accountHeaderCard: some View {
    let login = accountSettings.status?.profileLogin
    let syncSummary: String = {
      guard let e2ee = accountSettings.e2ee else {
        return login == nil ? "登录并开启端到端加密云同步" : "查看同步状态"
      }
      switch e2ee.summaryState {
      case .disabled: return "云同步未开启"
      case .locked: return "云同步已锁定 · 点击解锁"
      case .unlocked: return e2ee.enabled ? "端到端加密同步已开启" : "已解锁"
      case .syncing: return "正在同步…"
      case .conflict: return "存在冲突待处理"
      case .error: return "同步需要处理"
      }
    }()

    return Button {
      AppHaptics.selection()
      router.push(.account)
    } label: {
      HStack(spacing: 14) {
        ZStack {
          Circle()
            .fill(AppDesign.accentSoft)
            .frame(width: 52, height: 52)
          Image(systemName: login == nil ? "person.crop.circle.badge.plus" : "person.crop.circle.fill")
            .font(.system(size: 26))
            .foregroundStyle(AppDesign.accent)
        }

        VStack(alignment: .leading, spacing: 3) {
          Text(login ?? "使用 GitHub 登录")
            .font(.headline)
            .foregroundStyle(AppDesign.ink)
          Text(syncSummary)
            .font(.footnote)
            .foregroundStyle(AppDesign.inkSecondary)
            .lineLimit(1)
        }

        Spacer()

        Image(systemName: "chevron.right")
          .font(.caption.weight(.semibold))
          .foregroundStyle(AppDesign.inkTertiary)
      }
      .flatCard(padding: 15)
    }
    .buttonStyle(.plain)
  }

  private var voiceAndInputSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "语音与输入")
      FlatGroupContainer {
        settingsRow(
          title: "语音设置",
          subtitle: controller.asrTitle,
          icon: "waveform.circle.fill",
          tint: AppDesign.accent
        ) {
          router.push(.speechSettings)
        }
        FlatRowDivider(leadingInset: 54)
        settingsRow(
          title: "键盘设置",
          subtitle: "\(Int((controller.preferences.keyboardScale * 100).rounded()))% · \(controller.preferences.voiceButtonPlacement.title)",
          icon: "keyboard.fill",
          tint: AppDesign.teal
        ) {
          router.push(.keyboardSettings)
        }
        FlatRowDivider(leadingInset: 54)
        settingsRow(
          title: "打字设置",
          subtitle: controller.preferences.language.title,
          icon: "textformat.abc",
          tint: AppDesign.manualGreen
        ) {
          router.push(.typingSettings)
        }
        FlatRowDivider(leadingInset: 54)
        settingsRow(
          title: "添加 OpenLess 键盘",
          subtitle: controller.groupAvailable ? "已配置共享容器" : "未启用完全访问",
          icon: "plus.circle.fill",
          tint: .orange
        ) {
          router.push(.keyboardInstallation)
        }
      }
    }
  }

  private var generalSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "通用")
      FlatGroupContainer {
        settingsRow(
          title: "界面语言与外观",
          subtitle: "\(controller.interfacePreferences.language.displayTitle) · \(controller.interfacePreferences.theme.displayTitle)",
          icon: "paintbrush.fill",
          tint: .purple
        ) {
          router.push(.interfacePreferences)
        }
      }
    }
  }

  private var helpAndAboutSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "帮助与关于")
      FlatGroupContainer {
        settingsRow(title: "帮助中心", subtitle: nil, icon: "questionmark.circle.fill", tint: AppDesign.accent) {
          router.push(.help)
        }
        FlatRowDivider(leadingInset: 54)
        settingsRow(title: "版本说明", subtitle: nil, icon: "doc.text.fill", tint: AppDesign.inkSecondary) {
          router.push(.releaseNotes)
        }
        FlatRowDivider(leadingInset: 54)
        settingsRow(title: "隐私与数据", subtitle: nil, icon: "hand.raised.fill", tint: AppDesign.success) {
          router.push(.privacy)
        }
        FlatRowDivider(leadingInset: 54)
        settingsRow(title: "开源许可", subtitle: nil, icon: "doc.plaintext.fill", tint: AppDesign.inkSecondary) {
          router.push(.licenses)
        }
        FlatRowDivider(leadingInset: 54)
        Button {
          handleVersionTap()
        } label: {
          HStack(spacing: 12) {
            Image(systemName: "info.circle.fill")
              .font(.system(size: 16, weight: .semibold))
              .foregroundStyle(AppDesign.inkSecondary)
              .frame(width: 28, height: 28)
              .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(AppDesign.surfaceSecondary))
            Text("版本号")
              .font(.subheadline.weight(.medium))
              .foregroundStyle(AppDesign.ink)
            Spacer()
            Text(appVersionText)
              .font(.footnote.monospacedDigit())
              .foregroundStyle(AppDesign.inkSecondary)
          }
          .padding(.horizontal, 16)
          .frame(height: 52)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
      }
    }
  }

  private var advancedSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "高级")
      FlatGroupContainer {
        settingsRow(
          title: "开发者模式",
          subtitle: "ASR、LLM、自定义 API 与处理管线",
          icon: "wrench.and.screwdriver.fill",
          tint: .orange
        ) {
          router.push(.developerMode)
        }
      }
    }
  }

  private func settingsRow(
    title: String,
    subtitle: String?,
    icon: String,
    tint: Color,
    action: @escaping () -> Void
  ) -> some View {
    Button {
      AppHaptics.selection()
      action()
    } label: {
      HStack(spacing: 12) {
        Image(systemName: icon)
          .font(.system(size: 15, weight: .semibold))
          .foregroundStyle(tint)
          .frame(width: 28, height: 28)
          .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(tint.opacity(0.14)))

        VStack(alignment: .leading, spacing: 2) {
          Text(title)
            .font(.subheadline.weight(.medium))
            .foregroundStyle(AppDesign.ink)
          if let subtitle, !subtitle.isEmpty {
            Text(subtitle)
              .font(.caption)
              .foregroundStyle(AppDesign.inkSecondary)
              .lineLimit(1)
          }
        }
        Spacer()
        Image(systemName: "chevron.right")
          .font(.caption.weight(.semibold))
          .foregroundStyle(AppDesign.inkTertiary)
      }
      .padding(.horizontal, 16)
      .frame(minHeight: 54)
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
  }

  private func handleVersionTap() {
    versionTapCount += 1
    if versionTapCount >= 7 {
      versionTapCount = 0
      let nextState = !controller.developerMode
      dialogAPI.confirm(
        title: nextState ? "开启开发者模式" : "退出开发者模式",
        message: nextState ? "将重载核心以启用自定义 ASR、LLM 与多模态提供商配置。" : "将重载核心并恢复本地默认识别配置。",
        confirmTitle: nextState ? "开启并重载" : "退出并重载",
        destructive: false
      ) {
        Task {
          await controller.reloadDeveloperMode(nextState)
          dialogAPI.showToast(nextState ? "已开启开发者模式" : "已退出开发者模式", tone: .success)
        }
      }
    } else if versionTapCount >= 4 {
      dialogAPI.showToast("再点击 \(7 - versionTapCount) 次切换开发者模式", tone: .info, duration: 1.2)
    }
  }
}
