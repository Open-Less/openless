import SwiftUI

// MARK: - L2 Translation Screen (P08: Native Default Language Menu + Notes-Style Swipe-to-Delete)

struct TranslationScreen: View {
  @ObservedObject var content: ContentLibraryUseCase
  @ObservedObject var providers: ProviderConfigUseCase
  let dialogAPI: DialogAPI

  @State private var searchQuery = ""
  @State private var addSheetPresented = false
  @State private var swipedLanguage: String?
  @State private var addButtonPulse = 0
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.adaptiveWindow) private var adaptiveWindow
  @Environment(\.scenePhase) private var scenePhase

  private var config: StyleTranslationConfiguration {
    content.translationState.value ?? StyleTranslationConfiguration()
  }

  private var orderedTargets: [String] {
    let q = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    let targets = config.orderedTargets
      .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
      .filter { !$0.isEmpty }
    guard !q.isEmpty else { return targets }
    return targets.filter {
      $0.lowercased().contains(q) || languageDisplayName($0).lowercased().contains(q)
    }
  }

  private var availableToAdd: [StyleTranslationConfiguration.Language] {
    let existingLower = Set(
      config.orderedTargets.flatMap { raw -> [String] in
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        let localized = languageDisplayName(trimmed)
        return [trimmed.lowercased(), localized.lowercased()]
      }
    )
    return config.catalog.filter { candidate in
      let codeLower = candidate.code.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
      let nativeLower = candidate.nativeName.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
      let displayLower = languageDisplayName(candidate.nativeName).lowercased()
      return !existingLower.contains(codeLower)
        && !existingLower.contains(nativeLower)
        && !existingLower.contains(displayLower)
    }
  }

  var body: some View {
    ScrollView {
      AdaptivePaneContainer(maxReadableWidth: 680) {
        VStack(alignment: .leading, spacing: AppDesign.Space.section) {
          if adaptiveWindow.usesSideRail {
            railHeaderRow
          }
          DelayedSkeletonContainer(
            isLoading: content.translationState.isLoading,
            hasContent: content.translationState.value != nil
          ) {
            SkeletonCardListView(style: .translation)
          } content: {
            VStack(alignment: .leading, spacing: AppDesign.Space.section) {
              // Native Menu for Default Target Output Language
              VStack(alignment: .leading, spacing: 0) {
                FlatSectionHeader(title: "目标语言")
                FlatGroupContainer {
                  HStack {
                    Text("目标语言")
                      .font(.body)
                      .foregroundStyle(AppDesign.ink)
                    Spacer()
                    Menu {
                      ForEach(config.orderedTargets, id: \.self) { lang in
                        Button {
                          setDefault(lang)
                        } label: {
                          if lang == config.targetLanguage {
                            Label(languageDisplayName(lang), systemImage: "checkmark")
                          } else {
                            Text(languageDisplayName(lang))
                          }
                        }
                      }
                    } label: {
                      HStack(spacing: 5) {
                        Text(languageDisplayName(config.targetLanguage))
                          .font(.subheadline.weight(.semibold))
                          .foregroundStyle(AppDesign.accent)
                        KubaiLineIcon(.chevD, size: 11, strokeWidth: 2.2)
                          .foregroundStyle(AppDesign.accent)
                      }
                      .padding(.horizontal, 12)
                      .padding(.vertical, 6)
                      .liquidGlassCapsule(interactive: true, tint: AppDesign.accent)
                      .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
                      .contentShape(Rectangle())
                    }
                    .disabled(config.orderedTargets.isEmpty)
                  }
                  .padding(.horizontal, 16)
                  .frame(minHeight: 52)
                }
              }

              // Configured Target Languages with Notes-Style Swipe-to-Delete
              VStack(alignment: .leading, spacing: 0) {
                FlatSectionHeader(title: "翻译目标")
                if orderedTargets.isEmpty {
                  VStack(spacing: 0) {
                    FlatEmptyStateView(
                      icon: .translate,
                      title: "还没有翻译目标，点击右上角添加。"
                    )
                    Button {
                      AppHaptics.selection()
                      addSheetPresented = true
                    } label: {
                      Text("添加目标语言")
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
                    ForEach(Array(orderedTargets.enumerated()), id: \.element) { index, language in
                      SwipeableTranslationRow(
                        title: languageDisplayName(language),
                        code: language,
                        isDefault: language == config.targetLanguage,
                        isSwipedOpen: swipedLanguage == language,
                        onSwipeOpen: { swipedLanguage = language },
                        onSwipeClose: { if swipedLanguage == language { swipedLanguage = nil } },
                        onSelectDefault: { setDefault(language) },
                        onDelete: { deleteTarget(language) }
                      )
                      .staggeredEntrance(index: index)
                    }
                  }
                  .animation(
                    AppDesign.Motion.resolve(AppDesign.Motion.inScreenReorder, reduceMotion: reduceMotion),
                    value: orderedTargets
                  )
                  .animation(
                    AppDesign.Motion.resolve(.easeOut(duration: 0.18), reduceMotion: reduceMotion),
                    value: config.targetLanguage
                  )
                }
              }
            }
          }
        }
        .padding(.top, adaptiveWindow.usesSideRail ? 0 : 12)
        .padding(.bottom, 16)
      }
    }
    .scrollDismissesKeyboard(.interactively)
    .softScrollEdges([.top, .bottom])
    .safeAreaInset(edge: .bottom, spacing: 0) {
      AdaptiveBottomSearchContainer {
        FloatingLiquidSearchBar(text: $searchQuery, placeholder: "搜索语言")
      }
    }
    .opaqueRouteSurface()
    .navigationTitle(adaptiveWindow.usesSideRail ? "" : "翻译目标")
    .navigationBarTitleDisplayMode(adaptiveWindow.usesSideRail ? .inline : .large)
    .toolbarBackground(adaptiveWindow.usesSideRail ? .hidden : .automatic, for: .navigationBar)
    .ignoresSafeArea(.container, edges: adaptiveWindow.usesSideRail ? .top : [])
    .duoPageActionToolbar {
      Button {
        addButtonPulse += 1
        AppHaptics.selection()
        addSheetPresented = true
      } label: {
        Label {
          Text("添加翻译目标")
        } icon: {
          Image(uiImage: KubaiIconRasterizer.image(for: .plus, size: 19, strokeWidth: 2.2))
            .renderingMode(.template)
        }
        .foregroundStyle(AppDesign.ink)
      }
      .accessibilityLabel("添加翻译目标")
    }
    .sheet(isPresented: $addSheetPresented) {
      AddTranslationTargetSheet(candidates: availableToAdd) { lang in
        addTarget(lang.code)
      }
    }
    .onChange(of: scenePhase) { phase in
      guard phase == .active, content.translationState.value == nil else { return }
      Task { await content.loadTranslationTargets() }
    }
    .task {
      if content.translationState.value == nil {
        await content.loadTranslationTargets()
      }
    }
  }

  private var railHeaderRow: some View {
    let occlusion = adaptiveWindow.topOcclusionHorizontalInsets
    return HStack(spacing: 8) {
      Text("翻译目标")
        .font(.system(size: 30, weight: .bold))
        .foregroundStyle(AppDesign.ink)
        .lineLimit(1)
        .accessibilityAddTraits(.isHeader)
      Spacer(minLength: 8)
    }
    .padding(.leading, occlusion.leading)
    .padding(.trailing, occlusion.trailing)
    .frame(minHeight: adaptiveWindow.usesCompactHeight ? 44 : 56)
    .padding(.top, adaptiveWindow.usesCompactHeight ? 4 : 8)
  }

  private func languageDisplayName(_ code: String) -> String {
    let trimmed = code.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty else { return "英语" }
    let fallback = config.catalog.first(where: { $0.code == trimmed || $0.nativeName == trimmed })?.nativeName
    return localizedTranslationLanguageName(trimmed, fallback: fallback)
  }

  private func setDefault(_ language: String) {
    AppHaptics.selection()
    Task {
      do {
        try await content.setTranslationDefault(language: language)
        dialogAPI.showToast("已保存", tone: .success)
      } catch {
        dialogAPI.showToast(error.localizedDescription, tone: .error)
      }
    }
  }

  private func addTarget(_ language: String) {
    Task {
      do {
        try await content.addTranslationTarget(language: language)
        dialogAPI.showToast("已添加", tone: .success)
      } catch {
        dialogAPI.showToast(error.localizedDescription, tone: .error)
      }
    }
  }

  private func deleteTarget(_ language: String) {
    swipedLanguage = nil
    Task {
      do {
        try await content.deleteTranslationTarget(language: language)
        dialogAPI.showToast("已删除", tone: .info)
      } catch {
        dialogAPI.showToast(error.localizedDescription, tone: .error)
      }
    }
  }
}

