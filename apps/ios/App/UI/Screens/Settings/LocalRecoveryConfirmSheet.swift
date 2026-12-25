import SwiftUI

struct LocalRecoveryConfirmSheet: View {
  let mode: AccountSettingsScreen.LocalRecoveryConfirmMode
  let report: LocalSyncRecoveryReport?
  @ObservedObject var account: AccountSyncUseCase
  let dialogAPI: DialogAPI
  let onAcceptedLocal: () -> Void

  @State private var acknowledged = false
  @State private var submitting = false
  @State private var submitError: String?
  @Environment(\.dismiss) private var dismiss

  private var title: String {
    switch mode {
    case .quarantine: NSLocalizedString("隔离异常同步状态？", comment: "")
    case .acceptLocal: NSLocalizedString("采用当前本机资料？", comment: "")
    }
  }

  private var confirmLabel: String {
    switch mode {
    case .quarantine: NSLocalizedString("隔离并恢复本地使用", comment: "")
    case .acceptLocal: NSLocalizedString("确认采用并解除暂停", comment: "")
    }
  }

  private var checkboxLabel: String {
    switch mode {
    case .quarantine: NSLocalizedString("我已阅读说明，确认隔离异常同步资料并保持云同步暂停。", comment: "")
    case .acceptLocal: NSLocalizedString("我已确认保留当前本机资料，并将在联网登录后重新审阅云端。", comment: "")
    }
  }

  var body: some View {
    NavigationStack {
      ScrollView {
        VStack(alignment: .leading, spacing: 14) {
          switch mode {
          case .quarantine:
            if report?.localRuntimeAvailable == false || report?.localEditingAvailable == false {
              Text("隔离完成后，本机听写与编辑将立即恢复可用。")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(AppDesign.ink)
                .fixedSize(horizontal: false, vertical: true)
            }
            Text("不确定的同步日志、元数据与本机安全快照会被隔离保存，不会删除您的历史、词典或设置。")
              .font(.footnote)
              .foregroundStyle(AppDesign.inkSecondary)
              .fixedSize(horizontal: false, vertical: true)
            if report?.kind == .identityUnavailable {
              Text("由于设备标识异常，原有加密缓存和损坏标识也会一并隔离保存，随后生成新的本机设备标识。")
                .font(.footnote)
                .foregroundStyle(AppDesign.inkSecondary)
                .fixedSize(horizontal: false, vertical: true)
            }
            Text("隔离后云同步仍会保持暂停，直到您明确确认后续处理。")
              .font(.footnote)
              .foregroundStyle(AppDesign.inkSecondary)
              .fixedSize(horizontal: false, vertical: true)
          case .acceptLocal:
            Text("将校验本机数据与凭据并保留当前全部本机资料（含隔离后新增的听写记录），同时保留隔离证据备份。")
              .font(.footnote)
              .foregroundStyle(AppDesign.inkSecondary)
              .fixedSize(horizontal: false, vertical: true)
            Text("此操作不会静默上传或覆盖云端备份；恢复后请在联网并登录时重新审阅云端同步。")
              .font(.footnote)
              .foregroundStyle(AppDesign.inkSecondary)
              .fixedSize(horizontal: false, vertical: true)
          }

          Toggle(isOn: $acknowledged) {
            Text(checkboxLabel)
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
            Task { await submit() }
          } label: {
            HStack(spacing: 8) {
              if submitting {
                CompactRingSpinner(color: .white, size: 14)
              }
              Text(confirmLabel)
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
      .opaqueRouteSurface()
      .navigationTitle(title)
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { dismiss() }
            .disabled(submitting)
        }
      }
    }
    .sheetContentEntrance()
    .presentationDetents([.medium, .large])
    .liquidGlassSheetPresentation()
  }

  private func submit() async {
    guard acknowledged && !submitting else { return }
    submitting = true
    submitError = nil
    defer { submitting = false }
    do {
      switch mode {
      case .quarantine:
        _ = try await account.quarantineLocalSyncRecovery()
        dialogAPI.showToast("已隔离异常同步状态，本机使用已恢复，云同步仍保持暂停。", tone: .info)
      case .acceptLocal(let id):
        _ = try await account.acceptQuarantinedLocalState(quarantineID: id)
        onAcceptedLocal()
      }
      dismiss()
    } catch {
      submitError = error.localizedDescription
    }
  }
}
