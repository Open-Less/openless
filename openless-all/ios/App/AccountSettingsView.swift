import OpenLessShared
import SwiftUI
import UIKit

/// Account & E2EE Cloud Sync subpage.
/// All confirmations and multi-field dialogs go through `DialogAPI.shared`.
struct AccountSettingsView: View {
  let core: CoreBridge?
  let isBusy: Bool
  var onResetLocalSyncState: (@MainActor () async -> Void)? = nil

  @Environment(\.scenePhase) private var scenePhase
  @Environment(\.openURL) private var openURL
  @EnvironmentObject private var interfacePreferences: InterfacePreferences
  @ObservedObject private var dialogAPI = DialogAPI.shared
  @StateObject private var account: AccountSettings
  @StateObject private var loadGate = DelayedLoadingGate()
  @StateObject private var operationGate = DelayedLoadingGate()
  @State private var connectedCoreID: ObjectIdentifier?
  @State private var visible = false
  @State private var optimisticAutoSync: Bool? = nil
  @State private var resettingLocalSync = false

  private var isInitialLoading: Bool {
    account.ready && account.status == nil && account.error == nil
  }

  private var nonRowFeedbackOperation: AccountSettings.Operation? {
    switch account.operation {
    case .cancelling, .signingOut, .updatingSync, .refreshingMetadata:
      return account.operation
    default:
      return nil
    }
  }

  init(
    core: CoreBridge?,
    isBusy: Bool,
    onResetLocalSyncState: (@MainActor () async -> Void)? = nil
  ) {
    self.core = core
    self.isBusy = isBusy
    self.onResetLocalSyncState = onResetLocalSyncState
    _account = StateObject(wrappedValue: AccountSettings(core: core))
    _connectedCoreID = State(initialValue: core.map(ObjectIdentifier.init))
  }

  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassSubpageNavBar(title: "账户与云同步") {
        Button {
          Task { await account.load() }
        } label: {
          TurningRefreshIcon(
            spinning: account.operation == .loading || account.operation == .syncing || account.operation == .refreshingMetadata,
            size: 18,
            strokeWidth: 2.0,
            color: .primary
          )
          .frame(width: 44, height: 44)
          .liquidGlass(in: Circle(), interactive: true)
          .contentShape(Circle())
        }
        .buttonStyle(PressFeedbackStyle(scale: 0.92))
        .disabled(account.blocked)
        .opacity(account.blocked ? 0.45 : 1)
        .accessibilityLabel("刷新账户状态")
        .accessibilityIdentifier("accountRefresh")
      }

      ScrollView {
        VStack(alignment: .leading, spacing: 20) {
          if isInitialLoading {
            if loadGate.visible {
              accountLoadingSkeleton
            }
          } else {
            AccountProfileHeader(status: account.status)

            if !account.ready || (account.status == nil && account.error != nil) {
              EmptyState(
                illustration: .alert,
                size: .card,
                title: "无法载入账户状态",
                actionTitle: "重试",
                retrying: account.operation != nil
              ) {
                Task { await account.load() }
              }
              .productCard(padding: 4)
              .accessibilityIdentifier("accountUnavailable")
            }

            githubCard

            if account.syncAvailable {
              cloudSyncCard
            }

            if shouldShowFeedbackCard {
              feedbackCard
            }

            if account.hasFlow || account.status?.authentication == .unverified || account.status?.profileLogin != nil {
              Button(role: .destructive) {
                confirmSignOut()
              } label: {
                HStack(spacing: 12) {
                  KubaiDuotoneIconView(.user, size: 26, color: AppDesign.danger)
                  Text("退出账户")
                    .font(.body)
                    .foregroundStyle(AppDesign.danger)
                  Spacer(minLength: 0)
                  if account.operation == .signingOut {
                    ProgressView()
                      .controlSize(.small)
                  }
                }
                .frame(maxWidth: .infinity, minHeight: 52, alignment: .leading)
                .padding(.horizontal, 16)
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
              .groupedInsetCard()
              .disabled(!account.ready || account.activityBusy || account.signOutRequested)
              .accessibilityIdentifier("accountSignOut")
            }
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 8)
        .padding(.bottom, 24)
      }
      .dockScrollClearance()
    }
    .background(AppDesign.canvas)
    .background(InteractivePopEnabler().frame(width: 0, height: 0))
    .navigationBarBackButtonHidden(true)
    .toolbar(.hidden, for: .navigationBar)
    .task(id: core.map(ObjectIdentifier.init)) {
      let nextID = core.map(ObjectIdentifier.init)
      if nextID != connectedCoreID {
        connectedCoreID = nextID
        account.connect(core)
      }
      account.setActivityBusy(isBusy)
      account.setLifecycle(visible: visible, foreground: scenePhase == .active)
      if shouldReconcileStatus {
        await account.load()
      }
    }
    .task(id: account.flow?.authorizationSessionID) {
      guard account.flow != nil else { return }
      while !Task.isCancelled && account.flow != nil {
        try? await Task.sleep(nanoseconds: 1_000_000_000)
        guard !Task.isCancelled else { break }
        if visible && scenePhase == .active {
          await account.tick()
        }
      }
    }
    .onAppear {
      visible = true
      account.setLifecycle(visible: true, foreground: scenePhase == .active)
      loadGate.update(loading: isInitialLoading)
      operationGate.update(loading: nonRowFeedbackOperation != nil)
      if account.ready, !account.blocked, shouldReconcileStatus {
        Task { await account.load() }
      }
    }
    .onDisappear {
      visible = false
      account.setLifecycle(visible: false, foreground: false)
    }
    .onChange(of: isInitialLoading) { loading in
      loadGate.update(loading: loading)
    }
    .onChange(of: nonRowFeedbackOperation != nil) { active in
      operationGate.update(loading: active)
    }
    .onChange(of: scenePhase) { phase in
      account.setLifecycle(visible: visible, foreground: phase == .active)
      if phase == .active, visible {
        if account.flow != nil {
          Task { await account.tick() }
        } else if account.ready, !account.blocked, shouldReconcileStatus {
          Task { await account.load() }
        }
      }
    }
    .onChange(of: isBusy) { busy in account.setActivityBusy(busy) }
  }

  private var shouldReconcileStatus: Bool {
    account.status == nil
      || account.needsStatusReconcile
      || account.status?.isOfflineCached == true
      || account.status?.authentication == .unverified
  }

