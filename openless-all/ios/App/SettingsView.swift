import OpenLessShared
import SwiftUI
import UIKit

struct SettingsView: View {
  @ObservedObject var controller: AppController
  var onOpenStyles: (() -> Void)? = nil
  var onSearchActiveChanged: (Bool) -> Void = { _ in }

  @ObservedObject private var dialogAPI = DialogAPI.shared
  @State private var query = ""
  @State private var searchOpen = false
  @State private var rowEnterTriggers: [String: Int] = [:]
  @State private var rowReturnTriggers: [String: Int] = [:]
  @State private var lastEnteredRowID: String?
  @StateObject private var profile: AccountSettings
  @EnvironmentObject private var interfacePreferences: InterfacePreferences
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  init(
    controller: AppController,
    onOpenStyles: (() -> Void)? = nil,
    onSearchActiveChanged: @escaping (Bool) -> Void = { _ in }
  ) {
    self.controller = controller
    self.onOpenStyles = onOpenStyles
    self.onSearchActiveChanged = onSearchActiveChanged
    _profile = StateObject(wrappedValue: AccountSettings(core: controller.styleLibraryCore))
  }

  private var trimmedQuery: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }

  private var speechSummary: String {
    if !controller.developerMode { return "SenseVoice 本机" }
    switch controller.currentProviderType {
    case "apple-speech": return "Apple 系统语音"
    case "ios-sensevoice": return "SenseVoice 本机"
    default: return "自定义 API"
    }
  }

  private var keyboardSummary: String {
    let pct = Int((KeyboardSizing.validScale(controller.preferences.keyboardScale) * 100).rounded())
    let hapticLabel = interfacePreferences.localizer.text(controller.preferences.haptics ? "轻触开" : "轻触关")
    return "\(pct)% · \(hapticLabel)"
  }

  private var showAccount: Bool {
    matches("登录 openless github 账户 账号 我的主页 account profile \(profile.status?.profileLogin ?? "")")
  }
  private var showAppearance: Bool { matches("界面语言 外观 深色 浅色 主题 通用 appearance language theme dark light") }
  private var showSpeech: Bool { matches("语音识别 识别方式 语音增强 降噪 增益 均衡器 sensevoice 本机 模型 通用 speech recognition audio enhancement") }
  private var showGeneralGroup: Bool { showAppearance || showSpeech }

  private var showAddKeyboard: Bool { matches("添加 openless 键盘 安装 键盘设置 keyboard install") }
  private var showKeyboardPrefs: Bool {
    matches("键盘布局与反馈 键盘设置 翻译输出语言 默认打字布局 键盘高度 大小 长按空格 轻触反馈 震动 按键声音 免跳转 后台保活 画中画 keyboard height layout haptics sound pip keep alive translation")
      || matches("语音按钮位置 顶栏 右下角 voice button")
  }
  private var showKeyboardGroup: Bool { showAddKeyboard || showKeyboardPrefs }

  private var showHelp: Bool { matches("帮助中心 帮助 文档 help") }
  private var showReleaseNotes: Bool { matches("版本说明 更新日志 release notes") }
  private var showPrivacy: Bool { matches("隐私与数据 隐私 数据 安全 privacy") }
  private var showLicense: Bool { matches("开源许可 协议 license") }
  private var showAboutGroup: Bool { showHelp || showReleaseNotes || showPrivacy || showLicense }

  private var showDeveloper: Bool {
    controller.developerMode && matches("开发者模式 自定义模型 api 高级 语音采集 developer")
  }

  private var hasAnyResults: Bool {
    showAccount || showGeneralGroup || showKeyboardGroup || showAboutGroup || showDeveloper
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 20) {
        if !hasAnyResults {
          EmptyState(
            illustration: .search,
            size: .page,
            title: String(format: interfacePreferences.localizer.text("没有匹配“%@”的设置"), trimmedQuery),
            titleVerbatim: true,
            message: "试试搜索“键盘”“识别”或“外观”。",
            actionTitle: "清空搜索",
            actionSecondary: true,
            announceNoResults: true
          ) {
            query = ""
          }
        } else {
          if showAccount {
            NavigationLink {
              AccountSettingsDestination(controller: controller)
            } label: {
              HStack(spacing: 12) {
                AccountProfileHeader(status: profile.status, compact: true)
                KubaiIconView(.chevR, size: 15, strokeWidth: 2.1, color: AppDesign.ink3)
              }
              .padding(.horizontal, 16)
              .padding(.vertical, 14)
              .frame(minHeight: 88)
              .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .simultaneousGesture(TapGesture().onEnded { recordRowEnter("account") })
            .groupedInsetCard()
            .accessibilityIdentifier("openAccountSettings")
          }

          if showGeneralGroup {
            SettingsCard(title: "通用") {
              if showAppearance {
                NavigationLink {
                  InterfacePreferencesView(preferences: interfacePreferences)
                } label: {
                  settingsNavRow(
                    id: "appearance",
                    title: "界面语言与外观",
                    icon: .appearance,
                    color: Color(red: 0.34, green: 0.34, blue: 0.84)
                  )
                }
                .buttonStyle(.plain)
                .simultaneousGesture(TapGesture().onEnded { recordRowEnter("appearance") })
                .accessibilityIdentifier("openInterfacePreferences")
              }
              if showSpeech {
                if showAppearance { Divider().padding(.leading, 58) }
                NavigationLink {
                  SpeechMethodView(controller: controller)
                } label: {
                  settingsNavRow(
                    id: "speech",
                    title: "语音识别",
                    icon: .waveform,
                    color: AppDesign.accent,
                    detail: speechSummary
                  )
                }
                .buttonStyle(.plain)
                .simultaneousGesture(TapGesture().onEnded { recordRowEnter("speech") })
                .accessibilityIdentifier("openSpeechRecognition")
              }
            }
          }

          if showKeyboardGroup {
            SettingsCard(title: "键盘设置") {
              if showAddKeyboard {
                NavigationLink {
                  KeyboardInstallationView(controller: controller)
                } label: {
                  settingsNavRow(
                    id: "keyboardInstall",
                    title: "添加 OpenLess 键盘",
                    icon: .keyboardPlus,
                    color: Color(red: 0.18, green: 0.72, blue: 0.38)
                  )
                }
                .buttonStyle(.plain)
                .simultaneousGesture(TapGesture().onEnded { recordRowEnter("keyboardInstall") })
                .accessibilityIdentifier("openKeyboardInstallation")
              }
              if showKeyboardPrefs {
                if showAddKeyboard { Divider().padding(.leading, 58) }
                NavigationLink {
                  KeyboardLayoutFeedbackView(controller: controller, onOpenStyles: onOpenStyles)
                } label: {
                  settingsNavRow(
                    id: "keyboardPrefs",
                    title: "键盘布局与反馈",
                    icon: .sliders,
                    color: Color(red: 0.09, green: 0.63, blue: 0.72),
                    detail: keyboardSummary
                  )
                }
                .buttonStyle(.plain)
                .simultaneousGesture(TapGesture().onEnded { recordRowEnter("keyboardPrefs") })
                .accessibilityIdentifier("openKeyboardLayoutFeedback")
              }
            }
          }

          if showAboutGroup {
            SettingsCard(title: "帮助与关于") {
              if showHelp {
                NavigationLink { HelpView() } label: {
                  settingsNavRow(
                    id: "help",
                    title: "帮助中心",
                    icon: .help,
                    color: AppDesign.accent
                  )
                }
                .buttonStyle(.plain)
                .simultaneousGesture(TapGesture().onEnded { recordRowEnter("help") })
                .accessibilityIdentifier("openHelp")
              }
              if showReleaseNotes {
                if showHelp { Divider().padding(.leading, 58) }
                NavigationLink { ReleaseNotesView() } label: {
                  settingsNavRow(
                    id: "releaseNotes",
                    title: "版本说明",
                    icon: .notes,
                    color: Color(red: 0.96, green: 0.56, blue: 0.12)
                  )
                }
                .buttonStyle(.plain)
                .simultaneousGesture(TapGesture().onEnded { recordRowEnter("releaseNotes") })
                .accessibilityIdentifier("openReleaseNotes")
              }
              if showPrivacy {
                if showHelp || showReleaseNotes { Divider().padding(.leading, 58) }
                NavigationLink { PrivacyView() } label: {
                  settingsNavRow(
                    id: "privacy",
                    title: "隐私与数据",
                    icon: .shield,
                    color: Color(red: 0.18, green: 0.72, blue: 0.38)
                  )
                }
                .buttonStyle(.plain)
                .simultaneousGesture(TapGesture().onEnded { recordRowEnter("privacy") })
              }
              if showLicense {
                if showHelp || showReleaseNotes || showPrivacy { Divider().padding(.leading, 58) }
                NavigationLink { LicenseView() } label: {
                  settingsNavRow(
                    id: "license",
                    title: "开源许可",
                    icon: .doc,
                    color: Color(red: 0.45, green: 0.47, blue: 0.52)
                  )
                }
                .buttonStyle(.plain)
                .simultaneousGesture(TapGesture().onEnded { recordRowEnter("license") })
              }
            }
          }

          if showDeveloper {
            SettingsCard(title: "高级") {
              NavigationLink {
                DeveloperSettingsView(controller: controller)
              } label: {
                settingsNavRow(
                  id: "developer",
                  title: "开发者模式",
                  icon: .braces,
                  color: Color(red: 0.34, green: 0.34, blue: 0.84)
                )
              }
              .buttonStyle(.plain)
              .simultaneousGesture(TapGesture().onEnded { recordRowEnter("developer") })
              .accessibilityIdentifier("openDeveloperSettings")
            }
          }

          if trimmedQuery.isEmpty {
            Button {
              if controller.registerVersionTap() {
                confirmToggleDeveloperMode()
              }
            } label: {
              Text("OpenLess " + (Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""))
                .font(.footnote)
                .monospacedDigit()
                .foregroundStyle(AppDesign.ink2)
                .frame(maxWidth: .infinity, minHeight: 40)
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("appVersion")
          }
        }
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.top, 8)
      .padding(.bottom, 20)
      .animation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion), value: trimmedQuery)
    }
    .scrollDismissesKeyboard(.interactively)
    .scrollIndicators(.hidden)
    .safeAreaInset(edge: .bottom, spacing: 0) {
      FloatingBottomSearchBar(
        text: $query,
        isOpen: $searchOpen,
        placeholder: "搜索设置",
        searchIdentifier: "settingsSearch",
        buttonIdentifier: "settingsSearchToggle",
        onKeyboardEditingChanged: { onSearchActiveChanged($0) },
        hapticsEnabled: controller.preferences.haptics
      )
    }
    .background(AppDesign.canvas)
    .navigationTitle("设置")
    .navigationBarTitleDisplayMode(.large)
    .onDisappear { onSearchActiveChanged(false) }
    .onAppear {
      if let returning = lastEnteredRowID {
        lastEnteredRowID = nil
        if returning == "account" {
          Task { await profile.load() }
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) {
          rowReturnTriggers[returning, default: 0] &+= 1
        }
      }
    }
    .task(id: controller.styleLibraryCore.map(ObjectIdentifier.init)) {
      profile.connect(controller.styleLibraryCore)
      await profile.load()
    }
  }

  private func recordRowEnter(_ id: String) {
    rowEnterTriggers[id, default: 0] &+= 1
    lastEnteredRowID = id
  }

  private func settingsNavRow(
    id: String,
    title: String,
    icon: KubaiDuotoneIconName,
    color: Color,
    detail: String? = nil
  ) -> some View {
    HStack(spacing: 12) {
      KubaiDuotoneIconView(
        icon,
        size: 28,
        color: color,
        trigger: rowEnterTriggers[id, default: 0],
        returnTrigger: rowReturnTriggers[id, default: 0]
      )
      .frame(width: 30, height: 30)

      Text(LocalizedStringKey(title))
        .font(.body)
        .foregroundStyle(.primary)
        .lineLimit(1)

      Spacer(minLength: 8)

      if let detail {
        Text(LocalizedStringKey(detail))
          .font(.body)
          .monospacedDigit()
          .foregroundStyle(AppDesign.ink2)
          .lineLimit(1)
      }
      KubaiIconView(.chevR, size: 15, strokeWidth: 2.1, color: AppDesign.ink3)
    }
    .padding(.horizontal, 16)
    .frame(minHeight: AppDesign.rowMinHeight)
    .contentShape(Rectangle())
  }

  private func matches(_ keywords: String) -> Bool {
    trimmedQuery.isEmpty || keywords.localizedStandardContains(trimmedQuery)
  }

  private func confirmToggleDeveloperMode() {
    Task { @MainActor in
      let currentlyEnabled = controller.developerMode
      let accepted = await dialogAPI.confirm(
        "dev.toggle",
        title: currentlyEnabled ? "退出开发者模式？" : "开启开发者模式？",
        message: "可自定义语音与文字模型，切换将重载应用。",
        confirmTitle: currentlyEnabled ? "重载并关闭" : "重载并开启",
        destructive: currentlyEnabled
      )
      if accepted {
        await controller.reloadDeveloperMode(!currentlyEnabled)
      }
    }
  }
}

