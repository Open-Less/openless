import Combine
import SwiftUI

/// L6 & L7 Unified Programmatic Dialog, Action Sheet, Keyboard-Docked Word Editor,
/// Non-Blocking Top Toast, and Centered Royal-Blue Undo Capsule Manager.
/// Business screens invoke `DialogAPI` APIs instead of scattering local sheet/alert booleans.
@MainActor
final class DialogAPI: ObservableObject {
  static let shared = DialogAPI()

  // MARK: - Confirmation (Official iOS Action Sheet)

  struct ConfirmationRequest: Identifiable {
    let id = UUID()
    let title: String
    let message: String?
    let confirmTitle: String
    let isDestructive: Bool
    let cancelTitle: String
    let onConfirm: @MainActor () -> Void
  }

  // MARK: - Keyboard-Docked Lightweight Word Input Sheet

  struct WordSheetRequest: Identifiable {
    let id = UUID()
    let title: String
    let initialPhrase: String
    let existingPhrases: Set<String>
    let editingOriginalPhrase: String?
    let isEnabled: Bool?
    let onToggleEnabled: (@MainActor () -> Void)?
    let onDelete: (@MainActor () -> Void)?
    let onSubmit: @MainActor (String) async -> Bool
  }

  // MARK: - L7 Top Non-Blocking Toast (Below Navigation Bar)

  struct ToastItem: Identifiable, Equatable {
    enum Tone: Equatable {
      case info, success, warning, error
    }

    let id = UUID()
    let message: String
    let tone: Tone

    static func == (lhs: ToastItem, rhs: ToastItem) -> Bool {
      lhs.id == rhs.id
    }
  }

  // MARK: - L7 Centered Royal-Blue Undo Capsule (Lower Clearance Zone)

  struct UndoCapsuleItem: Identifiable, Equatable {
    let id = UUID()
    let message: String
    let undoTitle: String

    static func == (lhs: UndoCapsuleItem, rhs: UndoCapsuleItem) -> Bool {
      lhs.id == rhs.id
    }
  }

  @Published var confirmation: ConfirmationRequest?
  @Published var wordSheet: WordSheetRequest?
  @Published private(set) var toast: ToastItem?
  @Published private(set) var undoCapsule: UndoCapsuleItem?

  private var toastDismissTask: Task<Void, Never>?
  private var undoAction: (@MainActor () -> Void)?
  private var pendingDeletionCommit: (@MainActor () -> Void)?
  private var pendingDeletionTask: Task<Void, Never>?

  private init() {}

  // MARK: - Public Programmatic API

  /// Presents an aligned native iOS Action Sheet confirmation (`.confirmationDialog`) without recessing background pages.
  func confirm(
    title: String,
    message: String? = nil,
    confirmTitle: String,
    destructive: Bool = true,
    cancelTitle: String = "取消",
    onConfirm: @escaping @MainActor () -> Void
  ) {
    confirmation = ConfirmationRequest(
      title: title,
      message: message,
      confirmTitle: confirmTitle,
      isDestructive: destructive,
      cancelTitle: cancelTitle,
      onConfirm: onConfirm
    )
  }

  /// Presents the keyboard-docked lightweight Add / Edit Vocabulary Word panel.
  func presentWordEditor(
    title: String,
    initialPhrase: String = "",
    existingPhrases: [String] = [],
    editingOriginalPhrase: String? = nil,
    isEnabled: Bool? = nil,
    onToggleEnabled: (@MainActor () -> Void)? = nil,
    onDelete: (@MainActor () -> Void)? = nil,
    onSubmit: @escaping @MainActor (String) async -> Bool
  ) {
    let normalized = Set(existingPhrases.map { $0.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() })
    wordSheet = WordSheetRequest(
      title: title,
      initialPhrase: initialPhrase,
      existingPhrases: normalized,
      editingOriginalPhrase: editingOriginalPhrase?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased(),
      isEnabled: isEnabled,
      onToggleEnabled: onToggleEnabled,
      onDelete: onDelete,
      onSubmit: onSubmit
    )
  }

