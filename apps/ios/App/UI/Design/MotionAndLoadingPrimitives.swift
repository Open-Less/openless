import SwiftUI
import UIKit

// MARK: - 1. Accessibility Live Announcements

@MainActor
enum VoiceOverAnnouncer {
  static func announce(_ message: String) {
    let trimmed = message.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty, UIAccessibility.isVoiceOverRunning else { return }
    UIAccessibility.post(notification: .announcement, argument: trimmed)
  }
}

// MARK: - 2. Shared 300ms Delay + 500ms Minimum Visibility Loading Gate

/// Prevents sub-300ms loading flicker and holds any shown loader for at least 500ms so
/// indicators never flash on and off in a few frames.
@MainActor
final class DelayedLoadingController: ObservableObject {
  @Published private(set) var isVisible = false

  private let delayMs: UInt64
  private let minShowMs: UInt64
  private var shownAtUptime: TimeInterval?
  private var timerTask: Task<Void, Never>?

  init(
    delayMs: UInt64 = AppDesign.Motion.loadingDelayMs,
    minShowMs: UInt64 = AppDesign.Motion.loadingMinVisibleMs
  ) {
    self.delayMs = delayMs
    self.minShowMs = minShowMs
  }

  deinit {
    timerTask?.cancel()
  }

  func update(active: Bool) {
    timerTask?.cancel()
    timerTask = nil

    if active {
      guard !isVisible else { return }
      let waitNs = delayMs * 1_000_000
      timerTask = Task { @MainActor [weak self] in
        if waitNs > 0 {
          try? await Task.sleep(nanoseconds: waitNs)
        }
        guard !Task.isCancelled, let self else { return }
        self.shownAtUptime = ProcessInfo.processInfo.systemUptime
        withAnimation(.easeOut(duration: 0.18)) {
          self.isVisible = true
        }
      }
    } else {
      guard isVisible else {
        shownAtUptime = nil
        return
      }
      let elapsedMs: UInt64
      if let shown = shownAtUptime {
        elapsedMs = UInt64(max(0, (ProcessInfo.processInfo.systemUptime - shown) * 1000.0))
      } else {
        elapsedMs = minShowMs
      }
      if elapsedMs >= minShowMs {
        shownAtUptime = nil
        withAnimation(.easeOut(duration: 0.14)) {
          isVisible = false
        }
      } else {
        let remainingNs = (minShowMs - elapsedMs) * 1_000_000
        timerTask = Task { @MainActor [weak self] in
          try? await Task.sleep(nanoseconds: remainingNs)
          guard !Task.isCancelled, let self else { return }
          self.shownAtUptime = nil
          withAnimation(.easeOut(duration: 0.14)) {
            self.isVisible = false
          }
        }
      }
    }
  }
}

private struct ListEntranceEpochKey: EnvironmentKey {
  static let defaultValue: TimeInterval = 0
}

extension EnvironmentValues {
  var listEntranceEpoch: TimeInterval {
    get { self[ListEntranceEpochKey.self] }
    set { self[ListEntranceEpochKey.self] = newValue }
  }
}

/// Captures the uptime when a list surface first mounts its real content so initial load staggers
/// the first 8 rows once, while fast scrolling down or back up never hides recycled lazy rows.
struct ListEntranceScopeModifier: ViewModifier {
  @State private var epoch: TimeInterval = ProcessInfo.processInfo.systemUptime

  func body(content: Content) -> some View {
    content
      .environment(\.listEntranceEpoch, epoch)
  }
}

/// Renders `skeleton` only after `isLoading` stays true for 300ms (holding at least 500ms),
/// eliminating sub-300ms skeleton flicker on fast local SQLite reads.
struct DelayedSkeletonContainer<Skeleton: View, Content: View>: View {
  let isLoading: Bool
  let hasContent: Bool
  var placeholderMinHeight: CGFloat = 160
  @ViewBuilder let skeleton: () -> Skeleton
  @ViewBuilder let content: () -> Content

  @StateObject private var gate = DelayedLoadingController()
  @State private var contentMountEpoch: TimeInterval = 0
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    ZStack(alignment: .top) {
      if !hasContent && gate.isVisible {
        skeleton()
          .transition(.opacity)
      } else if hasContent || !isLoading {
        content()
          .environment(\.listEntranceEpoch, contentMountEpoch)
          .onAppear {
            if contentMountEpoch == 0 {
              contentMountEpoch = ProcessInfo.processInfo.systemUptime
            }
          }
          .transition(.opacity)
      } else {
        // Under 300ms threshold: reserve quiet empty canvas matching expected height.
        Color.clear
          .frame(minHeight: placeholderMinHeight)
          .accessibilityHidden(true)
      }
    }
    .animation(AppDesign.Motion.resolve(.easeOut(duration: 0.20), reduceMotion: reduceMotion), value: gate.isVisible)
    .animation(AppDesign.Motion.resolve(.easeOut(duration: 0.20), reduceMotion: reduceMotion), value: hasContent)
    .animation(AppDesign.Motion.resolve(.easeOut(duration: 0.20), reduceMotion: reduceMotion), value: isLoading)
    .onAppear {
      gate.update(active: isLoading && !hasContent)
    }
    .onChange(of: isLoading) { loading in
      gate.update(active: loading && !hasContent)
    }
    .onChange(of: hasContent) { ready in
      gate.update(active: isLoading && !ready)
    }
  }
}