// MARK: - Speech Recognition Subpage (S25)

private struct SpeechMethodView: View {
  @ObservedObject var controller: AppController
  @ObservedObject private var dialogAPI = DialogAPI.shared

  private var activeEngineKind: String {
    guard controller.developerMode else { return "ios-sensevoice" }
    return controller.currentProviderType ?? "ios-sensevoice"
  }

  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassSubpageNavBar(title: "识别方式")

      ScrollView {
        VStack(alignment: .leading, spacing: 20) {
          SettingsCard(title: "语音识别引擎") {
            engineRow(title: "SenseVoice Small", subtitle: "本机识别 · 离线可用", active: activeEngineKind == "ios-sensevoice")
            Divider().padding(.leading, 16)
            engineRow(title: "Apple 系统语音", subtitle: "调用系统语音识别资源", active: activeEngineKind == "apple-speech")
            Divider().padding(.leading, 16)
            engineRow(
              title: "自定义语音 API",
              subtitle: controller.developerMode ? controller.asrTitle : "使用开发者模式配置的识别通道",
              active: activeEngineKind != "ios-sensevoice" && activeEngineKind != "apple-speech"
            )
          }

          SettingsCard(title: "模型状态") {
            HStack(spacing: 12) {
              Text("本地模型").foregroundStyle(.primary)
              Spacer()
              Text(controller.speechPrepared ? "已就绪" : (controller.preparing ? "准备中…" : "待准备"))
                .font(.subheadline)
                .foregroundStyle(AppDesign.ink2)
              Button(controller.preparing ? "准备中…" : "检查准备") {
                Task { await controller.prepareSpeech(allowDownload: false) }
              }
              .font(.footnote.weight(.semibold))
              .foregroundStyle(AppDesign.accent)
              .lineLimit(1)
              .fixedSize(horizontal: true, vertical: false)
              .disabled(controller.preparing || controller.snapshot.phase.isBusy || !controller.coreReady)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 48)

            Divider().padding(.leading, 16)

            Button {
              Task { @MainActor in
                let accepted = await dialogAPI.confirm(
                  "speech.download",
                  title: "需要下载系统语音资源",
                  message: "下载大小由系统提供，建议连接无线网络。",
                  confirmTitle: "下载并准备",
                  cancelTitle: "暂不下载"
                )
                if accepted {
                  await controller.prepareSpeech(allowDownload: true)
                }
              }
            } label: {
              Text("检查系统语音资源")
                .foregroundStyle(AppDesign.accent)
                .frame(maxWidth: .infinity, minHeight: 48, alignment: .leading)
                .padding(.horizontal, 16)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(controller.preparing || !controller.coreReady)
          }

          SettingsCard(title: "音频处理") {
            NavigationLink {
              NativeAudioSettingsView(core: controller.styleLibraryCore, blocked: controller.styleLibraryActivityBusy)
            } label: {
              HStack(spacing: 12) {
                IconTile(icon: .waveform, size: 28)
                Text("语音增强").foregroundStyle(.primary)
                Spacer()
                KubaiIconView(.chevR, size: 14, strokeWidth: 2, color: AppDesign.ink3)
              }
              .padding(.horizontal, 16)
              .frame(minHeight: 50)
              .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("audioEnhancementSettings")
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 8)
        .padding(.bottom, 24)
      }
      .dockScrollClearance()
    }
    .background(AppDesign.canvas)
    .background(InteractivePopEnabler().frame(width: 0, height: 0))
    .navigationBarBackButtonHidden(true)
    .toolbar(.hidden, for: .navigationBar)
  }

  private func engineRow(title: String, subtitle: String, active: Bool) -> some View {
    HStack(spacing: 12) {
      VStack(alignment: .leading, spacing: 3) {
        Text(LocalizedStringKey(title)).foregroundStyle(.primary)
        Text(LocalizedStringKey(subtitle))
          .font(.caption)
          .foregroundStyle(AppDesign.ink2)
      }
      Spacer()
      if active {
        KubaiIconView(.check, size: 17, strokeWidth: 2.4, color: AppDesign.accent)
      }
    }
    .padding(.horizontal, 16)
    .padding(.vertical, 12)
  }
}

// MARK: - Native Audio DSP Settings

private struct NativeAudioDsp: Codable {
  var aecMode = "off"
  var androidAecEnabled = false
  var androidNoiseSuppressionEnabled = false
  var androidAgcEnabled = false
  var noiseReduction = "rnnoise"
  var noiseStrength = 80
  var gainDb = 0
  var agcEnabled = true
  var agcTarget = 35
  var agcAttack = 50
  var agcDecay = 50
  var vadEnabled = false
  var vadThresholdDb = -50
  var dereverbLevel = 0
  var equalizerEnabled = false
  var equalizerPreampDb = 0
  var equalizerBandsDb = Array(repeating: 0, count: 10)
  var processingOrder = ["noiseReduction", "dereverb", "equalizer", "amplifier", "agc", "vad"]
}

private struct NativeAudioSettings: Codable {
  var enabled = false
  var dsp = NativeAudioDsp()
}

private struct NativeAudioSettingsView: View {
  @EnvironmentObject private var interfacePreferences: InterfacePreferences
  let core: CoreBridge?
  let blocked: Bool
  @State private var value = NativeAudioSettings()
  @State private var loaded = false
  @State private var saving = false
  @State private var message: String?

