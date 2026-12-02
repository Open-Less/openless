import Combine
import SwiftUI
import UIKit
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

  // MARK: - Unified Origin-Morph Secondary Menu

  struct OriginMenuItem: Identifiable {
    let id = UUID()
    let title: LocalizedStringKey
    var glyph: KubaiGlyph? = nil
    var isSelected: Bool = false
    var role: ButtonRole? = nil
    var isDividerBefore: Bool = false
    var accessibilityIdentifier: String? = nil
    let perform: @MainActor () -> Void
  }

  struct OriginMenuRequest: Identifiable, Equatable {
    let id: UUID
    let anchorID: String
    let anchorRect: CGRect?
    let width: CGFloat
    let items: [OriginMenuItem]

    static func == (lhs: Self, rhs: Self) -> Bool {
      lhs.id == rhs.id
    }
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
  @Published var originMenu: OriginMenuRequest?
  @Published var importingStyleArchive = false
  @Published private(set) var toast: ToastItem?

  private var originAnchors: [String: CGRect] = [:]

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

  func updateOriginAnchor(_ id: String, rect: CGRect) {
    guard rect.width > 1, rect.height > 1 else { return }
    originAnchors[id] = rect
  }

  func presentOriginMenu(anchorID: String, width: CGFloat = 212, items: [OriginMenuItem]) {
    if originMenu?.anchorID == anchorID {
      dismissOriginMenu()
      return
    }
    originMenu = OriginMenuRequest(
      id: UUID(),
      anchorID: anchorID,
      anchorRect: originAnchors[anchorID],
      width: width,
      items: items
    )
  }

  func dismissOriginMenu() {
    originMenu = nil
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
      .accessibilityHidden(api.wordSheet != nil || api.originMenu != nil)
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
      .overlay {
        OriginMenuOverlay(request: api.originMenu) {
          api.dismissOriginMenu()
        }
        .allowsHitTesting(api.originMenu != nil)
        .zIndex(75)
      }
      .overlay {
        WordEditorOverlay(request: api.wordSheet) {
          api.wordSheet = nil
        }
        .allowsHitTesting(api.wordSheet != nil)
        .zIndex(80)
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

// MARK: - Unified Geometric Morph Container for All Expanding Menus

/// Interpolates a single continuous RoundedRectangle path from the trigger geometry
/// `(collapsedRect, startRadius)` to `(expandedRect, endRadius)` so background,
/// border, and clipped menu rows expand together without translucent bleed or gaps.
nonisolated struct MorphingMenuRectShape: InsettableShape {
  var progress: CGFloat
  let collapsedRect: CGRect
  let expandedRect: CGRect
  let startRadius: CGFloat
  let endRadius: CGFloat
  var insetAmount: CGFloat = 0

  var animatableData: CGFloat {
    get { progress }
    set { progress = newValue }
  }

  func inset(by amount: CGFloat) -> MorphingMenuRectShape {
    var copy = self
    copy.insetAmount += amount
    return copy
  }

  func path(in _: CGRect) -> Path {
    let t = max(0, min(1, progress))
    let x = collapsedRect.minX + (expandedRect.minX - collapsedRect.minX) * t
    let y = collapsedRect.minY + (expandedRect.minY - collapsedRect.minY) * t
    let w = max(1, collapsedRect.width + (expandedRect.width - collapsedRect.width) * t)
    let h = max(1, collapsedRect.height + (expandedRect.height - collapsedRect.height) * t)
    let rect = CGRect(x: x, y: y, width: w, height: h).insetBy(dx: insetAmount, dy: insetAmount)
    let rawRadius = max(0, startRadius + (endRadius - startRadius) * t - insetAmount)
    let clampedRadius = min(rawRadius, min(max(1, rect.width), max(1, rect.height)) * 0.5)
    return RoundedRectangle(cornerRadius: max(0, clampedRadius), style: .continuous)
      .path(in: rect)
  }
}

private struct MorphMenuOpacityFade: ViewModifier, Animatable {
  var progress: CGFloat
  var reduceMotion: Bool

  var animatableData: CGFloat {
    get { progress }
    set { progress = newValue }
  }

  func body(content: Content) -> some View {
    let p = max(0, min(1, progress))
    let opacity = reduceMotion ? Double(p) : Double(min(1, max(0, (p - 0.14) / 0.52)))
    content.opacity(opacity)
  }
}

/// Shared menu container whose surface fill, blur material, border, and clipped content
/// morph inside one geometric shape across opening, mid-frames, closing, and rapid re-taps.
struct MorphingMenuSurface<Content: View>: View {
  let progress: CGFloat
  let collapsedRect: CGRect
  let expandedRect: CGRect
  var startRadius: CGFloat = 22
  var endRadius: CGFloat = 26
  var reduceMotion: Bool
  @ViewBuilder let content: () -> Content

  @Environment(\.colorScheme) private var colorScheme

  private var shape: MorphingMenuRectShape {
    MorphingMenuRectShape(
      progress: reduceMotion ? 1 : progress,
      collapsedRect: collapsedRect,
      expandedRect: expandedRect,
      startRadius: startRadius,
      endRadius: endRadius
    )
  }

  private var opaqueBacking: Color {
    colorScheme == .dark
      ? Color(red: 36 / 255, green: 36 / 255, blue: 40 / 255)
      : Color(red: 250 / 255, green: 252 / 255, blue: 255 / 255).opacity(0.96)
  }

  var body: some View {
    let effectiveProgress = reduceMotion ? 1 : max(0, min(1, progress))
    let contentScale = reduceMotion ? 1.0 : (0.94 + 0.06 * effectiveProgress)

    ZStack(alignment: .topLeading) {
      if colorScheme == .dark {
        shape.fill(opaqueBacking)
      } else {
        shape.fill(opaqueBacking)
        shape.fill(.ultraThinMaterial)
      }

      content()
        .frame(width: expandedRect.width, height: expandedRect.height, alignment: .topLeading)
        .scaleEffect(contentScale, anchor: .topTrailing)
        .modifier(MorphMenuOpacityFade(progress: progress, reduceMotion: reduceMotion))
        .offset(x: expandedRect.minX, y: expandedRect.minY)
    }
    .clipShape(shape)
    .overlay(
      shape.strokeBorder(
        colorScheme == .dark ? Color.white.opacity(0.14) : Color(red: 15 / 255, green: 23 / 255, blue: 42 / 255).opacity(0.08),
        lineWidth: 0.75
      )
    )
    .shadow(
      color: Color.black.opacity((colorScheme == .dark ? 0.36 : 0.12) * Double(effectiveProgress)),
      radius: 18,
      y: 8
    )
    .opacity(reduceMotion ? Double(progress) : 1)
  }
}

private struct OriginMenuAnchorModifier: ViewModifier {
  let id: String
  @ObservedObject var dialogAPI: DialogAPI

  func body(content: Content) -> some View {
    content.background(
      GeometryReader { geo in
        let frame = geo.frame(in: .global)
        Color.clear
          .onAppear { dialogAPI.updateOriginAnchor(id, rect: frame) }
          .onChange(of: frame) { updated in
            dialogAPI.updateOriginAnchor(id, rect: updated)
          }
      }
    )
  }
}

extension View {
  func originMenuAnchor(_ id: String, dialogAPI: DialogAPI) -> some View {
    modifier(OriginMenuAnchorModifier(id: id, dialogAPI: dialogAPI))
  }
}

private struct OriginMenuOverlay: View {
  let request: DialogAPI.OriginMenuRequest?
  let onDismiss: () -> Void

  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var activeRequest: DialogAPI.OriginMenuRequest?
  @State private var morphProgress: CGFloat = 0
  @State private var backdropVisible = false
  @State private var presentTask: Task<Void, Never>?
  @State private var teardownTask: Task<Void, Never>?
  @State private var itemPulseTrigger = 0

  private let itemHeight: CGFloat = 44
  private let dividerHeight: CGFloat = 9
  private let verticalPadding: CGFloat = 6

  var body: some View {
    ZStack(alignment: .topLeading) {
      if let current = activeRequest {
        GeometryReader { geo in
          let containerGlobal = geo.frame(in: .global)
          ZStack(alignment: .topLeading) {
            Color.black.opacity(backdropVisible ? (colorScheme == .dark ? 0.32 : 0.12) : 0)
              .ignoresSafeArea()
              .allowsHitTesting(request != nil)
              .onTapGesture {
                onDismiss()
              }

            let layout = resolvedLayout(for: current, in: geo.size, containerGlobal: containerGlobal, safeTop: geo.safeAreaInsets.top)
            MorphingMenuSurface(
              progress: morphProgress,
              collapsedRect: layout.collapsed,
              expandedRect: layout.expanded,
              startRadius: min(layout.collapsed.width, layout.collapsed.height) * 0.5,
              endRadius: 24,
              reduceMotion: reduceMotion
            ) {
              menuRows(for: current)
            }
            .allowsHitTesting(request != nil)
          }
          .frame(width: geo.size.width, height: geo.size.height, alignment: .topLeading)
        }
        .ignoresSafeArea()
      }
    }
    .allowsHitTesting(request != nil)
    .onAppear {
      if request != nil {
        syncPresentation(request)
      }
    }
    .onChange(of: request?.id) { _ in
      syncPresentation(request)
    }
  }

  private func syncPresentation(_ next: DialogAPI.OriginMenuRequest?) {
    presentTask?.cancel()
    presentTask = nil
    teardownTask?.cancel()
    teardownTask = nil

    if let next {
      let alreadyVisible = activeRequest != nil
      activeRequest = next
      itemPulseTrigger &+= 1
      if !alreadyVisible {
        morphProgress = 0
        backdropVisible = false
        let targetID = next.id
        presentTask = Task { @MainActor in
          await Task.yield()
          guard !Task.isCancelled, activeRequest?.id == targetID else { return }
          withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.menuOpen, reduceMotion: reduceMotion)) {
            morphProgress = 1
            backdropVisible = true
          }
        }
      } else {
        withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.menuOpen, reduceMotion: reduceMotion)) {
          morphProgress = 1
          backdropVisible = true
        }
      }
    } else if activeRequest != nil {
      let activeID = activeRequest?.id
      withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.menuClose, reduceMotion: reduceMotion)) {
        morphProgress = 0
        backdropVisible = false
      }
      teardownTask = Task { @MainActor in
        let delayMs = reduceMotion ? 160 : 280
        try? await Task.sleep(for: .milliseconds(delayMs))
        guard !Task.isCancelled, activeRequest?.id == activeID else { return }
        activeRequest = nil
      }
    }
  }

  @ViewBuilder
  private func menuRows(for current: DialogAPI.OriginMenuRequest) -> some View {
    VStack(spacing: 0) {
      ForEach(Array(current.items.enumerated()), id: \.element.id) { index, item in
        if item.isDividerBefore {
          Rectangle()
            .fill(AppDesign.separator.opacity(0.45))
            .frame(height: 0.5)
            .padding(.horizontal, 14)
            .padding(.vertical, 4)
        }
        Button {
          AppHaptics.selection()
          onDismiss()
          item.perform()
        } label: {
          HStack(spacing: 10) {
            if let glyph = item.glyph {
              KubaiIconView(
                glyph: glyph,
                size: 18,
                pulseTrigger: itemPulseTrigger,
                waveDelay: reduceMotion ? 0 : Double(index) * 0.036 + 0.04
              )
              .foregroundStyle(item.role == .destructive ? AppDesign.danger : (item.isSelected ? AppDesign.accent : AppDesign.ink))
              .frame(width: 22)
            }
            Text(item.title)
              .font(.callout.weight(item.isSelected ? .semibold : .medium))
              .foregroundStyle(item.role == .destructive ? AppDesign.danger : (item.isSelected ? AppDesign.accent : AppDesign.ink))
              .lineLimit(1)
            Spacer(minLength: 8)
            if item.isSelected {
              KubaiIconView(glyph: .check, size: 16, pulseTrigger: itemPulseTrigger)
                .foregroundStyle(AppDesign.accent)
            }
          }
          .padding(.horizontal, 14)
          .frame(height: itemHeight)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .modifier(OptionalAccessibilityIdentifier(id: item.accessibilityIdentifier))
      }
    }
    .padding(.vertical, verticalPadding)
  }

  private func resolvedLayout(
    for req: DialogAPI.OriginMenuRequest,
    in size: CGSize,
    containerGlobal: CGRect,
    safeTop: CGFloat
  ) -> (collapsed: CGRect, expanded: CGRect) {
    let dividerCount = req.items.filter(\.isDividerBefore).count
    let menuH = verticalPadding * 2 + CGFloat(req.items.count) * itemHeight + CGFloat(dividerCount) * dividerHeight
    let menuW = min(req.width, max(160, size.width - 28))

    let resolvedTop = max(safeTop, 58)
    let fallbackAnchor = CGRect(x: size.width - 58, y: resolvedTop + 6, width: 44, height: 44)
    let localAnchor: CGRect = {
      guard let rect = req.anchorRect, rect.width > 1, rect.height > 1 else { return fallbackAnchor }
      return CGRect(
        x: rect.minX - containerGlobal.minX,
        y: rect.minY - containerGlobal.minY,
        width: rect.width,
        height: rect.height
      )
    }()

    let collapsedW = min(menuW, max(40, localAnchor.width))
    let collapsedH = min(menuH, max(40, localAnchor.height))
    let collapsedRect = CGRect(
      x: max(12, min(size.width - collapsedW - 12, localAnchor.midX - collapsedW * 0.5)),
      y: max(16, min(size.height - collapsedH - 16, localAnchor.midY - collapsedH * 0.5)),
      width: collapsedW,
      height: collapsedH
    )

    let expandedX = max(14, min(size.width - menuW - 14, localAnchor.maxX - menuW))
    let prefersAbove = (localAnchor.maxY + menuH + 24) > size.height
    let rawExpandedY = prefersAbove ? (localAnchor.maxY - menuH) : localAnchor.minY
    let expandedY = max(resolvedTop + 8, min(size.height - menuH - 20, rawExpandedY))
    let expandedRect = CGRect(x: expandedX, y: expandedY, width: menuW, height: menuH)
    return (collapsedRect, expandedRect)
  }
}