// MARK: - 3. Principle 1d: Background Recession Behind Dialogs & Previews

/// Smoothly recedes underlying page content to `scale(0.94)` over `continuity` curve
/// (supports both discrete boolean and interactive 0...1 drag-linked progress).
/// Under Reduce Motion, skips scaling and blur completely.
struct BackgroundRecessionModifier: ViewModifier {
  let progress: CGFloat
  let interactive: Bool
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  init(isRecessed: Bool) {
    self.progress = isRecessed ? 1.0 : 0.0
    self.interactive = false
  }

  init(progress: CGFloat, interactive: Bool = false) {
    self.progress = min(1.0, max(0.0, progress))
    self.interactive = interactive
  }

  func body(content: Content) -> some View {
    let clamped = min(1.0, max(0.0, progress))
    let scale: CGFloat = reduceMotion ? 1.0 : (1.0 - 0.06 * clamped)
    content
      .scaleEffect(scale, anchor: .center)
      .animation(
        interactive
          ? nil
          : (clamped > 0.01
            ? AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.44), reduceMotion: reduceMotion)
            : AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.34), reduceMotion: reduceMotion)),
        value: clamped
      )
  }
}

// MARK: - 4. Preset 2h: Initial-Load Stagger + 120Hz Interactive Scroll-Driven Physics

/// Initial load staggers ONLY the first `maxStaggered` (8) rows within the initial 450ms burst.
/// During fast scrolling (down past row 8 or back up through recycled rows), rows are ALWAYS
/// immediately visible on frame 0 — never hidden behind a timer delay — and use iOS 17+
/// `.scrollTransition(.interactive)` so edge softening, scale, and momentum track the user's
/// real-time scroll acceleration and deceleration at 120Hz.
struct StaggeredEntranceModifier: ViewModifier {
  let index: Int
  var stepSeconds: Double = AppDesign.Motion.listStaggerStep
  var maxStaggered: Int = AppDesign.Motion.listMaxStaggeredItems

  @State private var appeared: Bool
  @Environment(\.listEntranceEpoch) private var listEntranceEpoch
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  init(
    index: Int,
    stepSeconds: Double = AppDesign.Motion.listStaggerStep,
    maxStaggered: Int = AppDesign.Motion.listMaxStaggeredItems
  ) {
    self.index = index
    self.stepSeconds = stepSeconds
    self.maxStaggered = maxStaggered
    // Rows beyond the initial viewport batch never start invisible — eliminates blank screens on fast scroll.
    _appeared = State(initialValue: index >= maxStaggered)
  }

  private var shouldRunInitialStagger: Bool {
    guard !reduceMotion, index >= 0, index < maxStaggered else { return false }
    if listEntranceEpoch > 0 {
      return (ProcessInfo.processInfo.systemUptime - listEntranceEpoch) < 0.45
    }
    return true
  }

  func body(content: Content) -> some View {
    let showImmediately = appeared || !shouldRunInitialStagger
    let delay = reduceMotion ? 0 : Double(min(max(0, index), maxStaggered - 1)) * stepSeconds

    applyInteractiveScrollPhysics(
      content
        .opacity(showImmediately ? 1 : 0)
        .offset(y: (showImmediately || reduceMotion) ? 0 : 8)
    )
    .onAppear {
      guard !appeared else { return }
      if !shouldRunInitialStagger {
        appeared = true
        return
      }
      withAnimation(
        AppDesign.Motion.resolve(AppDesign.Motion.listItemEnter, reduceMotion: reduceMotion)
          .delay(delay)
      ) {
        appeared = true
      }
    }
  }

  @ViewBuilder
  private func applyInteractiveScrollPhysics<V: View>(_ view: V) -> some View {
    if #available(iOS 17.0, *) {
      let reduced = reduceMotion
      let curve = UnitCurve.bezier(
        startControlPoint: UnitPoint(x: 0.22, y: 1.0),
        endControlPoint: UnitPoint(x: 0.36, y: 1.0)
      )
      view.scrollTransition(
        .interactive(timingCurve: curve).threshold(.visible(0.18)),
        axis: .vertical
      ) { content, phase in
        let edge = reduced ? 0.0 : abs(phase.value)
        return content
          .opacity(1.0 - edge * 0.42)
          .scaleEffect(
            1.0 - edge * 0.032,
            anchor: phase.value < 0 ? .bottom : .top
          )
          .offset(y: reduced ? 0 : phase.value * 10)
      }
    } else {
      view
    }
  }
}

// MARK: - 5. Preset 2g & Layout 1j: Smooth Height Accordion / Banner Reveal

