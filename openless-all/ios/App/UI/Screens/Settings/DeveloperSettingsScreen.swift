import OpenLessShared
import SwiftUI
import UIKit

// MARK: - L2 Developer Settings Screen (P14: Traditional ASR+LLM/OpenAI Fast + Multimodal/Realtime Omni + Provider CRUD)

struct DeveloperSettingsScreen: View {
  @ObservedObject var controller: AppController
  @ObservedObject var providers: ProviderConfigUseCase
  @ObservedObject var dialogAPI: DialogAPI

  @State private var editorKind: ProviderKind?
  @State private var editingChannel: DeveloperChannel?
  @State private var testingChannelID: String?
  @State private var addProviderPulses: [ProviderKind: Int] = [:]

  private var config: DeveloperConfiguration { providers.configuration }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        // Pipeline Mode Selector (Traditional ASR+LLM vs Multimodal/Realtime Omni)
        pipelineSection

        if config.isOmni {
          channelSection(
            title: "全模态提供商",
            subtitle: "支持 OpenAI、通义千问等原生实时语音协议",
            kind: .omni,
            channels: config.omniConfigurations,
            activeID: config.active.omni
          )
        } else {
          channelSection(
            title: "语音识别服务",
            subtitle: "支持本机离线引擎与云端实时/批量转写",
            kind: .asr,
            channels: config.channels.asr,
            activeID: config.active.asr
          )

          channelSection(
            title: "文字润色模型",
            subtitle: "用于风格润色与实时翻译（支持 OpenAI、DeepSeek、Gemini 等）",
            kind: .llm,
            channels: config.channels.llm,
            activeID: config.active.llm
          )
        }

