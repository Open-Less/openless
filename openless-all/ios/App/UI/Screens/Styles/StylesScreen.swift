import SwiftUI
import UniformTypeIdentifiers

// MARK: - L2 Installed Styles Screen

struct StylesScreen: View {
  @ObservedObject var controller: AppController
  @ObservedObject var styleLibrary: StyleLibrary
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI

  @State private var isEditing = false
  @State private var selectedIDs: Set<String> = []
  @State private var departingIDs: Set<String> = []
  @State private var importerPresented = false

  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var packs: [InstalledStyle] {
    styleLibrary.snapshot?.packs ?? []
  }

  private var removablePacks: [InstalledStyle] {
    packs.filter(\.canRemove)
  }

  var body: some View {
    ZStack(alignment: .bottom) {
      ScrollView {
        VStack(alignment: .leading, spacing: 14) {
          headerBar

          if let err = styleLibrary.installedError ?? styleLibrary.error, !err.isEmpty {
            statusBanner(text: err, tone: Color.orange)
          }

          if packs.isEmpty && !styleLibrary.localLoading {
            FlatEmptyStateView(
              icon: .sparkles,
              title: "暂无风格",
              subtitle: "从风格市场发现更多表达风格，或导入自定义风格包。",
              actionTitle: "浏览风格市场",
              action: { router.push(.styleMarket) }
            )
            .padding(.top, 28)
          } else {
            LazyVStack(spacing: 10) {
              ForEach(packs) { style in
                styleCardRow(style)
              }
            }
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 12)
        .padding(.bottom, isEditing ? 96 : 32)
      }
      .softScrollEdges()
      .refreshable {
        await styleLibrary.load()
      }

      if isEditing {
        editActionBar
          .transition(.move(edge: .bottom).combined(with: .opacity))
      }
    }
    .fileImporter(
      isPresented: $importerPresented,
      allowedContentTypes: [.zip],
      allowsMultipleSelection: false
    ) { result in
      handleImport(result)
    }
    .task {
      if styleLibrary.snapshot == nil {
        await styleLibrary.load(silent: true)
      }
    }
    .onChange(of: router.pendingImportStyleTrigger) { _ in
      if router.selectedTab == .styles {
        importerPresented = true
      }
    }
    .onChange(of: styleLibrary.notice) { msg in
      if let msg, !msg.isEmpty {
        dialogAPI.showToast(msg, tone: .info)
      }
    }
    .animation(
      AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion),
      value: isEditing
    )
    .animation(
      AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion),
      value: packs.map(\.id)
    )
  }

  // MARK: - Header

  private var headerBar: some View {
    HStack(alignment: .center, spacing: 10) {
      Text("风格")
        .font(.system(size: 30, weight: .bold))
        .foregroundStyle(AppDesign.ink)

      if !packs.isEmpty {
        Text("\(packs.count)")
          .font(.subheadline.weight(.medium))
          .foregroundStyle(AppDesign.inkSecondary)
          .padding(.horizontal, 9)
          .padding(.vertical, 3)
          .background(Capsule().fill(AppDesign.surfaceSecondary))
      }

      Spacer()

      if isEditing {
        Button("完成") {
          withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
            isEditing = false
            selectedIDs.removeAll()
          }
        }
        .font(.subheadline.weight(.semibold))
        .foregroundStyle(AppDesign.accent)
        .padding(.horizontal, 14)
        .frame(height: 36)
        .liquidGlassCapsule(interactive: true)
      } else {
        HStack(spacing: 10) {
          LiquidGlassCircleButton(
            icon: .grid,
            accessibilityLabel: "风格市场",
            size: 38
          ) {
            router.push(.styleMarket)
          }

          Menu {
            Button {
              router.push(.styleMarket)
            } label: {
              Label("风格市场", systemImage: "square.grid.2x2")
            }

            Button {
              router.push(.translation)
            } label: {
              Label("翻译语言设置", systemImage: "character.bubble")
            }

            Button {
              importerPresented = true
            } label: {
              Label("导入风格包 (.zip)", systemImage: "square.and.arrow.down")
            }

            if !removablePacks.isEmpty {
              Divider()
              Button {
                withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
                  isEditing = true
                  selectedIDs.removeAll()
                }
              } label: {
                Label("编辑风格", systemImage: "checkmark.circle")
              }
            }
          } label: {
            KubaiLineIcon(.more, size: 18, strokeWidth: 2.0)
              .foregroundStyle(AppDesign.ink)
              .frame(width: 38, height: 38)
              .contentShape(Circle())
          }
          .liquidGlassCircle(interactive: true)
          .accessibilityLabel("风格菜单")
        }
      }
    }
    .frame(minHeight: 42)
  }

  // MARK: - Style Row (Zero Long Description Paragraphs)

  @ViewBuilder
  private func styleCardRow(_ style: InstalledStyle) -> some View {
    let isSelected = selectedIDs.contains(style.id)
    let isDeparting = departingIDs.contains(style.id)
    let canActivate = styleLibrary.capabilities?.canActivate(style) ?? style.isRaw
    let isActivating = styleLibrary.activatingStyleID == style.id

    RigidCardContainer(
      cornerRadius: AppDesign.Radius.panel,
      strokeColor: style.active ? AppDesign.accent.opacity(0.6) : (isSelected ? AppDesign.accent : AppDesign.cardBorder),
      strokeWidth: style.active || isSelected ? 1.4 : 0.5,
      shadowEnabled: true
    ) {
      HStack(spacing: 12) {
        if isEditing {
          Group {
            if style.canRemove {
              selectionCheckbox(selected: isSelected)
            } else {
              Circle()
                .strokeBorder(AppDesign.inkTertiary.opacity(0.35), lineWidth: 1.5)
                .frame(width: 22, height: 22)
                .opacity(0.35)
            }
          }
          .transition(.move(edge: .leading).combined(with: .opacity))
        }

        // Icon Tile
        ZStack {
          RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous)
            .fill(style.active ? AppDesign.accentSoft : AppDesign.surfaceSecondary)
            .frame(width: 40, height: 40)
          KubaiLineIcon(style.isRaw ? .waveform : .sparkles, size: 18)
            .foregroundStyle(style.active ? AppDesign.accent : AppDesign.inkSecondary)
        }

        // Concise Title + Mode Badge Only (NO long description paragraphs)
        VStack(alignment: .leading, spacing: 4) {
          Text(style.name)
            .font(.body.weight(.semibold))
            .foregroundStyle(style.enabled ? AppDesign.ink : AppDesign.inkTertiary)
            .lineLimit(1)

          HStack(spacing: 6) {
            Text(style.isRaw ? "内置" : (style.canRemove ? "已导入" : "预设"))
              .font(.caption2.weight(.medium))
              .foregroundStyle(AppDesign.inkSecondary)
              .padding(.horizontal, 7)
              .padding(.vertical, 2)
              .background(Capsule().fill(AppDesign.surfaceSecondary))

            if !style.enabled {
              Text("已停用")
                .font(.caption2.weight(.medium))
                .foregroundStyle(AppDesign.inkTertiary)
            }
          }
        }

        Spacer(minLength: 8)

        if !isEditing {
          if style.active {
            Text("当前")
              .font(.caption.weight(.semibold))
              .foregroundStyle(AppDesign.accent)
              .padding(.horizontal, 10)
              .padding(.vertical, 5)
              .background(Capsule().fill(AppDesign.accentSoft))
          } else if isActivating {
            ProgressView()
              .scaleEffect(0.8)
          } else if canActivate && style.enabled {
            Button("使用") {
              Task { await styleLibrary.activate(style) }
            }
            .font(.caption.weight(.semibold))
            .foregroundStyle(AppDesign.ink)
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
            .background(Capsule().fill(AppDesign.surfaceSecondary))
            .buttonStyle(.plain)
          }

          KubaiLineIcon(.chevR, size: 14)
            .foregroundStyle(AppDesign.inkTertiary)
        }
      }
      .padding(.horizontal, 14)
      .padding(.vertical, 13)
      .contentShape(Rectangle())
    }
    .peelUpDeparture(isDeparting)
    .onTapGesture {
      if isEditing {
        if style.canRemove {
          toggleSelection(style.id)
        }
      } else {
        router.push(.styleDetail(style.id))
      }
    }
    .onLongPressGesture(minimumDuration: 0.42) {
      guard !isEditing else { return }
      AppHaptics.impact(.medium)
      presentCenterLift(for: style)
    }
  }

  private func selectionCheckbox(selected: Bool) -> some View {
    ZStack {
      Circle()
        .fill(selected ? AppDesign.accent : Color.clear)
        .frame(width: 22, height: 22)
      Circle()
        .strokeBorder(selected ? AppDesign.accent : AppDesign.inkTertiary, lineWidth: 1.5)
        .frame(width: 22, height: 22)
      if selected {
        KubaiLineIcon(.check, size: 12, strokeWidth: 2.3)
          .foregroundStyle(.white)
      }
    }
  }

  private var editActionBar: some View {
    LiquidGlassGroup(spacing: 12) {
      HStack {
        Button {
          confirmBatchDelete()
        } label: {
          HStack(spacing: 6) {
            KubaiLineIcon(.trash, size: 16)
            Text(selectedIDs.isEmpty ? "删除" : "删除 (\(selectedIDs.count))")
              .font(.subheadline.weight(.semibold))
          }
          .foregroundStyle(selectedIDs.isEmpty ? AppDesign.inkTertiary : AppDesign.danger)
          .padding(.horizontal, 20)
          .frame(height: 46)
          .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .liquidGlassCapsule(interactive: !selectedIDs.isEmpty)
        .disabled(selectedIDs.isEmpty)
      }
    }
    .padding(.bottom, 16)
  }

  private func statusBanner(text: String, tone: Color) -> some View {
    RigidCardContainer(
      cornerRadius: AppDesign.Radius.control,
      fillColor: tone.opacity(0.12),
      strokeColor: tone.opacity(0.3)
    ) {
      Text(text)
        .font(.footnote)
        .foregroundStyle(tone)
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
  }

  // MARK: - Long-Press Exact Screen-Center Lift (L5 + L6)

  private func presentCenterLift(for style: InstalledStyle) {
    let canActivate = styleLibrary.capabilities?.canActivate(style) ?? style.isRaw
    let canToggle = styleLibrary.capabilities?.canChangeEnabled(style) ?? !style.isRaw

    var actions: [CenterLiftMenuAction] = []

    if canActivate && style.enabled && !style.active {
      actions.append(CenterLiftMenuAction(title: "设为当前风格", icon: .checkCircle) {
        Task { await styleLibrary.activate(style) }
      })
    }

    if canToggle {
      actions.append(CenterLiftMenuAction(title: style.enabled ? "停用" : "启用", icon: .sliders) {
        Task { await styleLibrary.setEnabled(style, enabled: !style.enabled) }
      })
    }

    actions.append(CenterLiftMenuAction(title: "查看详情", icon: .doc) {
      router.push(.styleDetail(style.id))
    })

    if style.canRemove {
      actions.append(CenterLiftMenuAction(title: "删除风格", icon: .trash, isDestructive: true) {
        confirmDeleteSingle(style)
      })
    }

    let previewCard = RigidCardContainer(
      cornerRadius: AppDesign.Radius.card,
      strokeColor: AppDesign.accent.opacity(0.35),
      strokeWidth: 1,
      shadowEnabled: true
    ) {
      HStack(spacing: 14) {
        ZStack {
          RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous)
            .fill(style.active ? AppDesign.accentSoft : AppDesign.surfaceSecondary)
            .frame(width: 48, height: 48)
          KubaiLineIcon(style.isRaw ? .waveform : .sparkles, size: 22)
            .foregroundStyle(style.active ? AppDesign.accent : AppDesign.inkSecondary)
        }
        VStack(alignment: .leading, spacing: 4) {
          Text(style.name)
            .font(.title3.weight(.bold))
            .foregroundStyle(AppDesign.ink)
          Text(style.active ? "当前正在使用" : "v\(style.version)")
            .font(.subheadline)
            .foregroundStyle(style.active ? AppDesign.accent : AppDesign.inkSecondary)
        }
        Spacer(minLength: 4)
      }
      .padding(20)
    }

    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.menuOpen, reduceMotion: reduceMotion)) {
      router.centerLift = CenterLiftPresentation(
        cardContent: AnyView(previewCard),
        actions: actions
      )
    }
  }

  // MARK: - Actions

  private func toggleSelection(_ id: String) {
    AppHaptics.selection()
    if selectedIDs.contains(id) {
      selectedIDs.remove(id)
    } else {
      selectedIDs.insert(id)
    }
  }

  private func confirmDeleteSingle(_ style: InstalledStyle) {
    dialogAPI.confirm(
      title: "删除「\(style.name)」？",
      message: "删除后可从风格市场或风格包重新导入。",
      confirmTitle: "删除",
      destructive: true
    ) {
      Task {
        _ = withAnimation(.easeOut(duration: AppDesign.Motion.peelDuration)) {
          departingIDs.insert(style.id)
        }
        try? await Task.sleep(nanoseconds: 200_000_000)
        let ok = await styleLibrary.remove(style)
        departingIDs.remove(style.id)
        dialogAPI.showToast(ok ? "已删除风格" : (styleLibrary.error ?? "删除失败"), tone: ok ? .success : .error)
      }
    }
  }

  private func confirmBatchDelete() {
    let targets = packs.filter { selectedIDs.contains($0.id) && $0.canRemove }
    guard !targets.isEmpty else { return }
    dialogAPI.confirm(
      title: "删除选中的 \(targets.count) 个风格？",
      message: nil,
      confirmTitle: "删除",
      destructive: true
    ) {
      let targetIDs = Set(targets.map(\.id))
      isEditing = false
      selectedIDs.removeAll()
      Task {
        withAnimation(.easeOut(duration: AppDesign.Motion.peelDuration)) {
          departingIDs.formUnion(targetIDs)
        }
        try? await Task.sleep(nanoseconds: 200_000_000)
        for style in targets {
          _ = await styleLibrary.remove(style)
        }
        departingIDs.subtract(targetIDs)
      }
    }
  }

  private func handleImport(_ result: Result<[URL], Error>) {
    switch result {
    case .success(let urls):
      guard let url = urls.first else { return }
      styleLibrary.pendingImport = url
      Task {
        await styleLibrary.importPending()
        if let err = styleLibrary.error, !err.isEmpty {
          dialogAPI.showToast(err, tone: .error)
        } else {
          dialogAPI.showToast("已完成导入", tone: .success)
        }
      }
    case .failure(let error):
      dialogAPI.showToast(error.localizedDescription, tone: .error)
    }
  }
}

