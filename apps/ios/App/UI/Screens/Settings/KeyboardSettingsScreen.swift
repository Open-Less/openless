import OpenLessShared
import SwiftUI
import UIKit

// MARK: - L2 Keyboard Settings Screen (P10: 1:1 SharedKeyboardModels Preview + 4-Stop Height Snap + Native Menus)

struct KeyboardSettingsScreen: View {
  @ObservedObject var controller: AppController
  @ObservedObject var voice: VoiceSessionUseCase
  @ObservedObject var content: ContentLibraryUseCase
  @ObservedObject var permissions: IOSPermissionStore
  let router: AppRouter
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.adaptiveWindow) private var adaptiveWindow
  @Environment(\.verticalSizeClass) private var verticalSizeClass
  @Environment(\.horizontalSizeClass) private var horizontalSizeClass

  private var activeStyleID: String {
    content.installedStylesState.value?.activeStylePackId ?? "builtin.raw"
  }

  private var activeStyleTitle: String {
    let localizer = controller.interfacePreferences.localizer
    if activeStyleID == "builtin.raw" {
      return localizer.text("原样")
    }
    guard let name = content.installedStylesState.value?.packs.first(where: { $0.id == activeStyleID })?.name else {
      return localizer.text("原文")
    }
    return name == "Raw" ? localizer.text("原文") : name
  }

  private var heightStepBinding: Binding<Double> {
    Binding(
      get: {
        Double(KeyboardHeightScale.allCases.firstIndex(of: voice.preferences.heightScale) ?? 1)
      },
      set: { raw in
        let index = max(0, min(KeyboardHeightScale.allCases.count - 1, Int(raw.rounded())))
        let next = KeyboardHeightScale.allCases[index]
        if next != voice.preferences.heightScale {
          AppHaptics.selection()
          voice.updatePreferences { $0.heightScale = next }
        }
      }
    )
  }

  private var isDefaultHeight: Bool {
    voice.preferences.heightScale == .standard
  }

  private var isCompactHeight: Bool {
    verticalSizeClass == .compact
  }

  private var isRegularPad: Bool {
    UIDevice.current.userInterfaceIdiom == .pad && horizontalSizeClass == .regular
  }

  private var previewNeedsGlobe: Bool {
    adaptiveWindow.windowSize.height > 0
      && adaptiveWindow.safeAreaInsets.bottom == 0
      && !adaptiveWindow.usesSideRail
  }

  private var windowGeometry: KeyPlaneGeometry {
    let railEdge = adaptiveWindow.sideRailEdge
    let division = adaptiveWindow.divisionRegions.first {
      $0.intersects(adaptiveWindow.fullRect) && $0.height > $0.width
    }
    return KeyPlaneGeometry(
      width: adaptiveWindow.windowSize.width,
      compactHeight: isCompactHeight,
      regularPad: isRegularPad,
      hasSideRail: railEdge != nil,
      safeLeft: railEdge == .leading ? 0 : adaptiveWindow.safeAreaInsets.leading,
      safeRight: railEdge == .trailing ? 0 : adaptiveWindow.safeAreaInsets.trailing,
      division: division
    )
  }

  private var realKeyboardHeight: Int {
    Int(windowGeometry.totalKeyboardHeight(scale: voice.preferences.heightScale).rounded())
  }

  /// Width available to the keyboard preview inside the current detail pane.
  private var previewAvailableWidth: CGFloat {
    if let split = adaptiveWindow.settingsSplitRects(detailMinimumWidth: 344) {
      return min(max(0, split.detail.width), 680)
    }
    return adaptiveWindow.usableWidth > 0 ? adaptiveWindow.usableWidth : windowGeometry.width
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        // 1:1 Real Physical Width & Height OpenLess Keyboard Live Preview
        VStack(alignment: .leading, spacing: 0) {
          HStack(alignment: .firstTextBaseline) {
            FlatSectionHeader(title: "键盘")
            Spacer()
            Text("\(realKeyboardHeight) pt")
              .font(.caption.monospacedDigit())
              .foregroundStyle(AppDesign.inkTertiary)
              .padding(.bottom, 8)
          }
          .padding(.horizontal, AppDesign.Space.page)

          let naturalWidth = windowGeometry.width
          let availableWidth = max(1, previewAvailableWidth)
          let scale = min(1, availableWidth / naturalWidth)
          let scaledHeight = CGFloat(realKeyboardHeight) * scale
          VStack(alignment: .leading, spacing: 6) {
            if scale < 0.985 {
              Label("缩略预览", systemImage: "rectangle.compress.vertical")
                .font(.caption.weight(.medium))
                .foregroundStyle(AppDesign.inkSecondary)
                .padding(.horizontal, AppDesign.Space.page)
                .accessibilityIdentifier("dictusKeyboardPreviewThumbnailBadge")
            }
            DictusKeyboardPreviewCard(
              heightScale: voice.preferences.heightScale,
              voiceButtonPlacement: voice.preferences.voiceButtonPlacement,
              longPressSpaceRecords: voice.preferences.longPressSpaceRecords,
              language: voice.preferences.language,
              activeStyleTitle: activeStyleTitle,
              localizer: controller.interfacePreferences.localizer,
              fullSizeGeometry: windowGeometry,
              activeStyleID: activeStyleID,
              needsGlobe: previewNeedsGlobe,
              compactHeight: isCompactHeight,
              regularPad: isRegularPad,
              autoCapitalization: voice.preferences.autoCapitalization
            )
            .frame(width: naturalWidth)
            .scaleEffect(scale, anchor: .topLeading)
            .frame(width: naturalWidth * scale, height: scaledHeight, alignment: .topLeading)
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityIdentifier("dictusKeyboardPreviewCard")
          }
        }

        VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        // 4-Stop Height Scale Slider (90% / 100% / 110% / 120%) + Instant Reset
        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "键盘高度")
          FlatGroupContainer {
            VStack(spacing: 12) {
              HStack {
                Text("高度比例")
                  .font(.body)
                  .foregroundStyle(AppDesign.ink)
                Spacer()
                Button {
                  AppHaptics.selection()
                  withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)) {
                    voice.updatePreferences { $0.heightScale = .standard }
                  }
                } label: {
                  Text("重置")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(AppDesign.accent)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 4)
                    .liquidGlassCapsule(interactive: true, tint: AppDesign.accent)
                    .frame(minWidth: 44, minHeight: 44)
                    .contentShape(Rectangle())
                }
                .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
                .padding(.trailing, 4)
                .opacity(isDefaultHeight ? 0 : 1)
                .allowsHitTesting(!isDefaultHeight)
                .accessibilityHidden(isDefaultHeight)
                .animation(.easeOut(duration: 0.16), value: isDefaultHeight)

                Text("\(Int((voice.preferences.heightScale.factor * 100).rounded()))%")
                  .font(.subheadline.monospacedDigit())
                  .foregroundStyle(AppDesign.inkSecondary)
                  .frame(minWidth: 42, alignment: .trailing)
              }
              .frame(minHeight: 44)

              Slider(value: heightStepBinding, in: 0...3, step: 1)
                .tint(AppDesign.accent)

              HStack {
                ForEach(KeyboardHeightScale.allCases, id: \.self) { scale in
                  Text("\(Int((scale.factor * 100).rounded()))%")
                    .font(.caption2.monospacedDigit())
                    .foregroundStyle(voice.preferences.heightScale == scale ? AppDesign.accent : AppDesign.inkTertiary)
                    .frame(maxWidth: .infinity)
                }
              }
            }
            .padding(16)
          }
        }

        // Native Menus for Voice Button Placement & Spacebar Long Press
        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "语音")
          FlatGroupContainer {
            HStack {
              Text("语音按钮位置")
                .font(.body)
                .foregroundStyle(AppDesign.ink)
              Spacer()
              Picker(
                "语音按钮位置",
                selection: Binding(
                  get: { voice.preferences.voiceButtonPlacement },
                  set: { next in voice.updatePreferences { $0.voiceButtonPlacement = next } }
                )
              ) {
                Text("顶部工具栏").tag(VoiceButtonPlacement.toolbar)
                Text("底部按键行").tag(VoiceButtonPlacement.bottomRow)
                Text("仅长按空格").tag(VoiceButtonPlacement.spaceLongPress)
              }
              .pickerStyle(.menu)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 52)

            FlatRowDivider()

            HStack {
              Text("空格键长按")
                .font(.body)
                .foregroundStyle(AppDesign.ink)
              Spacer()
              Picker(
                "空格键长按",
                selection: Binding(
                  get: { voice.preferences.longPressSpaceRecords },
                  set: { next in voice.updatePreferences { $0.longPressSpaceRecords = next } }
                )
              ) {
                Text("按住录音").tag(true)
                Text("移动光标").tag(false)
              }
              .pickerStyle(.menu)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 52)
          }
        }

        // Haptic Feedback Strength Picker
        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "反馈")
          FlatGroupContainer {
            HStack {
              Text("震动强度")
                .font(.body)
                .foregroundStyle(AppDesign.ink)
              Spacer()
              Picker(
                "震动强度",
                selection: Binding(
                  get: { voice.preferences.hapticStrength },
                  set: { next in
                    previewHaptic(next)
                    voice.updatePreferences { $0.hapticStrength = next }
                  }
                )
              ) {
                Text("关闭").tag(HapticFeedbackStrength.off)
                Text("轻柔").tag(HapticFeedbackStrength.light)
                Text("标准").tag(HapticFeedbackStrength.medium)
                Text("强劲").tag(HapticFeedbackStrength.heavy)
              }
              .pickerStyle(.menu)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 52)
          }
        }

        // Setup & In-App Trial Entries
        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "添加与切换键盘")
          FlatGroupContainer {
            Button {
              AppHaptics.selection()
              router.push(.keyboardInstallation)
            } label: {
              HStack {
                Text("添加 OpenLess 键盘")
                  .font(.body)
                  .foregroundStyle(AppDesign.ink)
                Spacer()
                Text(keyboardSummaryBadge.title)
                  .font(.subheadline)
                  .foregroundStyle(keyboardSummaryBadge.color)
                KubaiLineIcon(.chevR, size: 13)
                  .foregroundStyle(AppDesign.inkTertiary)
              }
              .padding(.horizontal, 16)
              .frame(minHeight: 52)
              .contentShape(Rectangle())
            }
            .buttonStyle(FlatRowButtonStyle())

            FlatRowDivider()

            Button {
              AppHaptics.selection()
              router.push(.keyboardTrial)
            } label: {
              HStack {
                Text("试用键盘")
                  .font(.body)
                  .foregroundStyle(AppDesign.ink)
                Spacer()
                KubaiLineIcon(.chevR, size: 13)
                  .foregroundStyle(AppDesign.inkTertiary)
              }
              .padding(.horizontal, 16)
              .frame(minHeight: 52)
              .contentShape(Rectangle())
            }
            .buttonStyle(FlatRowButtonStyle())
          }
        }
        }
        .padding(.horizontal, AppDesign.Space.page)
      }
      .padding(.top, AppDesign.Space.page)
      .padding(.bottom, 40)
      .animation(
        AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion),
        value: voice.preferences.heightScale
      )
    }
    .softScrollEdges()
    .opaqueRouteSurface()
    .navigationTitle("键盘")
    .navigationBarTitleDisplayMode(.inline)
    .onAppear {
      Task { _ = await permissions.refresh() }
    }
  }

  private var keyboardSummaryBadge: (title: LocalizedStringKey, color: Color) {
    let snap = permissions.snapshot
    guard snap.appGroup.isReachable else {
      return ("共享容器不可用", .orange)
    }
    switch snap.keyboardFullAccess {
    case .granted:
      return ("最近已确认", AppDesign.success)
    case .denied:
      return ("未开启完全访问", .orange)
    case .unknown:
      return ("待键盘确认", .orange)
    }
  }

  private func previewHaptic(_ strength: HapticFeedbackStrength) {
    switch strength {
    case .off:
      return
    case .light:
      AppHaptics.impact(.light)
    case .medium:
      AppHaptics.impact(.medium)
    case .heavy:
      AppHaptics.impact(.heavy)
    }
  }
}

