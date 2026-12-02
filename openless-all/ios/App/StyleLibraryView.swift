import SwiftUI
import UIKit

struct StyleLibraryView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var styleLibrary: StyleLibrary
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI
  let cards: Namespace.ID

  @State private var editMode = false
  @State private var peelingStyles: Set<String> = []
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.dynamicTypeSize) private var typeSize

  private var packs: [InstalledStyle] {
    styleLibrary.snapshot?.packs ?? []
  }

  private var activeStyleID: String {
    styleLibrary.snapshot?.activeStylePackId ?? "builtin.raw"
  }

  private var llmUnavailable: Bool {
    if let caps = styleLibrary.capabilities {
      return !caps.llm.canAttemptPolish
    }
    return false
  }

  var body: some View {
    ScrollView {
      LazyVStack(alignment: .leading, spacing: AppDesign.Space.item) {
        if llmUnavailable {
          llmNoticeBanner
        }

        if let error = styleLibrary.installedError ?? styleLibrary.error {
          Text(error)
            .font(.footnote)
            .foregroundStyle(AppDesign.danger)
            .flatCard(padding: 12)
        }

        if styleLibrary.localLoading && packs.isEmpty {
          ProgressView()
            .frame(maxWidth: .infinity)
            .padding(.vertical, 48)
        } else if packs.isEmpty {
          FlatEmptyStateView(
            icon: "sparkles",
            title: "暂无风格包",
            subtitle: "前往风格市场安装，或点击右上角导入本地 ZIP 风格包",
            actionTitle: "浏览风格市场",
            action: { router.push(.styleMarket) }
          )
          .flatCard(padding: 8)
        } else {
          VStack(spacing: 10) {
            ForEach(packs) { style in
              styleCard(style)
            }
          }
        }
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.top, 8)
      .padding(.bottom, AppDesign.Space.dockClearance)
    }
    .softScrollEdges([.top, .bottom])
    .refreshable {
      await styleLibrary.load(silent: false)
    }
    .navigationTitle("风格")
    .navigationBarTitleDisplayMode(.large)
    .toolbar { styleToolbar }
    .onAppear {
      Task { await styleLibrary.load(silent: true) }
    }
    .onChange(of: router.pendingImportStyleTrigger) { _ in
      if router.selectedTab == .styles {
        importStyleArchive()
      }
    }
    .onChange(of: styleLibrary.notice) { msg in
      if let msg, !msg.isEmpty {
        dialogAPI.showToast(msg, tone: .success)
      }
    }
  }

  private func importStyleArchive() {
    dialogAPI.presentArchivePicker { [weak styleLibrary, weak dialogAPI] result in
      switch result {
      case .success(let url):
        guard let styleLibrary else { return }
        styleLibrary.pendingImport = url
        Task { await styleLibrary.importPending() }
      case .failure(let error):
        dialogAPI?.showToast(error.localizedDescription, tone: .error)
      }
    }
  }

  @ToolbarContentBuilder
  private var styleToolbar: some ToolbarContent {
    ToolbarItem(placement: .topBarTrailing) {
      Button {
        withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
          editMode.toggle()
        }
      } label: {
        ToolbarSymbol(name: editMode ? "xmark" : "pencil", label: editMode ? "完成编辑" : "编辑风格")
      }
    }
    if !editMode {
      if #available(iOS 26.0, *) { ToolbarSpacer(.fixed, placement: .topBarTrailing) }
      ToolbarItem(placement: .topBarTrailing) {
        Button(action: importStyleArchive) {
          ToolbarSymbol(name: "plus", label: "导入风格包", color: AppDesign.accent)
        }
      }
    }
  }

  private var llmNoticeBanner: some View {
    Button {
      AppHaptics.selection()
      if controller.developerMode {
        router.push(.developerMode)
      } else {
        dialogAPI.confirm(
          title: "智能润色尚未开启",
          message: "请在设置中开启开发者模式并配置文字模型后使用润色风格。",
          confirmTitle: "前往设置",
          destructive: false
        ) {
          router.select(.settings)
        }
      }
    } label: {
      HStack(spacing: 12) {
        Image(systemName: "wand.and.stars")
          .font(.system(size: 18, weight: .semibold))
          .foregroundStyle(AppDesign.accent)
          .frame(width: 36, height: 36)
          .background(RoundedRectangle(cornerRadius: AppDesign.Radius.tile, style: .continuous).fill(AppDesign.accentSoft))

        VStack(alignment: .leading, spacing: 2) {
          Text("文本润色模型尚未就绪")
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(AppDesign.ink)
          Text(styleLibrary.capabilities?.llm.configurationDescription ?? "前往配置模型以启用智能润色")
            .font(.caption)
            .foregroundStyle(AppDesign.inkSecondary)
        }
        Spacer()
        Image(systemName: "chevron.right")
          .font(.caption.weight(.semibold))
          .foregroundStyle(AppDesign.inkTertiary)
      }
      .flatCard(padding: 14)
    }
    .buttonStyle(.plain)
  }

  private func styleCard(_ style: InstalledStyle) -> some View {
    let isActive = style.active || style.id == activeStyleID
    let isActivating = styleLibrary.activatingStyleID == style.id
    let layout = typeSize.isAccessibilitySize
      ? AnyLayout(VStackLayout(alignment: .leading, spacing: 6))
      : AnyLayout(HStackLayout(spacing: 12))
    return layout {
      Button {
        AppHaptics.selection()
        router.push(.styleDetail(style.id))
      } label: {
        HStack(spacing: 12) {
          Image(systemName: "sparkles")
            .font(.system(size: 18, weight: .medium))
            .foregroundStyle(isActive ? AppDesign.accent : AppDesign.inkSecondary)
            .frame(width: 40, height: 40)
            .background(isActive ? AppDesign.accentSoft : AppDesign.surfaceSecondary, in: RoundedRectangle(cornerRadius: 12))
            .accessibilityHidden(true)
          VStack(alignment: .leading, spacing: 4) {
            Text(style.name)
              .font(.headline)
              .foregroundStyle(AppDesign.ink)
              .fixedSize(horizontal: false, vertical: true)
            if !style.description.isEmpty {
              Text(style.description)
                .font(.footnote)
                .foregroundStyle(AppDesign.inkSecondary)
                .multilineTextAlignment(.leading)
            }
          }
          Spacer(minLength: 0)
        }
        .contentShape(Rectangle())
      }
      .buttonStyle(.plain)
      .accessibilityIdentifier("styleDetail-\(style.id)")

        if editMode {
          if style.canRemove {
            Button {
              confirmRemove(style)
            } label: {
              Image(systemName: "xmark")
                .font(.system(size: 13, weight: .bold))
                .foregroundStyle(.white)
                .frame(width: 32, height: 32)
                .background(Circle().fill(AppDesign.danger))
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .transition(.scale.combined(with: .opacity))
            .accessibilityLabel("移除 \(style.name)")
          } else {
            Text("内置").font(.caption).foregroundStyle(AppDesign.inkSecondary)
          }
        } else {
          Button {
            AppHaptics.selection()
            Task {
              await styleLibrary.activate(style)
              if styleLibrary.installedError == nil && styleLibrary.snapshot?.activeStylePackId == style.id {
                dialogAPI.showToast("已切换至「\(style.name)」", tone: .success)
              }
            }
          } label: {
            let canUse = styleLibrary.capabilities?.canActivate(style) == true
            Group {
              if isActivating {
                ProgressView().controlSize(.small)
              } else {
                Text(isActive ? "使用中" : "使用")
                  .font(.footnote.weight(.semibold))
              }
            }
            .foregroundStyle(isActive ? AppDesign.accent : (canUse ? AppDesign.ink : AppDesign.inkTertiary))
            .padding(.horizontal, 14)
            .frame(minHeight: 32)
            .background(Capsule().fill(isActive ? AppDesign.accentSoft : AppDesign.surfaceSecondary))
            .frame(minHeight: 44)
            .contentShape(Rectangle())
          }
          .buttonStyle(.plain)
          .disabled(isActive || styleLibrary.capabilities?.canActivate(style) != true || styleLibrary.blocked)
          .accessibilityIdentifier("styleUse-\(style.id)")
          .transition(.scale.combined(with: .opacity))
        }
    }
    .flatCard(padding: 14)
    .cardTransitionSource("style-\(style.id)", in: cards)
    .cardPeel(active: peelingStyles.contains(style.id))
    .zIndex(peelingStyles.contains(style.id) ? 1 : 0)
    .contextMenu {
      if !isActive && styleLibrary.capabilities?.canActivate(style) == true {
        Button {
          Task { await styleLibrary.activate(style) }
        } label: {
          Label("使用此风格", systemImage: "checkmark.circle")
        }
      }
      Button {
        router.push(.styleDetail(style.id))
      } label: {
        Label("查看详情", systemImage: "info.circle")
      }
      Button {
        copyStylePrompt(style.id)
      } label: {
        Label("复制语音提示词", systemImage: "doc.on.doc")
      }
      if style.canRemove {
        Divider()
        Button(role: .destructive) {
          confirmRemove(style)
        } label: {
          Label("移除此风格", systemImage: "trash")
        }
      }
    }
  }

  private func copyStylePrompt(_ styleID: String) {
    Task {
      if let detail = try? await styleLibrary.detail(styleID) {
        UIPasteboard.general.string = detail.pack.prompt
        dialogAPI.showToast("已复制语音提示词", tone: .success)
      }
    }
  }

  private func confirmRemove(_ style: InstalledStyle) {
    dialogAPI.confirm(
      title: "移除风格「\(style.name)」",
      message: "移除后可随时从风格市场重新下载或重新导入。",
      confirmTitle: "移除",
      destructive: true
    ) {
      Task {
        if !reduceMotion {
          _ = withAnimation(AppDesign.Motion.cardPeel) { peelingStyles.insert(style.id) }
          try? await Task.sleep(for: .milliseconds(360))
        }
        let ok = await styleLibrary.remove(style)
        _ = withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)) {
          peelingStyles.remove(style.id)
        }
        if ok {
          dialogAPI.showToast("已移除「\(style.name)」", tone: .success)
        }
      }
    }
  }
}

