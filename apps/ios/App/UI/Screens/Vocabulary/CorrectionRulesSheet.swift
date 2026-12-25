import SwiftUI

// MARK: - Correction Rules Management Sheet (Secondary Flow from Vocabulary Management Menu)

struct CorrectionRulesSheet: View {
  @ObservedObject var content: ContentLibraryUseCase

  @State private var editorTarget: CorrectionRuleEditorTarget?
  @State private var pendingDeleteRule: CoreCorrectionEntry?
  @State private var togglingIDs: Set<String> = []
  @State private var deletingID: String?
  @State private var actionError: String?

  @Environment(\.dismiss) private var dismiss
  @Environment(\.scenePhase) private var scenePhase

  private enum CorrectionRuleEditorTarget: Identifiable {
    case create
    case edit(CoreCorrectionEntry)

    var id: String {
      switch self {
      case .create: "create"
      case .edit(let rule): "edit:\(rule.id)"
      }
    }

    var editingRule: CoreCorrectionEntry? {
      if case .edit(let rule) = self { return rule }
      return nil
    }
  }

  private var rules: [CoreCorrectionEntry] {
    content.correctionsState.value ?? []
  }

  private var displayedError: String? {
    let candidate = actionError ?? content.correctionsState.error
    guard let trimmed = candidate?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty else {
      return nil
    }
    return trimmed
  }

  private var deleteAlertBinding: Binding<Bool> {
    Binding(
      get: { pendingDeleteRule != nil },
      set: { isPresented in
        if !isPresented {
          pendingDeleteRule = nil
        }
      }
    )
  }

