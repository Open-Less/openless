import SwiftUI
import UIKit

// MARK: - L2 Account & 8-Class Whitelist E2EE Cloud Sync Screen (P15)

struct AccountSettingsScreen: View {
  @ObservedObject var account: AccountSyncUseCase
  let dialogAPI: DialogAPI

  @State private var passwordSheetContext: PasswordSheetContext?
  @State private var disclosureSheetContext: DisclosureSheetContext?
  @State private var pendingPrepareOutcome: AccountSyncUseCase.PrepareEnableOutcome?
  @State private var pendingPasswordTransition: (String, String?)?
  @State private var serverSheetPresented = false
  @State private var conflictSheetPresented = false
  @State private var pendingRestorePreviewAfterUnlock = false
  @State private var syncingNow = false
  @State private var loadingDisclosure = false
  @State private var preparingEnable = false
  @State private var startingSignIn = false
  @State private var signingOut = false
  @State private var initialLoadInFlight = false
  @State private var recoveryConfirmMode: LocalRecoveryConfirmMode?
  @State private var runningLocalRecovery = false
  @State private var externalConfigSheetPresented = false
  @State private var externalUnlockSheetPresented = false
  @State private var externalConflictContext: ExternalConflictContext?
  @State private var pendingExternalConflict: (String, String?, [ExternalSyncConflict])?
  @State private var copiedUserCode = false
  @State private var copyCodeResetTask: Task<Void, Never>?
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  fileprivate struct ExternalConflictContext: Identifiable {
    let id = UUID()
    let review: String
    let revision: String?
    let conflicts: [ExternalSyncConflict]
  }

  enum LocalRecoveryConfirmMode: Identifiable, Hashable {
    case quarantine
    case acceptLocal(String)

    var id: Self { self }
  }

  fileprivate enum PasswordSheetMode: String {
    case enable
    case unlock
    case change
  }

  fileprivate struct PasswordSheetContext: Identifiable {
    let id = UUID()
    let mode: PasswordSheetMode
    let observedRevision: String?
    let enableIfReady: Bool

    init(mode: PasswordSheetMode, observedRevision: String? = nil, enableIfReady: Bool = false) {
      self.mode = mode
      self.observedRevision = observedRevision
      self.enableIfReady = enableIfReady
    }
  }

  fileprivate struct DisclosureSheetContext: Identifiable {
    let id = UUID()
    let payload: SyncDisclosurePayload
    let isUpdated: Bool
    let scope: SyncDisclosureScope?
  }

  private var loginName: String? {
    account.status?.profileLogin
  }

  private var syncInfo: AccountStatus.Sync? {
    account.status?.sync
  }

  private var e2ee: EncryptedSyncStatus? {
    syncInfo?.e2ee
  }

  private var isCustomServerMode: Bool {
    syncInfo?.isCustomServerConfigured == true
  }

