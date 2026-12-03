import SwiftUI

// MARK: - L2 Account & E2EE Sync Screen

struct AccountSettingsScreen: View {
  @ObservedObject var controller: AppController
  @ObservedObject var accountSettings: AccountSettings
  @ObservedObject var dialogAPI: DialogAPI

  @Environment(\.scenePhase) private var scenePhase
  @Environment(\.openURL) private var openURL

  @State private var flowPollTask: Task<Void, Never>?
  @State private var activeSheet: E2EESheetKind?
  @State private var createPrep: EnablePreparationResponse?
  @State private var restorePreview: RestorePreview?

  private enum E2EESheetKind: Identifiable {
    case createVault
    case unlockVault
    case restorePreview
    case changePassword
    case customServer

    var id: Int {
      switch self {
      case .createVault: 0
      case .unlockVault: 1
      case .restorePreview: 2
      case .changePassword: 3
      case .customServer: 4
      }
    }
  }

  private var status: AccountStatus? { accountSettings.status }
  private var e2ee: EncryptedSyncStatus? { accountSettings.e2ee }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        if let err = accountSettings.error, !err.isEmpty {
          RigidCardContainer(
            cornerRadius: AppDesign.Radius.control,
            fillColor: AppDesign.danger.opacity(0.10),
            strokeColor: AppDesign.danger.opacity(0.30)
          ) {
            Text(err)
              .font(.footnote)
              .foregroundStyle(AppDesign.danger)
              .padding(12)
              .frame(maxWidth: .infinity, alignment: .leading)
          }
        }

        accountIdentitySection

        if accountSettings.hasFlow {
          githubFlowSection
        }

        encryptedSyncSection

