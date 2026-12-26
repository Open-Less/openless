import SwiftUI
import UIKit

struct ExternalSyncConfigSheet: View {
  enum Mode: Identifiable, Equatable {
    case initial
    case updateCredentials(ExternalSyncProvider)

    var id: String {
      switch self {
      case .initial: "initial"
      case .updateCredentials(let provider): "update-\(provider.rawValue)"
      }
    }
  }

  let mode: Mode
  @ObservedObject var account: AccountSyncUseCase
  let dialogAPI: DialogAPI
  let onNeedsConflictReview: (ExternalSyncStatus) -> Void

  @State private var provider: ExternalSyncProvider
  @State private var endpoint = ""
  @State private var username = ""
  @State private var secret = ""
  @State private var region = ""
  @State private var branch: String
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

  init(
    mode: Mode = .initial,
    account: AccountSyncUseCase,
    dialogAPI: DialogAPI,
    onNeedsConflictReview: @escaping (ExternalSyncStatus) -> Void
  ) {
    self.mode = mode
    self.account = account
    self.dialogAPI = dialogAPI
    self.onNeedsConflictReview = onNeedsConflictReview
    switch mode {
    case .initial:
      _provider = State(initialValue: .webDav)
      _branch = State(initialValue: "main")
    case .updateCredentials(let lockedProvider):
      _provider = State(initialValue: lockedProvider)
      _branch = State(initialValue: "")
    }
  }

  private var isUpdatingCredentials: Bool {
    if case .updateCredentials = mode { return true }
    return false
  }

  private var externalBusyOrPausing: Bool {
    account.externalBusy || account.externalPausePending || account.externalStatus?.busy == true
  }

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
    guard !submitting, !externalBusyOrPausing, consentAccepted else { return false }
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
          if isUpdatingCredentials {
            HStack {
              Text("存储服务")
                .foregroundStyle(AppDesign.ink)
              Spacer()
              Text(provider.displayTitle)
                .foregroundStyle(AppDesign.inkSecondary)
            }
          } else {
            Picker("存储服务", selection: $provider) {
              ForEach(ExternalSyncProvider.allCases) { item in
                Text(item.displayTitle).tag(item)
              }
            }
            .pickerStyle(.menu)
          }
        } footer: {
          VStack(alignment: .leading, spacing: 6) {
            if isUpdatingCredentials {
              Text("必须填写与已暂停目标相同的服务、地址、WebDAV 用户名、GitHub 分支及独立同步口令，不会回填原凭据。仅用新凭据执行读取验证，同步保持暂停且不会写入；如需更换目标请先断开。")
                .font(.caption)
                .foregroundStyle(AppDesign.inkSecondary)
                .fixedSize(horizontal: false, vertical: true)
            }
            Text(provider.configurationHint)
              .font(.caption)
              .foregroundStyle(AppDesign.inkSecondary)
          }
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
            Text(
              isUpdatingCredentials
                ? "我已确认填写的是同一目标及原同步口令，仅读取验证新凭据并保持暂停。"
                : "我已阅读并同意将上述八类数据加密同步至所选外部存储目标。"
            )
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
      .navigationTitle(isUpdatingCredentials ? "更新存储凭据" : "配置外部存储同步")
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
          Button(isUpdatingCredentials ? "验证并更新" : "连接并同步") {
            Task { await submit() }
          }
          .disabled(!canSubmit)
        }
      }
    }
    .onChange(of: provider) { next in
      guard !isUpdatingCredentials else { return }
      endpoint = ""
      username = ""
      secret = ""
      region = ""
      branch = next == .gitHub ? "main" : ""
      sessionToken = ""
      submitError = nil
    }
    .onAppear {
      if account.externalStatus?.enabled == true || account.externalPausePending {
        showedPauseSection = true
      }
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
        consent: consentAccepted,
        updatingCredentials: isUpdatingCredentials
      )
      clearSensitiveFields()
      if isUpdatingCredentials {
        dialogAPI.showToast("存储凭据已验证并更新，外部同步仍保持暂停", tone: .success)
      } else if updated.needsReview {
        onNeedsConflictReview(updated)
      } else {
        dialogAPI.showToast("已连接外部存储目标", tone: .success)
      }
      dismiss()
    } catch let coreError as CoreBridgeError where isUpdatingCredentials && coreError.code == "external_target_mismatch" {
      submitError = NSLocalizedString("目标与当前已暂停配置不一致。请核对同一服务、地址、WebDAV 用户名与 GitHub 分支，或先断开后重新配置。", comment: "")
    } catch {
      submitError = error.localizedDescription
    }
  }
}

