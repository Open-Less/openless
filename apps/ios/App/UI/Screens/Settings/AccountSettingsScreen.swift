import SwiftUI
import UIKit

// MARK: - L2 Account & 8-Class Whitelist E2EE Cloud Sync Screen (P15)

struct AccountSettingsScreen: View {
  @ObservedObject var account: AccountSyncUseCase
  let dialogAPI: DialogAPI

  @State private var passwordSheetMode: PasswordSheetMode?
  @State private var serverSheetPresented = false
  @State private var conflictSheetPresented = false
  @State private var pendingRestorePreviewAfterUnlock = false
  @State private var syncingNow = false
  @State private var startingSignIn = false
  @State private var signingOut = false
  @State private var initialLoadInFlight = false
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  fileprivate enum PasswordSheetMode: String, Identifiable {
    case enable
    case unlock
    case change
    var id: String { rawValue }
  }

  private var loginName: String? {
    account.status?.profileLogin
  }

  private var syncInfo: AccountStatus.Sync? {
    account.status?.sync
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 0) {
        // 1. GitHub Identity & Device-Code Sign-In Card
        identitySection

        // 2. Active Device Flow Card (On-Demand Polling, Zero Idle Timer)
        AnimatedHeightReveal(isExpanded: account.flow != nil) {
          if let flow = account.flow {
            deviceFlowSection(flow)
              .padding(.top, AppDesign.Space.section)
          }
        }

        // 3. 8-Class Whitelist E2EE Cloud Sync Controls
        AnimatedHeightReveal(isExpanded: loginName != nil) {
          if loginName != nil {
            e2eeSyncSection
              .padding(.top, AppDesign.Space.section)
          }
        }

        // 4. 8-Class Whitelist Scope Disclosure
        whitelistScopeSection
          .padding(.top, AppDesign.Space.section)

        AnimatedHeightReveal(isExpanded: !(displayedSyncError ?? "").isEmpty) {
          if let bannerError = displayedSyncError, !bannerError.isEmpty {
            RigidCardContainer {
              HStack(spacing: 10) {
                Text(bannerError)
                  .font(.caption)
                  .foregroundStyle(AppDesign.danger)
                  .frame(maxWidth: .infinity, alignment: .leading)
                Button("重试") {
                  AppHaptics.selection()
                  Task { await retryFromErrorBanner() }
                }
                .font(.caption.weight(.semibold))
                .foregroundStyle(AppDesign.accent)
                .disabled(syncingNow || account.busy)
              }
              .padding(14)
            }
            .padding(.top, AppDesign.Space.section)
          }
        }
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges()
    .opaqueRouteSurface()
    .navigationTitle("账户与同步")
    .navigationBarTitleDisplayMode(.inline)
    .sheet(item: $passwordSheetMode, onDismiss: {
      guard pendingRestorePreviewAfterUnlock else { return }
      pendingRestorePreviewAfterUnlock = false
      Task {
        await openRestorePreview()
      }
    }) { mode in
      SyncPasswordSheet(
        mode: mode,
        account: account,
        dialogAPI: dialogAPI,
        onUnlockedNeedsRestore: {
          pendingRestorePreviewAfterUnlock = true
        }
      )
    }
    .sheet(isPresented: $serverSheetPresented) {
      SyncServerOriginSheet(
        initialOrigin: syncInfo?.customServerOrigin ?? syncInfo?.serviceOrigin ?? "",
        account: account,
        dialogAPI: dialogAPI
      )
    }
    .sheet(isPresented: $conflictSheetPresented) {
      if let preview = account.restorePreview {
        SyncConflictResolutionSheet(preview: preview, account: account, dialogAPI: dialogAPI)
      }
    }
    .task {
      if account.status == nil {
        initialLoadInFlight = true
      } else {
        // Let push transition settle at 120Hz before refreshing sync state in the background.
        try? await Task.sleep(for: .milliseconds(180))
        guard !Task.isCancelled else { return }
      }
      defer { initialLoadInFlight = false }
      await account.load(forceRefreshSync: true)
      await account.syncIfPending()
    }
  }

  // MARK: - Identity Section