// MARK: - Notes-Style Swipe-to-Delete Row (Cancellation-Safe Drag Gesture)

private struct SwipeableTranslationRow: View {
  let title: String
  let code: String
  let isDefault: Bool
  let isSwipedOpen: Bool
  let onSwipeOpen: () -> Void
  let onSwipeClose: () -> Void
  let onSelectDefault: () -> Void
  let onDelete: () -> Void

  @GestureState private var dragX: CGFloat = 0
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  private let revealWidth: CGFloat = 78

  private var effectiveOffset: CGFloat {
    let base: CGFloat = isSwipedOpen ? -revealWidth : 0
    return min(0, max(-revealWidth - 20, base + dragX))
  }

  var body: some View {
    ZStack(alignment: .trailing) {
      // Underlying Red Delete Pill
      HStack {
        Spacer()
        Button {
          AppHaptics.impact(.medium)
          onDelete()
        } label: {
          KubaiLineIcon(.trash, size: 18, strokeWidth: 2.0)
            .foregroundStyle(.white)
            .frame(width: 68, height: 50)
            .contentShape(RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous))
            .liquidGlassProminent(
              tint: AppDesign.danger,
              shape: RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous)
            )
        }
        .buttonStyle(LiquidGlassPressButtonStyle(highlightCornerRadius: AppDesign.Radius.panel))
        .accessibilityLabel("删除")
      }
      .opacity(effectiveOffset < -2 ? 1 : 0)
      .allowsHitTesting(isSwipedOpen)