  var body: some View {
    NavigationStack {
      ScrollView {
        VStack(alignment: .leading, spacing: 14) {
          if let displayedError {
            Text(displayedError)
              .font(.caption)
              .foregroundStyle(AppDesign.danger)
              .fixedSize(horizontal: false, vertical: true)
              .frame(maxWidth: .infinity, alignment: .leading)
              .padding(.horizontal, 14)
              .padding(.vertical, 10)
              .background(
                AppDesign.danger.opacity(0.10),
                in: RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous)
              )
              .accessibilityAddTraits(.isStaticText)
          }

          Text("保存后自动同步；正则和 {num} 规则仅在完整听写与润色时由核心执行，键盘离线输入仅应用字面规则。")
            .font(.footnote)
            .foregroundStyle(AppDesign.inkSecondary)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 6)

          if content.correctionsState.isLoading && rules.isEmpty {
            HStack {
              Spacer()
              CompactRingSpinner(color: AppDesign.accent, size: 20)
              Spacer()
            }
            .padding(.vertical, 48)
          } else if rules.isEmpty {
            if displayedError == nil {
              FlatEmptyStateView(
                icon: .wand,
                title: NSLocalizedString("还没有纠错规则", comment: ""),
                subtitle: NSLocalizedString("添加常用词替换、{num} 数字通配或正则规则。", comment: ""),
                actionTitle: NSLocalizedString("添加纠错规则", comment: "")
              ) {
                openCreateEditor()
              }
            }
          } else {
            LazyVStack(spacing: 10) {
              ForEach(rules) { rule in
                correctionRuleRow(rule)
              }
            }
          }
        }
        .padding(AppDesign.Space.page)
      }
      .scrollDismissesKeyboard(.interactively)
      .opaqueRouteSurface()
      .navigationTitle(NSLocalizedString("纠错规则", comment: ""))
      .navigationBarTitleDisplayMode(.inline)
      .toolbarBackground(.hidden, for: .navigationBar)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("完成") {
            dismiss()
          }
        }
        ToolbarItem(placement: .primaryAction) {
          Button {
            AppHaptics.selection()
            openCreateEditor()
          } label: {
            Image(systemName: "plus")
          }
          .accessibilityLabel("添加纠错规则")
        }
      }
      .alert(
        NSLocalizedString("删除纠错规则？", comment: ""),
        isPresented: deleteAlertBinding
      ) {
        if let rule = pendingDeleteRule {
          Button("删除", role: .destructive) {
            pendingDeleteRule = nil
            deleteRule(rule)
          }
          Button("取消", role: .cancel) {
            pendingDeleteRule = nil
          }
        }
      } message: {
        if let rule = pendingDeleteRule {
          Text(
            String(
              format: NSLocalizedString("将删除「%@ → %@」，此操作不可撤销。", comment: ""),
              rule.pattern,
              displayReplacement(for: rule)
            )
          )
        }
      }
      .sheet(item: $editorTarget) { target in
        CorrectionRuleEditorSheet(editingRule: target.editingRule) { id, pattern, replacement, enabled, isRegex in
          try await content.saveCorrection(
            pattern: pattern,
            replacement: replacement,
            editingID: id,
            enabled: enabled,
            isRegex: isRegex
          )
          actionError = nil
        }
      }
    }
    .task {
      if content.correctionsState.value == nil {
        await content.loadCorrections()
      }
    }
    .onChange(of: scenePhase) { phase in
      guard phase == .active, content.correctionsState.value == nil else { return }
      Task { await content.loadCorrections() }
    }
    .liquidGlassSheetPresentation()
  }

  private func correctionRuleRow(_ rule: CoreCorrectionEntry) -> some View {
    let isBusy = togglingIDs.contains(rule.id) || deletingID == rule.id
    let replacementText = displayReplacement(for: rule)
    let isNumWildcard = !rule.isRegex && rule.pattern.contains("{num}")

    return RigidCardContainer {
      HStack(alignment: .center, spacing: 8) {
        Button {
          AppHaptics.selection()
          actionError = nil
          editorTarget = .edit(rule)
        } label: {
          VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
              Text(rule.pattern)
                .font(rule.isRegex ? .subheadline.monospaced().weight(.medium) : .body.weight(.medium))
                .foregroundStyle(rule.enabled ? AppDesign.ink : AppDesign.inkTertiary)
                .strikethrough(!rule.enabled)
                .lineLimit(2)
              Text("→")
                .font(.caption.weight(.semibold))
                .foregroundStyle(AppDesign.inkTertiary)
                .accessibilityHidden(true)
              Text(replacementText)
                .font(rule.isRegex ? .subheadline.monospaced() : .body)
                .foregroundStyle(
                  rule.enabled
                    ? (rule.replacement.isEmpty ? AppDesign.inkSecondary : AppDesign.ink)
                    : AppDesign.inkTertiary
                )
                .strikethrough(!rule.enabled)
                .lineLimit(2)
            }

            if rule.isRegex || isNumWildcard || rule.source == "learned" {
              HStack(spacing: 6) {
                if rule.isRegex {
                  ruleBadge(NSLocalizedString("正则", comment: ""), tint: AppDesign.accent)
                } else if isNumWildcard {
                  ruleBadge("{num}", tint: AppDesign.accent)
                }
                if rule.source == "learned" {
                  ruleBadge(NSLocalizedString("自动添加", comment: ""), tint: AppDesign.inkSecondary)
                }
              }
            }
          }
          .frame(maxWidth: .infinity, alignment: .leading)
          .padding(.vertical, 12)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(rowAccessibilityLabel(for: rule, replacementText: replacementText, isNumWildcard: isNumWildcard))
        .accessibilityHint("编辑")

        Toggle(
          "",
          isOn: Binding(
            get: { rule.enabled },
            set: { next in toggleRule(rule, enabled: next) }
          )
        )
        .labelsHidden()
        .tint(AppDesign.accent)
        .disabled(isBusy)
        .accessibilityLabel(
          String(format: NSLocalizedString("启用规则 %@", comment: ""), rule.pattern)
        )

        Button {
          AppHaptics.selection()
          pendingDeleteRule = rule
        } label: {
          KubaiLineIcon(.trash, size: 15, strokeWidth: 1.9)
            .foregroundStyle(AppDesign.inkTertiary)
            .frame(width: 44, height: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(isBusy)
        .accessibilityLabel(
          String(format: NSLocalizedString("删除规则 %@", comment: ""), rule.pattern)
        )
      }
      .padding(.leading, 16)
      .padding(.trailing, 4)
      .frame(minHeight: 60)
    }
  }

  private func ruleBadge(_ text: String, tint: Color) -> some View {
    Text(text)
      .font(.caption2.weight(.medium))
      .foregroundStyle(tint)
      .padding(.horizontal, 6)
      .padding(.vertical, 2)
      .background(Capsule().fill(tint == AppDesign.accent ? AppDesign.accentSoft : AppDesign.surfaceSecondary))
  }

  private func displayReplacement(for rule: CoreCorrectionEntry) -> String {
    rule.replacement.isEmpty ? NSLocalizedString("（删除匹配）", comment: "") : rule.replacement
  }

  private func rowAccessibilityLabel(
    for rule: CoreCorrectionEntry,
    replacementText: String,
    isNumWildcard: Bool
  ) -> String {
    var parts: [String] = ["\(rule.pattern) → \(replacementText)"]
    if rule.isRegex {
      parts.append(NSLocalizedString("正则", comment: ""))
    } else if isNumWildcard {
      parts.append("{num}")
    }
    if rule.source == "learned" {
      parts.append(NSLocalizedString("自动添加", comment: ""))
    }
    parts.append(
      rule.enabled
        ? NSLocalizedString("已启用", comment: "")
        : NSLocalizedString("已停用", comment: "")
    )
    return parts.joined(separator: ", ")
  }

  private func openCreateEditor() {
    actionError = nil
    editorTarget = .create
  }

  private func toggleRule(_ rule: CoreCorrectionEntry, enabled: Bool) {
    guard enabled != rule.enabled, !togglingIDs.contains(rule.id), deletingID != rule.id else { return }
    togglingIDs.insert(rule.id)
    actionError = nil
    AppHaptics.selection()
    Task {
      defer { togglingIDs.remove(rule.id) }
      do {
        // Omit `isRegex` so Core keeps the rule's authoritative mode across concurrent edits.
        try await content.saveCorrection(
          pattern: rule.pattern,
          replacement: rule.replacement,
          editingID: rule.id,
          enabled: enabled,
          isRegex: nil
        )
      } catch {
        actionError = error.localizedDescription
      }
    }
  }

  private func deleteRule(_ rule: CoreCorrectionEntry) {
    guard deletingID == nil else { return }
    deletingID = rule.id
    actionError = nil
    AppHaptics.impact(.medium)
    Task {
      defer { deletingID = nil }
      do {
        try await content.deleteCorrections(ids: [rule.id])
      } catch {
        actionError = error.localizedDescription
      }
    }
  }
}