private struct RevealContentHeightKey: PreferenceKey {
  nonisolated(unsafe) static var defaultValue: CGFloat = 0
  nonisolated static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
    let next = nextValue()
    if next > 0 {
      value = next
    }
  }
}

/// Animates expanding/collapsing banners, inline errors, progress bars, or conditional sections
/// smoothly (`280ms` open / `200ms` close) even when caller state changes outside `withAnimation`,
/// so sibling views below glide cleanly instead of teleporting.
struct AnimatedHeightReveal<Content: View>: View {
  let isExpanded: Bool
  @ViewBuilder let content: () -> Content

  @State private var isMounted: Bool
  @State private var measuredHeight: CGFloat = 0
  @State private var revealProgress: CGFloat
  @State private var contentVisible: Bool
  @State private var collapseTask: Task<Void, Never>?
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  init(isExpanded: Bool, @ViewBuilder content: @escaping () -> Content) {
    self.isExpanded = isExpanded
    self.content = content
    _isMounted = State(initialValue: isExpanded)
    _revealProgress = State(initialValue: isExpanded ? 1 : 0)
    _contentVisible = State(initialValue: isExpanded)
  }

  var body: some View {
    if isMounted || isExpanded {
      let currentHeight: CGFloat? = {
        if reduceMotion {
          return isExpanded ? nil : 0
        }
        if isExpanded && revealProgress >= 0.999 && measuredHeight > 0 {
          return nil
        }
        return max(0, measuredHeight * revealProgress)
      }()

      Color.clear
        .frame(maxWidth: .infinity)
        .frame(height: currentHeight ?? measuredHeight)
        .overlay(alignment: .top) {
          content()
            .fixedSize(horizontal: false, vertical: true)
            .opacity(contentVisible || reduceMotion ? 1 : 0)
            .offset(y: (contentVisible || reduceMotion) ? 0 : -6)
            .background {
              GeometryReader { proxy in
                Color.clear.preference(key: RevealContentHeightKey.self, value: proxy.size.height)
              }
            }
        }
        .clipped()
        .allowsHitTesting(isExpanded)
        .accessibilityHidden(!isExpanded)
        .onPreferenceChange(RevealContentHeightKey.self) { height in
          guard height > 0 else { return }
          let hadHeight = measuredHeight > 0
          if hadHeight && isExpanded && revealProgress >= 0.999 && !reduceMotion {
            withAnimation(AppDesign.Motion.accordionOpen) {
              measuredHeight = height
            }
          } else {
            measuredHeight = height
          }
          if isExpanded && revealProgress < 1 {
            if reduceMotion {
              revealProgress = 1
              contentVisible = true
            } else {
              withAnimation(AppDesign.Motion.accordionOpen) {
                revealProgress = 1
              }
              withAnimation(AppDesign.Motion.accordionOpen.delay(0.04)) {
                contentVisible = true
              }
            }
          }
        }
        .onAppear {
          if isExpanded && !isMounted {
            isMounted = true
          }
        }
        .onChange(of: isExpanded) { expanded in
          collapseTask?.cancel()
          collapseTask = nil
          if expanded {
            isMounted = true
            if reduceMotion {
              revealProgress = 1
              contentVisible = true
            } else if measuredHeight > 0 {
              withAnimation(AppDesign.Motion.accordionOpen) {
                revealProgress = 1
              }
              withAnimation(AppDesign.Motion.accordionOpen.delay(0.04)) {
                contentVisible = true
              }
            }
          } else {
            if reduceMotion {
              contentVisible = false
              revealProgress = 0
              isMounted = false
            } else {
              withAnimation(.easeOut(duration: 0.10)) {
                contentVisible = false
              }
              withAnimation(AppDesign.Motion.accordionClose) {
                revealProgress = 0
              }
              collapseTask = Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(215))
                guard !Task.isCancelled, !isExpanded else { return }
                isMounted = false
              }
            }
          }
        }
        .onDisappear {
          collapseTask?.cancel()
          collapseTask = nil
        }
    }
  }
}

// MARK: - 6. Principle 1e: Sheet Inner Content Lag (Container First, Content After)

struct SheetContentEntranceModifier: ViewModifier {
  @State private var entered = false
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  func body(content: Content) -> some View {
    content
      .opacity(entered || reduceMotion ? 1 : 0.72)
      .offset(y: entered || reduceMotion ? 0 : 8)
      .onAppear {
        guard !entered else { return }
        withAnimation(
          AppDesign.Motion.resolve(AppDesign.Motion.sheetOpen, reduceMotion: reduceMotion)
            .delay(reduceMotion ? 0 : 0.025)
        ) {
          entered = true
        }
      }
  }
}

// MARK: - 7. Layout 1e: Stable Weight Label (Zero Bold/Semibold Glyph Shift)

/// Reserves the exact `.semibold` width behind a label that toggles between regular/medium
/// and semibold so neighbors never shift in Chinese or English.
struct StableWeightLabel: View {
  let text: String
  let font: Font
  let activeFont: Font
  let isActive: Bool

