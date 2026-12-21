import OpenLessShared
import SwiftUI

// MARK: - L2 Voice Settings Screen (P11: Complementary Capture, PiP Keep-Alive, Dual Local Engines, Dynamic Locale & Asset Prep)

struct VoiceSettingsScreen: View {
  @ObservedObject var voice: VoiceSessionUseCase
  @ObservedObject var providers: ProviderConfigUseCase
  @ObservedObject var permissions: IOSPermissionStore
  let router: AppRouter
  let dialogAPI: DialogAPI

  @State private var enginePulses: [LocalSpeechEngineKind: Int] = [:]
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var selectedEngine: LocalSpeechEngineKind? {
    if providers.configuration.isOmni {
      return nil
    }
    if let coreLocal = LocalSpeechEngineKind.from(providerID: providers.configuration.active.asr) {
      return coreLocal
    }
    return providers.configuration.activeASR?.isLocalEngine == true
      ? voice.preferences.preferredLocalEngine
      : nil
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        // 1. Dual On-Device Speech Engine Selector (Apple SpeechAnalyzer ANE vs SenseVoice-Small 228MB)
        localEngineSection

        // 2. Native System Permissions (Microphone + Apple Speech only when required)
        systemPermissionsSection

        // 3. Dynamic Speech Language & Model/System Asset Preparation
        localeAndAssetSection

        // 4. Automatic Complementary Capture (WebView + PiP)
        complementaryCaptureSection

        // 5. PiP Hidden Keep-Alive Controls
        pipKeepAliveSection

        // 6. Audio Enhancement / Noise Reduction Link
        enhancementSection
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges()
    .opaqueRouteSurface()
    .navigationTitle("语音识别")
    .navigationBarTitleDisplayMode(.inline)
    .task {
      _ = await permissions.refresh()
      await voice.refreshEngineAvailability()
    }
  }

  // MARK: - Native System Permissions (Microphone vs Apple Speech Recognition)