// MARK: - Create / Edit Correction Rule Sheet (Validation Delegated to Core)

private struct CorrectionRuleEditorSheet: View {
  let editingRule: CoreCorrectionEntry?
  let onSave: @MainActor (String?, String, String, Bool, Bool) async throws -> Void

  @State private var pattern: String
  @State private var replacement: String
  @State private var enabled: Bool
  @State private var isRegex: Bool
  @State private var saving = false
  @State private var errorMessage: String?
  @FocusState private var focusedField: Field?
  @Environment(\.dismiss) private var dismiss

  private enum Field: Hashable {
    case pattern
    case replacement
  }

  init(
    editingRule: CoreCorrectionEntry?,
    onSave: @escaping @MainActor (String?, String, String, Bool, Bool) async throws -> Void
  ) {
    self.editingRule = editingRule
    self.onSave = onSave
    _pattern = State(initialValue: editingRule?.pattern ?? "")
    _replacement = State(initialValue: editingRule?.replacement ?? "")
    _enabled = State(initialValue: editingRule?.enabled ?? true)
    _isRegex = State(initialValue: editingRule?.isRegex ?? false)
  }

  private var title: String {
    editingRule == nil
      ? NSLocalizedString("添加纠错规则", comment: "")
      : NSLocalizedString("编辑纠错规则", comment: "")
  }

  private var patternTitle: String {
    isRegex
      ? NSLocalizedString("正则表达式", comment: "")
      : NSLocalizedString("匹配内容", comment: "")
  }

  private var patternPlaceholder: String {
    isRegex
      ? NSLocalizedString("例如：(\\d+)\\s*粒", comment: "")
      : NSLocalizedString("例如：open less 或 {num}粒", comment: "")
  }

