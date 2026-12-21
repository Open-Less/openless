import Combine
import OpenLessShared
import SwiftUI

/// L6 & L7 Unified Programmatic Dialog, Action Sheet, Keyboard-Docked Word Editor,
/// Non-Blocking Stacking Top Toasts, Global Persistent Progress Notification Card,
/// and Centered Royal-Blue Undo Capsule Manager.
@MainActor
final class DialogAPI: ObservableObject {
  static let shared = DialogAPI()

  // MARK: - Confirmation (Centered Native iOS Alert)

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
    let sourceID: String?
    let sourceFrame: CGRect?
    let isEnabled: Bool?
    let onToggleEnabled: (@MainActor () -> Void)?
    let onDelete: (@MainActor () -> Void)?
    let onSubmit: @MainActor (String) async -> Bool
  }

  // MARK: - L7 Top Non-Blocking Stacking Toast (Below Navigation Bar)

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

  // MARK: - L7 Global Persistent Progress Notification Card (Long Work > 300-500ms)

  struct ProgressNotification: Identifiable, Equatable {
    enum Phase: Equatable {
      case running
      case completed
      case failed(String)
    }

    let id: String
    var icon: KubaiLineName
    var title: String
    var detail: String
    /// `nil` for indeterminate staged work; `0.0...1.0` for countable work.
    var fraction: Double?
    var phase: Phase
    var canCancel: Bool

    static func == (lhs: ProgressNotification, rhs: ProgressNotification) -> Bool {
      lhs.id == rhs.id
        && lhs.icon == rhs.icon
        && lhs.title == rhs.title
        && lhs.detail == rhs.detail
        && lhs.fraction == rhs.fraction
        && lhs.phase == rhs.phase
        && lhs.canCancel == rhs.canCancel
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
  @Published private(set) var isWordSheetRecessing = false
  @Published private(set) var wordSheetRecessionProgress: CGFloat = 0
  @Published private(set) var wordSheetRecessionInteractive = false
  @Published private(set) var toasts: [ToastItem] = []
  @Published private(set) var progressNotification: ProgressNotification?
  @Published private(set) var undoCapsule: UndoCapsuleItem?

  /// Backwards-compatible accessor for any single-toast reader.
  var toast: ToastItem? { toasts.last }

  private var toastDismissTasks: [UUID: Task<Void, Never>] = [:]
  private var progressCancelHandlers: [String: @MainActor () -> Void] = [:]
  private var progressOpenHandlers: [String: @MainActor () -> Void] = [:]
  private var pendingProgress: [String: ProgressNotification] = [:]
  private var progressDelayTasks: [String: Task<Void, Never>] = [:]
  private var undoAction: (@MainActor () -> Void)?
  private var pendingDeletionCommit: (@MainActor () -> Void)?
  private var pendingDeletionTask: Task<Void, Never>?

  init() {}

  // MARK: - Public Programmatic API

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

  func presentWordEditor(
    title: String,
    initialPhrase: String = "",
    existingPhrases: [String] = [],
    editingOriginalPhrase: String? = nil,
    sourceID: String? = nil,
    sourceFrame: CGRect? = nil,
    isEnabled: Bool? = nil,
    onToggleEnabled: (@MainActor () -> Void)? = nil,
    onDelete: (@MainActor () -> Void)? = nil,
    onSubmit: @escaping @MainActor (String) async -> Bool
  ) {
    let normalized = Set(existingPhrases.map { $0.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() })
    isWordSheetRecessing = true
    wordSheetRecessionInteractive = false
    wordSheetRecessionProgress = 1.0
    wordSheet = WordSheetRequest(
      title: title,
      initialPhrase: initialPhrase,
      existingPhrases: normalized,
      editingOriginalPhrase: editingOriginalPhrase?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased(),
      sourceID: sourceID,
      sourceFrame: sourceFrame,
      isEnabled: isEnabled,
      onToggleEnabled: onToggleEnabled,
      onDelete: onDelete,
      onSubmit: onSubmit
    )
  }

  func updateWordSheetRecession(progress: CGFloat, interactive: Bool) {
    let clamped = min(1.0, max(0.0, progress))
    wordSheetRecessionInteractive = interactive
    wordSheetRecessionProgress = clamped
    isWordSheetRecessing = clamped > 0.01
  }

  func beginWordSheetDismiss() {
    wordSheetRecessionInteractive = false
    wordSheetRecessionProgress = 0
    if isWordSheetRecessing {
      isWordSheetRecessing = false
    }
  }

  /// Shows a non-blocking L7 top toast below the navigation bar (`allowsHitTesting(false)`).
  /// Supports smooth stacking (up to 3 visible) shifting on the same 600/30 spring, auto-dismissing after ~3s.
  func showToast(
    _ message: String,
    tone: ToastItem.Tone = .info,
    duration: TimeInterval = 3.0
  ) {
    let item = ToastItem(message: message, tone: tone)
    VoiceOverAnnouncer.announce(message)
    let anim = AppDesign.Motion.resolve(AppDesign.Motion.toastSpring, reduceMotion: UIAccessibility.isReduceMotionEnabled)
    withAnimation(anim) {
      toasts.append(item)
      if toasts.count > 3 {
        let removed = toasts.removeFirst()
        toastDismissTasks[removed.id]?.cancel()
        toastDismissTasks.removeValue(forKey: removed.id)
      }
    }
    toastDismissTasks[item.id] = Task { [weak self] in
      let ns = UInt64(max(1.0, duration) * 1_000_000_000)
      try? await Task.sleep(nanoseconds: ns)
      guard !Task.isCancelled, let self else { return }
      self.dismissToast(id: item.id)
    }
  }

  func dismissToast(id: UUID? = nil) {
    let exitAnim = AppDesign.Motion.resolveExit(reduceMotion: UIAccessibility.isReduceMotionEnabled)
    if let id {
      toastDismissTasks[id]?.cancel()
      toastDismissTasks.removeValue(forKey: id)
      withAnimation(exitAnim) {
        toasts.removeAll { $0.id == id }
      }
    } else {
      for task in toastDismissTasks.values { task.cancel() }
      toastDismissTasks.removeAll()
      withAnimation(exitAnim) {
        toasts.removeAll()
      }
    }
  }

  // MARK: - Global Persistent Progress Notification API (Long Work)

  /// Starts or updates a persistent top progress card (optionally delayed by `delayMs` so <400ms jobs never flash).
  func upsertProgress(
    id: String,
    icon: KubaiLineName,
    title: String,
    detail: String,
    fraction: Double?,
    delayMs: UInt64 = 0,
    onCancel: (@MainActor () -> Void)? = nil,
    onOpen: (@MainActor () -> Void)? = nil
  ) {
    if let onCancel { progressCancelHandlers[id] = onCancel }
    if let onOpen { progressOpenHandlers[id] = onOpen }

    let next = ProgressNotification(
      id: id,
      icon: icon,
      title: title,
      detail: detail,
      fraction: fraction,
      phase: .running,
      canCancel: progressCancelHandlers[id] != nil
    )

    if progressDelayTasks[id] != nil {
      pendingProgress[id] = next
      return
    }

    if progressNotification?.id == id || delayMs == 0 {
      clearPendingProgress(id: id)
      withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.easeOutDefault, reduceMotion: UIAccessibility.isReduceMotionEnabled)) {
        progressNotification = next
      }
      return
    }

    pendingProgress[id] = next
    progressDelayTasks[id] = Task { @MainActor [weak self] in
      try? await Task.sleep(nanoseconds: delayMs * 1_000_000)
      guard !Task.isCancelled, let self,
            let latest = self.pendingProgress.removeValue(forKey: id)
      else { return }
      self.progressDelayTasks.removeValue(forKey: id)
      withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.easeOutDefault, reduceMotion: UIAccessibility.isReduceMotionEnabled)) {
        self.progressNotification = latest
      }
    }
  }

  /// Morphs an active progress card in-place into its green completed result (stays until opened or dismissed).
  func completeProgress(
    id: String,
    title: String,
    detail: String,
    onOpen: (@MainActor () -> Void)? = nil
  ) {
    clearPendingProgress(id: id)
    progressCancelHandlers.removeValue(forKey: id)
    if let onOpen { progressOpenHandlers[id] = onOpen }

    VoiceOverAnnouncer.announce("\(title)，\(detail)")

    // If the job finished before its appearance delay elapsed, show a clean short toast instead.
    guard let existing = progressNotification, existing.id == id else {
      showToast(title, tone: .success)
      return
    }

    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.easeOutDefault, reduceMotion: UIAccessibility.isReduceMotionEnabled)) {
      progressNotification = ProgressNotification(
        id: id,
        icon: existing.icon,
        title: title,
        detail: detail,
        fraction: 1.0,
        phase: .completed,
        canCancel: false
      )
    }
  }

  func failProgress(id: String, title: String, reason: String) {
    clearPendingProgress(id: id)
    progressCancelHandlers.removeValue(forKey: id)

    VoiceOverAnnouncer.announce("\(title)：\(reason)")

    guard let existing = progressNotification, existing.id == id else {
      showToast(reason, tone: .error)
      return
    }

    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.easeOutDefault, reduceMotion: UIAccessibility.isReduceMotionEnabled)) {
      progressNotification = ProgressNotification(
        id: id,
        icon: existing.icon,
        title: title,
        detail: reason,
        fraction: nil,
        phase: .failed(reason),
        canCancel: false
      )
    }
  }

  func cancelProgress(id: String) {
    clearPendingProgress(id: id)
    let cancel = progressCancelHandlers.removeValue(forKey: id)
    progressOpenHandlers.removeValue(forKey: id)
    if progressNotification?.id == id {
      withAnimation(AppDesign.Motion.resolveExit(reduceMotion: UIAccessibility.isReduceMotionEnabled)) {
        progressNotification = nil
      }
    }
    cancel?()
  }

  func openProgressResult(id: String) {
    let open = progressOpenHandlers.removeValue(forKey: id)
    progressCancelHandlers.removeValue(forKey: id)
    if progressNotification?.id == id {
      withAnimation(AppDesign.Motion.resolveExit(reduceMotion: UIAccessibility.isReduceMotionEnabled)) {
        progressNotification = nil
      }
    }
    open?()
  }

  func dismissProgress(id: String) {
    clearPendingProgress(id: id)
    progressCancelHandlers.removeValue(forKey: id)
    progressOpenHandlers.removeValue(forKey: id)
    if progressNotification?.id == id {
      withAnimation(AppDesign.Motion.resolveExit(reduceMotion: UIAccessibility.isReduceMotionEnabled)) {
        progressNotification = nil
      }
    }
  }

  private func clearPendingProgress(id: String) {
    progressDelayTasks.removeValue(forKey: id)?.cancel()
    pendingProgress.removeValue(forKey: id)
  }

  // MARK: - Deferred Deletion & Undo Capsule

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
    VoiceOverAnnouncer.announce(message)
    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.toastSpring, reduceMotion: UIAccessibility.isReduceMotionEnabled)) {
      undoCapsule = capsule
    }
    pendingDeletionTask = Task { [weak self] in
      let ns = UInt64(max(1.0, delay) * 1_000_000_000)
      try? await Task.sleep(nanoseconds: ns)
      guard !Task.isCancelled, let self, self.undoCapsule?.id == capsule.id else { return }
      self.flushPendingDeletionImmediately()
    }
  }

  func flushPendingDeletionImmediately() {
    pendingDeletionTask?.cancel()
    pendingDeletionTask = nil
    undoAction = nil
    withAnimation(AppDesign.Motion.resolveExit(reduceMotion: UIAccessibility.isReduceMotionEnabled)) {
      undoCapsule = nil
    }
    if let commit = pendingDeletionCommit {
      pendingDeletionCommit = nil
      commit()
    }
  }

  func triggerUndo(matchingID: UUID? = nil) {
    guard matchingID == nil || undoCapsule?.id == matchingID else { return }
    pendingDeletionTask?.cancel()
    pendingDeletionTask = nil
    pendingDeletionCommit = nil
    let action = undoAction
    undoAction = nil
    withAnimation(AppDesign.Motion.resolveExit(reduceMotion: UIAccessibility.isReduceMotionEnabled)) {
      undoCapsule = nil
    }
    action?()
  }
}

