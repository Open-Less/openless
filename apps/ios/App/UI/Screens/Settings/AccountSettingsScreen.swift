import SwiftUI

struct AccountSettingsScreen: View {
  @ObservedObject var account: AccountSyncUseCase
  let dialogAPI: DialogAPI

  enum LocalRecoveryConfirmMode: Identifiable, Hashable {
    case quarantine
    case acceptLocal(String)
    var id: Self { self }
  }

  @State private var recoveryConfirmMode: LocalRecoveryConfirmMode?
  @State private var runningLocalRecovery = false
  @State private var sheet: VaultSheet?
  @State private var confirmDisconnect = false
  @State private var confirmLogout = false
  @Environment(\.openURL) private var openURL
  private var sync: SyncStatus { account.sync }

  var body: some View {
    Form {
      if shouldShowLocalRecoverySection { localRecoverySection }
      identity
      Section {
        LabeledContent("同步状态", value: sync.summary)
        if sync.mode != .disabled {
          Text(sync.mode == .official ? "官方 WebDAV" : "自建 WebDAV")
          if let time = sync.lastSyncedAt {
            LabeledContent("上次同步") { Text(Date(timeIntervalSince1970: Double(time) / 1000), style: .relative) }
          }
          LabeledContent("待同步", value: String(sync.pendingChanges))
          LabeledContent("待处理冲突", value: String(sync.conflictCount))
        }
        if let warning = sync.warningCode {
          Text(AccountSyncErrorCatalog.message(for: warning)).foregroundStyle(.orange)
        }
        if let message = account.error ?? sync.errorCode.map(AccountSyncErrorCatalog.message) {
          Text(message).foregroundStyle(.red)
        }
        if account.busy || sync.state == .syncing {
          ProgressView()
          Button("取消同步") { Task { await account.cancelSync() } }
        }
      } header: { Text("端到端加密云同步") }
      Group {
        if sync.mode == .official && sync.errorCode == "sign_in_required" {
          if account.status?.signedIn == true {
            Button("续期官方同步会话") { Task { try? await account.perform(.official) } }
          } else if account.flow == nil {
            Button("登录 GitHub") {
              Task {
                try? await account.startDeviceSignIn()
                if let flow = account.flow, let url = URL(string: flow.verificationUri) { openURL(url) }
              }
            }
          }
        }
        if sync.warningCode == "cleanup_pending" {
          Button("重试断开同步") { Task { try? await account.perform(.disconnect) } }
        } else if sync.mode == .disabled && sync.state != .needsRecovery {
          setup
        } else if sync.state == .locked {
          Section { Button("解锁同步库") { sheet = .unlock } }
        } else if sync.state != .needsRecovery && sync.state != .revoked {
          if sync.joined { management } else { access }
        }
      }
      .disabled(account.busy || localSyncFenced || account.localRecoveryReport == nil)
      if sync.mode != .disabled {
        Section {
          Button("断开同步", role: .destructive) { confirmDisconnect = true }
            .disabled(account.busy || localSyncFenced)
        } footer: { Text("保留本机资料、云端同步库和市场登录。重新加入需要可信设备或恢复词。") }
      }
    }
    .navigationTitle("账户与同步")
    .navigationBarTitleDisplayMode(.inline)
    .task {
      await account.refreshLocalRecoveryReport()
      await account.load()
    }
    .onDisappear { if sheet == nil { account.cancelDeviceSignIn() } }
    .sheet(item: $sheet) { page in VaultAccessSheet(account: account, page: page) }
    .sheet(item: $recoveryConfirmMode) { mode in
      LocalRecoveryConfirmSheet(mode: mode, report: account.localRecoveryReport, account: account, dialogAPI: dialogAPI) {
        Task { await account.load() }
      }
    }
    .confirmationDialog("断开同步？", isPresented: $confirmDisconnect, titleVisibility: .visible) {
      Button("断开同步", role: .destructive) {
        Task { try? await account.perform(.disconnect) }
      }
    }
    .confirmationDialog("退出 GitHub？", isPresented: $confirmLogout, titleVisibility: .visible) {
      Button("退出 GitHub", role: .destructive) { Task { try? await account.signOut() } }
    }
  }

  private var identity: some View {
    Section {
      HStack {
        GitHubAvatarView(status: account.status)
        Text(account.status?.profileLogin ?? "GitHub")
        Spacer()
        if account.status?.signedIn == true {
          Button("退出 GitHub") { confirmLogout = true }
        } else if account.flow == nil {
          Button("登录 GitHub") {
            Task {
              try? await account.startDeviceSignIn()
              if let flow = account.flow, let url = URL(string: flow.verificationUri) { openURL(url) }
            }
          }
        }
      }.disabled(account.busy)
      if let flow = account.flow {
        Text(flow.userCode).font(.title2.monospaced()).textSelection(.enabled)
        if let url = URL(string: flow.verificationUri) { Link("打开 GitHub 验证页面", destination: url) }
        Button("取消登录", role: .cancel) { account.cancelDeviceSignIn() }
      }
    } footer: { Text("官方同步和风格市场使用 GitHub 登录。自建 WebDAV 无需登录。") }
  }

  private var setup: some View {
    Section {
      Button("使用官方 WebDAV") {
        Task { try? await account.perform(.official) }
      }.disabled(account.status?.signedIn != true)
      Button("使用自建 WebDAV") { sheet = .custom }
    } footer: { Text("默认仅同步词典、预设、纠错和风格。录音、模型、设备路径和 GitHub 令牌不会上传。") }
  }

  private var access: some View {
    Section {
      if sync.deviceId == nil {
        Button("创建同步库") { sheet = .create }
      }
      Button("与可信设备配对") { sheet = .pair }
      if sync.deviceId != nil {
        Button("用签名回执加入") { sheet = .enroll }
        if sync.state == .error {
          Button("重试同步") { Task { try? await account.perform(.retry) } }
        }
      }
      Button("使用恢复词恢复") { sheet = .recover }
    }
  }

  @ViewBuilder private var management: some View {
    Section {
      if sync.state == .error {
        Button("重试同步") { Task { try? await account.perform(.retry) } }
      }
      if sync.conflictCount > 0 { Button("逐项处理冲突") { sheet = .conflicts } }
      Button("同步内容") { sheet = .scopes }
      Button("设备与密钥") { sheet = .devices }
      Button("批准新设备") { sheet = .approve }
      Button("更改本机口令") { sheet = .passphrase }
      Button("锁定同步库") { Task { try? await account.perform(.lock) } }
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
    .disabled(account.busy || runningLocalRecovery)
  }

}
