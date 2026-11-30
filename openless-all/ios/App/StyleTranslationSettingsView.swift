import SwiftUI

/// Ordered translation targets are persisted and validated by Core (S17 / S18).
/// Uses independent loader + zero top-banner 96pt jump + explicit error retry (#5).
struct StyleTranslationSettingsView: View {
  @ObservedObject var library: StyleLibrary
  @Binding var editing: Bool
  var hapticsEnabled: Bool = true
  var onConfigureModels: (() -> Void)? = nil

  @ObservedObject private var dialogAPI = DialogAPI.shared
  @StateObject private var loadGate = DelayedLoadingGate()
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 20) {
        if library.operation != nil || library.notice != nil {
          StyleOperationSection(library: library, showErrors: false)
        }

        if library.translation != nil && library.translationError != nil {
          EmptyState(
            illustration: .alert,
            size: .card,
            title: "无法载入翻译目标",
            actionTitle: "重试",
            retrying: library.translationLoading
          ) {
            Task { await library.loadTranslation(force: true) }
          }
          .productCard(padding: 4)
        }

        if let configuration = library.translation {
          let targets = configuration.orderedTargets.filter { !dialogAPI.isOptimisticallyDeleted("tr-\($0)") }

          SettingsCard(title: "目标语言") {
            if targets.isEmpty {
              EmptyState(
                illustration: .globe,
                size: .card,
                title: "尚未添加目标语言",
                actionTitle: "添加"
              ) {
                dialogAPI.sheet("translation.picker") {
                  TranslationTargetPickerView(library: library)
                }
              }
            } else {
              ForEach(Array(targets.enumerated()), id: \.element) { idx, target in
                if idx > 0 { Divider().padding(.leading, 16) }
                HStack(spacing: 12) {
                  Text(verbatim: target)
                    .font(.body)
                    .foregroundStyle(.primary)
                    .frame(maxWidth: .infinity, minHeight: AppDesign.rowMinHeight, alignment: .leading)

                  if editing {
                    HStack(spacing: 10) {
                      if idx > 0 {
                        Button {
                          move(target, by: -1, in: configuration.orderedTargets)
                        } label: {
                          KubaiIconView(.chevU, size: 15, strokeWidth: 2, color: AppDesign.ink2)
                            .frame(width: 32, height: 32)
                        }
                        .buttonStyle(.plain)
                      }
                      if idx + 1 < targets.count {
                        Button {
                          move(target, by: 1, in: configuration.orderedTargets)
                        } label: {
                          KubaiIconView(.chevD, size: 15, strokeWidth: 2, color: AppDesign.ink2)
                            .frame(width: 32, height: 32)
                        }
                        .buttonStyle(.plain)
                      }
                      Button(role: .destructive) {
                        confirmRemove(target)
                      } label: {
                        KubaiIconView(.minus, size: 15, strokeWidth: 2.2, color: AppDesign.danger)
                          .frame(width: 32, height: 32)
                          .contentShape(Rectangle())
                      }
                      .buttonStyle(.plain)
                      .disabled(library.blocked)
                      .opacity(library.blocked ? 0.42 : 1)
                      .accessibilityLabel("移除")
                      .accessibilityIdentifier("removeTranslationTarget-\(target)")
                    }
                    .transition(.move(edge: .trailing).combined(with: .opacity))
                  } else {
                    KubaiIconView(.drag, size: 16, strokeWidth: 1.85, color: AppDesign.ink3)
                      .transition(.opacity)
                  }
                }
                .padding(.horizontal, 16)
                .transition(.peelDeparture(reduceMotion: reduceMotion))
                .accessibilityIdentifier("translationTarget-\(target)")
              }
            }
          }
          .animation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion), value: targets)

          translationModelCard
        } else if library.translationError != nil || !library.ready {
          SettingsCard(title: "目标语言") {
            EmptyState(
              illustration: .alert,
              size: .card,
              title: "无法载入翻译目标",
              actionTitle: "重试",
              retrying: library.translationLoading
            ) {
              Task { await library.loadTranslation(force: true) }
            }
            .accessibilityIdentifier("translationLoadError")
          }

          translationModelCard
        } else {
          SettingsCard(title: "目标语言") {
            if loadGate.visible {
              GroupedRowSkeletonList(count: 2, showLeadingTile: false)
                .accessibilityIdentifier("translationLoadingSkeleton")
            } else {
              Color.clear.frame(height: 104)
            }
          }

          translationModelCard
        }
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.top, 8)
      .padding(.bottom, 32)
    }
    .refreshable {
      await library.loadTranslation(force: true)
    }
    .task(id: "\(library.ready)|\(library.activityBusy)") {
      guard library.ready, !library.activityBusy else { return }
      await library.loadTranslation()
    }
    .onChange(of: library.translationLoading && library.translation == nil) { loading in
      loadGate.update(loading: loading)
    }
    .onAppear {
      loadGate.update(loading: library.translationLoading && library.translation == nil)
    }
  }

  private var translationModelCard: some View {
    SettingsCard(title: "翻译模型") {
      HStack(spacing: 10) {
        KubaiIconView(
          library.capabilities?.llm.canAttemptTranslation == true ? .checkCircle : .sliders,
          size: 17,
          strokeWidth: 1.85,
          color: library.capabilities?.llm.canAttemptTranslation == true ? AppDesign.success : AppDesign.ink2
        )
        Text(library.capabilities?.llm.canAttemptTranslation == true ? "已设置" : "尚未设置")
          .font(.body)
          .foregroundStyle(AppDesign.ink2)
        Spacer()
      }
      .padding(.horizontal, 16)
      .frame(minHeight: AppDesign.rowMinHeight)
      .accessibilityIdentifier("translationAvailability")

      if let onConfigureModels {
        Divider().padding(.leading, 16)
        Button(action: onConfigureModels) {
          Text("配置翻译模型")
            .font(.body)
            .foregroundStyle(AppDesign.accent)
            .frame(maxWidth: .infinity, minHeight: AppDesign.rowMinHeight, alignment: .leading)
            .padding(.horizontal, 16)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(library.blocked)
        .accessibilityIdentifier("translationModelSettings")
      }
    }
  }

  private func move(_ target: String, by delta: Int, in current: [String]) {
    guard !library.activityBusy,
      let index = current.firstIndex(of: target),
      current.indices.contains(index + delta) else { return }
    InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
    var updated = current
    updated.swapAt(index, index + delta)
    let moveAnim = ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion)
    Task { await library.reorderTranslationTargetsOptimistic(updated, animation: moveAnim) }
  }

  private func confirmRemove(_ target: String) {
    Task { @MainActor in
      let confirmed = await dialogAPI.confirm(
        "translation.remove",
        title: "移除目标语言？",
        message: "移除后可在撤销条短暂恢复。",
        confirmTitle: "移除",
        destructive: true
      )
      guard confirmed else { return }
      withAnimation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion)) {
        dialogAPI.scheduleUndoableDeletion(
          ids: ["tr-\(target)"],
          message: "已移除目标语言"
        ) {
          await library.changeTranslationTargets(action: "deleteTranslationTarget", target: target)
          return library.error == nil
        }
      }
    }
  }
}