  private var identitySection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "账号登录")
      DelayedSkeletonContainer(
        isLoading: initialLoadInFlight || (account.status == nil && account.busy),
        hasContent: account.status != nil,
        placeholderMinHeight: 150
      ) {
        SkeletonAccountCardView()
      } content: {
        FlatGroupContainer {
          HStack(spacing: 14) {
            GitHubAvatarView(
              status: account.status,
              size: 48,
              fallbackIconSize: 28
            )

            VStack(alignment: .leading, spacing: 3) {
              Text(loginName ?? "未登录")
                .font(.headline)
                .foregroundStyle(AppDesign.ink)
              Text(identitySubtitle)
                .font(.caption)
                .foregroundStyle(AppDesign.inkSecondary)
            }

            Spacer()
          }
          .padding(16)

          FlatRowDivider()

          if loginName == nil {
            WidthHoldingActionButton(
              title: "使用 GitHub 登录",
              isBusy: startingSignIn,
              isEnabled: account.flow == nil,
              style: .prominent(tint: AppDesign.accent),
              height: 46,
              font: .body.weight(.semibold),
              fullWidth: true
            ) {
              Task {
                startingSignIn = true
                defer { startingSignIn = false }
                do {
                  try await account.startDeviceSignIn()
                } catch {
                  dialogAPI.showToast(error.localizedDescription, tone: .error)
                }
              }
            }
            .padding(12)
          } else {
            WidthHoldingActionButton(
              title: "退出账户…",
              isBusy: signingOut,
              isEnabled: !account.busy,
              style: .glass(tint: AppDesign.danger),
              height: 46,
              font: .body.weight(.semibold),
              fullWidth: true
            ) {
              dialogAPI.confirm(
                title: "退出当前账户？",
                message: "退出只移除账户认证，不删除本地词典、历史、设置或提供商密钥。",
                confirmTitle: "退出账户，保留本地数据"
              ) {
                Task {
                  signingOut = true
                  defer { signingOut = false }
                  do {
                    try await account.signOut()
                    dialogAPI.showToast("已退出账户", tone: .info)
                  } catch {
                    dialogAPI.showToast(error.localizedDescription, tone: .error)
                  }
                }
              }
            }
            .padding(12)
          }
        }
      }
    }
  }

  private var identitySubtitle: String {
    if account.isOffline {
      return "离线缓存身份（连接恢复后自动核验）"
    }
    if loginName != nil {
      return "已验证账户"
    }
    return "登录后可开启端到端加密云同步"
  }

  // MARK: - Device Code Flow Card

  private func deviceFlowSection(_ flow: AccountSyncUseCase.DeviceFlow) -> some View {
    RigidCardContainer(shadowEnabled: true) {
      VStack(alignment: .leading, spacing: 12) {
        HStack(spacing: 8) {
          Text("登录验证码：")
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(AppDesign.ink)
            .lineLimit(1)
            .layoutPriority(1)
          Spacer(minLength: 4)
          if account.isPolling {
            HStack(spacing: 6) {
              CompactRingSpinner(color: AppDesign.accent, size: 12)
              Text(deviceFlowStatusText(flow))
                .font(.caption.monospacedDigit())
                .foregroundStyle(AppDesign.inkSecondary)
                .lineLimit(1)
                .minimumScaleFactor(0.85)
            }
          }
        }
        .frame(minHeight: 20)

        HStack {
          Text(flow.userCode)
            .font(.system(size: 24, weight: .bold, design: .monospaced))
            .foregroundStyle(AppDesign.accent)
            .textSelection(.enabled)
          Spacer()
          Button {
            AppHaptics.selection()
            UIPasteboard.general.string = flow.userCode
            dialogAPI.showToast("已复制", tone: .success)
          } label: {
            Text("复制登录代码")
              .font(.caption.weight(.semibold))
              .foregroundStyle(AppDesign.accent)
              .padding(.horizontal, 12)
              .padding(.vertical, 6)
              .contentShape(Capsule())
              .liquidGlassCapsule(interactive: true, tint: AppDesign.accent)
          }
          .buttonStyle(LiquidGlassPressButtonStyle())
        }

        LiquidGlassGroup(spacing: 10) {
          HStack(spacing: 10) {
            Button {
              AppHaptics.selection()
              UIApplication.shared.open(flow.verificationURL)
            } label: {
              Text("打开授权网页")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(.white)
                .frame(maxWidth: .infinity)
                .frame(height: 44)
                .contentShape(Capsule())
                .liquidGlassProminent(tint: AppDesign.accent)
            }
            .buttonStyle(LiquidGlassPressButtonStyle())

            Button {
              AppHaptics.selection()
              account.cancelDeviceSignIn()
            } label: {
              Text("取消")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(AppDesign.inkSecondary)
                .padding(.horizontal, 16)
                .frame(height: 44)
                .contentShape(Capsule())
                .liquidGlassCapsule(interactive: true)
            }
            .buttonStyle(LiquidGlassPressButtonStyle())
          }
        }
      }
      .padding(16)
    }
  }

  // MARK: - E2EE Sync Operations

  private var e2eeSyncSection: some View {
    let summary = syncInfo?.summaryState ?? .disabled
    return VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "端到端加密云同步")
      FlatGroupContainer {
        HStack {
          Text("状态")
            .font(.body)
            .foregroundStyle(AppDesign.ink)
          Spacer()
          HStack(spacing: 6) {
            if summary == .syncing {
              CompactRingSpinner(color: AppDesign.accent, size: 12)
            }
            Text(syncStateLabel(summary))
              .font(.subheadline.weight(.medium))
              .foregroundStyle(syncStateColor(summary))
          }
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 50)

        // Always reserve `"上次同步"` row when signed in so action rows below never jump 47pt on load.
        FlatRowDivider()
        HStack {
          Text("上次同步")
            .font(.body)
            .foregroundStyle(AppDesign.ink)
          Spacer()
          Text((syncInfo?.lastSyncedAt).flatMap { $0.isEmpty ? nil : $0 } ?? "—")
            .font(.caption.monospacedDigit())
            .foregroundStyle(AppDesign.inkSecondary)
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 46)

        FlatRowDivider()

        switch summary {
        case .disabled:
          actionRow(title: "开启端到端加密同步", tint: AppDesign.accent) {
            passwordSheetMode = .enable
          }
        case .locked:
          actionRow(title: "输入密码解锁云同步", tint: AppDesign.accent) {
            passwordSheetMode = .unlock
          }
        case .unlocked, .syncing:
          actionRow(title: "修改同步密码", tint: AppDesign.ink) {
            passwordSheetMode = .change
          }
          FlatRowDivider()
          actionRow(title: "锁定同步密钥", tint: AppDesign.inkSecondary) {
            Task {
              do {
                try await account.lockEncryptedSync()
                dialogAPI.showToast("已锁定", tone: .info)
              } catch {
                dialogAPI.showToast(error.localizedDescription, tone: .error)
              }
            }
          }
        case .conflict:
          actionRow(
            title: syncInfo?.isEnabled == true ? "审阅并解决同步冲突" : "审阅并恢复云端数据",
            tint: .orange
          ) {
            Task {
              await openRestorePreview()
            }
          }
        case .error:
          actionRow(title: "重试同步", tint: AppDesign.accent) {
            Task {
              await runSyncNow()
            }
          }
          FlatRowDivider()
          actionRow(title: "重置本机同步状态", tint: AppDesign.danger) {
            dialogAPI.confirm(
              title: "重置本机同步状态？",
              message: "仅重置同步索引，保留本机词典、风格与历史。",
              confirmTitle: "重置"
            ) {
              Task {
                do {
                  try await account.resetLocalSyncState()
                  dialogAPI.showToast("已重置同步状态", tone: .info)
                } catch {
                  dialogAPI.showToast(error.localizedDescription, tone: .error)
                }
              }
            }
          }
        }

        FlatRowDivider()

        actionRow(title: "同步服务器地址", tint: AppDesign.inkSecondary) {
          serverSheetPresented = true
        }
      }
      .animation(
        AppDesign.Motion.resolve(AppDesign.Motion.accordionOpen, reduceMotion: reduceMotion),
        value: summary
      )
    }
  }

  // MARK: - Sync Scope Disclosure

  private var whitelistScopeSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "同步范围")
      RigidCardContainer {
        Text("同步词典、风格、纠错、历史与服务商配置；外观、键盘与录音留在本机。")
          .font(.footnote)
          .foregroundStyle(AppDesign.inkSecondary)
          .fixedSize(horizontal: false, vertical: true)
          .padding(14)
          .frame(maxWidth: .infinity, alignment: .leading)
      }
    }
  }

  private func deviceFlowStatusText(_ flow: AccountSyncUseCase.DeviceFlow) -> String {
    let mins = max(1, Int(ceil(flow.expiresAt.timeIntervalSinceNow / 60.0)))
    return "等待网页授权（\(mins) 分钟内有效）"
  }

  private func actionRow(title: String, tint: Color, action: @escaping () -> Void) -> some View {
    Button {
      AppHaptics.selection()
      action()
    } label: {
      HStack {
        Text(title)
          .font(.body.weight(.medium))
          .foregroundStyle(tint)
        Spacer()
        KubaiLineIcon(.chevR, size: 13)
          .foregroundStyle(AppDesign.inkTertiary)
      }
      .padding(.horizontal, 16)
      .frame(minHeight: 50)
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .disabled(account.busy)
  }

  private var displayedSyncError: String? {
    if let err = account.error, !err.isEmpty {
      return err
    }
    if let code = syncInfo?.e2ee?.lastError?.code, !code.isEmpty {
      return AccountSyncErrorCatalog.message(for: code)
    }
    return nil
  }

  private func retryFromErrorBanner() async {
    if account.flow != nil && !account.isPolling {
      account.resumeDeviceSignInPolling()
      return
    }
    if loginName != nil,
       syncInfo?.summaryState == .error
         || (syncInfo?.isEnabled == true && syncInfo?.e2ee?.isUnlocked == true)
    {
      await runSyncNow()
      return
    }
    await account.load(forceRefreshSync: true, bypassCooldown: true)
    await account.syncIfPending()
  }

  private func runSyncNow() async {
    guard !syncingNow && !account.busy else { return }
    syncingNow = true
    defer { syncingNow = false }
    do {
      try await account.syncNow()
      dialogAPI.showToast("同步完成", tone: .success)
    } catch let coreError as CoreBridgeError
      where coreError.code == "conflict" || coreError.code == "restore_review_required"
    {
      await openRestorePreview()
    } catch let coreError as CoreBridgeError where coreError.code == "unlock_required" {
      passwordSheetMode = .unlock
    } catch ApplicationFailure.busy, is CancellationError {
      return
    } catch {
      dialogAPI.showToast(error.localizedDescription, tone: .error)
    }
  }

  private func openRestorePreview() async {
    do {
      _ = try await account.previewSyncConflicts()
      conflictSheetPresented = true
    } catch {
      dialogAPI.showToast(error.localizedDescription, tone: .error)
    }
  }

  private func syncStateLabel(_ state: EncryptedSyncStatus.SummaryState) -> String {
    switch state {
    case .disabled:
      return "同步未启用"
    case .locked:
      if syncInfo?.hasExistingCloudVault == true && syncInfo?.isEnabled != true {
        return "云端已开启 · 待解锁"
      }
      return "已锁定"
    case .unlocked:
      return syncInfo?.isEnabled == true ? "已启用 · 自动同步" : "已解锁"
    case .syncing:
      return "正在同步变更…"
    case .conflict:
      return syncInfo?.isEnabled == true ? "存在冲突" : "云端待恢复"
    case .error:
      return "需要处理"
    }
  }

  private func syncStateColor(_ state: EncryptedSyncStatus.SummaryState) -> Color {
    switch state {
    case .unlocked: AppDesign.success
    case .syncing: AppDesign.accent
    case .locked, .conflict: .orange
    case .error: AppDesign.danger
    case .disabled: AppDesign.inkSecondary
    }
  }
}

