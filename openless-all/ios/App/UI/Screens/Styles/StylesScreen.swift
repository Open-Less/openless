import OpenLessShared
import SwiftUI
import UniformTypeIdentifiers

// MARK: - L2 Styles Screen (P05: Compact Minimal Cards, Edit-Mode Right Shift, Center-Lifted Long Press, Zoom Detail, ZIP Import)

struct StylesScreen: View {
  @ObservedObject var content: ContentLibraryUseCase
  @ObservedObject var providers: ProviderConfigUseCase
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI
  let zoomNS: Namespace.ID

  @State private var editing = false
  @State private var selectedIDs: Set<String> = []
  @State private var departingIDs: Set<String> = []
  @State private var importerPresented = false
  @State private var marketButtonPulse = 0
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.appAccentColor) private var appAccentColor

  private var packs: [InstalledStyle] {
    content.installedStylesState.value?.packs ?? [
      InstalledStyle(id: "builtin.raw", name: "原文", description: "", kind: "builtin", baseMode: "raw", enabled: true, active: true),
    ]
  }

  private var activeStyleID: String {
    content.installedStylesState.value?.activeStylePackId ?? "builtin.raw"
  }

  private var removablePacks: [InstalledStyle] {
    packs.filter(\.canRemove)
  }

  var body: some View {
    let _ = appAccentColor
    ScrollView {
      VStack(alignment: .leading, spacing: 16) {
        if content.installedStylesState.isLoading && content.installedStylesState.value == nil {
          SkeletonCardListView(style: .styles)
        } else if packs.isEmpty {
          VStack(spacing: 0) {
            FlatEmptyStateView(
              icon: .sparkles,
              title: "尚无已安装风格",
              subtitle: "前往风格市场或导入本地风格包。"
            )
            Button {
              AppHaptics.selection()
              router.push(.styleMarket)
            } label: {
              Text("风格市场")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(.white)
                .padding(.horizontal, 20)
                .frame(height: 40)
                .contentShape(Capsule())
                .liquidGlassProminent(tint: AppDesign.accent)
            }
            .buttonStyle(LiquidGlassPressButtonStyle())
            .padding(.top, -24)
          }
        } else {
          LazyVStack(spacing: 10) {
            ForEach(packs) { style in
              styleRow(style)
            }
          }
        }

        if editing && !selectedIDs.isEmpty {
          Button {
            confirmDeleteSelectedStyles()
          } label: {
            HStack(spacing: 8) {
              KubaiLineIcon(.trash, size: 17, strokeWidth: 2.0)
              Text("移除 (\(selectedIDs.count))")
                .font(.subheadline.weight(.semibold))
            }
            .foregroundStyle(.white)
            .frame(maxWidth: .infinity)
            .frame(height: 48)
            .contentShape(Capsule())
            .liquidGlassProminent(tint: AppDesign.danger)
          }
          .buttonStyle(LiquidGlassPressButtonStyle())
          .padding(.top, 8)
        }
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.top, 8)
      .padding(.bottom, AppDesign.Space.dockClearance)
    }
    .scrollContentBackground(.hidden)
    .background { PersistentAppBackground() }
    .softScrollEdges([.top, .bottom])
    .navigationTitle("风格")
    .navigationBarTitleDisplayMode(.large)
    .toolbarBackground(.automatic, for: .navigationBar)
    .toolbar {
      ToolbarItemGroup(placement: .topBarTrailing) {
        if editing {
          Button("完成") {
            AppHaptics.selection()
            withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
              editing = false
              selectedIDs.removeAll()
            }
          }
          .font(.subheadline.weight(.semibold))
        } else {
          if !removablePacks.isEmpty {
            Button("管理") {
              AppHaptics.selection()
              withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
                editing = true
                selectedIDs.removeAll()
              }
            }
            .font(.subheadline.weight(.medium))
          }

          Button {
            marketButtonPulse += 1
            AppHaptics.selection()
            router.push(.styleMarket)
          } label: {
            KubaiLineIcon(.grid, size: 18, strokeWidth: 2.0, pulseTrigger: marketButtonPulse)
              .foregroundStyle(AppDesign.ink)
              .frame(width: 44, height: 44)
              .contentShape(Rectangle())
          }
          .accessibilityLabel("风格市场")
          .accessibilityIdentifier("stylesMarketButton")
        }
      }
    }
    .refreshable {
      await content.loadInstalledStyles()
    }
    .fileImporter(
      isPresented: $importerPresented,
      allowedContentTypes: [.zip],
      allowsMultipleSelection: false
    ) { result in
      handleArchiveImport(result)
    }
    .onChange(of: router.pendingImportStyleTrigger) { _ in
      if router.selectedTab == .styles {
        importerPresented = true
      }
    }
    .task {
      if content.installedStylesState.value == nil {
        await content.loadInstalledStyles()
      }
    }
  }

  // MARK: - Compact Minimal Style Row (Zero Long Descriptions, Rigid Right Shift in Edit Mode)

  private func styleRow(_ style: InstalledStyle) -> some View {
    let isActive = style.id == activeStyleID
    let selected = selectedIDs.contains(style.id)
    let departing = departingIDs.contains(style.id)

    return HStack(spacing: editing ? 12 : 0) {
      if editing {
        Button {
          guard style.canRemove else { return }
          toggleSelection(style.id)
        } label: {
          ZStack {
            Circle()
              .strokeBorder(
                style.canRemove ? (selected ? AppDesign.accent : AppDesign.inkTertiary) : AppDesign.inkTertiary.opacity(0.3),
                lineWidth: 1.8
              )
              .background(Circle().fill(selected ? AppDesign.accent : .clear))
              .frame(width: 24, height: 24)
            if selected {
              KubaiLineIcon(.check, size: 12, strokeWidth: 2.5)
                .foregroundStyle(.white)
            }
          }
        }
        .buttonStyle(.plain)
        .disabled(!style.canRemove)
        .transition(.scale(scale: 0.7).combined(with: .opacity))
      }

      compactStyleCard(style: style, isActive: isActive)
        .zoomTransitionSource(id: "style-\(style.id)", in: zoomNS)
        .onTapGesture {
          AppHaptics.selection()
          if editing {
            if style.canRemove { toggleSelection(style.id) }
          } else {
            router.push(.styleDetail(style))
          }
        }
        .onLongPressGesture(minimumDuration: 0.35) {
          guard !editing else { return }
          presentCenteredLift(for: style, isActive: isActive)
        }
    }
    .peelUpDeparture(departing)
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion), value: editing)
  }

  private func compactStyleCard(style: InstalledStyle, isActive: Bool) -> some View {
    RigidCardContainer(
      strokeColor: isActive ? AppDesign.accent.opacity(0.55) : AppDesign.cardBorder,
      strokeWidth: isActive ? 1.2 : 0.5
    ) {
      HStack(spacing: 12) {
        ZStack {
          RoundedRectangle(cornerRadius: AppDesign.Radius.inner, style: .continuous)
            .fill(isActive ? AppDesign.accentSoft : AppDesign.surfaceSecondary)
            .frame(width: 36, height: 36)
          KubaiLineIcon(style.isRaw ? .doc : .sparkles, size: 17, strokeWidth: 1.95)
            .foregroundStyle(isActive ? AppDesign.accent : AppDesign.inkSecondary)
        }

        VStack(alignment: .leading, spacing: 2) {
          Text(style.name)
            .font(.body.weight(.semibold))
            .foregroundStyle(AppDesign.ink)
            .lineLimit(1)

          HStack(spacing: 6) {
            Text(style.version)
              .font(.caption2.monospacedDigit())
              .foregroundStyle(AppDesign.inkTertiary)
            if let author = style.originAuthorLogin, !author.isEmpty {
              Text("@\(author)")
                .font(.caption2)
                .foregroundStyle(AppDesign.inkTertiary)
                .lineLimit(1)
            }
          }
        }

        Spacer()

        if !editing {
          if isActive {
            HStack(spacing: 4) {
              Text("当前风格")
                .font(.caption.weight(.semibold))
              KubaiLineIcon(.checkCircle, size: 16, strokeWidth: 2.1)
            }
            .foregroundStyle(AppDesign.accent)
          } else {
            Button {
              activateStyle(style)
            } label: {
              Text("使用")
                .font(.caption.weight(.semibold))
                .foregroundStyle(AppDesign.ink)
                .padding(.horizontal, 12)
                .padding(.vertical, 6)
                .liquidGlassCapsule(interactive: true)
                .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
                .contentShape(Rectangle())
            }
            .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
          }
        }
      }
      .padding(.horizontal, 14)
      .padding(.vertical, 12)
    }
  }

  // MARK: - L5 + L6 Centered Long-Press Card Lift

  private func presentCenteredLift(for style: InstalledStyle, isActive: Bool) {
    AppHaptics.impact(.medium)
    var actions: [CenterLiftMenuAction] = []
    if !isActive {
      actions.append(CenterLiftMenuAction(title: "设为当前", icon: .checkCircle) {
        activateStyle(style)
      })
    }
    actions.append(CenterLiftMenuAction(title: "查看详情", icon: .info) {
      router.push(.styleDetail(style))
    })
    if style.canRemove {
      actions.append(CenterLiftMenuAction(title: "移除", icon: .trash, isDestructive: true) {
        dialogAPI.confirm(title: "移除此风格？", confirmTitle: "移除") {
          removeStyles(ids: [style.id])
        }
      })
    }

    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.menuOpen, reduceMotion: reduceMotion)) {
      router.centerLift = CenterLiftPresentation(
        cardContent: AnyView(compactStyleCard(style: style, isActive: isActive)),
        actions: actions
      )
    }
  }

  // MARK: - Actions

  private func toggleSelection(_ id: String) {
    if selectedIDs.contains(id) {
      selectedIDs.remove(id)
    } else {
      selectedIDs.insert(id)
    }
  }

  private func activateStyle(_ style: InstalledStyle) {
    AppHaptics.selection()
    Task {
      do {
        try await content.setActiveStylePack(id: style.id)
        dialogAPI.showToast("已选用", tone: .success)
      } catch {
        dialogAPI.showToast(error.localizedDescription, tone: .error)
      }
    }
  }

  private func confirmDeleteSelectedStyles() {
    let ids = Array(selectedIDs)
    guard !ids.isEmpty else { return }
    dialogAPI.confirm(
      title: "移除此风格？",
      message: "将移除选中的 \(ids.count) 个风格。",
      confirmTitle: "移除"
    ) {
      withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)) {
        editing = false
        selectedIDs.removeAll()
      }
      removeStyles(ids: ids)
    }
  }

  private func removeStyles(ids: [String]) {
    withAnimation(.easeOut(duration: AppDesign.Motion.peelDuration)) {
      departingIDs.formUnion(ids)
    }
    Task {
      try? await Task.sleep(for: .milliseconds(220))
      do {
        try await content.deleteStylePacks(ids: ids)
        departingIDs.subtract(ids)
        dialogAPI.showToast("已移除", tone: .success)
      } catch {
        departingIDs.subtract(ids)
        dialogAPI.showToast(error.localizedDescription, tone: .error)
      }
    }
  }

  private func handleArchiveImport(_ result: Result<[URL], Error>) {
    switch result {
    case .failure(let error):
      dialogAPI.showToast(error.localizedDescription, tone: .error)
    case .success(let urls):
      guard let url = urls.first else { return }
      Task {
        do {
          let base64 = try StyleArchiveImport.readBoundedBase64(from: url)
          try await content.importStyleArchive(base64: base64)
          dialogAPI.showToast("已导入风格包", tone: .success)
        } catch {
          dialogAPI.showToast(error.localizedDescription, tone: .error)
        }
      }
    }
  }
}

