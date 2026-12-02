import OpenLessShared
import SwiftUI

struct StyleTranslationSettingsView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var styleLibrary: StyleLibrary
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI

  @State private var searchText = ""
  @State private var editMode = false
  @State private var revealedTarget: String?
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var config: StyleTranslationConfiguration? {
    styleLibrary.translation
  }

  private var catalogByCode: [String: String] {
    Dictionary(uniqueKeysWithValues: (config?.catalog ?? []).map { ($0.code, $0.nativeName) })
  }

  private var orderedTargets: [String] {
    config?.orderedTargets ?? []
  }

  private var filteredTargets: [String] {
    let q = searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    guard !q.isEmpty else { return orderedTargets }
    return orderedTargets.filter { code in
      let name = (catalogByCode[code] ?? code).lowercased()
      return code.lowercased().contains(q) || name.contains(q)
    }
  }

  private var currentDefaultCode: String? {
    if let pref = controller.preferences.translationOutputLanguage, orderedTargets.contains(pref) {
      return pref
    }
    return orderedTargets.first
  }

  private var currentDefaultLabel: String {
    guard let code = currentDefaultCode else { return "未设置" }
    return catalogByCode[code] ?? code
  }

  var body: some View {
    ScrollView {
        VStack(alignment: .leading, spacing: 16) {
          defaultOutputCard
          targetsSection
          modelStatusCard
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 8)
        .padding(.bottom, 14)
      }
      .softScrollEdges([.top, .bottom])
      .refreshable {
        await styleLibrary.loadTranslation(force: true)
      }

    .appBottomBar { FloatingLiquidSearchBar(text: $searchText, placeholder: "搜索目标语言…")
    }
    .navigationTitle("翻译")
    .navigationBarTitleDisplayMode(.large)
    .toolbar {
      ToolbarItem(placement: .topBarTrailing) {
        if !orderedTargets.isEmpty {
          Button {
            AppHaptics.selection()
            withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)) {
              editMode.toggle()
              revealedTarget = nil
            }
          } label: {
            ToolbarSymbol(name: editMode ? "xmark" : "pencil", label: editMode ? "完成编辑" : "编辑目标语言")
          }
        }
      }
    }
    .onAppear {
      Task {
        await styleLibrary.loadTranslation(force: false)
        await styleLibrary.refreshCapabilities()
      }
    }
  }

  private func openPicker() {
    guard let config else { return }
    dialogAPI.presentSheet {
        TranslationTargetPickerSheet(
          catalog: config.catalog,
          selectedCodes: Set(orderedTargets),
          maxTargets: config.maxTargets
        ) { code in
          Task {
            let wasEmpty = orderedTargets.isEmpty
            let ok = await styleLibrary.changeTranslationTargets(action: "addTranslationTarget", target: code)
            if ok {
              if wasEmpty {
                controller.preferences.translationOutputLanguage = code
              }
              dialogAPI.showToast("已添加 \(catalogByCode[code] ?? code)", tone: .success)
            }
          }
        }
        .presentationDetents([.medium, .large])
    }
  }

  private var defaultOutputCard: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "输出语言")
      FlatGroupContainer {
        if orderedTargets.isEmpty {
          // Fixes M07: empty state opens Add Language sheet instead of offering invalid languages
          Button {
            openPicker()
          } label: {
            HStack {
              Text("默认输出语言")
                .font(.subheadline)
                .foregroundStyle(AppDesign.ink)
              Spacer()
              Text("添加语言")
                .font(.subheadline.weight(.medium))
                .foregroundStyle(AppDesign.accent)
              Image(systemName: "chevron.right")
                .font(.caption.weight(.semibold))
                .foregroundStyle(AppDesign.inkTertiary)
            }
            .padding(.horizontal, 16)
            .frame(height: 50)
            .contentShape(Rectangle())
          }
          .buttonStyle(.plain)
        } else {
          Button {
            AppHaptics.selection()
            let items = orderedTargets.map { code in
              DialogAPI.OriginMenuItem(
                title: LocalizedStringKey(catalogByCode[code] ?? code),
                isSelected: code == currentDefaultCode
              ) {
                Task {
                  let success = await styleLibrary.changeTranslationTargets(action: "selectTranslationTarget", target: code)
                  if success {
                    controller.preferences.translationOutputLanguage = code
                    dialogAPI.showToast("默认输出：\(catalogByCode[code] ?? code)", tone: .success)
                  } else {
                    dialogAPI.showToast(styleLibrary.error ?? "无法保存翻译目标", tone: .error)
                  }
                }
              }
            }
            dialogAPI.presentOriginMenu(anchorID: "translation.defaultTarget", width: 210, items: items)
          } label: {
            HStack {
              Text("默认输出语言")
                .font(.subheadline)
                .foregroundStyle(AppDesign.ink)
              Spacer()
              Text(currentDefaultLabel)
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
          .originMenuAnchor("translation.defaultTarget", dialogAPI: dialogAPI)
        }
      }
    }
  }

  private var targetsSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "目标语言")
      if styleLibrary.translationLoading && config == nil {
        ProgressView().frame(maxWidth: .infinity).padding(.vertical, 32)
      } else if filteredTargets.isEmpty {
        FlatEmptyStateView(
          icon: "character.bubble",
          title: orderedTargets.isEmpty ? "尚未添加目标语言" : "未找到匹配语言",
          actionTitle: orderedTargets.isEmpty ? "添加语言" : "清空搜索",
          action: orderedTargets.isEmpty ? openPicker : { searchText = "" }
        )
        .flatCard(padding: 8)
      } else {
        FlatGroupContainer {
          ForEach(Array(filteredTargets.enumerated()), id: \.element) { index, code in
            if index > 0 { FlatRowDivider() }
            TranslationSwipeRow(revealed: revealedTarget == code, enabled: !editMode, onReveal: { reveal in
              revealedTarget = reveal ? code : nil
            }, onDelete: { removeTarget(code) }) {
              HStack(spacing: 12) {
              if editMode {
                Button {
                  removeTarget(code)
                } label: {
                  Image(systemName: "minus.circle.fill")
                    .font(.system(size: 20))
                    .foregroundStyle(AppDesign.danger)
                }
                .buttonStyle(.plain)
                .accessibilityLabel(Text("移除此语言"))
              }

              Text(catalogByCode[code] ?? code)
                .font(.callout)
                .foregroundStyle(AppDesign.ink)

              Spacer()

              if editMode && orderedTargets.count > 1 {
                HStack(spacing: 6) {
                  Button {
                    moveTarget(code, direction: -1)
                  } label: {
                    Image(systemName: "chevron.up")
                      .font(.caption.weight(.semibold))
                      .frame(width: 28, height: 28)
                  }
                  .buttonStyle(.plain)
                  .accessibilityLabel(Text("上移"))
                  .disabled(orderedTargets.first == code)

                  Button {
                    moveTarget(code, direction: 1)
                  } label: {
                    Image(systemName: "chevron.down")
                      .font(.caption.weight(.semibold))
                      .frame(width: 28, height: 28)
                  }
                  .buttonStyle(.plain)
                  .accessibilityLabel(Text("下移"))
                  .disabled(orderedTargets.last == code)
                }
                .foregroundStyle(AppDesign.inkSecondary)
              }
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 48)
            }
            .contextMenu {
              Button(role: .destructive) {
                removeTarget(code)
              } label: {
                Label("移除此语言", systemImage: "trash")
              }
            }
          }

          FlatRowDivider()
          Button {
            AppHaptics.selection()
            openPicker()
          } label: {
            HStack(spacing: 8) {
              Image(systemName: "plus")
                .foregroundStyle(AppDesign.accent)
              Text("添加语言")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(AppDesign.accent)
              Spacer()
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

  private var modelStatusCard: some View {
    let caps = styleLibrary.capabilities
    let llm = caps?.llm
    let isMultimodal = caps?.pipelineMode == "multimodal"
    let detailText: String = {
      if let caps, !caps.developerMode {
        return "当前未开启开发者模式，请先在设置中开启并配置模型。"
      }
      if isMultimodal {
        return "当前为多模态音频管道，翻译需切回传统 LLM"
      }
      if let llm, !llm.model.isEmpty {
        return llm.model
      }
      return llm?.configurationDescription ?? "尚未设置"
    }()
    return VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "翻译模型")
      FlatGroupContainer {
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
          HStack {
            VStack(alignment: .leading, spacing: 2) {
              Text("配置翻译模型")
                .font(.subheadline.weight(.medium))
                .foregroundStyle(AppDesign.ink)
              Text(LocalizedStringKey(detailText))
                .font(.caption)
                .foregroundStyle(AppDesign.inkSecondary)
            }
            Spacer()
            Image(systemName: "chevron.right")
              .font(.caption.weight(.semibold))
              .foregroundStyle(AppDesign.inkTertiary)
          }
          .padding(.horizontal, 16)
          .frame(height: 56)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
      }
    }
  }

  private func removeTarget(_ code: String) {
    AppHaptics.impact(.medium)
    let original = orderedTargets
    let previousDefault = currentDefaultCode
    revealedTarget = nil
    Task {
      let ok = await styleLibrary.changeTranslationTargets(action: "deleteTranslationTarget", target: code)
      if ok {
        if controller.preferences.translationOutputLanguage == code {
          controller.preferences.translationOutputLanguage = orderedTargets.first
        }
        dialogAPI.showToast("已移除 \(catalogByCode[code] ?? code)", tone: .info, duration: 4, undoTitle: "撤销") {
          Task {
            let added = await styleLibrary.changeTranslationTargets(action: "addTranslationTarget", target: code)
            guard added else { return }
            var reordered = orderedTargets.filter { $0 != code }
            let originalIndex = original.firstIndex(of: code) ?? reordered.count
            reordered.insert(code, at: min(originalIndex, reordered.count))
            _ = await styleLibrary.changeTranslationTargets(action: "reorderTranslationTargets", targets: reordered)
            if previousDefault == code,
               await styleLibrary.changeTranslationTargets(action: "selectTranslationTarget", target: code) {
              controller.preferences.translationOutputLanguage = code
            }
          }
        }
      } else {
        dialogAPI.showToast(styleLibrary.error ?? "无法保存翻译目标", tone: .error)
      }
    }
  }

  private func moveTarget(_ code: String, direction: Int) {
    guard let idx = orderedTargets.firstIndex(of: code) else { return }
    let next = idx + direction
    guard orderedTargets.indices.contains(next) else { return }
    var reordered = orderedTargets
    reordered.swapAt(idx, next)
    Task {
      await styleLibrary.reorderTranslationTargetsOptimistic(reordered)
    }
  }
}

private struct TranslationSwipeRow<Content: View>: View {
  let revealed: Bool
  let enabled: Bool
  let onReveal: (Bool) -> Void
  let onDelete: () -> Void
  @ViewBuilder let content: Content
  @GestureState private var drag: CGFloat = 0
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  private let actionWidth: CGFloat = 60

  var body: some View {
    ZStack(alignment: .trailing) {
      Button(role: .destructive, action: onDelete) {
        Label("移除此语言", systemImage: "trash")
          .labelStyle(.iconOnly)
          .foregroundStyle(.white)
          .frame(width: actionWidth)
          .frame(maxHeight: .infinity)
          .background(AppDesign.danger)
      }
      .buttonStyle(.plain)
      .accessibilityHidden(!revealed)
      .allowsHitTesting(revealed)

      content
        .background(AppDesign.surface)
        .offset(x: enabled ? max(-actionWidth, min(0, drag - (revealed ? actionWidth : 0))) : 0)
        .simultaneousGesture(DragGesture(minimumDistance: 14)
          .updating($drag) { value, state, _ in
            if enabled && abs(value.translation.width) > abs(value.translation.height) {
              state = value.translation.width
            }
          }
          .onEnded { value in
            guard enabled, abs(value.translation.width) > abs(value.translation.height),
                  abs(value.translation.width) > 30 else { return }
            onReveal(value.translation.width < 0)
          })
    }
    .clipped()
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion), value: revealed)
  }
}