  private var replacementPlaceholder: String {
    isRegex
      ? NSLocalizedString("例如：$1例 或 ${1}例", comment: "")
      : NSLocalizedString("例如：OpenLess 或 {num}例", comment: "")
  }

  private var modeHint: String {
    isRegex
      ? NSLocalizedString("支持捕获引用 $1、${1}（$0 表示完整匹配，字面 $ 请写 $$）。正则仅在核心执行，不会在键盘离线运行。", comment: "")
      : NSLocalizedString("支持字面替换，或单个 {num} 数字通配（如 {num}粒 → {num}例）。仅纯字面规则会离线同步至键盘。", comment: "")
  }

  var body: some View {
    NavigationStack {
      ScrollView {
        VStack(alignment: .leading, spacing: AppDesign.Space.section) {
          FlatGroupContainer {
            Toggle(isOn: $isRegex) {
              Text("正则表达式")
                .font(.body)
                .foregroundStyle(AppDesign.ink)
            }
            .tint(AppDesign.accent)
            .padding(.horizontal, 16)
            .frame(minHeight: 50)

            FlatRowDivider()

            Toggle(isOn: $enabled) {
              Text("启用规则")
                .font(.body)
                .foregroundStyle(AppDesign.ink)
            }
            .tint(AppDesign.accent)
            .padding(.horizontal, 16)
            .frame(minHeight: 50)
          }

          VStack(alignment: .leading, spacing: 0) {
            FlatSectionHeader(title: patternTitle)
            FlatGroupContainer {
              TextField(patternPlaceholder, text: $pattern)
                .font(isRegex ? .body.monospaced() : .body)
                .foregroundStyle(AppDesign.ink)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.next)
                .focused($focusedField, equals: .pattern)
                .onSubmit { focusedField = .replacement }
                .padding(.horizontal, 16)
                .frame(minHeight: 50)
                .accessibilityLabel(patternTitle)
            }
          }

          VStack(alignment: .leading, spacing: 0) {
            FlatSectionHeader(title: NSLocalizedString("替换为", comment: ""))
            FlatGroupContainer {
              TextField(replacementPlaceholder, text: $replacement)
                .font(isRegex ? .body.monospaced() : .body)
                .foregroundStyle(AppDesign.ink)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.done)
                .focused($focusedField, equals: .replacement)
                .padding(.horizontal, 16)
                .frame(minHeight: 50)
                .accessibilityLabel(NSLocalizedString("替换为", comment: ""))
            }
          }

          VStack(alignment: .leading, spacing: 8) {
            Text(modeHint)
              .font(.caption)
              .foregroundStyle(AppDesign.inkSecondary)
              .fixedSize(horizontal: false, vertical: true)

            if let errorMessage, !errorMessage.isEmpty {
              Text(errorMessage)
                .font(.caption)
                .foregroundStyle(AppDesign.danger)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isStaticText)
            }
          }
          .padding(.horizontal, 6)
        }
        .padding(AppDesign.Space.page)
      }
      .scrollDismissesKeyboard(.interactively)
      .opaqueRouteSurface()
      .navigationTitle(title)
      .navigationBarTitleDisplayMode(.inline)
      .toolbarBackground(.hidden, for: .navigationBar)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { dismiss() }
            .disabled(saving)
        }
        ToolbarItem(placement: .confirmationAction) {
          // Keep Save enabled when fields are empty so all validation runs in Core.
          Button("保存") { submit() }
            .disabled(saving)
        }
      }
    }
    .onChange(of: isRegex) { _ in errorMessage = nil }
    .onChange(of: pattern) { _ in errorMessage = nil }
    .onChange(of: replacement) { _ in errorMessage = nil }
    .liquidGlassSheetPresentation()
  }

  private func submit() {
    guard !saving else { return }
    saving = true
    errorMessage = nil
    Task {
      do {
        try await onSave(editingRule?.id, pattern, replacement, enabled, isRegex)
        dismiss()
      } catch {
        errorMessage = error.localizedDescription
        saving = false
      }
    }
  }
}