        if let err = providers.error, !err.isEmpty {
          RigidCardContainer {
            Text(err)
              .font(.caption)
              .foregroundStyle(AppDesign.danger)
              .padding(14)
              .frame(maxWidth: .infinity, alignment: .leading)
          }
        }
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges()
    .opaqueRouteSurface()
    .navigationTitle("开发者模式")
    .navigationBarTitleDisplayMode(.inline)
    .refreshable {
      await providers.refresh()
    }
    .sheet(item: $editorKind) { kind in
      ProviderEditorSheet(
        kind: kind,
        existing: editingChannel,
        descriptors: config.providerDescriptors.filter { $0.kind == kind.rawValue && $0.supported },
        providers: providers,
        dialogAPI: dialogAPI
      )
    }
    .task {
      await providers.refresh()
    }
  }

  // MARK: - Pipeline Mode & Auto-Polish

  private var pipelineSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "处理管线")
      FlatGroupContainer {
        HStack {
          Text("模式")
            .font(.body)
            .foregroundStyle(AppDesign.ink)
          Spacer()
          Picker(
            "处理管线",
            selection: Binding(
              get: { config.isOmni ? PipelineMode.multimodal : PipelineMode.traditional },
              set: { next in
                Task {
                  do {
                    try await providers.setPipelineMode(next)
                    dialogAPI.showToast("已切换至 \(next.title)", tone: .success)
                  } catch {
                    dialogAPI.showToast(error.localizedDescription, tone: .error)
                  }
                }
              }
            )
          ) {
            Text("传统处理").tag(PipelineMode.traditional)
            Text("全模态").tag(PipelineMode.multimodal)
          }
          .pickerStyle(.menu)
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 52)

        FlatRowDivider()

        Toggle(
          "启用大模型润色后处理",
          isOn: Binding(
            get: { config.polishEnabled },
            set: { next in
              Task {
                do {
                  try await providers.setAutoPolish(enabled: next)
                } catch {
                  dialogAPI.showToast(error.localizedDescription, tone: .error)
                }
              }
            }
          )
        )
        .font(.body)
        .foregroundStyle(AppDesign.ink)
        .padding(.horizontal, 16)
        .frame(minHeight: 52)
      }
      Text("服务商配置与桌面端共用核心引擎，密钥保存在本机钥匙串，切换后立即同步至键盘。")
        .font(.caption)
        .foregroundStyle(AppDesign.inkSecondary)
        .padding(.horizontal, 6)
        .padding(.top, 8)
    }
  }

  // MARK: - Provider Channel Group

  private func channelSection(
    title: String,
    subtitle: String,
    kind: ProviderKind,
    channels: [DeveloperChannel],
    activeID: String
  ) -> some View {
    VStack(alignment: .leading, spacing: 0) {
      HStack(alignment: .center) {
        FlatSectionHeader(title: title)
        Spacer()
        Button {
          addProviderPulses[kind, default: 0] += 1
          AppHaptics.selection()
          editingChannel = nil
          editorKind = kind
        } label: {
          HStack(spacing: 4) {
            KubaiLineIcon(.plus, size: 13, strokeWidth: 2.3, pulseTrigger: addProviderPulses[kind] ?? 0)
            Text("添加提供商")
              .font(.caption.weight(.semibold))
          }
          .foregroundStyle(AppDesign.accent)
          .padding(.horizontal, 10)
          .padding(.vertical, 5)
          .liquidGlassCapsule(interactive: true, tint: AppDesign.accent)
          .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
          .contentShape(Rectangle())
        }
        .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
      }

      if channels.isEmpty {
        RigidCardContainer {
          VStack(alignment: .leading, spacing: 6) {
            Text("尚未添加；默认不预置任何云端密钥或模型。")
              .font(.subheadline)
              .foregroundStyle(AppDesign.inkSecondary)
            Text(subtitle)
              .font(.caption)
              .foregroundStyle(AppDesign.inkTertiary)
          }
          .padding(16)
          .frame(maxWidth: .infinity, alignment: .leading)
        }
      } else {
        FlatGroupContainer {
          ForEach(Array(channels.enumerated()), id: \.element.id) { idx, channel in
            if idx > 0 {
              FlatRowDivider()
            }
            channelRow(channel: channel, kind: kind, isActive: channel.id == activeID)
          }
        }
      }
    }
  }

  private func channelRow(channel: DeveloperChannel, kind: ProviderKind, isActive: Bool) -> some View {
    HStack(spacing: 12) {
      Button {
        guard !isActive else { return }
        AppHaptics.selection()
        Task {
          do {
            try await providers.setActiveProvider(kind: kind, channelID: channel.id)
            dialogAPI.showToast("已选用 \(localizedChannelTitle(channel))", tone: .success)
          } catch {
            dialogAPI.showToast(error.localizedDescription, tone: .error)
          }
        }
      } label: {
        HStack(spacing: 10) {
          ZStack {
            Circle()
              .strokeBorder(isActive ? AppDesign.accent : AppDesign.inkTertiary, lineWidth: 1.8)
              .background(Circle().fill(isActive ? AppDesign.accent : .clear))
              .frame(width: 20, height: 20)
            if isActive {
              KubaiLineIcon(.check, size: 10, strokeWidth: 2.6)
                .foregroundStyle(.white)
            }
          }

          VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 6) {
              Text(localizedChannelTitle(channel))
                .font(.body.weight(.medium))
                .foregroundStyle(AppDesign.ink)
                .lineLimit(1)

              if channel.isRealtimeProtocol {
                Text("实时语音")
                  .font(.caption2.weight(.semibold))
                  .foregroundStyle(AppDesign.teal)
                  .padding(.horizontal, 6)
                  .padding(.vertical, 1)
                  .background(Capsule().fill(AppDesign.teal.opacity(0.14)))
              } else if channel.isLocalEngine {
                Text("本地")
                  .font(.caption2.weight(.semibold))
                  .foregroundStyle(AppDesign.success)
                  .padding(.horizontal, 6)
                  .padding(.vertical, 1)
                  .background(Capsule().fill(AppDesign.success.opacity(0.14)))
              }
            }

            HStack(spacing: 6) {
              if !channel.model.isEmpty {
                Text(channel.model)
                  .font(.caption.monospaced())
                  .foregroundStyle(AppDesign.inkSecondary)
                  .lineLimit(1)
              }
              if !channel.isLocalEngine {
                Text(channel.hasAPIKey ? "已加密保存" : "未配置密钥")
                  .font(.caption2)
                  .foregroundStyle(channel.hasAPIKey ? AppDesign.success : .orange)
              }
            }
          }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
      }
      .buttonStyle(.plain)

      if !channel.isLocalEngine {
        Menu {
          Button {
            editingChannel = channel
            editorKind = kind
          } label: {
            Label("编辑", systemImage: "pencil")
          }

          Button {
            Task { await testChannel(channel) }
          } label: {
            Label("测试连接", systemImage: "bolt.horizontal")
          }

          Divider()

          Button(role: .destructive) {
            dialogAPI.confirm(
              title: "删除提供商与密钥",
              message: channel.title,
              confirmTitle: "删除"
            ) {
              Task {
                do {
                  try await providers.deleteChannel(kind: kind, id: channel.id)
                  dialogAPI.showToast("已删除", tone: .info)
                } catch {
                  dialogAPI.showToast(error.localizedDescription, tone: .error)
                }
              }
            }
          } label: {
            Label("删除", systemImage: "trash")
          }
        } label: {
          Group {
            if testingChannelID == channel.id {
              ProgressView()
                .controlSize(.small)
                .frame(width: 34, height: 34)
                .liquidGlassCircle(interactive: false)
            } else {
              KubaiLineIcon(.more, size: 16, strokeWidth: 2.0)
                .foregroundStyle(AppDesign.inkSecondary)
                .frame(width: 34, height: 34)
                .liquidGlassCircle(interactive: true)
            }
          }
          .frame(width: 44, height: 44)
          .contentShape(Rectangle())
        }
      }
    }
    .padding(.horizontal, 16)
    .padding(.vertical, 12)
  }

  private func testChannel(_ channel: DeveloperChannel) async {
    testingChannelID = channel.id
    defer { testingChannelID = nil }
    do {
      let resolvedKind = channel.kind ?? (config.isOmni ? .omni : .llm)
      let result = try await providers.testChannel(kind: resolvedKind, id: channel.id)
      dialogAPI.showToast(result.summary, tone: result.ok ? .success : .error)
    } catch {
      dialogAPI.showToast(error.localizedDescription, tone: .error)
    }
  }

  private func localizedChannelTitle(_ channel: DeveloperChannel) -> String {
    if let name = channel.name, !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
      return name
    }
    return localizedProviderDisplayTitle(channel.providerType)
  }
}