  /// Shows a non-blocking L7 top toast below the navigation bar (`allowsHitTesting(false)`).
  func showToast(
    _ message: String,
    tone: ToastItem.Tone = .info,
    duration: TimeInterval = 2.4
  ) {
    toastDismissTask?.cancel()
    let item = ToastItem(message: message, tone: tone)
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

  /// Schedules a deferred deletion with a compact centered royal-blue Undo capsule in the L7 lower clearance zone.
  /// If the user backgrounds the app or triggers another deletion, the previous pending deletion commits immediately.
  func scheduleUndoableDeletion(
    message: String,
    undoTitle: String = "撤销",
    delay: TimeInterval = 4.2,
    onUndo: @escaping @MainActor () -> Void,
    onCommit: @escaping @MainActor () -> Void
  ) {
    flushPendingDeletionImmediately()
    pendingDeletionCommit = onCommit
    undoAction = onUndo
    let capsule = UndoCapsuleItem(message: message, undoTitle: undoTitle)
    withAnimation(AppDesign.Motion.quickSpring) {
      undoCapsule = capsule
    }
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
    undoAction = nil
    withAnimation(AppDesign.Motion.quickSpring) {
      undoCapsule = nil
    }
    if let commit = pendingDeletionCommit {
      pendingDeletionCommit = nil
      commit()
    }
  }

  func triggerUndo() {
    pendingDeletionTask?.cancel()
    pendingDeletionTask = nil
    pendingDeletionCommit = nil
    let action = undoAction
    undoAction = nil
    withAnimation(AppDesign.Motion.quickSpring) {
      undoCapsule = nil
    }
    action?()
  }

  func dismissToast() {
    toastDismissTask?.cancel()
    toastDismissTask = nil
    withAnimation(AppDesign.Motion.quickSpring) {
      toast = nil
    }
  }
}

// MARK: - Root Host Overlay Modifier (L6 + L7)

struct DialogAPIHostModifier: ViewModifier {
  @ObservedObject var api: DialogAPI

  private var confirmationBinding: Binding<Bool> {
    Binding(
      get: { api.confirmation != nil },
      set: { if !$0 { api.confirmation = nil } }
    )
  }

  func body(content: Content) -> some View {
    content
      .confirmationDialog(
        api.confirmation?.title ?? "",
        isPresented: confirmationBinding,
        titleVisibility: .visible
      ) {
        if let request = api.confirmation {
          Button(request.confirmTitle, role: request.isDestructive ? .destructive : nil) {
            let action = request.onConfirm
            api.confirmation = nil
            action()
          }
          Button(request.cancelTitle, role: .cancel) {
            api.confirmation = nil
          }
        }
      } message: {
        if let msg = api.confirmation?.message, !msg.isEmpty {
          Text(msg)
        }
      }
      // L6: Keyboard-docked lightweight Word Editor overlay (zero background recess, precise keyboard avoidance)
      .overlay {
        if let request = api.wordSheet {
          KeyboardDockedWordEditorOverlay(request: request) {
            api.wordSheet = nil
          }
          .zIndex(85)
        }
      }
      // L7: Top Non-Blocking Toast below navigation bar (`allowsHitTesting(false)`)
      .overlay(alignment: .top) {
        if let toast = api.toast {
          TopLiquidToastPill(toast: toast)
            .padding(.top, 60)
            .padding(.horizontal, 20)
            .allowsHitTesting(false)
            .transition(.move(edge: .top).combined(with: .opacity))
            .zIndex(92)
        }
      }
      // L7: Centered Royal-Blue Undo Capsule in lower clearance zone
      .overlay(alignment: .bottom) {
        if let capsule = api.undoCapsule {
          HStack {
            Spacer(minLength: 0)
            CenteredRoyalBlueUndoCapsule(item: capsule) {
              api.triggerUndo()
            }
            Spacer(minLength: 0)
          }
          .padding(.bottom, 108)
          .padding(.horizontal, 20)
          .allowsHitTesting(true)
          .transition(.scale(scale: 0.86).combined(with: .opacity))
          .zIndex(93)
        }
      }
  }
}

// MARK: - L7 Top Non-Blocking Toast Pill

private struct TopLiquidToastPill: View {
  let toast: DialogAPI.ToastItem

