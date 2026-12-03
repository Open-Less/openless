import OpenLessShared
import SwiftUI

// MARK: - L2 Voice Settings Screen

struct VoiceSettingsScreen: View {
  @ObservedObject var controller: AppController
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        asrModelSection
        complementaryCaptureSection
        pipKeepAliveSection
        enhancementLinkSection
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges()
    .opaqueRouteSurface()
    .navigationTitle("语音设置")
    .navigationBarTitleDisplayMode(.inline)
  }

  private var asrModelSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "语音识别")
      FlatGroupContainer {
        HStack {
          VStack(alignment: .leading, spacing: 3) {
            Text(controller.asrTitle)
              .font(.body.weight(.medium))
              .foregroundStyle(AppDesign.ink)
            Text(asrStatusText)
              .font(.caption)
              .foregroundStyle(asrStatusColor)
          }
          Spacer()
          if controller.preparing {
            ProgressView()
          } else if controller.needsDownload {
            Button("准备模型") {
              Task { await controller.prepareSpeech(allowDownload: true) }
            }
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(AppDesign.accent)
          } else if !controller.speechPrepared {
            Button("预加载") {
              Task { await controller.prepareSpeech(allowDownload: false) }
            }
            .font(.subheadline.weight(.medium))
            .foregroundStyle(AppDesign.accent)
          } else {
            KubaiLineIcon(.checkCircle, size: 20)
              .foregroundStyle(AppDesign.success)
          }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 14)

        if let err = controller.errorMessage, !err.isEmpty {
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

  /// No mutually-exclusive WebView vs PiP picker — complementary capture works automatically.
  private var complementaryCaptureSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "采集模式")
      FlatGroupContainer {
        HStack(spacing: 12) {
          KubaiLineIcon(.mic, size: 18)
            .foregroundStyle(AppDesign.accent)
          VStack(alignment: .leading, spacing: 3) {
            Text("多通道协同采集")
              .font(.body.weight(.medium))
              .foregroundStyle(AppDesign.ink)
            Text("主应用激活音频通道时由后台保活接管；键盘唤起时自动按需切换。")
              .font(.caption)
              .foregroundStyle(AppDesign.inkSecondary)
              .fixedSize(horizontal: false, vertical: true)
          }
          Spacer()
        }
        .padding(16)
      }
    }
  }

  private var pipKeepAliveSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "画中画保活")
      FlatGroupContainer {
        HStack {
          VStack(alignment: .leading, spacing: 2) {
            Text("保活状态")
              .font(.body)
              .foregroundStyle(AppDesign.ink)
            Text(controller.pipStatusTitle)
              .font(.caption)
              .foregroundStyle(controller.pipActive ? AppDesign.success : AppDesign.inkSecondary)
          }
          Spacer()
          if controller.isPiPSupported && !controller.pipActive {
            Button("立即激活") {
              controller.activatePiPKeepAlive()
            }
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(AppDesign.accent)
          }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 13)

        FlatRowDivider()

        Toggle(isOn: $controller.preferences.pipDefaultHidden) {
          VStack(alignment: .leading, spacing: 2) {
            Text("隐藏画中画浮窗")
              .font(.body)
              .foregroundStyle(AppDesign.ink)
            Text("开启后保活画面自动缩至屏幕边缘，减少遮挡")
              .font(.caption)
              .foregroundStyle(AppDesign.inkSecondary)
          }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
      }
    }
  }

  private var enhancementLinkSection: some View {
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
                .font(.body.weight(.medium))
                .foregroundStyle(AppDesign.ink)
              Text("降噪算法、增益、自动音量均衡与 10 段均衡器")
                .font(.caption)
                .foregroundStyle(AppDesign.inkSecondary)
            }
            Spacer()
            KubaiLineIcon(.chevR, size: 13)
              .foregroundStyle(AppDesign.inkTertiary)
          }
          .padding(.horizontal, 16)
          .frame(minHeight: 56)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
      }
    }
  }

  private var asrStatusText: String {
    if controller.preparing { return "正在准备语音模型…" }
    if controller.speechPrepared { return "已就绪" }
    if controller.needsDownload { return "需要下载模型资源" }
    return "待准备"
  }

  private var asrStatusColor: Color {
    if controller.speechPrepared { return AppDesign.success }
    if controller.needsDownload { return Color.orange }
    return AppDesign.inkSecondary
  }
}

// MARK: - L2 Audio Enhancement Screen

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