  private var hasUsableSyncIdentity: Bool {
    syncInfo?.hasUsableSyncIdentity == true
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 0) {
        // 1. GitHub Identity & Device-Code Sign-In Card (Marketplace & Official Sync)
        identitySection

        // 2. Active Device Flow Card (On-Demand Polling, Zero Idle Timer)
        AnimatedHeightReveal(isExpanded: account.flow != nil) {
          if let flow = account.flow {
            deviceFlowSection(flow)
              .padding(.top, AppDesign.Space.section)
          }
        }

        // 2.5 Offline-Capable Local Sync Recovery (always reachable without sign-in or network)
        if shouldShowLocalRecoverySection {
          localRecoverySection
            .padding(.top, AppDesign.Space.section)
        }

        // 3. 8-Class Whitelist E2EE Cloud Sync Controls (always reachable so users can
        // configure self-hosted sync, inspect consent, unlock, or recover without loops)
        e2eeSyncSection
          .padding(.top, AppDesign.Space.section)

        // 3.5 External Object-Store E2EE Sync (WebDAV / S3 / GitHub Private Repo / Azure)
        externalSyncSection
          .padding(.top, AppDesign.Space.section)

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
                .disabled(syncingNow || preparingEnable || loadingDisclosure || account.busy)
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
    .sheet(item: $disclosureSheetContext, onDismiss: {
      guard let outcome = pendingPrepareOutcome else { return }
      pendingPrepareOutcome = nil
      handlePrepareOutcome(outcome)
    }) { context in
      SyncDisclosureSheet(
        context: context,
        account: account,
        dialogAPI: dialogAPI,
        onPrepared: { outcome in
          pendingPrepareOutcome = outcome
        }
      )
    }
    .sheet(item: $passwordSheetContext, onDismiss: {
      if let transition = pendingPasswordTransition {
        pendingPasswordTransition = nil
        switch transition.0 {
        case "unlock":
          passwordSheetContext = PasswordSheetContext(mode: .unlock, enableIfReady: true)
        case "create":
          passwordSheetContext = PasswordSheetContext(mode: .enable, observedRevision: transition.1)
        case "restore_review":
          Task { await openRestorePreview() }
        default:
          break
        }
        return
      }
      guard pendingRestorePreviewAfterUnlock else { return }
      pendingRestorePreviewAfterUnlock = false
      Task {
        await openRestorePreview()
      }
    }) { context in
      SyncPasswordSheet(
        context: context,
        account: account,
        dialogAPI: dialogAPI,
        onUnlockedNeedsRestore: {
          pendingRestorePreviewAfterUnlock = true
        },
        onNeedsStepTransition: { nextStep, observedRevision in
          pendingPasswordTransition = (nextStep, observedRevision)
        }
      )
    }
    .sheet(isPresented: $serverSheetPresented) {
      SyncServerOriginSheet(
        initialOrigin: syncInfo?.effectiveCustomServerOrigin ?? "",
        isCustomServerConfigured: isCustomServerMode,
        account: account,
        dialogAPI: dialogAPI
      )
    }
    .sheet(isPresented: $conflictSheetPresented) {
      if let preview = account.restorePreview {
        SyncConflictResolutionSheet(preview: preview, account: account, dialogAPI: dialogAPI)
      }
    }
    .sheet(item: $recoveryConfirmMode) { mode in
      LocalRecoveryConfirmSheet(
        mode: mode,
        report: account.localRecoveryReport,
        account: account,
        dialogAPI: dialogAPI,
        onAcceptedLocal: {
          if hasUsableSyncIdentity, syncInfo?.isConsentCurrent == true, syncInfo?.hasExistingCloudVault == true {
            dialogAPI.showToast("已采用当前本机资料，请重新审阅云端状态。", tone: .info)
          } else {
            dialogAPI.showToast("已采用当前本机资料并解除暂停。", tone: .success)
          }
        }
      )
    }
    .sheet(isPresented: $externalConfigSheetPresented, onDismiss: {
      if let pending = pendingExternalConflict {
        pendingExternalConflict = nil
        externalConflictContext = ExternalConflictContext(
          review: pending.0,
          revision: pending.1,
          conflicts: pending.2
        )
      }
    }) {
      ExternalSyncConfigSheet(
        account: account,
        dialogAPI: dialogAPI,
        onNeedsConflictReview: { status in
          if let review = status.review, !review.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            pendingExternalConflict = (review, status.revision, status.conflicts)
          }
        }
      )
    }
    .sheet(isPresented: $externalUnlockSheetPresented, onDismiss: {
      if let pending = pendingExternalConflict {
        pendingExternalConflict = nil
        externalConflictContext = ExternalConflictContext(
          review: pending.0,
          revision: pending.1,
          conflicts: pending.2
        )
      }
    }) {
      ExternalSyncUnlockSheet(
        provider: account.externalStatus?.provider,
        account: account,
        dialogAPI: dialogAPI,
        onNeedsConflictReview: { status in
          if let review = status.review, !review.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            pendingExternalConflict = (review, status.revision, status.conflicts)
          }
        }
      )
    }
    .sheet(item: $externalConflictContext) { context in
      ExternalSyncConflictSheet(
        context: context,
        provider: account.externalStatus?.provider,
        account: account,
        dialogAPI: dialogAPI
      )
    }
    .onDisappear {
      copyCodeResetTask?.cancel()
      copyCodeResetTask = nil
    }
    .task {
      if account.status == nil {
        initialLoadInFlight = true
      } else {
        // Let push transition settle at 120Hz before refreshing read-only state.
        try? await Task.sleep(for: .milliseconds(180))
        guard !Task.isCancelled else { return }
      }
      defer { initialLoadInFlight = false }
      async let recoveryRefresh: Void = account.refreshLocalRecoveryReport()
      await account.load(forceRefreshSync: true)
      await recoveryRefresh
      await account.syncIfPending()
    }
  }

  // MARK: - Identity Section

  private var identitySection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "GitHub 账户")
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
              title: isCustomServerMode ? "退出 GitHub 账户…" : "退出账户…",
              isBusy: signingOut,
              isEnabled: !account.busy,
              style: .glass(tint: AppDesign.danger),
              height: 46,
              font: .body.weight(.semibold),
              fullWidth: true
            ) {
              let message = isCustomServerMode
                ? "仅退出 GitHub 账户（用于风格市场），自建同步服务器 Token 和本地数据会完整保留。"
                : "退出只移除账户认证，不删除本地词典、历史、设置或提供商密钥。"
              dialogAPI.confirm(
                title: isCustomServerMode ? "退出 GitHub 账户？" : "退出当前账户？",
                message: message,
                confirmTitle: "退出账户，保留本地数据"
              ) {
                Task {
                  signingOut = true
                  defer { signingOut = false }
                  do {
                    try await account.signOut()
                    dialogAPI.showToast(isCustomServerMode ? "已退出 GitHub，自建同步已保留" : "已退出账户", tone: .info)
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
      return isCustomServerMode ? "用于风格市场（独立于自建同步服务器）" : "已验证账户"
    }
    return "登录后可用于风格市场与官方加密云同步"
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
            copiedUserCode = true
            VoiceOverAnnouncer.announce(NSLocalizedString("已复制", comment: ""))
            dialogAPI.showToast("已复制", tone: .success)
            copyCodeResetTask?.cancel()
            copyCodeResetTask = Task { @MainActor in
              try? await Task.sleep(for: .milliseconds(1500))
              guard !Task.isCancelled else { return }
              copiedUserCode = false
            }
          } label: {
            InlineCopyFeedbackLabel(
              copied: copiedUserCode,
              title: NSLocalizedString("复制登录代码", comment: ""),
              copiedTitle: NSLocalizedString("已复制", comment: "")
            )
            .foregroundStyle(copiedUserCode ? AppDesign.success : AppDesign.accent)
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
            .contentShape(Capsule())
            .liquidGlassCapsule(interactive: true, tint: copiedUserCode ? AppDesign.success : AppDesign.accent)
            .frame(minHeight: 44)
          }
          .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
          .accessibilityLabel(copiedUserCode ? NSLocalizedString("已复制", comment: "") : NSLocalizedString("复制登录代码", comment: ""))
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

  // MARK: - Local Sync Recovery Section (Offline & Signed-Out Reachable)

  private var shouldShowLocalRecoverySection: Bool {
    if account.localRecoveryReport?.hasLocalIssue == true {
      return true
    }
    return account.localRecoveryReport == nil && account.localRecoveryError != nil
  }

  private var localSyncFenced: Bool {
    account.localRecoveryReport?.syncFenced == true
      || account.localRecoveryReport?.activeRestoreInProgress == true
  }

  private var localRecoverySection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "本地恢复")
      FlatGroupContainer {
        if let report = account.localRecoveryReport {
          VStack(alignment: .leading, spacing: 8) {
            Text(LocalSyncRecoveryText.headline(for: report.kind))
              .font(.subheadline.weight(.semibold))
              .foregroundStyle(AppDesign.ink)
            Text(LocalSyncRecoveryText.detail(for: report))
              .font(.footnote)
              .foregroundStyle(AppDesign.inkSecondary)
              .fixedSize(horizontal: false, vertical: true)

            ViewThatFits(in: .horizontal) {
              HStack(spacing: 12) {
                Text(report.localRuntimeAvailable ? "本机听写：可用" : "本机听写：已暂停")
                  .font(.caption)
                  .foregroundStyle(report.localRuntimeAvailable ? AppDesign.success : .orange)
                  .lineLimit(1)
                Text(report.localEditingAvailable ? "本机编辑：可用" : "本机编辑：已暂停")
                  .font(.caption)
                  .foregroundStyle(report.localEditingAvailable ? AppDesign.success : .orange)
                  .lineLimit(1)
                Text(report.syncFenced ? "云同步：已暂停" : "云同步：未暂停")
                  .font(.caption)
                  .foregroundStyle(AppDesign.inkSecondary)
                  .lineLimit(1)
              }

              VStack(alignment: .leading, spacing: 4) {
                Text(report.localRuntimeAvailable ? "本机听写：可用" : "本机听写：已暂停")
                  .font(.caption)
                  .foregroundStyle(report.localRuntimeAvailable ? AppDesign.success : .orange)
                Text(report.localEditingAvailable ? "本机编辑：可用" : "本机编辑：已暂停")
                  .font(.caption)
                  .foregroundStyle(report.localEditingAvailable ? AppDesign.success : .orange)
                Text(report.syncFenced ? "云同步：已暂停" : "云同步：未暂停")
                  .font(.caption)
                  .foregroundStyle(AppDesign.inkSecondary)
              }
            }

            if let record = report.activeQuarantine {
              VStack(alignment: .leading, spacing: 4) {
                let reason = LocalSyncRecoveryText.quarantineReason(record.reason)
                if let time = LocalSyncRecoveryText.formattedTimestamp(record.createdAt) {
                  Text("\(reason) · \(time)")
                    .font(.caption)
                    .foregroundStyle(AppDesign.inkSecondary)
                } else {
                  Text(reason)
                    .font(.caption)
                    .foregroundStyle(AppDesign.inkSecondary)
                }
                let evidence = [
                  record.preservedJournal ? NSLocalizedString("已保留原始日志", comment: "") : nil,
                  record.preservedLocalSnapshot ? NSLocalizedString("已保留本机快照", comment: "") : nil,
                  record.preservedProtectedCache ? NSLocalizedString("已保留原加密缓存", comment: "") : nil,
                ].compactMap { $0 }
                if !evidence.isEmpty {
                  Text(evidence.joined(separator: " · "))
                    .font(.caption2)
                    .foregroundStyle(AppDesign.inkTertiary)
                }
              }
            }

            AnimatedHeightReveal(isExpanded: report.activeRestoreInProgress) {
              if report.activeRestoreInProgress {
                Text("正在处理本地恢复，请稍候。")
                  .font(.caption)
                  .foregroundStyle(AppDesign.inkTertiary)
              }
            }

            AnimatedHeightReveal(
              isExpanded: account.quarantinedInspection != nil
                || (report.kind == .quarantined && report.activeQuarantine?.preservedJournal == true)
            ) {
              if let summary = account.quarantinedInspection {
                VStack(alignment: .leading, spacing: 4) {
                  Text("隔离摘要")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(AppDesign.ink)
                  Text(LocalSyncRecoveryText.candidateMatch(summary.localMatch))
                    .font(.caption)
                    .foregroundStyle(AppDesign.inkSecondary)
                  Text(
                    String(
                      format: NSLocalizedString("恢复前 %lld 项 · 恢复后 %lld 项", comment: ""),
                      Int64(summary.beforeDocumentCount),
                      Int64(summary.afterDocumentCount)
                    )
                  )
                  .font(.caption2.monospacedDigit())
                  .foregroundStyle(AppDesign.inkTertiary)
                  Text(summary.durablePhaseCommitted ? "恢复日志显示写入阶段已提交。" : "恢复日志显示写入阶段尚未提交。")
                    .font(.caption2)
                    .foregroundStyle(AppDesign.inkTertiary)
                  Text("当前版本不会自动替您选择恢复前或恢复后镜像。")
                    .font(.caption2)
                    .foregroundStyle(AppDesign.inkTertiary)
                }
                .padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
              } else if report.kind == .quarantined, report.activeQuarantine?.preservedJournal == true {
                Text("当前版本不会自动替您选择恢复前或恢复后镜像。")
                  .font(.caption2)
                  .foregroundStyle(AppDesign.inkTertiary)
              }
            }

            AnimatedHeightReveal(isExpanded: !(account.localRecoveryError ?? "").isEmpty) {
              if let err = account.localRecoveryError, !err.isEmpty {
                Text(err)
                  .font(.caption)
                  .foregroundStyle(AppDesign.danger)
                  .fixedSize(horizontal: false, vertical: true)
              }
            }
          }
          .padding(16)
          .frame(maxWidth: .infinity, alignment: .leading)

          if report.canRetry {
            FlatRowDivider()
            actionRow(title: "安全重试本地恢复", tint: AppDesign.accent) {
              Task { await runRetryLocalRecovery() }
            }
            .disabled(runningLocalRecovery || account.busy)
          }

          if report.canAcceptLocal, let id = report.activeQuarantine?.quarantineId {
            FlatRowDivider()
            actionRow(title: "采用当前本机资料并解除暂停…", tint: AppDesign.accent) {
              recoveryConfirmMode = .acceptLocal(id)
            }
            .disabled(runningLocalRecovery || account.busy)
          }

          if report.canQuarantineAction {
            FlatRowDivider()
            actionRow(title: "隔离异常并恢复本地使用…", tint: .orange) {
              recoveryConfirmMode = .quarantine
            }
            .disabled(runningLocalRecovery || account.busy)
          }

          if report.canInspectActiveQuarantine, let quarantineID = report.activeQuarantine?.quarantineId {
            FlatRowDivider()
            actionRow(title: "查看隔离摘要", tint: AppDesign.inkSecondary) {
              Task {
                do {
                  _ = try await account.inspectQuarantinedSyncRecovery(quarantineID: quarantineID)
                } catch {
                  dialogAPI.showToast(error.localizedDescription, tone: .error)
                }
              }
            }
            .disabled(runningLocalRecovery || account.busy || account.localRecoveryInspecting)
          }
        } else if let err = account.localRecoveryError, !err.isEmpty {
          Text(err)
            .font(.footnote)
            .foregroundStyle(AppDesign.danger)
            .fixedSize(horizontal: false, vertical: true)
            .padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)

          FlatRowDivider()
          actionRow(title: "重试", tint: AppDesign.accent) {
            Task { await account.refreshLocalRecoveryReport() }
          }
          .disabled(account.localRecoveryLoading)
        }
      }
    }
  }

  private func runRetryLocalRecovery() async {
    guard !runningLocalRecovery && !account.busy else { return }
    runningLocalRecovery = true
    defer { runningLocalRecovery = false }
    do {
      let report = try await account.retryLocalSyncRecovery()
      if report.hasLocalIssue {
        dialogAPI.showToast("已完成检查，但仍需进一步处理。", tone: .info)
      } else {
        dialogAPI.showToast("本地恢复已完成。", tone: .success)
      }
    } catch {
      dialogAPI.showToast(error.localizedDescription, tone: .error)
    }
  }

  // MARK: - E2EE Sync Operations

  private var e2eeSyncSection: some View {
    let summary = syncInfo?.summaryState ?? .disabled
    let consentCurrent = syncInfo?.isConsentCurrent == true
    let staleConsent = syncInfo?.hasStaleConsent == true
    let needsResetOption = LocalSyncRecoveryReport.canShowRemoteCacheReset(
      report: account.localRecoveryReport,
      e2ee: e2ee
    )

    return VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "端到端加密云同步")
      FlatGroupContainer {
        HStack {
          Text("同步身份")
            .font(.body)
            .foregroundStyle(AppDesign.ink)
          Spacer()
          Text(syncIdentityBadgeText)
            .font(.subheadline)
            .foregroundStyle(AppDesign.inkSecondary)
            .lineLimit(1)
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 46)

        FlatRowDivider()

        HStack {
          Text("状态")
            .font(.body)
            .foregroundStyle(AppDesign.ink)
          Spacer()
          HStack(spacing: 6) {
            if summary == .syncing || preparingEnable || loadingDisclosure {
              CompactRingSpinner(color: AppDesign.accent, size: 12)
            }
            Text(syncStateHeadline)
              .font(.subheadline.weight(.medium))
              .foregroundStyle(syncStateHeadlineColor)
          }
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 50)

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

        AnimatedHeightReveal(isExpanded: account.externalStatus?.isConfigured == true) {
          if account.externalStatus?.isConfigured == true {
            VStack(spacing: 0) {
              Text("已配置外部存储目标。如需使用官方或自建同步，请先断开外部目标。")
                .font(.footnote)
                .foregroundStyle(.orange)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
              FlatRowDivider()
            }
          }
        }

        if account.externalStatus?.isConfigured == true {
          if syncInfo?.isEnabled == true {
            pauseSyncRow
          }
          if needsResetOption {
            if syncInfo?.isEnabled == true { FlatRowDivider() }
            resetLocalSyncRow
          }
        } else if !hasUsableSyncIdentity {
          Text(
            isCustomServerMode
              ? "自建服务器地址已保存，但缺少访问 Token。请重新配置 Token 或切回官方服务器。"
              : "登录 GitHub 或配置自建同步服务器后即可开启加密云同步。"
          )
          .font(.footnote)
          .foregroundStyle(AppDesign.inkSecondary)
          .fixedSize(horizontal: false, vertical: true)
          .padding(.horizontal, 16)
          .padding(.vertical, 12)

          if isCustomServerMode {
            FlatRowDivider()
            actionRow(title: "配置自建服务器 Token", tint: AppDesign.accent) {
              serverSheetPresented = true
            }
            FlatRowDivider()
            actionRow(title: "恢复官方同步服务器", tint: AppDesign.inkSecondary) {
              restoreOfficialServer()
            }
          }
          if needsResetOption {
            FlatRowDivider()
            resetLocalSyncRow
          }
        } else if !consentCurrent {
          if syncInfo?.isEnabled == true {
            Text("协议已更新，旧版本确认不会自动沿用，同步已暂停。")
              .font(.footnote)
              .foregroundStyle(.orange)
              .fixedSize(horizontal: false, vertical: true)
              .padding(.horizontal, 16)
              .padding(.vertical, 10)
            FlatRowDivider()
          }
          actionRow(
            title: staleConsent ? "审阅更新后的同步告知" : "审阅告知并开启同步",
            tint: AppDesign.accent
          ) {
            Task { await openDisclosureSheet(isUpdated: staleConsent || syncInfo?.isEnabled == true) }
          }
          if needsResetOption {
            FlatRowDivider()
            resetLocalSyncRow
          }
        } else {
          switch summary {
          case .disabled:
            actionRow(
              title: e2ee?.hasCloudSnapshot == nil ? "检查并继续同步" : "开启端到端加密同步",
              tint: AppDesign.accent
            ) {
              Task { await runPrepareEnable() }
            }
            .disabled(localSyncFenced)
          case .locked:
            actionRow(title: "输入密码解锁云同步", tint: AppDesign.accent) {
              passwordSheetContext = PasswordSheetContext(
                mode: .unlock,
                enableIfReady: syncInfo?.isEnabled != true
              )
            }
            .disabled(localSyncFenced)
            if syncInfo?.isEnabled == true {
              FlatRowDivider()
              pauseSyncRow
            }
            if needsResetOption {
              FlatRowDivider()
              resetLocalSyncRow
            }
          case .unlocked, .syncing:
            actionRow(title: "立即同步", tint: AppDesign.accent) {
              Task { await runSyncNow() }
            }
            .disabled(localSyncFenced)
            FlatRowDivider()
            actionRow(title: "修改同步密码", tint: AppDesign.ink) {
              passwordSheetContext = PasswordSheetContext(mode: .change)
            }
            .disabled(localSyncFenced)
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
            .disabled(localSyncFenced)
            if syncInfo?.isEnabled == true {
              FlatRowDivider()
              pauseSyncRow
            }
          case .conflict:
            actionRow(
              title: syncInfo?.isEnabled == true ? "审阅并解决同步冲突" : "审阅并恢复云端数据",
              tint: .orange
            ) {
              Task { await openRestoreOrPrepare() }
            }
            .disabled(localSyncFenced)
            if needsResetOption {
              FlatRowDivider()
              resetLocalSyncRow
            }
          case .error:
            actionRow(title: "重试同步", tint: AppDesign.accent) {
              Task {
                if syncInfo?.isEnabled == true && e2ee?.isUnlocked == true {
                  await runSyncNow()
                } else {
                  await runPrepareEnable()
                }
              }
            }
            .disabled(localSyncFenced)
            if e2ee?.isUnlocked != true && (syncInfo?.hasExistingCloudVault == true || syncInfo?.isEnabled == true) {
              FlatRowDivider()
              actionRow(title: "输入密码解锁云同步", tint: AppDesign.ink) {
                passwordSheetContext = PasswordSheetContext(
                  mode: .unlock,
                  enableIfReady: syncInfo?.isEnabled != true
                )
              }
              .disabled(localSyncFenced)
            }
            if needsResetOption {
              FlatRowDivider()
              resetLocalSyncRow
            }
          }
        }

        if isCustomServerMode && hasUsableSyncIdentity {
          FlatRowDivider()
          actionRow(title: "连接自建服务器", tint: AppDesign.ink) {
            Task {
              do {
                try await account.signInWithSyncToken()
                dialogAPI.showToast("自建同步服务器已连接", tone: .success)
              } catch {
                dialogAPI.showToast(error.localizedDescription, tone: .error)
              }
            }
          }
          FlatRowDivider()
          actionRow(title: "退出自建同步", tint: AppDesign.danger) {
            dialogAPI.confirm(
              title: "退出自建同步？",
              message: "仅清除自建同步 Token 并关闭云同步，GitHub 账户和本地数据会保留。",
              confirmTitle: "退出自建同步"
            ) {
              Task {
                do {
                  try await account.signOutCustomSync()
                  dialogAPI.showToast("已退出自建同步", tone: .info)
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

  // MARK: - External Object-Store E2EE Sync (WebDAV / S3 / GitHub Private Repo / Azure)

  private var externalSyncSection: some View {
    let ext = account.externalStatus
    let isConfigured = ext?.isConfigured == true
    let officialEnabled = syncInfo?.isEnabled == true
    let summary = ext?.summaryState ?? .unconfigured
    let isWorking = account.externalBusy || ext?.busy == true

    return VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "外部存储加密同步")
      FlatGroupContainer {
        if let ext, let provider = ext.provider {
          HStack {
            Text("存储目标")
              .font(.body)
              .foregroundStyle(AppDesign.ink)
            Spacer()
            Text(provider.displayTitle)
              .font(.subheadline.weight(.medium))
              .foregroundStyle(AppDesign.inkSecondary)
              .lineLimit(1)
          }
          .padding(.horizontal, 16)
          .frame(minHeight: 46)

          FlatRowDivider()

          HStack {
            Text("状态")
              .font(.body)
              .foregroundStyle(AppDesign.ink)
            Spacer()
            HStack(spacing: 6) {
              if isWorking {
                CompactRingSpinner(color: AppDesign.accent, size: 12)
              }
              Text(externalStateLabel(summary))
                .font(.subheadline.weight(.medium))
                .foregroundStyle(externalStateColor(summary))
                .lineLimit(1)
            }
          }
          .padding(.horizontal, 16)
          .frame(minHeight: 50)

          FlatRowDivider()

          HStack {
            Text("上次同步")
              .font(.body)
              .foregroundStyle(AppDesign.ink)
            Spacer()
            Text(ext.lastSuccess.flatMap { $0.isEmpty ? nil : $0 } ?? "—")
              .font(.caption.monospacedDigit())
              .foregroundStyle(AppDesign.inkSecondary)
          }
          .padding(.horizontal, 16)
          .frame(minHeight: 46)

          FlatRowDivider()

          HStack {
            Text("记住密钥")
              .font(.body)
              .foregroundStyle(AppDesign.ink)
            Spacer()
            Text(ext.remembered ? "已开启" : "未开启（重启后需解锁）")
              .font(.caption)
              .foregroundStyle(AppDesign.inkSecondary)
              .lineLimit(1)
          }
          .padding(.horizontal, 16)
          .frame(minHeight: 46)

          AnimatedHeightReveal(isExpanded: !(account.externalError ?? "").isEmpty) {
            if let err = account.externalError, !err.isEmpty {
              VStack(spacing: 0) {
                FlatRowDivider()
                Text(err)
                  .font(.footnote)
                  .foregroundStyle(AppDesign.danger)
                  .fixedSize(horizontal: false, vertical: true)
                  .frame(maxWidth: .infinity, alignment: .leading)
                  .padding(.horizontal, 16)
                  .padding(.vertical, 10)
              }
            }
          }

          if ext.locked {
            FlatRowDivider()
            actionRow(title: "输入密码解锁外部同步", tint: AppDesign.accent) {
              externalUnlockSheetPresented = true
            }
            .disabled(isWorking || localSyncFenced)
          } else if ext.needsReview, let review = ext.review {
            if !ext.conflicts.isEmpty {
              FlatRowDivider()
              Text(
                String(
                  format: NSLocalizedString("检测到 %lld 项冲突，需逐项确认。", comment: ""),
                  Int64(ext.conflicts.count)
                )
              )
              .font(.footnote)
              .foregroundStyle(.orange)
              .fixedSize(horizontal: false, vertical: true)
              .frame(maxWidth: .infinity, alignment: .leading)
              .padding(.horizontal, 16)
              .padding(.vertical, 10)
            }
            FlatRowDivider()
            actionRow(title: "审阅首连或冲突选择…", tint: .orange) {
              externalConflictContext = ExternalConflictContext(
                review: review,
                revision: ext.revision,
                conflicts: ext.conflicts
              )
            }
            .disabled(isWorking || localSyncFenced)
          } else if ext.hasError {
            FlatRowDivider()
            actionRow(title: "重试外部同步", tint: AppDesign.accent) {
              Task {
                do {
                  let updated = try await account.syncExternalNow()
                  if updated.needsReview, let review = updated.review {
                    externalConflictContext = ExternalConflictContext(
                      review: review,
                      revision: updated.revision,
                      conflicts: updated.conflicts
                    )
                  } else if !updated.hasError {
                    dialogAPI.showToast("同步完成", tone: .success)
                  }
                } catch {
                  dialogAPI.showToast(error.localizedDescription, tone: .error)
                }
              }
            }
            .disabled(isWorking || localSyncFenced || !ext.enabled)
          }

          if !ext.locked && !ext.needsReview {
            FlatRowDivider()
            if ext.enabled {
              actionRow(title: "暂停外部同步", tint: AppDesign.inkSecondary) {
                dialogAPI.confirm(
                  title: "暂停外部存储同步？",
                  message: "暂停后将停止同步，远端加密文件和本机数据都会保留。",
                  confirmTitle: "暂停同步",
                  destructive: false
                ) {
                  Task {
                    do {
                      _ = try await account.setExternalSyncEnabled(false)
                      dialogAPI.showToast("已暂停外部同步", tone: .info)
                    } catch {
                      dialogAPI.showToast(error.localizedDescription, tone: .error)
                    }
                  }
                }
              }
              .disabled(isWorking)
            } else {
              actionRow(title: "恢复外部同步", tint: AppDesign.accent) {
                Task {
                  do {
                    _ = try await account.setExternalSyncEnabled(true)
                    dialogAPI.showToast("已恢复外部同步", tone: .success)
                  } catch {
                    dialogAPI.showToast(error.localizedDescription, tone: .error)
                  }
                }
              }
              .disabled(isWorking || localSyncFenced)
            }
          }

          FlatRowDivider()
          actionRow(title: "断开外部目标…", tint: AppDesign.danger) {
            dialogAPI.confirm(
              title: "断开外部存储目标？",
              message: "断开仅清除本机连接与同步状态，不会删除远端加密内容或本机词典、历史与风格。",
              confirmTitle: "断开连接"
            ) {
              Task {
                do {
                  _ = try await account.disconnectExternalSync()
                  dialogAPI.showToast("已断开外部存储目标", tone: .info)
                } catch {
                  dialogAPI.showToast(error.localizedDescription, tone: .error)
                }
              }
            }
          }
          .disabled(isWorking)
        } else {
          Text("可直接连接 WebDAV、S3、GitHub 私有仓库或 Azure Blob，无需登录 GitHub 账号；桌面端与 iPhone 连接同一目标即可无感加密同步。")
            .font(.footnote)
            .foregroundStyle(AppDesign.inkSecondary)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 16)
            .padding(.vertical, 12)

          AnimatedHeightReveal(isExpanded: officialEnabled) {
            if officialEnabled {
              VStack(spacing: 0) {
                FlatRowDivider()
                Text("官方或自建同步正在启用，请先暂停后再配置外部存储目标。")
                  .font(.footnote)
                  .foregroundStyle(.orange)
                  .fixedSize(horizontal: false, vertical: true)
                  .frame(maxWidth: .infinity, alignment: .leading)
                  .padding(.horizontal, 16)
                  .padding(.vertical, 10)
              }
            }
          }

          FlatRowDivider()
          actionRow(title: "配置外部存储目标…", tint: officialEnabled ? AppDesign.inkTertiary : AppDesign.accent) {
            guard !officialEnabled else {
              dialogAPI.showToast(AccountSyncErrorCatalog.message(for: "official_sync_enabled"), tone: .warning)
              return
            }
            externalConfigSheetPresented = true
          }
          .disabled(isWorking || localSyncFenced || officialEnabled)
        }
      }
      .animation(
        AppDesign.Motion.resolve(AppDesign.Motion.accordionOpen, reduceMotion: reduceMotion),
        value: isConfigured
      )
      .animation(
        AppDesign.Motion.resolve(AppDesign.Motion.accordionOpen, reduceMotion: reduceMotion),
        value: summary
      )
    }
  }

  private func externalStateLabel(_ state: ExternalSyncStatus.SummaryState) -> String {
    switch state {
    case .unconfigured: return NSLocalizedString("未配置", comment: "")
    case .busy: return NSLocalizedString("正在同步变更…", comment: "")
    case .review: return NSLocalizedString("待审阅冲突", comment: "")
    case .locked: return NSLocalizedString("已锁定 · 待解锁", comment: "")
    case .enabled: return NSLocalizedString("已启用 · 自动同步", comment: "")
    case .paused: return NSLocalizedString("已暂停", comment: "")
    case .error: return NSLocalizedString("需要处理", comment: "")
    }
  }

  private func externalStateColor(_ state: ExternalSyncStatus.SummaryState) -> Color {
    switch state {
    case .enabled: AppDesign.success
    case .busy: AppDesign.accent
    case .review, .locked: .orange
    case .error: AppDesign.danger
    case .unconfigured, .paused: AppDesign.inkSecondary
    }
  }

  private var pauseSyncRow: some View {
    actionRow(title: "关闭同步", tint: AppDesign.inkSecondary) {
      dialogAPI.confirm(
        title: "关闭加密云同步？",
        message: "关闭后将停止自动同步，云端加密备份和本机数据都会保留。",
        confirmTitle: "关闭同步"
      ) {
        Task {
          do {
            try await account.setSyncEnabled(false)
            dialogAPI.showToast("已关闭同步", tone: .info)
          } catch {
            dialogAPI.showToast(error.localizedDescription, tone: .error)
          }
        }
      }
    }
  }

  private var resetLocalSyncRow: some View {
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

  // MARK: - Sync Scope Disclosure

  private var whitelistScopeSection: some View {
    let docs = syncInfo?.allowedDocuments.isEmpty == false
      ? (syncInfo?.allowedDocuments ?? AccountStatus.mobileWhitelistDocuments)
      : AccountStatus.mobileWhitelistDocuments
    let docNames = docs.map(AccountSyncDocumentLabels.title(for:)).joined(separator: "、")
    return VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "同步范围")
      RigidCardContainer {
        VStack(alignment: .leading, spacing: 6) {
          Text("上传内容（客户端加密）：\(docNames)。包含已登记的 API 密钥和私密文本历史。")
            .font(.footnote)
            .foregroundStyle(AppDesign.inkSecondary)
            .fixedSize(horizontal: false, vertical: true)
          Text("本机保留：外观偏好、键盘设置、录音文件、同步密码、解密密钥及登录凭据不进入备份。")
            .font(.footnote)
            .foregroundStyle(AppDesign.inkSecondary)
            .fixedSize(horizontal: false, vertical: true)
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
      }
    }
  }

  private var syncIdentityBadgeText: String {
    if isCustomServerMode {
      return hasUsableSyncIdentity ? "自建服务器 Token" : "自建服务器（缺 Token）"
    }
    if hasUsableSyncIdentity {
      return "官方 GitHub"
    }
    return "未配置"
  }

  private var syncStateHeadline: String {
    if !hasUsableSyncIdentity {
      return isCustomServerMode ? "待配置 Token" : "待登录或配置"
    }
    if syncInfo?.isConsentCurrent != true {
      return syncInfo?.hasStaleConsent == true ? "协议已更新 · 待重新确认" : "待确认同步告知"
    }
    if syncInfo?.summaryState == .disabled && e2ee?.hasCloudSnapshot == nil {
      return "已确认 · 待检查云端状态"
    }
    return syncStateLabel(syncInfo?.summaryState ?? .disabled)
  }

  private var syncStateHeadlineColor: Color {
    if !hasUsableSyncIdentity {
      return AppDesign.inkSecondary
    }
    if syncInfo?.isConsentCurrent != true {
      return .orange
    }
    return syncStateColor(syncInfo?.summaryState ?? .disabled)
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
    .buttonStyle(FlatRowButtonStyle())
    .disabled(account.busy || loadingDisclosure || preparingEnable || runningLocalRecovery || account.externalBusy)
  }

  private var displayedSyncError: String? {
    if let err = account.error, !err.isEmpty {
      return err
    }
    if let code = syncInfo?.e2ee?.lastError?.code, !code.isEmpty {
      if account.localRecoveryReport?.hasLocalIssue == true && code == "recovery_required" {
        return nil
      }
      return AccountSyncErrorCatalog.message(for: code)
    }
    return nil
  }

  private func restoreOfficialServer() {
    dialogAPI.confirm(
      title: "恢复官方同步服务器？",
      message: "仅清除自建服务器地址和 Token，GitHub 账户和本地数据会保留。",
      confirmTitle: "恢复官方同步服务器"
    ) {
      Task {
        do {
          try await account.setSyncServerOrigin("", token: "", connect: false)
          dialogAPI.showToast("已恢复官方同步服务器", tone: .info)
        } catch {
          dialogAPI.showToast(error.localizedDescription, tone: .error)
        }
      }
    }
  }

  private func openDisclosureSheet(isUpdated: Bool) async {
    guard hasUsableSyncIdentity else {
      dialogAPI.showToast(AccountSyncErrorCatalog.message(for: "sign_in_required"), tone: .info)
      return
    }
    guard !loadingDisclosure else { return }
    loadingDisclosure = true
    defer { loadingDisclosure = false }
    do {
      let payload = try await account.loadDisclosure()
      disclosureSheetContext = DisclosureSheetContext(
        payload: payload,
        isUpdated: isUpdated,
        scope: account.currentDisclosureScope()
      )
    } catch {
      dialogAPI.showToast(error.localizedDescription, tone: .error)
    }
  }

  private func runPrepareEnable() async {
    guard !preparingEnable && !account.busy else { return }
    preparingEnable = true
    defer { preparingEnable = false }
    do {
      let outcome = try await account.prepareEnableSync(consentAccepted: false)
      handlePrepareOutcome(outcome)
    } catch let coreError as CoreBridgeError where coreError.code == "consent_required" {
      await openDisclosureSheet(isUpdated: syncInfo?.hasStaleConsent == true)
    } catch let coreError as CoreBridgeError where coreError.code == "sign_in_required" {
      dialogAPI.showToast(AccountSyncErrorCatalog.message(for: "sign_in_required"), tone: .info)
    } catch let coreError as CoreBridgeError where coreError.code == "account_changed" {
      await account.load(forceRefreshSync: false, bypassCooldown: true)
      dialogAPI.showToast(AccountSyncErrorCatalog.message(for: "account_changed"), tone: .error)
    } catch ApplicationFailure.busy, is CancellationError {
      return
    } catch {
      dialogAPI.showToast(error.localizedDescription, tone: .error)
    }
  }

  private func handlePrepareOutcome(_ outcome: AccountSyncUseCase.PrepareEnableOutcome) {
    switch outcome {
    case .create(let observedRevision):
      passwordSheetContext = PasswordSheetContext(mode: .enable, observedRevision: observedRevision)
    case .unlock:
      passwordSheetContext = PasswordSheetContext(
        mode: .unlock,
        enableIfReady: syncInfo?.isEnabled != true
      )
    case .restoreReview:
      Task { await openRestorePreview() }
    case .ready:
      Task {
        if syncInfo?.isEnabled != true {
          do {
            try await account.setSyncEnabled(true)
            dialogAPI.showToast("已开启同步", tone: .success)
          } catch {
            dialogAPI.showToast(error.localizedDescription, tone: .error)
          }
        } else {
          dialogAPI.showToast("云同步已就绪", tone: .success)
        }
      }
    }
  }

  private func openRestoreOrPrepare() async {
    if e2ee?.isUnlocked != true {
      passwordSheetContext = PasswordSheetContext(mode: .unlock, enableIfReady: false)
      return
    }
    if e2ee?.remoteRevision == nil {
      await runPrepareEnable()
      return
    }
    await openRestorePreview()
  }

  private func retryFromErrorBanner() async {
    if account.flow != nil && !account.isPolling {
      account.resumeDeviceSignInPolling()
      return
    }
    if hasUsableSyncIdentity, syncInfo?.isConsentCurrent == true {
      if syncInfo?.isEnabled == true && e2ee?.isUnlocked == true {
        await runSyncNow()
      } else {
        await runPrepareEnable()
      }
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
      await openRestoreOrPrepare()
    } catch let coreError as CoreBridgeError where coreError.code == "unlock_required" {
      passwordSheetContext = PasswordSheetContext(mode: .unlock, enableIfReady: syncInfo?.isEnabled != true)
    } catch let coreError as CoreBridgeError where coreError.code == "consent_required" {
      await openDisclosureSheet(isUpdated: syncInfo?.hasStaleConsent == true)
    } catch let coreError as CoreBridgeError where coreError.code == "metadata_required" {
      await runPrepareEnable()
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
    } catch let coreError as CoreBridgeError where coreError.code == "unlock_required" {
      passwordSheetContext = PasswordSheetContext(mode: .unlock, enableIfReady: false)
    } catch let coreError as CoreBridgeError where coreError.code == "consent_required" {
      await openDisclosureSheet(isUpdated: syncInfo?.hasStaleConsent == true)
    } catch let coreError as CoreBridgeError where coreError.code == "metadata_required" {
      await runPrepareEnable()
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

// MARK: - V2 Sync Disclosure Sheet (Single Source of Truth from shared/sync-disclosure.json)

private struct SyncDisclosureSheet: View {
  let context: AccountSettingsScreen.DisclosureSheetContext
  @ObservedObject var account: AccountSyncUseCase
  let dialogAPI: DialogAPI
  let onPrepared: (AccountSyncUseCase.PrepareEnableOutcome) -> Void

  @State private var acknowledged = false
  @State private var submitting = false
  @State private var submitError: String?
  @Environment(\.dismiss) private var dismiss

  private var content: SyncDisclosurePayload.LocaleContent? {
    context.payload.localizedContent()
  }

  var body: some View {
    NavigationStack {
      Group {
        if let content {
          ScrollView {
            VStack(alignment: .leading, spacing: 14) {
              if context.isUpdated {
                Text(content.updatedDescription)
                  .font(.subheadline)
                  .foregroundStyle(.orange)
                  .fixedSize(horizontal: false, vertical: true)
              }

              Text(content.apiKeyNotice)
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(AppDesign.ink)
                .fixedSize(horizontal: false, vertical: true)

              Text(content.apiProviderUse)
                .font(.footnote)
                .foregroundStyle(AppDesign.inkSecondary)
                .fixedSize(horizontal: false, vertical: true)

              Text(content.intro)
                .font(.footnote)
                .foregroundStyle(AppDesign.inkSecondary)
                .fixedSize(horizontal: false, vertical: true)

              Text(context.payload.consentVersion)
                .font(.caption.monospaced())
                .foregroundStyle(AppDesign.inkTertiary)

              VStack(alignment: .leading, spacing: 10) {
                Text("移动端同步白名单")
                  .font(.subheadline.weight(.semibold))
                  .foregroundStyle(AppDesign.ink)
                Text(context.payload.whitelistedDocuments.map(AccountSyncDocumentLabels.title(for:)).joined(separator: "、"))
                  .font(.footnote)
                  .foregroundStyle(AppDesign.inkSecondary)
                  .fixedSize(horizontal: false, vertical: true)
              }
              .padding(12)
              .frame(maxWidth: .infinity, alignment: .leading)
              .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))

              ForEach(content.sections) { section in
                VStack(alignment: .leading, spacing: 4) {
                  Text(section.title)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(AppDesign.ink)
                  Text(section.body)
                    .font(.footnote)
                    .foregroundStyle(AppDesign.inkSecondary)
                    .fixedSize(horizontal: false, vertical: true)
                }
              }

              Text(content.draftBoundary)
                .font(.footnote)
                .foregroundStyle(AppDesign.inkSecondary)
                .fixedSize(horizontal: false, vertical: true)

              Text(context.isUpdated ? content.cancelHint : content.firstTimeCancelHint)
                .font(.footnote)
                .foregroundStyle(AppDesign.inkTertiary)
                .fixedSize(horizontal: false, vertical: true)

              Toggle(isOn: $acknowledged) {
                Text(context.isUpdated ? content.checkbox : content.firstTimeCheckbox)
                  .font(.footnote.weight(.medium))
                  .foregroundStyle(AppDesign.ink)
                  .fixedSize(horizontal: false, vertical: true)
              }
              .tint(AppDesign.accent)
              .padding(12)
              .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))

              if let submitError, !submitError.isEmpty {
                Text(submitError)
                  .font(.caption)
                  .foregroundStyle(AppDesign.danger)
                  .fixedSize(horizontal: false, vertical: true)
              }

              Button {
                Task { await confirmConsent() }
              } label: {
                HStack(spacing: 8) {
                  if submitting {
                    CompactRingSpinner(color: .white, size: 14)
                  }
                  Text(context.isUpdated ? content.confirm : content.firstTimeConfirm)
                    .font(.body.weight(.semibold))
                }
                .foregroundStyle(.white)
                .frame(maxWidth: .infinity)
                .frame(height: 48)
                .contentShape(Capsule())
                .liquidGlassProminent(tint: AppDesign.accent)
              }
              .buttonStyle(LiquidGlassPressButtonStyle())
              .disabled(!acknowledged || submitting)
              .opacity(acknowledged ? 1.0 : 0.45)
            }
            .padding(AppDesign.Space.page)
          }
        } else {
          VStack(spacing: 12) {
            Text("无法加载云同步告知内容，暂不能开启同步。")
              .font(.subheadline)
              .foregroundStyle(AppDesign.danger)
          }
          .padding(AppDesign.Space.page)
        }
      }
      .opaqueRouteSurface()
      .navigationTitle(content.map { context.isUpdated ? $0.updatedTitle : $0.firstTimeTitle } ?? "云同步告知")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button(content?.cancel ?? "暂不同意") { dismiss() }
            .disabled(submitting)
        }
      }
    }
    .sheetContentEntrance()
    .presentationDetents([.large])
    .liquidGlassSheetPresentation()
    .interactiveDismissDisabled(true)
  }

  private func confirmConsent() async {
    guard acknowledged && !submitting else { return }
    submitting = true
    submitError = nil
    defer { submitting = false }
    do {
      let outcome = try await account.prepareEnableSync(
        consentAccepted: true,
        consentVersion: context.payload.consentVersion,
        scope: context.scope
      )
      onPrepared(outcome)
      dismiss()
    } catch let coreError as CoreBridgeError where coreError.code == "sign_in_required" || coreError.code == "account_changed" {
      dialogAPI.showToast(coreError.localizedDescription, tone: .error)
      dismiss()
      if coreError.code == "account_changed" {
        await account.load(forceRefreshSync: false, bypassCooldown: true)
      }
    } catch {
      submitError = error.localizedDescription
    }
  }
}