        customSyncServerSection
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges()
    .opaqueRouteSurface()
    .navigationTitle("账号与云同步")
    .navigationBarTitleDisplayMode(.inline)
    .refreshable {
      await accountSettings.load()
    }
    .task {
      accountSettings.setLifecycle(visible: true, foreground: scenePhase == .active)
      await accountSettings.load()
    }
    .onChange(of: scenePhase) { phase in
      accountSettings.setLifecycle(visible: true, foreground: phase == .active)
    }
    .onChange(of: accountSettings.hasFlow) { active in
      updateFlowPolling(active: active && !accountSettings.needsPollRetry)
    }
    .onChange(of: accountSettings.needsPollRetry) { needsRetry in
      updateFlowPolling(active: accountSettings.hasFlow && !needsRetry)
    }
    .onChange(of: accountSettings.notice) { msg in
      if let msg, !msg.isEmpty {
        dialogAPI.showToast(msg, tone: .info)
      }
    }
    .onDisappear {
      flowPollTask?.cancel()
      accountSettings.setLifecycle(visible: false, foreground: false)
    }
    .sheet(item: $activeSheet) { sheet in
      switch sheet {
      case .createVault:
        CreateVaultSheet(
          accountSettings: accountSettings,
          prep: createPrep
        )
      case .unlockVault:
        UnlockVaultSheet(accountSettings: accountSettings)
      case .restorePreview:
        RestorePreviewSheet(
          accountSettings: accountSettings,
          preview: restorePreview
        )
      case .changePassword:
        ChangePasswordSheet(accountSettings: accountSettings)
      case .customServer:
        CustomServerSheet(accountSettings: accountSettings)
      }
    }
  }

  // MARK: - Account Identity

  private var accountIdentitySection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "账号状态")
      FlatGroupContainer {
        HStack(spacing: 12) {
          KubaiDuotoneIcon(
            status?.profileLogin != nil ? .userCheck : .user,
            tint: AppDesign.accent,
            size: 36
          )
          VStack(alignment: .leading, spacing: 3) {
            Text(status?.profileLogin ?? "未登录 GitHub")
              .font(.body.weight(.semibold))
              .foregroundStyle(AppDesign.ink)
            Text(identitySubtitle)
              .font(.caption)
              .foregroundStyle(AppDesign.inkSecondary)
          }
          Spacer()
          if accountSettings.operation != nil {
            ProgressView()
          }
        }
        .padding(16)

        FlatRowDivider()

        if status?.profileLogin == nil {
          Button {
            Task { await accountSettings.beginSignIn() }
          } label: {
            Text("使用 GitHub 登录")
              .font(.body.weight(.semibold))
              .foregroundStyle(AppDesign.accent)
              .frame(maxWidth: .infinity)
              .frame(minHeight: 50)
              .contentShape(Rectangle())
          }
          .buttonStyle(.plain)
          .disabled(accountSettings.blocked)
        } else {
          Button(role: .destructive) {
            dialogAPI.confirm(
              title: "退出登录？",
              message: "退出后本地词典与风格保留，云同步将暂停。",
              confirmTitle: "退出登录",
              destructive: true
            ) {
              Task { await accountSettings.confirmSignOut() }
            }
          } label: {
            Text("退出登录")
              .font(.body.weight(.medium))
              .foregroundStyle(AppDesign.danger)
              .frame(maxWidth: .infinity)
              .frame(minHeight: 50)
              .contentShape(Rectangle())
          }
          .buttonStyle(.plain)
          .disabled(accountSettings.blocked)
        }
      }
    }
  }

  private var githubFlowSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "设备授权")
      FlatGroupContainer {
        VStack(alignment: .leading, spacing: 10) {
          HStack {
            Text("授权码")
              .font(.subheadline)
              .foregroundStyle(AppDesign.inkSecondary)
            Spacer()
            Text(accountSettings.userCode ?? "")
              .font(.system(.title3, design: .monospaced).weight(.bold))
              .foregroundStyle(AppDesign.ink)
              .textSelection(.enabled)
          }

          Text("剩余 \(accountSettings.secondsRemaining) 秒")
            .font(.caption)
            .foregroundStyle(AppDesign.inkSecondary)

          HStack(spacing: 10) {
            Button("打开 GitHub 授权页") {
              UIPasteboard.general.string = accountSettings.userCode
              if let url = URL(string: "https://github.com/login/device") {
                openURL(url)
              }
            }
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(.white)
            .padding(.horizontal, 14)
            .frame(height: 38)
            .background(Capsule().fill(AppDesign.accent))
            .buttonStyle(.plain)

            if accountSettings.needsPollRetry {
              Button("重试检查") {
                accountSettings.retryPolling()
              }
              .font(.subheadline.weight(.medium))
              .foregroundStyle(AppDesign.accent)
            }

            Spacer()

            if accountSettings.canCancel {
              Button("取消") {
                Task { await accountSettings.cancelSignIn() }
              }
              .font(.subheadline)
              .foregroundStyle(AppDesign.danger)
            }
          }
        }
        .padding(16)
      }
    }
  }

  // MARK: - E2EE Sync Section (Explicit Sync Scope Copy)

  private var encryptedSyncSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "端到端加密云同步", trailing: "历史 · 词典 · 风格 · 密钥")
      FlatGroupContainer {
        HStack(spacing: 12) {
          KubaiLineIcon(e2ee?.isUnlocked == true ? .unlock : .lock, size: 18)
            .foregroundStyle(syncTone)
          VStack(alignment: .leading, spacing: 3) {
            Text(syncTitle)
              .font(.body.weight(.medium))
              .foregroundStyle(AppDesign.ink)
            Text("同步范围：历史记录、词典与预设纠错、风格及 API 密钥（不含本地录音与设备偏好）")
              .font(.caption)
              .foregroundStyle(AppDesign.inkSecondary)
              .fixedSize(horizontal: false, vertical: true)
          }
          Spacer()
        }
        .padding(16)

        if let last = e2ee?.lastSyncedAt, !last.isEmpty {
          FlatRowDivider()
          HStack {
            Text("上次同步")
              .font(.subheadline)
              .foregroundStyle(AppDesign.inkSecondary)
            Spacer()
            Text(last)
              .font(.caption.monospacedDigit())
              .foregroundStyle(AppDesign.inkTertiary)
          }
          .padding(.horizontal, 16)
          .frame(minHeight: 46)
        }

        if accountSettings.isSignedInForSync {
          FlatRowDivider()
          syncActionsRows
        }
      }
    }
  }

  @ViewBuilder
  private var syncActionsRows: some View {
    if e2ee?.summaryState == .disabled {
      actionRow(title: "开启端到端加密同步", color: AppDesign.accent) {
        Task {
          let prep = await accountSettings.prepareEnable()
          createPrep = prep
          activeSheet = prep?.sync.hasCloudSnapshot == true ? .unlockVault : .createVault
        }
      }
    } else if e2ee?.summaryState == .locked {
      actionRow(title: "解锁同步密钥", color: AppDesign.accent) {
        activeSheet = .unlockVault
      }
    } else {
      if accountSettings.canSyncNow {
        actionRow(title: "立即同步", color: AppDesign.accent) {
          Task { _ = await accountSettings.syncNow() }
        }
        FlatRowDivider()
      }

      actionRow(title: "检查云端恢复与合并", color: AppDesign.ink) {
        Task {
          if let preview = await accountSettings.previewRestore() {
            restorePreview = preview
            activeSheet = .restorePreview
          }
        }
      }

      FlatRowDivider()

      actionRow(title: "修改同步密码", color: AppDesign.ink) {
        activeSheet = .changePassword
      }

      FlatRowDivider()

      actionRow(title: "锁定同步密钥", color: AppDesign.ink) {
        dialogAPI.confirm(
          title: "锁定同步密钥？",
          message: "锁定后本机不再自动同步，需要重新输入密码解锁。",
          confirmTitle: "锁定",
          destructive: false
        ) {
          Task { _ = await accountSettings.lock() }
        }
      }

      FlatRowDivider()

      actionRow(title: "关闭同步", color: AppDesign.danger) {
        dialogAPI.confirm(
          title: "关闭云同步？",
          message: "本地词典与风格保留，云端数据不会被删除。",
          confirmTitle: "关闭同步",
          destructive: true
        ) {
          Task { _ = await accountSettings.setEnabled(false) }
        }
      }

      FlatRowDivider()

      actionRow(title: "删除云端加密备份", color: AppDesign.danger) {
        dialogAPI.confirm(
          title: "永久删除云端加密备份？",
          message: "此操作将清空云端密钥仓库数据，仅保留当前设备本地内容。",
          confirmTitle: "删除云端备份",
          destructive: true
        ) {
          Task { _ = await accountSettings.deleteRemote(confirmed: true) }
        }
      }
    }
  }

  private var customSyncServerSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "同步服务器")
      FlatGroupContainer {
        Button {
          activeSheet = .customServer
        } label: {
          HStack {
            VStack(alignment: .leading, spacing: 2) {
              Text("同步服务器地址")
                .font(.body)
                .foregroundStyle(AppDesign.ink)
              Text(status?.sync.customServerOrigin ?? "官方默认同步服务")
                .font(.caption)
                .foregroundStyle(AppDesign.inkSecondary)
                .lineLimit(1)
            }
            Spacer()
            KubaiLineIcon(.chevR, size: 13)
              .foregroundStyle(AppDesign.inkTertiary)
          }
          .padding(.horizontal, 16)
          .frame(minHeight: 54)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)

        if accountSettings.isCustomSyncSignedIn {
          FlatRowDivider()
          actionRow(title: "断开自建同步令牌", color: AppDesign.danger) {
            dialogAPI.confirm(
              title: "断开自建同步连接？",
              message: nil,
              confirmTitle: "断开",
              destructive: true
            ) {
              Task { _ = await accountSettings.signOutCustomSync() }
            }
          }
        }
      }
    }
  }

  private func actionRow(title: String, color: Color, action: @escaping () -> Void) -> some View {
    Button(action: action) {
      Text(title)
        .font(.body)
        .foregroundStyle(color)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 16)
        .frame(minHeight: 50)
        .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .disabled(accountSettings.blocked)
  }

  // MARK: - On-Demand Device Flow Polling (Zero Idle 1Hz Timer)

  private func updateFlowPolling(active: Bool) {
    flowPollTask?.cancel()
    flowPollTask = nil
    guard active else { return }
    flowPollTask = Task { @MainActor in
      while !Task.isCancelled && accountSettings.hasFlow && !accountSettings.needsPollRetry {
        try? await Task.sleep(for: .seconds(1))
        guard !Task.isCancelled else { break }
        await accountSettings.tick()
      }
    }
  }

  // MARK: - Presentation Copy

  private var identitySubtitle: String {
    switch status?.authentication {
    case .verifiedLogin: return "已完成账号验证"
    case .cachedOfflineLogin: return "离线缓存已登录"
    case .unverified: return "验证待刷新"
    case .unsupported: return "当前版本暂不支持此登录状态"
    case .signedOut, .none: return "登录后可跨设备端到端加密同步词典与风格"
    }
  }

  private var syncTitle: String {
    switch e2ee?.summaryState {
    case .unlocked: return "同步已解锁并就绪"
    case .locked: return "已锁定（需要同步密码解锁）"
    case .syncing: return "正在同步加密数据…"
    case .conflict: return "检测到版本冲突"
    case .error: return "同步状态需要处理"
    case .disabled, .none: return "未开启云同步"
    }
  }

  private var syncTone: Color {
    switch e2ee?.summaryState {
    case .unlocked: AppDesign.success
    case .locked, .conflict: Color.orange
    case .syncing: AppDesign.accent
    case .error: AppDesign.danger
    case .disabled, .none: AppDesign.inkSecondary
    }
  }
}

