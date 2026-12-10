import OpenLessShared
import SwiftUI

// MARK: - L2 Voice Settings Screen (P11: Complementary Capture, PiP Keep-Alive, Dual Local Engines, Dynamic Locale & Asset Prep)

struct VoiceSettingsScreen: View {
  @ObservedObject var voice: VoiceSessionUseCase
  @ObservedObject var providers: ProviderConfigUseCase
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI

  @State private var enginePulses: [LocalSpeechEngineKind: Int] = [:]

  private var selectedEngine: LocalSpeechEngineKind {
    voice.preferences.preferredLocalEngine
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        // 1. Dual On-Device Speech Engine Selector (Apple SpeechAnalyzer ANE vs SenseVoice-Small 228MB)
        localEngineSection

        // 2. Dynamic Speech Language & Model/System Asset Preparation
        localeAndAssetSection

        // 3. Automatic Complementary Capture (WebView + PiP)
        complementaryCaptureSection

        // 4. PiP Hidden Keep-Alive Controls
        pipKeepAliveSection

        // 5. Audio Enhancement / Noise Reduction Link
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
      await voice.refreshEngineAvailability()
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

        engineOptionRow(
          engine: .senseVoice,
          title: "本地离线语音模型",
          subtitle: "228 MB 离线模型，支持中英粤日韩混说",
          badge: "离线",
          icon: .waveform
        )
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
      return "神经引擎"
    }
    return "系统"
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
      Task {
        await voice.selectLocalEngine(engine)
        if providers.configuration.isOmni {
          try? await providers.setPipelineMode(.traditional)
        }
        try? await providers.setActiveProvider(kind: .asr, channelID: engine.providerID)
        dialogAPI.showToast("已切换至 \(title)", tone: .success)
      }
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

        if selected {
          KubaiLineIcon(.checkCircle, size: 20, strokeWidth: 2.1)
            .foregroundStyle(AppDesign.accent)
        }
      }
      .padding(.horizontal, 16)
      .padding(.vertical, 13)
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
  }

  // MARK: - Dynamic Speech Language & Asset Preparation

  private var localeAndAssetSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "能力与配置")
      FlatGroupContainer {
        // Dynamic Speech Language Picker (Native Menu)
        HStack {
          Text("识别语言")
            .font(.body)
            .foregroundStyle(AppDesign.ink)
          Spacer()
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
          .fixedSize(horizontal: true, vertical: false)
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 52)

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
          }

          Spacer()

          if voice.isPreparingEngine {
            ProgressView()
          } else {
            switch voice.localEngineAvailability {
            case .ready:
              KubaiLineIcon(.checkCircle, size: 20)
                .foregroundStyle(AppDesign.success)
            case .needsDownload:
              Button {
                AppHaptics.selection()
                Task { await voice.prepareSelectedEngine(allowDownload: true) }
              } label: {
                Text("下载并准备")
                  .font(.subheadline.weight(.semibold))
                  .foregroundStyle(.white)
                  .padding(.horizontal, 14)
                  .frame(height: 32)
                  .liquidGlassProminent(tint: AppDesign.accent)
                  .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
                  .contentShape(Rectangle())
              }
              .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
            case .needsPermission:
              Button {
                AppHaptics.selection()
                Task { await voice.prepareSelectedEngine(allowDownload: false) }
              } label: {
                Text("准备语音识别")
                  .font(.subheadline.weight(.semibold))
                  .foregroundStyle(.white)
                  .padding(.horizontal, 14)
                  .frame(height: 32)
                  .liquidGlassProminent(tint: AppDesign.accent)
                  .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
                  .contentShape(Rectangle())
              }
              .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
            case .unavailable:
              Button {
                AppHaptics.selection()
                Task { await voice.refreshEngineAvailability() }
              } label: {
                Text("重试")
                  .font(.subheadline.weight(.semibold))
                  .foregroundStyle(AppDesign.accent)
                  .padding(.horizontal, 12)
                  .frame(height: 32)
                  .liquidGlassCapsule(interactive: true, tint: AppDesign.accent)
                  .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
                  .contentShape(Rectangle())
              }
              .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
            }
          }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 13)

        if let err = voice.errorMessage, !err.isEmpty {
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

  private var availabilityDescription: String {
    switch voice.localEngineAvailability {
    case .ready:
      return "应用内识别已就绪"
    case .needsDownload:
      return "需要准备或下载离线语音资源"
    case .needsPermission:
      return "请先允许当前识别方式需要的麦克风和语音权限。"
    case .unavailable(let detail):
      return detail
    }
  }

  private var availabilityColor: Color {
    switch voice.localEngineAvailability {
    case .ready: AppDesign.success
    case .needsDownload, .needsPermission: .orange
    case .unavailable: AppDesign.danger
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
              get: { voice.preferences.captureStrategy },
              set: { next in voice.updatePreferences { $0.captureStrategy = next } }
            )
          ) {
            Text("自动").tag(VoiceCaptureStrategy.automatic)
            Text("仅键盘").tag(VoiceCaptureStrategy.webViewOnly)
            Text("仅画中画").tag(VoiceCaptureStrategy.pipHostOnly)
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
            if voice.isPiPActive {
              Button {
                AppHaptics.selection()
                voice.deactivatePiPKeepAlive()
              } label: {
                Text("停止")
                  .font(.subheadline.weight(.semibold))
                  .foregroundStyle(.white)
                  .padding(.horizontal, 14)
                  .frame(height: 32)
                  .liquidGlassProminent(tint: AppDesign.danger)
                  .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
                  .contentShape(Rectangle())
              }
              .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
            } else {
              Button {
                AppHaptics.selection()
                voice.activatePiPKeepAlive()
              } label: {
                Text("启用")
                  .font(.subheadline.weight(.semibold))
                  .foregroundStyle(.white)
                  .padding(.horizontal, 14)
                  .frame(height: 32)
                  .liquidGlassProminent(tint: AppDesign.accent)
                  .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
                  .contentShape(Rectangle())
              }
              .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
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
              if next {
                voice.activatePiPKeepAlive()
              } else {
                voice.deactivatePiPKeepAlive()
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
  @ObservedObject var dialogAPI: DialogAPI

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