// MARK: - E2EE Password Sheet (Enable / Unlock / Change)

private struct SyncPasswordSheet: View {
  enum Mode {
    case enable, unlock, change
  }

  let mode: Mode
  @ObservedObject var account: AccountSyncUseCase
  let dialogAPI: DialogAPI
  let onUnlockedNeedsRestore: (() -> Void)?

  @State private var oldPassword = ""
  @State private var password = ""
  @State private var confirmPassword = ""
  @State private var showPassword = false
  @State private var working = false
  @State private var submitError: String?
  @Environment(\.dismiss) private var dismiss

  init(
    mode: AccountSettingsScreen.PasswordSheetMode,
    account: AccountSyncUseCase,
    dialogAPI: DialogAPI,
    onUnlockedNeedsRestore: (() -> Void)? = nil
  ) {
    switch mode {
    case .enable: self.mode = .enable
    case .unlock: self.mode = .unlock
    case .change: self.mode = .change
    }
    self.account = account
    self.dialogAPI = dialogAPI
    self.onUnlockedNeedsRestore = onUnlockedNeedsRestore
  }

  private var title: String {
    switch mode {
    case .enable: "开启加密同步"
    case .unlock: "解锁同步密钥"
    case .change: "修改同步密码"
    }
  }

  private var canSubmit: Bool {
    guard !working else { return false }
    switch mode {
    case .unlock:
      return !password.isEmpty
    case .enable:
      return SyncPasswordPolicy.meetsBasicRequirements(password) && password == confirmPassword
    case .change:
      return !oldPassword.isEmpty && SyncPasswordPolicy.meetsBasicRequirements(password) && password == confirmPassword
    }
  }

