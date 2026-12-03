import OpenLessShared
import SwiftUI

// MARK: - L2 Style Translation Settings Screen

struct TranslationScreen: View {
  @ObservedObject var controller: AppController
  @ObservedObject var styleLibrary: StyleLibrary
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI

  @State private var searchText = ""
  @State private var isEditing = false
  @State private var pickerPresented = false
  @State private var departingCodes: Set<String> = []
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var config: StyleTranslationConfiguration? {
    styleLibrary.translation
  }

  private var catalogByCode: [String: StyleTranslationConfiguration.Language] {
    Dictionary((config?.catalog ?? []).map { ($0.code, $0) }, uniquingKeysWith: { first, _ in first })
  }

  private var orderedTargets: [String] {
    config?.orderedTargets ?? []
  }

  private var filteredTargets: [String] {
    let trimmed = searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    guard !trimmed.isEmpty else { return orderedTargets }
    return orderedTargets.filter { code in
      let name = catalogByCode[code]?.nativeName.lowercased() ?? ""
      return code.lowercased().contains(trimmed) || name.contains(trimmed)
    }
  }

  var body: some View {
    ZStack(alignment: .bottom) {
      List {
        defaultOutputSection

        targetLanguagesSection
      }
      .listStyle(.insetGrouped)
      .scrollContentBackground(.hidden)
      .environment(\.editMode, .constant(isEditing ? .active : .inactive))
      .safeAreaInset(edge: .bottom) {
        Color.clear.frame(height: AppDesign.Space.searchBarClearance)
      }
      .refreshable {
        await styleLibrary.loadTranslation(force: true)
      }

      FloatingLiquidSearchBar(
        text: $searchText,
        placeholder: "搜索翻译语言"
      )
    }
    .opaqueRouteSurface()
    .navigationTitle("翻译设置")
    .navigationBarTitleDisplayMode(.inline)
    .toolbar {
      ToolbarItemGroup(placement: .topBarTrailing) {
        if let config, orderedTargets.count < config.maxTargets || !config.multipleTargetsSupported {
          Button {
            pickerPresented = true
          } label: {
            KubaiLineIcon(.plus, size: 18, strokeWidth: 2.0)
              .foregroundStyle(AppDesign.ink)
          }
          .accessibilityLabel("添加翻译语言")
        }

        if orderedTargets.count > 1 || (config?.multipleTargetsSupported == true && !orderedTargets.isEmpty) {
          Button(isEditing ? "完成" : "编辑") {
            withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion)) {
              isEditing.toggle()
            }
          }
        }
      }
    }
    .sheet(isPresented: $pickerPresented) {
      TranslationTargetPickerSheet(
        config: config,
        existingTargets: Set(orderedTargets),
        onSelect: { code in
          pickerPresented = false
          Task {
            let ok = await styleLibrary.changeTranslationTargets(action: "add", target: code)
            if !ok {
              dialogAPI.showToast(styleLibrary.translationError ?? "添加语言失败", tone: .error)
            }
          }
        }
      )
    }
    .task {
      if styleLibrary.translation == nil {
        await styleLibrary.loadTranslation(force: false)
      }
    }
  }

  // MARK: - Sections

  private var defaultOutputSection: some View {
    Section {
      HStack {
        Text("默认目标语言")
          .font(.body)
          .foregroundStyle(AppDesign.ink)
        Spacer(minLength: 12)
        Menu {
          ForEach(config?.catalog ?? []) { lang in
            Button {
              Task {
                await styleLibrary.setTranslationTarget(lang.code)
              }
            } label: {
              HStack {
                Text(lang.nativeName)
                if config?.targetLanguage == lang.code {
                  Image(systemName: "checkmark")
                }
              }
            }
          }
        } label: {
          HStack(spacing: 6) {
            Text(displayName(for: config?.targetLanguage ?? orderedTargets.first ?? ""))
              .font(.subheadline.weight(.medium))
              .foregroundStyle(AppDesign.accent)
            KubaiLineIcon(.updown, size: 12)
              .foregroundStyle(AppDesign.accent)
          }
        }
        .disabled((config?.catalog ?? []).isEmpty)
      }
      .listRowBackground(AppDesign.surface)
    } header: {
      Text("输出设置")
    }
  }

  private var targetLanguagesSection: some View {
    Section {
      if styleLibrary.translationLoading && config == nil {
        HStack {
          Spacer()
          ProgressView()
          Spacer()
        }
        .listRowBackground(AppDesign.surface)
      } else if filteredTargets.isEmpty {
        FlatEmptyStateView(
          icon: .translate,
          title: orderedTargets.isEmpty ? "尚未添加目标语言" : "没有匹配的语言",
          subtitle: orderedTargets.isEmpty ? "添加常用翻译目标语言，在键盘中快速切换。" : "尝试更换搜索关键词。",
          actionTitle: orderedTargets.isEmpty ? "添加语言" : nil,
          action: orderedTargets.isEmpty ? { pickerPresented = true } : nil
        )
        .listRowBackground(AppDesign.surface)
      } else {
        ForEach(filteredTargets, id: \.self) { code in
          HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
              Text(displayName(for: code))
                .font(.body.weight(.medium))
                .foregroundStyle(AppDesign.ink)
              Text(code)
                .font(.caption)
                .foregroundStyle(AppDesign.inkSecondary)
            }
            Spacer()
            if code == config?.targetLanguage {
              Text("默认")
                .font(.caption2.weight(.semibold))
                .foregroundStyle(AppDesign.accent)
                .padding(.horizontal, 8)
                .padding(.vertical, 3)
                .background(Capsule().fill(AppDesign.accentSoft))
            }
          }
          .swipeActions(edge: .trailing, allowsFullSwipe: false) {
            if orderedTargets.count > 1 {
              Button(role: .destructive) {
                confirmRemoveTarget(code)
              } label: {
                Label("删除", systemImage: "trash")
              }
            }
          }
          .listRowBackground(AppDesign.surface)
        }
        .onMove { source, destination in
          guard searchText.isEmpty else { return }
          var reordered = orderedTargets
          reordered.move(fromOffsets: source, toOffset: destination)
          Task {
            await styleLibrary.reorderTranslationTargetsOptimistic(reordered)
          }
        }
        .onDelete { offsets in
          let codes = offsets.compactMap { idx in
            filteredTargets.indices.contains(idx) ? filteredTargets[idx] : nil
          }
          guard let first = codes.first, orderedTargets.count > 1 else { return }
          confirmRemoveTarget(first)
        }
      }
    } header: {
      HStack {
        Text("常用语言")
        Spacer()
        if let max = config?.maxTargets, max > 0 {
          Text("\(orderedTargets.count)/\(max)")
            .font(.caption)
            .foregroundStyle(AppDesign.inkTertiary)
        }
      }
    }
  }

  // MARK: - Helpers

  private func displayName(for code: String) -> String {
    guard !code.isEmpty else { return "未设置" }
    return catalogByCode[code]?.nativeName ?? code
  }

  /// Confirm removal safely without leaving stale swipe state if canceled.
  private func confirmRemoveTarget(_ code: String) {
    dialogAPI.confirm(
      title: "移除「\(displayName(for: code))」？",
      message: nil,
      confirmTitle: "移除",
      destructive: true
    ) {
      Task {
        let ok = await styleLibrary.changeTranslationTargets(action: "remove", target: code)
        if !ok {
          dialogAPI.showToast(styleLibrary.translationError ?? "移除失败", tone: .error)
        }
      }
    }
  }
}