  private let presets: [(String, [Int])] = [
    ("平直", Array(repeating: 0, count: 10)),
    ("明亮人声", [-2, -1, 0, 1, 2, 3, 4, 4, 3, 2]),
    ("低沉人声", [3, 4, 4, 3, 1, 0, -1, -2, -2, -1]),
    ("播客", [2, 3, 2, 0, -1, -1, 1, 2, 3, 2]),
    ("清晰人声", [-1, -1, 0, 1, 2, 3, 4, 3, 2, 1]),
    ("温暖人声", [1, 2, 3, 2, 1, 0, -1, -1, 0, 1]),
  ]

  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassSubpageNavBar(title: "语音增强") {
        Button {
          Task { await save() }
        } label: {
          Text(t(saving ? "保存中…" : "保存"))
            .font(.footnote.weight(.semibold))
            .foregroundStyle(AppDesign.accent)
            .padding(.horizontal, 14)
            .frame(height: 36)
            .liquidGlass(in: Capsule(), interactive: true)
        }
        .buttonStyle(PressFeedbackStyle())
        .disabled(!loaded || blocked || saving || core == nil)
        .accessibilityIdentifier("nativeAudioSave")
      }

      Form {
        if let message, !loaded {
          Section {
            EmptyState(
              illustration: .alert,
              size: .card,
              title: "无法读取语音增强设置",
              actionTitle: "重试",
              retrying: saving
            ) {
              Task { await load() }
            }
          }
        } else if let message {
          Section {
            Text(t(message))
              .font(.footnote)
              .foregroundStyle(AppDesign.ink2)
          }
        }
        Group {
          Section {
            Toggle("语音增强", isOn: $value.enabled)
              .accessibilityIdentifier("nativeAudioEnhancementToggle")
              .onChange(of: value.enabled) { _ in autoSaveIfLoaded() }
          } footer: {
            Text("设置保存后在下一次录音生效。RNNoise 较轻量，PureVox 使用更多计算资源。默认保持原有音频效果。")
          }
          if value.enabled {
            Section("降噪与增益") {
              Picker("降噪算法", selection: $value.dsp.noiseReduction) {
                Text("关闭").tag("off")
                Text("RNNoise").tag("rnnoise")
                Text("PureVox 6").tag("purevox")
                Text("频谱减法").tag("spectral")
              }
              .pickerStyle(.navigationLink)
              .accessibilityIdentifier("nativeAudioAlgorithmPicker")
              control("降噪强度", \.noiseStrength, 0...100)
              control("输入增益 dB", \.gainDb, -50...50)
              Toggle("自动增益", isOn: $value.dsp.agcEnabled)
                .onChange(of: value.dsp.agcEnabled) { _ in autoSaveIfLoaded() }
              if value.dsp.agcEnabled {
                control("目标电平 %", \.agcTarget, 0...100)
                control("起音速度", \.agcAttack, 1...100)
                control("释放速度", \.agcDecay, 1...100)
              }
              Toggle("语音门限", isOn: $value.dsp.vadEnabled)
                .onChange(of: value.dsp.vadEnabled) { _ in autoSaveIfLoaded() }
              if value.dsp.vadEnabled { control("门限 dB", \.vadThresholdDb, -100...0) }
            }
            Section {
              control("梳状滤波 %", \.dereverbLevel, 0...100)
              Toggle("十段均衡器", isOn: $value.dsp.equalizerEnabled)
                .onChange(of: value.dsp.equalizerEnabled) { _ in autoSaveIfLoaded() }
              if value.dsp.equalizerEnabled {
                Menu("均衡器预设") {
                  ForEach(presets.indices, id: \.self) { i in
                    Button(t(presets[i].0)) { value.dsp.equalizerBandsDb = presets[i].1 }
                  }
                }
                control("前级增益 dB", \.equalizerPreampDb, -20...20)
                ForEach(value.dsp.equalizerBandsDb.indices, id: \.self) { i in
                  VStack(alignment: .leading) {
                    Text("\(["31\u{00A0}Hz", "63\u{00A0}Hz", "125\u{00A0}Hz", "250\u{00A0}Hz", "500\u{00A0}Hz", "1\u{00A0}kHz", "2\u{00A0}kHz", "4\u{00A0}kHz", "8\u{00A0}kHz", "16\u{00A0}kHz"][i]): \(value.dsp.equalizerBandsDb[i])\u{00A0}dB")
                      .monospacedDigit()
                    Slider(
                      value: Binding(
                        get: { Double(value.dsp.equalizerBandsDb[i]) },
                        set: { value.dsp.equalizerBandsDb[i] = Int($0.rounded()) }
                      ),
                      in: -15...15,
                      step: 1
                    )
                  }
                }
              }
            } header: { Text("音色与房间调整") } footer: {
              Text("梳状滤波可能改变音色，建议从 0 开始。语音门限不会自动停止录音，过高会丢失轻声。")
            }
            Section("处理顺序") {
              ForEach(value.dsp.processingOrder, id: \.self) { stage in
                HStack {
                  Text(stageName(stage))
                  Spacer()
                  Button { move(stage, -1) } label: { Image(systemName: "arrow.up") }.buttonStyle(.borderless)
                    .accessibilityLabel(String(format: t("上移 %@"), stageName(stage)))
                  Button { move(stage, 1) } label: { Image(systemName: "arrow.down") }.buttonStyle(.borderless)
                    .accessibilityLabel(String(format: t("下移 %@"), stageName(stage)))
                }
              }
            }
            Section { Button("恢复默认增强设置") { value.dsp = NativeAudioDsp() } }
          }
        }
        .disabled(!loaded || blocked)
      }
      .scrollContentBackground(.hidden)
      .scrollIndicators(.hidden)
    }
    .background(AppDesign.canvas)
    .background(InteractivePopEnabler().frame(width: 0, height: 0))
    .navigationBarBackButtonHidden(true)
    .toolbar(.hidden, for: .navigationBar)
    .task { await load() }
  }

  private func control(_ title: String, _ key: WritableKeyPath<NativeAudioDsp, Int>, _ range: ClosedRange<Int>) -> some View {
    VStack(alignment: .leading) {
      Text("\(t(title)): \(value.dsp[keyPath: key])")
        .monospacedDigit()
      Slider(
        value: Binding(
          get: { Double(value.dsp[keyPath: key]) },
          set: { value.dsp[keyPath: key] = Int($0.rounded()) }
        ),
        in: Double(range.lowerBound)...Double(range.upperBound),
        step: 1
      )
    }
  }
  private func stageName(_ key: String) -> String {
    t(["noiseReduction": "降噪", "dereverb": "梳状滤波", "equalizer": "均衡器", "amplifier": "输入增益", "agc": "自动增益", "vad": "语音门限"][key] ?? key)
  }
  private func t(_ key: String) -> String { interfacePreferences.localizer.text(key) }
  private func move(_ stage: String, _ delta: Int) {
    guard let i = value.dsp.processingOrder.firstIndex(of: stage), value.dsp.processingOrder.indices.contains(i + delta) else { return }
    value.dsp.processingOrder.swapAt(i, i + delta)
  }
  private func load() async {
    guard let core else { message = "音频设置暂不可用，请稍后重试。"; return }
    saving = true; defer { saving = false }
    do {
      value = try JSONDecoder().decode(NativeAudioSettings.self, from: await core.control(["action": "audioSettings"]))
      loaded = true; message = nil
    } catch { message = "无法读取音频设置，请重试。" }
  }
  private func autoSaveIfLoaded() {
    guard loaded, !saving, !blocked, core != nil else { return }
    Task { @MainActor in
      await save(silentToast: true)
    }
  }
  private func save(silentToast: Bool = false) async {
    guard let core, !blocked else { return }
    saving = true; defer { saving = false }
    do {
      let dsp = try JSONSerialization.jsonObject(with: JSONEncoder().encode(value.dsp))
      let data = try await core.control(["action": "updateAudioSettings", "enabled": value.enabled, "dsp": dsp])
      value = try JSONDecoder().decode(NativeAudioSettings.self, from: data)
      message = nil
      if !silentToast {
        DialogAPI.shared.showTransientNotice("已保存，下次录音生效。")
      }
    } catch {
      message = "保存失败，当前修改尚未应用。"
      DialogAPI.shared.showTransientNotice("保存失败，请重试。", isError: true)
    }
  }
}

