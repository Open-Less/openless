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
    let id: UUID
    let key: String
    let content: AnyView
    let onDismiss: (() -> Void)?
  }

  struct UndoToastState: Identifiable, Equatable {
    let id: UUID
    let message: String
    let actionTitle: String
    /// Commit window; the undo pill draws it as a countdown ring.
    var duration: TimeInterval = 4.5
  }

  struct TopToastState: Identifiable, Equatable {
    let id: UUID
    let message: String
    let isError: Bool
  }

  struct ProgressNotificationState: Identifiable {
    let id: UUID
    let key: String
    let icon: KubaiDuotoneIconName
    var title: String
    var detail: String
    var progress: Double?
    var completed: Bool = false
    var failed: Bool = false
    var canCancel: Bool = false
    var onCancel: (@MainActor () -> Void)? = nil
    var onTap: (@MainActor () -> Void)? = nil
  }

  // MARK: - Published Presentation State

  @Published var activeConfirm: ConfirmState?
  @Published var activePrompt: PromptState?
  @Published var activeMenu: MenuState?
  @Published var activeLiftedContext: LiftedContextState?
  @Published var liftedHiddenCardID: String?
  @Published var activeSheet: SheetState?
  @Published var activeUndoToast: UndoToastState? {
    didSet { if oldValue?.id != activeUndoToast?.id { updateTopOverlayWindowVisibility() } }
  }
  @Published var activeTopToast: TopToastState?
  @Published var activeProgressNotification: ProgressNotificationState?
  @Published private(set) var optimisticDeletedIDs: Set<String> = []

  /// Callback invoked when the user taps Undo so active Peel delete overlays cancel immediately.
  var onUndoRestoredIDs: ((Set<String>) -> Void)?

  /// True while a lifted card context menu is animating out so the original card
  /// remains hidden until the lifted snapshot settles back at `opacity: 1`.
  @Published var liftedDismissing = false

  private var pendingCommitTask: Task<Void, Never>?
  private var pendingCommitToken: UUID?
  private var pendingCommitWork: (@MainActor () async -> Bool)?
  private var pendingUndoRollback: (@MainActor () -> Void)?
  private var pendingToastID: UUID?
  private var topToastTask: Task<Void, Never>?
  private var progressShowTask: Task<Void, Never>?
  private var progressDismissTask: Task<Void, Never>?
  private var optimisticDeletedByToken: [UUID: Set<String>] = [:]
  private var commitTail: Task<Void, Never>?
  private var retainedSheetCallbacks: [UUID: () -> Void] = [:]
  private var lastPresentedSheetID: UUID?
  private var postSheetAction: (@MainActor () -> Void)?
  private var overlayWindowHost: TopOverlayWindowHost?
  private weak var overlayPreferences: InterfacePreferences?

  private init() {}

  /// Attaches a dedicated topmost passthrough `UIWindow` (`windowLevel = .alert + 10`) so
  /// warnings, confirmation toasts, progress cards, and prompts always render above `.sheet`
  /// modals, pushed detail views, navigation bars, and the floating dock.
  func attachTopOverlayWindow(preferences: InterfacePreferences) {
    overlayPreferences = preferences
    if overlayWindowHost == nil {
      overlayWindowHost = TopOverlayWindowHost(dialogAPI: self, preferences: preferences)
    }
    overlayWindowHost?.attachIfNeeded()
    updateTopOverlayWindowVisibility()
  }

  private func updateTopOverlayWindowVisibility() {
    let hasPrompt = activePrompt != nil
    let hasProgress = activeProgressNotification != nil
    let hasToast = activeTopToast != nil
    let hasUndo = activeUndoToast != nil
    let hasTopOverlay = hasPrompt || hasProgress || hasToast || hasUndo
    if hasTopOverlay {
      overlayWindowHost?.attachIfNeeded()
    }
    overlayWindowHost?.update(
      visible: hasTopOverlay, interactivePrompt: hasPrompt, interactiveProgress: hasProgress, interactiveUndo: hasUndo)
  }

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
    updateTopOverlayWindowVisibility()
  }

  func dismissPrompt(id: UUID? = nil) {
    if let id, activePrompt?.id != id { return }
    activePrompt = nil
    updateTopOverlayWindowVisibility()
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
    let delay: UInt64 = reduceMotion
      ? UInt64(ProductMotion.durationReduced * 1_000_000_000)
      : UInt64(ProductMotion.durationMdOut * 1_000_000_000)
    Task { @MainActor [weak self] in
      try? await Task.sleep(nanoseconds: delay)
      guard let self, self.activeLiftedContext?.id == targetID else { return }
      self.activeLiftedContext = nil
      self.liftedHiddenCardID = nil
      self.liftedDismissing = false
    }
  }

  // MARK: - Sheet API

  @discardableResult
  func sheet<Content: View>(
    _ key: String,
    id: UUID = UUID(),
    onDismiss: (() -> Void)? = nil,
    @ViewBuilder content: () -> Content
  ) -> UUID {
    dismissOverlays()
    let state = SheetState(id: id, key: key, content: AnyView(content()), onDismiss: onDismiss)
    if let onDismiss { retainedSheetCallbacks[state.id] = onDismiss }
    lastPresentedSheetID = state.id
    activeSheet = state
    return state.id
  }

  func dismissSheet(expectedID: UUID? = nil) {
    if let expectedID, activeSheet?.id != expectedID { return }
    let id = activeSheet?.id ?? lastPresentedSheetID
    activeSheet = nil
    handleSheetDismissed(id: id)
  }

  /// Dismisses the active sheet and runs `action` once SwiftUI finishes dismissal,
  /// avoiding root alert presentation conflicts while a sheet is still presented.
  func dismissSheetAndThen(expectedID: UUID? = nil, _ action: @escaping @MainActor () -> Void) {
    if let expectedID, activeSheet?.id != expectedID { return }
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
    activeUndoToast = UndoToastState(id: token, message: message, actionTitle: actionTitle, duration: duration)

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
    // Cancel pending commit & restore optimistically deleted items immediately,
    // while keeping the pill mounted for ~170ms so the Kubai undo icon plays visibly (P2-3).
    pendingCommitTask = nil
    pendingCommitToken = nil
    pendingCommitWork = nil
    pendingUndoRollback = nil
    if let token {
      let restored = optimisticDeletedByToken.removeValue(forKey: token) ?? []
      recomputeOptimisticIDs()
      if !restored.isEmpty {
        onUndoRestoredIDs?(restored)
      }
    }
    rollback?()
    let exitingToastID = activeUndoToast?.id
    Task { @MainActor [weak self] in
      try? await Task.sleep(nanoseconds: 170_000_000)
      guard let self, self.activeUndoToast?.id == exitingToastID else { return }
      self.activeUndoToast = nil
      if self.pendingToastID == exitingToastID { self.pendingToastID = nil }
    }
  }

  /// Compact top-center confirmation/warning toast (3s default, always topmost above all sheets & views).
  func showTransientNotice(_ message: String, isError: Bool = false, duration: TimeInterval = 3.0) {
    let token = UUID()
    topToastTask?.cancel()
    activeTopToast = TopToastState(id: token, message: message, isError: isError)
    updateTopOverlayWindowVisibility()
    UIAccessibility.post(notification: .announcement, argument: message)
    topToastTask = Task { @MainActor [weak self] in
      do { try await Task.sleep(nanoseconds: UInt64(duration * 1_000_000_000)) } catch { return }
      guard let self, self.activeTopToast?.id == token else { return }
      self.activeTopToast = nil
      self.updateTopOverlayWindowVisibility()
    }
  }

  // MARK: - Top-Right Floating Progress Notification API (Long / Countable Jobs)

  @discardableResult
  func beginProgressNotification(
    _ key: String,
    icon: KubaiDuotoneIconName,
    title: String,
    detail: String,
    progress: Double? = nil,
    delayMs: UInt64 = 300,
    onCancel: (@MainActor () -> Void)? = nil
  ) -> UUID {
    let id = UUID()
    progressShowTask?.cancel()
    progressDismissTask?.cancel()
    let initial = ProgressNotificationState(
      id: id,
      key: key,
      icon: icon,
      title: title,
      detail: detail,
      progress: progress,
      completed: false,
      failed: false,
      canCancel: onCancel != nil,
      onCancel: onCancel,
      onTap: nil
    )
    if delayMs == 0 {
      activeProgressNotification = initial
      updateTopOverlayWindowVisibility()
    } else {
      progressShowTask = Task { @MainActor [weak self] in
        do { try await Task.sleep(nanoseconds: delayMs * 1_000_000) } catch { return }
        guard let self else { return }
        self.activeProgressNotification = initial
        self.updateTopOverlayWindowVisibility()
      }
    }
    return id
  }

  func updateProgressNotification(id: UUID, title: String? = nil, detail: String, progress: Double?) {
    guard var current = activeProgressNotification, current.id == id else { return }
    if let title { current.title = title }
    current.detail = detail
    current.progress = progress
    activeProgressNotification = current
    updateTopOverlayWindowVisibility()
  }

  func completeProgressNotification(
    id: UUID,
    title: String,
    detail: String,
    failed: Bool = false,
    onTap: (@MainActor () -> Void)? = nil
  ) {
    progressShowTask?.cancel()
    guard var current = activeProgressNotification, current.id == id else {
      if failed {
        showTransientNotice(title, isError: true)
      } else {
        showTransientNotice(title)
      }
      return
    }
    current.title = title
    current.detail = detail
    current.progress = failed ? nil : 1.0
    current.completed = !failed
    current.failed = failed
    current.canCancel = false
    current.onCancel = nil
    current.onTap = onTap
    activeProgressNotification = current
    updateTopOverlayWindowVisibility()
    UIAccessibility.post(notification: .announcement, argument: "\(title) \(detail)")
    // A finished card must never stay pinned over the page: auto-dismiss it.
    progressDismissTask?.cancel()
    let delay: UInt64 = failed ? 4_000_000_000 : 2_200_000_000
    progressDismissTask = Task { @MainActor [weak self] in
      do { try await Task.sleep(nanoseconds: delay) } catch { return }
      self?.dismissProgressNotification(id: id)
    }
  }

  /// Window-space frame of the visible progress card; only this rect intercepts touches.
  func reportProgressCardFrame(_ frame: CGRect) {
    overlayWindowHost?.setProgressCardFrame(frame)
  }

  /// Window-space frame of the undo toast; only this rect intercepts touches.
  func reportUndoToastFrame(_ frame: CGRect) {
    overlayWindowHost?.setUndoToastFrame(frame)
  }

  func dismissProgressNotification(id: UUID? = nil) {
    if let id, activeProgressNotification?.id != id {
      // Still pending its show delay: cancel it so a stale card never appears later.
      if activeProgressNotification == nil { progressShowTask?.cancel() }
      return
    }
    progressShowTask?.cancel()
    progressDismissTask?.cancel()
    activeProgressNotification = nil
    updateTopOverlayWindowVisibility()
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
        self.showTransientNotice("操作未完成，请稍后重试。", isError: true)
      }
    }
    commitTail = nextTask
  }

  func isOptimisticallyDeleted(_ id: String) -> Bool {
    optimisticDeletedIDs.contains(id)
  }

  /// Marks an item as optimistically hidden after its Peel exit completes while preserving Undo ownership.
  func markOptimisticallyDeleted(_ id: String) {
    if let token = pendingCommitToken {
      optimisticDeletedByToken[token, default: []].insert(id)
      recomputeOptimisticIDs()
    }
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

// MARK: - Top-Most Passthrough Overlay Window (Always Above Sheets, Modals & Dock)

@MainActor
private final class PassthroughOverlayWindow: UIWindow {
  var capturesFullScreen = false
  var capturesTopProgress = false
  var capturesUndo = false
  var progressCardFrame: CGRect = .null
  var undoToastFrame: CGRect = .null

  override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
    if !capturesFullScreen {
      // Only the cards themselves take touches; everything around them passes through.
      let onProgress = capturesTopProgress && !progressCardFrame.isNull
        && progressCardFrame.insetBy(dx: -4, dy: -4).contains(point)
      let onUndo = capturesUndo && !undoToastFrame.isNull
        && undoToastFrame.insetBy(dx: -4, dy: -4).contains(point)
      guard onProgress || onUndo else { return nil }
    }
    guard let hit = super.hitTest(point, with: event) else { return nil }
    if !capturesFullScreen && (hit === self || hit === rootViewController?.view) {
      return nil
    }
    return hit
  }
}

