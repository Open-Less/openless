import Combine
import SwiftUI
import UIKit

/// Unified programmatic API for all modal/dialog UI (Alert, Confirm, Prompt,
/// Sheet, Corner-Origin Menu, Lifted Context Menu and Liquid Glass Undo Bar).
/// Eliminates scattered `isPresented` state flags across screens.
@MainActor
final class DialogAPI: ObservableObject {
  static let shared = DialogAPI()

  // MARK: - Models

  struct ConfirmState: Identifiable {
    let id: UUID
    let key: String
    let title: String
    let message: String
    let confirmTitle: String
    let cancelTitle: String
    let destructive: Bool
    let resolve: (Bool) -> Void
  }

  struct PromptState: Identifiable {
    let id = UUID()
    let key: String
    let title: String
    let placeholder: String
    let initialText: String
    let confirmTitle: String
    let cancelTitle: String
    let validate: (String) -> String?
    let onSubmit: (String) async -> String?
  }

  struct MenuItem: Identifiable {
    let id = UUID()
    let title: String
    let icon: KubaiIconName?
    let selected: Bool
    let destructive: Bool
    let disabled: Bool
    let dividerBefore: Bool
    let action: () -> Void

    init(
      title: String,
      icon: KubaiIconName? = nil,
      selected: Bool = false,
      destructive: Bool = false,
      disabled: Bool = false,
      dividerBefore: Bool = false,
      action: @escaping () -> Void
    ) {
      self.title = title
      self.icon = icon
      self.selected = selected
      self.destructive = destructive
      self.disabled = disabled
      self.dividerBefore = dividerBefore
      self.action = action
    }
  }

  enum MenuOrigin {
    case topTrailing, topLeading, bottomTrailing, bottomLeading, center
  }

  struct MenuState: Identifiable {
    let id = UUID()
    let key: String
    let anchor: CGRect
    let origin: MenuOrigin
    let width: CGFloat
    let items: [MenuItem]
  }

  struct LiftedContextState: Identifiable {
    let id = UUID()
    let key: String
    let cardID: String
    let sourceRect: CGRect
    let cardView: AnyView
    let items: [MenuItem]
  }

  struct SheetState: Identifiable {
    let id = UUID()
    let key: String
    let content: AnyView
    let onDismiss: (() -> Void)?
  }

  struct UndoToastState: Identifiable, Equatable {
    let id: UUID
    let message: String
    let actionTitle: String
  }

  // MARK: - Published Presentation State

  @Published var activeConfirm: ConfirmState?
  @Published var activePrompt: PromptState?
  @Published var activeMenu: MenuState?
  @Published var activeLiftedContext: LiftedContextState?
  @Published var liftedHiddenCardID: String?
  @Published var activeSheet: SheetState?
  @Published var activeUndoToast: UndoToastState?
  @Published private(set) var optimisticDeletedIDs: Set<String> = []

  /// True while a lifted card context menu is animating out so the original card
  /// remains hidden until the lifted snapshot settles back at `opacity: 1`.
  @Published var liftedDismissing = false

  private var pendingCommitTask: Task<Void, Never>?
  private var pendingCommitToken: UUID?
  private var pendingCommitWork: (@MainActor () async -> Bool)?
  private var pendingUndoRollback: (@MainActor () -> Void)?
  private var pendingToastID: UUID?
  private var optimisticDeletedByToken: [UUID: Set<String>] = [:]
  private var commitTail: Task<Void, Never>?
  private var retainedSheetCallbacks: [UUID: () -> Void] = [:]
  private var lastPresentedSheetID: UUID?
  private var postSheetAction: (@MainActor () -> Void)?

  private init() {}

  // MARK: - Confirm / Alert API

  func confirm(
    _ key: String,
    title: String,
    message: String = "",
    confirmTitle: String,
    cancelTitle: String = "取消",
    destructive: Bool = false
  ) async -> Bool {
    if let previous = activeConfirm {
      activeConfirm = nil
      previous.resolve(false)
    }
    let requestID = UUID()
    return await withTaskCancellationHandler {
      await withCheckedContinuation { continuation in
        if Task.isCancelled {
          continuation.resume(returning: false)
          return
        }
        var resumed = false
        let finish: (Bool) -> Void = { accepted in
          guard !resumed else { return }
          resumed = true
          continuation.resume(returning: accepted)
        }
        activeConfirm = ConfirmState(
          id: requestID,
          key: key,
          title: title,
          message: message,
          confirmTitle: confirmTitle,
          cancelTitle: cancelTitle,
          destructive: destructive,
          resolve: finish
        )
      }
    } onCancel: {
      Task { @MainActor [weak self] in
        self?.resolveConfirm(id: requestID, accepted: false)
      }
    }
  }