// MARK: - Dual-Column Translation Target Picker Sheet

private struct TranslationTargetPickerSheet: View {
  let catalog: [StyleTranslationConfiguration.Language]
  let selectedCodes: Set<String>
  let maxTargets: Int
  let onSelect: (String) -> Void
  @Environment(\.dismiss) private var dismiss

  @State private var query = ""

  private var filtered: [StyleTranslationConfiguration.Language] {
    let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    guard !q.isEmpty else { return catalog }
    return catalog.filter {
      $0.nativeName.lowercased().contains(q) || $0.code.lowercased().contains(q)
    }
  }

  var body: some View {
    NavigationStack {
      VStack(spacing: 12) {
        HStack(spacing: 8) {
          Image(systemName: "magnifyingglass")
            .foregroundStyle(AppDesign.inkSecondary)
          TextField("搜索语言…", text: $query)
            .textFieldStyle(.plain)
            .font(.subheadline)
        }
        .padding(.horizontal, 14)
        .frame(height: 44)
        .background(Capsule().fill(AppDesign.surfaceSecondary))
        .padding(.horizontal, AppDesign.Space.page)

        ScrollView {
          LazyVGrid(columns: [GridItem(.flexible(), spacing: 10), GridItem(.flexible(), spacing: 10)], spacing: 10) {
            ForEach(filtered) { lang in
              let added = selectedCodes.contains(lang.code)
              Button {
                guard !added else { return }
                AppHaptics.selection()
                onSelect(lang.code)
                dismiss()
              } label: {
                HStack(spacing: 8) {
                  VStack(alignment: .leading, spacing: 2) {
                    Text(lang.nativeName)
                      .font(.subheadline.weight(.medium))
                      .foregroundStyle(added ? AppDesign.inkSecondary : AppDesign.ink)
                      .lineLimit(1)
                    Text(lang.code)
                      .font(.caption2)
                      .foregroundStyle(AppDesign.inkTertiary)
                  }
                  Spacer(minLength: 4)
                  if added {
                    Image(systemName: "checkmark")
                      .font(.caption.weight(.bold))
                      .foregroundStyle(AppDesign.accent)
                  }
                }
                .padding(.horizontal, 12)
                .frame(height: 52)
                .background(RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous).fill(AppDesign.surface))
                .overlay(RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous).strokeBorder(added ? AppDesign.accent.opacity(0.4) : AppDesign.cardBorder, lineWidth: 0.75))
              }
              .buttonStyle(.plain)
              .disabled(added)
            }
          }
          .padding(.horizontal, AppDesign.Space.page)
          .padding(.bottom, 20)
        }
      }
      .padding(.top, 8)
      .background(AppDesign.canvas.ignoresSafeArea())
      .navigationTitle("添加目标语言")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("关闭") { dismiss() }
        }
      }
    }
  }
}