// MARK: - E2EE Sheets

private struct CreateVaultSheet: View {
  @ObservedObject var accountSettings: AccountSettings
  let prep: EnablePreparationResponse?
  @Environment(\.dismiss) private var dismiss

  @State private var password = ""
  @State private var confirmation = ""
  @State private var rememberKey = true

  private var valid: Bool {
    SyncPasswordPolicy.meetsBasicRequirements(password) && password == confirmation
  }

  var body: some View {
    NavigationStack {
      Form {
        Section {
          SecureField("设置同步密码（12-128位，含大小写字母与数字）", text: $password)
          SecureField("确认同步密码", text: $confirmation)
          Toggle("在此设备记住密钥", isOn: $rememberKey)
        } footer: {
          Text("同步密码用于本地加密您的词典与风格，服务器不会保存明文密码。")
        }
      }
      .opaqueRouteSurface()
      .navigationTitle("创建加密备份")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("开启") {
            let rev = prep?.sync.remoteRevision ?? accountSettings.e2ee?.remoteRevision ?? "0"
            Task {
              if await accountSettings.createVault(
                password: password,
                passwordConfirmation: confirmation,
                rememberKey: rememberKey,
                observedRevision: rev
              ) {
                dismiss()
              }
            }
          }
          .disabled(!valid || accountSettings.blocked)
        }
      }
    }
  }
}