private func localizedProviderDisplayTitle(_ providerType: String) -> String {
  switch providerType {
  case "ios-sensevoice": return "本地离线语音模型"
  case "apple-speech": return "苹果系统语音"
  case "openai-realtime": return "OpenAI 实时语音"
  case "dashscope-realtime": return "通义千问实时语音"
  case "dashscope-realtime-legacy": return "通义千问实时语音（旧版）"
  case "bailian-qwen3-realtime": return "阿里云百炼实时语音"
  case "stepfun-realtime": return "阶跃星辰实时语音"
  case "custom", "openai-compatible": return "自定义兼容接口"
  case "custom_responses": return "自定义 Responses 接口"
  case "custom_messages": return "自定义 Messages 接口"
  default: return DeveloperProvider.displayTitle(for: providerType)
  }
}

extension ProviderKind: Identifiable {
  var id: String { rawValue }
}

// MARK: - High-Configuration Native Sheet for Add / Edit Provider

private struct ProviderEditorSheet: View {
  let kind: ProviderKind
  let existing: DeveloperChannel?
  let descriptors: [DeveloperProvider]
  @ObservedObject var providers: ProviderConfigUseCase
  @ObservedObject var dialogAPI: DialogAPI

  @State private var selectedProviderType: String
  @State private var name: String
  @State private var endpoint: String
  @State private var model: String
  @State private var apiKey = ""
  @State private var maskAPIKey = false
  @State private var activateOnSave = true
  @State private var fetchedModels: [String] = []
  @State private var fetchingModels = false
  @State private var saving = false
  @Environment(\.dismiss) private var dismiss

  init(
    kind: ProviderKind,
    existing: DeveloperChannel?,
    descriptors: [DeveloperProvider],
    providers: ProviderConfigUseCase,
    dialogAPI: DialogAPI
  ) {
    self.kind = kind
    self.existing = existing
    self.descriptors = descriptors
    self.providers = providers
    self.dialogAPI = dialogAPI

    let defaultDescriptor = descriptors.first(where: { $0.providerType != "ios-sensevoice" && $0.providerType != "apple-speech" }) ?? descriptors.first
    _selectedProviderType = State(initialValue: existing?.providerType ?? defaultDescriptor?.providerType ?? "openai")
    _name = State(initialValue: existing?.name ?? "")
    _endpoint = State(initialValue: existing?.endpoint ?? defaultDescriptor?.defaultEndpoint ?? "")
    _model = State(initialValue: existing?.model ?? defaultDescriptor?.defaultModel ?? "")
  }

  private var selectedDescriptor: DeveloperProvider? {
    descriptors.first { $0.providerType == selectedProviderType }
  }

  private var suggestedModels: [String] {
    if !fetchedModels.isEmpty { return fetchedModels }
    return selectedDescriptor?.staticModels ?? []
  }