private struct AccountSettingsDestination: View {
  @ObservedObject var controller: AppController
  @ObservedObject var productLibrary: ProductLibrary
  @ObservedObject var developer: DeveloperSettings
  init(controller: AppController) {
    self.controller = controller
    self.productLibrary = controller.library
    self.developer = controller.developer
  }
  var body: some View {
    AccountSettingsView(
      core: controller.styleLibraryCore,
      isBusy: controller.styleLibraryActivityBusy || productLibrary.busy || developer.busy,
      onResetLocalSyncState: { await controller.resetLocalSyncStateAndReload() }
    )
  }
}

/// Shared by the bottom tab and Settings shortcut. Uses DialogAPI for modal flows.
struct StyleLibrarySettingsDestination: View {
  @ObservedObject var controller: AppController
  @ObservedObject var productLibrary: ProductLibrary
  @ObservedObject var developer: DeveloperSettings
  let onOpenStyles: (() -> Void)?
  let section: Binding<StyleLibrarySection>?
  var onSearchActiveChanged: (Bool) -> Void = { _ in }
  var onDetailActiveChanged: (Bool) -> Void = { _ in }

  @ObservedObject private var dialogAPI = DialogAPI.shared
  @State private var localSection = StyleLibrarySection.library
  @SceneStorage("openless.resumeStyleModelSetup") private var resumeModelSetup = false
  @State private var loadingModels = false
  @State private var configurationRevision = 0