// MARK: - E2EE Password Sheet (Enable / Unlock / Change)

private struct SyncPasswordSheet: View {
  let context: AccountSettingsScreen.PasswordSheetContext
  @ObservedObject var account: AccountSyncUseCase
  let dialogAPI: DialogAPI
  let onUnlockedNeedsRestore: (() -> Void)?
  let onNeedsStepTransition: ((String, String?) -> Void)?

  @State private var oldPassword = ""
  @State private var password = ""
  @State private var confirmPassword = ""
  @State private var rememberKey = false
  @State private var showPassword = false
  @State private var working = false
  @State private var submitError: String?
  @Environment(\.dismiss) private var dismiss

  private var mode: AccountSettingsScreen.PasswordSheetMode { context.mode }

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
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.90))
            .accessibilityLabel(showPassword ? "隐藏密码" : "显示密码")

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
          Toggle("在此设备上记住密钥", isOn: $rememberKey)
            .tint(AppDesign.accent)
        } header: {
          Text(mode == .unlock ? "同步密码" : "新同步密码（12–128 位，含大小写字母和数字）")
        } footer: {
          FieldMessageSlot(
            error: submitError,
            hint: mode == .unlock ? "请输入原有同步密码解锁并同步数据。关闭“记住密钥”时，重启后需再次输入。" : "关闭“记住密钥”时，重启后需重新输入同步密码解锁。"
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
    .interactiveDismissDisabled(true)
  }

  private func submit() async {
    working = true
    submitError = nil
    defer { working = false }
    do {
      switch mode {
      case .enable:
        try await account.enableEncryptedSync(
          password: password,
          passwordConfirmation: confirmPassword,
          rememberKey: rememberKey,
          consentAccepted: false,
          consentVersion: account.status?.sync.e2ee?.currentConsentVersion,
          observedRevision: context.observedRevision,
          expectedStep: "create"
        )
      case .unlock:
        try await account.unlockEncryptedSync(
          password: password,
          rememberKey: rememberKey,
          enableIfReady: context.enableIfReady
        )
      case .change:
        try await account.changeSyncPassword(
          oldPassword: oldPassword,
          newPassword: password,
          confirmation: confirmPassword,
          rememberKey: rememberKey
        )
      }
      if mode == .enable, let nextStep = account.status?.sync.e2ee?.nextStep, nextStep != "create" {
        onNeedsStepTransition?(nextStep, account.status?.sync.e2ee?.remoteRevision)
        dismiss()
        return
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
  @State private var token = ""
  @State private var showToken = false
  let isCustomServerConfigured: Bool
  @ObservedObject var account: AccountSyncUseCase
  let dialogAPI: DialogAPI
  @State private var saving = false
  @State private var submitError: String?
  @Environment(\.dismiss) private var dismiss

  init(
    initialOrigin: String,
    isCustomServerConfigured: Bool,
    account: AccountSyncUseCase,
    dialogAPI: DialogAPI
  ) {
    _origin = State(initialValue: initialOrigin)
    self.isCustomServerConfigured = isCustomServerConfigured
    self.account = account
    self.dialogAPI = dialogAPI
  }

  private var trimmedOrigin: String {
    origin.trimmingCharacters(in: .whitespacesAndNewlines)
  }

  private var trimmedToken: String {
    token.trimmingCharacters(in: .whitespacesAndNewlines)
  }

  var body: some View {
    NavigationStack {
      Form {
        Section {
          TextField("https://sync.example.com", text: $origin)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .keyboardType(.URL)
          HStack(spacing: 8) {
            Group {
              if showToken {
                TextField("自建同步访问 Token", text: $token)
              } else {
                SecureField("自建同步访问 Token", text: $token)
              }
            }
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .privacySensitive()

            Button {
              AppHaptics.selection()
              showToken.toggle()
            } label: {
              KubaiLineIcon(showToken ? .eye : .eyeSlash, size: 17, strokeWidth: 1.85)
                .foregroundStyle(AppDesign.inkSecondary)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.90))
            .accessibilityLabel(showToken ? "隐藏 Token" : "显示 Token")
          }
        } header: {
          Text("自建同步服务器")
        } footer: {
          FieldMessageSlot(
            error: submitError,
            hint: "自建服务器 Token 仅保存在本机应用钥匙串中，与 GitHub 风格市场账户完全独立。"
          )
        }
        .listRowBackground(AppDesign.surface)

        if isCustomServerConfigured {
          Section {
            Button("恢复官方同步服务器", role: .destructive) {
              Task {
                saving = true
                submitError = nil
                defer { saving = false }
                do {
                  try await account.setSyncServerOrigin("", token: "", connect: false)
                  dialogAPI.showToast("已恢复官方同步服务器", tone: .info)
                  dismiss()
                } catch {
                  submitError = error.localizedDescription
                }
              }
            }
            .disabled(saving)
          }
          .listRowBackground(AppDesign.surface)
        }
      }
      .opaqueRouteSurface()
      .navigationTitle("同步服务器")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { dismiss() }
            .disabled(saving)
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("保存并连接") {
            Task {
              saving = true
              submitError = nil
              defer { saving = false }
              do {
                try await account.setSyncServerOrigin(trimmedOrigin, token: trimmedToken, connect: true)
                dialogAPI.showToast("已连接自定义同步服务器", tone: .success)
                dismiss()
              } catch {
                submitError = error.localizedDescription
              }
            }
          }
          .disabled(saving || trimmedOrigin.isEmpty || trimmedToken.isEmpty)
        }
      }
    }
    .sheetContentEntrance()
    .presentationDetents([.medium, .large])
    .liquidGlassSheetPresentation()
    .interactiveDismissDisabled(true)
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
                Text(AccountSyncDocumentLabels.title(for: item.key))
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
                Text("\(AccountSyncDocumentLabels.title(for: item.kind)) · \(conflictItemTitle(item))")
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
    .interactiveDismissDisabled(true)
  }

  private func conflictItemTitle(_ item: SyncConflictItem) -> String {
    let parts = [item.localLabel, item.cloudLabel].compactMap { label -> String? in
      guard let label, !label.isEmpty else { return nil }
      return label
    }
    if parts.isEmpty {
      return item.id
    }
    return parts.joined(separator: " / ")
  }
}