  init(
    _ text: String,
    font: Font,
    activeFont: Font,
    isActive: Bool
  ) {
    self.text = text
    self.font = font
    self.activeFont = activeFont
    self.isActive = isActive
  }

  var body: some View {
    ZStack {
      Text(text)
        .font(activeFont)
        .lineLimit(1)
        .hidden()
        .accessibilityHidden(true)

      Text(text)
        .font(isActive ? activeFont : font)
        .lineLimit(1)
    }
  }
}

// MARK: - 8. Layout 1c: Fixed-Room Field Message Slot (Zero Vertical Jump on Error)

/// Always reserves exact caption line room beneath form fields so validation/save errors
/// replace empty room or hint text in-place without pushing inputs or submit buttons.
struct FieldMessageSlot: View {
  let error: String?
  var hint: String? = nil
  var lines: Int = 1

  var body: some View {
    let trimmedError = (error ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    let trimmedHint = (hint ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    let hasError = !trimmedError.isEmpty
    let hasHint = !trimmedHint.isEmpty
    let displayText: String = {
      if hasError { return trimmedError }
      if hasHint { return trimmedHint }
      return " "
    }()

    Text(displayText)
      .font(.caption)
      .foregroundStyle(hasError ? AppDesign.danger : AppDesign.inkTertiary)
      .opacity(hasError || hasHint ? 1 : 0)
      .lineLimit(lines, reservesSpace: true)
      .minimumScaleFactor(lines == 1 ? 0.85 : 0.9)
      .frame(maxWidth: .infinity, alignment: .leading)
      .animation(.easeOut(duration: 0.16), value: displayText)
      .animation(.easeOut(duration: 0.16), value: hasError)
      .accessibilityHidden(!hasError && !hasHint)
  }
}

// MARK: - 9. Waiting 1b & Layout 1b: Width-Holding Action Button (300ms Delay / 500ms Min + 240ms Width Ease)

private struct ActionButtonSizeKey: PreferenceKey {
  nonisolated(unsafe) static var defaultValue: CGSize = .zero
  nonisolated static func reduce(value: inout CGSize, nextValue: () -> CGSize) {
    let next = nextValue()
    if next.width > 0, next.height > 0 {
      value = next
    }
  }
}

/// Stateful button that:
/// 1. Holds its exact measured width & height while `isBusy` (centered 14pt spinner appears after 300ms, stays >=500ms).
/// 2. Eases width over 240ms easeOut with cross-fade when settled label changes (instant under Reduce Motion).
/// 3. Blocks double-taps while keeping VoiceOver focusability intact.
struct WidthHoldingActionButton: View {
  enum Style {
    case prominent(tint: Color)
    case glass(tint: Color? = nil)
    case subtle
  }

  let title: String
  var icon: KubaiLineName? = nil
  let isBusy: Bool
  var isEnabled: Bool = true
  var style: Style = .glass()
  var height: CGFloat = 32
  var horizontalPadding: CGFloat = 14
  var font: Font = .caption.weight(.semibold)
  var fullWidth: Bool = false
  let action: () -> Void

  @StateObject private var spinnerGate = DelayedLoadingController()
  @State private var measuredLabelWidth: CGFloat = 0
  @State private var lockedBusyWidth: CGFloat? = nil
  @State private var animatedCapsuleWidth: CGFloat? = nil
  @Environment(\.dynamicTypeSize) private var dynamicTypeSize
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var foreground: Color {
    switch style {
    case .prominent:
      return .white
    case .glass(let tint):
      return tint ?? AppDesign.ink
    case .subtle:
      return AppDesign.inkSecondary
    }
  }

  private var isHoldingBusyWidth: Bool {
    isBusy || spinnerGate.isVisible
  }

  private var labelIdentity: String {
    "\(icon?.rawValue ?? "")|\(title)"
  }

  var body: some View {
    let resolvedCapsuleWidth: CGFloat? = {
      guard !fullWidth, !dynamicTypeSize.isAccessibilitySize else { return nil }
      if isHoldingBusyWidth, let locked = lockedBusyWidth {
        return locked
      }
      return animatedCapsuleWidth
    }()

    Button {
      guard !isBusy && isEnabled else { return }
      if !fullWidth, measuredLabelWidth > 0 {
        lockedBusyWidth = measuredLabelWidth + horizontalPadding * 2
      }
      AppHaptics.selection()
      action()
    } label: {
      ZStack {
        // Hidden natural-width probe so label changes while busy or idle never expand the locked capsule.
        HStack(spacing: 5) {
          if let icon {
            KubaiLineIcon(icon, size: 14, strokeWidth: 2.0)
          }
          Text(title)
            .font(font)
            .lineLimit(1)
            .fixedSize(horizontal: true, vertical: false)
        }
        .hidden()
        .accessibilityHidden(true)
        .background {
          GeometryReader { proxy in
            Color.clear.preference(key: ActionButtonSizeKey.self, value: proxy.size)
          }
        }
        .frame(width: resolvedCapsuleWidth != nil ? 0 : nil, height: 0)

        // Visible label layer (cross-fades on label/icon changes and blurs/scales out when spinner shows)
        HStack(spacing: 5) {
          if let icon {
            KubaiLineIcon(icon, size: 14, strokeWidth: 2.0)
          }
          Text(title)
            .font(font)
            .lineLimit(dynamicTypeSize.isAccessibilitySize ? nil : 1)
            .fixedSize(horizontal: !dynamicTypeSize.isAccessibilitySize, vertical: true)
        }
        .id(labelIdentity)
        .transition(.opacity)
        .opacity(spinnerGate.isVisible ? 0 : 1)
        .scaleEffect(spinnerGate.isVisible && !reduceMotion ? 0.90 : 1.0)
        .blur(radius: spinnerGate.isVisible && !reduceMotion ? 1.5 : 0)

        // Centered spinner layer (gated by 300ms delay / 500ms min hold)
        if spinnerGate.isVisible {
          CompactRingSpinner(color: foreground, size: 14)
            .transition(.opacity.combined(with: .scale(scale: reduceMotion ? 1 : 0.85)))
        }
      }
      .foregroundStyle(foreground)
      .padding(.horizontal, resolvedCapsuleWidth == nil ? horizontalPadding : 0)
      .frame(width: resolvedCapsuleWidth)
      .frame(minHeight: height)
      .frame(maxWidth: fullWidth ? .infinity : nil)
      .background {
        surfaceBackground
      }
      .frame(minWidth: 44, minHeight: max(44, height))
      .contentShape(Rectangle())
      .opacity(isEnabled ? 1.0 : 0.55)
    }
    .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
    .onPreferenceChange(ActionButtonSizeKey.self) { size in
      guard size.width > 0 else { return }
      measuredLabelWidth = size.width
      guard !fullWidth else { return }
      let nextWidth = size.width + horizontalPadding * 2
      if isHoldingBusyWidth {
        if lockedBusyWidth == nil {
          lockedBusyWidth = nextWidth
        }
      } else if animatedCapsuleWidth == nil {
        animatedCapsuleWidth = nextWidth
      } else if abs((animatedCapsuleWidth ?? 0) - nextWidth) > 0.5 {
        if reduceMotion {
          animatedCapsuleWidth = nextWidth
        } else {
          withAnimation(AppDesign.Motion.widthEase) {
            animatedCapsuleWidth = nextWidth
          }
        }
      }
    }
    .animation(reduceMotion ? nil : AppDesign.Motion.widthEase, value: labelIdentity)
    .animation(.easeOut(duration: 0.18), value: spinnerGate.isVisible)
    .onAppear {
      spinnerGate.update(active: isBusy)
    }
    .onChange(of: isBusy) { busy in
      if busy, !fullWidth, lockedBusyWidth == nil, measuredLabelWidth > 0 {
        lockedBusyWidth = animatedCapsuleWidth ?? (measuredLabelWidth + horizontalPadding * 2)
      }
      spinnerGate.update(active: busy)
      if !busy && !spinnerGate.isVisible {
        releaseBusyWidthLock()
      }
    }
    .onChange(of: spinnerGate.isVisible) { visible in
      if !visible && !isBusy {
        releaseBusyWidthLock()
      }
    }
    .accessibilityValue(isBusy ? "加载中" : "")
  }

  private func releaseBusyWidthLock() {
    guard !fullWidth else {
      lockedBusyWidth = nil
      return
    }
    let settledWidth = measuredLabelWidth > 0 ? (measuredLabelWidth + horizontalPadding * 2) : lockedBusyWidth
    if reduceMotion {
      lockedBusyWidth = nil
      animatedCapsuleWidth = settledWidth
    } else {
      withAnimation(AppDesign.Motion.widthEase) {
        lockedBusyWidth = nil
        animatedCapsuleWidth = settledWidth
      }
    }
  }

  @ViewBuilder
  private var surfaceBackground: some View {
    switch style {
    case .prominent(let tint):
      Capsule()
        .fill(Color.clear)
        .liquidGlassProminent(tint: tint, interactive: isEnabled && !isBusy)
    case .glass(let tint):
      Capsule()
        .fill(Color.clear)
        .liquidGlassCapsule(interactive: isEnabled && !isBusy, tint: tint)
    case .subtle:
      Capsule()
        .fill(AppDesign.surfaceSecondary)
    }
  }
}

// MARK: - 10. Crisp 14pt Ring Spinner & Whole-Turn Action Icon (Sync / Refresh)

/// Lightweight 14pt accent/ink arc spinner (0.9s/turn; static soft pulse under Reduce Motion).
struct CompactRingSpinner: View {
  let color: Color
  var size: CGFloat = 14

  @State private var spinning = false
  @State private var pulseOpacity: Double = 0.45
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    ZStack {
      Circle()
        .stroke(color.opacity(0.20), lineWidth: 1.8)
      Circle()
        .trim(from: 0, to: 0.68)
        .stroke(color, style: StrokeStyle(lineWidth: 1.8, lineCap: .round))
        .rotationEffect(.degrees(spinning ? 360 : 0))
    }
    .frame(width: size, height: size)
    .opacity(reduceMotion ? pulseOpacity : 1.0)
    .onAppear {
      if reduceMotion {
        withAnimation(.easeInOut(duration: 0.9).repeatForever(autoreverses: true)) {
          pulseOpacity = 0.9
        }
      } else {
        withAnimation(.linear(duration: 0.9).repeatForever(autoreverses: false)) {
          spinning = true
        }
      }
    }
  }
}

/// Turns an action-meaningful icon (e.g. `.refresh` on Sync) from the moment of tap:
/// completes at least 1 whole 360° turn (`640ms`) even if the action finishes instantly,
/// keeps turning smoothly while active, and always settles cleanly on a whole turn.
struct TurningActionIcon: View {
  let icon: KubaiLineName
  let isActive: Bool
  var size: CGFloat = 17
  var strokeWidth: CGFloat = 1.95