@MainActor
private final class TopOverlayWindowHost {
  private weak var dialogAPI: DialogAPI?
  private weak var preferences: InterfacePreferences?
  private var window: PassthroughOverlayWindow?

  init(dialogAPI: DialogAPI, preferences: InterfacePreferences) {
    self.dialogAPI = dialogAPI
    self.preferences = preferences
  }

  func attachIfNeeded() {
    guard let dialogAPI, let preferences else { return }
    let activeScene = UIApplication.shared.connectedScenes
      .compactMap { $0 as? UIWindowScene }
      .first { $0.activationState == .foregroundActive || $0.activationState == .foregroundInactive }
      ?? UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first
    guard let scene = activeScene else { return }

    if let existing = window {
      if existing.windowScene !== scene {
        existing.windowScene = scene
      }
      return
    }

    let overlayWindow = PassthroughOverlayWindow(windowScene: scene)
    overlayWindow.windowLevel = .alert + 10
    overlayWindow.backgroundColor = .clear
    overlayWindow.isOpaque = false
    overlayWindow.isHidden = true

    let hosting = UIHostingController(
      rootView: TopMostDialogOverlayView(dialogAPI: dialogAPI, preferences: preferences)
    )
    hosting.view.backgroundColor = .clear
    hosting.view.isOpaque = false
    overlayWindow.rootViewController = hosting
    self.window = overlayWindow
  }