  private var accountLoadingSkeleton: some View {
    VStack(alignment: .leading, spacing: 20) {
      VStack(spacing: 12) {
        SkeletonBar(width: 84, height: 84)
          .clipShape(Circle())
        SkeletonBar(width: 132, height: 18)
        SkeletonBar(width: 196, height: 13)
      }
      .frame(maxWidth: .infinity)
      .padding(.vertical, 24)
      .padding(.horizontal, 16)
      .productCard(padding: 0)
      .modifier(ShimmerModifier())

      GroupedRowSkeletonList(count: 3)
    }
    .accessibilityHidden(true)
    .accessibilityIdentifier("accountLoadingSkeleton")
  }

  // MARK: - GitHub Account Section

  private var githubCard: some View {
    SettingsCard(title: "GitHub") {
      authenticationRow

      if let code = account.userCode {
        Divider().padding(.leading, 16)
        VStack(alignment: .leading, spacing: 10) {
          HStack {
            Text(verbatim: code)
              .font(.title3.monospaced().weight(.bold))
              .textSelection(.enabled)
              .accessibilityLabel("GitHub 登录代码：" + code)
              .accessibilityIdentifier("accountUserCode")
            Spacer()
            Button {
              UIPasteboard.general.string = code
              dialogAPI.showTransientNotice("已复制登录代码")
            } label: {
              KubaiIconView(.copy, size: 17, strokeWidth: 1.9, color: AppDesign.accent)
                .frame(width: 34, height: 34)
            }
            .buttonStyle(PressFeedbackStyle())
            .accessibilityLabel("复制登录代码")
            .accessibilityIdentifier("accountCopyCode")
          }
          Text(interfacePreferences.localizer.deviceLoginTiming(remaining: account.secondsRemaining, interval: account.pollingInterval))
            .font(.caption)
            .monospacedDigit()
            .foregroundStyle(AppDesign.ink2)
          HStack {
            Button("打开 GitHub 授权网页") {
              if let url = URL(string: AccountAuthorization.trustedVerificationURL) { openURL(url) }
            }
            .font(.subheadline.weight(.medium))
            .foregroundStyle(AppDesign.accent)
            .accessibilityIdentifier("accountOpenGitHub")
            Spacer()
            if account.hasFlow {
              Button("取消登录") { Task { await account.cancelSignIn() } }
                .font(.subheadline)
                .foregroundStyle(AppDesign.ink2)
                .disabled(!account.canCancel)
                .accessibilityIdentifier("accountCancelSignIn")
            }
          }
        }
        .padding(16)
        .background(AppDesign.surface2.opacity(0.6))
      }

      if account.hasFlow {
        if account.pollingPaused {
          Divider().padding(.leading, 16)
          Text("登录检查已暂停。")
            .font(.footnote)
            .foregroundStyle(AppDesign.ink2)
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
            .accessibilityIdentifier("accountPollingPaused")
        }
        if account.needsPollRetry {
          Divider().padding(.leading, 16)
          Button("重试登录检查") { account.retryPolling() }
            .foregroundStyle(AppDesign.accent)
            .frame(maxWidth: .infinity, minHeight: 46, alignment: .leading)
            .padding(.horizontal, 16)
            .disabled(account.blocked)
            .accessibilityIdentifier("accountRetryPoll")
        }
        if account.userCode == nil {
          Divider().padding(.leading, 16)
          Button("取消登录") { Task { await account.cancelSignIn() } }
            .foregroundStyle(AppDesign.ink2)
            .frame(maxWidth: .infinity, minHeight: 46, alignment: .leading)
            .padding(.horizontal, 16)
            .disabled(!account.canCancel)
            .accessibilityIdentifier("accountCancelSignIn")
        }
      } else if account.status?.authentication == .unverified {
        Divider().padding(.leading, 16)
        Button {
          Task { await account.load() }
        } label: {
          HStack(spacing: 12) {
            KubaiDuotoneIconView(.refresh, size: 26, color: AppDesign.accent)
            Text("重新验证账户")
              .foregroundStyle(AppDesign.accent)
              .font(.body.weight(.medium))
            Spacer(minLength: 0)
            if account.operation == .loading {
              ProgressView().controlSize(.small)
            } else {
              KubaiIconView(.chevR, size: 14, strokeWidth: 2, color: AppDesign.ink3)
            }
          }
          .frame(maxWidth: .infinity, minHeight: 52, alignment: .leading)
          .padding(.horizontal, 16)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(account.blocked)
        .accessibilityIdentifier("accountReverify")

        Divider().padding(.leading, 16)
        Button {
          Task { await account.beginSignIn() }
        } label: {
          HStack(spacing: 12) {
            KubaiDuotoneIconView(.userCheck, size: 26, color: AppDesign.ink2)
            Text("重新登录 GitHub")
              .foregroundStyle(.primary)
              .font(.body)
            Spacer(minLength: 0)
            if account.operation == .starting {
              ProgressView().controlSize(.small)
            } else {
              KubaiIconView(.chevR, size: 14, strokeWidth: 2, color: AppDesign.ink3)
            }
          }
          .frame(maxWidth: .infinity, minHeight: 52, alignment: .leading)
          .padding(.horizontal, 16)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(account.blocked)
        .accessibilityIdentifier("accountBeginSignIn")
      } else if account.status?.isOfflineCached == true {
        Divider().padding(.leading, 16)
        Button {
          Task { await account.load() }
        } label: {
          HStack(spacing: 12) {
            KubaiDuotoneIconView(.refresh, size: 26, color: AppDesign.accent)
            Text("刷新账户验证")
              .foregroundStyle(AppDesign.accent)
              .font(.body.weight(.medium))
            Spacer(minLength: 0)
            if account.operation == .loading {
              ProgressView().controlSize(.small)
            } else {
              KubaiIconView(.chevR, size: 14, strokeWidth: 2, color: AppDesign.ink3)
            }
          }
          .frame(maxWidth: .infinity, minHeight: 52, alignment: .leading)
          .padding(.horizontal, 16)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(account.blocked)
        .accessibilityIdentifier("accountReverify")
      } else if account.status?.profileLogin == nil {
        Divider().padding(.leading, 16)
        Button {
          Task { await account.beginSignIn() }
        } label: {
          HStack(spacing: 12) {
            KubaiDuotoneIconView(.userCheck, size: 26, color: AppDesign.accent)
            Text("登录 GitHub")
              .foregroundStyle(AppDesign.accent)
              .font(.body.weight(.medium))
            Spacer(minLength: 0)
            if account.operation == .starting {
              ProgressView().controlSize(.small)
            } else {
              KubaiIconView(.chevR, size: 14, strokeWidth: 2, color: AppDesign.ink3)
            }
          }
          .frame(maxWidth: .infinity, minHeight: 52, alignment: .leading)
          .padding(.horizontal, 16)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(account.blocked)
        .accessibilityIdentifier("accountBeginSignIn")
      }
    }
  }

  private var authenticationRow: some View {
    HStack(spacing: 12) {
      if let status = account.status {
        switch status.authentication {
        case .signedOut:
          KubaiDuotoneIconView(.user, size: 26, color: AppDesign.ink2)
          Text("未登录").accessibilityIdentifier("accountSignedOut")
        case .unverified:
          KubaiDuotoneIconView(.user, size: 26, color: AppDesign.teal)
          Text("已保存登录凭据 · 待联网验证")
            .lineLimit(2)
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityIdentifier("accountUnverified")
        case .verifiedLogin(let login):
          KubaiDuotoneIconView(.userCheck, size: 26, color: AppDesign.success)
          Text(String(format: interfacePreferences.localizer.text("已登录 · %@"), login))
            .lineLimit(1)
            .minimumScaleFactor(0.8)
            .accessibilityIdentifier("accountVerifiedLogin")
        case .cachedOfflineLogin(let login):
          KubaiDuotoneIconView(.userCheck, size: 26, color: AppDesign.teal)
          Text(String(format: interfacePreferences.localizer.text("已登录 · %@（离线）"), login))
            .lineLimit(1)
            .minimumScaleFactor(0.8)
            .accessibilityIdentifier("accountCachedOfflineLogin")
        case .unsupported:
          KubaiDuotoneIconView(.user, size: 26, color: AppDesign.ink2)
          Text("账户暂时不可用").accessibilityIdentifier("accountUnsupported")
        }
      } else {
        KubaiDuotoneIconView(.user, size: 26, color: AppDesign.ink2)
        Text("正在载入…").foregroundStyle(AppDesign.ink2).accessibilityIdentifier("accountNotLoaded")
      }
      Spacer(minLength: 0)
    }
    .padding(.horizontal, 16)
    .frame(minHeight: 52)
  }

  // MARK: - E2EE Cloud Sync Section

  private var cloudSyncCard: some View {
    let e2ee = account.e2ee
    let sync = account.status?.sync
    let isUnlocked = e2ee?.isUnlocked ?? false
    let hasSnapshot = e2ee?.hasCloudSnapshot == true
    let hasVault = (e2ee?.vaultId != nil && e2ee?.remoteRevision != nil)

    return SettingsCard(title: "加密云同步") {
      syncStatusHeaderRow(e2ee: e2ee, sync: sync)

      if account.isSignedInForSync {
        if isUnlocked && hasSnapshot {
          Divider().padding(.leading, 54)
          Toggle(
            isOn: Binding(
              get: { optimisticAutoSync ?? e2ee?.enabled ?? false },
              set: { next in handleAutoSyncToggle(next) }
            )
          ) {
            HStack(spacing: 12) {
              KubaiDuotoneIconView(.shield, size: 26, color: AppDesign.accent)
              Text("自动加密同步")
                .font(.body)
                .foregroundStyle(.primary)
            }
          }
          .tint(AppDesign.accent)
          .disabled(account.blocked)
          .padding(.horizontal, 16)
          .frame(minHeight: 52)
          .accessibilityIdentifier("syncAutoToggle")
          .onChange(of: e2ee?.enabled) { _ in
            optimisticAutoSync = nil
          }
        } else if !isUnlocked && (hasSnapshot || e2ee?.syncState == "unlock_required") {
          Divider().padding(.leading, 54)
          syncActionRow(
            icon: .key,
            color: AppDesign.accent,
            title: "解锁云同步",
            loading: account.operation == .unlocking || account.operation == .preparingEnable,
            cancellable: account.operation == .preparingEnable,
            identifier: "syncUnlock"
          ) {
            let consentVersion = account.status?.sync.consentVersion ?? "encrypted-full-snapshot-v2"
            if account.e2ee?.consentVersion != consentVersion {
              Task { await runPrepareEnableFlow() }
            } else {
              presentUnlockSheet()
            }
          }
        } else {
          Divider().padding(.leading, 54)
          syncActionRow(
            icon: .shield,
            color: AppDesign.accent,
            title: "开启加密云同步",
            loading: account.operation == .preparingEnable,
            cancellable: true,
            identifier: "syncPrepareEnable"
          ) {
            Task { await runPrepareEnableFlow() }
          }
        }

        if isUnlocked {
          let autoSyncEnabled = e2ee?.enabled ?? false
          Divider().padding(.leading, 54)
          syncActionRow(
            icon: .refresh,
            color: autoSyncEnabled ? AppDesign.accent : AppDesign.ink2,
            title: "立即同步",
            detail: autoSyncEnabled ? nil : "需先开启自动同步",
            loading: account.operation == .syncing,
            cancellable: true,
            disabled: !autoSyncEnabled,
            identifier: "syncNow"
          ) {
            Task { await runSyncNow() }
          }

          if e2ee?.remoteRevision != nil {
            Divider().padding(.leading, 54)
            syncActionRow(
              icon: .cloud,
              color: e2ee?.needsConflictReview == true ? AppDesign.danger : AppDesign.teal,
              title: "恢复与冲突合并",
              detail: e2ee?.needsConflictReview == true ? "待处理" : nil,
              loading: account.operation == .previewingRestore || account.operation == .applyingRestore,
              cancellable: account.operation == .previewingRestore,
              identifier: "syncRestoreReview"
            ) {
              Task { await openRestoreReview() }
            }
          }

          Divider().padding(.leading, 54)
          syncActionRow(
            icon: .lock,
            color: AppDesign.ink2,
            title: "锁定同步密钥",
            loading: account.operation == .locking,
            identifier: "syncLock"
          ) {
            Task { _ = await account.lock() }
          }

          if hasSnapshot {
            Divider().padding(.leading, 54)
            syncActionRow(
              icon: .key,
              color: AppDesign.accent,
              title: "修改同步密码",
              loading: account.operation == .changingPassword,
              identifier: "syncChangePassword"
            ) {
              presentChangePasswordSheet()
            }
          }
        }
      } else if sync?.isCustomServerConfigured == true {
        Divider().padding(.leading, 54)
        syncActionRow(
          icon: .key,
          color: AppDesign.accent,
          title: "使用 Token 连接同步服务",
          loading: account.operation == .signingInWithToken,
          identifier: "syncSignInWithToken"
        ) {
          Task { _ = await account.signInWithToken() }
        }
      }

      if (e2ee?.recoveryRequired == true || e2ee?.syncState == "recovery_required"),
         let onResetLocalSyncState {
        Divider().padding(.leading, 54)
        syncActionRow(
          icon: .refresh,
          color: AppDesign.danger,
          title: "重置本机同步状态",
          titleColor: AppDesign.danger,
          detail: "保留本机数据",
          loading: resettingLocalSync,
          identifier: "syncResetLocalState"
        ) {
          confirmResetLocalSyncState(action: onResetLocalSyncState)
        }
      }

      Divider().padding(.leading, 54)
      syncActionRow(
        icon: .server,
        color: AppDesign.ink2,
        title: "同步服务器",
        detail: serverSummaryLabel(sync: sync),
        loading: account.operation == .configuringServer,
        identifier: "syncServer"
      ) {
        presentServerSheet()
      }

      if account.isCustomSyncSignedIn {
        Divider().padding(.leading, 54)
        syncActionRow(
          icon: .server,
          color: AppDesign.danger,
          title: "断开自建同步连接",
          titleColor: AppDesign.danger,
          loading: account.operation == .signingOutSync,
          identifier: "syncDisconnectCustom"
        ) {
          confirmDisconnectCustomSync()
        }
      }

      if account.isSignedInForSync && hasVault {
        Divider().padding(.leading, 54)
        syncActionRow(
          icon: .shield,
          color: AppDesign.danger,
          title: "删除云端加密备份",
          titleColor: AppDesign.danger,
          loading: account.operation == .deletingRemote,
          identifier: "syncDeleteRemote"
        ) {
          confirmDeleteRemote()
        }
      }
    }
  }

  private func syncStatusHeaderRow(e2ee: EncryptedSyncStatus?, sync: AccountStatus.Sync?) -> some View {
    let state = e2ee?.summaryState ?? .disabled
    let tint = syncStateColor(state)
    return HStack(spacing: 12) {
      KubaiDuotoneIconView(.cloud, size: 26, color: tint)
      VStack(alignment: .leading, spacing: 3) {
        HStack(spacing: 8) {
          Text(LocalizedStringKey(syncStateTitle(e2ee: e2ee)))
            .font(.body.weight(.semibold))
            .foregroundStyle(.primary)
            .lineLimit(1)
            .minimumScaleFactor(0.85)
          if let e2ee, e2ee.isUnlocked {
            KubaiIconView(.unlock, size: 13, strokeWidth: 2, color: AppDesign.success)
          } else if e2ee?.hasCloudSnapshot == true {
            KubaiIconView(.lock, size: 13, strokeWidth: 2, color: AppDesign.ink2)
          }
        }
        Text(syncMetadataSubtitle(e2ee: e2ee, sync: sync))
          .font(.caption)
          .foregroundStyle(AppDesign.ink2)
          .lineLimit(2)
          .fixedSize(horizontal: false, vertical: true)
      }
      Spacer(minLength: 4)
    }
    .padding(.horizontal, 16)
    .padding(.vertical, 12)
    .accessibilityIdentifier("syncStatusRow")
  }

  @ViewBuilder
  private func syncActionRow(
    icon: KubaiDuotoneIconName,
    color: Color,
    title: String,
    titleColor: Color = .primary,
    detail: String? = nil,
    loading: Bool = false,
    cancellable: Bool = false,
    disabled: Bool = false,
    identifier: String,
    action: @escaping () -> Void
  ) -> some View {
    let isDisabled = account.blocked || disabled
    if loading && cancellable && account.isCurrentOperationCancellable {
      HStack(spacing: 12) {
        KubaiDuotoneIconView(icon, size: 26, color: color)
        Text(LocalizedStringKey(title))
          .font(.body)
          .foregroundStyle(titleColor)
          .lineLimit(1)
          .minimumScaleFactor(0.85)
        Spacer(minLength: 8)
        ProgressView()
          .controlSize(.small)
        Button("取消") {
          account.cancelCurrentOperation()
        }
        .font(.footnote.weight(.medium))
        .foregroundStyle(AppDesign.accent)
        .lineLimit(1)
        .fixedSize(horizontal: true, vertical: false)
        .buttonStyle(.plain)
        .accessibilityIdentifier("\(identifier)Cancel")
      }
      .frame(maxWidth: .infinity, minHeight: 52, alignment: .leading)
      .padding(.horizontal, 16)
      .accessibilityIdentifier(identifier)
    } else {
      Button(action: action) {
        HStack(spacing: 12) {
          KubaiDuotoneIconView(icon, size: 26, color: color)
          Text(LocalizedStringKey(title))
            .font(.body)
            .foregroundStyle(titleColor)
            .lineLimit(1)
            .minimumScaleFactor(0.85)
          Spacer(minLength: 8)
          if let detail, !detail.isEmpty, !loading {
            Text(LocalizedStringKey(detail))
              .font(.footnote)
              .foregroundStyle(AppDesign.ink2)
              .lineLimit(1)
              .truncationMode(.middle)
          }
          if loading {
            ProgressView()
              .controlSize(.small)
          } else {
            KubaiIconView(.chevR, size: 14, strokeWidth: 2, color: AppDesign.ink3)
          }
        }
        .frame(maxWidth: .infinity, minHeight: 52, alignment: .leading)
        .padding(.horizontal, 16)
        .contentShape(Rectangle())
      }
      .buttonStyle(.plain)
      .disabled(isDisabled)
      .opacity(isDisabled && !loading ? 0.5 : 1)
      .accessibilityIdentifier(identifier)
    }
  }

  // MARK: - Feedback Card

  private var shouldShowFeedbackCard: Bool {
    (nonRowFeedbackOperation != nil && operationGate.visible)
      || account.cancelRequested
      || account.signOutRequested
      || isBusy
      || account.error != nil
      || account.notice != nil
  }

  private var feedbackCard: some View {
    VStack(alignment: .leading, spacing: 8) {
      if let operation = nonRowFeedbackOperation, operationGate.visible {
        HStack(spacing: 10) {
          ProgressView()
            .controlSize(.small)
          Text(LocalizedStringKey(operationTitle(operation)))
            .font(.footnote)
            .foregroundStyle(AppDesign.ink2)
            .lineLimit(2)
          Spacer(minLength: 4)
          if account.isCurrentOperationCancellable {
            Button("取消") {
              account.cancelCurrentOperation()
            }
            .font(.footnote.weight(.medium))
            .foregroundStyle(AppDesign.accent)
            .lineLimit(1)
            .fixedSize(horizontal: true, vertical: false)
            .buttonStyle(.plain)
          }
        }
        .accessibilityIdentifier("accountWorking")
      }
      if isBusy {
        Text("当前任务完成后即可继续。")
          .font(.footnote)
          .foregroundStyle(AppDesign.ink2)
      }
      if account.cancelRequested || account.signOutRequested {
        Text("正在等待当前操作结束…")
          .font(.footnote)
          .foregroundStyle(AppDesign.ink2)
      }
      if let errorText = account.error {
        Text(LocalizedStringKey(errorText))
          .font(.footnote)
          .foregroundStyle(AppDesign.danger)
          .fixedSize(horizontal: false, vertical: true)
          .accessibilityIdentifier("accountError")
      }
      if let notice = account.notice {
        Text(LocalizedStringKey(notice))
          .font(.footnote)
          .foregroundStyle(AppDesign.ink2)
          .fixedSize(horizontal: false, vertical: true)
          .accessibilityIdentifier("accountNotice")
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .productCard(padding: 14)
  }

  // MARK: - E2EE Interactive Flows via DialogAPI

  private func runPrepareEnableFlow() async {
    let consentVersion = account.status?.sync.consentVersion ?? "encrypted-full-snapshot-v2"
    if account.e2ee?.consentVersion != consentVersion {
      let accepted = await dialogAPI.confirm(
        "account.e2eeConsent",
        title: "开启端到端加密云同步？",
        message: "词典、风格包、历史与配置会在本机加密后上传，同步密码不会上传且无法找回。",
        confirmTitle: "确认并继续"
      )
      guard accepted else { return }
    }
    guard let prepared = await account.prepareEnable(consentVersion: consentVersion) else { return }
    await routePreparation(prepared)
  }

  private func routePreparation(_ prepared: EnablePreparationResponse) async {
    switch prepared.nextStep {
    case "create":
      guard let revision = prepared.sync.remoteRevision else { return }
      presentCreateVaultSheet(observedRevision: revision)
    case "unlock":
      presentUnlockSheet()
    case "restore_review":
      await openRestoreReview(observedRevision: prepared.sync.remoteRevision)
    case "ready":
      if !prepared.sync.enabled {
        _ = await account.setEnabled(true)
      }
    default:
      break
    }
  }

  private func handleAutoSyncToggle(_ enabled: Bool) {
    if enabled {
      optimisticAutoSync = true
      Task { @MainActor in
        let ok = await account.setEnabled(true)
        if !ok { optimisticAutoSync = nil }
      }
    } else {
      optimisticAutoSync = false
      Task { @MainActor in
        let accepted = await dialogAPI.confirm(
          "account.disableSync",
          title: "关闭加密云同步？",
          message: "关闭后将停止自动同步，云端加密备份和本机数据都会保留。",
          confirmTitle: "关闭同步"
        )
        if accepted {
          let ok = await account.setEnabled(false)
          if !ok { optimisticAutoSync = nil }
        } else {
          optimisticAutoSync = nil
        }
      }
    }
  }

  private func confirmResetLocalSyncState(action: @escaping @MainActor () async -> Void) {
    Task { @MainActor in
      let accepted = await dialogAPI.confirm(
        "account.resetLocalSyncState",
        title: "重置本机同步状态？",
        message: "仅清除损坏的本机同步缓存与日志，本机词典、历史、风格与 GitHub 登录会完整保留。",
        confirmTitle: "重置并重载",
        destructive: true
      )
      guard accepted else { return }
      resettingLocalSync = true
      await action()
      resettingLocalSync = false
    }
  }

  private func runSyncNow() async {
    let ok = await account.syncNow()
    if !ok, account.e2ee?.needsConflictReview == true {
      await openRestoreReview()
    }
  }

  private func openRestoreReview(observedRevision: String? = nil) async {
    guard let preview = await account.previewRestore(observedRevision: observedRevision) else { return }
    presentRestoreReviewSheet(preview: preview)
  }

  private func presentCreateVaultSheet(observedRevision: String) {
    let sheetID = UUID()
    dialogAPI.sheet("account.createVault", id: sheetID) {
      SyncPasswordFormSheet(
        sheetID: sheetID,
        title: "设置同步密码",
        confirmTitle: "创建加密备份",
        mode: .create,
        initialRememberKey: true
      ) { _, password, confirmation, rememberKey in
        let ok = await account.createVault(
          password: password,
          passwordConfirmation: confirmation,
          rememberKey: rememberKey,
          observedRevision: observedRevision
        )
        if ok { dialogAPI.dismissSheet(expectedID: sheetID) }
        return ok ? nil : (account.error ?? "操作未能完成，请刷新状态后重试。")
      }
    }
  }

  private func presentUnlockSheet() {
    let sheetID = UUID()
    dialogAPI.sheet("account.unlockVault", id: sheetID) {
      SyncPasswordFormSheet(
        sheetID: sheetID,
        title: "解锁云同步",
        confirmTitle: "解锁",
        mode: .unlock,
        initialRememberKey: true
      ) { _, password, _, rememberKey in
        let ok = await account.unlock(password: password, rememberKey: rememberKey)
        if ok {
          let needsReview = account.e2ee?.needsConflictReview == true
          let revision = account.e2ee?.remoteRevision
          guard dialogAPI.activeSheet?.id == sheetID else { return nil }
          dialogAPI.dismissSheetAndThen(expectedID: sheetID) {
            if needsReview {
              Task { await openRestoreReview(observedRevision: revision) }
            }
          }
          return nil
        }
        return account.error ?? "操作未能完成，请刷新状态后重试。"
      }
    }
  }

  private func presentChangePasswordSheet() {
    let sheetID = UUID()
    dialogAPI.sheet("account.changePassword", id: sheetID) {
      SyncPasswordFormSheet(
        sheetID: sheetID,
        title: "修改同步密码",
        confirmTitle: "更新密码",
        mode: .change,
        initialRememberKey: account.status?.sync.isKeyRemembered ?? true
      ) { currentPassword, newPassword, confirmation, rememberKey in
        let ok = await account.changePassword(
          currentPassword: currentPassword,
          newPassword: newPassword,
          confirmation: confirmation,
          rememberKey: rememberKey
        )
        if ok { dialogAPI.dismissSheet(expectedID: sheetID) }
        return ok ? nil : (account.error ?? "操作未能完成，请刷新状态后重试。")
      }
    }
  }

  private func presentRestoreReviewSheet(preview: RestorePreview) {
    let sheetID = UUID()
    dialogAPI.sheet("account.restoreReview", id: sheetID) {
      SyncRestoreReviewSheet(sheetID: sheetID, preview: preview) { mode, choices in
        let ok = await account.applyRestore(
          previewId: preview.previewId,
          mode: mode,
          conflictChoices: choices
        )
        if ok { dialogAPI.dismissSheet(expectedID: sheetID) }
        return ok ? nil : (account.error ?? "操作未能完成，请刷新状态后重试。")
      }
    }
  }

  private func presentServerSheet() {
    let initialOrigin = account.status?.sync.customServerOrigin ?? ""
    let isCustom = account.status?.sync.isCustomServerConfigured ?? false
    let sheetID = UUID()
    dialogAPI.sheet("account.syncServer", id: sheetID) {
      SyncServerConfigSheet(
        sheetID: sheetID,
        initialOrigin: initialOrigin,
        isCustomConfigured: isCustom,
        onSave: { origin, token in
          let saved = await account.configureServer(origin: origin, token: token)
          guard saved else { return account.error ?? "操作未能完成，请刷新状态后重试。" }
          if let origin, !origin.isEmpty, !token.isEmpty {
            let signedIn = await account.signInWithToken()
            if !signedIn { return account.error ?? "操作未能完成，请刷新状态后重试。" }
          }
          dialogAPI.dismissSheet(expectedID: sheetID)
          return nil
        },
        onResetOfficial: {
          let reset = await account.configureServer(origin: nil, token: "")
          if reset { dialogAPI.dismissSheet(expectedID: sheetID) }
          return reset ? nil : (account.error ?? "操作未能完成，请刷新状态后重试。")
        }
      )
    }
  }

  private func confirmDisconnectCustomSync() {
    Task { @MainActor in
      let accepted = await dialogAPI.confirm(
        "account.disconnectCustomSync",
        title: "断开自建同步连接？",
        message: "仅清除自建同步 Token 并关闭云同步，GitHub 账户和本地数据会保留。",
        confirmTitle: "断开连接",
        destructive: true
      )
      if accepted {
        _ = await account.signOutCustomSync()
      }
    }
  }

  private func confirmDeleteRemote() {
    Task { @MainActor in
      let accepted = await dialogAPI.confirm(
        "account.deleteRemote",
        title: "删除云端加密备份？",
        message: "仅删除云端加密备份，本机词典、历史与设置会保留。",
        confirmTitle: "删除云端加密备份",
        destructive: true
      )
      if accepted {
        _ = await account.deleteRemote(confirmed: true)
      }
    }
  }

  private func confirmSignOut() {
    Task { @MainActor in
      let accepted = await dialogAPI.confirm(
        "account.signOut",
        title: "退出 GitHub 账户？",
        message: "本地词典、历史和设置会保留。",
        confirmTitle: "退出账户",
        destructive: true
      )
      if accepted {
        await account.confirmSignOut()
      }
    }
  }

  // MARK: - Presentation Helpers

  private func syncStateColor(_ state: EncryptedSyncStatus.SummaryState) -> Color {
    switch state {
    case .unlocked: AppDesign.success
    case .syncing: AppDesign.accent
    case .conflict, .error: AppDesign.danger
    case .locked: AppDesign.teal
    case .disabled: AppDesign.ink2
    }
  }

  private func syncStateTitle(e2ee: EncryptedSyncStatus?) -> String {
    guard let e2ee else { return "同步已关闭" }
    switch e2ee.syncState {
    case "ready": return "已同步"
    case "pending": return "本机更改待同步"
    case "syncing": return "正在同步"
    case "conflict": return "存在冲突待处理"
    case "unlock_required": return "待输入密码解锁"
    case "sign_in_required": return "需要登录同步账户"
    case "outcome_unknown": return "云端结果待确认"
    case "recovery_required": return "需要恢复同步状态"
    case "failed": return "同步未完成"
    default:
      if e2ee.hasCloudSnapshot == true && !e2ee.isUnlocked { return "云端备份待解锁" }
      return e2ee.enabled ? "已开启" : "同步已关闭"
    }
  }

  private func syncMetadataSubtitle(e2ee: EncryptedSyncStatus?, sync: AccountStatus.Sync?) -> String {
    var parts: [String] = []
    if let syncedAt = e2ee?.lastSuccessfulSyncAt, let formatted = Self.formatTimestamp(syncedAt) {
      parts.append("\(interfacePreferences.localizer.text("上次同步")) \(formatted)")
    } else if e2ee?.hasCloudSnapshot == true {
      parts.append(interfacePreferences.localizer.text("云端已有加密备份"))
    } else {
      parts.append(interfacePreferences.localizer.text("本机加密，端到端同步"))
    }
    if let rev = e2ee?.remoteRevision, !rev.isEmpty, e2ee?.hasCloudSnapshot == true {
      parts.append("v\(rev)")
    }
    if sync?.isCustomServerConfigured == true, let origin = sync?.customServerOrigin {
      parts.append(origin)
    }
    return parts.joined(separator: " · ")
  }

  private func serverSummaryLabel(sync: AccountStatus.Sync?) -> String {
    guard let sync, sync.isCustomServerConfigured, let origin = sync.customServerOrigin else {
      return "官方服务器"
    }
    if let host = URL(string: origin)?.host, !host.isEmpty {
      return host
    }
    return origin
  }

  private static func formatTimestamp(_ iso: String) -> String? {
    let parser = ISO8601DateFormatter()
    parser.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
    let date = parser.date(from: iso) ?? ISO8601DateFormatter().date(from: iso)
    guard let date else { return nil }
    let formatter = DateFormatter()
    formatter.dateStyle = .short
    formatter.timeStyle = .short
    return formatter.string(from: date)
  }

  private func operationTitle(_ operation: AccountSettings.Operation) -> String {
    switch operation {
    case .loading: "正在读取账户状态…"
    case .starting: "正在准备 GitHub 登录…"
    case .polling: "正在检查 GitHub 授权…"
    case .cancelling: "正在取消登录…"
    case .signingOut: "正在退出账户…"
    case .signingOutSync: "正在断开自建同步…"
    case .preparingEnable: "正在检查云端备份…"
    case .creatingVault: "正在创建加密备份…"
    case .unlocking: "正在解锁云同步…"
    case .locking: "正在锁定同步密钥…"
    case .updatingSync: "正在更新同步设置…"
    case .syncing: "正在同步云端数据…"
    case .refreshingMetadata: "正在刷新云端备份状态…"
    case .previewingRestore: "正在获取恢复预览…"
    case .applyingRestore: "正在应用恢复与合并…"
    case .changingPassword: "正在更新同步密码…"
    case .deletingRemote: "正在删除云端备份…"
    case .configuringServer: "正在保存同步服务器…"
    case .signingInWithToken: "正在验证同步 Token…"
    }
  }
}

// MARK: - DialogAPI Sheets

private struct SyncPasswordFormSheet: View {
  enum Mode { case create, unlock, change }

  let sheetID: UUID
  let title: String
  let confirmTitle: String
  let mode: Mode
  let initialRememberKey: Bool
  let onSubmit: @MainActor (_ current: String, _ password: String, _ confirmation: String, _ rememberKey: Bool) async -> String?

  @State private var currentPassword = ""
  @State private var password = ""
  @State private var confirmation = ""
  @State private var rememberKey: Bool
  @State private var submitting = false
  @State private var validationError: String?

  init(
    sheetID: UUID,
    title: String,
    confirmTitle: String,
    mode: Mode,
    initialRememberKey: Bool,
    onSubmit: @escaping @MainActor (_ current: String, _ password: String, _ confirmation: String, _ rememberKey: Bool) async -> String?
  ) {
    self.sheetID = sheetID
    self.title = title
    self.confirmTitle = confirmTitle
    self.mode = mode
    self.initialRememberKey = initialRememberKey
    self.onSubmit = onSubmit
    _rememberKey = State(initialValue: initialRememberKey)
  }

  private var canSubmit: Bool {
    guard !submitting else { return false }
    switch mode {
    case .unlock:
      return !password.isEmpty
    case .create:
      return SyncPasswordPolicy.meetsBasicRequirements(password) && password == confirmation
    case .change:
      return !currentPassword.isEmpty
        && SyncPasswordPolicy.meetsBasicRequirements(password)
        && password == confirmation
    }
  }

  var body: some View {
    NavigationStack {
      Form {
        Section {
          if mode == .change {
            SecureField("当前同步密码", text: $currentPassword)
              .textContentType(.password)
          }
          SecureField(mode == .change ? "新同步密码" : "同步密码", text: $password)
            .textContentType(mode == .unlock ? .password : .newPassword)
          if mode != .unlock {
            SecureField("再次输入密码", text: $confirmation)
              .textContentType(.newPassword)
          }
        } footer: {
          if mode != .unlock {
            Text("需 12–128 位，包含大小写字母和数字，遗失无法找回。")
          }
        }

        Section {
          Toggle("在此设备钥匙串记住密钥", isOn: $rememberKey)
            .tint(AppDesign.accent)
        }

        if let validationError {
          Section {
            Text(LocalizedStringKey(validationError))
              .font(.footnote)
              .foregroundStyle(AppDesign.danger)
          }
        }
      }
      .navigationTitle(LocalizedStringKey(title))
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { DialogAPI.shared.dismissSheet(expectedID: sheetID) }
            .disabled(submitting)
        }
        ToolbarItem(placement: .confirmationAction) {
          if submitting {
            ProgressView().controlSize(.small)
          } else {
            Button(LocalizedStringKey(confirmTitle)) { submit() }
              .disabled(!canSubmit)
          }
        }
      }
    }
    .interactiveDismissDisabled(submitting)
    .presentationDetents([.medium, .large])
  }

  private func submit() {
    validationError = nil
    if mode != .unlock {
      if !SyncPasswordPolicy.meetsBasicRequirements(password) {
        validationError = "同步密码需 12–128 位，包含大小写字母和数字。"
        return
      }
      if password != confirmation {
        validationError = "两次输入的同步密码不一致。"
        return
      }
    }
    submitting = true
    Task { @MainActor in
      let err = await onSubmit(currentPassword, password, confirmation, rememberKey)
      submitting = false
      if let err { validationError = err }
    }
  }
}

private struct SyncRestoreReviewSheet: View {
  let sheetID: UUID
  let preview: RestorePreview
  let onApply: @MainActor (_ mode: RestoreApplyMode, _ choices: [SyncConflictChoice]) async -> String?

  @EnvironmentObject private var interfacePreferences: InterfacePreferences
  @State private var mode: RestoreApplyMode = .merge
  @State private var choices: [String: String] = [:]
  @State private var submitting = false
  @State private var errorMessage: String?

  private var sortedCounts: [(key: String, value: Int)] {
    preview.counts
      .filter { $0.value > 0 }
      .sorted { $0.key < $1.key }
  }

  private var allConflictsResolved: Bool {
    mode != .merge || preview.conflicts.allSatisfy { choices[$0.id] != nil }
  }

  var body: some View {
    NavigationStack {
      Form {
        if !sortedCounts.isEmpty {
          Section("云端备份内容") {
            ForEach(sortedCounts, id: \.key) { item in
              HStack {
                Text(LocalizedStringKey(categoryTitle(item.key)))
                Spacer()
                Text(verbatim: "\(item.value)")
                  .foregroundStyle(AppDesign.ink2)
                  .monospacedDigit()
              }
            }
          }
        }

        Section("恢复方式") {
          Picker("恢复方式", selection: $mode) {
            Text("合并并处理冲突").tag(RestoreApplyMode.merge)
            Text("保留本机为主").tag(RestoreApplyMode.keepLocal)
            Text("云端替换本机").tag(RestoreApplyMode.replaceLocal)
          }
          .pickerStyle(.inline)
          .labelsHidden()
        }

        if mode == .replaceLocal {
          Section {
            Text("将使用云端备份覆盖本机同步范围内的数据。")
              .font(.footnote)
              .foregroundStyle(AppDesign.danger)
          }
        }

        if mode == .merge {
          if !preview.conflicts.isEmpty {
            Section {
              ForEach(Array(preview.conflicts.enumerated()), id: \.element.id) { index, conflict in
                VStack(alignment: .leading, spacing: 8) {
                  Text(verbatim: "#\(index + 1) · \(interfacePreferences.localizer.text(categoryTitle(conflict.kind)))")
                    .font(.subheadline.weight(.medium))
                  Text(LocalizedStringKey(conflictReasonTitle(conflict.reason)))
                    .font(.caption)
                    .foregroundStyle(AppDesign.ink2)
                  Picker(
                    "",
                    selection: Binding(
                      get: { choices[conflict.id] ?? "" },
                      set: { choices[conflict.id] = $0 }
                    )
                  ) {
                    Text("保留本机").tag("local")
                    Text("使用云端").tag("cloud")
                  }
                  .pickerStyle(.segmented)
                }
                .padding(.vertical, 4)
              }
            } header: {
              Text(verbatim: "\(interfacePreferences.localizer.text("冲突项")) (\(preview.conflicts.count))")
            }
          } else {
            Section("冲突项") {
              EmptyState(size: .row, title: "没有发现冲突，可直接合并恢复")
            }
          }
        }

        if let errorMessage {
          Section {
            Text(LocalizedStringKey(errorMessage))
              .font(.footnote)
              .foregroundStyle(AppDesign.danger)
          }
        }
      }
      .navigationTitle("恢复与冲突合并")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { DialogAPI.shared.dismissSheet(expectedID: sheetID) }
            .disabled(submitting)
        }
        ToolbarItem(placement: .confirmationAction) {
          if submitting {
            ProgressView().controlSize(.small)
          } else {
            Button("确认应用") { apply() }
              .disabled(submitting || !allConflictsResolved)
          }
        }
      }
    }
    .interactiveDismissDisabled(submitting)
    .presentationDetents([.large])
  }

  private func apply() {
    errorMessage = nil
    submitting = true
    let resolvedChoices: [SyncConflictChoice]
    switch mode {
    case .replaceLocal:
      resolvedChoices = []
    case .keepLocal:
      resolvedChoices = preview.conflicts.map { SyncConflictChoice(id: $0.id, side: "local") }
    case .merge:
      resolvedChoices = preview.conflicts.compactMap { item in
        guard let side = choices[item.id] else { return nil }
        return SyncConflictChoice(id: item.id, side: side)
      }
    }
    Task { @MainActor in
      let err = await onApply(mode, resolvedChoices)
      submitting = false
      if let err { errorMessage = err }
    }
  }

  private func categoryTitle(_ kind: String) -> String {
    switch kind {
    case "preferences": "应用偏好"
    case "ui_preferences": "界面设置"
    case "channels": "服务渠道"
    case "provider_credentials": "服务凭据"
    case "dictionary": "词典"
    case "vocabulary_presets": "词汇预设"
    case "corrections": "纠错规则"
    case "style_packs": "风格包"
    case "history": "文本历史"
    case "activity": "活动统计"
    case "device_profile": "设备配置"
    default: "其他数据"
    }
  }

  private func conflictReasonTitle(_ reason: String) -> String {
    switch reason {
    case "both_modified": "本机与云端均有修改"
    case "delete_modify": "一端已删除，另一端已修改"
    case "no_common_baseline": "尚无共同同步基线"
    default: "请选择保留版本"
    }
  }
}

private struct SyncServerConfigSheet: View {
  let sheetID: UUID
  let isCustomConfigured: Bool
  let onSave: @MainActor (_ origin: String?, _ token: String) async -> String?
  let onResetOfficial: @MainActor () async -> String?

  @State private var origin: String
  @State private var token = ""
  @State private var submitting = false
  @State private var errorMessage: String?

  init(
    sheetID: UUID,
    initialOrigin: String,
    isCustomConfigured: Bool,
    onSave: @escaping @MainActor (_ origin: String?, _ token: String) async -> String?,
    onResetOfficial: @escaping @MainActor () async -> String?
  ) {
    self.sheetID = sheetID
    self.isCustomConfigured = isCustomConfigured
    self.onSave = onSave
    self.onResetOfficial = onResetOfficial
    _origin = State(initialValue: initialOrigin)
  }

  private var trimmedOrigin: String { origin.trimmingCharacters(in: .whitespacesAndNewlines) }
  private var trimmedToken: String { token.trimmingCharacters(in: .whitespacesAndNewlines) }

  private var canSave: Bool {
    guard !submitting else { return false }
    if trimmedOrigin.isEmpty && trimmedToken.isEmpty { return true }
    return !trimmedOrigin.isEmpty && !trimmedToken.isEmpty && trimmedOrigin.hasPrefix("https://")
  }

  var body: some View {
    NavigationStack {
      Form {
        Section {
          TextField("https://sync.example.com", text: $origin)
            .keyboardType(.URL)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
          SecureField("登录 Token", text: $token)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
        } footer: {
          Text("留空恢复官方服务器；自定义地址需以 https:// 开头。")
        }

        if isCustomConfigured {
          Section {
            Button("恢复官方同步服务器", role: .destructive) {
              errorMessage = nil
              submitting = true
              Task { @MainActor in
                let err = await onResetOfficial()
                submitting = false
                if let err { errorMessage = err }
              }
            }
            .disabled(submitting)
          }
        }

        if let errorMessage {
          Section {
            Text(LocalizedStringKey(errorMessage))
              .font(.footnote)
              .foregroundStyle(AppDesign.danger)
          }
        }
      }
      .navigationTitle("同步服务器")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { DialogAPI.shared.dismissSheet(expectedID: sheetID) }
            .disabled(submitting)
        }
        ToolbarItem(placement: .confirmationAction) {
          if submitting {
            ProgressView().controlSize(.small)
          } else {
            Button("保存") {
              errorMessage = nil
              submitting = true
              Task { @MainActor in
                let err = await onSave(trimmedOrigin.isEmpty ? nil : trimmedOrigin, trimmedToken)
                submitting = false
                if let err { errorMessage = err }
              }
            }
            .disabled(!canSave)
          }
        }
      }
    }
    .interactiveDismissDisabled(submitting)
    .presentationDetents([.medium])
  }
}