  @State private var angle: Double = 0
  @State private var turnTask: Task<Void, Never>?
  @State private var active = false
  @State private var pulseOpacity: Double = 1.0
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    KubaiLineIcon(icon, size: size, strokeWidth: strokeWidth)
      .rotationEffect(.degrees(reduceMotion ? 0 : angle))
      .opacity(reduceMotion ? pulseOpacity : 1.0)
      .onAppear { updateActivity(isActive) }
      .onChange(of: isActive) { updateActivity($0) }
      .onChange(of: reduceMotion) { _ in
        resetMotion()
        updateActivity(isActive)
      }
      .onDisappear { resetMotion() }
  }

  private func updateActivity(_ isActive: Bool) {
    active = isActive
    if reduceMotion {
      let animation: Animation = isActive
        ? .easeInOut(duration: 0.7).repeatForever(autoreverses: true)
        : .easeOut(duration: 0.18)
      withAnimation(animation) {
        pulseOpacity = isActive ? 0.45 : 1
      }
      return
    }

    guard isActive, turnTask == nil else { return }
    turnTask = Task { @MainActor in
      withAnimation(.timingCurve(0.18, 0.0, 0.82, 1.0, duration: 0.64)) {
        angle += 360
      }
      try? await Task.sleep(for: .milliseconds(640))
      while active && !Task.isCancelled {
        withAnimation(.linear(duration: 0.60)) { angle += 360 }
        try? await Task.sleep(for: .milliseconds(600))
      }
      guard !Task.isCancelled else { return }
      turnTask = nil
      withTransaction(Transaction(animation: nil)) { angle = 0 }
    }
  }

