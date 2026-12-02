import Combine
import SwiftUI
import UniformTypeIdentifiers

/// Unified programmatic modal, Action Sheet, Toast, and Undo manager (Iron Law 05 & 09).
/// All confirmations, lightweight word sheets, and non-blocking top toasts are invoked via API
/// rather than scattered per-view boolean states.
@MainActor
final class DialogAPI: ObservableObject {
  static let shared = DialogAPI()

  struct Option: Identifiable {
    let id = UUID()
    let title: LocalizedStringKey
    var role: ButtonRole? = nil
    let perform: @MainActor () -> Void
  }

  struct OptionsRequest: Identifiable {
    let id = UUID()
    let title: String
    let message: String?
    let cancelTitle: LocalizedStringKey
    let options: [Option]
  }

  struct SheetRequest: Identifiable {
    let id = UUID()
    let content: AnyView
  }

  // MARK: - Lightweight Word Input Sheet (No Grabber, No Background Recess)

  struct WordSheetRequest: Identifiable {
    let id = UUID()
    let title: String
    let initialPhrase: String
    let existingPhrases: Set<String>
    let editingOriginalPhrase: String?
    let onSubmit: @MainActor (String) async -> String?
  }

  // MARK: - Top Non-Blocking Toast (Below Navigation Bar)

  struct ToastItem: Identifiable, Equatable {
    enum Tone: Equatable {
      case info, success, warning, error
    }

    let id = UUID()
    let message: String
    let tone: Tone
    let undoTitle: String?
    let hasUndo: Bool

    static func == (lhs: ToastItem, rhs: ToastItem) -> Bool {
      lhs.id == rhs.id
    }
  }

  @Published var options: OptionsRequest?
  @Published var wordSheet: WordSheetRequest?
  @Published var sheet: SheetRequest?
  @Published var importingStyleArchive = false
  @Published private(set) var toast: ToastItem?

  private var toastDismissTask: Task<Void, Never>?
  private var undoAction: (@MainActor () -> Void)?
  private var pendingDeletionCommit: (@MainActor () -> Void)?
  private var pendingDeletionTask: Task<Void, Never>?
  private var pendingDeletionToastID: UUID?
  private var onStyleArchiveImport: ((Result<URL, any Error>) -> Void)?

  private init() {}

  // MARK: - Public Programmatic API

  func presentOptions(_ title: String, _ items: [Option]) {
    options = OptionsRequest(title: title, message: nil, cancelTitle: "取消", options: items)
  }

  func presentSheet<Content: View>(@ViewBuilder content: () -> Content) {
    sheet = SheetRequest(content: AnyView(content()))
  }

  func presentArchivePicker(onImport: @escaping (Result<URL, any Error>) -> Void) {
    onStyleArchiveImport = onImport
    importingStyleArchive = true
  }

  func completeArchivePicker(_ result: Result<URL, any Error>) {
    let completion = onStyleArchiveImport
    onStyleArchiveImport = nil
    completion?(result)
  }

  /// Presents an official iOS Action Sheet confirmation (`.confirmationDialog`) without recessing background pages.
  func confirm(
    title: String,
    message: String? = nil,
    confirmTitle: String,
    destructive: Bool = true,
    cancelTitle: String = "取消",
    onConfirm: @escaping @MainActor () -> Void
  ) {
    options = OptionsRequest(
      title: title,
      message: message,
      cancelTitle: LocalizedStringKey(cancelTitle),
      options: [Option(title: LocalizedStringKey(confirmTitle), role: destructive ? .destructive : nil, perform: onConfirm)]
    )
  }

  /// Presents the lightweight Add / Edit Vocabulary Word bottom sheet.
  func presentWordEditor(
    title: String,
    initialPhrase: String = "",
    existingPhrases: [String] = [],
    editingOriginalPhrase: String? = nil,
    onSubmit: @escaping @MainActor (String) async -> String?
  ) {
    let normalized = Set(existingPhrases.map { $0.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() })
    wordSheet = WordSheetRequest(
      title: title,
      initialPhrase: initialPhrase,
      existingPhrases: normalized,
      editingOriginalPhrase: editingOriginalPhrase?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased(),
      onSubmit: onSubmit
    )
  }

  /// Shows a non-blocking top toast below the navigation bar (`pointer-events: none` except optional Undo button).
  func showToast(
    _ message: String,
    tone: ToastItem.Tone = .info,
    duration: TimeInterval = 2.4,
    undoTitle: String? = nil,
    onUndo: (@MainActor () -> Void)? = nil
  ) {
    // Keep an active undo reachable even when unrelated feedback arrives.
    guard pendingDeletionToastID == nil || onUndo != nil else { return }
    toastDismissTask?.cancel()
    undoAction = onUndo
    let item = ToastItem(
      message: message,
      tone: tone,
      undoTitle: undoTitle,
      hasUndo: onUndo != nil
    )
    withAnimation(AppDesign.Motion.quickSpring) {
      toast = item
    }
    toastDismissTask = Task { [weak self] in
      let ns = UInt64(max(0.8, duration) * 1_000_000_000)
      try? await Task.sleep(nanoseconds: ns)
      guard !Task.isCancelled, let self, self.toast?.id == item.id else { return }
      self.dismissToast()
    }
  }