// MARK: - Installed Style Detail (L2)

struct InstalledStyleDetailView: View {
  let styleID: String
  @ObservedObject var styleLibrary: StyleLibrary
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI

  @State private var detail: StyleDetail?
  @State private var loading = true
  @State private var error: String?

  private var installed: InstalledStyle? {
    styleLibrary.snapshot?.packs.first { $0.id == styleID }
  }

  private var isActive: Bool {
    styleLibrary.snapshot?.activeStylePackId == styleID || installed?.active == true
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 16) {
        if loading && detail == nil {
          ProgressView()
            .frame(maxWidth: .infinity)
            .padding(.vertical, 48)
        } else if let error {
          Text(error)
            .font(.footnote)
            .foregroundStyle(AppDesign.danger)
            .flatCard()
        } else if let detail {
          VStack(alignment: .leading, spacing: 8) {
            Text(detail.pack.name)
              .font(.title2.weight(.bold))
              .foregroundStyle(AppDesign.ink)
            if !detail.pack.description.isEmpty {
              Text(detail.pack.description)
                .font(.subheadline)
                .foregroundStyle(AppDesign.inkSecondary)
            }
          }
          .frame(maxWidth: .infinity, alignment: .leading)
          .flatCard()

          FlatGroupContainer {
            navigationRow(title: "语音提示词", icon: "text.quote") {
              router.push(.stylePrompt(styleID: styleID, styleName: detail.pack.name, initialSegment: 0))
            }
            FlatRowDivider()
            navigationRow(title: "使用示例", icon: "list.bullet.rectangle") {
              router.push(.stylePrompt(styleID: styleID, styleName: detail.pack.name, initialSegment: 1))
            }
          }

          FlatGroupContainer {
            metaRow("版本", value: detail.pack.version)
            FlatRowDivider()
            metaRow("基础模式", value: detail.pack.baseMode)
            if let author = detail.pack.author, !author.isEmpty {
              FlatRowDivider()
              metaRow("作者", value: author)
            }
          }

          if let installed {
            let canActivate = styleLibrary.capabilities?.canActivate(installed) == true
            VStack(spacing: 10) {
              Button {
                AppHaptics.selection()
                Task {
                  await styleLibrary.activate(installed)
                  if styleLibrary.installedError == nil && styleLibrary.snapshot?.activeStylePackId == installed.id {
                    dialogAPI.showToast("已切换至「\(installed.name)」", tone: .success)
                  }
                }
              } label: {
                Text(isActive ? "当前使用中" : (canActivate ? "使用此风格" : "需配置文字模型"))
                  .font(.callout.weight(.semibold))
                  .foregroundStyle(.white)
                  .frame(maxWidth: .infinity)
                  .frame(height: 50)
                  .background(RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous).fill((isActive || !canActivate) ? AppDesign.inkTertiary : AppDesign.accent))
              }
              .buttonStyle(.plain)
              .disabled(isActive || !canActivate || styleLibrary.blocked)
              .accessibilityIdentifier("styleActivate-\(installed.id)")

              if installed.canRemove {
                Button(role: .destructive) {
                  dialogAPI.confirm(
                    title: "移除风格「\(installed.name)」",
                    confirmTitle: "移除此风格",
                    destructive: true
                  ) {
                    Task {
                      if await styleLibrary.remove(installed) {
                        dialogAPI.showToast("已移除「\(installed.name)」", tone: .success)
                        router.pop()
                      }
                    }
                  }
                } label: {
                  Text("移除此风格")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(AppDesign.danger)
                    .frame(maxWidth: .infinity)
                    .frame(height: 46)
                    .background(RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous).fill(AppDesign.surface))
                    .overlay(RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous).strokeBorder(AppDesign.cardBorder, lineWidth: 0.5))
                }
                .buttonStyle(.plain)
              }
            }
          }
        }
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges([.top, .bottom])
    .navigationTitle(installed?.name ?? "风格详情")
    .navigationBarTitleDisplayMode(.inline)
    .task {
      loading = true
      defer { loading = false }
      do {
        detail = try await styleLibrary.detail(styleID)
      } catch {
        self.error = error.localizedDescription
      }
    }
  }

  private func navigationRow(title: String, icon: String, action: @escaping () -> Void) -> some View {
    Button {
      AppHaptics.selection()
      action()
    } label: {
      HStack(spacing: 12) {
        Image(systemName: icon)
          .font(.system(size: 15, weight: .semibold))
          .foregroundStyle(AppDesign.accent)
          .frame(width: 24)
        Text(title)
          .font(.subheadline.weight(.medium))
          .foregroundStyle(AppDesign.ink)
        Spacer()
        Image(systemName: "chevron.right")
          .font(.caption.weight(.semibold))
          .foregroundStyle(AppDesign.inkTertiary)
      }
      .padding(.horizontal, 16)
      .frame(height: 50)
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
  }

  private func metaRow(_ title: String, value: String) -> some View {
    HStack {
      Text(title)
        .font(.subheadline)
        .foregroundStyle(AppDesign.inkSecondary)
      Spacer()
      Text(value)
        .font(.subheadline.weight(.medium))
        .foregroundStyle(AppDesign.ink)
    }
    .padding(.horizontal, 16)
    .frame(height: 46)
  }
}