// MARK: - Keyboard Installation Guide Screen

struct KeyboardInstallationView: View {
  @ObservedObject var permissions: IOSPermissionStore

  private var appGroupStatusText: Text {
    switch permissions.snapshot.appGroup {
    case .reachable:
      Text("共享容器可用")
    case .containerMissing:
      Text("共享容器未就绪，请检查团队签名与 App Group。")
    case .storageUnavailable:
      Text("共享存储不可用，请重试")
    }
  }

  private var appGroupReachable: Bool {
    permissions.snapshot.appGroup.isReachable
  }

  private var fullAccessStatusText: Text {
    switch permissions.snapshot.keyboardFullAccess {
    case .granted(let time):
      Text("键盘扩展已报告允许完全访问") + Text(" · ") + Text(time, style: .time)
    case .denied(let time):
      Text("键盘扩展已报告未开启完全访问") + Text(" · ") + Text(time, style: .time)
    case .unknown:
      Text("仅由键盘扩展报告，请在输入框切换到 OpenLess 键盘确认")
    }
  }

  private var fullAccessConfirmed: Bool {
    permissions.snapshot.isKeyboardFullAccessConfirmed
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        RigidCardContainer(shadowEnabled: true) {
          VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
              KubaiLineIcon(.keyboardPlus, size: 24, strokeWidth: 1.9)
                .foregroundStyle(AppDesign.accent)
              Text("让 OpenLess 出现在键盘里")
                .font(.headline.weight(.bold))
                .foregroundStyle(AppDesign.ink)
            }
            Text("基础中英文输入无需完全访问。语音控制与主应用的偏好同步需要共享容器。")
              .font(.subheadline)
              .foregroundStyle(AppDesign.inkSecondary)
              .fixedSize(horizontal: false, vertical: true)
          }
          .padding(16)
        }

        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "设置步骤与完全访问说明")
          FlatGroupContainer {
            stepRow(number: "1", title: "打开系统设置", subtitle: "通用 → 键盘 → 键盘 → 添加新键盘")
            FlatRowDivider(leadingInset: 54)
            stepRow(number: "2", title: "选择 OpenLess", subtitle: "点击 OpenLess 键盘 → 允许完全访问")
            FlatRowDivider(leadingInset: 54)
            stepRow(number: "3", title: "切换输入法", subtitle: "在输入框中长按地球键，选择 OpenLess")
          }
        }

        FlatGroupContainer {
          HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 3) {
              Text("共享容器")
                .font(.body.weight(.medium))
                .foregroundStyle(AppDesign.ink)
              appGroupStatusText
                .font(.caption)
                .foregroundStyle(appGroupReachable ? AppDesign.success : AppDesign.inkSecondary)
            }
            Spacer()
            KubaiLineIcon(appGroupReachable ? .checkCircle : .info, size: 20)
              .foregroundStyle(appGroupReachable ? AppDesign.success : Color.orange)
          }
          .padding(16)

          FlatRowDivider()

          HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 3) {
              Text("键盘完全访问")
                .font(.body.weight(.medium))
                .foregroundStyle(AppDesign.ink)
              fullAccessStatusText
                .font(.caption)
                .foregroundStyle(fullAccessConfirmed ? AppDesign.success : AppDesign.inkSecondary)
            }
            Spacer()
            KubaiLineIcon(fullAccessConfirmed ? .checkCircle : .info, size: 20)
              .foregroundStyle(fullAccessConfirmed ? AppDesign.success : Color.orange)
          }
          .padding(16)
        }

        Button {
          AppHaptics.selection()
          permissions.openSystemSettings()
        } label: {
          Text("前往系统设置")
            .font(.headline)
            .foregroundStyle(.white)
            .frame(maxWidth: .infinity)
            .frame(height: 50)
            .contentShape(Capsule())
            .liquidGlassProminent(tint: AppDesign.accent)
        }
        .buttonStyle(LiquidGlassPressButtonStyle())
      }
      .padding(AppDesign.Space.page)
    }
    .softScrollEdges()
    .opaqueRouteSurface()
    .navigationTitle("添加键盘")
    .navigationBarTitleDisplayMode(.inline)
    .onAppear {
      Task { _ = await permissions.refresh() }
    }
  }

  private func stepRow(number: String, title: String, subtitle: String) -> some View {
    HStack(spacing: 14) {
      Text(number)
        .font(.subheadline.weight(.bold).monospacedDigit())
        .foregroundStyle(AppDesign.accent)
        .frame(width: 28, height: 28)
        .background(Circle().fill(AppDesign.accentSoft))
      VStack(alignment: .leading, spacing: 2) {
        Text(title)
          .font(.body.weight(.medium))
          .foregroundStyle(AppDesign.ink)
        Text(subtitle)
          .font(.caption)
          .foregroundStyle(AppDesign.inkSecondary)
      }
      Spacer()
    }
    .padding(.horizontal, 14)
    .padding(.vertical, 13)
  }
}