  func resolveConfirm(id: UUID? = nil, accepted: Bool) {
    guard let current = activeConfirm else { return }
    if let id, current.id != id { return }
    activeConfirm = nil
    current.resolve(accepted)
  }

  func cancelAllConfirmations() {
    resolveConfirm(accepted: false)
  }

  // MARK: - Prompt API

  func prompt(
    _ key: String,
    title: String,
    placeholder: String,
    initialText: String = "",
    confirmTitle: String = "添加",
    cancelTitle: String = "取消",
    validate: @escaping (String) -> String? = { _ in nil },
    onSubmit: @escaping (String) async -> String?
  ) {
    dismissOverlays()
    activePrompt = PromptState(
      key: key,
      title: title,
      placeholder: placeholder,
      initialText: initialText,
      confirmTitle: confirmTitle,
      cancelTitle: cancelTitle,
      validate: validate,
      onSubmit: onSubmit
    )
  }

  func dismissPrompt(id: UUID? = nil) {
    if let id, activePrompt?.id != id { return }
    activePrompt = nil
  }

  // MARK: - Corner-Origin Morph Menu API

  func menu(
    _ key: String,
    anchor: CGRect,
    origin: MenuOrigin = .topTrailing,
    width: CGFloat = 224,
    items: [MenuItem]
  ) {
    activeLiftedContext = nil
    liftedHiddenCardID = nil
    liftedDismissing = false
    activeMenu = MenuState(key: key, anchor: anchor, origin: origin, width: width, items: items)
  }

  func dismissMenu(id: UUID? = nil) {
    if let id, activeMenu?.id != id { return }
    activeMenu = nil
  }

  // MARK: - Mid-Layer Lifted Card Context Menu API

  func presentLiftedContext<Card: View>(
    _ key: String,
    cardID: String,
    sourceRect: CGRect,
    items: [MenuItem],
    @ViewBuilder card: () -> Card
  ) {
    activeMenu = nil
    liftedDismissing = false
    liftedHiddenCardID = cardID
    activeLiftedContext = LiftedContextState(
      key: key,
      cardID: cardID,
      sourceRect: sourceRect,
      cardView: AnyView(card()),
      items: items
    )
  }

  func dismissLiftedContext(id: UUID? = nil, reduceMotion: Bool = false) {
    guard let current = activeLiftedContext else { return }
    let targetID = id ?? current.id
    guard current.id == targetID, !liftedDismissing else { return }
    liftedDismissing = true
    let delay: UInt64 = reduceMotion ? 120_000_000 : 240_000_000
    Task { @MainActor [weak self] in
      try? await Task.sleep(nanoseconds: delay)
      guard let self, self.activeLiftedContext?.id == targetID else { return }
      self.activeLiftedContext = nil
      self.liftedHiddenCardID = nil
      self.liftedDismissing = false
    }
  }

  // MARK: - Sheet API

  func sheet<Content: View>(
    _ key: String,
    onDismiss: (() -> Void)? = nil,
    @ViewBuilder content: () -> Content
  ) {
    dismissOverlays()
    let state = SheetState(key: key, content: AnyView(content()), onDismiss: onDismiss)
    if let onDismiss { retainedSheetCallbacks[state.id] = onDismiss }
    lastPresentedSheetID = state.id
    activeSheet = state
  }

  func dismissSheet() {
    let id = activeSheet?.id ?? lastPresentedSheetID
    activeSheet = nil
    handleSheetDismissed(id: id)
  }

  /// Dismisses the active sheet and runs `action` once SwiftUI finishes dismissal,
  /// avoiding root alert presentation conflicts while a sheet is still presented.
  func dismissSheetAndThen(_ action: @escaping @MainActor () -> Void) {
    if activeSheet == nil && lastPresentedSheetID == nil {
      action()
      return
    }
    postSheetAction = action
    activeSheet = nil
  }

  func handleSheetDismissed(id: UUID? = nil) {
    let resolvedID = id ?? lastPresentedSheetID
    if lastPresentedSheetID == resolvedID { lastPresentedSheetID = nil }
    if let resolvedID, let callback = retainedSheetCallbacks.removeValue(forKey: resolvedID) {
      callback()
    }
    if activeSheet == nil, let action = postSheetAction {
      postSheetAction = nil
      action()
    }
  }