// MARK: - External Object-Store Config / Unlock / Conflict Sheets (Non-Dismissible Important Modals)

private struct ExternalSyncConfigSheet: View {
  @ObservedObject var account: AccountSyncUseCase
  let dialogAPI: DialogAPI
  let onNeedsConflictReview: (ExternalSyncStatus) -> Void

  @State private var provider: ExternalSyncProvider = .webDav
  @State private var endpoint = ""
  @State private var username = ""
  @State private var secret = ""
  @State private var region = ""
  @State private var branch = "main"
  @State private var sessionToken = ""
  @State private var password = ""
  @State private var confirmPassword = ""
  @State private var rememberKey = false
  @State private var consentAccepted = false
  @State private var showSecret = false
  @State private var showPassword = false
  @State private var submitting = false
  @State private var submitError: String?
  @Environment(\.dismiss) private var dismiss

  private var trimmedEndpoint: String {
    endpoint.trimmingCharacters(in: .whitespacesAndNewlines)
  }

  private var trimmedBranch: String {
    branch.trimmingCharacters(in: .whitespacesAndNewlines)
  }

  private var trimmedRegion: String {
    region.trimmingCharacters(in: .whitespacesAndNewlines)
  }

  private var trimmedSessionToken: String {
    sessionToken.trimmingCharacters(in: .whitespacesAndNewlines)
  }