// MARK: - L2 Installed Style Detail Screen

struct InstalledStyleDetailScreen: View {
  let styleID: String
  @ObservedObject var styleLibrary: StyleLibrary
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI

  @State private var detail: StyleDetail?
  @State private var loading = true
  @State private var loadError: String?

  private var installed: InstalledStyle? {
    styleLibrary.snapshot?.packs.first(where: { $0.id == styleID })
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 14) {
        if let err = loadError {
          RigidCardContainer(fillColor: Color.orange.opacity(0.12), strokeColor: Color.orange.opacity(0.3)) {
            Text(err)
              .font(.footnote)
              .foregroundStyle(Color.orange)
              .padding(AppDesign.Space.card)
          }
        }

        if let installed {
          headerCard(installed)
        }

        if let detail {
          if !detail.pack.description.isEmpty {
            RigidCardContainer {
              VStack(alignment: .leading, spacing: 6) {
                Text("简介")
                  .font(.footnote.weight(.semibold))
                  .foregroundStyle(AppDesign.inkSecondary)
                Text(detail.pack.description)
                  .font(.body)
                  .foregroundStyle(AppDesign.ink)
                  .fixedSize(horizontal: false, vertical: true)
              }
              .padding(AppDesign.Space.card)
              .frame(maxWidth: .infinity, alignment: .leading)
            }
          }

          promptsSection(detail)

          if !detail.pack.examples.isEmpty {
            examplesSection(detail.pack.examples)
          }
        } else if loading {
          ProgressView()
            .frame(maxWidth: .infinity)
            .padding(.vertical, 32)
        }
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.vertical, 16)
    }
    .opaqueRouteSurface()
    .navigationTitle(installed?.name ?? detail?.pack.name ?? "风格详情")
    .navigationBarTitleDisplayMode(.inline)
    .toolbar {
      if let installed, installed.canRemove {
        ToolbarItem(placement: .topBarTrailing) {
          Button(role: .destructive) {
            dialogAPI.confirm(
              title: "删除「\(installed.name)」？",
              message: nil,
              confirmTitle: "删除",
              destructive: true
            ) {
              Task {
                if await styleLibrary.remove(installed) {
                  router.pop()
                }
              }
            }
          } label: {
            KubaiLineIcon(.trash, size: 18)
              .foregroundStyle(AppDesign.danger)
          }
        }
      }
    }
    .task {
      loading = true
      defer { loading = false }
      do {
        detail = try await styleLibrary.detail(styleID)
      } catch {
        loadError = error.localizedDescription
      }
    }
  }

  private func headerCard(_ style: InstalledStyle) -> some View {
    let canActivate = styleLibrary.capabilities?.canActivate(style) ?? style.isRaw
    let canToggle = styleLibrary.capabilities?.canChangeEnabled(style) ?? !style.isRaw

    return RigidCardContainer {
      VStack(alignment: .leading, spacing: 14) {
        HStack(spacing: 12) {
          VStack(alignment: .leading, spacing: 4) {
            Text(style.name)
              .font(.title3.weight(.bold))
              .foregroundStyle(AppDesign.ink)
            Text("版本 \(style.version)")
              .font(.footnote)
              .foregroundStyle(AppDesign.inkSecondary)
          }
          Spacer()
          if style.active {
            Text("使用中")
              .font(.footnote.weight(.semibold))
              .foregroundStyle(AppDesign.accent)
              .padding(.horizontal, 12)
              .padding(.vertical, 6)
              .background(Capsule().fill(AppDesign.accentSoft))
          }
        }

        if canActivate || canToggle {
          Divider().opacity(0.45)
          HStack(spacing: 12) {
            if canActivate && !style.active && style.enabled {
              Button {
                Task { await styleLibrary.activate(style) }
              } label: {
                Text("设为当前风格")
                  .font(.subheadline.weight(.semibold))
                  .foregroundStyle(.white)
                  .frame(maxWidth: .infinity)
                  .frame(height: 40)
                  .background(Capsule().fill(AppDesign.accent))
              }
              .buttonStyle(.plain)
            }

            if canToggle {
              Button {
                Task { await styleLibrary.setEnabled(style, enabled: !style.enabled) }
              } label: {
                Text(style.enabled ? "停用" : "启用")
                  .font(.subheadline.weight(.medium))
                  .foregroundStyle(AppDesign.ink)
                  .frame(maxWidth: .infinity)
                  .frame(height: 40)
                  .background(Capsule().fill(AppDesign.surfaceSecondary))
              }
              .buttonStyle(.plain)
            }
          }
        }
      }
      .padding(AppDesign.Space.card)
    }
  }

  private func promptsSection(_ detail: StyleDetail) -> some View {
    let packName = detail.pack.name
    return FlatGroupContainer {
      promptNavRow(title: "默认润色提示词", segment: 0, packName: packName)
      FlatRowDivider()
      promptNavRow(title: "划词改写提示词", segment: 1, packName: packName)
      FlatRowDivider()
      promptNavRow(title: "语音改写提示词", segment: 2, packName: packName)
    }
  }

  private func promptNavRow(title: String, segment: Int, packName: String) -> some View {
    Button {
      router.push(.stylePrompt(styleID: styleID, styleName: packName, initialSegment: segment))
    } label: {
      HStack {
        Text(title)
          .font(.body)
          .foregroundStyle(AppDesign.ink)
        Spacer()
        KubaiLineIcon(.chevR, size: 14)
          .foregroundStyle(AppDesign.inkTertiary)
      }
      .padding(.horizontal, 16)
      .padding(.vertical, 14)
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
  }

  private func examplesSection(_ examples: [StyleDetail.Pack.Example]) -> some View {
    VStack(alignment: .leading, spacing: 10) {
      FlatSectionHeader(title: "示例")
      ForEach(Array(examples.enumerated()), id: \.offset) { _, ex in
        RigidCardContainer {
          VStack(alignment: .leading, spacing: 8) {
            if let title = ex.title, !title.isEmpty {
              Text(title)
                .font(.footnote.weight(.semibold))
                .foregroundStyle(AppDesign.inkSecondary)
            }
            Text("输入：\(ex.input)")
              .font(.callout)
              .foregroundStyle(AppDesign.inkSecondary)
            Text("输出：\(ex.output)")
              .font(.callout)
              .foregroundStyle(AppDesign.ink)
          }
          .padding(AppDesign.Space.card)
          .frame(maxWidth: .infinity, alignment: .leading)
        }
      }
    }
  }
}