struct AudioEnhancementScreen: View {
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
          ProgressView()
            .frame(maxWidth: .infinity)
            .padding(.vertical, 48)
        } else if payload != nil {
          masterToggleSection
          if payload?.enabled == true {
            denoiseAndGainSection
            agcAndEqSection
            resetSection
          }
        }
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges()
    .opaqueRouteSurface()
    .navigationTitle("语音增强")
    .navigationBarTitleDisplayMode(.inline)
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
            .font(.body.weight(.semibold))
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
        HStack {
          Text("降噪算法")
            .font(.body)
            .foregroundStyle(AppDesign.ink)
          Spacer()
          Picker("降噪算法", selection: Binding(
            get: { payload?.dsp.noiseReduction ?? "rnnoise" },
            set: { next in
              payload?.dsp.noiseReduction = next
              scheduleAutoSave()
            }
          )) {
            ForEach(nrOptions, id: \.id) { opt in
              Text(opt.title).tag(opt.id)
            }
          }
          .pickerStyle(.menu)
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 52)

        FlatRowDivider()

        sliderRow(
          title: "降噪强度",
          value: Binding(
            get: { Double(payload?.dsp.noiseStrength ?? 50) },
            set: {
              payload?.dsp.noiseStrength = Int($0.rounded())
              scheduleAutoSave()
            }
          ),
          range: 0...100,
          label: "\(payload?.dsp.noiseStrength ?? 50)%"
        )

        FlatRowDivider()

        sliderRow(
          title: "输入增益",
          value: Binding(
            get: { Double(payload?.dsp.gainDb ?? 0) },
            set: {
              payload?.dsp.gainDb = Int($0.rounded())
              scheduleAutoSave()
            }
          ),
          range: -12...18,
          label: "\(payload?.dsp.gainDb ?? 0) dB"
        )
      }
    }
  }

  private var agcAndEqSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "均衡与音量平衡")
      FlatGroupContainer {
        Toggle("自动增益控制 (AGC)", isOn: Binding(
          get: { payload?.dsp.agcEnabled ?? true },
          set: {
            payload?.dsp.agcEnabled = $0
            scheduleAutoSave()
          }
        ))
        .padding(.horizontal, 16)
        .frame(minHeight: 52)

        FlatRowDivider()

        Toggle("启用 10 段均衡器", isOn: Binding(
          get: { payload?.dsp.equalizerEnabled ?? false },
          set: {
            payload?.dsp.equalizerEnabled = $0
            scheduleAutoSave()
          }
        ))
        .padding(.horizontal, 16)
        .frame(minHeight: 52)

        if payload?.dsp.equalizerEnabled == true {
          FlatRowDivider()
          ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
              ForEach(eqPresets, id: \.name) { preset in
                let active = payload?.dsp.equalizerBandsDb == preset.bands
                Button(preset.name) {
                  payload?.dsp.equalizerBandsDb = preset.bands
                  scheduleAutoSave()
                }
                .font(.caption.weight(.semibold))
                .foregroundStyle(active ? .white : AppDesign.ink)
                .padding(.horizontal, 12)
                .padding(.vertical, 7)
                .background(Capsule().fill(active ? AppDesign.accent : AppDesign.surfaceSecondary))
                .buttonStyle(.plain)
              }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
          }
        }
      }
    }
  }

  private var resetSection: some View {
    FlatGroupContainer {
      Button("恢复默认增强参数") {
        payload?.dsp.noiseReduction = "rnnoise"
        payload?.dsp.noiseStrength = 50
        payload?.dsp.gainDb = 0
        payload?.dsp.agcEnabled = true
        payload?.dsp.equalizerEnabled = false
        payload?.dsp.equalizerBandsDb = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        scheduleAutoSave(toast: "已恢复默认参数")
      }
      .font(.body.weight(.medium))
      .foregroundStyle(AppDesign.accent)
      .frame(maxWidth: .infinity)
      .frame(minHeight: 50)
      .buttonStyle(.plain)
    }
  }

  private func sliderRow(
    title: String,
    value: Binding<Double>,
    range: ClosedRange<Double>,
    label: String
  ) -> some View {
    VStack(spacing: 6) {
      HStack {
        Text(title)
          .font(.body)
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
        payload = try JSONDecoder().decode(CoreAudioSettingsPayload.self, from: data)
        if let toast {
          dialogAPI.showToast(toast, tone: .success)
        }
      } catch {
        dialogAPI.showToast("保存失败：\(error.localizedDescription)", tone: .error)
      }
    }
  }
}