  private var canSubmit: Bool {
    guard !submitting, consentAccepted else { return false }
    guard !trimmedEndpoint.isEmpty, !secret.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
      return false
    }
    return SyncPasswordPolicy.meetsBasicRequirements(password) && password == confirmPassword
  }

  private var whitelistSummary: String {
    AccountStatus.mobileWhitelistDocuments
      .map(AccountSyncDocumentLabels.title(for:))
      .joined(separator: "、")
  }

  var body: some View {
    NavigationStack {
      Form {
        Section {
          Picker("存储服务", selection: $provider) {
            ForEach(ExternalSyncProvider.allCases) { item in
              Text(item.displayTitle).tag(item)
            }
          }
          .pickerStyle(.menu)
        } footer: {
          Text(provider.configurationHint)
            .font(.caption)
            .foregroundStyle(AppDesign.inkSecondary)
        }
        .listRowBackground(AppDesign.surface)

        Section {
          TextField(provider.endpointPlaceholder, text: $endpoint)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .keyboardType(provider == .gitHub ? .asciiCapable : .URL)
            .accessibilityLabel(provider.endpointLabel)

          if let usernameLabel = provider.usernameLabel {
            TextField(usernameLabel, text: $username)
              .textInputAutocapitalization(.never)
              .autocorrectionDisabled()
              .keyboardType(.asciiCapable)
          }

          HStack(spacing: 8) {
            Group {
              if showSecret {
                TextField(provider.secretLabel, text: $secret)
              } else {
                SecureField(provider.secretLabel, text: $secret)
              }
            }
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .keyboardType(.asciiCapable)
            .privacySensitive()

            Button {
              AppHaptics.selection()
              showSecret.toggle()
            } label: {
              KubaiLineIcon(showSecret ? .eye : .eyeSlash, size: 17, strokeWidth: 1.85)
                .foregroundStyle(AppDesign.inkSecondary)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.90))
            .accessibilityLabel(showSecret ? "隐藏凭据" : "显示凭据")
          }

          if provider == .s3 {
            TextField("区域（例如 us-east-1）", text: $region)
              .textInputAutocapitalization(.never)
              .autocorrectionDisabled()
              .keyboardType(.asciiCapable)
            SecureField("Session Token（可选）", text: $sessionToken)
              .textInputAutocapitalization(.never)
              .autocorrectionDisabled()
              .keyboardType(.asciiCapable)
              .privacySensitive()
          }

          if provider == .gitHub {
            TextField("分支（例如 main）", text: $branch)
              .textInputAutocapitalization(.never)
              .autocorrectionDisabled()
              .keyboardType(.asciiCapable)
          }
        } header: {
          Text("目标与凭据")
        }
        .listRowBackground(AppDesign.surface)

        Section {
          HStack(spacing: 8) {
            Group {
              if showPassword {
                TextField("独立同步密码", text: $password)
              } else {
                SecureField("独立同步密码", text: $password)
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
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.90))
            .accessibilityLabel(showPassword ? "隐藏密码" : "显示密码")
          }

          Group {
            if showPassword {
              TextField("再次输入独立同步密码", text: $confirmPassword)
            } else {
              SecureField("再次输入独立同步密码", text: $confirmPassword)
            }
          }
          .textInputAutocapitalization(.never)
          .autocorrectionDisabled()
          .privacySensitive()

          Toggle("在此设备上记住密钥", isOn: $rememberKey)
            .tint(AppDesign.accent)
        } header: {
          Text("独立加密口令（12–128 位，含大小写字母和数字）")
        } footer: {
          Text("口令仅交给共享核心加密使用，不会写入普通偏好、日志或键盘扩展。")
            .font(.caption)
            .foregroundStyle(AppDesign.inkSecondary)
        }
        .listRowBackground(AppDesign.surface)

        Section {
          Text(
            String(
              format: NSLocalizedString("同步范围（客户端端到端加密）：%@。不包含录音文件、外观与键盘设置、同步口令及登录凭据。", comment: ""),
              whitelistSummary
            )
          )
            .font(.caption)
            .foregroundStyle(AppDesign.inkSecondary)
            .fixedSize(horizontal: false, vertical: true)

          Toggle(isOn: $consentAccepted) {
            Text("我已阅读并同意将上述八类数据加密同步至所选外部存储目标。")
              .font(.footnote.weight(.medium))
              .foregroundStyle(AppDesign.ink)
              .fixedSize(horizontal: false, vertical: true)
          }
          .tint(AppDesign.accent)
        } footer: {
          FieldMessageSlot(error: submitError, lines: 2)
        }
        .listRowBackground(AppDesign.surface)
      }
      .opaqueRouteSurface()
      .navigationTitle("配置外部存储同步")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") {
            clearSensitiveFields()
            dismiss()
          }
          .disabled(submitting)
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("连接并同步") {
            Task { await submit() }
          }
          .disabled(!canSubmit)
        }
      }
    }
    .onChange(of: provider) { next in
      endpoint = ""
      username = ""
      secret = ""
      region = ""
      branch = next == .gitHub ? "main" : ""
      sessionToken = ""
      submitError = nil
    }
    .onDisappear {
      clearSensitiveFields()
    }
    .sheetContentEntrance()
    .presentationDetents([.large])
    .liquidGlassSheetPresentation()
    .interactiveDismissDisabled(true)
  }

  private func clearSensitiveFields() {
    username = ""
    secret = ""
    sessionToken = ""
    password = ""
    confirmPassword = ""
  }

  private func submit() async {
    guard canSubmit else { return }
    let config = ExternalSyncConfig(
      provider: provider,
      endpoint: trimmedEndpoint,
      username: provider == .webDav || provider == .s3 ? username.trimmingCharacters(in: .whitespacesAndNewlines) : "",
      secret: secret,
      region: provider == .s3 ? trimmedRegion : "",
      branch: provider == .gitHub ? trimmedBranch : "",
      sessionToken: provider == .s3 ? trimmedSessionToken : ""
    )
    if let validationError = config.validationErrorMessage() {
      submitError = validationError
      return
    }
    submitting = true
    submitError = nil
    defer { submitting = false }
    do {
      let updated = try await account.configureExternalSync(
        config: config,
        password: password,
        passwordConfirmation: confirmPassword,
        remember: rememberKey,
        consent: consentAccepted
      )
      clearSensitiveFields()
      if updated.needsReview {
        onNeedsConflictReview(updated)
      } else {
        dialogAPI.showToast("已连接外部存储目标", tone: .success)
      }
      dismiss()
    } catch {
      submitError = error.localizedDescription
    }
  }
}

