import OpenLessShared
import SwiftUI

struct DeveloperSettingsView: View {
  @ObservedObject var controller: AppController
  var isPresentedInSheet: Bool = false
  var onModelConfigured: (@MainActor () -> Void)? = nil

  @ObservedObject private var dialogAPI = DialogAPI.shared
  @ObservedObject private var settings: DeveloperSettings
  @State private var retryingConfiguration = false
  @Environment(\.scenePhase) private var scenePhase
  @Environment(\.dismiss) private var dismiss
  @State private var pipeline = "traditional"
  @State private var polish = false
  @State private var hydratedDraft = false

  init(controller: AppController, isPresentedInSheet: Bool = false, onModelConfigured: (@MainActor () -> Void)? = nil) {
    self.controller = controller
    self.isPresentedInSheet = isPresentedInSheet
    self.onModelConfigured = onModelConfigured
    _settings = ObservedObject(wrappedValue: controller.developer)
  }

  var body: some View {
    VStack(spacing: 0) {
      if isPresentedInSheet {
        HStack {
          Color.clear.frame(width: 44, height: 44)
          Spacer()
          Text("开发者模式").font(.system(size: 17, weight: .semibold))
          Spacer()
          LiquidGlassCircleButton(
            icon: .check,
            size: 44,
            iconSize: 18,
            strokeWidth: 2.3,
            primaryFill: true,
            label: "完成"
          ) {
            dismiss()
          }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
      } else {
        LiquidGlassSubpageNavBar(title: "开发者模式")
      }

      ScrollView {
        VStack(alignment: .leading, spacing: 20) {
          if let configuration = settings.configuration {
            SettingsCard(title: "处理方式") {
              VStack(alignment: .leading, spacing: 14) {
                OpenLessSegmentedControl(
                  items: [("traditional", "语音转写"), ("multimodal", "音频模型")],
                  selection: $pipeline,
                  hapticsEnabled: controller.preferences.haptics
                )
                .accessibilityIdentifier("pipelinePicker")

                if pipeline == "traditional" {
                  Toggle("自动润色", isOn: $polish)
                    .tint(AppDesign.accent)
                    .accessibilityIdentifier("enablePolish")
                    .onChange(of: polish) { next in
                      guard hydratedDraft, settings.configuration?.polishEnabled != next else { return }
                      commitPipelineChange(pipelineMode: pipeline, polishEnabled: next)
                    }
                }

                Button("保存处理方式") {
                  commitPipelineChange(pipelineMode: pipeline, polishEnabled: polish)
                }
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(AppDesign.accent)
                .accessibilityIdentifier("savePipeline")
              }
              .padding(16)
              .onChange(of: pipeline) { next in
                guard hydratedDraft, settings.configuration?.preferences.pipelineMode != next else { return }
                commitPipelineChange(pipelineMode: next, polishEnabled: polish)
              }
            }

            if pipeline == "traditional" {
              channelSection("语音识别", kind: "asr", channels: configuration.channels.asr, active: configuration.active.asr)
              channelSection("文字处理", kind: "llm", channels: configuration.channels.llm, active: configuration.active.llm)
            } else {
              channelSection("音频模型", kind: "omni", channels: configuration.omniConfigurations, active: configuration.active.omni)
            }
          } else if settings.error != nil {
            EmptyState(
              illustration: .alert,
              size: .page,
              title: "无法读取模型配置",
              message: "本地提供商与密钥未受影响，请重试。",
              actionTitle: "重试",
              actionSecondary: true,
              retrying: retryingConfiguration
            ) {
              Task {
                retryingConfiguration = true
                await settings.refresh()
                retryingConfiguration = false
              }
            }
          }

          // Dual-mode voice capture route & runtime diagnostics
          SettingsCard(title: "语音采集诊断") {
            let captureDiag = controller.voiceCaptureDiagnostics
            VStack(alignment: .leading, spacing: 12) {
              NavigationLink {
                SettingsOptionSelectionView(
                  title: "采集通道偏好",
                  options: VoiceCaptureRoutePreference.allCases.map { .init(value: $0, title: $0.title, localized: true) },
                  selection: $controller.preferences.voiceCaptureRoute,
                  hapticsEnabled: controller.preferences.haptics
                )
              } label: {
                HStack(spacing: 10) {
                  Text("采集通道偏好").foregroundStyle(.primary)
                  Spacer(minLength: 8)
                  Text(LocalizedStringKey(controller.preferences.voiceCaptureRoute.title))
                    .font(.body)
                    .foregroundStyle(AppDesign.ink2)
                    .lineLimit(1)
                  KubaiIconView(.chevR, size: 15, strokeWidth: 2.1, color: AppDesign.ink3)
                }
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
              .accessibilityIdentifier("voiceCaptureRoutePicker")

              Divider()

              HStack {
                Text("当前采集模式").foregroundStyle(AppDesign.ink2).font(.footnote)
                Spacer()
                Text(LocalizedStringKey(captureModeLabel(captureDiag.activeMode)))
                  .font(.footnote.weight(.medium))
                  .foregroundStyle(.primary)
              }

              HStack {
                Text("WKWebView 熔断状态").foregroundStyle(AppDesign.ink2).font(.footnote)
                Spacer()
                Text(LocalizedStringKey(captureDiag.wkWebViewCircuitBroken ? "已熔断（自动降级 PiP）" : "正常"))
                  .font(.footnote.weight(.medium))
                  .foregroundStyle(captureDiag.wkWebViewCircuitBroken ? AppDesign.danger : AppDesign.success)
              }

              if let reason = captureDiag.lastFallbackReason, !reason.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                  Text("最近降级原因").font(.caption).foregroundStyle(AppDesign.ink2)
                  Text(verbatim: reason)
                    .font(.caption.monospaced())
                    .foregroundStyle(AppDesign.ink2)
                    .textSelection(.enabled)
                }
              }

              HStack(spacing: 16) {
                Button("刷新诊断") {
                  controller.collectDiagnostics()
                }
                .font(.footnote.weight(.medium))
                .foregroundStyle(AppDesign.accent)

                if captureDiag.wkWebViewCircuitBroken || captureDiag.lastFallbackReason != nil {
                  Button("重置熔断状态") {
                    controller.resetVoiceCaptureFallback()
                    controller.collectDiagnostics()
                  }
                  .font(.footnote.weight(.medium))
                  .foregroundStyle(AppDesign.danger)
                  .accessibilityIdentifier("resetVoiceCaptureFallback")
                }
                Spacer()
              }

              if !controller.diagnostics.isEmpty {
                Text(verbatim: controller.diagnostics)
                  .font(.caption.monospaced())
                  .foregroundStyle(AppDesign.ink2)
                  .textSelection(.enabled)
              }
            }
            .padding(16)
          }

          if settings.error != nil && settings.configuration != nil {
            Text("暂时未能完成，请检查设置后重试。")
              .font(.footnote)
              .foregroundStyle(AppDesign.ink2)
              .frame(maxWidth: .infinity, alignment: .leading)
              .productCard(padding: 14)
              .accessibilityIdentifier("developerError")
          }

          Button(role: .destructive) {
            confirmExitDeveloper()
          } label: {
            Text("重载并退出开发者模式")
              .foregroundStyle(AppDesign.danger)
              .frame(maxWidth: .infinity, minHeight: 48, alignment: .leading)
              .padding(.horizontal, 16)
              .contentShape(Rectangle())
          }
          .buttonStyle(.plain)
          .groupedInsetCard()
          .accessibilityIdentifier("exitDeveloperMode")
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 8)
        .padding(.bottom, 24)
      }
      .dockScrollClearance()
    }
    .disabled(controller.restarting)
    .background(AppDesign.canvas)
    .background(InteractivePopEnabler().frame(width: 0, height: 0))
    .navigationBarBackButtonHidden(true)
    .toolbar(.hidden, for: .navigationBar)
    .onAppear {
      syncDraft()
    }
    .task(id: scenePhase) {
      if scenePhase == .active { await settings.refresh() }
    }
    .onChange(of: settings.configuration?.preferences.pipelineMode) { _ in syncDraft() }
    .onChange(of: settings.configuration?.polishEnabled) { _ in syncDraft() }
  }

