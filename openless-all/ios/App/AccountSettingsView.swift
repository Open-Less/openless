import Combine
import SwiftUI
import UIKit

struct AccountSettingsView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var accountSettings: AccountSettings
  @ObservedObject var dialogAPI: DialogAPI

  private enum AccountSheet {
    case createVault(EnablePreparationResponse)
    case unlock
    case changePassword
    case serverConfig
    case restorePreview(RestorePreview)

  }

  @Environment(\.openURL) private var openURL
  @Environment(\.scenePhase) private var scenePhase

  private var pollTimer = Timer.publish(every: 1.0, on: .main, in: .common).autoconnect()

  private var status: AccountStatus? { accountSettings.status }
  private var e2ee: EncryptedSyncStatus? { accountSettings.e2ee }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        profileHeaderCard

        if let err = accountSettings.error {
          Text(err)
            .font(.footnote)
            .foregroundStyle(AppDesign.danger)
            .frame(maxWidth: .infinity, alignment: .leading)
            .flatCard(padding: 12)
        }

        if accountSettings.hasFlow {
          deviceFlowCard
        }

        if !accountSettings.isSignedInForSync && !accountSettings.hasFlow {
          signInSection
        }

        if accountSettings.isSignedInForSync {
          e2eeSyncSection
        }

        serverSection

        if accountSettings.isSignedInForSync {
          dangerZoneSection
        }
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 28)
    }
    .softScrollEdges([.top, .bottom])
    .navigationTitle("账户与云同步")
    .navigationBarTitleDisplayMode(.large)
    .toolbar {
      ToolbarItem(placement: .topBarTrailing) {
        if accountSettings.isCurrentOperationCancellable {
          Button("取消") {
            accountSettings.cancelCurrentOperation()
          }
        } else {
          Button {
            AppHaptics.selection()
            Task { await accountSettings.load() }
          } label: {
            if accountSettings.operation == .loading {
              ProgressView().controlSize(.small)
            } else {
              Image(systemName: "arrow.clockwise")
            }
          }
          .disabled(accountSettings.blocked)
          .accessibilityLabel("刷新状态")
        }
      }
    }
    .onAppear {
      accountSettings.setLifecycle(visible: true, foreground: scenePhase == .active)
    }
    .onDisappear {
      accountSettings.setLifecycle(visible: false, foreground: scenePhase == .active)
    }
    .onChange(of: scenePhase) { phase in
      accountSettings.setLifecycle(visible: true, foreground: phase == .active)
    }
    .onReceive(pollTimer) { _ in
      if accountSettings.hasFlow {
        Task { await accountSettings.tick() }
      }
    }
    .onChange(of: accountSettings.notice) { msg in
      if let msg, !msg.isEmpty {
        dialogAPI.showToast(msg, tone: .success)
      }
    }
  }

  private func present(_ sheet: AccountSheet) {
    dialogAPI.presentSheet {
      switch sheet {
      case .createVault(let prep):
        CreateVaultSheet(prep: prep, accountSettings: accountSettings)
          .presentationDetents([.medium, .large])
      case .unlock:
        UnlockVaultSheet(accountSettings: accountSettings)
          .presentationDetents([.medium, .large])
      case .changePassword:
        ChangeSyncPasswordSheet(accountSettings: accountSettings)
          .presentationDetents([.medium, .large])
      case .serverConfig:
        SyncServerConfigSheet(accountSettings: accountSettings)
          .presentationDetents([.medium, .large])
      case .restorePreview(let preview):
        RestoreConflictSheet(preview: preview, accountSettings: accountSettings)
          .presentationDetents([.medium, .large])
      }
    }
  }

  private var profileHeaderCard: some View {
    let login = status?.profileLogin
    let badgeText: String = {
      if status?.isOfflineCached == true { return "离线缓存" }
      if accountSettings.isCustomSyncSignedIn { return "自建服务器" }
      if login != nil { return "已验证" }
      return "未登录"
    }()
    let badgeColor: Color = login != nil || accountSettings.isCustomSyncSignedIn ? AppDesign.success : AppDesign.inkSecondary

    return HStack(spacing: 14) {
      if let login {
        AccountAvatar(login: login, size: 58)
      } else {
        ZStack {
        Circle()
          .fill(AppDesign.accentSoft)
          .frame(width: 56, height: 56)
        Image(systemName: "person.crop.circle")
          .font(.system(size: 30))
          .foregroundStyle(AppDesign.accent)
      }
      }

      VStack(alignment: .leading, spacing: 4) {
        HStack(spacing: 8) {
          Text(login ?? (accountSettings.isCustomSyncSignedIn ? "自建同步账户" : "尚未登录"))
            .font(.headline)
            .foregroundStyle(AppDesign.ink)
          Text(badgeText)
            .font(.caption2.weight(.semibold))
            .foregroundStyle(badgeColor)
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background(Capsule().fill(badgeColor.opacity(0.14)))
        }

        Text(syncStatusSummaryText)
          .font(.caption)
          .foregroundStyle(AppDesign.inkSecondary)
      }
      Spacer()
    }
    .flatCard()
  }

  private var syncStatusSummaryText: String {
    guard let e2ee else { return "登录 GitHub 或配置自建同步服务器后即可开启加密云同步" }
    switch e2ee.summaryState {
    case .disabled: return "端到端加密云同步未开启"
    case .locked: return "云端存在加密备份，输入同步密码解锁"
    case .unlocked:
      if let at = e2ee.lastSyncedAt, !at.isEmpty {
        return "已解锁 · 最近同步 \(at)"
      }
      return e2ee.enabled ? "已解锁 · 自动加密同步中" : "已解锁 · 自动同步已暂停"
    case .syncing: return "正在与云端同步…"
    case .conflict: return "检测到本地与云端冲突，请审阅合并"
    case .error: return "同步状态异常，请刷新或检查网络"
    }
  }

  private var signInSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "GitHub 登录")
      FlatGroupContainer {
        Button {
          AppHaptics.selection()
          Task { await accountSettings.beginSignIn() }
        } label: {
          HStack {
            Image(systemName: "person.badge.key.fill")
              .foregroundStyle(AppDesign.accent)
            Text("使用 GitHub 登录")
              .font(.subheadline.weight(.semibold))
              .foregroundStyle(AppDesign.accent)
            Spacer()
            if accountSettings.operation == .starting {
              ProgressView().controlSize(.small)
            } else {
              Image(systemName: "chevron.right")
                .font(.caption.weight(.semibold))
                .foregroundStyle(AppDesign.inkTertiary)
            }
          }
          .padding(.horizontal, 16)
          .frame(height: 52)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(accountSettings.blocked)
      }
    }
  }

  private var deviceFlowCard: some View {
    VStack(alignment: .leading, spacing: 14) {
      Text("GitHub 设备授权")
        .font(.headline)
        .foregroundStyle(AppDesign.ink)

      if let code = accountSettings.userCode {
        HStack {
          Text(code)
            .font(.system(.title2, design: .monospaced).weight(.bold))
            .foregroundStyle(AppDesign.ink)
            .textSelection(.enabled)
          Spacer()
          Button {
            UIPasteboard.general.string = code
            AppHaptics.selection()
            dialogAPI.showToast("已复制授权码 \(code)", tone: .success)
          } label: {
            Label("复制", systemImage: "doc.on.doc")
              .font(.footnote.weight(.semibold))
              .foregroundStyle(AppDesign.accent)
              .padding(.horizontal, 12)
              .padding(.vertical, 6)
              .background(Capsule().fill(AppDesign.accentSoft))
          }
          .buttonStyle(.plain)
        }
        .padding(14)
        .background(RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous).fill(AppDesign.surfaceSecondary))

        Text("剩余 \(accountSettings.secondsRemaining) 秒 · 轮询间隔 \(accountSettings.pollingInterval) 秒")
          .font(.caption.monospacedDigit())
          .foregroundStyle(AppDesign.inkSecondary)

        HStack(spacing: 10) {
          Button {
            if let url = URL(string: AccountAuthorization.trustedVerificationURL) {
              openURL(url)
            }
          } label: {
            Text("打开 GitHub 授权网页")
              .font(.subheadline.weight(.semibold))
              .foregroundStyle(.white)
              .frame(maxWidth: .infinity)
              .frame(height: 44)
              .background(RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous).fill(AppDesign.accent))
          }
          .buttonStyle(.plain)

          Button {
            Task { await accountSettings.cancelSignIn() }
          } label: {
            Text("取消")
              .font(.subheadline.weight(.medium))
              .foregroundStyle(AppDesign.inkSecondary)
              .padding(.horizontal, 16)
              .frame(height: 44)
              .background(RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous).fill(AppDesign.surfaceSecondary))
          }
          .buttonStyle(.plain)
          .disabled(!accountSettings.canCancel)
        }

        if accountSettings.needsPollRetry {
          Button("重试轮询") {
            accountSettings.retryPolling()
          }
          .font(.footnote.weight(.semibold))
          .foregroundStyle(AppDesign.accent)
        }
      } else {
        HStack(spacing: 10) {
          ProgressView().controlSize(.small)
          Text("正在向 GitHub 请求设备授权码…")
            .font(.subheadline)
            .foregroundStyle(AppDesign.inkSecondary)
        }
      }
    }
    .flatCard()
  }

  private var e2eeSyncSection: some View {
    let summary = e2ee?.summaryState ?? .disabled
    return VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "端到端加密云同步（E2EE）")
      Text("仅同步历史文本、词典、风格和润色模式。")
        .font(.footnote)
        .foregroundStyle(AppDesign.inkSecondary)
        .padding(.horizontal, 6)
        .padding(.bottom, 8)
      FlatGroupContainer {
        switch summary {
        case .disabled:
          actionRow(title: "设置同步密码并开启", icon: "lock.badge.clock.fill", tint: AppDesign.accent) {
            Task { await prepareSync() }
          }

        case .locked:
          actionRow(title: "输入密码解锁云同步", icon: "lock.open.fill", tint: AppDesign.accent) {
            if e2ee?.consentVersion == nil { Task { await prepareSync() } }
            else { present(.unlock) }
          }

        case .unlocked, .syncing, .conflict, .error:
          Toggle(isOn: Binding(
            get: { e2ee?.enabled ?? false },
            set: { next in
              Task { _ = await accountSettings.setEnabled(next) }
            }
          )) {
            Text("自动加密同步")
              .font(.subheadline.weight(.medium))
              .foregroundStyle(AppDesign.ink)
          }
          .disabled(accountSettings.blocked)
          .padding(.horizontal, 16)
          .frame(height: 50)

          FlatRowDivider()
          actionRow(
            title: accountSettings.operation == .syncing ? "正在同步…" : "立即同步",
            icon: "arrow.triangle.2.circlepath",
            tint: AppDesign.accent,
            disabled: !accountSettings.canSyncNow
          ) {
            Task { _ = await accountSettings.syncNow() }
          }

          FlatRowDivider()
          actionRow(title: "恢复与冲突合并", icon: "arrow.uturn.down.circle", tint: AppDesign.teal) {
            Task {
              if let preview = await accountSettings.previewRestore() {
                present(.restorePreview(preview))
              }
            }
          }

          FlatRowDivider()
          actionRow(title: "锁定同步密钥", icon: "lock.fill", tint: .orange) {
            Task { _ = await accountSettings.lock() }
          }

          FlatRowDivider()
          actionRow(title: "修改同步密码", icon: "key.fill", tint: AppDesign.inkSecondary) {
            present(.changePassword)
          }
        }
      }
    }
  }

  private func prepareSync() async {
    guard let preparation = await accountSettings.prepareEnable() else { return }
    switch preparation.nextStep {
    case "create": present(.createVault(preparation))
    case "unlock": present(.unlock)
    case "restore_review":
      if let preview = await accountSettings.previewRestore() { present(.restorePreview(preview)) }
    case "ready": _ = await accountSettings.setEnabled(true)
    default: break
    }
  }

  private var serverSection: some View {
    let origin = status?.sync.customServerOrigin ?? status?.sync.serviceOrigin ?? "https://apic.openless.top:9443"
    return VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "同步服务器")
      FlatGroupContainer {
        Button {
          AppHaptics.selection()
          present(.serverConfig)
        } label: {
          HStack {
            VStack(alignment: .leading, spacing: 2) {
              Text(status?.sync.isCustomServerConfigured == true ? "自建同步服务器" : "官方同步服务器")
                .font(.subheadline.weight(.medium))
                .foregroundStyle(AppDesign.ink)
              Text(origin)
                .font(.caption)
                .foregroundStyle(AppDesign.inkSecondary)
                .lineLimit(1)
            }
            Spacer()
            Image(systemName: "chevron.right")
              .font(.caption.weight(.semibold))
              .foregroundStyle(AppDesign.inkTertiary)
          }
          .padding(.horizontal, 16)
          .frame(height: 58)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
      }
    }
  }

  private var dangerZoneSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "数据与账户管理")
      FlatGroupContainer {
        if e2ee?.vaultId != nil {
          actionRow(title: "删除云端加密备份", icon: "trash.fill", tint: AppDesign.danger) {
            dialogAPI.confirm(
              title: "删除云端加密备份",
              message: "仅删除云端加密副本，您的本机词典、风格与历史记录会保留。",
              confirmTitle: "删除云端备份",
              destructive: true
            ) {
              Task { _ = await accountSettings.deleteRemote(confirmed: true) }
            }
          }
          FlatRowDivider()
        }

        actionRow(title: "重置本地同步缓存", icon: "arrow.counterclockwise", tint: .orange) {
          dialogAPI.confirm(
            title: "重置本地同步缓存",
            message: "仅清理本地加密同步日志并重载核心，本机词典、风格与历史记录不会丢失。",
            confirmTitle: "重置并重载",
            destructive: true
          ) {
            Task { await controller.resetLocalSyncStateAndReload() }
          }
        }

        FlatRowDivider()

        actionRow(title: accountSettings.isCustomSyncSignedIn ? "断开自建同步连接" : "退出账户", icon: "rectangle.portrait.and.arrow.right", tint: AppDesign.danger) {
          dialogAPI.confirm(
            title: accountSettings.isCustomSyncSignedIn ? "断开自建同步连接" : "退出 GitHub 账户",
            message: "退出后将停止云同步，本机数据保持不变。",
            confirmTitle: "退出",
            destructive: true
          ) {
            Task {
              if accountSettings.isCustomSyncSignedIn {
                _ = await accountSettings.signOutCustomSync()
              } else {
                await accountSettings.confirmSignOut()
              }
            }
          }
        }
      }
    }
  }

  private func actionRow(
    title: String,
    icon: String,
    tint: Color,
    disabled: Bool = false,
    action: @escaping () -> Void
  ) -> some View {
    Button {
      AppHaptics.selection()
      action()
    } label: {
      HStack(spacing: 12) {
        Image(systemName: icon)
          .font(.system(size: 15, weight: .semibold))
          .foregroundStyle(disabled ? AppDesign.inkTertiary : tint)
          .frame(width: 24)
        Text(title)
          .font(.subheadline.weight(.medium))
          .foregroundStyle(disabled ? AppDesign.inkTertiary : (tint == AppDesign.danger ? AppDesign.danger : AppDesign.ink))
        Spacer()
        Image(systemName: "chevron.right")
          .font(.caption.weight(.semibold))
          .foregroundStyle(AppDesign.inkTertiary)
      }
      .padding(.horizontal, 16)
      .frame(height: 50)
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .disabled(disabled || accountSettings.blocked)
  }
}