  init(
    controller: AppController,
    onOpenStyles: (() -> Void)? = nil,
    section: Binding<StyleLibrarySection>? = nil,
    onSearchActiveChanged: @escaping (Bool) -> Void = { _ in },
    onDetailActiveChanged: @escaping (Bool) -> Void = { _ in }
  ) {
    self.controller = controller
    self.onOpenStyles = onOpenStyles
    self.section = section
    self.onSearchActiveChanged = onSearchActiveChanged
    self.onDetailActiveChanged = onDetailActiveChanged
    self.productLibrary = controller.library
    self.developer = controller.developer
  }

  var body: some View {
    StyleLibraryView(
      core: controller.styleLibraryCore,
      isBusy: controller.styleLibraryActivityBusy || productLibrary.busy || developer.busy,
      section: section ?? $localSection,
      configurationRevision: configurationRevision,
      onConfigureModels: {
        if controller.developerMode {
          openModelsWithFreshSnapshot()
        } else {
          confirmEnableDeveloperForModels()
        }
      },
      onSearchActiveChanged: onSearchActiveChanged,
      onDetailActiveChanged: onDetailActiveChanged,
      hapticsEnabled: controller.preferences.haptics
    )
    .onAppear { resumePendingModelSetup() }
    .onChange(of: controller.coreReady) { _ in resumePendingModelSetup() }
    .onChange(of: controller.restarting) { _ in resumePendingModelSetup() }
    .onReceive(NotificationCenter.default.publisher(for: Notification.Name("app.openless.ios.coreSyncRestoreCommitted"))) { _ in
      configurationRevision += 1
    }
  }