  func update(visible: Bool, interactivePrompt: Bool, interactiveProgress: Bool, interactiveUndo: Bool) {
    guard let window else { return }
    window.capturesFullScreen = interactivePrompt
    window.capturesTopProgress = interactiveProgress
    window.capturesUndo = interactiveUndo
    if !interactiveProgress { window.progressCardFrame = .null }
    // The undo pill's real frame comes from SwiftUI's GeometryReader, which only reports
    // after a layout pass that starts on the *next* run-loop tick — after this call has
    // already made the window visible and interactive. Give it an immediate, generous top
    // band to hit-test against instead, so the very first tap never lands in that gap.
    if interactiveUndo {
      if window.undoToastFrame.isNull {
        window.undoToastFrame = CGRect(x: 0, y: 0, width: window.bounds.width, height: 140)
      }
    } else {
      window.undoToastFrame = .null
    }
    window.isUserInteractionEnabled = interactivePrompt || interactiveProgress || interactiveUndo
    window.isHidden = !visible
  }

  func setProgressCardFrame(_ frame: CGRect) {
    window?.progressCardFrame = frame
  }

  func setUndoToastFrame(_ frame: CGRect) {
    window?.undoToastFrame = frame
  }
}

private struct TopMostDialogOverlayView: View {
  @ObservedObject var dialogAPI: DialogAPI
  @ObservedObject var preferences: InterfacePreferences
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    ZStack {
      if let prompt = dialogAPI.activePrompt {
        DialogPromptOverlay(prompt: prompt) { id in
          dialogAPI.dismissPrompt(id: id)
        }
        .id(prompt.id)
        .zIndex(10)
      }

      VStack(spacing: 8) {
        if let undo = dialogAPI.activeUndoToast {
          LiquidGlassUndoBar(state: undo) {
            dialogAPI.triggerUndo()
          }
          .background {
            GeometryReader { geo in
              Color.clear
                .onAppear { dialogAPI.reportUndoToastFrame(geo.frame(in: .global)) }
                .onChange(of: geo.frame(in: .global)) { dialogAPI.reportUndoToastFrame($0) }
            }
          }
          .padding(.horizontal, AppDesign.Space.page)
          .transition(reduceMotion ? .opacity : .move(edge: .top).combined(with: .opacity))
        }
        if let toast = dialogAPI.activeTopToast {
          TopConfirmationToastView(state: toast)
            .id(toast.id)
            .allowsHitTesting(false)
            .padding(.horizontal, AppDesign.Space.page)
            .transition(reduceMotion ? .opacity : .move(edge: .top).combined(with: .opacity))
        }
        if let progress = dialogAPI.activeProgressNotification {
          HStack {
            Spacer(minLength: 0)
            FloatingProgressNotificationCard(state: progress) {
              dialogAPI.dismissProgressNotification(id: progress.id)
            }
            .background {
              GeometryReader { geo in
                Color.clear
                  .onAppear { dialogAPI.reportProgressCardFrame(geo.frame(in: .global)) }
                  .onChange(of: geo.frame(in: .global)) { dialogAPI.reportProgressCardFrame($0) }
              }
            }
            .id(progress.id)
          }
          .padding(.horizontal, AppDesign.Space.page)
          .transition(
            reduceMotion
              ? .opacity
              : .move(edge: .top).combined(with: .scale(scale: 0.96)).combined(with: .opacity)
          )
        }
        Spacer(minLength: 0)
      }
      .padding(.top, 8)
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
      .animation(
        ProductMotion.resolve(dialogAPI.activeTopToast != nil ? ProductMotion.enter : ProductMotion.exit, reduce: reduceMotion),
        value: dialogAPI.activeTopToast
      )
      .animation(
        ProductMotion.resolve(dialogAPI.activeUndoToast != nil ? ProductMotion.enter : ProductMotion.exit, reduce: reduceMotion),
        value: dialogAPI.activeUndoToast
      )
      .animation(
        ProductMotion.resolve(dialogAPI.activeProgressNotification != nil ? ProductMotion.enterPanel : ProductMotion.exitPanel, reduce: reduceMotion),
        value: dialogAPI.activeProgressNotification?.id
      )
      .zIndex(20)
    }
    .environmentObject(preferences)
    .environment(\.locale, preferences.locale)
    .preferredColorScheme(preferences.colorScheme)
    .tint(AppDesign.accent)
  }
}