private struct OptionalAccessibilityIdentifier: ViewModifier {
  let id: String?
  func body(content: Content) -> some View {
    if let id { content.accessibilityIdentifier(id) } else { content }
  }
}

// MARK: - Keyboard-Docked Compact Word Editor Panel (Matches Official Screenshot)

private nonisolated struct TopRoundedPanelShape: Shape {
  let radius: CGFloat

  func path(in rect: CGRect) -> Path {
    let r = min(radius, min(rect.width * 0.5, rect.height))
    var p = Path()
    p.move(to: CGPoint(x: rect.minX, y: rect.maxY))
    p.addLine(to: CGPoint(x: rect.minX, y: rect.minY + r))
    p.addArc(
      center: CGPoint(x: rect.minX + r, y: rect.minY + r),
      radius: r,
      startAngle: .degrees(180),
      endAngle: .degrees(270),
      clockwise: false
    )
    p.addLine(to: CGPoint(x: rect.maxX - r, y: rect.minY))
    p.addArc(
      center: CGPoint(x: rect.maxX - r, y: rect.minY + r),
      radius: r,
      startAngle: .degrees(270),
      endAngle: .degrees(0),
      clockwise: false
    )
    p.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY))
    p.closeSubpath()
    return p
  }
}

private struct WordEditorOverlay: View {
  let request: DialogAPI.WordSheetRequest?
  let onDismiss: () -> Void

  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    ZStack(alignment: .bottom) {
      if let request {
        Color.black.opacity(colorScheme == .dark ? 0.44 : 0.28)
          .ignoresSafeArea()
          .onTapGesture {
            onDismiss()
          }
          .transition(.opacity)

        CompactWordEditorPanel(request: request, onDismiss: onDismiss)
          .transition(reduceMotion ? .opacity : .move(edge: .bottom).combined(with: .opacity))
      }
    }
    .allowsHitTesting(request != nil)
    .animation(
      AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion),
      value: request != nil
    )
  }
}