  private func resetMotion() {
    turnTask?.cancel()
    turnTask = nil
    active = false
    withTransaction(Transaction(animation: nil)) {
      angle = 0
      pulseOpacity = 1
    }
  }
}

// MARK: - 11. Optimistic Rollback Double-Shake (`6pt` x 2 over `360ms`)

struct OptimisticShakeEffect: GeometryEffect {
  var shakes: CGFloat
  var animatableData: CGFloat {
    get { shakes }
    set { shakes = newValue }
  }

  func effectValue(size: CGSize) -> ProjectionTransform {
    let offset = sin(shakes * .pi * 4) * 6.0
    return ProjectionTransform(CGAffineTransform(translationX: offset, y: 0))
  }
}

// MARK: - 12. Preset 1f: Streaming AI Answer Card (Steps + Blur-Fade Text + Caret + Stop/Copy/Retry)

struct AIProcessingStep: Identifiable, Equatable {
  enum State: Equatable {
    case pending
    case active
    case done
    case failed
  }

  let id: String
  let title: String
  var state: State
}

/// Reserved-height AI response surface that shows progressive steps turning into checks,
/// streams answer text with a `2pt` accent caret, surfaces a `>10s` slow-wait notice,
/// and provides Stop while running or Copy / Retry when done.
struct StreamingAIAnswerCard: View {
  let title: String
  let steps: [AIProcessingStep]
  let text: String
  let isStreaming: Bool
  let errorMessage: String?
  let onStop: (() -> Void)?
  let onCopy: () -> Void
  let onRetry: () -> Void

  @State private var takingLonger = false
  @State private var slowTimerTask: Task<Void, Never>?
  @State private var caretVisible = true
  @State private var copied = false
  @State private var copyResetTask: Task<Void, Never>?
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      FlatSectionHeader(title: title)
      RigidCardContainer {
        VStack(alignment: .leading, spacing: 12) {
          if !steps.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
              ForEach(steps) { step in
                HStack(spacing: 8) {
                  stepIndicator(step.state)
                    .frame(width: 16, height: 16)
                  StableWeightLabel(
                    step.title,
                    font: .system(size: 13, weight: .regular),
                    activeFont: .system(size: 13, weight: .medium),
                    isActive: step.state == .active
                  )
                  .foregroundStyle(stepColor(step.state))
                }
              }
            }
          }