  private var iconName: KubaiLineName {
    switch toast.tone {
    case .info: .info
    case .success: .checkCircle
    case .warning: .alert
    case .error: .alert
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
      KubaiLineIcon(iconName, size: 17, strokeWidth: 2.0)
        .foregroundStyle(iconColor)

      Text(toast.message)
        .font(.subheadline.weight(.medium))
        .foregroundStyle(AppDesign.ink)
        .lineLimit(2)
    }
    .padding(.horizontal, 16)
    .padding(.vertical, 10)
    .liquidGlassCapsule(interactive: false)
    .allowsHitTesting(false)
    .accessibilityElement(children: .combine)
  }
}

// MARK: - L7 Centered Royal-Blue Undo Capsule

private struct CenteredRoyalBlueUndoCapsule: View {
  let item: DialogAPI.UndoCapsuleItem
  let onUndo: () -> Void

  var body: some View {
    Button {
      AppHaptics.selection()
      onUndo()
    } label: {
      HStack(spacing: 7) {
        KubaiLineIcon(.undo, size: 15, strokeWidth: 2.2)
        Text(item.undoTitle)
          .font(.subheadline.weight(.semibold))
          .lineLimit(1)
      }
      .foregroundStyle(.white)
      .padding(.horizontal, 20)
      .frame(height: 42)
      .background(Capsule().fill(AppDesign.undoBlue))
      .shadow(color: AppDesign.undoBlue.opacity(0.32), radius: 12, x: 0, y: 4)
    }
    .buttonStyle(.plain)
    .accessibilityLabel("\(item.message)，\(item.undoTitle)")
  }
}

// MARK: - L6 Keyboard-Docked Lightweight Word Editor (No Grabber, No Background Recess)

private struct KeyboardDockedWordEditorOverlay: View {
  let request: DialogAPI.WordSheetRequest
  let onDismiss: () -> Void