/// Language picker sheet presented via `DialogAPI.sheet("translation.picker")` (S18).
struct TranslationTargetPickerView: View {
  @ObservedObject var library: StyleLibrary
  @EnvironmentObject private var interfacePreferences: InterfacePreferences
  @Environment(\.dismiss) private var dismiss
  @State private var search = ""
  @State private var addingLanguage: String?

  private var availableLanguages: [StyleTranslationConfiguration.Language] {
    guard let configuration = library.translation else { return [] }
    return configuration.catalog.filter { language in
      !configuration.orderedTargets.contains(language.nativeName)
        && (search.isEmpty || language.nativeName.localizedCaseInsensitiveContains(search)
          || language.code.localizedCaseInsensitiveContains(search))
    }
  }

  var body: some View {
    NavigationStack {
      VStack(spacing: 0) {
        PinnedSearchBar(text: $search, placeholder: "搜索语言", identifier: "translationTargetSearch")
          .padding(.top, 4)

        ScrollView {
          VStack(alignment: .leading, spacing: 14) {
            if library.translation != nil {
              if availableLanguages.isEmpty {
                let trimmed = search.trimmingCharacters(in: .whitespacesAndNewlines)
                if trimmed.isEmpty {
                  EmptyState(size: .row, title: "已添加全部可选语言")
                    .groupedInsetCard()
                } else {
                  EmptyState(
                    size: .menu,
                    title: String(format: interfacePreferences.localizer.text("没有匹配“%@”的语言"), trimmed),
                    titleVerbatim: true,
                    announceNoResults: true
                  )
                }
              } else {
                VStack(spacing: 0) {
                  ForEach(Array(availableLanguages.enumerated()), id: \.element.id) { index, language in
                    if index > 0 { Divider().padding(.leading, 16) }
                    Button {
                      addingLanguage = language.nativeName
                      Task {
                        await library.changeTranslationTargets(action: "addTranslationTarget", target: language.nativeName)
                        addingLanguage = nil
                        if library.translation?.orderedTargets.contains(language.nativeName) == true { dismiss() }
                      }
                    } label: {
                      HStack {
                        Text(verbatim: language.nativeName)
                          .font(.body)
                          .foregroundStyle(.primary)
                        Spacer()
                        if addingLanguage == language.nativeName {
                          ProgressView().controlSize(.small)
                        }
                      }
                      .frame(maxWidth: .infinity, minHeight: AppDesign.rowMinHeight, alignment: .leading)
                      .padding(.horizontal, 16)
                      .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(library.blocked || addingLanguage != nil)
                  }
                }
                .groupedInsetCard()
              }
            }
          }
          .padding(.horizontal, AppDesign.Space.page)
          .padding(.top, 12)
          .padding(.bottom, 28)
        }
      }
      .background(AppDesign.canvas)
      .navigationTitle("添加目标语言")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .topBarLeading) {
          Button("取消") { dismiss() }
            .foregroundStyle(AppDesign.ink2)
        }
      }
    }
    .presentationDragIndicator(.visible)
  }
}