  var body: some View {
    NavigationStack {
      Form {
        if mode == .change {
          Section("当前密码") {
            SecureField("输入当前同步密码", text: $oldPassword)
              .textInputAutocapitalization(.never)
              .autocorrectionDisabled()
          }
          .listRowBackground(AppDesign.surface)
        }
        Section {
          HStack(spacing: 8) {
            Group {
              if showPassword {
                TextField("同步密码", text: $password)
              } else {
                SecureField("同步密码", text: $password)
              }
            }
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .privacySensitive()

            Button {
              AppHaptics.selection()
              showPassword.toggle()
            } label: {
              KubaiLineIcon(showPassword ? .eye : .eyeSlash, size: 17, strokeWidth: 1.85)
                .foregroundStyle(AppDesign.inkSecondary)
                .frame(minWidth: 32, minHeight: 36)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            Button {
              AppHaptics.selection()
              let pasted = (UIPasteboard.general.string ?? "")
                .trimmingCharacters(in: .whitespacesAndNewlines)
              if pasted.isEmpty {
                dialogAPI.showToast("剪贴板为空", tone: .info)
              } else {
                password = pasted
                dialogAPI.showToast("已粘贴", tone: .success)
              }
            } label: {
              Text("粘贴")
                .font(.caption.weight(.semibold))
                .foregroundStyle(AppDesign.accent)
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .liquidGlassCapsule(interactive: true, tint: AppDesign.accent)
                .frame(minWidth: 44, minHeight: 36)
                .contentShape(Rectangle())
            }
            .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
          }
          if mode != .unlock {
            Group {
              if showPassword {
                TextField("再次输入同步密码", text: $confirmPassword)
              } else {
                SecureField("再次输入同步密码", text: $confirmPassword)
              }
            }
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .privacySensitive()
          }
        } header: {
          Text(mode == .unlock ? "同步密码" : "新同步密码（12–128 位，含大小写字母和数字）")
        } footer: {
          FieldMessageSlot(
            error: submitError,
            hint: mode == .unlock ? "检测到云端已开启端到端加密同步，请输入原有同步密码解锁并同步数据。" : nil
          )
        }
        .listRowBackground(AppDesign.surface)
      }
      .opaqueRouteSurface()
      .navigationTitle(title)
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("完成") {
            Task { await submit() }
          }
          .disabled(!canSubmit)
        }
      }
    }
    .sheetContentEntrance()
    .presentationDetents([.medium, .large])
    .liquidGlassSheetPresentation()
  }

  private func submit() async {
    working = true
    submitError = nil
    defer { working = false }
    do {
      switch mode {
      case .enable:
        try await account.enableEncryptedSync(password: password)
      case .unlock:
        try await account.unlockEncryptedSync(password: password)
      case .change:
        try await account.changeSyncPassword(oldPassword: oldPassword, newPassword: password)
      }
      if (mode == .unlock || mode == .enable), account.status?.sync.summaryState == .conflict {
        onUnlockedNeedsRestore?()
        dismiss()
        return
      }
      dialogAPI.showToast("操作完成", tone: .success)
      dismiss()
    } catch {
      submitError = error.localizedDescription
      dialogAPI.showToast(error.localizedDescription, tone: .error)
    }
  }
}