// MARK: - In-App Keyboard & Voice Dictation Trial Screen

struct KeyboardTrialView: View {
  private func startVoiceTrial() {
    guard trialTask == nil else { return }
    trialTask = Task { @MainActor in
      defer { trialTask = nil }
      await voice.startVoiceTrial()
    }
  }

  @ObservedObject var voice: VoiceSessionUseCase
  @ObservedObject private var telemetry: VoiceLiveTelemetry
  @ObservedObject var preferences: AppInterfacePreferences

  @State private var trialTask: Task<Void, Never>?
  @State private var trialText = ""
  @State private var focusTask: Task<Void, Never>?
  @FocusState private var fieldFocused: Bool
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  init(voice: VoiceSessionUseCase, preferences: AppInterfacePreferences) {
    self.voice = voice
    self._telemetry = ObservedObject(wrappedValue: voice.liveTelemetry)
    self.preferences = preferences
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        RigidCardContainer {
          TextField("在这里输入一些文字…", text: $trialText, axis: .vertical)
            .font(.body)
            .foregroundStyle(AppDesign.ink)
            .lineLimit(5...10)
            .focused($fieldFocused)
            .padding(16)
        }

        // In-App Voice Dictation Test Bar reusing Shared Dictus Controls
        RigidCardContainer {
          VStack(spacing: 0) {
            ZStack {
              if voice.phase.isBusy {
                DictusRecordingOverlayView(
                  phase: voice.phase,
                  level: telemetry.liveLevel,
                  elapsedSeconds: telemetry.elapsedSeconds,
                  partialText: nil,
                  localizer: preferences.localizer,
                  onCancel: {
                    Task { await voice.cancelSession() }
                  },
                  onConfirm: {
                    Task { await voice.finishSession() }
                  }
                )
                .transition(
                  reduceMotion
                    ? .opacity
                    : .asymmetric(
                      insertion: .scale(scale: 0.34, anchor: .trailing).combined(with: .opacity),
                      removal: .scale(scale: 0.38, anchor: .trailing).combined(with: .opacity)
                    )
                )
              } else {
                HStack {
                  VStack(alignment: .leading, spacing: 3) {
                    Text("开始说话")
                      .font(.subheadline.weight(.semibold))
                      .foregroundStyle(AppDesign.ink)
                    FieldMessageSlot(
                      error: voice.errorMessage,
                      hint: "轻点开始，再点结束。",
                      lines: 1
                    )
                  }
                  Spacer()
                  DictusVoiceCapsuleButton(
                    phase: voice.phase,
                    isEnabled: true,
                    onTap: startVoiceTrial,
                    onTouchDownStart: startVoiceTrial
                  )
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 10)
                .transition(
                  reduceMotion
                    ? .opacity
                    : .asymmetric(
                      insertion: .opacity,
                      removal: .opacity.combined(with: .scale(scale: 0.96, anchor: .leading))
                    )
                )
              }
            }
            .frame(minHeight: 68)
            .animation(
              AppDesign.Motion.resolve(AppDesign.Motion.panelDrawerExpand, reduceMotion: reduceMotion),
              value: voice.phase.isBusy
            )

            AnimatedHeightReveal(isExpanded: voice.phase.isBusy && !telemetry.partialText.isEmpty) {
              Text(telemetry.partialText)
                .font(.subheadline)
                .foregroundStyle(AppDesign.ink)
                .lineLimit(2)
                .truncationMode(.head)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 14)
                .padding(.bottom, 10)
            }
          }
        }
      }
      .padding(AppDesign.Space.page)
    }
    .softScrollEdges()
    .opaqueRouteSurface()
    .navigationTitle("试用键盘")
    .navigationBarTitleDisplayMode(.inline)
    .onAppear {
      focusTask?.cancel()
      focusTask = Task { @MainActor in
        try? await Task.sleep(for: .milliseconds(reduceMotion ? 40 : 220))
        guard !Task.isCancelled else { return }
        fieldFocused = true
      }
    }
    .onDisappear {
      trialTask?.cancel()
      focusTask?.cancel()
      focusTask = nil
    }
    .onChange(of: voice.lastOutcome) { outcome in
      if let text = outcome?.bestText, !text.isEmpty {
        if !trialText.isEmpty && !trialText.hasSuffix(" ") {
          trialText += " "
        }
        trialText += text
      }
    }
  }
}
