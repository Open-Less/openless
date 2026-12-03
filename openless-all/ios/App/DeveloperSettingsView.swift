import SwiftUI

struct DeveloperSettingsView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var dialogAPI: DialogAPI

  struct EditorTarget: Identifiable {
    let id = UUID()
    let kind: String // "asr" | "llm" | "omni"
    let channel: DeveloperChannel?
  }

  @State private var editorTarget: EditorTarget?

  private var config: DeveloperConfiguration? {
    controller.developer.configuration
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        if let err = controller.developer.error {
          Text(err)
            .font(.footnote)
            .foregroundStyle(AppDesign.danger)
            .frame(maxWidth: .infinity, alignment: .leading)
            .flatCard(padding: 12)
        }

        if let config {
          pipelineSection(config)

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
    .navigationBarTitleDisplayMode(.inline)
    .task {
      await controller.developer.refresh()
    }
    .sheet(item: $editorTarget) { target in
      if let config {
        ProviderEditorSheet(
          kind: target.kind,
          existing: target.channel,
          descriptors: config.providerDescriptors.filter { $0.kind == target.kind && $0.supported },
          developer: controller.developer,
          dialogAPI: dialogAPI
        )
        .presentationDetents([.large])
        .sheetCornerRadius(AppDesign.Radius.sheet)
      }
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
                let ok = await controller.developer.perform([
                  "action": "updateSettings",
                  "pipelineMode": mode,
                  "polishEnabled": config.polishEnabled,
                ])
                if ok { dialogAPI.showToast("已切换处理管线", tone: .success) }
              }
            }
          )) {
            Text("传统模式（ASR + LLM）").tag("traditional")
            Text("多模态音频模型").tag("multimodal")
          }
          .pickerStyle(.segmented)
        }
        .padding(14)

        if !isOmni {
          FlatRowDivider()
          Toggle("自动润色", isOn: Binding(
            get: { config.polishEnabled },
            set: { next in
              Task {
                let ok = await controller.developer.perform([
                  "action": "updateSettings",
                  "pipelineMode": "traditional",
                  "polishEnabled": next,
                ], changesRuntime: false)
                if ok { dialogAPI.showToast(next ? "已开启自动润色" : "已关闭自动润色", tone: .info) }
              }
            }
          ))
          .font(.subheadline)
          .padding(.horizontal, 16)
          .frame(height: 50)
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
                let ok = await controller.developer.perform([
                  "action": "setActive",
                  "kind": kind,
                  "channelID": channel.id,
                ])
                if ok { dialogAPI.showToast("已选用 \(channel.title)", tone: .success) }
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

            Button {
              editorTarget = EditorTarget(kind: kind, channel: channel)
            } label: {
              Image(systemName: "slider.horizontal.3")
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(AppDesign.inkSecondary)
                .frame(width: 34, height: 34)
                .background(Circle().fill(AppDesign.surfaceSecondary))
            }
            .buttonStyle(.plain)
          }
          .padding(.horizontal, 16)
          .padding(.vertical, 12)
        }

        if allowAdd {
          if !channels.isEmpty { FlatRowDivider() }
          Button {
            AppHaptics.selection()
            editorTarget = EditorTarget(kind: kind, channel: nil)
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
  }
}

// MARK: - Add / Edit Provider Sheet (Fixes M10: strict URL & model validation)

private struct ProviderEditorSheet: View {
  let kind: String
  let existing: DeveloperChannel?
  let descriptors: [DeveloperProvider]
  @ObservedObject var developer: DeveloperSettings
  @ObservedObject var dialogAPI: DialogAPI
  @Environment(\.dismiss) private var dismiss

  @State private var providerType: String
  @State private var name: String
  @State private var endpoint: String
  @State private var model: String
  @State private var apiKey = ""
  @State private var showKey = false
  @State private var fetchedModels: [String] = []
  @State private var fetchingModels = false
  @State private var validating = false

  init(
    kind: String,
    existing: DeveloperChannel?,
    descriptors: [DeveloperProvider],
    developer: DeveloperSettings,
    dialogAPI: DialogAPI
  ) {
    self.kind = kind
    self.existing = existing
    self.descriptors = descriptors
    self.developer = developer
    self.dialogAPI = dialogAPI
    let initialType = existing?.providerType ?? descriptors.first?.providerType ?? "custom"
    let descriptor = descriptors.first { $0.providerType == initialType }
    _providerType = State(initialValue: initialType)
    _name = State(initialValue: existing?.name ?? descriptor?.title ?? "")
    _endpoint = State(initialValue: existing?.endpoint ?? descriptor?.defaultEndpoint ?? "")
    _model = State(initialValue: existing?.model ?? descriptor?.defaultModel ?? "")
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

  var body: some View {
    NavigationStack {
      Form {
        Section("提供商类型") {
          Picker("协议预设", selection: $providerType) {
            ForEach(descriptors) { desc in
              Text(desc.title).tag(desc.providerType)
            }
          }
          .disabled(existing != nil)
          .onChange(of: providerType) { next in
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
            if let endpointError {
              Text(endpointError).font(.caption).foregroundStyle(AppDesign.danger)
            }

            TextField("模型 ID", text: $model)
              .textInputAutocapitalization(.never)
              .autocorrectionDisabled()
            if let modelError {
              Text(modelError).font(.caption).foregroundStyle(AppDesign.danger)
            }

            HStack {
              if showKey {
                TextField(existing?.hasAPIKey == true ? "API Key（已保存，留空保留）" : "API Key", text: $apiKey)
                  .textInputAutocapitalization(.never)
                  .autocorrectionDisabled()
              } else {
                SecureField(existing?.hasAPIKey == true ? "API Key（已保存，留空保留）" : "API Key", text: $apiKey)
              }
              Button {
                showKey.toggle()
              } label: {
                Image(systemName: showKey ? "eye.slash" : "eye")
                  .foregroundStyle(AppDesign.inkSecondary)
              }
              .buttonStyle(.plain)
            }
          }
        }

        if let existing, !isLocalProvider {
          Section("连接与模型") {
            Button {
              fetchingModels = true
              Task {
                defer { fetchingModels = false }
                fetchedModels = await developer.models(kind: kind, channelID: existing.id)
                if fetchedModels.isEmpty {
                  dialogAPI.showToast("未获取到可用模型列表", tone: .warning)
                }
              }
            } label: {
              HStack {
                Text("获取模型列表")
                Spacer()
                if fetchingModels { ProgressView().controlSize(.small) }
              }
            }

            if !fetchedModels.isEmpty {
              Picker("选择模型", selection: $model) {
                ForEach(fetchedModels, id: \.self) { m in
                  Text(m).tag(m)
                }
              }
            }

            Button {
              validating = true
              Task {
                defer { validating = false }
                let ok = await developer.validate(kind: kind, channelID: existing.id)
                dialogAPI.showToast(ok ? "连接验证通过" : "连接验证未通过", tone: ok ? .success : .error)
              }
            } label: {
              HStack {
                Text("测试连接")
                Spacer()
                if validating { ProgressView().controlSize(.small) }
              }
            }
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
        }
      }
    }
  }

  private func save() {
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
    Task {
      let ok = await developer.perform(payload)
      if ok {
        dialogAPI.showToast("已保存提供商配置", tone: .success)
        dismiss()
      }
    }
  }
}