private struct CompactWordEditorPanel: View {
  let request: DialogAPI.WordSheetRequest
  let onDismiss: () -> Void

  @Environment(\.colorScheme) private var colorScheme
  @State private var phrase: String
  @State private var hasMarkedText = false
  @State private var saving = false
  @State private var validationError: String?

  init(request: DialogAPI.WordSheetRequest, onDismiss: @escaping () -> Void) {
    self.request = request
    self.onDismiss = onDismiss
    _phrase = State(initialValue: request.initialPhrase)
  }

  private var trimmed: String {
    phrase.trimmingCharacters(in: .whitespacesAndNewlines)
  }

  private var charCount: Int {
    trimmed.count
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
    if !hasMarkedText && charCount > 20 { return "最多 20 字符" }
    return VocabularyInput.validationMessage(trimmed)
  }

  private var canSubmit: Bool {
    !trimmed.isEmpty && !hasMarkedText && currentError == nil && charCount <= 20 && !saving
  }

  private var circleFill: Color {
    colorScheme == .dark ? Color(red: 44 / 255, green: 44 / 255, blue: 46 / 255) : AppDesign.surfaceSecondary
  }

  private var panelSurface: Color {
    colorScheme == .dark ? Color(red: 28 / 255, green: 28 / 255, blue: 30 / 255) : AppDesign.surface
  }