  var body: some View {
    NavigationStack {
      Form {
        Section("提供商") {
          Picker("协议", selection: $selectedProviderType) {
            ForEach(descriptors) { descriptor in
              Text(localizedProviderDisplayTitle(descriptor.providerType)).tag(descriptor.providerType)
            }
          }
          .disabled(existing != nil)
          .onChange(of: selectedProviderType) { next in
            if existing == nil, let desc = descriptors.first(where: { $0.providerType == next }) {
              if let ep = desc.defaultEndpoint { endpoint = ep }
              if let dm = desc.defaultModel { model = dm }
            }
          }

          TextField("名称", text: $name)
          TextField("接口地址", text: $endpoint)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .keyboardType(.URL)
        }
        .listRowBackground(AppDesign.surface)

        Section("模型") {
          TextField("模型名称", text: $model)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()

          if !suggestedModels.isEmpty {
            ScrollView(.horizontal, showsIndicators: false) {
              LiquidGlassGroup(spacing: 8) {
                HStack(spacing: 8) {
                  ForEach(suggestedModels, id: \.self) { candidate in
                    let isSelected = model == candidate
                    Button {
                      AppHaptics.selection()
                      model = candidate
                    } label: {
                      Group {
                        if isSelected {
                          Text(candidate)
                            .font(.caption.monospaced().weight(.semibold))
                            .foregroundStyle(.white)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 6)
                            .liquidGlassProminent(tint: AppDesign.accent)
                        } else {
                          Text(candidate)
                            .font(.caption.monospaced())
                            .foregroundStyle(AppDesign.ink)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 6)
                            .liquidGlassCapsule(interactive: true)
                        }
                      }
                      .frame(minWidth: 44, minHeight: 44)
                      .contentShape(Rectangle())
                    }
                    .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
                  }
                }
                .padding(.vertical, 2)
              }
            }
          }

          if let existingID = existing?.id {
            Button {
              AppHaptics.selection()
              Task {
                fetchingModels = true
                defer { fetchingModels = false }
                do {
                  fetchedModels = try await providers.fetchChannelModels(kind: kind, id: existingID)
                } catch {
                  dialogAPI.showToast(error.localizedDescription, tone: .error)
                }
              }
            } label: {
              Text(fetchingModels ? "正在读取…" : "获取模型列表")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(AppDesign.accent)
                .padding(.horizontal, 12)
                .padding(.vertical, 7)
                .liquidGlassCapsule(interactive: !fetchingModels, tint: AppDesign.accent)
                .frame(minWidth: 44, minHeight: 44, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
            .disabled(fetchingModels)
          }
        }
        .listRowBackground(AppDesign.surface)

        Section("API 密钥") {
          HStack(spacing: 8) {
            Group {
              if maskAPIKey {
                SecureField(
                  existing?.hasAPIKey == true ? "API 密钥（已保存，留空保留）" : "API 密钥",
                  text: $apiKey
                )
              } else {
                TextField(
                  existing?.hasAPIKey == true ? "API 密钥（已保存，留空保留）" : "API 密钥",
                  text: $apiKey
                )
              }
            }
            .font(.body.monospaced())
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .keyboardType(.asciiCapable)
            .privacySensitive()

            if !apiKey.isEmpty {
              Button {
                AppHaptics.selection()
                apiKey = ""
              } label: {
                Image(systemName: "xmark.circle.fill")
                  .foregroundStyle(AppDesign.inkTertiary)
                  .frame(minWidth: 32, minHeight: 36)
                  .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
            }

            Button {
              AppHaptics.selection()
              maskAPIKey.toggle()
            } label: {
              Image(systemName: maskAPIKey ? "eye.slash" : "eye")
                .font(.subheadline)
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
                apiKey = pasted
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

          Toggle("保存后立即设为当前提供商", isOn: $activateOnSave)
        }
        .listRowBackground(AppDesign.surface)
      }
      .opaqueRouteSurface()
      .navigationTitle(existing == nil ? "添加提供商" : "提供商配置")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("保存") {
            Task { await save() }
          }
          .disabled(saving || model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
      }
    }
    .liquidGlassSheetPresentation()
  }

  private func save() async {
    saving = true
    defer { saving = false }
    do {
      let trimmedKey = apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
      try await providers.upsertChannel(
        id: existing?.id,
        kind: kind,
        providerType: selectedProviderType,
        name: name,
        endpoint: endpoint,
        model: model,
        apiKey: trimmedKey.isEmpty ? nil : trimmedKey,
        activate: activateOnSave
      )
      dialogAPI.showToast("已保存并同步至键盘", tone: .success)
      dismiss()
    } catch {
      dialogAPI.showToast(error.localizedDescription, tone: .error)
    }
  }
}