private struct SyncServerOriginSheet: View {
  @State private var origin: String
  @ObservedObject var account: AccountSyncUseCase
  let dialogAPI: DialogAPI
  @State private var saving = false
  @Environment(\.dismiss) private var dismiss

  init(initialOrigin: String, account: AccountSyncUseCase, dialogAPI: DialogAPI) {
    _origin = State(initialValue: initialOrigin)
    self.account = account
    self.dialogAPI = dialogAPI
  }

  var body: some View {
    NavigationStack {
      Form {
        Section("同步服务器地址") {
          TextField("https://sync.openless.app", text: $origin)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .keyboardType(.URL)
        }
        .listRowBackground(AppDesign.surface)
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
            Task {
              saving = true
              defer { saving = false }
              do {
                try await account.setSyncServerOrigin(origin)
                dialogAPI.showToast("已保存", tone: .success)
                dismiss()
              } catch {
                dialogAPI.showToast(error.localizedDescription, tone: .error)
              }
            }
          }
          .disabled(saving)
        }
      }
    }
    .sheetContentEntrance()
    .presentationDetents([.medium])
    .liquidGlassSheetPresentation()
  }
}

private struct SyncConflictResolutionSheet: View {
  let preview: RestorePreview
  @ObservedObject var account: AccountSyncUseCase
  let dialogAPI: DialogAPI