// MARK: - Root Host Overlay Modifier (L6 + L7)

struct DialogAPIHostModifier: ViewModifier {
  @ObservedObject var api: DialogAPI
  @Environment(\.appAccentColor) private var appAccentColor
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.rootSafeAreaTop) private var rootSafeAreaTop
  @Environment(\.adaptiveWindow) private var adaptiveWindow

  private var toastTopInset: CGFloat {
    if adaptiveWindow.prefersInlineTitleHeader {
      return adaptiveWindow.safeAreaInsets.top + (adaptiveWindow.usesCompactHeight ? 60 : 80)
    }
    return max(adaptiveWindow.safeAreaInsets.top, rootSafeAreaTop) + 56
  }

  private var confirmationBinding: Binding<Bool> {
    Binding(
      get: { api.confirmation != nil },
      set: { if !$0 { api.confirmation = nil } }
    )
  }

  func body(content: Content) -> some View {
    let _ = appAccentColor
    content
      .alert(
        api.confirmation?.title ?? "",
        isPresented: confirmationBinding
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
      // L6: Keyboard-docked lightweight Word Editor overlay (source-card morph + pull-down gesture dismiss)
      .overlay {
        if let request = api.wordSheet {
          KeyboardDockedWordEditorOverlay(
            request: request,
            onRecessionChanged: { progress, interactive in
              api.updateWordSheetRecession(progress: progress, interactive: interactive)
            },
            onBeginDismiss: {
              api.beginWordSheetDismiss()
            },
            onDismiss: {
              api.beginWordSheetDismiss()
              if api.wordSheet?.id == request.id {
                api.wordSheet = nil
              }
            }
          )
          .id(request.id)
          .zIndex(85)
        }
      }
      // L7: Persistent Top Progress Notification + Stacking Top Toasts (below navigation bar)
      .overlay(alignment: .top) {
        VStack(spacing: 8) {
          if let job = api.progressNotification {
            FloatingProgressNotificationCard(
              job: job,
              onTap: {
                if case .completed = job.phase {
                  api.openProgressResult(id: job.id)
                }
              },
              onClose: {
                if case .running = job.phase, job.canCancel {
                  api.cancelProgress(id: job.id)
                } else {
                  api.dismissProgress(id: job.id)
                }
              }
            )
            .transition(
              reduceMotion
                ? .opacity
                : .asymmetric(
                  insertion: .offset(y: -28).combined(with: .scale(scale: 0.96)).combined(with: .opacity),
                  removal: .offset(y: -12).combined(with: .opacity)
                )
            )
          }

          ForEach(api.toasts) { toast in
            TopLiquidToastPill(toast: toast)
              .id(toast.id)
              .allowsHitTesting(false)
              .transition(
                reduceMotion
                  ? .opacity
                  : .asymmetric(
                    insertion: .offset(y: -12).combined(with: .scale(scale: 0.96)).combined(with: .opacity),
                    removal: .offset(y: -8).combined(with: .opacity)
                  )
              )
          }
        }
        .padding(.top, toastTopInset)
        .padding(.horizontal, 16)
        .animation(
          AppDesign.Motion.resolve(AppDesign.Motion.toastSpring, reduceMotion: reduceMotion),
          value: api.toasts.map(\.id)
        )
        .animation(
          AppDesign.Motion.resolve(AppDesign.Motion.toastSpring, reduceMotion: reduceMotion),
          value: api.progressNotification?.id
        )
        .zIndex(92)
      }
      // L7: Centered Royal-Blue Undo Capsule in lower clearance zone
      .overlay(alignment: .bottom) {
        if let capsule = api.undoCapsule {
          HStack {
            Spacer(minLength: 0)
            CenteredRoyalBlueUndoCapsule(item: capsule) {
              api.triggerUndo(matchingID: capsule.id)
            }
            .id(capsule.id)
            Spacer(minLength: 0)
          }
          .padding(.bottom, 108)
          .padding(.horizontal, 20)
          .allowsHitTesting(true)
          .transition(
            reduceMotion
              ? .opacity
              : .asymmetric(
                insertion: .offset(y: 12).combined(with: .scale(scale: 0.96)).combined(with: .opacity),
                removal: .offset(y: 8).combined(with: .opacity)
              )
          )
          .zIndex(93)
        }
      }
  }
}

