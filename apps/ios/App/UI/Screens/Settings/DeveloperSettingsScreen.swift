import OpenLessShared
import SwiftUI
import UIKit

// MARK: - L2 Developer Settings Screen (P14: Traditional ASR+LLM/OpenAI Fast + Multimodal/Realtime Omni + Provider CRUD)

struct DeveloperSettingsScreen: View {
  @ObservedObject var controller: AppController
  @ObservedObject var providers: ProviderConfigUseCase
  @ObservedObject var voice: VoiceSessionUseCase
  let dialogAPI: DialogAPI

  @State private var editorKind: ProviderKind?
  @State private var editingChannel: DeveloperChannel?
  @State private var testingChannelID: String?
  @State private var addProviderPulses: [ProviderKind: Int] = [:]
  @State private var hasLoadedChannels = false
  @Environment(\.dismiss) private var dismiss
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.scenePhase) private var scenePhase

  init(
    controller: AppController,
    providers: ProviderConfigUseCase,
    dialogAPI: DialogAPI
  ) {
    self.controller = controller
    self.providers = providers
    self.voice = controller.voice
    self.dialogAPI = dialogAPI
  }

  private var config: DeveloperConfiguration { providers.configuration }

  private var isBusyForModeToggle: Bool {
    controller.isUpdatingDeveloperMode
      || testingChannelID != nil
      || providers.isMutating
      || providers.isTestingChannel
      || voice.phase.isBusy
      || voice.isPreparingEngine
      || voice.senseVoiceModelStatus.isDownloading
  }

  var body: some View {
    Group {
      if controller.developerMode {
        developerContent
      } else {
        ScrollView {
          FlatEmptyStateView(
            icon: .braces,
            title: "开发者模式",
            subtitle: "当前未开启开发者模式，请先在设置中开启并配置模型。"
          )
          .padding(AppDesign.Space.page)
          .padding(.top, 24)
        }
        .softScrollEdges()
      }
    }
    .opaqueRouteSurface()
    .navigationTitle("开发者模式")
    .navigationBarTitleDisplayMode(.inline)
    .sheet(item: $editorKind, onDismiss: {
      editingChannel = nil
    }) { kind in
      ProviderEditorSheet(
        kind: kind,
        existing: editingChannel,
        descriptors: config.providerDescriptors.filter { $0.kind == kind.rawValue && $0.supported },
        providers: providers,
        dialogAPI: dialogAPI
      )
    }
    .onChange(of: controller.developerMode) { enabled in
      if !enabled {
        editorKind = nil
        editingChannel = nil
        dismiss()
      }
    }
    .task(id: controller.developerMode) {
      guard controller.developerMode else {
        editorKind = nil
        editingChannel = nil
        return
      }
      if !config.channels.asr.isEmpty || !config.channels.llm.isEmpty || !config.omniConfigurations.isEmpty {
        hasLoadedChannels = true
        try? await Task.sleep(for: .milliseconds(180))
        guard !Task.isCancelled, controller.developerMode else { return }
      }
      await providers.refresh()
      guard !Task.isCancelled, controller.developerMode else { return }
      hasLoadedChannels = true
      await voice.refreshEngineAvailability()
    }
    .onChange(of: scenePhase) { phase in
      guard phase == .active, controller.developerMode else { return }
      Task {
        await providers.refresh()
        await voice.refreshEngineAvailability()
      }
    }
  }

  private var developerContent: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 0) {
        // Pipeline Mode Selector (Traditional ASR+LLM vs Multimodal/Realtime Omni)
        pipelineSection

        Group {
          if config.isOmni {
            channelSection(
              title: "全模态提供商",
              subtitle: "支持 OpenAI、通义千问等原生实时语音协议",
              kind: .omni,
              channels: config.omniConfigurations,
              activeID: config.active.omni
            )
            .padding(.top, AppDesign.Space.section)
            .transition(
              reduceMotion
                ? .opacity
                : .opacity.combined(with: .offset(y: 6))
            )
          } else {
            VStack(alignment: .leading, spacing: AppDesign.Space.section) {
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
            .padding(.top, AppDesign.Space.section)
            .transition(
              reduceMotion
                ? .opacity
                : .opacity.combined(with: .offset(y: 6))
            )
          }
        }
        .animation(
          AppDesign.Motion.resolve(AppDesign.Motion.easeOutDefault, reduceMotion: reduceMotion),
          value: config.isOmni
        )

        AnimatedHeightReveal(isExpanded: !(providers.error ?? "").isEmpty) {
          if let err = providers.error, !err.isEmpty {
            RigidCardContainer {
              HStack(spacing: 10) {
                Text(err)
                  .font(.caption)
                  .foregroundStyle(AppDesign.danger)
                  .frame(maxWidth: .infinity, alignment: .leading)
                Button("重试") {
                  AppHaptics.selection()
                  Task { await providers.refresh() }
                }
                .font(.caption.weight(.semibold))
                .foregroundStyle(AppDesign.accent)
                .disabled(providers.isLoading)
              }
              .padding(14)
            }
            .padding(.top, AppDesign.Space.section)
          }
        }

        exitDeveloperModeSection
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
      .animation(
        AppDesign.Motion.resolve(AppDesign.Motion.accordionOpen, reduceMotion: reduceMotion),
        value: config.channels.asr.count
      )
      .animation(
        AppDesign.Motion.resolve(AppDesign.Motion.accordionOpen, reduceMotion: reduceMotion),
        value: config.channels.llm.count
      )
      .animation(
        AppDesign.Motion.resolve(AppDesign.Motion.accordionOpen, reduceMotion: reduceMotion),
        value: config.omniConfigurations.count
      )
    }
    .softScrollEdges()
  }

  private var exitDeveloperModeSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatGroupContainer {
        WidthHoldingActionButton(
          title: "退出开发者模式",
          isBusy: controller.isUpdatingDeveloperMode,
          isEnabled: !isBusyForModeToggle,
          style: .glass(tint: AppDesign.danger),
          height: 46,
          font: .body.weight(.semibold),
          fullWidth: true
        ) {
          requestExitDeveloperMode()
        }
        .padding(12)
        .accessibilityIdentifier("developerMode.exit")
      }
      Text("在设置底部连续轻点三次版本号，确认开启开发者模式后，可配置 ASR、文字模型和全模态服务。密钥保存在本机 Keychain；开启模式不会自动请求模型。")
        .font(.caption)
        .foregroundStyle(AppDesign.inkSecondary)
        .padding(.horizontal, 6)
        .padding(.top, 8)
    }
    .padding(.top, AppDesign.Space.section)
  }

  private func requestExitDeveloperMode() {
    guard !controller.isUpdatingDeveloperMode, !controller.hasActiveBusinessOperation else {
      dialogAPI.showToast("请等待当前操作完成。", tone: .warning)
      return
    }
    dialogAPI.confirm(
      title: "退出开发者模式？",
      message: "在设置底部连续轻点三次版本号，确认开启开发者模式后，可配置 ASR、文字模型和全模态服务。密钥保存在本机 Keychain；开启模式不会自动请求模型。",
      confirmTitle: "退出开发者模式",
      destructive: false
    ) {
      Task { @MainActor in
        let result = await controller.setDeveloperMode(false)
        switch result {
        case .updated(false):
          editorKind = nil
          editingChannel = nil
          dialogAPI.showToast("已关闭开发者模式", tone: .info)
        case .busy:
          dialogAPI.showToast("请等待当前操作完成。", tone: .warning)
        case .updated(true), .unchanged:
          break
        }
      }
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

      DelayedSkeletonContainer(
        isLoading: !hasLoadedChannels,
        hasContent: !channels.isEmpty,
        placeholderMinHeight: 86
      ) {
        RigidCardContainer {
          VStack(alignment: .leading, spacing: 8) {
            SkeletonBlock(width: 140, height: 15, cornerRadius: 5)
            SkeletonBlock(width: 210, height: 12, cornerRadius: 4)
          }
          .padding(16)
          .frame(maxWidth: .infinity, minHeight: 86, alignment: .leading)
        }
        .modifier(SynchronizedSkeletonShimmerModifier())
      } content: {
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
            .frame(maxWidth: .infinity, minHeight: 86, alignment: .leading)
          }
        } else {
          FlatGroupContainer {
            ForEach(Array(channels.enumerated()), id: \.element.id) { idx, channel in
              if idx > 0 {
                FlatRowDivider()
              }
              channelRow(channel: channel, kind: kind, isActive: channel.isEnabled && channel.id == activeID)
            }
          }
        }
      }
    }
  }

  private func channelRow(channel: DeveloperChannel, kind: ProviderKind, isActive: Bool) -> some View {
    let isSenseVoice = channel.localSpeechEngine == .senseVoice
    let svStatus = voice.senseVoiceModelStatus

    return HStack(spacing: 12) {
      Button {
        guard !isActive else { return }
        AppHaptics.selection()
        if isSenseVoice && !svStatus.isInstalled {
          if svStatus.isDownloading {
            dialogAPI.showToast("离线模型正在下载中", tone: .info)
            return
          }
          dialogAPI.confirm(
            title: "下载离线语音模型",
            message: "该离线模型约 229 MB，需单独下载后才能启用。",
            confirmTitle: "下载"
          ) {
            Task {
              let ok = await voice.downloadSenseVoiceModel()
              guard ok else { return }
              do {
                try await providers.setActiveProvider(kind: kind, channelID: channel.id)
                dialogAPI.showToast("已选用 \(localizedChannelTitle(channel))", tone: .success)
              } catch {
                dialogAPI.showToast(error.localizedDescription, tone: .error)
              }
            }
          }
          return
        }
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
              } else if isSenseVoice && !svStatus.isInstalled {
                Text(svStatus.isDownloading ? "下载中" : "未下载")
                  .font(.caption2.weight(.semibold))
                  .foregroundStyle(svStatus.isDownloading ? AppDesign.accent : .orange)
                  .padding(.horizontal, 6)
                  .padding(.vertical, 1)
                  .background(
                    Capsule().fill(
                      svStatus.isDownloading ? AppDesign.accentSoft : Color.orange.opacity(0.14)
                    )
                  )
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
      .buttonStyle(FlatRowButtonStyle())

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
  private enum ContextWindowMode: String, Hashable {
    case useDefault
    case inheritGlobal
    case off
    case custom
  }

  let kind: ProviderKind
  let existing: DeveloperChannel?
  let descriptors: [DeveloperProvider]
  @ObservedObject var providers: ProviderConfigUseCase
  let dialogAPI: DialogAPI

  @State private var selectedProviderType: String
  @State private var name: String
  @State private var endpoint: String
  @State private var model: String
  @State private var apiKey = ""
  @State private var volcengineAppKey = ""
  @State private var volcengineAccessKey = ""
  @State private var contextWindowMode: ContextWindowMode
  @State private var contextWindowMinutesText: String
  @State private var maskAPIKey = false
  @State private var activateOnSave = true
  @State private var fetchedModels: [String] = []
  @State private var fetchingModels = false
  @State private var fetchModelsError: String?
  @State private var saving = false
  @Environment(\.dismiss) private var dismiss
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.scenePhase) private var scenePhase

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
    if let existing, kind == .llm {
      if let minutes = existing.polishContextWindowMinutes {
        _contextWindowMode = State(initialValue: minutes == 0 ? .off : .custom)
        _contextWindowMinutesText = State(initialValue: String(minutes))
      } else {
        _contextWindowMode = State(initialValue: .inheritGlobal)
        _contextWindowMinutesText = State(initialValue: "")
      }
    } else {
      _contextWindowMode = State(initialValue: .useDefault)
      _contextWindowMinutesText = State(initialValue: "")
    }
    _fetchedModels = State(initialValue: existing.flatMap { providers.cachedModels(for: kind, id: $0.id) } ?? [])
  }

  private var selectedDescriptor: DeveloperProvider? {
    descriptors.first { $0.providerType == selectedProviderType }
  }

  private var suggestedModels: [String] {
    if !fetchedModels.isEmpty { return fetchedModels }
    return selectedDescriptor?.staticModels ?? []
  }

  private var existingModelFetchKey: String? {
    guard let existing, !existing.isLocalEngine else { return nil }
    return "\(kind.rawValue)|\(existing.id)|\(existing.providerType)|\(existing.endpoint)|\(existing.hasAPIKey)"
  }

  private var isVolcengineASR: Bool {
    kind == .asr && selectedProviderType == "volcengine"
  }

  private var defaultContextWindowLabel: String {
    let defaultLimit = providers.configuration.defaultPolishContextWindowMinutes(for: selectedProviderType)
    if defaultLimit == 0 {
      return NSLocalizedString("默认（关闭）", comment: "")
    }
    if let defaultLimit {
      return String(format: NSLocalizedString("默认（%lld 分钟）", comment: ""), Int64(defaultLimit))
    }
    return NSLocalizedString("默认（继承全局）", comment: "")
  }

  private var contextWindowValidationError: String? {
    guard kind == .llm, contextWindowMode == .custom else { return nil }
    switch PolishContextWindowPolicy.validateInput(contextWindowMinutesText) {
    case .success:
      return nil
    case .failure(let error):
      return error.localizedDescription
    }
  }

  private var resolvedPolishContextWindowOverride: PolishContextWindowOverride? {
    guard kind == .llm else { return .unchanged }
    switch contextWindowMode {
    case .useDefault:
      return .unchanged
    case .inheritGlobal:
      return .inheritGlobal
    case .off:
      return .minutes(0)
    case .custom:
      switch PolishContextWindowPolicy.validateInput(contextWindowMinutesText) {
      case .success(let value):
        return value.map(PolishContextWindowOverride.minutes) ?? .inheritGlobal
      case .failure:
        return nil
      }
    }
  }

  private var contextWindowStatusHint: String {
    let global = providers.configuration.polishContextWindowMinutes
    let selectedMinutes: Int?
    switch contextWindowMode {
    case .useDefault:
      selectedMinutes = providers.configuration.defaultPolishContextWindowMinutes(for: selectedProviderType)
    case .inheritGlobal:
      selectedMinutes = nil
    case .off:
      selectedMinutes = 0
    case .custom:
      selectedMinutes = (try? PolishContextWindowPolicy.validateInput(contextWindowMinutesText).get()) ?? nil
    }
    let effective = PolishContextWindowPolicy.effectiveMinutes(global: global, channel: selectedMinutes)
    if global == 0 {
      return NSLocalizedString("全局已关闭，当前实际关闭（0 分钟）", comment: "")
    }
    if selectedMinutes == 0 {
      return NSLocalizedString("当前渠道已关闭（0 分钟）", comment: "")
    }
    if let global, let selectedMinutes, selectedMinutes > global {
      return String(format: NSLocalizedString("受全局上限限制，实际生效 %lld 分钟", comment: ""), Int64(global))
    }
    if let effective {
      return String(format: NSLocalizedString("实际生效上限：%lld 分钟", comment: ""), Int64(effective))
    }
    return NSLocalizedString("留空继承全局，0 关闭，1–60 分钟", comment: "")
  }

  private var hasUnsavedChanges: Bool {
    if !apiKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return true }
    if !volcengineAppKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return true }
    if !volcengineAccessKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return true }
    if let existing {
      let initialContextWindow = existing.polishContextWindowMinutes.map(PolishContextWindowOverride.minutes) ?? .inheritGlobal
      let contextWindowChanged = kind == .llm && resolvedPolishContextWindowOverride != initialContextWindow
      return name != (existing.name ?? "")
        || endpoint != existing.endpoint
        || model != existing.model
        || contextWindowChanged
    }
    if kind == .llm && contextWindowMode != .useDefault { return true }
    return !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      || !endpoint.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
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

          if let existingID = existing?.id, existing?.isLocalEngine != true {
            if fetchingModels {
              HStack(spacing: 8) {
                CompactRingSpinner(color: AppDesign.accent, size: 12)
                Text("正在获取可用模型…")
                  .font(.caption)
                  .foregroundStyle(AppDesign.inkSecondary)
              }
              .padding(.vertical, 2)
            } else if let fetchModelsError, !fetchModelsError.isEmpty {
              VStack(alignment: .leading, spacing: 6) {
                FieldMessageSlot(error: fetchModelsError)
                WidthHoldingActionButton(
                  title: "重试获取模型",
                  isBusy: fetchingModels,
                  style: .glass(tint: AppDesign.accent),
                  height: 32,
                  horizontalPadding: 12,
                  font: .caption.weight(.semibold)
                ) {
                  Task { await loadModels(for: existingID, force: true) }
                }
              }
            }
          }
        }
        .listRowBackground(AppDesign.surface)

        if kind == .llm {
          Section {
            Picker("历史记录", selection: $contextWindowMode) {
              if existing == nil {
                Text(defaultContextWindowLabel).tag(ContextWindowMode.useDefault)
              }
              Text("继承全局").tag(ContextWindowMode.inheritGlobal)
              Text("关闭（0 分钟）").tag(ContextWindowMode.off)
              Text("自定义（1–60 分钟）").tag(ContextWindowMode.custom)
            }
            .pickerStyle(.menu)
            .accessibilityIdentifier("providerEditor.contextWindowMode")

            if contextWindowMode == .custom {
              TextField("1–60 分钟", text: $contextWindowMinutesText)
                .font(.body.monospaced())
                .keyboardType(.numberPad)
                .autocorrectionDisabled()
                .accessibilityIdentifier("providerEditor.contextWindowMinutes")
            }

            FieldMessageSlot(
              error: contextWindowValidationError,
              hint: contextWindowStatusHint,
              lines: 2
            )
          } header: {
            Text("润色历史上限")
          } footer: {
            Text("小模型可能误带入上一轮历史内容；本渠道仅在全局上限内生效（取较小值），不会绕过全局关闭。")
          }
          .listRowBackground(AppDesign.surface)
        }

        Section("API 密钥") {
          if isVolcengineASR {
            TextField(
              existing?.hasAPIKey == true ? "App ID (saved, leave blank to keep)" : "App ID",
              text: $volcengineAppKey
            )
            .font(.body.monospaced())
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .keyboardType(.asciiCapable)
            .privacySensitive()

            Group {
              if maskAPIKey {
                SecureField(
                  existing?.hasAPIKey == true ? "Access Token (saved, leave blank to keep)" : "Access Token",
                  text: $volcengineAccessKey
                )
              } else {
                TextField(
                  existing?.hasAPIKey == true ? "Access Token (saved, leave blank to keep)" : "Access Token",
                  text: $volcengineAccessKey
                )
              }
            }
            .font(.body.monospaced())
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .keyboardType(.asciiCapable)
            .privacySensitive()
          } else {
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
                  KubaiLineIcon(.xmark, size: 13, strokeWidth: 2.2)
                    .foregroundStyle(AppDesign.inkTertiary)
                    .frame(minWidth: 36, minHeight: 44)
                    .contentShape(Rectangle())
                }
                .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.90))
                .accessibilityLabel("清空")
              }

              Button {
                AppHaptics.selection()
                maskAPIKey.toggle()
              } label: {
                KubaiLineIcon(maskAPIKey ? .eyeSlash : .eye, size: 17, strokeWidth: 1.85)
                  .foregroundStyle(AppDesign.inkSecondary)
                  .frame(minWidth: 36, minHeight: 44)
                  .contentShape(Rectangle())
              }
              .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.90))
              .accessibilityLabel(maskAPIKey ? "显示密钥" : "隐藏密钥")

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
          }

          Toggle("保存后立即设为当前提供商", isOn: $activateOnSave)
        }
        .listRowBackground(AppDesign.surface)
      }
      .animation(
        AppDesign.Motion.resolve(AppDesign.Motion.accordionOpen, reduceMotion: reduceMotion),
        value: suggestedModels.isEmpty
      )
      .animation(
        AppDesign.Motion.resolve(AppDesign.Motion.accordionOpen, reduceMotion: reduceMotion),
        value: isVolcengineASR
      )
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
          .disabled(
            saving
              || (!isVolcengineASR && model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
              || contextWindowValidationError != nil
          )
        }
      }
    }
    .sheetContentEntrance()
    .liquidGlassSheetPresentation()
    .interactiveDismissDisabled(saving || hasUnsavedChanges)
    .task(id: existingModelFetchKey) {
      guard let existing, !existing.isLocalEngine else { return }
      await loadModels(for: existing.id, force: false)
    }
    .onChange(of: scenePhase) { phase in
      guard phase == .active, fetchModelsError != nil, let existing, !existing.isLocalEngine else { return }
      Task { await loadModels(for: existing.id, force: true) }
    }
  }

  private func loadModels(for channelID: String, force: Bool) async {
    guard !fetchingModels else { return }
    fetchingModels = true
    fetchModelsError = nil
    defer { fetchingModels = false }
    do {
      let models = try await providers.loadChannelModels(kind: kind, id: channelID, force: force)
      guard !Task.isCancelled else { return }
      fetchedModels = models
    } catch is CancellationError {
      return
    } catch {
      guard !Task.isCancelled else { return }
      fetchModelsError = error.localizedDescription
    }
  }

  private func save() async {
    guard let contextWindowOverride = resolvedPolishContextWindowOverride else {
      dialogAPI.showToast(
        contextWindowValidationError ?? PolishContextWindowPolicy.ValidationError.invalidRange.localizedDescription,
        tone: .error
      )
      return
    }
    saving = true
    defer { saving = false }
    do {
      let trimmedKey = apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
      var extraCredentials: [String: String] = [:]
      if isVolcengineASR {
        let appKey = volcengineAppKey.trimmingCharacters(in: .whitespacesAndNewlines)
        let accessKey = volcengineAccessKey.trimmingCharacters(in: .whitespacesAndNewlines)
        if !appKey.isEmpty { extraCredentials["volcengine.app_key"] = appKey }
        if !accessKey.isEmpty { extraCredentials["volcengine.access_key"] = accessKey }
      }
      try await providers.upsertChannel(
        id: existing?.id,
        kind: kind,
        providerType: selectedProviderType,
        name: name,
        endpoint: endpoint,
        model: model,
        apiKey: isVolcengineASR || trimmedKey.isEmpty ? nil : trimmedKey,
        extraCredentials: extraCredentials,
        polishContextWindow: contextWindowOverride,
        activate: activateOnSave
      )
      dialogAPI.showToast("已保存并同步至键盘", tone: .success)
      dismiss()
    } catch {
      dialogAPI.showToast(error.localizedDescription, tone: .error)
    }
  }
}
