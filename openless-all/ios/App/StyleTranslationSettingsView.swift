import SwiftUI

/// Ordered translation targets are persisted and validated by Core (S17 / S18).
struct StyleTranslationSettingsView: View {
  @ObservedObject var library: StyleLibrary
  @Binding var editing: Bool
  var hapticsEnabled: Bool = true
  var onConfigureModels: (() -> Void)? = nil

  @ObservedObject private var dialogAPI = DialogAPI.shared
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 20) {
        StyleOperationSection(library: library)

        if let configuration = library.translation {
          let targets = configuration.orderedTargets.filter { !dialogAPI.isOptimisticallyDeleted("tr-\($0)") }

          SettingsCard(title: "目标语言") {
            if targets.isEmpty {
              EmptyState(
                illustration: .history,
                title: "尚未添加目标语言",
                actionTitle: "添加",
                actionSecondary: true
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
                    .foregroundStyle(.primary)
                    .frame(maxWidth: .infinity, minHeight: 46, alignment: .leading)

                  if editing {
                    HStack(spacing: 10) {
                      if idx > 0 {
                        Button {
                          move(target, by: -1, in: configuration.orderedTargets)
                        } label: {
                          KubaiIconView(.chevU, size: 15, strokeWidth: 2, color: AppDesign.ink2)
                            .frame(width: 30, height: 30)
                        }
                        .buttonStyle(.plain)
                      }
                      if idx + 1 < targets.count {
                        Button {
                          move(target, by: 1, in: configuration.orderedTargets)
                        } label: {
                          KubaiIconView(.chevD, size: 15, strokeWidth: 2, color: AppDesign.ink2)
                            .frame(width: 30, height: 30)
                        }
                        .buttonStyle(.plain)
                      }
                      Button("移除", role: .destructive) {
                        confirmRemove(target)
                      }
                      .font(.footnote.weight(.medium))
                      .foregroundStyle(AppDesign.danger)
                      .disabled(library.blocked)
                    }
                  } else {
                    KubaiIconView(.drag, size: 16, strokeWidth: 1.85, color: AppDesign.ink3)
                  }
                }
                .padding(.horizontal, 16)
                .transition(.peelDeparture(reduceMotion: reduceMotion))
                .accessibilityIdentifier("translationTarget-\(target)")
              }
            }
          }

          SettingsCard(title: "翻译模型") {
            HStack(spacing: 10) {
              KubaiIconView(
                library.capabilities?.llm.canAttemptTranslation == true ? .checkCircle : .sliders,
                size: 16,
                strokeWidth: 1.85,
                color: library.capabilities?.llm.canAttemptTranslation == true ? AppDesign.success : AppDesign.ink2
              )
              Text(library.capabilities?.llm.canAttemptTranslation == true ? "已设置" : "尚未设置")
                .font(.subheadline)
                .foregroundStyle(AppDesign.ink2)
              Spacer()
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 46)
            .accessibilityIdentifier("translationAvailability")

            if let onConfigureModels {
              Divider().padding(.leading, 16)
              Button(action: onConfigureModels) {
                Text("配置翻译模型")
                  .foregroundStyle(AppDesign.accent)
                  .frame(maxWidth: .infinity, minHeight: 46, alignment: .leading)
                  .padding(.horizontal, 16)
                  .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
              .disabled(library.blocked)
              .accessibilityIdentifier("translationModelSettings")
            }
          }
        } else {
          ProgressView("正在载入…")
            .frame(maxWidth: .infinity)
            .padding(.vertical, 48)
        }
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.top, 8)
      .padding(.bottom, 32)
    }
  }

  private func move(_ target: String, by delta: Int, in current: [String]) {
    guard !library.blocked,
      let index = current.firstIndex(of: target),
      current.indices.contains(index + delta) else { return }
    InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
    var updated = current
    updated.swapAt(index, index + delta)
    Task { await library.changeTranslationTargets(action: "reorderTranslationTargets", targets: updated) }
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
      withAnimation(ProductMotion.resolve(ProductMotion.settle, reduce: reduceMotion)) {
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
  @Environment(\.dismiss) private var dismiss
  @State private var search = ""

  private var availableLanguages: [StyleTranslationConfiguration.Language] {
    guard let configuration = library.translation else { return [] }
    return configuration.catalog.filter { language in
      !configuration.orderedTargets.contains(language.nativeName)
        && (search.isEmpty || language.nativeName.localizedCaseInsensitiveContains(search)
          || language.code.localizedCaseInsensitiveContains(search))
    }
  }

  var body: some View {
    VStack(spacing: 0) {
      HStack {
        LiquidGlassCircleButton(
          icon: .xmark,
          size: 36,
          iconSize: 15,
          strokeWidth: 2.2,
          label: "取消"
        ) {
          dismiss()
        }
        Spacer()
        Text("添加目标语言").font(.system(size: 17, weight: .semibold))
        Spacer()
        Color.clear.frame(width: 44, height: 44)
      }
      .padding(.horizontal, 14)
      .padding(.vertical, 10)

      PinnedSearchBar(text: $search, placeholder: "搜索语言", identifier: "translationTargetSearch")

      ScrollView {
        VStack(alignment: .leading, spacing: 14) {
          StyleOperationSection(library: library)
          if library.translation != nil {
            if availableLanguages.isEmpty {
              EmptyState(illustration: .search, title: "没有匹配的语言")
            } else {
              VStack(spacing: 0) {
                ForEach(Array(availableLanguages.enumerated()), id: \.element.id) { index, language in
                  if index > 0 { Divider().padding(.leading, 16) }
                  Button {
                    Task {
                      await library.changeTranslationTargets(action: "addTranslationTarget", target: language.nativeName)
                      if library.translation?.orderedTargets.contains(language.nativeName) == true { dismiss() }
                    }
                  } label: {
                    Text(verbatim: language.nativeName)
                      .foregroundStyle(.primary)
                      .frame(maxWidth: .infinity, minHeight: 48, alignment: .leading)
                      .padding(.horizontal, 16)
                      .contentShape(Rectangle())
                  }
                  .buttonStyle(.plain)
                  .disabled(library.blocked)
                }
              }
              .groupedInsetCard()
            }
          }
        }
        .padding(.horizontal, 20)
        .padding(.top, 12)
        .padding(.bottom, 28)
      }
    }
    .background(AppDesign.canvas)
    .presentationDragIndicator(.visible)
  }
}