  private func captureModeLabel(_ mode: VoiceCaptureMode) -> String {
    switch mode {
    case .wkWebView: "WKWebView 独立进程"
    case .pip: "PiP 后台保活"
    case .unavailable: "待机"
    }
  }

  private func syncDraft() {
    guard let configuration = settings.configuration else { return }
    hydratedDraft = false
    pipeline = configuration.preferences.pipelineMode
    polish = configuration.polishEnabled
    DispatchQueue.main.async { hydratedDraft = true }
  }

  private func commitPipelineChange(pipelineMode: String, polishEnabled: Bool) {
    Task { @MainActor in
      if await settings.perform([
        "action": "updateSettings",
        "pipelineMode": pipelineMode,
        "polishEnabled": polishEnabled,
      ]) {
        notifyIfTextModelReady()
      } else {
        syncDraft()
        DialogAPI.shared.showTransientNotice("保存未完成，请重试。", isError: true)
      }
    }
  }

  private func notifyIfTextModelReady() {
    guard isPresentedInSheet,
          let cfg = settings.configuration,
          cfg.developerMode,
          cfg.preferences.pipelineMode == "traditional",
          cfg.credentialsStatus.llmConfigured else { return }
    onModelConfigured?()
  }

  private func confirmExitDeveloper() {
    Task { @MainActor in
      let accepted = await dialogAPI.confirm(
        "dev.toggle",
        title: "退出开发者模式？",
        message: "退出将切换回默认本机识别并重载应用。",
        confirmTitle: "重载并退出",
        destructive: true
      )
      if accepted {
        await controller.reloadDeveloperMode(false)
      }
    }
  }