struct ExternalSyncUnlockSheet: View {
  let provider: ExternalSyncProvider?
  @ObservedObject var account: AccountSyncUseCase
  let dialogAPI: DialogAPI
  let onNeedsConflictReview: (ExternalSyncStatus) -> Void

  @State private var password = ""
  @State private var rememberKey = false
  @State private var showPassword = false
  @State private var submitting = false
  @State private var confirmPausePresented = false
  @State private var showedPauseSection = false
  @State private var submitError: String?
  @Environment(\.dismiss) private var dismiss

  private var canPauseFromSheet: Bool {
    account.externalStatus?.enabled == true
      && !account.externalPausePending
      && !account.externalDisconnectInFlight
  }

  private var showPauseSection: Bool {
    showedPauseSection || account.externalStatus?.enabled == true || account.externalPausePending
  }

  private var pauseRowTitle: String {
    if account.externalPausePending {
      return NSLocalizedString("等待暂停…", comment: "")
    }
    if account.externalStatus?.enabled == false {
      return NSLocalizedString("已暂停", comment: "")
    }
    return NSLocalizedString("暂停外部同步", comment: "")
  }

  private var pauseRowFooter: String {
    if account.externalPausePending {
      return NSLocalizedString("正在等待当前传输结束并暂停…", comment: "")
    }
    if account.externalStatus?.enabled == false {
      return NSLocalizedString("已暂停外部同步", comment: "")
    }
    return NSLocalizedString("等待当前传输结束后暂停，不会中断现有传输。", comment: "")
  }

  private var unlockBlocked: Bool {
    submitting
      || password.isEmpty
      || account.externalPausePending
      || account.externalBusy
      || account.externalStatus?.busy == true
  }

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

        if showPauseSection {
          Section {
            Button {
              AppHaptics.selection()
              confirmPausePresented = true
            } label: {
              HStack {
                Text(pauseRowTitle)
                  .foregroundStyle(canPauseFromSheet ? AppDesign.inkSecondary : AppDesign.inkTertiary)
                  .lineLimit(1)
                Spacer()
                if account.externalPausePending {
                  CompactRingSpinner(color: AppDesign.accent, size: 12)
                }
              }
              .frame(minHeight: 32)
            }
            .disabled(!canPauseFromSheet)
          } footer: {
            Text(pauseRowFooter)
            .font(.caption)
            .foregroundStyle(account.externalPausePending ? AppDesign.accent : AppDesign.inkSecondary)
            .frame(minHeight: 18, alignment: .leading)
          }
          .listRowBackground(AppDesign.surface)
        }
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
          .disabled(unlockBlocked)
        }
      }
    }
    .alert("暂停外部存储同步？", isPresented: $confirmPausePresented) {
      Button("取消", role: .cancel) {}
      Button("暂停同步") {
        guard canPauseFromSheet else { return }
        Task {
          do {
            _ = try await account.setExternalSyncEnabled(false)
            dialogAPI.showToast("已暂停外部同步", tone: .info)
          } catch ApplicationFailure.busy, is CancellationError {
            return
          } catch {
            submitError = error.localizedDescription
          }
        }
      }
    } message: {
      Text("将登记暂停并等待当前传输结束后停止同步，不会中断现有传输；远端加密文件和本机数据都会保留。")
    }
    .onAppear {
      if account.externalStatus?.enabled == true || account.externalPausePending {
        showedPauseSection = true
      }
    }
    .onDisappear {
      password = ""
    }
    .sheetContentEntrance()
    .presentationDetents([.medium, .large])
    .liquidGlassSheetPresentation()
    .interactiveDismissDisabled(true)
  }

  private func submit() async {
    guard !unlockBlocked else { return }
    submitting = true
    submitError = nil
    defer { submitting = false }
    do {
      let updated = try await account.unlockExternalSync(password: password, remember: rememberKey)
      password = ""
      if account.externalPausePending {
        dialogAPI.showToast("已解锁外部同步，正在等待暂停", tone: .info)
      } else if account.externalStatus?.enabled == false {
        dialogAPI.showToast("已解锁外部同步，当前保持暂停", tone: .info)
      } else if updated.needsReview {
        onNeedsConflictReview(updated)
      } else {
        dialogAPI.showToast("已解锁外部同步", tone: .success)
      }
      dismiss()
    } catch ApplicationFailure.busy, is CancellationError {
      return
    } catch {
      submitError = error.localizedDescription
    }
  }
}