  private func confirmEnableDeveloperForModels() {
    Task { @MainActor in
      let accepted = await dialogAPI.confirm(
        "dev.toggle",
        title: "开启开发者模式？",
        message: "添加文字模型后，即可使用翻译和 AI 风格。",
        confirmTitle: "开启并配置"
      )
      guard accepted else { return }
      resumeModelSetup = true
      onOpenStyles?()
      await controller.reloadDeveloperMode(true)
      if !controller.developerMode { resumeModelSetup = false }
    }
  }

  private func openModelsWithFreshSnapshot() {
    guard !loadingModels else { return }
    loadingModels = true
    let epoch = controller.runtimeID
    Task {
      await developer.refresh()
      loadingModels = false
      guard controller.runtimeID == epoch, controller.developerMode, !controller.restarting else { return }
      let sheetID = UUID()
      dialogAPI.sheet("developer.models", id: sheetID, onDismiss: { configurationRevision += 1 }) {
        NavigationStack {
          DeveloperSettingsView(
            controller: controller,
            isPresentedInSheet: true,
            onModelConfigured: {
              configurationRevision += 1
              dialogAPI.dismissSheet(expectedID: sheetID)
            }
          )
        }
      }
    }
  }

  private func resumePendingModelSetup() {
    guard resumeModelSetup, controller.developerMode, controller.coreReady, !controller.restarting else { return }
    resumeModelSetup = false
    openModelsWithFreshSnapshot()
  }
}

// MARK: - Keyboard Installation Guide (S22)

struct KeyboardInstallationView: View {
  @ObservedObject var controller: AppController
  @State private var keyboardAdded = false

  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassSubpageNavBar(title: "添加键盘")

      ScrollView {
        VStack(spacing: 18) {
          // Hero Card
          VStack(spacing: 12) {
            HStack(spacing: 12) {
              OpenLessMark(size: 44)
              KubaiIconView(.keyboardPlus, size: 24, strokeWidth: 1.85, color: AppDesign.accent, secondaryColor: AppDesign.teal)
                .frame(width: 44, height: 44)
                .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: AppDesign.Radius.tile, style: .continuous))
                .overlay(
                  RoundedRectangle(cornerRadius: AppDesign.Radius.tile, style: .continuous)
                    .strokeBorder(AppDesign.outline, lineWidth: 0.5)
                )
            }
            Text("启用 OpenLess 键盘")
              .font(.title3.weight(.semibold))
            Text("在系统输入法中开启后，即可在任意应用直接语音输入")
              .font(.footnote)
              .foregroundStyle(AppDesign.ink2)
              .multilineTextAlignment(.center)
          }
          .frame(maxWidth: .infinity)
          .padding(.vertical, 22)
          .padding(.horizontal, 16)
          .background(
            LinearGradient(
              colors: [AppDesign.accentSoft, AppDesign.surface],
              startPoint: .topLeading,
              endPoint: .bottomTrailing
            ),
            in: RoundedRectangle(cornerRadius: AppDesign.Radius.card, style: .continuous)
          )
          .overlay(
            RoundedRectangle(cornerRadius: AppDesign.Radius.card, style: .continuous)
              .strokeBorder(AppDesign.outline, lineWidth: 0.5)
          )