// MARK: - L7 Global Floating Progress Notification Card (Morphs In-Place on Completion)

private struct FloatingProgressNotificationCard: View {
  let job: DialogAPI.ProgressNotification
  let onTap: () -> Void
  let onClose: () -> Void

  @State private var indeterminatePhase: CGFloat = -0.35
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var isCompleted: Bool {
    if case .completed = job.phase { return true }
    return false
  }

  private var isFailed: Bool {
    if case .failed = job.phase { return true }
    return false
  }

  var body: some View {
    HStack(spacing: 12) {
      ZStack {
        RoundedRectangle(cornerRadius: 10, style: .continuous)
          .fill(tileBackground)
          .frame(width: 32, height: 32)
        if isCompleted {
          KubaiLineIcon(.check, size: 17, strokeWidth: 2.5)
            .foregroundStyle(.white)
            .transition(.scale(scale: reduceMotion ? 1 : 0.7).combined(with: .opacity))
        } else if isFailed {
          KubaiLineIcon(.alert, size: 17, strokeWidth: 2.1)
            .foregroundStyle(.white)
        } else {
          KubaiLineIcon(job.icon, size: 17, strokeWidth: 1.95)
            .foregroundStyle(AppDesign.accent)
        }
      }
      .animation(AppDesign.Motion.resolve(.easeOut(duration: 0.24), reduceMotion: reduceMotion), value: job.phase)

      VStack(alignment: .leading, spacing: 3) {
        Text(job.title)
          .font(.subheadline.weight(.semibold))
          .foregroundStyle(AppDesign.ink)
          .lineLimit(1)

        Text(job.detail)
          .font(.caption.monospacedDigit())
          .foregroundStyle(isFailed ? AppDesign.danger : AppDesign.inkSecondary)
          .lineLimit(1)

        GeometryReader { proxy in
          ZStack(alignment: .leading) {
            Capsule()
              .fill(AppDesign.accent.opacity(0.12))
            if case .running = job.phase {
              if let fraction = job.fraction {
                Capsule()
                  .fill(AppDesign.accent)
                  .frame(width: max(8, proxy.size.width * min(1, max(0, fraction))))
                  .animation(reduceMotion ? nil : .easeOut(duration: 0.16), value: fraction)
              } else {
                Capsule()
                  .fill(AppDesign.accent.opacity(0.78))
                  .frame(width: proxy.size.width * 0.34)
                  .offset(x: reduceMotion ? 0 : proxy.size.width * indeterminatePhase)
                  .onAppear {
                    guard !reduceMotion else { return }
                    indeterminatePhase = -0.34
                    withAnimation(.easeInOut(duration: 1.05).repeatForever(autoreverses: false)) {
                      indeterminatePhase = 1.0
                    }
                  }
              }
            }
          }
          .clipShape(Capsule())
        }
        .frame(height: 4)
        .padding(.top, 3)
        .opacity({
          if case .running = job.phase { return 1 }
          return 0
        }())
        .accessibilityHidden(!{
          if case .running = job.phase { return true }
          return false
        }())
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      .animation(AppDesign.Motion.resolve(AppDesign.Motion.easeOutDefault, reduceMotion: reduceMotion), value: job.phase)

      Button {
        AppHaptics.selection()
        onClose()
      } label: {
        KubaiLineIcon(.xmark, size: 13, strokeWidth: 2.3)
          .foregroundStyle(AppDesign.inkSecondary)
          .frame(width: 28, height: 28)
          .liquidGlassCircle(interactive: true)
          .frame(width: 40, height: 40)
          .contentShape(Rectangle())
      }
      .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
      .accessibilityLabel(job.canCancel && !isCompleted && !isFailed ? "取消" : "关闭")
    }
    .padding(.leading, 14)
    .padding(.trailing, 8)
    .padding(.vertical, 12)
    .frame(maxWidth: 344)
    .liquidGlassFloatingPanel(cornerRadius: 24, interactive: isCompleted)
    .contentShape(RoundedRectangle(cornerRadius: 24, style: .continuous))
    .onTapGesture {
      if isCompleted {
        AppHaptics.selection()
        onTap()
      }
    }
    .accessibilityElement(children: .contain)
  }

  private var tileBackground: Color {
    if isCompleted { return AppDesign.success }
    if isFailed { return AppDesign.danger }
    return AppDesign.accentSoft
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
      ZStack {
        RoundedRectangle(cornerRadius: 8, style: .continuous)
          .fill(iconColor.opacity(0.14))
          .frame(width: 24, height: 24)
        KubaiLineIcon(iconName, size: 15, strokeWidth: 2.1)
          .foregroundStyle(iconColor)
      }

      Text(toast.message)
        .font(.subheadline.weight(.medium))
        .foregroundStyle(AppDesign.ink)
        .lineLimit(2)
    }
    .padding(.leading, 10)
    .padding(.trailing, 16)
    .frame(minHeight: 40)
    .liquidGlass(in: RoundedRectangle(cornerRadius: 16, style: .continuous), interactive: false)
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
      .contentShape(Capsule())
      .liquidGlassProminent(tint: AppDesign.undoBlue, shape: Capsule())
    }
    .buttonStyle(LiquidGlassPressButtonStyle())
    .accessibilityLabel("\(item.message)，\(item.undoTitle)")
  }
}

