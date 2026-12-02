import SwiftUI

struct DeveloperSettingsView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var developer: DeveloperSettings
  @ObservedObject var dialogAPI: DialogAPI

  private var config: DeveloperConfiguration? {
    developer.configuration
  }

  private var activeASRUsesCloud: Bool {
    guard let asr = config?.activeASR else { return false }
    return !["ios-sensevoice", "apple-speech"].contains(asr.providerType)
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        if let err = developer.error {
          Text(err)
            .font(.footnote)
            .foregroundStyle(AppDesign.danger)
            .frame(maxWidth: .infinity, alignment: .leading)
            .flatCard(padding: 12)
            .accessibilityIdentifier("developerError")
        }

        if let config {
          pipelineSection(config)

          if controller.preferences.voiceCaptureMode == .webViewOnDemand && (config.isOmni || activeASRUsesCloud) {
            captureModeRoutingNotice
          }

          if config.isOmni {
            channelSection(title: "多模态音频模型（Omni）", kind: "omni", channels: config.omniConfigurations, activeID: config.active.omni, allowAdd: false)
          } else {
            channelSection(title: "语音识别（ASR）", kind: "asr", channels: config.channels.asr, activeID: config.active.asr, allowAdd: true)
            channelSection(title: "文字处理（LLM）", kind: "llm", channels: config.channels.llm, activeID: config.active.llm, allowAdd: true)
          }
        } else {
          ProgressView()
            .frame(maxWidth: .infinity)
            .padding(.vertical, 48)
        }

        exitDeveloperSection
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 28)
    }
    .softScrollEdges([.top, .bottom])
    .navigationTitle("开发者模式")
    .navigationBarTitleDisplayMode(.large)
    .task {
      await developer.refresh()
    }
  }

  private var captureModeRoutingNotice: some View {
    VStack(alignment: .leading, spacing: 10) {
      Text("网页按需采集下，键盘语音仍使用本机识别；切换为画中画保活录音后可使用所选云端语音识别或全模态模型。")
        .font(.footnote)
        .foregroundStyle(AppDesign.inkSecondary)
      Button {
        AppHaptics.selection()
        controller.preferences.voiceCaptureMode = .pipOnDemand
        dialogAPI.showToast("已切换为画中画保活录音", tone: .success)
      } label: {
        Text("切换为画中画保活录音")
          .font(.footnote.weight(.semibold))
          .foregroundStyle(AppDesign.accent)
      }
      .buttonStyle(.plain)
      .accessibilityIdentifier("switchToPiPCaptureMode")
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .flatCard(padding: 14)
  }

  private func openEditor(kind: String, channel: DeveloperChannel?, activeID: String) {
    guard let config else { return }
    dialogAPI.presentSheet {
      ProviderEditorSheet(
        kind: kind,
        existing: channel,
        isCurrentlyActive: channel?.id == activeID,
        descriptors: config.providerDescriptors.filter { $0.kind == kind && $0.supported },
        developer: developer,
        dialogAPI: dialogAPI
      )
      .presentationDetents([.large])
    }
  }

  private func pipelineSection(_ config: DeveloperConfiguration) -> some View {
    let isOmni = config.isOmni
    return VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "处理管线")
      FlatGroupContainer {
        VStack(spacing: 12) {
          Picker("处理方式", selection: Binding(
            get: { isOmni ? "multimodal" : "traditional" },
            set: { mode in
              Task {
                let ok = await developer.perform([
                  "action": "updateSettings",
                  "pipelineMode": mode,
                  "polishEnabled": config.polishEnabled,
                ])
                if ok {
                  dialogAPI.showToast("已切换处理管线", tone: .success)
                } else if let err = developer.error {
                  dialogAPI.showToast(err, tone: .error)
                }
              }
            }
          )) {
            Text("传统模式（ASR + LLM）").tag("traditional")
            Text("多模态音频模型").tag("multimodal")
          }
          .pickerStyle(.segmented)
          .accessibilityIdentifier("pipelinePicker")
        }
        .padding(14)

        if !isOmni {
          FlatRowDivider()
          Toggle("自动润色", isOn: Binding(
            get: { config.polishEnabled },
            set: { next in
              Task {
                let ok = await developer.perform([
                  "action": "updateSettings",
                  "pipelineMode": "traditional",
                  "polishEnabled": next,
                ], changesRuntime: false)
                if ok {
                  dialogAPI.showToast(next ? "已开启自动润色" : "已关闭自动润色", tone: .info)
                } else if let err = developer.error {
                  dialogAPI.showToast(err, tone: .error)
                }
              }
            }
          ))
          .font(.subheadline)
          .padding(.horizontal, 16)
          .frame(height: 50)
          .accessibilityIdentifier("enablePolish")
        }
      }
    }
  }

  private func channelSection(
    title: String,
    kind: String,
    channels: [DeveloperChannel],
    activeID: String,
    allowAdd: Bool
  ) -> some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: title, trailing: "\(channels.count)")
      FlatGroupContainer {
        ForEach(Array(channels.enumerated()), id: \.element.id) { index, channel in
          if index > 0 { FlatRowDivider() }
          let isActive = channel.id == activeID
          HStack(spacing: 12) {
            Button {
              AppHaptics.selection()
              Task {
                let ok = await developer.perform([
                  "action": "setActive",
                  "kind": kind,
                  "channelID": channel.id,
                ])
                if ok {
                  dialogAPI.showToast("已选用 \(channel.title)", tone: .success)
                } else if let err = developer.error {
                  dialogAPI.showToast(err, tone: .error)
                }
              }
            } label: {
              HStack(spacing: 10) {
                Image(systemName: isActive ? "checkmark.circle.fill" : "circle")
                  .font(.system(size: 20))
                  .foregroundStyle(isActive ? AppDesign.accent : AppDesign.inkTertiary)

                VStack(alignment: .leading, spacing: 2) {
                  Text(channel.title)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(AppDesign.ink)
                  Text(channel.model.isEmpty ? channel.providerType : channel.model)
                    .font(.caption)
                    .foregroundStyle(AppDesign.inkSecondary)
                    .lineLimit(1)
                }
                Spacer()
              }
              .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("channelSelect-\(kind)-\(channel.id)")

            Button {
              openEditor(kind: kind, channel: channel, activeID: activeID)
            } label: {
              Image(systemName: "slider.horizontal.3")
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(AppDesign.inkSecondary)
                .frame(width: 34, height: 34)
                .background(Circle().fill(AppDesign.surfaceSecondary))
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("channelEdit-\(kind)-\(channel.id)")
          }
          .padding(.horizontal, 16)
          .padding(.vertical, 12)
        }

        if allowAdd {
          if !channels.isEmpty { FlatRowDivider() }
          Button {
            AppHaptics.selection()
            openEditor(kind: kind, channel: nil, activeID: activeID)
          } label: {
            HStack(spacing: 8) {
              Image(systemName: "plus.circle.fill")
                .foregroundStyle(AppDesign.accent)
              Text("添加提供商")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(AppDesign.accent)
              Spacer()
            }
            .padding(.horizontal, 16)
            .frame(height: 50)
            .contentShape(Rectangle())
          }
          .buttonStyle(.plain)
          .accessibilityIdentifier("addProvider-\(kind)")
        }
      }
    }
  }

  private var exitDeveloperSection: some View {
    Button(role: .destructive) {
      dialogAPI.confirm(
        title: "重载并退出开发者模式",
        message: "退出后将恢复普通模式的本地默认识别引擎。",
        confirmTitle: "重载并退出",
        destructive: true
      ) {
        Task { await controller.reloadDeveloperMode(false) }
      }
    } label: {
      Text("重载并退出开发者模式")
        .font(.subheadline.weight(.semibold))
        .foregroundStyle(AppDesign.danger)
        .frame(maxWidth: .infinity)
        .frame(height: 48)
        .background(RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous).fill(AppDesign.surface))
        .overlay(RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous).strokeBorder(AppDesign.cardBorder, lineWidth: 0.5))
    }
    .buttonStyle(.plain)
    .accessibilityIdentifier("exitDeveloperMode")
  }
}