      RigidCardContainer(cornerRadius: AppDesign.Radius.panel) {
        Button {
          if isSwipedOpen {
            onSwipeClose()
          } else {
            onSelectDefault()
          }
        } label: {
          HStack(spacing: 12) {
            Text(title)
              .font(.body.weight(.medium))
              .foregroundStyle(AppDesign.ink)
              .lineLimit(1)
            Spacer(minLength: 8)
            HStack(spacing: 6) {
              Text("默认目标")
                .font(.caption2.weight(.semibold))
                .foregroundStyle(AppDesign.accent)
              KubaiLineIcon(.checkCircle, size: 18, strokeWidth: 2.1)
                .foregroundStyle(AppDesign.accent)
            }
            .opacity(isDefault ? 1 : 0)
            .accessibilityHidden(!isDefault)
            .animation(.easeOut(duration: 0.16), value: isDefault)
          }
          .padding(.horizontal, 16)
          .frame(minHeight: 54)
          .contentShape(Rectangle())
        }
        .buttonStyle(FlatRowButtonStyle())
      }
      .offset(x: effectiveOffset)
      .simultaneousGesture(
        DragGesture(minimumDistance: 14)
          .updating($dragX) { value, state, _ in
            if abs(value.translation.width) > abs(value.translation.height) * 1.6 {
              state = value.translation.width
            }
          }
          .onEnded { value in
            guard abs(value.translation.width) > abs(value.translation.height) * 1.4 else { return }
            if value.translation.width < -36 || value.predictedEndTranslation.width < -90 {
              onSwipeOpen()
            } else {
              onSwipeClose()
            }
          }
      )
      .accessibilityElement(children: .combine)
      .accessibilityAddTraits(.isButton)
      .accessibilityAddTraits(isDefault ? .isSelected : [])
      .accessibilityAction { onSelectDefault() }
      .accessibilityAction(named: "删除") {
        onDelete()
      }
    }
    .animation(
      AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion),
      value: isSwipedOpen
    )
  }
}

private struct AddTranslationTargetSheet: View {
  let candidates: [StyleTranslationConfiguration.Language]
  let onSelect: (StyleTranslationConfiguration.Language) -> Void
  @State private var query = ""
  @Environment(\.dismiss) private var dismiss

  private var filtered: [StyleTranslationConfiguration.Language] {
    let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    guard !q.isEmpty else { return candidates }
    return candidates.filter {
      localizedTranslationLanguageName($0.code, fallback: $0.nativeName).lowercased().contains(q)
        || $0.nativeName.lowercased().contains(q)
        || $0.code.lowercased().contains(q)
    }
  }

  var body: some View {
    NavigationStack {
      List(filtered) { lang in
        Button {
          onSelect(lang)
          dismiss()
        } label: {
          HStack {
            Text(localizedTranslationLanguageName(lang.code, fallback: lang.nativeName))
              .foregroundStyle(AppDesign.ink)
            Spacer()
          }
          .frame(minHeight: 44)
          .contentShape(Rectangle())
        }
        .listRowBackground(AppDesign.surface)
      }
      .scrollDismissesKeyboard(.interactively)
      .scrollContentBackground(.hidden)
      .searchable(text: $query, prompt: "搜索语言")
      .navigationTitle("添加翻译目标")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { dismiss() }
        }
      }
    }
    .presentationDetents([.medium, .large])
    .liquidGlassSheetPresentation()
    .sheetContentEntrance()
  }
}

private func localizedTranslationLanguageName(_ codeOrName: String, fallback: String? = nil) -> String {
  let normalized = codeOrName.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
  switch normalized {
  case "en", "en-us", "en-gb", "english":
    return "英语"
  case "zh", "zh-hans", "zh-cn", "简体中文":
    return "简体中文"
  case "zh-hant", "zh-tw", "zh-hk", "繁體中文", "繁体中文":
    return "繁体中文"
  case "ja", "ja-jp", "japanese", "日本語":
    return "日语"
  case "ko", "ko-kr", "korean", "한국어":
    return "韩语"
  case "fr", "fr-fr", "french", "français":
    return "法语"
  case "de", "de-de", "german", "deutsch":
    return "德语"
  case "es", "es-es", "spanish", "español":
    return "西班牙语"
  case "pt", "pt-br", "pt-pt", "portuguese", "português":
    return "葡萄牙语"
  case "ru", "ru-ru", "russian", "русский":
    return "俄语"
  case "it", "it-it", "italian", "italiano":
    return "意大利语"
  case "ar", "arabic", "العربية":
    return "阿拉伯语"
  case "th", "thai", "ไทย":
    return "泰语"
  case "vi", "vietnamese", "tiếng việt":
    return "越南语"
  default:
    if let localized = Locale(identifier: "zh-Hans").localizedString(forIdentifier: codeOrName),
       !localized.isEmpty,
       localized.lowercased() != normalized {
      return localized
    }
    if let fallback, !fallback.isEmpty {
      return fallback
    }
    return codeOrName
  }
}