// MARK: - E2EE Sheets

private struct CreateVaultSheet: View {
  let prep: EnablePreparationResponse
  @ObservedObject var accountSettings: AccountSettings
  @Environment(\.dismiss) private var dismiss

  @State private var password = ""
  @State private var confirm = ""
  @State private var rememberKey = true

  private var valid: Bool {
    SyncPasswordPolicy.meetsBasicRequirements(password) && password == confirm && !accountSettings.blocked
  }

  var body: some View {
    NavigationStack {
      Form {
        Section("同步密码（12–128 位，含大小写字母与数字）") {
          SecureField("设置同步密码", text: $password)
          SecureField("再次输入密码", text: $confirm)
          Toggle("在本机钥匙串记住密钥", isOn: $rememberKey)
        }
        if !confirm.isEmpty && password != confirm {
          Text("两次输入的密码不一致").font(.caption).foregroundStyle(AppDesign.danger)
        }
      }
      .navigationTitle("开启加密云同步")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("取消") { dismiss() } }
        ToolbarItem(placement: .confirmationAction) {
          Button("创建并开启") {
            Task {
              let ok = await accountSettings.createVault(
                password: password,
                passwordConfirmation: confirm,
                rememberKey: rememberKey,
                consentVersion: prep.sync.consentVersion,
                observedRevision: prep.sync.remoteRevision ?? ""
              )
              if ok { dismiss() }
            }
          }
          .disabled(!valid)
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
        Section("输入同步密码") {
          SecureField("同步密码", text: $password)
          Toggle("在本机钥匙串记住密钥", isOn: $rememberKey)
        }
        if let err = accountSettings.error {
          Text(err).font(.caption).foregroundStyle(AppDesign.danger)
        }
      }
      .navigationTitle("解锁云同步")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("取消") { dismiss() } }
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

private struct ChangeSyncPasswordSheet: View {
  @ObservedObject var accountSettings: AccountSettings
  @Environment(\.dismiss) private var dismiss