  @ViewBuilder
  private func channelSection(_ title: String, kind: String, channels: [DeveloperChannel], active: String) -> some View {
    SettingsCard(title: title) {
      if channels.isEmpty {
        EmptyState(size: .row, title: "尚未添加提供商")
      } else {
        ForEach(Array(channels.enumerated()), id: \.element.id) { index, channel in
          if index > 0 { Divider().padding(.leading, 16) }
          HStack(spacing: 12) {
            NavigationLink {
              ProviderEditor(
                settings: settings,
                kind: kind,
                channel: channel,
                autoActivateIfUnconfigured: isPresentedInSheet && kind == "llm",
                onSaved: { notifyIfTextModelReady() }
              )
            } label: {
              VStack(alignment: .leading, spacing: 3) {
                Text(channel.title)
                  .font(.body)
                  .foregroundStyle(.primary)
                  .lineLimit(1)
                Text(channel.model.isEmpty ? channel.providerType : channel.model)
                  .font(.caption.monospaced())
                  .foregroundStyle(AppDesign.ink2)
                  .lineLimit(1)
              }
              .frame(maxWidth: .infinity, alignment: .leading)
              .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            FixedActionPill(
              title: channel.id == active ? "已选用" : "使用",
              active: channel.id == active,
              disabled: channel.id == active || channel.supported == false,
              width: 74
            ) {
              Task {
                if await settings.perform(["action": "setActive", "kind": kind, "channelID": channel.id]),
                   kind == "llm" {
                  notifyIfTextModelReady()
                }
              }
            }
          }
          .padding(.horizontal, 16)
          .padding(.vertical, 10)
        }
      }
      if kind != "omni" {
        Divider().padding(.leading, 16)
        NavigationLink {
          ProviderEditor(
            settings: settings,
            kind: kind,
            channel: nil,
            autoActivateIfUnconfigured: isPresentedInSheet && kind == "llm",
            onSaved: { notifyIfTextModelReady() }
          )
        } label: {
          HStack {
            Text("添加提供商").foregroundStyle(AppDesign.accent)
            Spacer()
            KubaiIconView(.chevR, size: 14, strokeWidth: 2, color: AppDesign.ink3)
          }
          .padding(.horizontal, 16)
          .frame(minHeight: 48)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("addProvider-" + kind)
      }
    }
  }
}

private struct ProviderEditor: View {
  @ObservedObject var settings: DeveloperSettings
  let kind: String
  let channel: DeveloperChannel?
  var autoActivateIfUnconfigured: Bool = false
  var onSaved: (@MainActor () -> Void)? = nil
  @Environment(\.dismiss) private var dismiss
  @ObservedObject private var dialogAPI = DialogAPI.shared
  @State private var providerType = ""
  @State private var name = ""
  @State private var endpoint = ""
  @State private var model = ""
  @State private var apiKey = ""
  @State private var extra: [String: String] = [:]
  @State private var modelOptions: [String] = []
  @State private var connectionResult: String?
  @State private var testingConnection = false
  @State private var loadingModels = false
  @State private var savingChannel = false

  private var providers: [DeveloperProvider] {
    settings.configuration?.providerDescriptors.filter { $0.kind == kind && $0.supported } ?? []
  }
  private var selected: DeveloperProvider? { providers.first { $0.providerType == providerType } }
  private var isNative: Bool { ["ios-sensevoice", "apple-speech"].contains(providerType) }

  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassSubpageNavBar(title: channel == nil ? "添加提供商" : "提供商配置")

      Form {
        Section("提供商") {
          Picker("协议", selection: $providerType) {
            ForEach(providers) { Text($0.title).tag($0.providerType) }
          }
          .pickerStyle(.navigationLink)
          .disabled(channel != nil)
          .accessibilityIdentifier("providerType")
          TextField("名称", text: $name)
            .accessibilityIdentifier("providerName")
        }

        if !isNative {
          Section("连接配置") {
            TextField("API 地址", text: $endpoint)
              .keyboardType(.URL)
              .textInputAutocapitalization(.never)
              .autocorrectionDisabled()
              .accessibilityIdentifier("providerEndpoint")
            TextField("模型 ID", text: $model)
              .textInputAutocapitalization(.never)
              .autocorrectionDisabled()
              .accessibilityIdentifier("providerModel")
            SecureField(channel?.hasAPIKey == true ? "API Key（已保存，留空保留）" : "API Key", text: $apiKey)
              .textInputAutocapitalization(.never)
              .autocorrectionDisabled()
              .accessibilityIdentifier("providerAPIKey")
            if let channel {
              Button {
                loadingModels = true
                Task {
                  modelOptions = await settings.models(kind: kind, channelID: channel.id)
                  loadingModels = false
                }
              } label: {
                HStack(spacing: 8) {
                  Text("获取模型列表")
                  Spacer()
                  if loadingModels { ProgressView().controlSize(.small) }
                }
              }
              .disabled(loadingModels || settings.busy)
              if !modelOptions.isEmpty {
                Picker("可用模型", selection: $model) {
                  ForEach(modelOptions, id: \.self) { Text($0).tag($0) }
                }
                .pickerStyle(.navigationLink)
              }
            }
          }

          if !credentialFields.isEmpty {
            Section("额外认证字段") {
              ForEach(credentialFields, id: \.0) { account, title in
                SecureField(
                  title + "（留空保留）",
                  text: Binding(get: { extra[account] ?? "" }, set: { extra[account] = $0 })
                )
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
              }
            }
          }

          if let channel {
            Section {
              HStack {
                Button {
                  testingConnection = true
                  connectionResult = nil
                  Task {
                    let ok = await settings.validate(kind: kind, channelID: channel.id)
                    testingConnection = false
                    connectionResult = ok ? "连接成功" : nil
                  }
                } label: {
                  HStack(spacing: 8) {
                    Text("测试连接")
                    if testingConnection { ProgressView().controlSize(.small) }
                  }
                }
                .disabled(testingConnection || settings.busy)
                Spacer()
                if let connectionResult {
                  Text(LocalizedStringKey(connectionResult))
                    .font(.footnote.weight(.medium))
                    .foregroundStyle(AppDesign.success)
                }
              }
            }
          }
        }

        if settings.error != nil {
          Section {
            Text("暂时未能完成，请检查设置后重试。")
              .foregroundStyle(AppDesign.ink2)
              .font(.footnote)
          }
        }

        Section {
          Button {
            savingChannel = true
            Task {
              await save()
              savingChannel = false
            }
          } label: {
            HStack(spacing: 8) {
              Text("保存")
                .fontWeight(.semibold)
              if savingChannel { ProgressView().controlSize(.small) }
            }
          }
          .disabled(selected == nil || name.trimmingCharacters(in: .whitespaces).isEmpty || savingChannel || settings.busy)
          .accessibilityIdentifier("saveProvider")
          if let channel, kind != "omni" {
            Button("删除提供商与密钥", role: .destructive) {
              Task { @MainActor in
                let accepted = await dialogAPI.confirm(
                  "provider.delete",
                  title: "删除提供商？",
                  message: "将移除此配置及本机保存的密钥。",
                  confirmTitle: "删除",
                  destructive: true
                )
                guard accepted else { return }
                if await settings.perform(["action": "deleteChannel", "kind": kind, "channelID": channel.id]) {
                  dismiss()
                }
              }
            }
          }
        }
      }
      .scrollContentBackground(.hidden)
    }
    .background(AppDesign.canvas)
    .background(InteractivePopEnabler().frame(width: 0, height: 0))
    .navigationBarBackButtonHidden(true)
    .toolbar(.hidden, for: .navigationBar)
    .onAppear {
      providerType = channel?.providerType ?? providers.first?.providerType ?? ""
      name = channel?.title ?? selected?.title ?? ""
      endpoint = channel?.endpoint ?? selected?.defaultEndpoint ?? ""
      model = channel?.model ?? selected?.defaultModel ?? ""
      modelOptions = selected?.staticModels ?? []
    }
    .onChange(of: providerType) { _ in
      guard channel == nil else { return }
      name = selected?.title ?? providerType
      endpoint = selected?.defaultEndpoint ?? ""
      model = selected?.defaultModel ?? ""
      apiKey = ""
      extra = [:]
    }
    .onDisappear { apiKey = ""; extra = [:] }
  }