private struct UnlockVaultSheet: View {
  @ObservedObject var accountSettings: AccountSettings
  @Environment(\.dismiss) private var dismiss

  @State private var password = ""
  @State private var rememberKey = true

  var body: some View {
    NavigationStack {
      Form {
        Section {
          SecureField("输入同步密码", text: $password)
          Toggle("在此设备记住密钥", isOn: $rememberKey)
        }
      }
      .opaqueRouteSurface()
      .navigationTitle("解锁云同步")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("解锁") {
            Task {
              if await accountSettings.unlock(password: password, rememberKey: rememberKey) {
                dismiss()
              }
            }
          }
          .disabled(password.isEmpty || accountSettings.blocked)
        }
      }
    }
  }
}

private struct RestorePreviewSheet: View {
  @ObservedObject var accountSettings: AccountSettings
  let preview: RestorePreview?
  @Environment(\.dismiss) private var dismiss

  @State private var mode: RestoreApplyMode = .merge

  var body: some View {
    NavigationStack {
      Form {
        if let preview {
          Section("恢复模式") {
            Picker("合并方式", selection: $mode) {
              Text("智能合并（保留双方最新）").tag(RestoreApplyMode.merge)
              Text("覆盖云端（保留本地）").tag(RestoreApplyMode.keepLocal)
              Text("用云端覆盖本地").tag(RestoreApplyMode.replaceLocal)
            }
            .pickerStyle(.menu)
          }

          if !preview.counts.isEmpty {
            Section("预览变更") {
              ForEach(preview.counts.sorted(by: { $0.key < $1.key }), id: \.key) { key, value in
                HStack {
                  Text(key)
                  Spacer()
                  Text("\(value)")
                    .foregroundStyle(AppDesign.inkSecondary)
                }
              }
            }
          }
        }
      }
      .opaqueRouteSurface()
      .navigationTitle("云端恢复预览")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("应用") {
            guard let preview else { return }
            Task {
              if await accountSettings.applyRestore(
                previewId: preview.previewId,
                mode: mode,
                conflictChoices: []
              ) {
                dismiss()
              }
            }
          }
          .disabled(preview == nil || accountSettings.blocked)
        }
      }
    }
  }
}