// MARK: - L3 Style Detail View (P06: Zoom Transition + Active Sync)

struct StyleDetailView: View {
  let style: InstalledStyle
  @ObservedObject var content: ContentLibraryUseCase
  @ObservedObject var providers: ProviderConfigUseCase
  @ObservedObject var dialogAPI: DialogAPI
  @Environment(\.dismiss) private var dismiss

  private var isActive: Bool {
    content.installedStylesState.value?.activeStylePackId == style.id
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        RigidCardContainer {
          VStack(alignment: .leading, spacing: 12) {
            HStack {
              VStack(alignment: .leading, spacing: 4) {
                Text(style.name)
                  .font(.title3.weight(.bold))
                  .foregroundStyle(AppDesign.ink)
                Text("版本 \(style.version)")
                  .font(.caption.monospacedDigit())
                  .foregroundStyle(AppDesign.inkSecondary)
              }
              Spacer()
              if isActive {
                HStack(spacing: 4) {
                  Text("当前风格")
                    .font(.caption.weight(.semibold))
                  Image(systemName: "checkmark.circle.fill")
                    .font(.caption.weight(.semibold))
                }
                .foregroundStyle(AppDesign.accent)
              }
            }

            if !style.description.isEmpty {
              Text(style.description)
                .font(.subheadline)
                .foregroundStyle(AppDesign.inkSecondary)
                .fixedSize(horizontal: false, vertical: true)
            }

            Button {
              Task {
                do {
                  try await content.setActiveStylePack(id: style.id)
                  dialogAPI.showToast("已选用", tone: .success)
                } catch {
                  dialogAPI.showToast(error.localizedDescription, tone: .error)
                }
              }
            } label: {
              Text(isActive ? "已选用" : "设为当前")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(.white)
                .frame(maxWidth: .infinity)
                .frame(height: 44)
                .contentShape(Capsule())
                .liquidGlassProminent(
                  tint: isActive ? AppDesign.success : AppDesign.accent,
                  interactive: !isActive
                )
            }
            .buttonStyle(LiquidGlassPressButtonStyle())
            .disabled(isActive)
          }
          .padding(16)
        }

        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "详细信息")
          FlatGroupContainer {
            infoRow(title: "基础模式", value: localizedBaseMode(style.baseMode))
            if let model = style.recommendedModel, !model.isEmpty {
              FlatRowDivider()
              infoRow(title: "模型", value: model)
            }
            if let author = style.originAuthorLogin, !author.isEmpty {
              FlatRowDivider()
              infoRow(title: "作者", value: "@\(author)")
            }
          }
        }

        if style.canRemove {
          Button {
            dialogAPI.confirm(title: "移除此风格？", confirmTitle: "移除") {
              Task {
                do {
                  try await content.deleteStylePacks(ids: [style.id])
                  dismiss()
                } catch {
                  dialogAPI.showToast(error.localizedDescription, tone: .error)
                }
              }
            }
          } label: {
            Text("移除")
              .font(.body.weight(.semibold))
              .foregroundStyle(.white)
              .frame(maxWidth: .infinity)
              .frame(height: 48)
              .contentShape(Capsule())
              .liquidGlassProminent(tint: AppDesign.danger)
          }
          .buttonStyle(LiquidGlassPressButtonStyle())
        }
      }
      .padding(AppDesign.Space.page)
    }
    .softScrollEdges()
    .opaqueRouteSurface()
    .navigationTitle(style.name)
    .navigationBarTitleDisplayMode(.inline)
  }

  private func infoRow(title: String, value: String) -> some View {
    HStack {
      Text(title)
        .font(.subheadline)
        .foregroundStyle(AppDesign.inkSecondary)
      Spacer()
      Text(value)
        .font(.subheadline)
        .foregroundStyle(AppDesign.ink)
    }
    .padding(.horizontal, 16)
    .frame(minHeight: 48)
  }

  private func localizedBaseMode(_ mode: String) -> String {
    switch mode.lowercased() {
    case "raw": return "原文"
    case "polish": return "润色"
    case "translate", "translation": return "翻译"
    case "edit", "voice_edit": return "语音编辑"
    default: return mode
    }
  }
}