  private var systemPermissionsSection: some View {
    let snap = permissions.snapshot
    return VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "系统权限")
      FlatGroupContainer {
        microphonePermissionRow(status: snap.microphone)
        FlatRowDivider()
        speechRecognitionPermissionRow(requirement: snap.speechRecognition)
      }
    }
  }

  private func microphonePermissionRow(status: SystemPermissionStatus) -> some View {
    HStack(spacing: 12) {
      VStack(alignment: .leading, spacing: 3) {
        Text("麦克风权限")
          .font(.body)
          .foregroundStyle(AppDesign.ink)
        Text(microphoneStatusSubtitle(status))
          .font(.caption)
          .foregroundStyle(permissionStatusColor(status))
          .lineLimit(2)
      }

      Spacer(minLength: 8)

      switch status {
      case .granted:
        KubaiLineIcon(.checkCircle, size: 20)
          .foregroundStyle(AppDesign.success)
          .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
      case .notDetermined:
        WidthHoldingActionButton(
          title: "允许麦克风",
          isBusy: permissions.isRequestingMicrophone,
          style: .prominent(tint: AppDesign.accent),
          height: 32,
          horizontalPadding: 14,
          font: .subheadline.weight(.semibold)
        ) {
          Task {
            _ = try? await permissions.requestMicrophone()
          }
        }
      case .denied:
        WidthHoldingActionButton(
          title: "前往系统设置",
          isBusy: false,
          style: .glass(tint: AppDesign.accent),
          height: 32,
          horizontalPadding: 12,
          font: .subheadline.weight(.semibold)
        ) {
          permissions.openSystemSettings()
        }
      case .restricted, .unavailable:
        KubaiLineIcon(.info, size: 20)
          .foregroundStyle(AppDesign.danger)
          .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
      }
    }
    .padding(.horizontal, 16)
    .padding(.vertical, 12)
  }

  private func speechRecognitionPermissionRow(requirement: SpeechRecognitionRequirement) -> some View {
    HStack(spacing: 12) {
      VStack(alignment: .leading, spacing: 3) {
        Text("语音识别权限")
          .font(.body)
          .foregroundStyle(AppDesign.ink)
        Text(speechRequirementSubtitle(requirement))
          .font(.caption)
          .foregroundStyle(speechRequirementColor(requirement))
          .lineLimit(2)
      }

      Spacer(minLength: 8)

      switch requirement {
      case .notRequired:
        Text("当前引擎不需要")
          .font(.caption.weight(.medium))
          .foregroundStyle(AppDesign.inkSecondary)
      case .required(.granted):
        KubaiLineIcon(.checkCircle, size: 20)
          .foregroundStyle(AppDesign.success)
          .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
      case .required(.notDetermined):
        WidthHoldingActionButton(
          title: "允许语音识别",
          isBusy: permissions.isRequestingSpeechRecognition,
          style: .prominent(tint: AppDesign.accent),
          height: 32,
          horizontalPadding: 14,
          font: .subheadline.weight(.semibold)
        ) {
          Task {
            _ = try? await permissions.requestSpeechRecognitionIfRequired()
          }
        }
      case .required(.denied):
        WidthHoldingActionButton(
          title: "前往系统设置",
          isBusy: false,
          style: .glass(tint: AppDesign.accent),
          height: 32,
          horizontalPadding: 12,
          font: .subheadline.weight(.semibold)
        ) {
          permissions.openSystemSettings()
        }
      case .required(.restricted), .required(.unavailable):
        KubaiLineIcon(.info, size: 20)
          .foregroundStyle(AppDesign.danger)
          .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
      }
    }
    .padding(.horizontal, 16)
    .padding(.vertical, 12)
  }

  private func microphoneStatusSubtitle(_ status: SystemPermissionStatus) -> String {
    switch status {
    case .granted: return "已授权"
    case .notDetermined: return "录音时需要麦克风权限"
    case .denied: return "已拒绝，请在系统设置中开启"
    case .restricted: return "此设备受系统限制，无法使用麦克风。"
    case .unavailable: return "暂不可用"
    }
  }

  private func speechRequirementSubtitle(_ requirement: SpeechRecognitionRequirement) -> String {
    switch requirement {
    case .notRequired:
      return "仅使用苹果系统语音时需要"
    case .required(.granted):
      return "已授权"
    case .required(.notDetermined):
      return "仅使用苹果系统语音时需要"
    case .required(.denied):
      return "已拒绝，请在系统设置中开启"
    case .required(.restricted):
      return "此设备受系统限制，无法使用系统语音识别。"
    case .required(.unavailable):
      return "暂不可用"
    }
  }

  private func permissionStatusColor(_ status: SystemPermissionStatus) -> Color {
    switch status {
    case .granted: AppDesign.success
    case .notDetermined, .denied: .orange
    case .restricted, .unavailable: AppDesign.danger
    }
  }

  private func speechRequirementColor(_ requirement: SpeechRecognitionRequirement) -> Color {
    switch requirement {
    case .notRequired: AppDesign.inkSecondary
    case .required(let status): permissionStatusColor(status)
    }
  }

  // MARK: - Dual Local Speech Engine Switcher

  private var localEngineSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "语音识别引擎")
      FlatGroupContainer {
        engineOptionRow(
          engine: .appleSpeechAnalyzer,
          title: "苹果系统语音",
          subtitle: appleEngineSubtitle,
          badge: appleEngineBadge,
          icon: .cpu
        )

        FlatRowDivider(leadingInset: 58)

        senseVoiceEngineRow
      }
    }
  }

  private var appleEngineSubtitle: String {
    if #available(iOS 26.0, *) {
      return "系统原生神经引擎极速流式识别"
    }
    return "系统离线语音识别器"
  }

  private var appleEngineBadge: String {
    if #available(iOS 26.0, *) {
      return "默认 · 神经引擎"
    }
    return "默认"
  }

  private var senseVoiceEngineRow: some View {
    let selected = selectedEngine == .senseVoice
    let status = voice.senseVoiceModelStatus

    return VStack(alignment: .leading, spacing: 0) {
      HStack(spacing: 12) {
        Button {
          enginePulses[.senseVoice, default: 0] += 1
          AppHaptics.selection()
          switch status {
          case .installed:
            guard !selected else { return }
            Task { await activateEngine(.senseVoice, title: "本地离线语音模型") }
          case .notInstalled:
            Task { await downloadAndActivateSenseVoice() }
          case .downloading:
            break
          }
        } label: {
          HStack(spacing: 12) {
            ZStack {
              RoundedRectangle(cornerRadius: AppDesign.Radius.inner, style: .continuous)
                .fill(selected ? AppDesign.accentSoft : AppDesign.surfaceSecondary)
                .frame(width: 34, height: 34)
              KubaiLineIcon(.waveform, size: 17, strokeWidth: 1.95, pulseTrigger: enginePulses[.senseVoice] ?? 0)
                .foregroundStyle(selected ? AppDesign.accent : AppDesign.inkSecondary)
            }

            VStack(alignment: .leading, spacing: 3) {
              HStack(spacing: 6) {
                Text("本地离线语音模型")
                  .font(.body.weight(.medium))
                  .foregroundStyle(AppDesign.ink)
                Text(senseVoiceBadge(for: status))
                  .font(.caption2.weight(.semibold))
                  .foregroundStyle(senseVoiceBadgeColor(for: status, selected: selected))
                  .padding(.horizontal, 6)
                  .padding(.vertical, 2)
                  .background(
                    Capsule().fill(senseVoiceBadgeBackground(for: status, selected: selected))
                  )
              }
              Text(senseVoiceSubtitle(for: status))
                .font(.caption.monospacedDigit())
                .foregroundStyle(AppDesign.inkSecondary)
                .lineLimit(2, reservesSpace: true)
            }

            Spacer(minLength: 8)
          }
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)

        ZStack(alignment: .trailing) {
          switch status {
          case .notInstalled:
            Button {
              AppHaptics.selection()
              Task { await downloadAndActivateSenseVoice() }
            } label: {
              Text("下载")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(.white)
                .padding(.horizontal, 14)
                .frame(height: 32)
                .liquidGlassProminent(tint: AppDesign.accent)
                .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
                .contentShape(Rectangle())
            }
            .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))

          case .downloading:
            Button {
              AppHaptics.selection()
              Task { await voice.cancelSenseVoiceDownload() }
            } label: {
              Text("取消")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(AppDesign.inkSecondary)
                .padding(.horizontal, 12)
                .frame(height: 32)
                .liquidGlassCapsule(interactive: true)
                .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
                .contentShape(Rectangle())
            }
            .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))

          case .installed(let sizeBytes):
            HStack(spacing: 8) {
              KubaiLineIcon(.checkCircle, size: 20, strokeWidth: 2.1)
                .foregroundStyle(AppDesign.accent)
                .opacity(selected ? 1 : 0)
                .accessibilityHidden(!selected)

              Button {
                AppHaptics.selection()
                confirmDeleteSenseVoice(sizeBytes: sizeBytes, wasSelected: selected)
              } label: {
                KubaiLineIcon(.trash, size: 16, strokeWidth: 1.9)
                  .foregroundStyle(AppDesign.inkSecondary)
                  .frame(width: 32, height: 32)
                  .liquidGlassCircle(interactive: true)
                  .frame(width: 44, height: 44)
                  .contentShape(Rectangle())
              }
              .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
              .accessibilityLabel("删除离线语音模型")
            }
          }
        }
        .frame(minWidth: 72, minHeight: 44, alignment: .trailing)
        .animation(AppDesign.Motion.resolve(.easeOut(duration: 0.16), reduceMotion: reduceMotion), value: status.isDownloading)
        .animation(AppDesign.Motion.resolve(.easeOut(duration: 0.16), reduceMotion: reduceMotion), value: selected)
      }
      .padding(.horizontal, 16)
      .padding(.vertical, 13)

      AnimatedHeightReveal(isExpanded: status.isDownloading) {
        if case .downloading(let downloaded, let total) = status {
          ProgressView(value: Double(downloaded), total: Double(max(1, total)))
            .tint(AppDesign.accent)
            .padding(.leading, 62)
            .padding(.trailing, 16)
            .padding(.bottom, 12)
        }
      }
    }
  }

  private func activateEngine(_ engine: LocalSpeechEngineKind, title: String) async {
    do {
      if providers.configuration.isOmni {
        try await providers.setPipelineMode(.traditional)
      }
      try await providers.setActiveProvider(kind: .asr, channelID: engine.providerID)
      await voice.selectLocalEngine(engine)
      dialogAPI.showToast("已切换至 \(title)", tone: .success)
    } catch {
      dialogAPI.showToast(error.localizedDescription, tone: .error)
    }
  }

  private func downloadAndActivateSenseVoice() async {
    let installed = await voice.downloadSenseVoiceModel()
    guard installed else { return }
    await activateEngine(.senseVoice, title: "本地离线语音模型")
  }

  private func confirmDeleteSenseVoice(sizeBytes: Int64, wasSelected: Bool) {
    let sizeText = Self.formatMB(sizeBytes)
    dialogAPI.confirm(
      title: "删除离线语音模型",
      message: "将释放约 \(sizeText) 存储空间，后续可随时重新下载。",
      confirmTitle: "删除"
    ) {
      Task {
        do {
          if wasSelected {
            try await providers.setActiveProvider(
              kind: .asr,
              channelID: LocalSpeechEngineKind.appleSpeechAnalyzer.providerID
            )
            await voice.selectLocalEngine(.appleSpeechAnalyzer)
          }
          try await voice.deleteSenseVoiceModel()
          dialogAPI.showToast("已删除离线语音模型", tone: .info)
        } catch {
          dialogAPI.showToast(error.localizedDescription, tone: .error)
        }
      }
    }
  }

  private func senseVoiceBadge(for status: SenseVoiceModelInstallStatus) -> String {
    switch status {
    case .notInstalled: return "未下载"
    case .downloading: return "下载中"
    case .installed: return "已下载"
    }
  }

  private func senseVoiceBadgeColor(for status: SenseVoiceModelInstallStatus, selected: Bool) -> Color {
    switch status {
    case .notInstalled: return .orange
    case .downloading: return AppDesign.accent
    case .installed: return selected ? AppDesign.accent : AppDesign.success
    }
  }

  private func senseVoiceBadgeBackground(for status: SenseVoiceModelInstallStatus, selected: Bool) -> Color {
    switch status {
    case .notInstalled: return Color.orange.opacity(0.14)
    case .downloading: return AppDesign.accentSoft
    case .installed: return selected ? AppDesign.accentSoft : AppDesign.success.opacity(0.14)
    }
  }

  private func senseVoiceSubtitle(for status: SenseVoiceModelInstallStatus) -> String {
    switch status {
    case .notInstalled(let expectedBytes):
      return "约 \(Self.formatMB(expectedBytes)) · 单独下载，支持中英粤日韩混说"
    case .downloading(let downloaded, let total):
      let pct = Int((Double(downloaded) / Double(max(1, total)) * 100).rounded())
      let etaPart = voice.senseVoiceDownloadETA.map { " · \($0)" } ?? ""
      return "正在下载 \(pct)%（\(Self.formatMB(downloaded)) / \(Self.formatMB(total))）\(etaPart)"
    case .installed(let sizeBytes):
      return "已下载（\(Self.formatMB(sizeBytes))）· 支持中英粤日韩混说"
    }
  }

  private static func formatMB(_ bytes: Int64) -> String {
    let mb = Double(max(0, bytes)) / 1_048_576.0
    if mb >= 10 {
      return "\(Int(mb.rounded())) MB"
    }
    return String(format: "%.1f MB", mb)
  }

  private func engineOptionRow(
    engine: LocalSpeechEngineKind,
    title: String,
    subtitle: String,
    badge: String,
    icon: KubaiLineName
  ) -> some View {
    let selected = selectedEngine == engine
    return Button {
      enginePulses[engine, default: 0] += 1
      guard !selected else { return }
      AppHaptics.selection()
      Task { await activateEngine(engine, title: title) }
    } label: {
      HStack(spacing: 12) {
        ZStack {
          RoundedRectangle(cornerRadius: AppDesign.Radius.inner, style: .continuous)
            .fill(selected ? AppDesign.accentSoft : AppDesign.surfaceSecondary)
            .frame(width: 34, height: 34)
          KubaiLineIcon(icon, size: 17, strokeWidth: 1.95, pulseTrigger: enginePulses[engine] ?? 0)
            .foregroundStyle(selected ? AppDesign.accent : AppDesign.inkSecondary)
        }

        VStack(alignment: .leading, spacing: 3) {
          HStack(spacing: 6) {
            Text(title)
              .font(.body.weight(.medium))
              .foregroundStyle(AppDesign.ink)
            Text(badge)
              .font(.caption2.weight(.semibold))
              .foregroundStyle(selected ? AppDesign.accent : AppDesign.inkSecondary)
              .padding(.horizontal, 6)
              .padding(.vertical, 2)
              .background(Capsule().fill(selected ? AppDesign.accentSoft : AppDesign.surfaceSecondary))
          }
          Text(subtitle)
            .font(.caption)
            .foregroundStyle(AppDesign.inkSecondary)
            .fixedSize(horizontal: false, vertical: true)
        }

        Spacer()

        KubaiLineIcon(.checkCircle, size: 20, strokeWidth: 2.1)
          .foregroundStyle(AppDesign.accent)
          .frame(width: 20, height: 20)
          .opacity(selected ? 1 : 0)
          .accessibilityHidden(!selected)
      }
      .padding(.horizontal, 16)
      .padding(.vertical, 13)
      .contentShape(Rectangle())
      .animation(AppDesign.Motion.resolve(.easeOut(duration: 0.16), reduceMotion: reduceMotion), value: selected)
    }
    .buttonStyle(FlatRowButtonStyle())
  }

  // MARK: - Dynamic Speech Language & Asset Preparation

  private var localeAndAssetSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "能力与配置")
      FlatGroupContainer {
        // Dynamic Speech Language Picker (Native Menu)
        HStack(spacing: 12) {
          Text("识别语言")
            .font(.body)
            .foregroundStyle(AppDesign.ink)
            .lineLimit(1)
            .layoutPriority(1)
          Spacer(minLength: 8)
          Picker(
            "识别语言",
            selection: Binding(
              get: { voice.preferences.preferredSpeechLocale },
              set: { next in
                Task { await voice.selectSpeechLocale(next) }
              }
            )
          ) {
            ForEach(VoiceSessionUseCase.SupportedSpeechLocale.catalog) { option in
              Text(speechLocaleDisplayTitle(option)).tag(option.code)
            }
          }
          .pickerStyle(.menu)
          .lineLimit(1)
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 52)

        FlatRowDivider()

        // Default Chinese Output Script Preference (Simplified default across all engines & LLM)
        HStack(spacing: 12) {
          Text("默认输出风格倾向")
            .font(.body)
            .foregroundStyle(AppDesign.ink)
            .lineLimit(1)
            .layoutPriority(1)
          Spacer(minLength: 8)
          Picker(
            "默认输出风格倾向",
            selection: Binding(
              get: { voice.preferences.chineseScriptPreference },
              set: { next in
                Task {
                  await voice.selectChineseScriptPreference(next)
                  dialogAPI.showToast(next == .simplified ? "简体中文" : "繁体中文", tone: .success)
                }
              }
            )
          ) {
            Text("简体中文").tag(ChineseScriptPreference.simplified)
            Text("繁体中文").tag(ChineseScriptPreference.traditional)
          }
          .pickerStyle(.menu)
          .lineLimit(1)
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 52)

        if selectedEngine != nil {
          FlatRowDivider()

          // Asset Status & One-Tap Download / Prepare
          HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 3) {
              Text("运行状态")
                .font(.body)
                .foregroundStyle(AppDesign.ink)
              Text(availabilityDescription)
                .font(.caption)
                .foregroundStyle(availabilityColor)
                .lineLimit(2, reservesSpace: true)
            }

            Spacer(minLength: 8)

            if case .ready = voice.localEngineAvailability {
              KubaiLineIcon(.checkCircle, size: 20)
                .foregroundStyle(AppDesign.success)
                .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
            } else if case .needsPermission(.restricted) = voice.localEngineAvailability {
              KubaiLineIcon(.info, size: 20)
                .foregroundStyle(AppDesign.danger)
                .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
            } else {
              let actionSpec: (title: String, style: WidthHoldingActionButton.Style, pad: CGFloat, handler: () -> Void) = {
                switch voice.localEngineAvailability {
                case .needsDownload:
                  return ("下载并准备", .prominent(tint: AppDesign.accent), 14, {
                    Task { await voice.prepareSelectedEngine(allowDownload: true) }
                  })
                case .needsPermission(.denied):
                  return ("前往系统设置", .glass(tint: AppDesign.accent), 12, {
                    permissions.openSystemSettings()
                  })
                case .needsPermission:
                  return ("允许语音识别", .prominent(tint: AppDesign.accent), 14, {
                    Task { await voice.prepareSelectedEngine(allowDownload: false) }
                  })
                case .unavailable, .ready:
                  return ("重试", .glass(tint: AppDesign.accent), 12, {
                    Task { await voice.refreshEngineAvailability() }
                  })
                }
              }()
              WidthHoldingActionButton(
                title: actionSpec.title,
                isBusy: voice.isPreparingEngine || permissions.isRequestingSpeechRecognition,
                style: actionSpec.style,
                height: 32,
                horizontalPadding: actionSpec.pad,
                font: .subheadline.weight(.semibold),
                action: actionSpec.handler
              )
            }
          }
          .padding(.horizontal, 16)
          .padding(.vertical, 13)
          .animation(
            AppDesign.Motion.resolve(AppDesign.Motion.accordionOpen, reduceMotion: reduceMotion),
            value: voice.localEngineAvailability
          )

          AnimatedHeightReveal(isExpanded: voice.appleSpeechDownloadProgress != nil) {
            if let progress = voice.appleSpeechDownloadProgress {
              ProgressView(value: min(1, max(0, progress)), total: 1)
                .tint(AppDesign.accent)
                .padding(.horizontal, 16)
                .padding(.bottom, 12)
            }
          }

        }

        AnimatedHeightReveal(isExpanded: !(voice.errorMessage ?? "").isEmpty) {
          if let err = voice.errorMessage, !err.isEmpty {
            VStack(spacing: 0) {
              FlatRowDivider()
              Text(err)
                .font(.caption)
                .foregroundStyle(AppDesign.danger)
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
          }
        }
      }
    }
  }

  private var availabilityDescription: String {
    switch voice.localEngineAvailability {
    case .ready:
      return "应用内识别已就绪"
    case .needsDownload:
      return "需要准备或下载离线语音资源"
    case .needsPermission(.denied):
      return "请在系统设置中开启苹果系统语音识别权限。"
    case .needsPermission(.restricted):
      return "此设备受系统限制，无法使用系统语音识别。"
    case .needsPermission:
      return "请先允许苹果系统语音识别权限。"
    case .unavailable(let detail):
      return detail
    }
  }

  private var availabilityColor: Color {
    switch voice.localEngineAvailability {
    case .ready: AppDesign.success
    case .needsDownload, .needsPermission(.notDetermined), .needsPermission(.denied): .orange
    case .needsPermission(.restricted), .needsPermission(.unavailable), .needsPermission(.granted), .unavailable: AppDesign.danger
    }
  }

  // MARK: - Complementary Capture Status

  private var complementaryCaptureSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "采集")
      FlatGroupContainer {
        HStack {
          Text("采集方式")
            .font(.body)
            .foregroundStyle(AppDesign.ink)
          Spacer()
          Picker(
            "采集方式",
            selection: Binding(
              get: {
                let strategy = voice.preferences.captureStrategy
                #if OPENLESS_APPSTORE
                if strategy == .pipHostOnly { return .webViewOnly }
                #endif
                return strategy
              },
              set: { next in voice.updatePreferences { $0.captureStrategy = next } }
            )
          ) {
            Text("自动").tag(VoiceCaptureStrategy.automatic)
            Text("仅键盘").tag(VoiceCaptureStrategy.webViewOnly)
            #if !OPENLESS_APPSTORE
            Text("仅画中画").tag(VoiceCaptureStrategy.pipHostOnly)
            #endif
          }
          .pickerStyle(.menu)
          .fixedSize(horizontal: true, vertical: false)
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 52)
      }
    }
  }

  // MARK: - PiP Hidden Keep-Alive Controls

  private var pipKeepAliveSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "后台保活")
      FlatGroupContainer {
        HStack {
          VStack(alignment: .leading, spacing: 2) {
            Text("画中画")
              .font(.body)
              .foregroundStyle(AppDesign.ink)
            Text(voice.pipStatusTitle)
              .font(.caption)
              .foregroundStyle(voice.isPiPActive ? AppDesign.success : AppDesign.inkSecondary)
          }
          Spacer()
          if voice.isPiPSupported {
            WidthHoldingActionButton(
              title: voice.isPiPActive ? "停止" : "启用",
              isBusy: false,
              style: .prominent(tint: voice.isPiPActive ? AppDesign.danger : AppDesign.accent),
              height: 32,
              font: .subheadline.weight(.semibold)
            ) {
              if voice.isPiPActive {
                voice.deactivatePiPKeepAlive()
              } else {
                voice.activatePiPKeepAlive()
              }
            }
          }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)

        FlatRowDivider()

        Toggle(
          "退后台自动保活",
          isOn: Binding(
            get: { voice.preferences.pipAutoKeepAlive },
            set: { next in
              voice.updatePreferences { $0.pipAutoKeepAlive = next }
            }
          )
        )
        .font(.body)
        .foregroundStyle(AppDesign.ink)
        .padding(.horizontal, 16)
        .frame(minHeight: 52)
      }
    }
  }

  // MARK: - Audio Enhancement (Direct Noise Reduction Toggle)

  private var enhancementSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "声音")
      FlatGroupContainer {
        Toggle(
          "人声降噪",
          isOn: Binding(
            get: { voice.preferences.noiseReductionEnabled },
            set: { next in
              Task {
                await voice.setNoiseReductionEnabled(next)
                dialogAPI.showToast(next ? "已启用" : "已停用", tone: .success)
              }
            }
          )
        )
        .font(.body)
        .foregroundStyle(AppDesign.ink)
        .padding(.horizontal, 16)
        .frame(minHeight: 52)
      }
    }
  }

  private func speechLocaleDisplayTitle(_ option: VoiceSessionUseCase.SupportedSpeechLocale) -> String {
    switch option.code.lowercased() {
    case "auto": return "中英混合自动识别"
    case "zh-hans": return "简体中文"
    case "zh-hant": return "繁体中文"
    case "en-us", "en": return "英语"
    case "ja-jp", "ja": return "日语"
    case "ko-kr", "ko": return "韩语"
    default: return option.title
    }
  }
}

// MARK: - L3 Audio Enhancement Screen

struct AudioEnhancementScreen: View {
  @ObservedObject var voice: VoiceSessionUseCase
  let dialogAPI: DialogAPI

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        FlatGroupContainer {
          Toggle(
            "人声降噪",
            isOn: Binding(
              get: { voice.preferences.noiseReductionEnabled },
              set: { next in
                Task {
                  await voice.setNoiseReductionEnabled(next)
                  dialogAPI.showToast(next ? "已启用" : "已停用", tone: .success)
                }
              }
            )
          )
          .font(.body)
          .foregroundStyle(AppDesign.ink)
          .padding(.horizontal, 16)
          .frame(minHeight: 52)
        }
      }
      .padding(AppDesign.Space.page)
    }
    .softScrollEdges()
    .opaqueRouteSurface()
    .navigationTitle("语音降噪与增强")
    .navigationBarTitleDisplayMode(.inline)
  }
}