private struct ExternalSyncUnlockSheet: View {
  let provider: ExternalSyncProvider?
  @ObservedObject var account: AccountSyncUseCase
  let dialogAPI: DialogAPI
  let onNeedsConflictReview: (ExternalSyncStatus) -> Void

  @State private var password = ""
  @State private var rememberKey = false
  @State private var showPassword = false
  @State private var submitting = false
  @State private var submitError: String?
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    NavigationStack {
      Form {
        Section {
          HStack(spacing: 8) {
            Group {
              if showPassword {
                TextField("独立同步密码", text: $password)
              } else {
                SecureField("独立同步密码", text: $password)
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
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.90))
            .accessibilityLabel(showPassword ? "隐藏密码" : "显示密码")
          }

          Toggle("在此设备上记住密钥", isOn: $rememberKey)
            .tint(AppDesign.accent)
        } header: {
          Text(provider?.displayTitle ?? NSLocalizedString("外部存储加密同步", comment: ""))
        } footer: {
          FieldMessageSlot(error: submitError, lines: 2)
        }
        .listRowBackground(AppDesign.surface)
      }
      .opaqueRouteSurface()
      .navigationTitle("解锁外部同步")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") {
            password = ""
            dismiss()
          }
          .disabled(submitting)
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("解锁") {
            Task { await submit() }
          }
          .disabled(submitting || password.isEmpty)
        }
      }
    }
    .onDisappear {
      password = ""
    }
    .sheetContentEntrance()
    .presentationDetents([.medium])
    .liquidGlassSheetPresentation()
    .interactiveDismissDisabled(true)
  }

  private func submit() async {
    guard !submitting, !password.isEmpty else { return }
    submitting = true
    submitError = nil
    defer { submitting = false }
    do {
      let updated = try await account.unlockExternalSync(password: password, remember: rememberKey)
      password = ""
      if updated.needsReview {
        onNeedsConflictReview(updated)
      } else {
        dialogAPI.showToast("已解锁外部同步", tone: .success)
      }
      dismiss()
    } catch {
      submitError = error.localizedDescription
    }
  }
}