  var body: some View {
    VStack(spacing: 14) {
      HStack {
        Button(action: onDismiss) {
          KubaiIconView(glyph: .xmark, size: 17)
            .foregroundStyle(AppDesign.ink)
            .frame(width: 40, height: 40)
            .background(Circle().fill(circleFill))
            .overlay(Circle().strokeBorder(AppDesign.cardBorder, lineWidth: 0.75))
            .frame(minWidth: 44, minHeight: 44)
            .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("取消")
        .accessibilityIdentifier("cancelVocabulary")

        Spacer()

        Text(request.title)
          .font(.headline.weight(.semibold))
          .foregroundStyle(AppDesign.ink)

        Spacer()

        Button(action: submit) {
          Group {
            if saving {
              ProgressView().controlSize(.small)
            } else {
              KubaiIconView(glyph: .check, size: 17)
                .foregroundStyle(canSubmit ? .white : AppDesign.inkTertiary)
            }
          }
          .frame(width: 40, height: 40)
          .background(Circle().fill(canSubmit ? AppDesign.accent : circleFill))
          .overlay(Circle().strokeBorder(canSubmit ? AppDesign.accent : AppDesign.cardBorder, lineWidth: 0.75))
          .frame(minWidth: 44, minHeight: 44)
          .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .disabled(!canSubmit)
        .accessibilityLabel("保存")
        .accessibilityIdentifier("saveVocabulary")
      }

      VStack(alignment: .leading, spacing: 6) {
        HStack(spacing: 8) {
          FocusedWordTextField(
            text: $phrase,
            hasMarkedText: $hasMarkedText,
            placeholder: "支持中、英文组合，最多 20 字符",
            onReturn: { if canSubmit { submit() } }
          )
          .accessibilityIdentifier("vocabularyPhrase")
          .frame(height: 26)

          Text("\(charCount)/20")
            .font(.caption.monospacedDigit())
            .foregroundStyle(charCount > 20 ? AppDesign.danger : AppDesign.inkSecondary)
        }
        .padding(.horizontal, 16)
        .frame(height: 46)
        .background(Capsule().fill(circleFill))
        .overlay(
          Capsule().strokeBorder(
            (currentError != nil || validationError != nil) ? AppDesign.danger.opacity(0.6) : AppDesign.cardBorder,
            lineWidth: 0.75
          )
        )

        if let err = validationError ?? currentError {
          Text(LocalizedStringKey(err))
            .font(.caption)
            .foregroundStyle(AppDesign.danger)
            .padding(.horizontal, 10)
        }
      }
    }
    .padding(.horizontal, 16)
    .padding(.top, 14)
    .padding(.bottom, 12)
    .background(
      TopRoundedPanelShape(radius: 24)
        .fill(panelSurface)
        .overlay(
          TopRoundedPanelShape(radius: 24)
            .stroke(AppDesign.cardBorder, lineWidth: 0.5)
        )
        .ignoresSafeArea(edges: .bottom)
    )
    .onChange(of: phrase) { _ in
      if validationError != nil {
        validationError = nil
      }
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

private final class AutoFocusingWordField: UITextField {
  var didAutoFocus = false

  override func didMoveToWindow() {
    super.didMoveToWindow()
    guard window != nil, !didAutoFocus else { return }
    didAutoFocus = true
    DispatchQueue.main.async { [weak self] in
      guard let self, self.window != nil, !self.isFirstResponder else { return }
      self.becomeFirstResponder()
    }
  }
}

private struct FocusedWordTextField: UIViewRepresentable {
  @Binding var text: String
  @Binding var hasMarkedText: Bool
  let placeholder: String
  let onReturn: () -> Void

  func makeCoordinator() -> Coordinator {
    Coordinator(text: $text, hasMarkedText: $hasMarkedText, onReturn: onReturn)
  }

  func makeUIView(context: Context) -> AutoFocusingWordField {
    let field = AutoFocusingWordField()
    field.delegate = context.coordinator
    field.font = UIFont.preferredFont(forTextStyle: .callout)
    field.adjustsFontForContentSizeCategory = true
    field.placeholder = NSLocalizedString(placeholder, comment: "")
    field.returnKeyType = .done
    field.enablesReturnKeyAutomatically = true
    field.autocorrectionType = .no
    field.autocapitalizationType = .none
    field.clearButtonMode = .never
    field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    field.addTarget(context.coordinator, action: #selector(Coordinator.editingChanged(_:)), for: .editingChanged)
    return field
  }

  func updateUIView(_ uiView: AutoFocusingWordField, context: Context) {
    context.coordinator.onReturn = onReturn
    if uiView.markedTextRange == nil && uiView.text != text {
      uiView.text = text
    }
    if uiView.window != nil && !uiView.didAutoFocus {
      uiView.didAutoFocus = true
      DispatchQueue.main.async { [weak uiView] in
        guard let uiView, uiView.window != nil, !uiView.isFirstResponder else { return }
        uiView.becomeFirstResponder()
      }
    }
  }

  @MainActor
  final class Coordinator: NSObject, UITextFieldDelegate {
    @Binding var text: String
    @Binding var hasMarkedText: Bool
    var onReturn: () -> Void

    init(text: Binding<String>, hasMarkedText: Binding<Bool>, onReturn: @escaping () -> Void) {
      _text = text
      _hasMarkedText = hasMarkedText
      self.onReturn = onReturn
    }

    @objc func editingChanged(_ textField: UITextField) {
      let marking = textField.markedTextRange != nil
      if hasMarkedText != marking {
        hasMarkedText = marking
      }
      let current = textField.text ?? ""
      if text != current {
        text = current
      }
    }

    func textFieldDidChangeSelection(_ textField: UITextField) {
      let marking = textField.markedTextRange != nil
      if hasMarkedText != marking {
        hasMarkedText = marking
      }
    }

    func textFieldShouldReturn(_ textField: UITextField) -> Bool {
      if textField.markedTextRange != nil {
        return true
      }
      onReturn()
      return false
    }
  }
}

extension View {
  func dialogAPIHost(_ api: DialogAPI) -> some View {
    modifier(DialogAPIHostModifier(api: api))
  }
}