          if let errorMessage, !errorMessage.isEmpty {
            HStack(spacing: 8) {
              KubaiLineIcon(.alert, size: 15, strokeWidth: 2.0)
                .foregroundStyle(AppDesign.danger)
              Text(errorMessage)
                .font(.footnote)
                .foregroundStyle(AppDesign.danger)
                .fixedSize(horizontal: false, vertical: true)
            }
          } else if !text.isEmpty {
            HStack(alignment: .lastTextBaseline, spacing: 2) {
              Text(text)
                .font(.system(size: 15))
                .lineSpacing(6)
                .foregroundStyle(AppDesign.ink)
                .textSelection(.enabled)

              // Keep 2pt caret mounted so ending streaming never changes text wrap width.
              RoundedRectangle(cornerRadius: 1)
                .fill(AppDesign.accent)
                .frame(width: 2, height: 16)
                .opacity(isStreaming ? (caretVisible || reduceMotion ? 1 : 0.15) : 0)
                .accessibilityHidden(true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
          } else if isStreaming {
            VStack(alignment: .leading, spacing: 8) {
              SkeletonBlock(height: 12, cornerRadius: 6)
              SkeletonBlock(height: 12, cornerRadius: 6)
                .padding(.trailing, 54)
            }
            .padding(.top, 2)
          }

          AnimatedHeightReveal(isExpanded: takingLonger && isStreaming) {
            Text("响应时间较长，仍在处理中…")
              .font(.caption)
              .foregroundStyle(AppDesign.inkSecondary)
          }

          HStack(spacing: 8) {
            if isStreaming {
              if let onStop {
                Button {
                  AppHaptics.selection()
                  onStop()
                } label: {
                  HStack(spacing: 5) {
                    KubaiLineIcon(.stop, size: 13, strokeWidth: 2.0)
                    Text("停止")
                      .font(.caption.weight(.semibold))
                  }
                  .foregroundStyle(AppDesign.danger)
                  .padding(.horizontal, 12)
                  .padding(.vertical, 6)
                  .liquidGlassCapsule(interactive: true, tint: AppDesign.danger)
                  .frame(minWidth: 44, minHeight: 44, alignment: .leading)
                  .contentShape(Rectangle())
                }
                .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
              }
            } else {
              if !text.isEmpty {
                Button {
                  AppHaptics.selection()
                  onCopy()
                  copied = true
                  VoiceOverAnnouncer.announce(NSLocalizedString("已复制", comment: ""))
                  copyResetTask?.cancel()
                  copyResetTask = Task { @MainActor in
                    try? await Task.sleep(for: .milliseconds(1500))
                    guard !Task.isCancelled else { return }
                    copied = false
                  }
                } label: {
                  InlineCopyFeedbackLabel(copied: copied, title: NSLocalizedString("复制", comment: ""))
                    .foregroundStyle(copied ? AppDesign.success : AppDesign.accent)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .liquidGlassCapsule(interactive: true, tint: copied ? AppDesign.success : AppDesign.accent)
                    .frame(minWidth: 44, minHeight: 44, alignment: .leading)
                    .contentShape(Rectangle())
                }
                .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
                .accessibilityLabel(copied ? NSLocalizedString("已复制", comment: "") : NSLocalizedString("复制", comment: ""))
              }

              Button {
                AppHaptics.selection()
                onRetry()
              } label: {
                Text("重试")
                  .font(.caption.weight(.semibold))
                  .foregroundStyle(AppDesign.ink)
                  .padding(.horizontal, 12)
                  .padding(.vertical, 6)
                  .liquidGlassCapsule(interactive: true)
                  .frame(minWidth: 44, minHeight: 44, alignment: .leading)
                  .contentShape(Rectangle())
              }
              .buttonStyle(LiquidGlassPressButtonStyle(showPressOverlay: false))
            }
            Spacer(minLength: 0)
          }
          .frame(minHeight: 44)
        }
        .padding(16)
        .frame(maxWidth: .infinity, minHeight: 132, alignment: .topLeading)
        .animation(AppDesign.Motion.resolve(AppDesign.Motion.easeOutDefault, reduceMotion: reduceMotion), value: text)
        .animation(AppDesign.Motion.resolve(AppDesign.Motion.easeOutDefault, reduceMotion: reduceMotion), value: errorMessage)
      }
    }
    .onAppear {
      syncTimers(streaming: isStreaming)
    }
    .onChange(of: isStreaming) { streaming in
      syncTimers(streaming: streaming)
    }
    .onChange(of: reduceMotion) { _ in
      updateCaret(streaming: isStreaming)
    }
    .onDisappear {
      slowTimerTask?.cancel()
      slowTimerTask = nil
      copyResetTask?.cancel()
      copyResetTask = nil
      copied = false
      updateCaret(streaming: false)
    }
  }

  private func syncTimers(streaming: Bool) {
    slowTimerTask?.cancel()
    slowTimerTask = nil
    if takingLonger {
      withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.accordionClose, reduceMotion: reduceMotion)) {
        takingLonger = false
      }
    }
    updateCaret(streaming: streaming)
    guard streaming else { return }
    slowTimerTask = Task { @MainActor in
      try? await Task.sleep(for: .seconds(10))
      guard !Task.isCancelled, isStreaming else { return }
      withAnimation(.easeOut(duration: 0.2)) {
        takingLonger = true
      }
    }
  }

  private func updateCaret(streaming: Bool) {
    withTransaction(Transaction(animation: nil)) { caretVisible = true }
    if streaming && !reduceMotion {
      withAnimation(.easeInOut(duration: 0.55).repeatForever(autoreverses: true)) {
        caretVisible = false
      }
    }
  }

  @ViewBuilder
  private func stepIndicator(_ state: AIProcessingStep.State) -> some View {
    switch state {
    case .pending:
      Circle()
        .stroke(AppDesign.inkTertiary, lineWidth: 1.5)
        .frame(width: 14, height: 14)
    case .active:
      CompactRingSpinner(color: AppDesign.accent, size: 14)
    case .done:
      KubaiLineIcon(.checkCircle, size: 15, strokeWidth: 2.1)
        .foregroundStyle(AppDesign.success)
    case .failed:
      KubaiLineIcon(.alert, size: 15, strokeWidth: 2.0)
        .foregroundStyle(AppDesign.danger)
    }
  }

  private func stepColor(_ state: AIProcessingStep.State) -> Color {
    switch state {
    case .pending: return AppDesign.inkTertiary
    case .active: return AppDesign.ink
    case .done: return AppDesign.inkSecondary
    case .failed: return AppDesign.danger
    }
  }
}