  private func save() async {
    if !isNative {
      guard let url = URL(string: endpoint), ["https", "http"].contains(url.scheme), url.host != nil else {
        settings.error = "请输入有效的 HTTP 或 HTTPS API 地址。"
        return
      }
    }
    var value: [String: Any] = [
      "action": "saveChannel",
      "kind": kind,
      "providerType": providerType,
      "name": name,
      "endpoint": endpoint,
      "model": model,
      "credentialFields": extra.filter { !$0.value.isEmpty },
    ]
    if let channel { value["channelID"] = channel.id }
    if !apiKey.isEmpty { value["apiKey"] = apiKey }
    let previousIDs = Set((settings.configuration?.channels.llm ?? []).map(\.id))
    if await settings.perform(value) {
      if autoActivateIfUnconfigured && settings.configuration?.credentialsStatus.llmConfigured != true {
        let targetID: String?
        if let existing = channel?.id {
          targetID = existing
        } else {
          targetID = settings.configuration?.channels.llm.first(where: { !previousIDs.contains($0.id) })?.id
            ?? settings.configuration?.channels.llm.last?.id
        }
        if let targetID {
          _ = await settings.perform(["action": "setActive", "kind": kind, "channelID": targetID])
        }
      }
      apiKey = ""
      extra = [:]
      dismiss()
      onSaved?()
    }
  }

  private var credentialFields: [(String, String)] {
    switch providerType {
    case "volcengine":
      [
        ("volcengine.app_key", "App Key"),
        ("volcengine.access_key", "Access Key"),
        ("volcengine.resource_id", "Resource ID"),
        ("volcengine.service", "Service"),
        ("volcengine.auth_mode", "Auth Mode"),
        ("volcengine.api_key", "API Key"),
      ]
    case "iflytek": [("xfyun.app_id", "App ID"), ("xfyun.api_key", "API Key")]
    case "tencent-cloud":
      [
        ("tencent_cloud.app_id", "App ID"),
        ("tencent_cloud.secret_id", "Secret ID"),
        ("tencent_cloud.secret_key", "Secret Key"),
      ]
    default: []
    }
  }
}