  @State private var mode: RestoreApplyMode = .merge
  @State private var choices: [String: String]
  @State private var applying = false
  @Environment(\.dismiss) private var dismiss

  init(preview: RestorePreview, account: AccountSyncUseCase, dialogAPI: DialogAPI) {
    self.preview = preview
    self.account = account
    self.dialogAPI = dialogAPI
    _choices = State(initialValue: Dictionary(uniqueKeysWithValues: preview.conflicts.map { ($0.id, "local") }))
  }

  private var nonZeroCounts: [(key: String, value: Int)] {
    preview.counts
      .filter { $0.value > 0 }
      .sorted { $0.key < $1.key }
  }

  var body: some View {
    NavigationStack {
      List {
        Section("恢复方式") {
          Picker("恢复方式", selection: $mode) {
            Text("合并").tag(RestoreApplyMode.merge)
            Text("使用云端").tag(RestoreApplyMode.replaceLocal)
            Text("保留本机").tag(RestoreApplyMode.keepLocal)
          }
          .pickerStyle(.segmented)
        }
        .listRowBackground(AppDesign.surface)

        if !nonZeroCounts.isEmpty {
          Section("云端备份") {
            ForEach(nonZeroCounts, id: \.key) { item in
              HStack {
                Text(localizedConflictKind(item.key))
                  .foregroundStyle(AppDesign.ink)
                Spacer()
                Text("\(item.value) 项")
                  .font(.subheadline.monospacedDigit())
                  .foregroundStyle(AppDesign.inkSecondary)
              }
            }
          }
          .listRowBackground(AppDesign.surface)
        }

        if mode == .merge, !preview.conflicts.isEmpty {
          Section("冲突项") {
            ForEach(preview.conflicts) { item in
              VStack(alignment: .leading, spacing: 8) {
                Text("\(localizedConflictKind(item.kind)) · \(item.id)")
                  .font(.subheadline.weight(.semibold))
                Picker("选择版本", selection: Binding(
                  get: { choices[item.id] ?? "local" },
                  set: { choices[item.id] = $0 }
                )) {
                  Text("保留本机").tag("local")
                  Text("使用云端").tag("remote")
                }
                .pickerStyle(.segmented)
              }
              .padding(.vertical, 4)
            }
          }
          .listRowBackground(AppDesign.surface)
        }
      }
      .opaqueRouteSurface()
      .navigationTitle(preview.conflicts.isEmpty ? "恢复云端数据" : "解决同步冲突")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("完成") {
            Task {
              applying = true
              defer { applying = false }
              let list = mode == .merge
                ? choices.map { SyncConflictChoice(id: $0.key, side: $0.value) }
                : []
              do {
                try await account.resolveSyncConflicts(choices: list, mode: mode)
                dialogAPI.showToast(preview.conflicts.isEmpty ? "云端数据已同步" : "冲突已合并", tone: .success)
                dismiss()
              } catch {
                dialogAPI.showToast(error.localizedDescription, tone: .error)
              }
            }
          }
          .disabled(applying)
        }
      }
    }
    .sheetContentEntrance()
    .presentationDetents([.medium, .large])
    .liquidGlassSheetPresentation()
  }

  private func localizedConflictKind(_ kind: String) -> String {
    switch kind {
    case "StylePacks", "style_packs", "stylePacks": return "风格包"
    case "Dictionary", "dictionary": return "词典"
    case "VocabularyPresets", "vocabulary_presets", "vocabularyPresets": return "预设词库"
    case "Corrections", "corrections": return "自动纠错"
    case "Channels", "channels": return "服务商渠道"
    case "ProviderCredentials", "provider_credentials", "providerCredentials": return "密钥凭据"
    case "History", "history": return "历史记录"
    case "Activity", "activity": return "统计指标"
    default: return kind
    }
  }
}