  @State private var current = ""
  @State private var next = ""
  @State private var confirm = ""
  @State private var rememberKey = true

  private var valid: Bool {
    !current.isEmpty && SyncPasswordPolicy.meetsBasicRequirements(next) && next == confirm && !accountSettings.blocked
  }

  var body: some View {
    NavigationStack {
      Form {
        Section {
          SecureField("当前同步密码", text: $current)
          SecureField("新密码（至少 8 位）", text: $next)
          SecureField("确认新密码", text: $confirm)
          Toggle("记住新密钥", isOn: $rememberKey)
        }
      }
      .navigationTitle("修改同步密码")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("取消") { dismiss() } }
        ToolbarItem(placement: .confirmationAction) {
          Button("保存") {
            Task {
              if await accountSettings.changePassword(currentPassword: current, newPassword: next, confirmation: confirm, rememberKey: rememberKey) {
                dismiss()
              }
            }
          }
          .disabled(!valid)
        }
      }
    }
  }
}

private struct SyncServerConfigSheet: View {
  @ObservedObject var accountSettings: AccountSettings
  @Environment(\.dismiss) private var dismiss

  @State private var origin: String
  @State private var token = ""

  init(accountSettings: AccountSettings) {
    self.accountSettings = accountSettings
    _origin = State(initialValue: accountSettings.status?.sync.customServerOrigin ?? "")
  }