// MARK: - L6 Keyboard-Docked Lightweight Word Editor (Zero Layout Jump, Generation-Safe Dismiss)

private struct KeyboardDockedWordEditorOverlay: View {
  let request: DialogAPI.WordSheetRequest
  let onRecessionChanged: (CGFloat, Bool) -> Void
  let onBeginDismiss: () -> Void
  let onDismiss: () -> Void

  @State private var phrase: String
  @State private var saving = false
  @State private var validationError: String?
  @State private var appeared = false
  @State private var contentVisible = false
  @State private var dragOffsetY: CGFloat = 0
  @State private var isDragging = false
  @State private var dismissGeneration = 0
  @State private var dismissTask: Task<Void, Never>?
  @FocusState private var inputFocused: Bool
  @AccessibilityFocusState private var titleFocused: Bool
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  init(
    request: DialogAPI.WordSheetRequest,
    onRecessionChanged: @escaping (CGFloat, Bool) -> Void,
    onBeginDismiss: @escaping () -> Void,
    onDismiss: @escaping () -> Void
  ) {
    self.request = request
    self.onRecessionChanged = onRecessionChanged
    self.onBeginDismiss = onBeginDismiss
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

  private var dragDismissProgress: CGFloat {
    guard dragOffsetY > 0 else { return 0 }
    return min(1.0, dragOffsetY / 220.0)
  }

  var body: some View {
    GeometryReader { proxy in
      let globalFrame = proxy.frame(in: .global)
      let hasSource = !reduceMotion && request.sourceFrame != nil
      let restingCardCenterY = globalFrame.maxY - 120
      let originOffsetY: CGFloat = {
        guard hasSource, let src = request.sourceFrame else { return 28 }
        let clampedY = min(max(src.midY, globalFrame.minY + 96), globalFrame.maxY - 40)
        return clampedY - restingCardCenterY
      }()
      let effectiveRecession: CGFloat = appeared ? max(0, 1.0 - dragDismissProgress) : 0
      let dragScale: CGFloat = reduceMotion ? 1.0 : (1.0 - 0.18 * dragDismissProgress)
      let activeScale: CGFloat = {
        if reduceMotion { return 1.0 }
        if !appeared { return hasSource ? 0.92 : 0.94 }
        return dragScale
      }()
      let activeOffsetY: CGFloat = {
        if reduceMotion { return 0 }
        if !appeared { return originOffsetY }
        return dragOffsetY
      }()

      ZStack(alignment: .bottom) {
        // L5 Scrim: 30% dim synchronized 1:1 with pull-down progress
        Color.black
          .opacity(Double(effectiveRecession) * (colorScheme == .dark ? 0.56 : 0.30))
          .ignoresSafeArea(.all)
          .onTapGesture { dismissCleanly() }
          .animation(
            isDragging
              ? nil
              : AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: appeared ? 0.46 : 0.34), reduceMotion: reduceMotion),
            value: appeared
          )

        VStack(spacing: 12) {
          Capsule()
            .fill(AppDesign.inkTertiary.opacity(0.35))
            .frame(width: 36, height: 4)
            .padding(.top, -4)
            .accessibilityHidden(true)

          LiquidGlassGroup(spacing: 12) {
            HStack {
              LiquidGlassCircleButton(
                icon: .xmark,
                accessibilityLabel: "取消",
                action: { dismissCleanly() }
              )
              .disabled(saving)
              Spacer()
              Text(request.title)
                .font(.headline)
                .foregroundStyle(AppDesign.ink)
                .accessibilityFocused($titleFocused)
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
          }
          .opacity(contentVisible || reduceMotion ? 1 : 0)
          .offset(y: contentVisible || reduceMotion ? 0 : 6)

          VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
              TextField("支持中、英文组合，最多 20 字符", text: $phrase)
                .textFieldStyle(.plain)
                .font(.callout)
                .foregroundStyle(AppDesign.ink)
                .focused($inputFocused)
                .disabled(saving)
                .submitLabel(.done)
                .onSubmit { if canSubmit { submit() } }

              // Dynamic-Type-safe reserved counter slot (Layout 1d/1h) so 9/20 -> 100/20 never nudges the input.
              ZStack(alignment: .trailing) {
                Text("999/20")
                  .font(.caption.monospacedDigit())
                  .hidden()
                  .accessibilityHidden(true)

                Text("\(trimmed.count)/20")
                  .font(.caption.monospacedDigit())
                  .foregroundStyle(trimmed.count > 20 ? AppDesign.danger : AppDesign.inkTertiary)
                  .contentTransition(.numericText())
                  .animation(reduceMotion ? nil : .snappy(duration: 0.16), value: trimmed.count)
              }
            }
            .padding(.horizontal, 18)
            .padding(.vertical, 8)
            .frame(minHeight: 52)
            .background(
              Capsule()
                .fill(AppDesign.surfaceSecondary)
            )
            .overlay(
              Capsule()
                .strokeBorder(
                  (currentError != nil || validationError != nil) ? AppDesign.danger.opacity(0.75) : AppDesign.cardBorder,
                  lineWidth: (currentError != nil || validationError != nil) ? 1.0 : 0.5
                )
            )

            // Fixed reserved message line (Layout 1c) — zero vertical jump when errors appear/clear!
            FieldMessageSlot(error: validationError ?? currentError)
              .padding(.horizontal, 12)
          }

          if request.onToggleEnabled != nil || request.onDelete != nil {
            LiquidGlassGroup(spacing: 10) {
              HStack(spacing: 10) {
                if let onToggle = request.onToggleEnabled, let enabled = request.isEnabled {
                  Button {
                    dismissCleanly(then: onToggle)
                  } label: {
                    HStack(spacing: 6) {
                      KubaiLineIcon(enabled ? .stop : .checkCircle, size: 16, strokeWidth: 1.9)
                      Text(enabled ? "停用词条" : "启用词条")
                        .font(.subheadline.weight(.semibold))
                    }
                    .foregroundStyle(AppDesign.ink)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 8)
                    .frame(minHeight: 44)
                    .contentShape(Capsule())
                    .liquidGlassCapsule(interactive: true)
                  }
                  .buttonStyle(LiquidGlassPressButtonStyle())
                }

                if let onDelete = request.onDelete {
                  Button {
                    dismissCleanly(then: onDelete)
                  } label: {
                    HStack(spacing: 6) {
                      KubaiLineIcon(.trash, size: 16, strokeWidth: 1.9)
                      Text("删除词条")
                        .font(.subheadline.weight(.semibold))
                    }
                    .foregroundStyle(.white)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 8)
                    .frame(minHeight: 44)
                    .contentShape(Capsule())
                    .liquidGlassProminent(tint: AppDesign.danger, shape: Capsule())
                  }
                  .buttonStyle(LiquidGlassPressButtonStyle())
                }
              }
            }
            .disabled(saving)
            .opacity(contentVisible || reduceMotion ? 1 : 0)
            .offset(y: contentVisible || reduceMotion ? 0 : 8)
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 16)
        .padding(.bottom, 16)
        // Strictly opaque panel surface so underlying list text never bleeds through.
        .background(
          RoundedRectangle(cornerRadius: 28, style: .continuous)
            .fill(AppDesign.surface)
        )
        .overlay(
          RoundedRectangle(cornerRadius: 28, style: .continuous)
            .strokeBorder(AppDesign.cardBorder, lineWidth: 0.75)
        )
        .shadow(
          color: Color.black.opacity(colorScheme == .dark ? 0.42 : 0.14),
          radius: 22,
          x: 0,
          y: 8
        )
        .padding(.horizontal, 10)
        .padding(.bottom, 8)
        .opacity(appeared ? 1 : (hasSource ? 0.96 : 0))
        .scaleEffect(activeScale, anchor: .center)
        .offset(y: activeOffsetY)
        .animation(
          isDragging
            ? nil
            : (appeared
              ? AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.48), reduceMotion: reduceMotion)
              : AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.36), reduceMotion: reduceMotion)),
          value: appeared
        )
        .animation(
          isDragging
            ? nil
            : AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.32), reduceMotion: reduceMotion),
          value: dragOffsetY
        )
        .animation(
          contentVisible
            ? (reduceMotion ? AppDesign.Motion.reduceMotionFade : .easeOut(duration: 0.18).delay(0.18))
            : .easeOut(duration: 0.10),
          value: contentVisible
        )
        .gesture(
          DragGesture(minimumDistance: 6)
            .onChanged { value in
              guard !saving else { return }
              // Interrupt any in-flight dismiss immediately so touch input is never locked.
              if !appeared {
                dismissGeneration += 1
                dismissTask?.cancel()
                dismissTask = nil
                appeared = true
                contentVisible = true
              }
              isDragging = true
              let rawY = value.translation.height
              dragOffsetY = rawY >= 0 ? rawY : rawY * 0.16
              onRecessionChanged(max(0, 1.0 - dragDismissProgress), true)
            }
            .onEnded { value in
              isDragging = false
              let shouldDismiss = value.translation.height > 72 || value.predictedEndTranslation.height > 150
              if shouldDismiss {
                dismissCleanly()
              } else {
                withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.32), reduceMotion: reduceMotion)) {
                  dragOffsetY = 0
                }
                onRecessionChanged(1.0, false)
              }
            }
        )
      }
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
    }
    .accessibilityAddTraits(.isModal)
    .accessibilityAction(.escape) {
      dismissCleanly()
    }
    .onAppear {
      dismissGeneration += 1
      dismissTask?.cancel()
      appeared = true
      contentVisible = true
      onRecessionChanged(1.0, false)
      inputFocused = true
      titleFocused = true
    }
    .onDisappear {
      dismissTask?.cancel()
      onRecessionChanged(0, false)
    }
  }

  private func dismissCleanly(then afterDismiss: (@MainActor () -> Void)? = nil) {
    guard !saving else { return }
    dismissGeneration += 1
    let gen = dismissGeneration
    dismissTask?.cancel()
    inputFocused = false
    isDragging = false
    onBeginDismiss()
    contentVisible = false
    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.36), reduceMotion: reduceMotion)) {
      appeared = false
      dragOffsetY = 0
    }
    let exitMs: UInt64 = reduceMotion ? 150 : 340
    dismissTask = Task { @MainActor in
      try? await Task.sleep(nanoseconds: exitMs * 1_000_000)
      guard !Task.isCancelled, dismissGeneration == gen else { return }
      onDismiss()
      afterDismiss?()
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
        validationError = "保存失败，请重试。"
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
