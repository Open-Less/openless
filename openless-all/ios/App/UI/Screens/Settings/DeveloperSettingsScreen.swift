import SwiftUI

// MARK: - L2 Developer Settings Screen

struct DeveloperSettingsScreen: View {
  @ObservedObject var controller: AppController
  @ObservedObject var dialogAPI: DialogAPI

  @State private var editorKind: String?
  @State private var editingChannel: DeveloperChannel?

  private var developer: DeveloperSettings { controller.developer }
  private var config: DeveloperConfiguration? { developer.configuration }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        if let err = developer.error, !err.isEmpty {
          RigidCardContainer(
            cornerRadius: AppDesign.Radius.control,
            fillColor: AppDesign.danger.opacity(0.10),
            strokeColor: AppDesign.danger.opacity(0.30)
          ) {
            Text(err)
              .font(.footnote)
              .foregroundStyle(AppDesign.danger)
              .padding(12)
              .frame(maxWidth: .infinity, alignment: .leading)
          }
          .accessibilityIdentifier("developerError")
        }

        if let config {
          pipelineSection(config)

          if config.isOmni {
            channelSection(
              title: "Multimodal 模型配置",
              kind: "omni",
              channels: config.omniConfigurations,
              activeID: config.active.omni,
              allowAdd: false
            )
          } else {
            channelSection(
              title: "语音识别提供商 (ASR)",
              kind: "asr",
              channels: config.channels.asr,
              activeID: config.active.asr,
              allowAdd: true
            )

            if config.polishEnabled {
              channelSection(
                title: "文本润色提供商 (LLM)",
                kind: "llm",
                channels: config.channels.llm,
                activeID: config.active.llm,
                allowAdd: true
              )
            }
          }
        } else if developer.busy {
          ProgressView()
            .frame(maxWidth: .infinity)
            .padding(.vertical, 48)
        }

        exitDeveloperSection
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges()
    .opaqueRouteSurface()
    .navigationTitle("开发者设置")
    .navigationBarTitleDisplayMode(.inline)
    .task {
      await developer.refresh(afterMutation: false)
    }
    .sheet(item: Binding(
      get: { editorKind.map { ProviderSheetTarget(kind: $0, channel: editingChannel) } },
      set: { target in
        editorKind = target?.kind
        editingChannel = target?.channel
      }
    )) { target in
      ProviderEditorSheet(
        kind: target.kind,
        existing: target.channel,
        developer: developer,
        dialogAPI: dialogAPI
      )
    }
  }

  private func pipelineSection(_ config: DeveloperConfiguration) -> some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "处理管线")
      FlatGroupContainer {
        HStack {
          Text("管线模式")
            .font(.body)
            .foregroundStyle(AppDesign.ink)
          Spacer()
          Picker(
            "管线模式",
            selection: Binding(
              get: { config.isOmni ? "multimodal" : "traditional" },
              set: { next in
                Task {
                  _ = await developer.perform([
                    "action": "updateSettings",
                    "pipelineMode": next,
                  ])
                }
              }
            )
          ) {
            Text("传统 (ASR + LLM)").tag("traditional")
            Text("多模态 (Omni)").tag("multimodal")
          }
          .pickerStyle(.menu)
          .accessibilityIdentifier("pipelinePicker")
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 52)

        if !config.isOmni {
          FlatRowDivider()
          Toggle(
            "启用文本润色 (LLM)",
            isOn: Binding(
              get: { config.polishEnabled },
              set: { next in
                Task {
                  _ = await developer.perform([
                    "action": "updateSettings",
                    "polishEnabled": next,
                  ])
                }
              }
            )
          )
          .padding(.horizontal, 16)
          .frame(minHeight: 52)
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
      HStack {
        FlatSectionHeader(title: title)
        Spacer()
        if allowAdd {
          Button {
            editingChannel = nil
            editorKind = kind
          } label: {
            Text("添加")
              .font(.footnote.weight(.semibold))
              .foregroundStyle(AppDesign.accent)
          }
          .padding(.bottom, 6)
          .accessibilityIdentifier("addProvider-\(kind)")
        }
      }

      FlatGroupContainer {
        if channels.isEmpty {
          Text("暂无配置通道")
            .font(.subheadline)
            .foregroundStyle(AppDesign.inkSecondary)
            .padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)
        } else {
          ForEach(Array(channels.enumerated()), id: \.element.id) { index, ch in
            if index > 0 {
              FlatRowDivider()
            }
            let isActive = ch.id == activeID
            HStack(spacing: 12) {
              Button {
                Task {
                  _ = await developer.perform([
                    "action": "setActive",
                    "kind": kind,
                    "channelID": ch.id,
                  ])
                }
              } label: {
                HStack(spacing: 10) {
                  KubaiLineIcon(isActive ? .checkCircle : .sliders, size: 18)
                    .foregroundStyle(isActive ? AppDesign.accent : AppDesign.inkTertiary)
                  VStack(alignment: .leading, spacing: 2) {
                    Text(ch.title)
                      .font(.body.weight(isActive ? .semibold : .regular))
                      .foregroundStyle(AppDesign.ink)
                    if !ch.model.isEmpty {
                      Text(ch.model)
                        .font(.caption)
                        .foregroundStyle(AppDesign.inkSecondary)
                        .lineLimit(1)
                    }
                  }
                  Spacer()
                }
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)

              Button("编辑") {
                editingChannel = ch
                editorKind = kind
              }
              .font(.caption.weight(.semibold))
              .foregroundStyle(AppDesign.accent)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
          }
        }
      }
    }
  }

  private var exitDeveloperSection: some View {
    FlatGroupContainer {
      Button("退出开发者模式", role: .destructive) {
        dialogAPI.confirm(
          title: "退出开发者模式？",
          message: "将关闭开发者选项并恢复标准用户配置。",
          confirmTitle: "退出",
          destructive: true
        ) {
          Task { await controller.reloadDeveloperMode(false) }
        }
      }
      .font(.body.weight(.medium))
      .foregroundStyle(AppDesign.danger)
      .frame(maxWidth: .infinity)
      .frame(minHeight: 50)
      .accessibilityIdentifier("exitDeveloperMode")
    }
  }
}