  var body: some View {
    NavigationStack {
      Form {
        Section("服务器地址（留空恢复官方）") {
          TextField("https://sync.example.com", text: $origin)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
          SecureField("访问 Token（自建服务器必填）", text: $token)
        }
        if accountSettings.status?.sync.isCustomServerConfigured == true && !accountSettings.isCustomSyncSignedIn {
          Section {
            Button("使用已保存 Token 连接") {
              Task {
                if await accountSettings.signInWithToken() { dismiss() }
              }
            }
          }
        }
      }
      .navigationTitle("同步服务器")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("取消") { dismiss() } }
        ToolbarItem(placement: .confirmationAction) {
          Button("保存") {
            Task {
              if await accountSettings.configureServer(origin: origin, token: token) {
                dismiss()
              }
            }
          }
          .disabled(accountSettings.blocked)
        }
      }
    }
  }
}

private struct RestoreConflictSheet: View {
  let preview: RestorePreview
  @ObservedObject var accountSettings: AccountSettings
  @Environment(\.dismiss) private var dismiss

  @State private var mode: RestoreApplyMode = .merge
  @State private var choices: [String: String] = [:]

  var body: some View {
    NavigationStack {
      Form {
        Section("恢复模式") {
          Picker("模式", selection: $mode) {
            Text("合并本地与云端").tag(RestoreApplyMode.merge)
            Text("云端覆盖本地").tag(RestoreApplyMode.replaceLocal)
          }
          .pickerStyle(.segmented)
        }

        if !preview.conflicts.isEmpty && mode == .merge {
          Section("冲突项（\(preview.conflicts.count)）") {
            ForEach(preview.conflicts) { item in
              VStack(alignment: .leading, spacing: 6) {
                Text("\(item.kind) · \(item.reason)").font(.subheadline.weight(.semibold))
                Picker("保留", selection: Binding(
                  get: { choices[item.id] ?? "remote" },
                  set: { choices[item.id] = $0 }
                )) {
                  Text("保留云端").tag("remote")
                  Text("保留本机").tag("local")
                }
                .pickerStyle(.segmented)
              }
            }
          }
        }
      }
      .navigationTitle("恢复与冲突合并")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) { Button("取消") { dismiss() } }
        ToolbarItem(placement: .confirmationAction) {
          Button("应用") {
            let resolved = preview.conflicts.map { SyncConflictChoice(id: $0.id, side: choices[$0.id] ?? "remote") }
            Task {
              if await accountSettings.applyRestore(previewId: preview.previewId, mode: mode, conflictChoices: resolved) {
                dismiss()
              }
            }
          }
          .disabled(accountSettings.blocked)
        }
      }
    }
  }
}