// MARK: - Style Prompt & Examples Viewer (L3 — Fixes M03)

struct StylePromptViewerView: View {
  let styleID: String
  let styleName: String
  let initialSegment: Int
  @ObservedObject var styleLibrary: StyleLibrary
  @ObservedObject var dialogAPI: DialogAPI

  enum Segment: Int, CaseIterable, Identifiable {
    case prompt = 0
    case examples = 1
    var id: Int { rawValue }
    var title: String { self == .prompt ? "语音提示词" : "使用示例" }
  }

  @State private var segment: Segment
  @State private var detail: StyleDetail?
  @State private var loading = true

  init(styleID: String, styleName: String, initialSegment: Int, styleLibrary: StyleLibrary, dialogAPI: DialogAPI) {
    self.styleID = styleID
    self.styleName = styleName
    self.initialSegment = initialSegment
    self.styleLibrary = styleLibrary
    self.dialogAPI = dialogAPI
    _segment = State(initialValue: initialSegment == 1 ? .examples : .prompt)
  }

  private var copyableContent: String {
    guard let detail else { return "" }
    switch segment {
    case .prompt:
      return detail.pack.prompt
    case .examples:
      return detail.pack.examples.map { example in
        let header = example.title.map { "【\($0)】\n" } ?? ""
        return "\(header)输入：\(example.input)\n输出：\(example.output)"
      }.joined(separator: "\n\n")
    }
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 16) {
        SlidingSegmentPicker(options: Segment.allCases, selection: $segment) { LocalizedStringKey($0.title) }

        if loading && detail == nil {
          ProgressView()
            .frame(maxWidth: .infinity)
            .padding(.vertical, 48)
        } else if let detail {
          switch segment {
          case .prompt:
            Text(detail.pack.prompt.isEmpty ? "（无提示词正文）" : detail.pack.prompt)
              .font(.system(.callout, design: .monospaced))
              .foregroundStyle(AppDesign.ink)
              .textSelection(.enabled)
              .frame(maxWidth: .infinity, alignment: .leading)
              .flatCard()

          case .examples:
            if detail.pack.examples.isEmpty {
              FlatEmptyStateView(icon: "text.bubble", title: "暂无使用示例")
                .flatCard(padding: 8)
            } else {
              ForEach(Array(detail.pack.examples.enumerated()), id: \.offset) { _, ex in
                VStack(alignment: .leading, spacing: 10) {
                  if let title = ex.title, !title.isEmpty {
                    Text(title)
                      .font(.subheadline.weight(.semibold))
                      .foregroundStyle(AppDesign.ink)
                  }
                  VStack(alignment: .leading, spacing: 4) {
                    Text("口述原文")
                      .font(.caption.weight(.semibold))
                      .foregroundStyle(AppDesign.inkSecondary)
                    Text(ex.input)
                      .font(.subheadline)
                      .foregroundStyle(AppDesign.ink)
                  }
                  FlatRowDivider(leadingInset: 0)
                  VStack(alignment: .leading, spacing: 4) {
                    Text("润色结果")
                      .font(.caption.weight(.semibold))
                      .foregroundStyle(AppDesign.accent)
                    Text(ex.output)
                      .font(.subheadline)
                      .foregroundStyle(AppDesign.ink)
                  }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .flatCard()
              }
            }
          }
        }
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges([.top, .bottom])
    .navigationTitle(styleName)
    .navigationBarTitleDisplayMode(.inline)
    .toolbar {
      ToolbarItem(placement: .topBarTrailing) {
        Button {
          let text = copyableContent
          guard !text.isEmpty else { return }
          UIPasteboard.general.string = text
          AppHaptics.selection()
          dialogAPI.showToast("已复制\(segment.title)", tone: .success)
        } label: {
          Image(systemName: "doc.on.doc")
        }
        .disabled(copyableContent.isEmpty)
        .accessibilityLabel("复制内容")
      }
    }
    .task {
      loading = true
      defer { loading = false }
      detail = try? await styleLibrary.detail(styleID)
    }
  }
}