// MARK: - L2 Style Prompt Viewer Screen

struct StylePromptViewerScreen: View {
  let styleID: String
  let styleName: String
  let initialSegment: Int
  @ObservedObject var styleLibrary: StyleLibrary
  @ObservedObject var dialogAPI: DialogAPI

  private enum PromptSegment: Int, CaseIterable, Identifiable {
    case main = 0
    case selection = 1
    case voiceEdit = 2

    var id: Int { rawValue }
    var title: String {
      switch self {
      case .main: "默认润色"
      case .selection: "划词改写"
      case .voiceEdit: "语音改写"
      }
    }
  }

  @State private var segment: PromptSegment
  @State private var detail: StyleDetail?
  @State private var loadError: String?

  init(
    styleID: String,
    styleName: String,
    initialSegment: Int,
    styleLibrary: StyleLibrary,
    dialogAPI: DialogAPI
  ) {
    self.styleID = styleID
    self.styleName = styleName
    self.initialSegment = initialSegment
    self.styleLibrary = styleLibrary
    self.dialogAPI = dialogAPI
    _segment = State(initialValue: PromptSegment(rawValue: initialSegment) ?? .main)
  }

  private var currentPromptText: String {
    guard let pack = detail?.pack else { return "" }
    switch segment {
    case .main: return pack.prompt
    case .selection: return pack.selectionPrompt
    case .voiceEdit: return pack.voiceEditPrompt
    }
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 14) {
        SlidingSegmentPicker(
          options: PromptSegment.allCases,
          selection: $segment,
          title: \.title
        )

        if let err = loadError {
          Text(err)
            .font(.footnote)
            .foregroundStyle(Color.orange)
        }

        RigidCardContainer {
          if detail == nil && loadError == nil {
            ProgressView()
              .frame(maxWidth: .infinity)
              .padding(.vertical, 36)
          } else {
            let text = currentPromptText.trimmingCharacters(in: .whitespacesAndNewlines)
            Text(text.isEmpty ? "当前分段暂无提示词内容" : text)
              .font(.system(.callout, design: .monospaced))
              .foregroundStyle(text.isEmpty ? AppDesign.inkTertiary : AppDesign.ink)
              .textSelection(.enabled)
              .frame(maxWidth: .infinity, alignment: .leading)
              .padding(AppDesign.Space.card)
          }
        }
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.vertical, 16)
    }
    .opaqueRouteSurface()
    .navigationTitle("\(styleName) 提示词")
    .navigationBarTitleDisplayMode(.inline)
    .toolbar {
      ToolbarItem(placement: .topBarTrailing) {
        Button {
          let value = currentPromptText
          guard !value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            dialogAPI.showToast("暂无可复制的内容", tone: .warning)
            return
          }
          UIPasteboard.general.string = value
          dialogAPI.showToast("已复制当前提示词", tone: .success)
        } label: {
          KubaiLineIcon(.copy, size: 18)
            .foregroundStyle(AppDesign.ink)
        }
        .accessibilityLabel("复制提示词")
      }
    }
    .task {
      do {
        detail = try await styleLibrary.detail(styleID)
      } catch {
        loadError = error.localizedDescription
      }
    }
  }
}
