import OpenLessShared
import SwiftUI

struct StyleTranslationSettingsView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var styleLibrary: StyleLibrary
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI

  @State private var searchText = ""
  @State private var editMode = false
  @State private var showPicker = false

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
    ZStack(alignment: .bottom) {
      ScrollView {
        VStack(alignment: .leading, spacing: 16) {
          defaultOutputCard
          targetsSection
          modelStatusCard
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 8)
        .padding(.bottom, AppDesign.Space.searchBarClearance + 16)
      }
      .softScrollEdges([.top, .bottom])
      .refreshable {
        await styleLibrary.loadTranslation(force: true)
      }

      FloatingLiquidSearchBar(text: $searchText, placeholder: "搜索目标语言…")
    }
    .navigationTitle("翻译")
    .navigationBarTitleDisplayMode(.inline)
    .toolbar {
      ToolbarItem(placement: .topBarTrailing) {
        if !orderedTargets.isEmpty {
          Button(editMode ? "完成" : "编辑") {
            AppHaptics.selection()
            withAnimation(AppDesign.Motion.quickSpring) {
              editMode.toggle()
            }
          }
          .font(.subheadline.weight(.semibold))
        }
      }
    }
    .onAppear {
      Task { await styleLibrary.loadTranslation(force: false) }
    }
    .sheet(isPresented: $showPicker) {
      if let config {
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
        .sheetCornerRadius(AppDesign.Radius.sheet)
      }
    }
  }

  private var defaultOutputCard: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "默认输出语言")
      FlatGroupContainer {
        if orderedTargets.isEmpty {
          // Fixes M07: empty state opens Add Language sheet instead of offering invalid languages
          Button {
            showPicker = true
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
          Menu {
            ForEach(orderedTargets, id: \.self) { code in
              Button {
                AppHaptics.selection()
                controller.preferences.translationOutputLanguage = code
                Task { await styleLibrary.setTranslationTarget(code) }
                dialogAPI.showToast("默认输出：\(catalogByCode[code] ?? code)", tone: .success)
              } label: {
                if code == currentDefaultCode {
                  Label(catalogByCode[code] ?? code, systemImage: "checkmark")
                } else {
                  Text(catalogByCode[code] ?? code)
                }
              }
            }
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
        }
      }
    }
  }

  private var targetsSection: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "目标语言", trailing: "\(orderedTargets.count)")
      if styleLibrary.translationLoading && config == nil {
        ProgressView().frame(maxWidth: .infinity).padding(.vertical, 32)
      } else if filteredTargets.isEmpty {
        FlatEmptyStateView(
          icon: "character.bubble",
          title: orderedTargets.isEmpty ? "尚未添加目标语言" : "未找到匹配语言",
          subtitle: orderedTargets.isEmpty ? "添加目标语言后即可在键盘中一键语音翻译" : nil,
          actionTitle: orderedTargets.isEmpty ? "添加目标语言" : nil,
          action: orderedTargets.isEmpty ? { showPicker = true } : nil
        )
        .flatCard(padding: 8)
      } else {
        FlatGroupContainer {
          ForEach(Array(filteredTargets.enumerated()), id: \.element) { index, code in
            if index > 0 { FlatRowDivider() }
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
              }

              VStack(alignment: .leading, spacing: 2) {
                Text(catalogByCode[code] ?? code)
                  .font(.subheadline.weight(.medium))
                  .foregroundStyle(AppDesign.ink)
                Text(code)
                  .font(.caption)
                  .foregroundStyle(AppDesign.inkTertiary)
              }

              Spacer()

              if code == currentDefaultCode && !editMode {
                Text("默认")
                  .font(.caption2.weight(.semibold))
                  .foregroundStyle(AppDesign.accent)
                  .padding(.horizontal, 8)
                  .padding(.vertical, 3)
                  .background(Capsule().fill(AppDesign.accentSoft))
              }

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
                  .disabled(index == 0)

                  Button {
                    moveTarget(code, direction: 1)
                  } label: {
                    Image(systemName: "chevron.down")
                      .font(.caption.weight(.semibold))
                      .frame(width: 28, height: 28)
                  }
                  .buttonStyle(.plain)
                  .disabled(index == filteredTargets.count - 1)
                }
                .foregroundStyle(AppDesign.inkSecondary)
              }
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 52)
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
            showPicker = true
          } label: {
            HStack(spacing: 8) {
              Image(systemName: "plus.circle.fill")
                .foregroundStyle(AppDesign.accent)
              Text("添加目标语言")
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
    let llm = styleLibrary.capabilities?.llm
    return VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: "翻译模型")
      FlatGroupContainer {
        Button {
          AppHaptics.selection()
          router.push(.developerMode)
        } label: {
          HStack {
            VStack(alignment: .leading, spacing: 2) {
              Text("配置翻译模型")
                .font(.subheadline.weight(.medium))
                .foregroundStyle(AppDesign.ink)
              Text(llm?.model.isEmpty == false ? (llm?.model ?? "") : (llm?.configurationDescription ?? "尚未设置"))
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
    let remaining = orderedTargets.filter { $0 != code }
    Task {
      let ok = await styleLibrary.changeTranslationTargets(action: "deleteTranslationTarget", target: code)
      if ok {
        // Fixes M07: keep default output consistent after deleting the active default target
        if controller.preferences.translationOutputLanguage == code {
          controller.preferences.translationOutputLanguage = remaining.first
        }
        dialogAPI.showToast("已移除 \(catalogByCode[code] ?? code)", tone: .info)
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