  /// Schedules a deferred deletion with an Undo toast; if the user backgrounds the app or triggers
  /// another deletion, the previous pending deletion commits immediately.
  func scheduleUndoableDeletion(
    message: String,
    delay: TimeInterval = 4.0,
    onUndo: @escaping @MainActor () -> Void,
    onCommit: @escaping @MainActor () -> Void
  ) {
    flushPendingDeletionImmediately()
    pendingDeletionCommit = onCommit
    showToast(message, tone: .info, duration: delay, undoTitle: "撤销") { [weak self] in
      guard let self else { return }
      self.pendingDeletionTask?.cancel()
      self.pendingDeletionTask = nil
      self.pendingDeletionCommit = nil
      self.pendingDeletionToastID = nil
      onUndo()
    }
    pendingDeletionToastID = toast?.id
    pendingDeletionTask = Task { [weak self] in
      let ns = UInt64(max(1.0, delay) * 1_000_000_000)
      try? await Task.sleep(nanoseconds: ns)
      guard !Task.isCancelled, let self else { return }
      self.flushPendingDeletionImmediately()
    }
  }

  func flushPendingDeletionImmediately() {
    pendingDeletionTask?.cancel()
    pendingDeletionTask = nil
    let toastID = pendingDeletionToastID
    pendingDeletionToastID = nil
    if let toastID, toast?.id == toastID { dismissToast() }
    if let commit = pendingDeletionCommit {
      pendingDeletionCommit = nil
      commit()
    }
  }

  func triggerToastUndo() {
    let action = undoAction
    dismissToast()
    action?()
  }

  func dismissToast() {
    toastDismissTask?.cancel()
    toastDismissTask = nil
    undoAction = nil
    withAnimation(AppDesign.Motion.quickSpring) {
      toast = nil
    }
  }
}

// MARK: - Root Host Overlay Modifier

struct DialogAPIHostModifier: ViewModifier {
  @ObservedObject var api: DialogAPI

  func body(content: Content) -> some View {
    content
      .confirmationDialog(api.options?.title ?? "", isPresented: Binding(
        get: { api.options != nil },
        set: { if !$0 { api.options = nil } }
      ), titleVisibility: .visible) {
        if let request = api.options {
          ForEach(request.options) { option in
            Button(role: option.role) {
              api.options = nil
              option.perform()
            } label: {
              Text(option.title)
            }
          }
          Button(role: .cancel) { api.options = nil } label: { Text(request.cancelTitle) }
        }
      } message: {
        if let message = api.options?.message { Text(LocalizedStringKey(message)) }
      }
      .sheet(item: $api.sheet) { request in
        request.content
      }
      .fileImporter(isPresented: $api.importingStyleArchive, allowedContentTypes: [.zip]) { result in
        api.completeArchivePicker(result)
      }
      .sheet(item: $api.wordSheet) { request in
        LightweightWordEditorSheet(request: request) {
          api.wordSheet = nil
        }
        .presentationDetents([.height(216), .large])
        .presentationDragIndicator(.hidden)
        .sheetCornerRadius(AppDesign.Radius.sheet)
      }
      .overlay(alignment: .top) {
        // Non-blocking container below navigation bar (Iron Law 09; fixes M06).
        // Only the Undo button inside the pill accepts hits; the rest passes touches through.
        if let toast = api.toast {
          TopLiquidToastPill(toast: toast) {
            api.triggerToastUndo()
          }
          .padding(.top, 60)
          .padding(.horizontal, 20)
          .transition(.move(edge: .top).combined(with: .opacity))
          .zIndex(90)
        }
      }
  }
}

private struct TopLiquidToastPill: View {
  let toast: DialogAPI.ToastItem
  let onUndo: () -> Void

  private var iconName: String {
    switch toast.tone {
    case .info: "info.circle.fill"
    case .success: "checkmark.circle.fill"
    case .warning: "exclamationmark.triangle.fill"
    case .error: "xmark.circle.fill"
    }
  }

  private var iconColor: Color {
    switch toast.tone {
    case .info: AppDesign.accent
    case .success: AppDesign.success
    case .warning: .orange
    case .error: AppDesign.danger
    }
  }