  @State private var phrase: String
  @State private var saving = false
  @State private var validationError: String?
  @State private var appeared = false
  @FocusState private var inputFocused: Bool
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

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
    ZStack(alignment: .bottom) {
      // L5 Scrim covering full viewport & safe areas
      Color.black
        .opacity(appeared ? (colorScheme == .dark ? 0.56 : 0.24) : 0)
        .ignoresSafeArea(.all)
        .onTapGesture { dismissCleanly() }

      VStack(spacing: 14) {
        HStack {
          LiquidGlassCircleButton(
            icon: .xmark,
            accessibilityLabel: "取消",
            action: dismissCleanly
          )
          Spacer()
          Text(request.title)
            .font(.headline)
            .foregroundStyle(AppDesign.ink)
          Spacer()
          LiquidGlassCircleButton(
            icon: .check,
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
          .background(Capsule().fill(AppDesign.surfaceSecondary.opacity(0.85)))
          .overlay(
            Capsule()
              .strokeBorder(
                (currentError != nil || validationError != nil) ? AppDesign.danger.opacity(0.6) : AppDesign.cardBorder,
                lineWidth: 0.75
              )
          )

          if let err = validationError ?? currentError {
            Text(err)
              .font(.caption)
              .foregroundStyle(AppDesign.danger)
              .padding(.horizontal, 12)
          }
        }

        if request.onToggleEnabled != nil || request.onDelete != nil {
          HStack(spacing: 10) {
            if let onToggle = request.onToggleEnabled, let enabled = request.isEnabled {
              Button {
                dismissCleanly()
                onToggle()
              } label: {
                HStack(spacing: 6) {
                  KubaiLineIcon(enabled ? .stop : .checkCircle, size: 16, strokeWidth: 1.9)
                  Text(enabled ? "停用词条" : "启用词条")
                    .font(.subheadline.weight(.medium))
                }
                .foregroundStyle(AppDesign.ink)
                .frame(maxWidth: .infinity)
                .frame(height: 44)
                .background(RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous).fill(AppDesign.surfaceSecondary))
              }
              .buttonStyle(.plain)
            }

            if let onDelete = request.onDelete {
              Button {
                dismissCleanly()
                onDelete()
              } label: {
                HStack(spacing: 6) {
                  KubaiLineIcon(.trash, size: 16, strokeWidth: 1.9)
                  Text("删除词条")
                    .font(.subheadline.weight(.medium))
                }
                .foregroundStyle(AppDesign.danger)
                .frame(maxWidth: .infinity)
                .frame(height: 44)
                .background(RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous).fill(AppDesign.danger.opacity(0.12)))
              }
              .buttonStyle(.plain)
            }
          }
        }
      }
      .padding(.horizontal, AppDesign.Space.page)
      .padding(.top, 18)
      .padding(.bottom, 16)
      .background(
        TopRoundedRect(radius: AppDesign.Radius.sheet)
          .fill(AppDesign.surface)
          .ignoresSafeArea(edges: .bottom)
      )
      .overlay(alignment: .top) {
        TopRoundedRect(radius: AppDesign.Radius.sheet)
          .strokeBorder(AppDesign.cardBorder, lineWidth: 0.5)
      }
      .offset(y: appeared ? 0 : 260)
    }
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.spring, reduceMotion: reduceMotion), value: appeared)
    .onAppear {
      appeared = true
      Task { @MainActor in
        try? await Task.sleep(for: .milliseconds(80))
        inputFocused = true
      }
    }
  }

  private func dismissCleanly() {
    inputFocused = false
    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)) {
      appeared = false
    }
    Task { @MainActor in
      try? await Task.sleep(for: .milliseconds(160))
      onDismiss()
    }
  }

  private func submit() {
    guard canSubmit else { return }
    saving = true
    validationError = nil
    let value = trimmed
    Task { @MainActor in
      let ok = await request.onSubmit(value)
      saving = false
      if ok {
        AppHaptics.notify(.success)
        dismissCleanly()
      } else {
        validationError = "保存失败，请重试"
      }
    }
  }
}

nonisolated struct TopRoundedRect: InsettableShape, Sendable {
  let radius: CGFloat
  var insetAmount: CGFloat = 0

  nonisolated func inset(by amount: CGFloat) -> TopRoundedRect {
    var copy = self
    copy.insetAmount += amount
    return copy
  }

  nonisolated func path(in rect: CGRect) -> Path {
    let insetRect = rect.insetBy(dx: insetAmount, dy: insetAmount)
    let r = min(max(0, radius - insetAmount), min(insetRect.width / 2, insetRect.height))
    var path = Path()
    path.move(to: CGPoint(x: insetRect.minX, y: insetRect.maxY))
    path.addLine(to: CGPoint(x: insetRect.minX, y: insetRect.minY + r))
    path.addArc(
      center: CGPoint(x: insetRect.minX + r, y: insetRect.minY + r),
      radius: r,
      startAngle: .degrees(180),
      endAngle: .degrees(270),
      clockwise: false
    )
    path.addLine(to: CGPoint(x: insetRect.maxX - r, y: insetRect.minY))
    path.addArc(
      center: CGPoint(x: insetRect.maxX - r, y: insetRect.minY + r),
      radius: r,
      startAngle: .degrees(270),
      endAngle: .degrees(0),
      clockwise: false
    )
    path.addLine(to: CGPoint(x: insetRect.maxX, y: insetRect.maxY))
    path.closeSubpath()
    return path
  }
}

extension View {
  func dialogAPIHost(_ api: DialogAPI) -> some View {
    modifier(DialogAPIHostModifier(api: api))
  }
}