private struct ExternalSyncConflictSheet: View {
  let context: AccountSettingsScreen.ExternalConflictContext
  let provider: ExternalSyncProvider?
  @ObservedObject var account: AccountSyncUseCase
  let dialogAPI: DialogAPI

  private static let pageSize = 10

  @State private var itemChoices: [String: ExternalSyncChoice] = [:]
  @State private var legacyChoice: ExternalSyncChoice?
  @State private var acknowledged = false
  @State private var page = 0
  @State private var isStale = false
  @State private var applying = false
  @State private var resolved = false
  @State private var submitError: String?
  @Environment(\.dismiss) private var dismiss

  private var hasConflicts: Bool { !context.conflicts.isEmpty }
  private var totalPages: Int { max(1, (context.conflicts.count + Self.pageSize - 1) / Self.pageSize) }
  private var clampedPage: Int { min(max(0, page), totalPages - 1) }
  private var interactive: Bool { !applying && !isStale }

  private var counts: (selected: Int, local: Int, remote: Int) {
    ExternalSyncConflictLabels.choiceCounts(conflicts: context.conflicts, choices: itemChoices)
  }

  private var allItemsSelected: Bool {
    hasConflicts
      && ExternalSyncConflictLabels.validateChoices(
        conflicts: context.conflicts,
        choices: itemChoices
      ) == nil
  }

  private var canSubmit: Bool {
    guard interactive, acknowledged else { return false }
    if hasConflicts {
      return allItemsSelected
    }
    return legacyChoice != nil
  }

  private var pageIndices: [Int] {
    let start = clampedPage * Self.pageSize
    let end = min(context.conflicts.count, start + Self.pageSize)
    guard start < end else { return [] }
    return Array(start..<end)
  }