  var body: some View {
    HStack(spacing: 10) {
      Image(systemName: iconName)
        .font(.system(size: 16, weight: .semibold))
        .foregroundStyle(iconColor)
        .allowsHitTesting(false)

      Text(LocalizedStringKey(toast.message))
        .font(.subheadline.weight(.medium))
        .foregroundStyle(AppDesign.ink)
        .lineLimit(2)
        .allowsHitTesting(false)

      if toast.hasUndo {
        Button {
          AppHaptics.selection()
          onUndo()
        } label: {
          HStack(spacing: 4) {
            Image(systemName: "arrow.uturn.backward")
              .font(.system(size: 12, weight: .bold))
            Text(toast.undoTitle ?? "撤销")
              .font(.footnote.weight(.semibold))
          }
          .foregroundStyle(.white)
          .padding(.horizontal, 12)
          .padding(.vertical, 6)
          .background(Capsule().fill(AppDesign.accent))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(Text(LocalizedStringKey(toast.undoTitle ?? "撤销")))
      }
    }
    .padding(.horizontal, 16)
    .padding(.vertical, 10)
    .background {
      Color.clear.liquidGlassCapsule(interactive: false)
        .allowsHitTesting(false)
    }
  }
}

// MARK: - Lightweight Add / Edit Word Sheet (No Grabber, Circular × & ✓)

private struct LightweightWordEditorSheet: View {
  let request: DialogAPI.WordSheetRequest
  let onDismiss: () -> Void

  @State private var phrase: String
  @State private var saving = false
  @State private var validationError: String?
  @FocusState private var inputFocused: Bool

  init(request: DialogAPI.WordSheetRequest, onDismiss: @escaping () -> Void) {
    self.request = request
    self.onDismiss = onDismiss
    _phrase = State(initialValue: request.initialPhrase)
  }

  private var trimmed: String {
    phrase.trimmingCharacters(in: .whitespacesAndNewlines)
  }

  private var duplicateError: String? {
    let lower = trimmed.lowercased()
    guard !lower.isEmpty else { return nil }
    if let original = request.editingOriginalPhrase, lower == original { return nil }
    if request.existingPhrases.contains(lower) {
      return "词典中已存在相同词条"
    }
    return nil
  }

  private var currentError: String? {
    if trimmed.isEmpty { return nil }
    if let dup = duplicateError { return dup }
    if trimmed.count > 20 { return "最多 20 字符" }
    return VocabularyInput.validationMessage(trimmed)
  }

  private var canSubmit: Bool {
    !trimmed.isEmpty && currentError == nil && !saving
  }

  var body: some View {
    VStack(spacing: 16) {
      HStack {
        LiquidGlassCircleButton(
          systemName: "xmark",
          accessibilityLabel: "取消",
          action: onDismiss
        )
        Spacer()
        Text(request.title)
          .font(.headline)
          .foregroundStyle(AppDesign.ink)
        Spacer()
        LiquidGlassCircleButton(
          systemName: "checkmark",
          accessibilityLabel: "保存",
          foreground: canSubmit ? .white : AppDesign.inkTertiary,
          tint: canSubmit ? AppDesign.accent : nil
        ) {
          submit()
        }
        .disabled(!canSubmit)
      }

      VStack(alignment: .leading, spacing: 6) {
        HStack(spacing: 8) {
          TextField("支持中、英文组合，最多 20 字符", text: $phrase)
            .accessibilityIdentifier("vocabularyPhrase")
            .textFieldStyle(.plain)
            .font(.callout)
            .foregroundStyle(AppDesign.ink)
            .focused($inputFocused)
            .submitLabel(.done)
            .onSubmit { if canSubmit { submit() } }

          Text("\(trimmed.count)/20")
            .font(.caption.monospacedDigit())
            .foregroundStyle(trimmed.count > 20 ? AppDesign.danger : AppDesign.inkTertiary)
        }
        .padding(.horizontal, 18)
        .frame(height: 52)
        .background(
          Capsule()
            .fill(AppDesign.surfaceSecondary.opacity(0.8))
        )
        .overlay(
          Capsule()
            .strokeBorder(
              (currentError != nil || validationError != nil) ? AppDesign.danger.opacity(0.6) : AppDesign.cardBorder,
              lineWidth: 0.75
            )
        )

        if let err = validationError ?? currentError {
          Text(LocalizedStringKey(err))
            .font(.caption)
            .foregroundStyle(AppDesign.danger)
            .padding(.horizontal, 12)
        }
      }

      Spacer(minLength: 0)
    }
    .padding(.horizontal, AppDesign.Space.page)
    .padding(.top, 16)
    .background(AppDesign.surface.ignoresSafeArea())
    .onAppear {
      inputFocused = true
    }
  }

  private func submit() {
    guard canSubmit else { return }
    saving = true
    validationError = nil
    let value = trimmed
    Task { @MainActor in
      let error = await request.onSubmit(value)
      saving = false
      if let error {
        validationError = error
      } else {
        AppHaptics.notify(.success)
        onDismiss()
      }
    }
  }
}

extension View {
  func dialogAPIHost(_ api: DialogAPI) -> some View {
    modifier(DialogAPIHostModifier(api: api))
  }
}
