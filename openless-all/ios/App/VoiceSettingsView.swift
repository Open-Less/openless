import OpenLessShared
import SwiftUI
import UIKit

struct VoiceSettingsView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI
  @Environment(\.scenePhase) private var scenePhase
  @Environment(\.openURL) private var openURL
  @State private var microphoneAllowed = OnDemandAudioController.hasMicrophonePermission()

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 14) {
        if !microphoneAllowed {
          FlatEmptyStateView(icon: "mic.slash", title: "未开启麦克风权限，无法进行语音转写",
                             actionTitle: "前往授权", action: requestMicrophone, compact: true)
            .flatCard(padding: 0)
        }
        engineSection
        captureModeSection
        audioEnhancementSection
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges([.top, .bottom])
    .navigationTitle("语音设置")
    .navigationBarTitleDisplayMode(.large)
    .onChange(of: scenePhase) { phase in
      if phase == .active { microphoneAllowed = OnDemandAudioController.hasMicrophonePermission() }
    }
    .onChange(of: controller.needsDownload) { needed in
      if needed {
        dialogAPI.confirm(
          title: "下载系统语音资源",
          message: "Apple 将管理中英混合识别所需的系统语音资源。建议连接无线网络。",
          confirmTitle: "开始下载",
          destructive: false
        ) {
          Task { await controller.prepareSpeech(allowDownload: true) }
        }
      }
    }
  }

  private func requestMicrophone() {
    Task {
      microphoneAllowed = await OnDemandAudioController.requestMicrophonePermissionIfNeeded()
      if !microphoneAllowed, let settings = URL(string: UIApplication.openSettingsURLString) {
        openURL(settings)
      }
    }
  }

  private var engineSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "语音识别引擎")
      FlatGroupContainer {
        HStack {
          VStack(alignment: .leading, spacing: 3) {
            Text(controller.asrTitle)
              .font(.subheadline.weight(.semibold))
              .foregroundStyle(AppDesign.ink)
            Text(
              controller.developerMode
                ? (controller.preferences.voiceCaptureMode == .pipOnDemand
                    ? "开发者模式下由提供商配置决定"
                    : "当前网页采集使用本机识别 · 文本润色/翻译使用云端 LLM")
                : "本机离线识别，无需网络连接"
            )
              .font(.caption)
              .foregroundStyle(AppDesign.inkSecondary)
          }
          Spacer()
          statusBadge
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 14)

        FlatRowDivider()

        Button {
          AppHaptics.selection()
          Task {
            await controller.prepareSpeech(allowDownload: false)
            if controller.speechPrepared {
              dialogAPI.showToast("语音识别模型已就绪", tone: .success)
            } else if let err = controller.errorMessage {
              dialogAPI.showToast(err, tone: .error)
            }
          }
        } label: {
          HStack {
            Text("检查并准备语音模型")
              .font(.subheadline.weight(.medium))
              .foregroundStyle(AppDesign.accent)
            Spacer()
            if controller.preparing {
              ProgressView().controlSize(.small)
            } else {
              Image(systemName: "arrow.clockwise")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(AppDesign.accent)
            }
          }
          .padding(.horizontal, 16)
          .frame(height: 50)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(controller.preparing)
      }
    }
  }

  private var statusBadge: some View {
    let text: String = controller.preparing ? "准备中" : (controller.speechPrepared ? "已就绪" : "待检查")
    let color: Color = controller.preparing ? .orange : (controller.speechPrepared ? AppDesign.success : AppDesign.inkSecondary)
    return Text(text)
      .font(.caption2.weight(.semibold))
      .foregroundStyle(color)
      .padding(.horizontal, 8)
      .padding(.vertical, 4)
      .background(Capsule().fill(color.opacity(0.14)))
  }

  private var captureModeSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "采集与权限")
      FlatGroupContainer {
        HStack {
          Text("语音采集方式").font(.callout)
          Spacer()
          Picker("语音采集方式", selection: $controller.preferences.voiceCaptureMode) {
            ForEach(VoiceCaptureMode.allCases, id: \.self) { mode in
              Text(LocalizedStringKey(mode.title)).tag(mode)
            }
          }
          .pickerStyle(.menu)
          .labelsHidden()
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 50)

        FlatRowDivider()
        Button(action: requestMicrophone) {
          HStack {
            Text("麦克风权限").font(.callout).foregroundStyle(AppDesign.ink)
            Spacer()
            Text(microphoneAllowed ? "已开启" : "前往授权")
              .font(.footnote)
              .foregroundStyle(microphoneAllowed ? AppDesign.success : AppDesign.inkSecondary)
            if !microphoneAllowed { Image(systemName: "chevron.forward").font(.caption2) }
          }
          .padding(.horizontal, 16)
          .frame(minHeight: 50)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(microphoneAllowed)

        if controller.preferences.voiceCaptureMode == .pipOnDemand {
          FlatRowDivider()
          Toggle(isOn: $controller.preferences.pipDefaultHidden) {
            Text("画中画默认隐藏至侧边")
              .font(.subheadline)
              .foregroundStyle(AppDesign.ink)
          }
          .padding(.horizontal, 16)
          .frame(height: 50)

          FlatRowDivider()
          Button {
            AppHaptics.selection()
            controller.activatePiPKeepAlive()
            dialogAPI.showToast("画中画状态：\(controller.pipStatusTitle)", tone: .info)
          } label: {
            HStack {
              Text("启动画中画保活")
                .font(.subheadline.weight(.medium))
                .foregroundStyle(AppDesign.accent)
              Spacer()
              Text(controller.pipStatusTitle)
                .font(.caption)
                .foregroundStyle(controller.pipActive ? AppDesign.success : AppDesign.inkSecondary)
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

  private var audioEnhancementSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "音频处理")
      FlatGroupContainer {
        Button {
          AppHaptics.selection()
          router.push(.audioEnhancement)
        } label: {
          HStack {
            VStack(alignment: .leading, spacing: 2) {
              Text("语音增强")
                .font(.subheadline.weight(.medium))
                .foregroundStyle(AppDesign.ink)
              Text("降噪算法、增益、自动音量均衡与 10 段均衡器")
                .font(.caption)
                .foregroundStyle(AppDesign.inkSecondary)
            }
            Spacer()
            Image(systemName: "chevron.right")
              .font(.caption.weight(.semibold))
              .foregroundStyle(AppDesign.inkTertiary)
          }
          .padding(.horizontal, 16)
          .frame(height: 58)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
      }
    }
  }
}

// MARK: - Audio Enhancement View (L3 — Auto-saves directly to CoreHost, fixes M05)

private struct CoreAudioSettingsPayload: Codable {
  struct DSP: Codable, Equatable {
    var aecMode: String
    var noiseReduction: String
    var noiseStrength: Int
    var gainDb: Int
    var agcEnabled: Bool
    var agcTarget: Int
    var agcAttack: Int
    var agcDecay: Int
    var vadEnabled: Bool
    var vadThresholdDb: Int
    var dereverbLevel: Int
    var equalizerEnabled: Bool
    var equalizerPreampDb: Int
    var equalizerBandsDb: [Int]
    var processingOrder: [String]
    var androidAecEnabled: Bool
    var androidNoiseSuppressionEnabled: Bool
    var androidAgcEnabled: Bool
  }
  var enabled: Bool
  var dsp: DSP
}

struct AudioEnhancementView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var dialogAPI: DialogAPI

  @State private var payload: CoreAudioSettingsPayload?
  @State private var loading = true
  @State private var saveTask: Task<Void, Never>?

  private let nrOptions: [(id: String, title: String)] = [
    ("off", "关闭"),
    ("rnnoise", "RNNoise"),
    ("purevox", "PureVox"),
  ]

  private let eqPresets: [(name: String, bands: [Int])] = [
    ("平直", [0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
    ("清晰", [-2, -1, 0, 1, 2, 3, 3, 2, 1, 0]),
    ("温暖", [3, 2, 1, 0, 0, -1, -1, 0, 0, 0]),
    ("播客", [2, 1, 0, 1, 2, 2, 1, 1, 0, -1]),
    ("明亮", [-1, 0, 0, 0, 1, 2, 3, 4, 3, 2]),
  ]

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        if loading && payload == nil {
          ProgressView().frame(maxWidth: .infinity).padding(.vertical, 48)
        } else if payload != nil {
          masterToggleSection
          if payload?.enabled == true {
            denoiseAndGainSection
            roomAndEqSection
            resetSection
          }
        }
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges([.top, .bottom])
    .navigationTitle("语音增强")
    .navigationBarTitleDisplayMode(.large)
    .task {
      await loadFromCore()
    }
  }

  private var masterToggleSection: some View {
    FlatGroupContainer {
      Toggle(isOn: Binding(
        get: { payload?.enabled ?? false },
        set: { next in
          payload?.enabled = next
          scheduleAutoSave()
        }
      )) {
        VStack(alignment: .leading, spacing: 2) {
          Text("语音增强")
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(AppDesign.ink)
          Text("在录音进入识别前应用实时降噪与音量处理")
            .font(.caption)
            .foregroundStyle(AppDesign.inkSecondary)
        }
      }
      .padding(.horizontal, 16)
      .padding(.vertical, 12)
    }
  }

  private var denoiseAndGainSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "降噪与增益")
      FlatGroupContainer {
        Button {
          AppHaptics.selection()
          let current = payload?.dsp.noiseReduction ?? "rnnoise"
          let items = nrOptions.map { opt in
            DialogAPI.OriginMenuItem(
              title: LocalizedStringKey(opt.title),
              isSelected: current == opt.id
            ) {
              payload?.dsp.noiseReduction = opt.id
              scheduleAutoSave()
            }
          }
          dialogAPI.presentOriginMenu(anchorID: "voice.noiseReduction", width: 204, items: items)
        } label: {
          let currentTitle = nrOptions.first(where: { $0.id == (payload?.dsp.noiseReduction ?? "rnnoise") })?.title ?? "RNNoise"
          HStack {
            Text("降噪算法")
              .font(.subheadline)
              .foregroundStyle(AppDesign.ink)
            Spacer()
            Text(LocalizedStringKey(currentTitle))
              .font(.subheadline.weight(.medium))
              .foregroundStyle(AppDesign.accent)
            Image(systemName: "chevron.up.chevron.down")
              .font(.caption.weight(.semibold))
              .foregroundStyle(AppDesign.inkTertiary)
          }
          .padding(.horizontal, 16)
          .frame(height: 50)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .originMenuAnchor("voice.noiseReduction", dialogAPI: dialogAPI)

        if payload?.dsp.noiseReduction != "off" {
          FlatRowDivider()
          sliderRow(
            title: "降噪强度",
            value: Binding(
              get: { Double(payload?.dsp.noiseStrength ?? 50) },
              set: { payload?.dsp.noiseStrength = Int($0.rounded()); scheduleAutoSave() }
            ),
            range: 0...100,
            label: "\(payload?.dsp.noiseStrength ?? 50)%"
          )
        }

        FlatRowDivider()
        sliderRow(
          title: "输入增益",
          value: Binding(
            get: { Double(payload?.dsp.gainDb ?? 0) },
            set: { payload?.dsp.gainDb = Int($0.rounded()); scheduleAutoSave() }
          ),
          range: -20...20,
          label: "\(payload?.dsp.gainDb ?? 0) dB"
        )

        FlatRowDivider()
        Toggle("自动音量均衡（AGC）", isOn: Binding(
          get: { payload?.dsp.agcEnabled ?? false },
          set: { payload?.dsp.agcEnabled = $0; scheduleAutoSave() }
        ))
        .font(.subheadline)
        .padding(.horizontal, 16)
        .frame(height: 50)
      }
    }
  }

  private var roomAndEqSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "音色与房间")
      FlatGroupContainer {
        sliderRow(
          title: "去混响",
          value: Binding(
            get: { Double(payload?.dsp.dereverbLevel ?? 0) },
            set: { payload?.dsp.dereverbLevel = Int($0.rounded()); scheduleAutoSave() }
          ),
          range: 0...100,
          label: "\(payload?.dsp.dereverbLevel ?? 0)%"
        )

        FlatRowDivider()
        Toggle("10 段均衡器", isOn: Binding(
          get: { payload?.dsp.equalizerEnabled ?? false },
          set: { payload?.dsp.equalizerEnabled = $0; scheduleAutoSave() }
        ))
        .font(.subheadline)
        .padding(.horizontal, 16)
        .frame(height: 50)

        if payload?.dsp.equalizerEnabled == true {
          FlatRowDivider()
          ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
              ForEach(eqPresets, id: \.name) { preset in
                let active = payload?.dsp.equalizerBandsDb == preset.bands
                Button {
                  AppHaptics.selection()
                  payload?.dsp.equalizerBandsDb = preset.bands
                  scheduleAutoSave()
                } label: {
                  Text(preset.name)
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(active ? .white : AppDesign.ink)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .background(Capsule().fill(active ? AppDesign.accent : AppDesign.surfaceSecondary))
                }
                .buttonStyle(.plain)
              }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
          }
        }

        FlatRowDivider()
        Toggle("语音活动检测（VAD）", isOn: Binding(
          get: { payload?.dsp.vadEnabled ?? false },
          set: { payload?.dsp.vadEnabled = $0; scheduleAutoSave() }
        ))
        .font(.subheadline)
        .padding(.horizontal, 16)
        .frame(height: 50)
      }
    }
  }

  private var resetSection: some View {
    Button {
      AppHaptics.selection()
      guard var next = payload else { return }
      next.dsp.noiseReduction = "rnnoise"
      next.dsp.noiseStrength = 50
      next.dsp.gainDb = 0
      next.dsp.agcEnabled = false
      next.dsp.dereverbLevel = 0
      next.dsp.equalizerEnabled = false
      next.dsp.equalizerBandsDb = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
      next.dsp.vadEnabled = false
      payload = next
      scheduleAutoSave(toast: "已恢复默认语音增强配置")
    } label: {
      Text("恢复默认")
        .font(.subheadline.weight(.semibold))
        .foregroundStyle(AppDesign.accent)
        .frame(maxWidth: .infinity)
        .frame(height: 48)
        .background(RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous).fill(AppDesign.surface))
        .overlay(RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous).strokeBorder(AppDesign.cardBorder, lineWidth: 0.5))
    }
    .buttonStyle(.plain)
  }

  private func sliderRow(title: String, value: Binding<Double>, range: ClosedRange<Double>, label: String) -> some View {
    VStack(spacing: 6) {
      HStack {
        Text(title)
          .font(.subheadline)
          .foregroundStyle(AppDesign.ink)
        Spacer()
        Text(label)
          .font(.caption.monospacedDigit())
          .foregroundStyle(AppDesign.inkSecondary)
      }
      Slider(value: value, in: range, step: 1)
        .tint(AppDesign.accent)
    }
    .padding(.horizontal, 16)
    .padding(.vertical, 10)
  }

  private func loadFromCore() async {
    loading = true
    defer { loading = false }
    guard let core = controller.styleLibraryCore else { return }
    do {
      let data = try await core.control(["action": "audioSettings"])
      payload = try JSONDecoder().decode(CoreAudioSettingsPayload.self, from: data)
    } catch {
      guard !Task.isCancelled else { return }
      dialogAPI.showToast(error.localizedDescription, tone: .error)
    }
  }

  private func scheduleAutoSave(toast: String? = nil) {
    saveTask?.cancel()
    guard let snapshot = payload else { return }
    saveTask = Task {
      try? await Task.sleep(for: .milliseconds(200))
      guard !Task.isCancelled, let core = controller.styleLibraryCore else { return }
      do {
        let encodedDSP = try JSONEncoder().encode(snapshot.dsp)
        guard let dspObject = try JSONSerialization.jsonObject(with: encodedDSP) as? [String: Any] else { return }
        let data = try await core.control([
          "action": "updateAudioSettings",
          "enabled": snapshot.enabled,
          "dsp": dspObject,
        ])
        guard !Task.isCancelled else { return }
        payload = try JSONDecoder().decode(CoreAudioSettingsPayload.self, from: data)
        if let toast {
          dialogAPI.showToast(toast, tone: .success)
        }
      } catch {
        guard !Task.isCancelled else { return }
        dialogAPI.showToast("保存失败：\(error.localizedDescription)", tone: .error)
        await loadFromCore()
      }
    }
  }
}