private struct ProviderSheetTarget: Identifiable {
  let kind: String
  let channel: DeveloperChannel?
  var id: String { "\(kind):\(channel?.id ?? "new")" }
}

// MARK: - Provider Editor Sheet (Native Picker & Tall Layout)

private struct ProviderEditorSheet: View {
  let kind: String
  let existing: DeveloperChannel?
  @ObservedObject var developer: DeveloperSettings
  @ObservedObject var dialogAPI: DialogAPI

  @Environment(\.dismiss) private var dismiss
  @State private var providerType = ""
  @State private var name = ""
  @State private var endpoint = ""
  @State private var model = ""
  @State private var apiKey = ""
  @State private var validating = false

  private var descriptors: [DeveloperProvider] {
    (developer.configuration?.providerDescriptors ?? []).filter { $0.kind == kind && $0.supported }
  }

  private var selectedDescriptor: DeveloperProvider? {
    descriptors.first(where: { $0.providerType == providerType }) ?? descriptors.first
  }

  private var canSave: Bool {
    !providerType.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      && !model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
  }

  var body: some View {
    NavigationStack {
      Form {
        Section("服务类型") {
          if existing == nil && !descriptors.isEmpty {
            Picker("提供商", selection: $providerType) {
              ForEach(descriptors) { desc in
                Text(desc.title).tag(desc.providerType)
              }
            }
            .pickerStyle(.menu)
          } else {
            HStack {
              Text("类型")
              Spacer()
              Text(selectedDescriptor?.title ?? providerType)
                .foregroundStyle(AppDesign.inkSecondary)
            }
          }
        }

        Section("连接参数") {
          TextField("名称（可选）", text: $name)
          TextField("API Endpoint URL", text: $endpoint)
            .keyboardType(.URL)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
          TextField("模型名称", text: $model)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
          SecureField(existing?.hasAPIKey == true ? "留空保持现有密钥" : "API Key", text: $apiKey)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
        }

        if let staticModels = selectedDescriptor?.staticModels, !staticModels.isEmpty {
          Section("预设模型") {
            Picker("快速选择模型", selection: $model) {
              ForEach(staticModels, id: \.self) { m in
                Text(m).tag(m)
              }
            }
            .pickerStyle(.menu)
          }
        }

        if let existing {
          Section {
            Button {
              validating = true
              Task {
                defer { validating = false }
                let ok = await developer.validate(kind: kind, channelID: existing.id)
                dialogAPI.showToast(ok ? "连接验证通过" : (developer.error ?? "连接失败"), tone: ok ? .success : .error)
              }
            } label: {
              HStack {
                Text("测试连接")
                Spacer()
                if validating { ProgressView().controlSize(.small) }
              }
            }
          }

          if kind != "omni" {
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
      }
      .opaqueRouteSurface()
      .navigationTitle(existing == nil ? "添加提供商" : "配置提供商")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("保存") { save() }
            .disabled(!canSave)
        }
      }
      .onAppear {
        if let existing {
          providerType = existing.providerType
          name = existing.name ?? ""
          endpoint = existing.endpoint
          model = existing.model
        } else if let first = descriptors.first {
          providerType = first.providerType
          endpoint = first.defaultEndpoint ?? ""
          model = first.defaultModel ?? ""
        }
      }
      .onChange(of: providerType) { next in
        guard existing == nil, let desc = descriptors.first(where: { $0.providerType == next }) else { return }
        endpoint = desc.defaultEndpoint ?? ""
        model = desc.defaultModel ?? ""
      }
    }
    .presentationDetents([.large])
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