  // MARK: - Deferred Destructive Commit + Liquid Glass Undo Toast

  /// Optimistically removes `ids` immediately so departure animations do not
  /// block user interaction, shows a Liquid Glass undo bar, and commits the
  /// authoritative Core deletion via a serialized background-protected queue
  /// when the window expires, another deletion starts, or the app leaves foreground.
  func scheduleUndoableDeletion(
    ids: [String],
    message: String,
    actionTitle: String = "撤销",
    duration: TimeInterval = 4.5,
    onRollback: (@MainActor () -> Void)? = nil,
    commit: @escaping @MainActor () async -> Bool
  ) {
    flushPendingDeletionImmediately()

    let token = UUID()
    let idSet = Set(ids)
    optimisticDeletedByToken[token] = idSet
    recomputeOptimisticIDs()

    pendingToastID = token
    pendingCommitToken = token
    pendingCommitWork = commit
    pendingUndoRollback = onRollback
    activeUndoToast = UndoToastState(id: token, message: message, actionTitle: actionTitle)

    pendingCommitTask = Task { @MainActor [weak self] in
      do {
        try await Task.sleep(nanoseconds: UInt64(duration * 1_000_000_000))
      } catch {
        return
      }
      guard let self, self.pendingToastID == token else { return }
      self.enqueuePendingCommit(expectedToken: token)
    }
  }

  func triggerUndo() {
    pendingCommitTask?.cancel()
    let token = pendingCommitToken
    let rollback = pendingUndoRollback
    clearPendingUndoState()
    if let token {
      optimisticDeletedByToken.removeValue(forKey: token)
      recomputeOptimisticIDs()
    }
    rollback?()
  }

  func showTransientNotice(_ message: String, duration: TimeInterval = 2.0) {
    guard pendingCommitWork == nil else { return }
    let token = UUID()
    pendingToastID = token
    activeUndoToast = UndoToastState(id: token, message: message, actionTitle: "")
    pendingCommitTask?.cancel()
    pendingCommitTask = Task { @MainActor [weak self] in
      do { try await Task.sleep(nanoseconds: UInt64(duration * 1_000_000_000)) } catch { return }
      guard let self, self.pendingToastID == token else { return }
      self.activeUndoToast = nil
      self.pendingToastID = nil
    }
  }

  /// Ensures deferred deletions never drop when switching actions or backgrounding.
  func flushPendingDeletionImmediately() {
    pendingCommitTask?.cancel()
    pendingCommitTask = nil
    guard let token = pendingCommitToken, pendingCommitWork != nil else {
      activeUndoToast = nil
      pendingToastID = nil
      return
    }
    enqueuePendingCommit(expectedToken: token)
  }

  private func enqueuePendingCommit(expectedToken: UUID) {
    guard pendingCommitToken == expectedToken, let work = pendingCommitWork else { return }
    let rollback = pendingUndoRollback
    clearPendingUndoState()

    let previous = commitTail
    let nextTask = Task { @MainActor [weak self] in
      var bgTask: UIBackgroundTaskIdentifier = .invalid
      bgTask = UIApplication.shared.beginBackgroundTask(withName: "FlushPendingDeletion") {
        if bgTask != .invalid {
          UIApplication.shared.endBackgroundTask(bgTask)
          bgTask = .invalid
        }
      }
      defer {
        if bgTask != .invalid {
          UIApplication.shared.endBackgroundTask(bgTask)
          bgTask = .invalid
        }
      }
      if let previous { await previous.value }
      let ok = await work()
      guard let self else { return }
      self.optimisticDeletedByToken.removeValue(forKey: expectedToken)
      self.recomputeOptimisticIDs()
      if !ok {
        rollback?()
        self.showTransientNotice("操作未完成，请稍后重试。")
      }
    }
    commitTail = nextTask
  }

  func isOptimisticallyDeleted(_ id: String) -> Bool {
    optimisticDeletedIDs.contains(id)
  }

  func dismissOverlays() {
    activeMenu = nil
    if activeLiftedContext != nil {
      activeLiftedContext = nil
      liftedHiddenCardID = nil
      liftedDismissing = false
    }
  }

  private func recomputeOptimisticIDs() {
    var union: Set<String> = []
    for set in optimisticDeletedByToken.values { union.formUnion(set) }
    optimisticDeletedIDs = union
  }

  private func clearPendingUndoState() {
    pendingCommitTask = nil
    pendingCommitToken = nil
    pendingCommitWork = nil
    pendingUndoRollback = nil
    pendingToastID = nil
    activeUndoToast = nil
  }
}
