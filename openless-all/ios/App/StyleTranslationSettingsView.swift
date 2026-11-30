import SwiftUI

/// Ordered translation targets backed by native iOS `List` (Settings → Language & Region pattern).
///
/// - Normal mode: swipe left on any row to reveal the native red Delete action.
/// - Edit mode (via top-right edit button): native iOS shifts rows right to reveal the red
///   circular minus (`⊖`) on the left and draggable three-bar (`≡`) reorder handles on the right.
struct StyleTranslationSettingsView: View {
  @ObservedObject var library: StyleLibrary
  @Binding var editing: Bool
  var isActive: Bool = true
  var hapticsEnabled: Bool = true
  var onConfigureModels: (() -> Void)? = nil

  @ObservedObject private var dialogAPI = DialogAPI.shared
  @StateObject private var loadGate = DelayedLoadingGate()
  @State private var editMode: EditMode = .inactive
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.productDockClearance) private var dockClearance

  private var visibleTargets: [String] {
    (library.translation?.orderedTargets ?? []).filter { !dialogAPI.isOptimisticallyDeleted("tr-\($0)") }
  }

  private var isInitialLoading: Bool {
    isActive && library.ready && library.translation == nil && library.translationError == nil
  }

  var body: some View {
    List {
      if library.operation != nil || library.notice != nil {
        Section {
          StyleOperationSection(library: library, showErrors: false, inListRow: true)
            .listRowInsets(EdgeInsets(top: 10, leading: 16, bottom: 10, trailing: 16))
        }
      }

      if library.translation != nil && library.translationError != nil {
        Section {
          EmptyState(
            illustration: .alert,
            size: .card,
            title: "无法载入翻译目标",
            actionTitle: "重试",
            retrying: library.translationLoading
          ) {
            Task { await library.loadTranslation(force: true) }
          }
          .listRowInsets(EdgeInsets(top: 8, leading: 12, bottom: 8, trailing: 12))
        }
      }

      if library.translation != nil {
        Section("目标语言") {
          if visibleTargets.isEmpty {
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
            .listRowInsets(EdgeInsets(top: 8, leading: 12, bottom: 8, trailing: 12))
          } else {
            ForEach(visibleTargets, id: \.self) { target in
              Text(verbatim: target)
                .font(.body)
                .foregroundStyle(.primary)
                .frame(minHeight: 34, alignment: .leading)
                .deleteDisabled(library.blocked)
                .moveDisabled(library.blocked)
                .accessibilityIdentifier("translationTarget-\(target)")
            }
            .onDelete(perform: deleteTargets)
            .onMove(perform: moveTargets)
          }
        }

        Section {
          Button {
            InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
            dialogAPI.sheet("translation.picker") {
              TranslationTargetPickerView(library: library)
            }
          } label: {
            Text("添加目标语言")
              .font(.body)
              .foregroundStyle(AppDesign.accent)
              .frame(maxWidth: .infinity, minHeight: 34, alignment: .leading)
              .contentShape(Rectangle())
          }
          .buttonStyle(.plain)
          .disabled(library.blocked || editMode.isEditing || library.translation == nil)
          .opacity(editMode.isEditing ? 0.35 : 1)
          .animation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion), value: editMode.isEditing)
          .accessibilityIdentifier("addTranslationTarget")
        }

        translationModelSection
      } else if library.translationError != nil || !library.ready {
        Section("目标语言") {
          EmptyState(
            illustration: .alert,
            size: .card,
            title: "无法载入翻译目标",
            actionTitle: "重试",
            retrying: library.translationLoading
          ) {
            Task { await library.loadTranslation(force: true) }
          }
          .listRowInsets(EdgeInsets(top: 8, leading: 12, bottom: 8, trailing: 12))
          .accessibilityIdentifier("translationLoadError")
        }

        translationModelSection
      } else {
        if loadGate.visible {
          Section("目标语言") {
            ForEach(0..<2, id: \.self) { idx in
              HStack {
                SkeletonBar(width: idx == 0 ? 116 : 88, height: 14)
                Spacer()
              }
              .frame(minHeight: 34)
              .modifier(ShimmerModifier())
              .accessibilityHidden(true)
            }
          }
          .accessibilityIdentifier("translationLoadingSkeleton")
        }

        translationModelSection
      }
    }
    .listStyle(.insetGrouped)
    .scrollContentBackground(.hidden)
    .background(AppDesign.canvas)
    .environment(\.editMode, $editMode)
    .safeAreaInset(edge: .bottom, spacing: 0) {
      Color.clear.frame(height: dockClearance)
    }
    .refreshable {
      await library.loadTranslation(force: true)
    }
    .task(id: "\(isActive)|\(library.ready)|\(library.activityBusy)") {
      guard isActive, library.ready, !library.activityBusy else { return }
      await library.loadTranslation()
    }
    .onChange(of: editing) { next in
      if next {
        guard !editMode.isEditing else { return }
        withAnimation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion)) {
          editMode = .active
        }
      } else {
        guard editMode != .inactive else { return }
        withAnimation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion)) {
          editMode = .inactive
        }
      }
    }
    .onChange(of: editMode) { next in
      let active = next.isEditing
      if editing != active {
        editing = active
      }
    }
    .onChange(of: visibleTargets.isEmpty) { empty in
      if empty && editMode.isEditing {
        editMode = .inactive
        editing = false
      }
    }
    .onChange(of: isInitialLoading) { loading in
      loadGate.update(loading: loading)
    }
    .onAppear {
      editMode = editing ? .active : .inactive
      loadGate.update(loading: isInitialLoading)
    }
  }

  private var translationModelSection: some View {
    Section("翻译模型") {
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
      .frame(minHeight: 34)
      .accessibilityIdentifier("translationAvailability")

      if let onConfigureModels {
        Button(action: onConfigureModels) {
          Text("配置翻译模型")
            .font(.body)
            .foregroundStyle(AppDesign.accent)
            .frame(maxWidth: .infinity, minHeight: 34, alignment: .leading)
        }
        .disabled(library.blocked)
        .accessibilityIdentifier("translationModelSettings")
      }
    }
  }

  private func moveTargets(from source: IndexSet, to destination: Int) {
    guard !library.activityBusy else { return }
    var updated = visibleTargets
    updated.move(fromOffsets: source, toOffset: destination)
    InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
    let moveAnim = ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion)
    Task { await library.reorderTranslationTargetsOptimistic(updated, animation: moveAnim) }
  }

  private func deleteTargets(at offsets: IndexSet) {
    guard !library.blocked else { return }
    let current = visibleTargets
    let targetsToRemove = offsets.compactMap { current.indices.contains($0) ? current[$0] : nil }
    guard !targetsToRemove.isEmpty else { return }
    InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
    let ids = targetsToRemove.map { "tr-\($0)" }
    withAnimation(ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion)) {
      dialogAPI.scheduleUndoableDeletion(
        ids: ids,
        message: "已移除目标语言"
      ) {
        var allOK = true
        for target in targetsToRemove {
          await library.changeTranslationTargets(action: "deleteTranslationTarget", target: target)
          if library.error != nil { allOK = false }
        }
        return allOK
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