// MARK: - View Extensions

extension View {
  func backgroundRecession(_ isRecessed: Bool) -> some View {
    modifier(BackgroundRecessionModifier(isRecessed: isRecessed))
  }

  func backgroundRecession(progress: CGFloat, interactive: Bool = false) -> some View {
    modifier(BackgroundRecessionModifier(progress: progress, interactive: interactive))
  }

  func staggeredEntrance(index: Int, stepSeconds: Double = AppDesign.Motion.listStaggerStep) -> some View {
    modifier(StaggeredEntranceModifier(index: index, stepSeconds: stepSeconds))
  }

  func sheetContentEntrance() -> some View {
    modifier(SheetContentEntranceModifier())
  }

  /// Attaches `matchedGeometryEffect` only when Reduce Motion is off so Reduce Motion
  /// strictly removes displacement/scaling and keeps pure ~150ms opacity cross-fades.
  @ViewBuilder
  func matchedGeometryIfMotion<ID: Hashable>(
    id: ID,
    in namespace: Namespace.ID,
    properties: MatchedGeometryProperties = .frame,
    anchor: UnitPoint = .center,
    isSource: Bool = true,
    reduceMotion: Bool
  ) -> some View {
    if reduceMotion {
      self
    } else {
      self.matchedGeometryEffect(id: id, in: namespace, properties: properties, anchor: anchor, isSource: isSource)
    }
  }
}

// MARK: - 13. Zero-Shift Inline Copy Feedback Label (`copy` <-> `check` Cross-Fade)

struct InlineCopyFeedbackLabel: View {
  let copied: Bool
  let title: String
  var copiedTitle: String? = nil
  var iconSize: CGFloat = 13
  var strokeWidth: CGFloat = 2.0
  var font: Font = .caption.weight(.semibold)

  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var resolvedCopiedTitle: String {
    copiedTitle ?? NSLocalizedString("已复制", comment: "")
  }

  var body: some View {
    ZStack {
      // Hidden width probes reserve the wider label so toggling never shifts neighboring buttons.
      HStack(spacing: 5) {
        KubaiLineIcon(.copy, size: iconSize, strokeWidth: strokeWidth)
        Text(title).font(font).lineLimit(1)
      }
      .hidden()
      .accessibilityHidden(true)

      HStack(spacing: 5) {
        KubaiLineIcon(.check, size: iconSize, strokeWidth: strokeWidth + 0.3)
        Text(resolvedCopiedTitle).font(font).lineLimit(1)
      }
      .hidden()
      .accessibilityHidden(true)

      HStack(spacing: 5) {
        ZStack {
          KubaiLineIcon(.copy, size: iconSize, strokeWidth: strokeWidth)
            .opacity(copied ? 0 : 1)
          KubaiLineIcon(.check, size: iconSize, strokeWidth: strokeWidth + 0.3)
            .opacity(copied ? 1 : 0)
        }
        .frame(width: iconSize + 1, height: iconSize + 1)

        Text(copied ? resolvedCopiedTitle : title)
          .font(font)
          .lineLimit(1)
      }
    }
    .animation(reduceMotion ? .easeOut(duration: 0.12) : .easeOut(duration: 0.16), value: copied)
  }
}
