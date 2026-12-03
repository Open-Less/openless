import SwiftUI

// MARK: - L2 Settings Root Screen

struct SettingsScreen: View {
  @ObservedObject var controller: AppController
  @ObservedObject var accountSettings: AccountSettings
  @ObservedObject var styleLibrary: StyleLibrary
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI

  @State private var searchOpen = false
  @State private var searchQuery = ""
  @State private var versionTapCount = 0
  @State private var tapResetTask: Task<Void, Never>?

  private struct SettingEntry: Identifiable {
    let id: String
    let title: String
    let keywords: [String]
    let icon: KubaiDuotoneName
    let tint: Color
    let route: AppRoute
    let value: String?
    let accessibilityID: String?
  }

  private var appVersion: String {
    let short = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "1.0"
    let build = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "1"
    return "\(short) (\(build))"
  }

  private var trimmedQuery: String {
    searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        InlineSettingsHeaderBar(
          title: "设置",
          searchOpen: $searchOpen,
          searchQuery: $searchQuery,
          searchPlaceholder: "搜索设置"
        )

        if trimmedQuery.isEmpty {
          accountCard

          settingsGroup(title: "输入与语音", entries: inputEntries)

          settingsGroup(title: "界面与偏好", entries: preferenceEntries)

          settingsGroup(title: "支持与开发者", entries: supportEntries)

          versionFooter
        } else {
          let results = allSearchableEntries.filter { entry in
            entry.title.lowercased().contains(trimmedQuery)
              || entry.keywords.contains(where: { $0.lowercased().contains(trimmedQuery) })
          }
          if results.isEmpty {
            FlatEmptyStateView(
              icon: .search,
              title: "未找到设置项",
              subtitle: "尝试换一个关键词，如“键盘”“语音”或“同步”。"
            )
            .padding(.top, 24)
          } else {
            settingsGroup(title: "搜索结果", entries: results)
          }
        }
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.top, 8)
      .padding(.bottom, 32)
    }
    .softScrollEdges()
    .task {
      if accountSettings.status == nil {
        await accountSettings.load()
      }
    }
  }

  // MARK: - Account Profile Card

  private var accountCard: some View {
    let auth = accountSettings.status?.authentication
    let loginName: String? = {
      switch auth {
      case .verifiedLogin(let login), .cachedOfflineLogin(let login):
        return login
      default:
        return nil
      }
    }()

    let syncStateText: String = {
      if accountSettings.status?.sync.isEnabled == true {
        switch accountSettings.status?.sync.summaryState {
        case .unlocked: return "端到端同步已就绪"
        case .locked: return "端到端同步已锁定"
        case .syncing: return "正在同步…"
        case .conflict: return "存在同步冲突"
        case .error: return "同步需要关注"
        default: return "已开启端到端同步"
        }
      }
      return loginName == nil ? "登录并开启词典与风格加密同步" : "管理账号与端到端加密同步"
    }()

    return Button {
      AppHaptics.selection()
      router.push(.account)
    } label: {
      RigidCardContainer(shadowEnabled: true) {
        HStack(spacing: 14) {
          KubaiDuotoneIcon(
            loginName == nil ? .user : .userCheck,
            tint: AppDesign.accent,
            size: 40
          )

          VStack(alignment: .leading, spacing: 3) {
            Text(loginName ?? "OpenLess 账号与云同步")
              .font(.headline.weight(.semibold))
              .foregroundStyle(AppDesign.ink)
            Text(syncStateText)
              .font(.caption)
              .foregroundStyle(AppDesign.inkSecondary)
              .lineLimit(1)
          }

          Spacer()

          KubaiLineIcon(.chevR, size: 14)
            .foregroundStyle(AppDesign.inkTertiary)
        }
        .padding(AppDesign.Space.card)
      }
    }
    .buttonStyle(.plain)
  }

  // MARK: - Section Data

  private var inputEntries: [SettingEntry] {
    [
      SettingEntry(
        id: "voice",
        title: "语音设置",
        keywords: ["语音", "asr", "识别", "画中画", "pip"],
        icon: .mic,
        tint: Color.indigo,
        route: .speechSettings,
        value: controller.asrTitle,
        accessibilityID: nil
      ),
      SettingEntry(
        id: "audio",
        title: "语音增强",
        keywords: ["降噪", "增益", "eq", "均衡器", "agc"],
        icon: .waveform,
        tint: AppDesign.teal,
        route: .audioEnhancement,
        value: nil,
        accessibilityID: nil
      ),
      SettingEntry(
        id: "keyboard",
        title: "键盘设置",
        keywords: ["键盘", "高度", "大小", "试用", "安装", "按钮"],
        icon: .keyboard,
        tint: AppDesign.accent,
        route: .keyboardSettings,
        value: "\(Int((controller.preferences.keyboardScale * 100).rounded()))%",
        accessibilityID: nil
      ),
      SettingEntry(
        id: "typing",
        title: "输入习惯",
        keywords: ["空格", "震动", "音效", "语言"],
        icon: .sliders,
        tint: Color.orange,
        route: .typingSettings,
        value: nil,
        accessibilityID: nil
      ),
      SettingEntry(
        id: "translation",
        title: "翻译语言",
        keywords: ["翻译", "语言", "目标"],
        icon: .globe,
        tint: AppDesign.manualGreen,
        route: .translation,
        value: nil,
        accessibilityID: nil
      ),
    ]
  }

  private var preferenceEntries: [SettingEntry] {
    [
      SettingEntry(
        id: "appearance",
        title: "界面与语言",
        keywords: ["主题", "深色", "浅色", "外观", "界面语言"],
        icon: .appearance,
        tint: Color.purple,
        route: .interfacePreferences,
        value: nil,
        accessibilityID: nil
      ),
    ]
  }

  private var supportEntries: [SettingEntry] {
    var items: [SettingEntry] = []
    if controller.developerMode {
      items.append(
        SettingEntry(
          id: "developer",
          title: "开发者设置",
          keywords: ["开发者", "模型", "api", "asr", "llm", "omni"],
          icon: .developer,
          tint: Color.orange,
          route: .developerMode,
          value: nil,
          accessibilityID: "openDeveloperSettings"
        )
      )
    }
    items.append(contentsOf: [
      SettingEntry(
        id: "help",
        title: "使用帮助",
        keywords: ["帮助", "教程", "问题"],
        icon: .help,
        tint: AppDesign.accent,
        route: .help,
        value: nil,
        accessibilityID: nil
      ),
      SettingEntry(
        id: "releaseNotes",
        title: "更新日志",
        keywords: ["更新", "版本", "日志"],
        icon: .notes,
        tint: AppDesign.teal,
        route: .releaseNotes,
        value: nil,
        accessibilityID: nil
      ),
      SettingEntry(
        id: "privacy",
        title: "隐私与安全",
        keywords: ["隐私", "安全", "加密"],
        icon: .shield,
        tint: AppDesign.manualGreen,
        route: .privacy,
        value: nil,
        accessibilityID: nil
      ),
      SettingEntry(
        id: "licenses",
        title: "开源许可",
        keywords: ["开源", "许可", "license"],
        icon: .doc,
        tint: AppDesign.inkSecondary,
        route: .licenses,
        value: nil,
        accessibilityID: nil
      ),
    ])
    return items
  }

  private var allSearchableEntries: [SettingEntry] {
    let account = SettingEntry(
      id: "account",
      title: "账号与云同步",
      keywords: ["账号", "同步", "github", "e2ee", "密码", "备份"],
      icon: .cloud,
      tint: AppDesign.accent,
      route: .account,
      value: nil,
      accessibilityID: nil
    )
    return [account] + inputEntries + preferenceEntries + supportEntries
  }

  // MARK: - Group Renderer

  private func settingsGroup(title: String, entries: [SettingEntry]) -> some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: title)
      FlatGroupContainer {
        ForEach(Array(entries.enumerated()), id: \.element.id) { index, entry in
          if index > 0 {
            FlatRowDivider(leadingInset: 58)
          }
          settingsRow(entry)
        }
      }
    }
  }

  @ViewBuilder
  private func settingsRow(_ entry: SettingEntry) -> some View {
    let row = Button {
      AppHaptics.selection()
      router.push(entry.route)
    } label: {
      HStack(spacing: 13) {
        KubaiDuotoneIcon(entry.icon, tint: entry.tint, size: 29)

        Text(entry.title)
          .font(.body)
          .foregroundStyle(AppDesign.ink)

        Spacer(minLength: 8)

        if let val = entry.value, !val.isEmpty {
          Text(val)
            .font(.subheadline)
            .foregroundStyle(AppDesign.inkSecondary)
            .lineLimit(1)
        }

        KubaiLineIcon(.chevR, size: 13)
          .foregroundStyle(AppDesign.inkTertiary)
      }
      .padding(.horizontal, 16)
      .frame(minHeight: 52)
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)

    if let accID = entry.accessibilityID {
      row.accessibilityIdentifier(accID)
    } else {
      row
    }
  }

  // MARK: - Version Footer (7-tap Developer Toggle)

  private var versionFooter: some View {
    Button {
      handleVersionTap()
    } label: {
      Text("版本 \(appVersion)")
        .font(.footnote)
        .foregroundStyle(AppDesign.inkTertiary)
        .frame(maxWidth: .infinity)
        .padding(.vertical, 8)
        .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .accessibilityIdentifier("appVersion")
  }

  private func handleVersionTap() {
    tapResetTask?.cancel()
    versionTapCount += 1
    if versionTapCount >= 7 {
      versionTapCount = 0
      let next = !controller.developerMode
      dialogAPI.confirm(
        title: next ? "开启开发者模式？" : "关闭开发者模式？",
        message: next ? "可配置自定义模型接口与通道。" : "将恢复默认用户配置。",
        confirmTitle: next ? "开启" : "关闭",
        destructive: !next
      ) {
        Task {
          await controller.reloadDeveloperMode(next)
          dialogAPI.showToast(next ? "已开启开发者模式" : "已关闭开发者模式", tone: .info)
        }
      }
      return
    }
    tapResetTask = Task {
      try? await Task.sleep(for: .seconds(2))
      guard !Task.isCancelled else { return }
      versionTapCount = 0
    }
  }
}