  var body: some View {
    NavigationStack {
      ScrollView {
        VStack(alignment: .leading, spacing: 12) {
          Text(
            hasConflicts
              ? String(
                format: NSLocalizedString("检测到 %lld 项冲突，请为每一项选择保留本机或使用云端。可先批量填充再逐项调整，非冲突数据会正常保留。", comment: ""),
                Int64(context.conflicts.count)
              )
              : NSLocalizedString("未检测到具体条目冲突。当前为首次确认，仅合并无冲突内容；请选择偏好侧并勾选确认后继续。", comment: "")
          )
          .font(.footnote)
          .foregroundStyle(AppDesign.inkSecondary)
          .fixedSize(horizontal: false, vertical: true)

          if let rev = context.revision, !rev.isEmpty {
            HStack {
              Text(provider?.displayTitle ?? NSLocalizedString("外部存储加密同步", comment: ""))
                .font(.caption.weight(.medium))
                .foregroundStyle(AppDesign.inkSecondary)
              Spacer()
              Text(NSLocalizedString("远端版本", comment: ""))
                .font(.caption)
                .foregroundStyle(AppDesign.inkSecondary)
              Text(rev)
                .font(.caption.monospaced())
                .foregroundStyle(AppDesign.inkTertiary)
                .lineLimit(1)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
          } else {
            Text(provider?.displayTitle ?? NSLocalizedString("外部存储加密同步", comment: ""))
              .font(.caption.weight(.medium))
              .foregroundStyle(AppDesign.inkSecondary)
          }

          if hasConflicts {
            let summaryCounts = counts
            VStack(alignment: .leading, spacing: 4) {
              Text(
                String(
                  format: NSLocalizedString("已选 %lld / %lld · 本机 %lld · 云端 %lld", comment: ""),
                  Int64(summaryCounts.selected),
                  Int64(context.conflicts.count),
                  Int64(summaryCounts.local),
                  Int64(summaryCounts.remote)
                )
              )
              .font(.subheadline.weight(.semibold).monospacedDigit())
              .foregroundStyle(AppDesign.ink)
              .frame(minHeight: 20, alignment: .leading)

              Text(
                allItemsSelected
                  ? NSLocalizedString("已全部选择，勾选下方确认框即可应用。", comment: "")
                  : NSLocalizedString("请先为每一项冲突选择保留本机或使用云端，再勾选确认。", comment: "")
              )
              .font(.caption)
              .foregroundStyle(allItemsSelected ? AppDesign.inkSecondary : AppDesign.inkTertiary)
              .fixedSize(horizontal: false, vertical: true)
              .frame(minHeight: 18, alignment: .leading)
            }

            ViewThatFits(in: .horizontal) {
              HStack(spacing: 8) {
                bulkFillButton(title: NSLocalizedString("全部设为本机", comment: ""), side: .local)
                bulkFillButton(title: NSLocalizedString("全部设为云端", comment: ""), side: .remote)
              }
              VStack(spacing: 8) {
                bulkFillButton(title: NSLocalizedString("全部设为本机", comment: ""), side: .local)
                bulkFillButton(title: NSLocalizedString("全部设为云端", comment: ""), side: .remote)
              }
            }

            ForEach(pageIndices, id: \.self) { index in
              let item = context.conflicts[index]
              conflictCard(item: item, ordinal: index + 1)
            }

            if totalPages > 1 {
              HStack(spacing: 12) {
                pageButton(
                  title: NSLocalizedString("上一页", comment: ""),
                  targetPage: clampedPage - 1,
                  enabled: interactive && clampedPage > 0
                )
                Spacer()
                Text("\(clampedPage + 1) / \(totalPages)")
                  .font(.subheadline.monospacedDigit())
                  .foregroundStyle(AppDesign.ink)
                  .frame(minWidth: 52, alignment: .center)
                Spacer()
                pageButton(
                  title: NSLocalizedString("下一页", comment: ""),
                  targetPage: clampedPage + 1,
                  enabled: interactive && clampedPage + 1 < totalPages
                )
              }
              .padding(.top, 4)
            }
          } else {
            HStack(spacing: 8) {
              sideOptionButton(
                title: NSLocalizedString("保留本机", comment: ""),
                selected: legacyChoice == .local,
                enabled: interactive
              ) {
                legacyChoice = .local
                acknowledged = false
              }
              sideOptionButton(
                title: NSLocalizedString("使用云端", comment: ""),
                selected: legacyChoice == .remote,
                enabled: interactive
              ) {
                legacyChoice = .remote
                acknowledged = false
              }
            }
          }

          Toggle(isOn: $acknowledged) {
            Text(
              hasConflicts
                ? NSLocalizedString("我已核对上方每一项冲突的选择，了解非冲突数据会正常保留。", comment: "")
                : NSLocalizedString("我已了解当前无冲突，仅合并无冲突内容并保留双方其他数据。", comment: "")
            )
            .font(.footnote.weight(.medium))
            .foregroundStyle(AppDesign.ink)
            .fixedSize(horizontal: false, vertical: true)
          }
          .tint(AppDesign.accent)
          .disabled(!interactive)
          .padding(12)
          .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))

          FieldMessageSlot(error: submitError, lines: 2)
        }
        .padding(AppDesign.Space.page)
      }
      .opaqueRouteSurface()
      .navigationTitle("审阅外部同步冲突")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { dismiss() }
            .disabled(applying)
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("确认选择") {
            Task { await submit() }
          }
          .disabled(!canSubmit)
        }
      }
    }
    .onAppear {
      if hasConflicts && !ExternalSyncConflictLabels.conflictsAreValid(context.conflicts) {
        markStaleAndClear()
      } else {
        checkForStaleness(status: account.externalStatus)
      }
    }
    .onChange(of: account.externalStatus) { next in
      checkForStaleness(status: next)
    }
    .sheetContentEntrance()
    .presentationDetents(hasConflicts ? [.large] : [.medium, .large])
    .liquidGlassSheetPresentation()
    .interactiveDismissDisabled(true)
  }

  private func bulkFillButton(title: String, side: ExternalSyncChoice) -> some View {
    Button {
      AppHaptics.selection()
      guard interactive, hasConflicts else { return }
      guard ExternalSyncConflictLabels.conflictsAreValid(context.conflicts) else {
        markStaleAndClear()
        return
      }
      itemChoices = Dictionary(uniqueKeysWithValues: context.conflicts.map { ($0.id, side) })
      acknowledged = false
    } label: {
      Text(title)
        .font(.subheadline.weight(.medium))
        .foregroundStyle(AppDesign.ink)
        .lineLimit(2)
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity, minHeight: 40)
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay(
          RoundedRectangle(cornerRadius: 10, style: .continuous)
            .stroke(AppDesign.cardBorder, lineWidth: 1)
        )
    }
    .buttonStyle(LiquidGlassPressButtonStyle())
    .disabled(!interactive)
    .opacity(interactive ? 1.0 : 0.45)
  }

  private func conflictCard(item: ExternalSyncConflict, ordinal: Int) -> some View {
    let selected = itemChoices[item.id]
    let category = ExternalSyncConflictLabels.categoryTitle(for: item.kind)
    return VStack(alignment: .leading, spacing: 8) {
      HStack(alignment: .top, spacing: 8) {
        Text(
          String(
            format: NSLocalizedString("冲突 %lld · %@", comment: ""),
            Int64(ordinal),
            category
          )
        )
        .font(.subheadline.weight(.semibold))
        .foregroundStyle(AppDesign.ink)
        .frame(maxWidth: .infinity, alignment: .leading)

        if item.sensitive {
          Text(NSLocalizedString("敏感项", comment: ""))
            .font(.caption2.weight(.semibold))
            .foregroundStyle(AppDesign.danger)
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background(
              AppDesign.danger.opacity(0.10),
              in: RoundedRectangle(cornerRadius: 6, style: .continuous)
            )
        }
      }

      Text(ExternalSyncConflictLabels.reasonTitle(for: item.reason))
        .font(.caption)
        .foregroundStyle(AppDesign.inkSecondary)
        .fixedSize(horizontal: false, vertical: true)

      if item.sensitive {
        VStack(alignment: .leading, spacing: 2) {
          Text(NSLocalizedString("日期/时间未知", comment: ""))
            .font(.caption)
            .foregroundStyle(AppDesign.inkTertiary)
          Text(NSLocalizedString("敏感项风险提示：不展示值、ID 或密钥，日期/时间已隐藏；请谨慎选择保留本机或使用云端。", comment: ""))
            .font(.caption)
            .foregroundStyle(AppDesign.danger)
            .fixedSize(horizontal: false, vertical: true)
        }
      } else {
        VStack(alignment: .leading, spacing: 2) {
          Text(ExternalSyncConflictLabels.displayTimeText(for: item, side: .local))
            .font(.caption.monospacedDigit())
            .foregroundStyle(AppDesign.inkTertiary)
          Text(ExternalSyncConflictLabels.displayTimeText(for: item, side: .remote))
            .font(.caption.monospacedDigit())
            .foregroundStyle(AppDesign.inkTertiary)
        }
      }

      HStack(spacing: 8) {
        sideOptionButton(
          title: NSLocalizedString("保留本机", comment: ""),
          selected: selected == .local,
          enabled: interactive
        ) {
          itemChoices[item.id] = .local
          acknowledged = false
        }
        sideOptionButton(
          title: NSLocalizedString("使用云端", comment: ""),
          selected: selected == .remote,
          enabled: interactive
        ) {
          itemChoices[item.id] = .remote
          acknowledged = false
        }
      }
    }
    .padding(12)
    .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
  }

  private func sideOptionButton(
    title: String,
    selected: Bool,
    enabled: Bool,
    action: @escaping () -> Void
  ) -> some View {
    Button {
      AppHaptics.selection()
      guard enabled else { return }
      action()
    } label: {
      HStack(spacing: 6) {
        KubaiLineIcon(selected ? .checkCircle : .check, size: 14, strokeWidth: 1.9)
          .foregroundStyle(selected ? AppDesign.accent : AppDesign.inkTertiary)
          .opacity(selected ? 1.0 : 0.35)
        Text(title)
          .font(.subheadline.weight(.medium))
          .foregroundStyle(selected ? AppDesign.ink : AppDesign.inkSecondary)
          .lineLimit(2)
          .multilineTextAlignment(.center)
      }
      .frame(maxWidth: .infinity, minHeight: 44)
      .padding(.horizontal, 10)
      .background(
        selected ? AppDesign.accentSoft : AppDesign.surfaceSecondary,
        in: RoundedRectangle(cornerRadius: 10, style: .continuous)
      )
      .overlay(
        RoundedRectangle(cornerRadius: 10, style: .continuous)
          .stroke(selected ? AppDesign.accent : AppDesign.cardBorder, lineWidth: 1)
      )
    }
    .buttonStyle(LiquidGlassPressButtonStyle())
    .disabled(!enabled)
    .opacity(enabled ? 1.0 : 0.45)
  }

  private func pageButton(title: String, targetPage: Int, enabled: Bool) -> some View {
    Button {
      AppHaptics.selection()
      guard enabled else { return }
      page = min(max(0, targetPage), totalPages - 1)
    } label: {
      Text(title)
        .font(.subheadline.weight(.medium))
        .foregroundStyle(AppDesign.ink)
        .frame(minWidth: 72, minHeight: 36)
        .padding(.horizontal, 10)
        .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay(
          RoundedRectangle(cornerRadius: 10, style: .continuous)
            .stroke(AppDesign.cardBorder, lineWidth: 1)
        )
    }
    .buttonStyle(LiquidGlassPressButtonStyle())
    .disabled(!enabled)
    .opacity(enabled ? 1.0 : 0.35)
  }

  private func checkForStaleness(status: ExternalSyncStatus?) {
    guard !applying && !resolved else { return }
    if ExternalSyncConflictLabels.hasStaleReview(
      current: status,
      review: context.review,
      conflicts: context.conflicts
    ) {
      markStaleAndClear()
    }
  }

  private func markStaleAndClear() {
    itemChoices.removeAll()
    legacyChoice = nil
    acknowledged = false
    page = 0
    isStale = true
    submitError = NSLocalizedString("复核已过期或冲突列表已变化，已清空先前选择；请取消后重新打开审阅。", comment: "")
  }

  private func submit() async {
    guard canSubmit else { return }
    if ExternalSyncConflictLabels.hasStaleReview(
      current: account.externalStatus,
      review: context.review,
      conflicts: context.conflicts
    ) {
      markStaleAndClear()
      return
    }
    applying = true
    submitError = nil
    defer { applying = false }
    do {
      if hasConflicts {
        _ = try await account.resolveExternalConflictItems(
          review: context.review,
          choices: itemChoices
        )
      } else if let legacyChoice {
        _ = try await account.resolveExternalConflict(
          review: context.review,
          choice: legacyChoice
        )
      }
      resolved = true
      dialogAPI.showToast("冲突已处理", tone: .success)
      dismiss()
    } catch let coreError as CoreBridgeError where coreError.code == "stale_review" || coreError.code == "unlock_required" {
      markStaleAndClear()
      if coreError.code == "unlock_required" {
        submitError = coreError.localizedDescription
      }
    } catch {
      submitError = error.localizedDescription
      if !resolved && ExternalSyncConflictLabels.hasStaleReview(
        current: account.externalStatus,
        review: context.review,
        conflicts: context.conflicts
      ) {
        markStaleAndClear()
      }
    }
  }
}