private struct ChangePasswordSheet: View {
  @ObservedObject var accountSettings: AccountSettings
  @Environment(\.dismiss) private var dismiss

  @State private var current = ""
  @State private var next = ""
  @State private var confirmation = ""
  @State private var rememberKey = true

  private var valid: Bool {
    !current.isEmpty && SyncPasswordPolicy.meetsBasicRequirements(next) && next == confirmation
  }

  var body: some View {
    NavigationStack {
      Form {
        Section {
          SecureField("当前同步密码", text: $current)
          SecureField("新密码（12-128位，含大小写与数字）", text: $next)
          SecureField("确认新密码", text: $confirmation)
          Toggle("在此设备记住密钥", isOn: $rememberKey)
        }
      }
      .opaqueRouteSurface()
      .navigationTitle("修改同步密码")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("保存") {
            Task {
              if await accountSettings.changePassword(
                currentPassword: current,
                newPassword: next,
                confirmation: confirmation,
                rememberKey: rememberKey
              ) {
                dismiss()
              }
            }
          }
          .disabled(!valid || accountSettings.blocked)
        }
      }
    }
  }
}

private struct CustomServerSheet: View {
  @ObservedObject var accountSettings: AccountSettings
  @Environment(\.dismiss) private var dismiss

  @State private var origin = ""
  @State private var token = ""

  var body: some View {
    NavigationStack {
      Form {
        Section {
          TextField("https://sync.example.com（留空恢复默认）", text: $origin)
            .keyboardType(.URL)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
          SecureField("访问令牌（可选）", text: $token)
        }
      }
      .opaqueRouteSurface()
      .navigationTitle("同步服务器")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("保存") {
            let trimmedOrigin = origin.trimmingCharacters(in: .whitespacesAndNewlines)
            Task {
              if await accountSettings.configureServer(
                origin: trimmedOrigin.isEmpty ? nil : trimmedOrigin,
                token: token.trimmingCharacters(in: .whitespacesAndNewlines)
              ) {
                dismiss()
              }
            }
          }
          .disabled(accountSettings.blocked)
        }
      }
      .onAppear {
        origin = accountSettings.status?.sync.customServerOrigin ?? ""
      }
    }
  }
}