// MARK: - Add / Edit Provider Sheet (Fixes M10: strict URL & model validation)

private struct ProviderEditorSheet: View {
  let kind: String
  let existing: DeveloperChannel?
  let isCurrentlyActive: Bool
  let descriptors: [DeveloperProvider]
  @ObservedObject var developer: DeveloperSettings
  @ObservedObject var dialogAPI: DialogAPI
  @Environment(\.dismiss) private var dismiss

  @State private var providerType: String
  @State private var name: String
  @State private var endpoint: String
  @State private var model: String
  @State private var apiKey = ""
  @State private var activateOnSave: Bool
  @State private var showKey = false
  @State private var fetchedModels: [String] = []
  @State private var fetchingModels = false
  @State private var validating = false
  @State private var testFeedback: (ok: Bool, message: String)?
  @State private var localError: String?

  init(
    kind: String,
    existing: DeveloperChannel?,
    isCurrentlyActive: Bool,
    descriptors: [DeveloperProvider],
    developer: DeveloperSettings,
    dialogAPI: DialogAPI
  ) {
    self.kind = kind
    self.existing = existing
    self.isCurrentlyActive = isCurrentlyActive
    self.descriptors = descriptors
    self.developer = developer
    self.dialogAPI = dialogAPI
    let initialType = existing?.providerType ?? descriptors.first?.providerType ?? "custom"
    let descriptor = descriptors.first { $0.providerType == initialType }
    _providerType = State(initialValue: initialType)
    _name = State(initialValue: existing?.name ?? descriptor?.title ?? "")
    _endpoint = State(initialValue: existing?.endpoint ?? descriptor?.defaultEndpoint ?? "")
    _model = State(initialValue: existing?.model ?? descriptor?.defaultModel ?? "")
    _activateOnSave = State(initialValue: existing == nil || isCurrentlyActive)
  }