          // 3-Step Status Checklist Card
          VStack(spacing: 0) {
            stepRow(
              number: "1",
              title: "1. 添加 OpenLess 键盘",
              subtitle: "系统设置 → 键盘 → 开启 OpenLess",
              done: keyboardAdded,
              badge: keyboardAdded ? "已添加" : "待添加"
            )
            Divider().padding(.leading, 56)
            stepRow(
              number: "2",
              title: "2. 允许完全访问",
              subtitle: "用于语音输入与同步设置",
              done: controller.groupAvailable,
              badge: controller.groupAvailable ? "已开启" : "待开启"
            )
            Divider().padding(.leading, 56)
            stepRow(
              number: "3",
              title: "3. 切换至 OpenLess",
              subtitle: "输入时切换键盘即可使用",
              done: false,
              badge: "待切换"
            )
          }
          .groupedInsetCard()
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 8)
        .padding(.bottom, 24)
      }
      .dockScrollClearance()
    }
    .background(AppDesign.canvas)
    .background(InteractivePopEnabler().frame(width: 0, height: 0))
    .navigationBarBackButtonHidden(true)
    .toolbar(.hidden, for: .navigationBar)
    .safeAreaInset(edge: .bottom) {
      Button {
        if let url = URL(string: UIApplication.openSettingsURLString) {
          UIApplication.shared.open(url)
        }
      } label: {
        HStack(spacing: 8) {
          KubaiIconView(.extLink, size: 17, strokeWidth: 2, color: .white)
          Text("打开系统设置")
            .font(.body.weight(.semibold))
        }
        .foregroundStyle(.white)
        .frame(maxWidth: .infinity, minHeight: 50)
        .background(AppDesign.accent, in: Capsule())
      }
      .buttonStyle(PressFeedbackStyle())
      .accessibilityIdentifier("openSystemSettings")
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.vertical, 12)
      .background(
        LinearGradient(
          colors: [AppDesign.canvas.opacity(0), AppDesign.canvas.opacity(0.95), AppDesign.canvas],
          startPoint: .top,
          endPoint: .bottom
        )
        .ignoresSafeArea(edges: .bottom)
      )
    }
    .onAppear { refreshKeyboardStatus() }
    .onReceive(NotificationCenter.default.publisher(for: UIApplication.didBecomeActiveNotification)) { _ in
      refreshKeyboardStatus()
    }
  }

  private func stepRow(number: String, title: String, subtitle: String, done: Bool, badge: String) -> some View {
    HStack(spacing: 12) {
      ZStack {
        Circle()
          .fill(done ? AppDesign.success.opacity(0.14) : AppDesign.surface2)
          .frame(width: 28, height: 28)
        if done {
          KubaiIconView(.check, size: 14, strokeWidth: 2.5, color: AppDesign.success)
        } else {
          Text(number)
            .font(.footnote.weight(.semibold))
            .monospacedDigit()
            .foregroundStyle(AppDesign.ink2)
        }
      }
      VStack(alignment: .leading, spacing: 2) {
        Text(LocalizedStringKey(title))
          .font(.subheadline.weight(.semibold))
          .foregroundStyle(.primary)
        Text(LocalizedStringKey(subtitle))
          .font(.caption)
          .foregroundStyle(AppDesign.ink2)
      }
      Spacer(minLength: 8)
      Text(LocalizedStringKey(badge))
        .font(.caption2.weight(.semibold))
        .foregroundStyle(done ? AppDesign.success : AppDesign.ink2)
        .padding(.horizontal, 9)
        .padding(.vertical, 4)
        .background(done ? AppDesign.success.opacity(0.12) : AppDesign.surface2, in: Capsule())
    }
    .padding(.horizontal, 16)
    .padding(.vertical, 14)
  }

  private func refreshKeyboardStatus() {
    let bundlePrefix = (Bundle.main.bundleIdentifier ?? "app.openless.ios") + ".keyboard"
    let enabled = (UserDefaults.standard.object(forKey: "AppleKeyboards") as? [String]) ?? []
    keyboardAdded = enabled.contains { $0 == bundlePrefix || $0.hasSuffix(".keyboard") && $0.contains("openless") }
  }
}

struct SettingsLabel: View {
  let title: String
  let symbol: String
  init(_ title: String, symbol: String) { self.title = title; self.symbol = symbol }
  var body: some View {
    HStack(spacing: 12) {
      IconTile(symbol: symbol, size: 28)
      Text(LocalizedStringKey(title))
    }.frame(minHeight: 36)
  }
}

// MARK: - Privacy (S30) & Licenses (S31)