// MARK: - Target Language Picker Sheet

private struct TranslationTargetPickerSheet: View {
  let config: StyleTranslationConfiguration?
  let existingTargets: Set<String>
  let onSelect: (String) -> Void

  @State private var query = ""
  @Environment(\.dismiss) private var dismiss

  private var availableLanguages: [StyleTranslationConfiguration.Language] {
    let catalog = config?.catalog ?? []
    let available = catalog.filter { !existingTargets.contains($0.code) }
    let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    guard !trimmed.isEmpty else { return available }
    return available.filter {
      $0.nativeName.lowercased().contains(trimmed) || $0.code.lowercased().contains(trimmed)
    }
  }

  var body: some View {
    NavigationStack {
      List {
        ForEach(availableLanguages) { lang in
          Button {
            onSelect(lang.code)
          } label: {
            HStack {
              VStack(alignment: .leading, spacing: 2) {
                Text(lang.nativeName)
                  .font(.body)
                  .foregroundStyle(AppDesign.ink)
                Text(lang.code)
                  .font(.caption)
                  .foregroundStyle(AppDesign.inkSecondary)
              }
              Spacer()
              KubaiLineIcon(.plus, size: 16)
                .foregroundStyle(AppDesign.accent)
            }
          }
          .listRowBackground(AppDesign.surface)
        }
      }
      .listStyle(.insetGrouped)
      .scrollContentBackground(.hidden)
      .searchable(text: $query, prompt: "搜索语言")
      .opaqueRouteSurface()
      .navigationTitle("添加翻译语言")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .topBarLeading) {
          Button("取消") { dismiss() }
        }
      }
    }
  }
}