  private var isLocalProvider: Bool {
    ["ios-sensevoice", "apple-speech"].contains(providerType)
  }

  private var endpointError: String? {
    guard !isLocalProvider else { return nil }
    let trimmed = endpoint.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty else { return "请输入有效的 API 地址" }
    guard let url = URL(string: trimmed),
          let scheme = url.scheme?.lowercased(),
          (scheme == "https" || scheme == "http"),
          url.host != nil
    else {
      return "API 地址必须以 http:// 或 https:// 开头"
    }
    return nil
  }

  private var modelError: String? {
    guard !isLocalProvider else { return nil }
    if model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
      return "请输入模型名称"
    }
    return nil
  }

  private var canSave: Bool {
    endpointError == nil && modelError == nil && !developer.busy
  }

  private var canFetchModels: Bool {
    endpointError == nil && !fetchingModels && !developer.busy
  }

  private var canValidate: Bool {
    endpointError == nil && modelError == nil && !validating && !developer.busy
  }

  var body: some View {
    NavigationStack {
      Form {
        if let localError {
          Section {
            Text(localError)
              .font(.footnote)
              .foregroundStyle(AppDesign.danger)
          }
          .accessibilityIdentifier("providerEditorError")
        }

        Section("提供商类型") {
          Picker("协议预设", selection: $providerType) {
            ForEach(descriptors) { desc in
              Text(desc.title).tag(desc.providerType)
            }
          }
          .disabled(existing != nil)
          .onChange(of: providerType) { next in
            testFeedback = nil
            localError = nil
            if existing == nil, let desc = descriptors.first(where: { $0.providerType == next }) {
              name = desc.title
              endpoint = desc.defaultEndpoint ?? ""
              model = desc.defaultModel ?? ""
            }
          }

          TextField("显示名称", text: $name)
        }

        if !isLocalProvider {
          Section("接口配置") {
            TextField("API 地址（https://…）", text: $endpoint)
              .textInputAutocapitalization(.never)
              .autocorrectionDisabled()
              .keyboardType(.URL)
              .accessibilityIdentifier("providerEndpointField")
              .onChange(of: endpoint) { _ in testFeedback = nil; localError = nil }
            if let endpointError {
              Text(endpointError).font(.caption).foregroundStyle(AppDesign.danger)
            }

            TextField("模型 ID", text: $model)
              .textInputAutocapitalization(.never)
              .autocorrectionDisabled()
              .accessibilityIdentifier("providerModelField")
              .onChange(of: model) { _ in testFeedback = nil; localError = nil }
            if let modelError {
              Text(modelError).font(.caption).foregroundStyle(AppDesign.danger)
            }

            if !fetchedModels.isEmpty {
              Menu {
                ForEach(fetchedModels, id: \.self) { candidate in
                  Button {
                    model = candidate
                  } label: {
                    if candidate == model {
                      Label(candidate, systemImage: "checkmark")
                    } else {
                      Text(candidate)
                    }
                  }
                }
              } label: {
                HStack {
                  Text("从列表选择模型")
                    .foregroundStyle(AppDesign.accent)
                  Spacer()
                  Image(systemName: "chevron.up.chevron.down")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(AppDesign.inkTertiary)
                }
              }
              .accessibilityIdentifier("providerFetchedModelsMenu")
            }

            HStack {
              if showKey {
                TextField(existing?.hasAPIKey == true ? "API Key（已保存，留空保留）" : "API Key", text: $apiKey)
                  .textInputAutocapitalization(.never)
                  .autocorrectionDisabled()
                  .accessibilityIdentifier("providerApiKeyField")
              } else {
                SecureField(existing?.hasAPIKey == true ? "API Key（已保存，留空保留）" : "API Key", text: $apiKey)
                  .accessibilityIdentifier("providerApiKeyField")
              }
              Button {
                showKey.toggle()
              } label: {
                Image(systemName: showKey ? "eye.slash" : "eye")
                  .foregroundStyle(AppDesign.inkSecondary)
              }
              .buttonStyle(.plain)
            }
            .onChange(of: apiKey) { _ in testFeedback = nil; localError = nil }
          }

          Section("连接与模型") {
            Button {
              fetchingModels = true
              localError = nil
              Task {
                defer { fetchingModels = false }
                fetchedModels = await developer.models(
                  kind: kind,
                  channelID: existing?.id,
                  providerType: providerType,
                  endpoint: endpoint.trimmingCharacters(in: .whitespacesAndNewlines),
                  model: model.trimmingCharacters(in: .whitespacesAndNewlines),
                  apiKey: apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
                )
                if fetchedModels.isEmpty {
                  let msg = developer.error ?? "未获取到可用模型列表"
                  localError = msg
                  dialogAPI.showToast(msg, tone: .warning)
                }
              }
            } label: {
              HStack {
                Text("获取模型列表")
                Spacer()
                if fetchingModels { ProgressView().controlSize(.small) }
              }
            }
            .disabled(!canFetchModels)
            .accessibilityIdentifier("fetchModelsButton")

            Button {
              validating = true
              testFeedback = nil
              localError = nil
              Task {
                defer { validating = false }
                let ok = await developer.validate(
                  kind: kind,
                  channelID: existing?.id,
                  providerType: providerType,
                  endpoint: endpoint.trimmingCharacters(in: .whitespacesAndNewlines),
                  model: model.trimmingCharacters(in: .whitespacesAndNewlines),
                  apiKey: apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
                )
                let msg = ok ? "连接验证通过" : (developer.error ?? "连接验证未通过")
                testFeedback = (ok, msg)
                dialogAPI.showToast(ok ? "连接验证通过" : "连接验证未通过", tone: ok ? .success : .error)
              }
            } label: {
              HStack {
                Text("测试连接")
                Spacer()
                if validating { ProgressView().controlSize(.small) }
              }
            }
            .disabled(!canValidate)
            .accessibilityIdentifier("validateChannelButton")

            if let feedback = testFeedback {
              Text(feedback.message)
                .font(.caption)
                .foregroundStyle(feedback.ok ? AppDesign.success : AppDesign.danger)
                .accessibilityIdentifier("providerValidationFeedback")
            }
          }
        }

        if isCurrentlyActive {
          Section {
            Text("当前正在使用此配置")
              .font(.footnote)
              .foregroundStyle(AppDesign.inkSecondary)
          }
        } else {
          Section {
            Toggle("保存并设为当前启用", isOn: $activateOnSave)
              .accessibilityIdentifier("activateOnSaveToggle")
          }
        }

        if let existing, kind != "omni" {
          Section {
            Button("删除提供商与密钥", role: .destructive) {
              Task {
                let ok = await developer.perform([
                  "action": "deleteChannel",
                  "kind": kind,
                  "channelID": existing.id,
                ])
                if ok {
                  dialogAPI.showToast("已删除提供商", tone: .info)
                  dismiss()
                } else {
                  localError = developer.error
                }
              }
            }
          }
        }
      }
      .navigationTitle(existing == nil ? "添加提供商" : "配置提供商")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("保存") {
            save()
          }
          .disabled(!canSave)
          .accessibilityIdentifier("saveChannelButton")
        }
      }
    }
  }

  private func save() {
    localError = nil
    var payload: [String: Any] = [
      "action": "saveChannel",
      "kind": kind,
      "providerType": providerType,
      "name": name.trimmingCharacters(in: .whitespacesAndNewlines),
      "endpoint": endpoint.trimmingCharacters(in: .whitespacesAndNewlines),
      "model": model.trimmingCharacters(in: .whitespacesAndNewlines),
    ]
    if let existing { payload["channelID"] = existing.id }
    let trimmedKey = apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
    if !trimmedKey.isEmpty { payload["apiKey"] = trimmedKey }
    struct SaveResult: Decodable { let channelID: String }
    Task {
      guard let data = await developer.performReturningData(payload) else {
        localError = developer.error ?? "保存未完成，请重试。"
        return
      }
      if activateOnSave && !isCurrentlyActive {
        let savedID = (try? JSONDecoder().decode(SaveResult.self, from: data).channelID)
          ?? existing?.id
          ?? (kind == "omni" ? providerType : nil)
        if let savedID, !savedID.isEmpty {
          let activated = await developer.perform([
            "action": "setActive",
            "kind": kind,
            "channelID": savedID,
          ])
          if !activated {
            localError = developer.error ?? "配置已保存，但设为当前启用失败。"
            return
          }
        }
      }
      dialogAPI.showToast("已保存提供商配置", tone: .success)
      dismiss()
    }
  }
}
