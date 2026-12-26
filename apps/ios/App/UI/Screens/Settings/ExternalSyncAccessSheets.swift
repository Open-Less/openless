import SwiftUI
import UIKit

struct ExternalSyncConfigSheet: View {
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

struct ExternalSyncUnlockSheet: View {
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