private struct PrivacyView: View {
  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassSubpageNavBar(title: "隐私与数据")
      ScrollView {
        VStack(alignment: .leading, spacing: 20) {
          SettingsCard(title: "采集与存储") {
            privacyRow(icon: .mic, text: "仅在主动录音时采集")
            Divider().padding(.leading, 50)
            privacyRow(icon: .waveform, text: "识别未完成时保留可恢复录音")
            Divider().padding(.leading, 50)
            privacyRow(icon: .copy, text: "不自动读写剪贴板")
            Divider().padding(.leading, 50)
            privacyRow(icon: .keyboard, text: "键盘不联网，不上传输入内容")
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 8)
        .padding(.bottom, 24)
      }
      .dockScrollClearance()
    }
    .background(AppDesign.canvas)
    .background(InteractivePopEnabler().frame(width: 0, height: 0))
    .navigationBarBackButtonHidden(true)
    .toolbar(.hidden, for: .navigationBar)
  }

  private func privacyRow(icon: KubaiIconName, text: String) -> some View {
    HStack(spacing: 12) {
      KubaiIconView(icon, size: 17, strokeWidth: 1.85, color: AppDesign.accent)
        .frame(width: 22)
      Text(LocalizedStringKey(text))
        .font(.body)
        .foregroundStyle(.primary)
      Spacer()
    }
    .padding(.horizontal, 16)
    .frame(minHeight: 48)
  }
}

private struct LicenseView: View {
  let names = [
    "Dictus-iOS", "ios-keyboard-dictation", "sherpa-onnx", "onnxruntime", "librime", "rime-ice",
    "SymSpell", "prediction-data", "pinyin-simp", "boost", "marisa-trie",
    "yaml-cpp", "leveldb", "opencc", "rapidjson", "darts", "OpenLess",
  ]
  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassSubpageNavBar(title: "开源许可")
      ScrollView {
        VStack(alignment: .leading, spacing: 20) {
          SettingsCard(title: "特别鸣谢") {
            acknowledgementRow(
              name: "Dictus-iOS",
              displayTitle: "Dictus iOS",
              meta: "getdictus/dictus-ios · MIT",
              detail: "键盘 UI 布局、按键视觉与交互参考"
            )
            Divider().padding(.leading, 16)
            acknowledgementRow(
              name: "ios-keyboard-dictation",
              displayTitle: "ios-keyboard-dictation",
              meta: "stephancill/ios-keyboard-dictation · MIT",
              detail: "键盘内嵌麦克风采集与识别参考"
            )
            Divider().padding(.leading, 16)
            acknowledgementRow(
              name: "GlobalRefresh-PiP",
              displayTitle: "GlobalRefresh-PiP",
              meta: "Yoroin/GlobalRefresh-PiP · CaiWanFeng/PiP",
              detail: "画中画保活与共存适配参考"
            )
          }

          SettingsCard(title: "第三方开源组件") {
            ForEach(Array(names.enumerated()), id: \.element) { index, name in
              if index > 0 { Divider().padding(.leading, 16) }
              NavigationLink {
                LicenseDetailView(name: name)
              } label: {
                HStack {
                  Text(verbatim: name).foregroundStyle(.primary)
                  Spacer()
                  KubaiIconView(.chevR, size: 14, strokeWidth: 2, color: AppDesign.ink3)
                }
                .padding(.horizontal, 16)
                .frame(minHeight: 48)
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
            }
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 8)
        .padding(.bottom, 24)
      }
      .dockScrollClearance()
    }
    .background(AppDesign.canvas)
    .background(InteractivePopEnabler().frame(width: 0, height: 0))
    .navigationBarBackButtonHidden(true)
    .toolbar(.hidden, for: .navigationBar)
  }

  private func acknowledgementRow(name: String, displayTitle: String, meta: String, detail: String) -> some View {
    NavigationLink {
      LicenseDetailView(name: name)
    } label: {
      HStack(spacing: 12) {
        VStack(alignment: .leading, spacing: 3) {
          HStack(spacing: 6) {
            Text(verbatim: displayTitle)
              .font(.body.weight(.medium))
              .foregroundStyle(.primary)
            Text(verbatim: meta)
              .font(.caption)
              .foregroundStyle(AppDesign.ink2)
              .lineLimit(1)
          }
          Text(LocalizedStringKey(detail))
            .font(.footnote)
            .foregroundStyle(AppDesign.ink2)
            .fixedSize(horizontal: false, vertical: true)
        }
        Spacer(minLength: 8)
        KubaiIconView(.chevR, size: 14, strokeWidth: 2, color: AppDesign.ink3)
      }
      .padding(.horizontal, 16)
      .padding(.vertical, 12)
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
  }
}

private struct LicenseDetailView: View {
  let name: String
  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassSubpageNavBar(title: name)
      ScrollView {
        let url = Bundle.main.url(forResource: name + "-LICENSE", withExtension: "txt", subdirectory: "Licenses")
          ?? Bundle.main.url(forResource: name + "-NOTICE", withExtension: "txt", subdirectory: "Licenses")
        Text(url.flatMap { try? String(contentsOf: $0, encoding: .utf8) } ?? "请参阅工程中的许可文件。")
          .font(.footnote)
          .textSelection(.enabled)
          .frame(maxWidth: .infinity, alignment: .leading)
          .padding(20)
      }
    }
    .background(AppDesign.canvas)
    .background(InteractivePopEnabler().frame(width: 0, height: 0))
    .navigationBarBackButtonHidden(true)
    .toolbar(.hidden, for: .navigationBar)
  }
}
