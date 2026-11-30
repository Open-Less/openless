import Combine
import Metal
import MetalKit
import QuartzCore
import SwiftUI
import UIKit
import simd

// MARK: - Peel Delete Coordinator

/// Coordinates GPU-accelerated 3D sticker-peel delete animations and sibling row reactions
/// across OpenLess iOS card lists (History cards, My Styles cards, etc.).
///
/// - Caps active GPU peel animations at `maxConcurrentEffects` (3).
/// - Synchronously snapshots cards via `ImageRenderer` at native display scale.
/// - Tracks per-scope neighbor tug/ring reactions without triggering layout changes.
/// - Supports immediate Undo cancellation (`cancel(itemIDs:)` / `cancelAll()`).
/// - Cleans up completed peels automatically and releases all transient GPU resources when idle.
@MainActor
final class PeelDeleteCoordinator: ObservableObject {
  static let shared = PeelDeleteCoordinator()

  // MARK: Motion & Timing Tokens

  static let maxConcurrentEffects: Int = 3
  static let pullDuration: TimeInterval = 0.62
  static let totalDuration: TimeInterval = 1.20
  static let cleanupDelay: TimeInterval = 1.25
  static let fallbackFadeDuration: Double = 0.22
  static let fallbackShrinkScale: CGFloat = 0.96

  /// Delay before collapsing the vacated list slot (just after release at 0.62s).
  static let gapCloseDelay: Duration = .milliseconds(640)

  /// 520ms gap-close spring matching the `1 - exp(-7t) * cos(6t)` curve feel.
  static let gapCloseSpring = Animation.spring(response: 0.52, dampingFraction: 0.76)

  // MARK: Models

  struct ActivePeel: Identifiable {
    let id: UUID
    let itemID: String
    let scope: String
    let itemIndex: Int
    let frameInOverlay: CGRect
    let cornerRadius: CGFloat
    let backTint: Color
    let backColorRGB: SIMD3<Float>
    let isDark: Bool
    let snapshot: CGImage
    let startTime: TimeInterval
    let duration: TimeInterval
    let scaleFactorK: Float
  }

  struct NeighborReaction: Identifiable, Equatable {
    let id: UUID
    let itemID: String
    let scope: String
    let deletedIndex: Int
    let originTime: TimeInterval
    let duration: TimeInterval
    let scaleFactorK: CGFloat
  }

  // MARK: Published State

  @Published private(set) var activeEffects: [ActivePeel] = []
  @Published private(set) var neighborReactions: [String: [NeighborReaction]] = [:]

  // MARK: Non-Published High-Frequency State

  /// Per-effect scroll offset delta accumulated via `scrollOffsetChanged(scope:deltaY:)`.
  /// Kept non-published so scrolling updates Metal frames without invalidating SwiftUI views.
  private var scrollDeltaByEffectID: [UUID: CGFloat] = [:]
  private var cleanupTasks: [UUID: Task<Void, Never>] = [:]

  init() {}

  // MARK: Public API

  var isPeeling: Bool { !activeEffects.isEmpty }

  func isPeeling(itemID: String) -> Bool {
    activeEffects.contains { $0.itemID == itemID }
  }

  /// Attempts to start a GPU sticker-peel departure animation for the given card.
  ///
  /// Returns `false` (so the caller should fall back to a 220ms fade + 4% shrink) when:
  /// - `reduceMotion` is enabled,
  /// - 3 concurrent peel effects are already running,
  /// - `frameInOverlay` is smaller than 40×40pt or non-finite,
  /// - Metal device / shader pipeline is unavailable, or
  /// - synchronous `ImageRenderer` snapshot fails.
  @discardableResult
  func triggerPeel<Card: View>(
    itemID: String,
    scope: String,
    itemIndex: Int,
    frameInOverlay: CGRect,
    cornerRadius: CGFloat = AppDesign.Radius.card,
    backTint: Color = AppDesign.accent,
    colorScheme: ColorScheme,
    reduceMotion: Bool,
    cardSnapshotView: Card
  ) -> Bool {
    guard !reduceMotion else { return false }
    guard frameInOverlay.width.isFinite,
      frameInOverlay.height.isFinite,
      frameInOverlay.minX.isFinite,
      frameInOverlay.minY.isFinite,
      frameInOverlay.width >= 40,
      frameInOverlay.height >= 40
    else {
      return false
    }

    // Replace any stale peel for the same item before enforcing the concurrency cap.
    if activeEffects.contains(where: { $0.itemID == itemID }) {
      cancel(itemIDs: [itemID])
    }

    guard activeEffects.count < Self.maxConcurrentEffects else { return false }
    guard PeelMetalResources.shared != nil else { return false }

    let scale = Self.currentDisplayScale()
    let snapshotRoot = cardSnapshotView
      .frame(width: frameInOverlay.width, height: frameInOverlay.height)
      .environment(\.colorScheme, colorScheme)

    let renderer = ImageRenderer(content: snapshotRoot)
    renderer.proposedSize = ProposedViewSize(frameInOverlay.size)
    renderer.scale = scale

    guard let cgImage = renderer.cgImage, cgImage.width > 0, cgImage.height > 0 else {
      return false
    }

    let isDark = colorScheme == .dark
    let effectID = UUID()
    let now = CACurrentMediaTime()
    let area = Float(frameInOverlay.width * frameInOverlay.height)
    let scaleK = PeelMath.clamp(sqrtf(area / (432.0 * 130.0)), 0.6, 1.4)
    let tunedBackRGB = PeelColorTuning.tunedBackRGB(from: backTint, isDark: isDark)

    let effect = ActivePeel(
      id: effectID,
      itemID: itemID,
      scope: scope,
      itemIndex: itemIndex,
      frameInOverlay: frameInOverlay,
      cornerRadius: cornerRadius,
      backTint: backTint,
      backColorRGB: tunedBackRGB,
      isDark: isDark,
      snapshot: cgImage,
      startTime: now,
      duration: Self.totalDuration,
      scaleFactorK: scaleK
    )

    let reaction = NeighborReaction(
      id: effectID,
      itemID: itemID,
      scope: scope,
      deletedIndex: itemIndex,
      originTime: now,
      duration: Self.totalDuration,
      scaleFactorK: CGFloat(scaleK)
    )

    scrollDeltaByEffectID[effectID] = 0
    activeEffects.append(effect)
    neighborReactions[scope, default: []].append(reaction)

    cleanupTasks[effectID] = Task { [weak self] in
      try? await Task.sleep(for: .seconds(Self.cleanupDelay))
      guard !Task.isCancelled else { return }
      self?.removeEffect(id: effectID)
    }

    return true
  }

  /// Immediately cancels any running peel animations and neighbor reactions for the given item IDs
  /// (e.g. when the user taps Undo so the restored card appears cleanly with zero lingering overlay).
  func cancel(itemIDs: Set<String>) {
    guard !itemIDs.isEmpty else { return }

    let removedIDs = Set(activeEffects.filter { itemIDs.contains($0.itemID) }.map(\.id))
    for id in removedIDs {
      cleanupTasks.removeValue(forKey: id)?.cancel()
      scrollDeltaByEffectID.removeValue(forKey: id)
    }
    if !removedIDs.isEmpty {
      activeEffects.removeAll { removedIDs.contains($0.id) }
    }

    var updatedReactions = neighborReactions
    var reactionsChanged = false
    for (scope, list) in updatedReactions {
      let filtered = list.filter { !itemIDs.contains($0.itemID) }
      if filtered.count != list.count {
        reactionsChanged = true
        if filtered.isEmpty {
          updatedReactions.removeValue(forKey: scope)
        } else {
          updatedReactions[scope] = filtered
        }
      }
    }
    if reactionsChanged {
      neighborReactions = updatedReactions
    }
  }

  /// Immediately cancels all running peel effects and neighbor reactions.
  func cancelAll() {
    for task in cleanupTasks.values {
      task.cancel()
    }
    cleanupTasks.removeAll()
    scrollDeltaByEffectID.removeAll()
    if !activeEffects.isEmpty {
      activeEffects.removeAll()
    }
    if !neighborReactions.isEmpty {
      neighborReactions.removeAll()
    }
  }

  /// Synchronizes active peels in `scope` with vertical list scrolling.
  ///
  /// Pass the incremental scroll-offset change `deltaY` (positive when scrolling downward so
  /// content moves upward on screen, matching `ScrollOffsetTracker` / `UIScrollView.contentOffset.y`).
  func scrollOffsetChanged(scope: String, deltaY: CGFloat) {
    guard deltaY != 0, deltaY.isFinite else { return }
    for effect in activeEffects where effect.scope == scope {
      scrollDeltaByEffectID[effect.id, default: 0] += deltaY
    }
  }

  /// Returns the accumulated scroll-offset delta for a running peel effect.
  func scrollDeltaY(for effectID: UUID) -> CGFloat {
    scrollDeltaByEffectID[effectID] ?? 0
  }

  /// Returns whether any neighbor reaction is currently active in `scope`.
  func hasActiveReaction(scope: String) -> Bool {
    guard let list = neighborReactions[scope], !list.isEmpty else { return false }
    return true
  }

  /// Returns whether a sibling row at `itemIndex` inside `scope` should actively animate.
  func hasActiveReaction(scope: String, forIndex itemIndex: Int) -> Bool {
    guard let list = neighborReactions[scope], !list.isEmpty else { return false }
    return list.contains { reaction in
      let dist = abs(itemIndex - reaction.deletedIndex)
      return dist > 0 && dist <= 6
    }
  }

  /// Computes the live vertical tug & release spring-ring offset (in points) for a sibling row.
  ///
  /// - During pull (`0 ..< 0.62s`): smoothly tugs up to `6pt * k / |idx - deletedIndex|` toward
  ///   the peeling sticker.
  /// - After release (`0.62 ..< 1.20s`): rings back via `exp(-7t) * cos(26t)`.
  func neighborOffsetY(
    scope: String,
    itemIndex: Int,
    at now: TimeInterval = CACurrentMediaTime()
  ) -> CGFloat {
    guard let list = neighborReactions[scope], !list.isEmpty else { return 0 }
    var totalOffset: CGFloat = 0
    for reaction in list {
      let elapsed = now - reaction.originTime
      guard elapsed >= 0, elapsed < reaction.duration else { continue }
      let dist = itemIndex - reaction.deletedIndex
      guard dist != 0, abs(dist) <= 6 else { continue }
      let weight = 1.0 / CGFloat(max(1, abs(dist)))
      let sign: CGFloat = dist > 0 ? -1.0 : 1.0
      let amplitude = 6.0 * reaction.scaleFactorK * weight
      if elapsed < Self.pullDuration {
        let p = min(max(elapsed / Self.pullDuration, 0.0), 1.0)
        totalOffset += sign * amplitude * CGFloat(sin(p * .pi * 0.5) * p)
      } else {
        let dt = elapsed - Self.pullDuration
        totalOffset += sign * amplitude * CGFloat(exp(-7.0 * dt) * cos(26.0 * dt))
      }
    }
    return abs(totalOffset) > 0.05 ? totalOffset : 0
  }

  /// Safety cleanup for effects whose wall-clock duration has already passed (e.g. after app backgrounding).
  func pruneExpiredEffects(at now: TimeInterval = CACurrentMediaTime()) {
    let expiredIDs = activeEffects
      .filter { now - $0.startTime >= $0.duration + 0.05 }
      .map(\.id)
    for id in expiredIDs {
      removeEffect(id: id)
    }
  }

  // MARK: Private Helpers

  private func removeEffect(id: UUID) {
    cleanupTasks.removeValue(forKey: id)?.cancel()
    scrollDeltaByEffectID.removeValue(forKey: id)
    activeEffects.removeAll { $0.id == id }

    var updatedReactions = neighborReactions
    var reactionsChanged = false
    for (scope, list) in updatedReactions {
      let filtered = list.filter { $0.id != id }
      if filtered.count != list.count {
        reactionsChanged = true
        if filtered.isEmpty {
          updatedReactions.removeValue(forKey: scope)
        } else {
          updatedReactions[scope] = filtered
        }
      }
    }
    if reactionsChanged {
      neighborReactions = updatedReactions
    }
  }

  private static func currentDisplayScale() -> CGFloat {
    let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
    let activeScene = scenes.first { $0.activationState == .foregroundActive } ?? scenes.first
    let scale = activeScene?.screen.scale ?? 2.0
    return max(1.0, min(3.0, scale))
  }
}

// MARK: - Neighbor Reaction Modifier

/// Lightweight SwiftUI modifier that applies a pure `.offset(y:)` magnetic tug & release ring
/// to sibling rows while a peel deletion is active in the same list `scope`.
///
/// - Never alters layout or blocks touch input.
/// - Pauses `TimelineView` completely when idle or far from the deleted row.
/// - Disabled automatically under Reduce Motion.
struct PeelNeighborModifier: ViewModifier {
  @ObservedObject var coordinator: PeelDeleteCoordinator
  let scope: String
  let itemIndex: Int
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  init(
    coordinator: PeelDeleteCoordinator = .shared,
    scope: String,
    itemIndex: Int
  ) {
    self.coordinator = coordinator
    self.scope = scope
    self.itemIndex = itemIndex
  }

  func body(content: Content) -> some View {
    let isReacting = !reduceMotion && coordinator.hasActiveReaction(scope: scope, forIndex: itemIndex)
    TimelineView(.animation(paused: !isReacting)) { _ in
      let offsetY = isReacting
        ? coordinator.neighborOffsetY(scope: scope, itemIndex: itemIndex)
        : 0
      content.offset(y: offsetY)
    }
  }
}

extension View {
  /// Applies sibling magnetic tug and release ring reactions for peel deletions in `scope`.
  func peelNeighborReaction(
    coordinator: PeelDeleteCoordinator = .shared,
    scope: String,
    itemIndex: Int
  ) -> some View {
    modifier(PeelNeighborModifier(coordinator: coordinator, scope: scope, itemIndex: itemIndex))
  }

  /// Mounts a non-interactive transparent Metal overlay aligned to this view's coordinate space.
  func peelDeleteOverlay(
    coordinator: PeelDeleteCoordinator = .shared,
    scope: String? = nil
  ) -> some View {
    overlay {
      PeelMetalOverlayView(coordinator: coordinator, scope: scope)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
  }
}

// MARK: - GPU Metal Overlay View

/// Transparent, non-interactive `MTKView` host that renders active 3D sticker-peel effects.
///
/// Pauses, hides, and releases all transient GPU textures/buffers whenever
/// `coordinator.activeEffects` is empty (zero GPU rendering while idle).
struct PeelMetalOverlayView: UIViewRepresentable {
  @ObservedObject var coordinator: PeelDeleteCoordinator
  let scope: String?

  init(coordinator: PeelDeleteCoordinator = .shared, scope: String? = nil) {
    self.coordinator = coordinator
    self.scope = scope
  }

  private var scopedEffects: [PeelDeleteCoordinator.ActivePeel] {
    guard let scope else { return coordinator.activeEffects }
    return coordinator.activeEffects.filter { $0.scope == scope }
  }

  func makeCoordinator() -> Renderer {
    Renderer(coordinator: coordinator)
  }

  func makeUIView(context: Context) -> MTKView {
    let effects = scopedEffects
    let idle = effects.isEmpty
    let device = idle ? nil : PeelMetalResources.shared?.device
    let view = MTKView(frame: .zero, device: device)
    view.isOpaque = false
    view.backgroundColor = .clear
    view.layer.isOpaque = false
    view.isUserInteractionEnabled = false
    view.clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 0)
    view.colorPixelFormat = .bgra8Unorm
    view.framebufferOnly = true
    view.preferredFramesPerSecond = 120
    view.enableSetNeedsDisplay = false
    view.delegate = context.coordinator

    view.isPaused = idle
    view.isHidden = idle
    context.coordinator.syncEffects(effects, in: view)
    return view
  }

  func updateUIView(_ uiView: MTKView, context: Context) {
    let effects = scopedEffects
    context.coordinator.coordinator = coordinator
    context.coordinator.syncEffects(effects, in: uiView)

    let idle = effects.isEmpty
    if idle {
      uiView.isPaused = true
      uiView.isHidden = true
      context.coordinator.releaseTransientResources()
    } else {
      if uiView.device == nil, let device = PeelMetalResources.shared?.device {
        uiView.device = device
      }
      uiView.isHidden = false
      uiView.isPaused = false
    }
  }

  static func dismantleUIView(_ uiView: MTKView, coordinator: Renderer) {
    uiView.isPaused = true
    uiView.isHidden = true
    uiView.delegate = nil
    coordinator.releaseTransientResources()
  }

  // MARK: Metal Renderer Delegate

  @MainActor
  final class Renderer: NSObject, MTKViewDelegate {
    weak var coordinator: PeelDeleteCoordinator?

    private var instances: [UUID: PeelRuntimeInstance] = [:]
    private var orderedIDs: [UUID] = []

    /// Triple-buffered shared GPU vertex buffers to avoid CPU/GPU overwrite hazards.
    private var stickerVertexBuffers: [MTLBuffer?] = [nil, nil, nil]
    private var stickerVertexCapacities: [Int] = [0, 0, 0]
    private var shadowVertexBuffers: [MTLBuffer?] = [nil, nil, nil]
    private var shadowVertexCapacities: [Int] = [0, 0, 0]
    private var frameRingIndex: Int = 0

    /// Half-resolution offscreen MAX-blended shadow maps (at most 3 concurrent peels).
    private var shadowTextures: [MTLTexture] = []
    private var shadowTextureSize: SIMD2<Int> = .zero

    init(coordinator: PeelDeleteCoordinator) {
      self.coordinator = coordinator
      super.init()
    }

    func syncEffects(_ effects: [PeelDeleteCoordinator.ActivePeel], in view: MTKView) {
      let activeIDSet = Set(effects.map(\.id))

      // Drop completed or Undo-cancelled peel instances and their textures immediately.
      for existingID in Array(instances.keys) where !activeIDSet.contains(existingID) {
        instances.removeValue(forKey: existingID)
      }

      orderedIDs = effects.map(\.id)

      guard !effects.isEmpty, let resources = PeelMetalResources.shared else { return }

      for effect in effects where instances[effect.id] == nil {
        let localFrame = view.window != nil
          ? view.convert(effect.frameInOverlay, from: nil)
          : effect.frameInOverlay
        if let runtime = PeelRuntimeInstance(
          effect: effect,
          localFrame: localFrame,
          device: resources.device
        ) {
          instances[effect.id] = runtime
        }
      }
    }

    func releaseTransientResources() {
      instances.removeAll()
      orderedIDs.removeAll()
      shadowTextures.removeAll()
      shadowTextureSize = .zero
      stickerVertexBuffers = [nil, nil, nil]
      stickerVertexCapacities = [0, 0, 0]
      shadowVertexBuffers = [nil, nil, nil]
      shadowVertexCapacities = [0, 0, 0]
    }

    func mtkView(_ view: MTKView, drawableSizeWillChange size: CGSize) {
      // Shadow textures resize lazily on the next active draw frame.
      shadowTextures.removeAll()
      shadowTextureSize = .zero
    }

    func draw(in view: MTKView) {
      guard let resources = PeelMetalResources.shared,
        let coordinator
      else {
        view.isPaused = true
        view.isHidden = true
        return
      }

      let activeIDs = orderedIDs.filter { instances[$0] != nil }
      guard !activeIDs.isEmpty else {
        view.isPaused = true
        view.isHidden = true
        releaseTransientResources()
        return
      }

      let viewportW = Float(view.bounds.width)
      let viewportH = Float(view.bounds.height)
      let drawableW = Int(view.drawableSize.width)
      let drawableH = Int(view.drawableSize.height)
      guard viewportW > 1, viewportH > 1, drawableW > 1, drawableH > 1 else { return }

      guard let renderPassDescriptor = view.currentRenderPassDescriptor,
        let drawable = view.currentDrawable,
        let commandBuffer = resources.commandQueue.makeCommandBuffer()
      else {
        return
      }

      let now = CACurrentMediaTime()
      let viewport = SIMD2<Float>(viewportW, viewportH)

      // Advance CPU peel kinematics for all active peels and compute total dynamic buffer sizes.
      var prepared: [PreparedPeelDraw] = []
      prepared.reserveCapacity(activeIDs.count)
      var totalStickerVerts = 0
      var totalShadowVerts = 0
      var allExpired = true

      for id in activeIDs {
        guard let inst = instances[id] else { continue }
        let elapsed = Float(max(0.0, now - inst.startTime))
        if elapsed < inst.duration + 0.05 {
          allExpired = false
        }
        let scrollDeltaY = Float(coordinator.scrollDeltaY(for: id))
        let state = inst.evaluate(at: elapsed, scrollDeltaY: scrollDeltaY)

        let stuckVerts = inst.stuckCells.count * 6
        let flapVerts = inst.flapCells.count * 6
        let shadowVerts = (state.stickerAlpha > 0.005 ? inst.flapCells.count * 6 : 0)

        prepared.append(
          PreparedPeelDraw(
            instance: inst,
            frameState: state,
            stuckVertexOffset: totalStickerVerts,
            stuckVertexCount: state.stickerAlpha > 0.005 ? stuckVerts : 0,
            flapVertexOffset: totalStickerVerts + (state.stickerAlpha > 0.005 ? stuckVerts : 0),
            flapVertexCount: state.stickerAlpha > 0.005 ? flapVerts : 0,
            shadowVertexOffset: totalShadowVerts,
            shadowVertexCount: shadowVerts
          )
        )

        if state.stickerAlpha > 0.005 {
          totalStickerVerts += stuckVerts + flapVerts
          totalShadowVerts += shadowVerts
        }
      }

      let slot = frameRingIndex
      frameRingIndex = (frameRingIndex + 1) % 3

      // Pack vertex data directly into triple-buffered GPU-visible shared buffers.
      let stickerBuffer = ensureStickerBuffer(
        slot: slot,
        requiredCount: totalStickerVerts,
        device: resources.device
      )
      let shadowBuffer = ensureShadowBuffer(
        slot: slot,
        requiredCount: totalShadowVerts,
        device: resources.device
      )

      if let stickerBuffer, totalStickerVerts > 0 {
        let basePtr = stickerBuffer.contents().bindMemory(
          to: StickerVertex.self,
          capacity: totalStickerVerts
        )
        for item in prepared {
          if item.stuckVertexCount > 0 {
            item.instance.packStickerCells(
              item.instance.stuckCells,
              into: basePtr.advanced(by: item.stuckVertexOffset)
            )
          }
          if item.flapVertexCount > 0 {
            item.instance.packStickerCells(
              item.instance.flapCells,
              into: basePtr.advanced(by: item.flapVertexOffset)
            )
          }
        }
      }

      if let shadowBuffer, totalShadowVerts > 0 {
        let basePtr = shadowBuffer.contents().bindMemory(
          to: ShadowVertex.self,
          capacity: totalShadowVerts
        )
        for item in prepared where item.shadowVertexCount > 0 {
          item.instance.packShadowCells(
            item.instance.flapCells,
            into: basePtr.advanced(by: item.shadowVertexOffset)
          )
        }
      }

      // Pre-pass: render each peel's half-resolution MAX-blended cast shadow map before opening
      // the main render encoder so the 3x main drawable requires only ONE clear/store tile pass.
      ensureShadowTextures(
        count: prepared.count,
        drawableWidth: drawableW,
        drawableHeight: drawableH,
        device: resources.device
      )

      if let shadowBuffer {
        for (index, item) in prepared.enumerated()
        where item.shadowVertexCount > 0 && index < shadowTextures.count {
          let shadowTex = shadowTextures[index]
          let shadowPass = MTLRenderPassDescriptor()
          shadowPass.colorAttachments[0].texture = shadowTex
          shadowPass.colorAttachments[0].loadAction = .clear
          shadowPass.colorAttachments[0].storeAction = .store
          shadowPass.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 0)

          if let shadowEncoder = commandBuffer.makeRenderCommandEncoder(descriptor: shadowPass) {
            var uniforms = ShadowUniforms(
              viewport: viewport,
              cardSize: SIMD2<Float>(item.instance.width, item.instance.height),
              cornerSpan: item.instance.cornerSpan,
              cornerExponent: item.instance.cornerExponent,
              isDark: item.instance.isDark ? 1.0 : 0.0,
              alpha: item.frameState.stickerAlpha
            )
            shadowEncoder.setRenderPipelineState(resources.shadowPipeline)
            shadowEncoder.setVertexBuffer(
              shadowBuffer,
              offset: item.shadowVertexOffset * MemoryLayout<ShadowVertex>.stride,
              index: 0
            )
            shadowEncoder.setVertexBytes(&uniforms, length: MemoryLayout<ShadowUniforms>.stride, index: 1)
            shadowEncoder.setFragmentBytes(&uniforms, length: MemoryLayout<ShadowUniforms>.stride, index: 0)
            shadowEncoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: item.shadowVertexCount)
            shadowEncoder.endEncoding()
          }
        }
      }

      // Main Pass: draw every active peel in strict Section 6 order:
      // 1. Adhesive residue -> 2. Stuck portion + crease -> 3. Cast shadow blit -> 4. Sorted flap.
      renderPassDescriptor.colorAttachments[0].loadAction = .clear
      renderPassDescriptor.colorAttachments[0].storeAction = .store
      renderPassDescriptor.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 0)

      if let mainEncoder = commandBuffer.makeRenderCommandEncoder(descriptor: renderPassDescriptor) {
        for (index, item) in prepared.enumerated() {
          let inst = item.instance
          let state = item.frameState

          // PASS 1: Speckled 2pt adhesive residue on revealed stuck surface.
          if state.residueFade > 0.005 {
            var quadVerts: [SIMD2<Float>] = [
              SIMD2<Float>(0, 0),
              SIMD2<Float>(inst.width, 0),
              SIMD2<Float>(0, inst.height),
              SIMD2<Float>(0, inst.height),
              SIMD2<Float>(inst.width, 0),
              SIMD2<Float>(inst.width, inst.height),
            ]
            var uniforms = ResidueUniforms(
              origin: SIMD2<Float>(inst.originX, inst.originY - state.scrollDeltaY),
              viewport: viewport,
              cardSize: SIMD2<Float>(inst.width, inst.height),
              corner: SIMD2<Float>(inst.cornerX, inst.cornerY),
              dir: SIMD2<Float>(inst.dirX, inst.dirY),
              cornerSpan: inst.cornerSpan,
              cornerExponent: inst.cornerExponent,
              fold: state.fold,
              fade: state.residueFade,
              isDark: inst.isDark ? 1.0 : 0.0,
              pad0: 0
            )
            mainEncoder.setRenderPipelineState(resources.residuePipeline)
            mainEncoder.setVertexBytes(
              &quadVerts,
              length: quadVerts.count * MemoryLayout<SIMD2<Float>>.stride,
              index: 0
            )
            mainEncoder.setVertexBytes(&uniforms, length: MemoryLayout<ResidueUniforms>.stride, index: 1)
            mainEncoder.setFragmentBytes(&uniforms, length: MemoryLayout<ResidueUniforms>.stride, index: 0)
            mainEncoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 6)
          }

          var stickerUniforms = StickerUniforms(
            viewport: viewport,
            cardSize: SIMD2<Float>(inst.width, inst.height),
            backColorAndDark: SIMD4<Float>(
              inst.backColorRGB.x,
              inst.backColorRGB.y,
              inst.backColorRGB.z,
              inst.isDark ? 1.0 : 0.0
            ),
            focal: PeelMath.focalLength,
            cornerSpan: inst.cornerSpan,
            cornerExponent: inst.cornerExponent,
            alpha: state.stickerAlpha
          )

          // PASS 2: Unpeeled stuck card region with 16% crease darkening along the bend line.
          if let stickerBuffer, item.stuckVertexCount > 0 {
            mainEncoder.setRenderPipelineState(resources.stickerPipeline)
            mainEncoder.setVertexBuffer(
              stickerBuffer,
              offset: item.stuckVertexOffset * MemoryLayout<StickerVertex>.stride,
              index: 0
            )
            mainEncoder.setVertexBytes(
              &stickerUniforms,
              length: MemoryLayout<StickerUniforms>.stride,
              index: 1
            )
            mainEncoder.setFragmentBytes(
              &stickerUniforms,
              length: MemoryLayout<StickerUniforms>.stride,
              index: 0
            )
            mainEncoder.setFragmentTexture(inst.cardTexture, index: 0)
            mainEncoder.drawPrimitives(
              type: .triangle,
              vertexStart: 0,
              vertexCount: item.stuckVertexCount
            )
          }

          // PASS 3: Soft screen-space cast shadow blitted cleanly over background & stuck region.
          if item.shadowVertexCount > 0 && index < shadowTextures.count {
            mainEncoder.setRenderPipelineState(resources.blitPipeline)
            mainEncoder.setVertexBuffer(resources.fullscreenQuadBuffer, offset: 0, index: 0)
            mainEncoder.setFragmentTexture(shadowTextures[index], index: 0)
            mainEncoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 6)
          }

          // PASS 4: Curled / airborne flap cells painted back-to-front (stuck end -> free end).
          if let stickerBuffer, item.flapVertexCount > 0 {
            mainEncoder.setRenderPipelineState(resources.stickerPipeline)
            mainEncoder.setVertexBuffer(
              stickerBuffer,
              offset: item.flapVertexOffset * MemoryLayout<StickerVertex>.stride,
              index: 0
            )
            mainEncoder.setVertexBytes(
              &stickerUniforms,
              length: MemoryLayout<StickerUniforms>.stride,
              index: 1
            )
            mainEncoder.setFragmentBytes(
              &stickerUniforms,
              length: MemoryLayout<StickerUniforms>.stride,
              index: 0
            )
            mainEncoder.setFragmentTexture(inst.cardTexture, index: 0)
            mainEncoder.drawPrimitives(
              type: .triangle,
              vertexStart: 0,
              vertexCount: item.flapVertexCount
            )
          }
        }
        mainEncoder.endEncoding()
      }

      commandBuffer.present(drawable)
      commandBuffer.commit()

      if allExpired {
        Task { @MainActor [weak coordinator] in
          coordinator?.pruneExpiredEffects()
        }
      }
    }

    // MARK: Transient Buffer & Shadow Texture Pools

    private func ensureStickerBuffer(
      slot: Int,
      requiredCount: Int,
      device: MTLDevice
    ) -> MTLBuffer? {
      guard requiredCount > 0 else { return nil }
      if let existing = stickerVertexBuffers[slot], stickerVertexCapacities[slot] >= requiredCount {
        return existing
      }
      let newCap = max(requiredCount, stickerVertexCapacities[slot] * 2)
      let length = newCap * MemoryLayout<StickerVertex>.stride
      guard let buffer = device.makeBuffer(length: length, options: .storageModeShared) else {
        return nil
      }
      stickerVertexBuffers[slot] = buffer
      stickerVertexCapacities[slot] = newCap
      return buffer
    }

    private func ensureShadowBuffer(
      slot: Int,
      requiredCount: Int,
      device: MTLDevice
    ) -> MTLBuffer? {
      guard requiredCount > 0 else { return nil }
      if let existing = shadowVertexBuffers[slot], shadowVertexCapacities[slot] >= requiredCount {
        return existing
      }
      let newCap = max(requiredCount, shadowVertexCapacities[slot] * 2)
      let length = newCap * MemoryLayout<ShadowVertex>.stride
      guard let buffer = device.makeBuffer(length: length, options: .storageModeShared) else {
        return nil
      }
      shadowVertexBuffers[slot] = buffer
      shadowVertexCapacities[slot] = newCap
      return buffer
    }

    private func ensureShadowTextures(
      count: Int,
      drawableWidth: Int,
      drawableHeight: Int,
      device: MTLDevice
    ) {
      let halfW = max(1, (drawableWidth + 1) / 2)
      let halfH = max(1, (drawableHeight + 1) / 2)
      let targetSize = SIMD2<Int>(halfW, halfH)

      if shadowTextureSize != targetSize {
        shadowTextures.removeAll(keepingCapacity: true)
        shadowTextureSize = targetSize
      }

      while shadowTextures.count < count {
        let desc = MTLTextureDescriptor.texture2DDescriptor(
          pixelFormat: .r8Unorm,
          width: halfW,
          height: halfH,
          mipmapped: false
        )
        desc.usage = [.renderTarget, .shaderRead]
        desc.storageMode = .private
        guard let texture = device.makeTexture(descriptor: desc) else { break }
        shadowTextures.append(texture)
      }
    }
  }
}

// MARK: - Prepared Frame Draw Slice

private struct PreparedPeelDraw {
  let instance: PeelRuntimeInstance
  let frameState: PeelFrameState
  let stuckVertexOffset: Int
  let stuckVertexCount: Int
  let flapVertexOffset: Int
  let flapVertexCount: Int
  let shadowVertexOffset: Int
  let shadowVertexCount: Int
}

private struct PeelFrameState {
  let fold: Float
  let residueFade: Float
  let stickerAlpha: Float
  let scrollDeltaY: Float
}

// MARK: - Per-Peel CPU Physics & 5pt Mesh Instance

@MainActor
private final class PeelRuntimeInstance {
  struct GridPoint {
    var pos: SIMD3<Float>
    var local: SIMD2<Float>
    var normal: SIMD3<Float>
    var crease: Float
    var bendAng: Float
  }

  struct PreSortedCell {
    let i: Int
    let j: Int
    let projAvg: Float
  }

  let id: UUID
  let width: Float
  let height: Float
  let originX: Float
  let originY: Float
  let cornerSpan: Float
  let cornerExponent: Float
  let backColorRGB: SIMD3<Float>
  let isDark: Bool
  let startTime: TimeInterval
  let duration: Float
  let scaleFactorK: Float

  let cols: Int
  let rows: Int
  let stride: Int

  let cornerX: Float
  let cornerY: Float
  let dirX: Float
  let dirY: Float
  let perpX: Float
  let perpY: Float
  let maxProj: Float
  let reach: Float
  let spinAxis: SIMD3<Float>

  let cardTexture: MTLTexture

  /// Cells pre-sorted once by descending `projAvg` (equivalently ascending `e = fold - proj`).
  private let sortedCells: [PreSortedCell]
  private var grid: ContiguousArray<GridPoint>
  private var releaseGrid: ContiguousArray<GridPoint> = []
  private var released: Bool = false
  private var releaseCom: SIMD3<Float> = .zero
  private var releaseVel: SIMD3<Float> = .zero
  private var releaseScrollDeltaY: Float = 0

  var stuckCells: [PreSortedCell] = []
  var flapCells: [PreSortedCell] = []

  init?(effect: PeelDeleteCoordinator.ActivePeel, localFrame: CGRect, device: MTLDevice) {
    guard let texture = Self.makeTexture(from: effect.snapshot, device: device) else {
      return nil
    }

    let w = Float(localFrame.width)
    let h = Float(localFrame.height)
    let k = effect.scaleFactorK
    let cornerMetrics = PeelCornerMetrics.compute(
      width: w,
      height: h,
      cornerRadius: Float(effect.cornerRadius)
    )

    // 5pt mesh grid capped gently for extreme card heights so 120fps headroom stays rock-solid.
    let cols = min(120, max(8, Int(ceilf(w / 5.0))))
    let rows = min(120, max(4, Int(ceilf(h / 5.0))))
    let stride = cols + 1

    // Pull starts at top-right corner toward bottom-left far corner: dir = normalize((-0.55, 1.0)).
    let cornerX = w
    let cornerY: Float = 0.0
    let rawDx: Float = -0.55
    let rawDy: Float = 1.0
    let dLen = hypotf(rawDx, rawDy)
    let dirX = rawDx / dLen
    let dirY = rawDy / dLen
    let perpX = -dirY
    let perpY = dirX

    let corners: [(Float, Float)] = [(0, 0), (w, 0), (0, h), (w, h)]
    var maxProj: Float = 0
    for (cx, cy) in corners {
      let proj = (cx - cornerX) * dirX + (cy - cornerY) * dirY
      if proj > maxProj { maxProj = proj }
    }
    let reach = maxProj + 20.0 * k

    let rawAxis = SIMD3<Float>(perpX * 0.85, perpY * 0.85, 0.52)
    let axisLen = simd_length(rawAxis)

    self.id = effect.id
    self.width = w
    self.height = h
    self.originX = Float(localFrame.minX)
    self.originY = Float(localFrame.minY)
    self.cornerSpan = cornerMetrics.span
    self.cornerExponent = cornerMetrics.exponent
    self.backColorRGB = effect.backColorRGB
    self.isDark = effect.isDark
    self.startTime = effect.startTime
    self.duration = Float(effect.duration)
    self.scaleFactorK = k
    self.cols = cols
    self.rows = rows
    self.stride = stride
    self.cornerX = cornerX
    self.cornerY = cornerY
    self.dirX = dirX
    self.dirY = dirY
    self.perpX = perpX
    self.perpY = perpY
    self.maxProj = maxProj
    self.reach = reach
    self.spinAxis = axisLen > 1e-5 ? rawAxis / axisLen : SIMD3<Float>(0, 0, 1)
    self.cardTexture = texture

    let vertexCount = (cols + 1) * (rows + 1)
    let zeroPoint = GridPoint(
      pos: .zero,
      local: .zero,
      normal: SIMD3<Float>(0, 0, 1),
      crease: 0,
      bendAng: 0
    )
    self.grid = ContiguousArray<GridPoint>(repeating: zeroPoint, count: vertexCount)

    // Pre-sort cells once by descending `projAvg` -> ascending `e = fold - projAvg`
    // (stuck end to free end), eliminating all per-frame sorting.
    var cells: [PreSortedCell] = []
    cells.reserveCapacity(cols * rows)
    let invCols = 1.0 / Float(cols)
    let invRows = 1.0 / Float(rows)
    for j in 0..<rows {
      let lyMid = (Float(j) + 0.5) * invRows * h
      for i in 0..<cols {
        let lxMid = (Float(i) + 0.5) * invCols * w
        let projAvg = (lxMid - cornerX) * dirX + (lyMid - cornerY) * dirY
        cells.append(PreSortedCell(i: i, j: j, projAvg: projAvg))
      }
    }
    cells.sort { $0.projAvg > $1.projAvg }
    self.sortedCells = cells
    self.stuckCells.reserveCapacity(cols * rows)
    self.flapCells.reserveCapacity(cols * rows)
  }

  func evaluate(at t: Float, scrollDeltaY: Float) -> PeelFrameState {
    let pullSec = Float(PeelDeleteCoordinator.pullDuration)
    var fold = reach
    var residueFade: Float = 1.0
    var stickerAlpha: Float = 1.0

    if t < pullSec {
      fold = evalPullGrid(at: t, scrollDeltaY: scrollDeltaY, into: &grid)
    } else {
      if !released {
        freezeReleaseState(scrollDeltaY: scrollDeltaY)
      }
      let dt = t - pullSec
      residueFade = PeelMath.clamp(1.0 - dt / 0.30, 0.0, 1.0)
      stickerAlpha = dt <= 0.30 ? 1.0 : PeelMath.clamp(1.0 - (dt - 0.30) / 0.25, 0.0, 1.0)

      // Ballistic flight with linear air drag (c = 5), gravity (1500 pt/s^2), and CoM spin.
      let g = (1.0 - expf(-5.0 * dt)) / 5.0
      let tx = releaseVel.x * g
      let ty = releaseVel.y * g + (1500.0 / 5.0) * (dt - g) - (scrollDeltaY - releaseScrollDeltaY)
      let tz = releaseVel.z * g
      let center = releaseCom + SIMD3<Float>(tx, ty, tz)

      let rot = 2.4 * g
      let cosR = cosf(rot)
      let sinR = sinf(rot)
      let omc = 1.0 - cosR
      let ax = spinAxis

      for idx in 0..<grid.count {
        let src = releaseGrid[idx]
        let rp = PeelMath.rotate(src.pos, axis: ax, cosA: cosR, sinA: sinR, oneMinusCos: omc)
        let rn = PeelMath.rotate(src.normal, axis: ax, cosA: cosR, sinA: sinR, oneMinusCos: omc)
        grid[idx] = GridPoint(
          pos: center + rp,
          local: src.local,
          normal: rn,
          crease: 0,
          bendAng: src.bendAng
        )
      }
    }

    // Linear partition of pre-sorted cells preserves exact ascending-e painter's order.
    stuckCells.removeAll(keepingCapacity: true)
    flapCells.removeAll(keepingCapacity: true)
    if !released {
      for cell in sortedCells {
        if cell.projAvg >= fold {
          stuckCells.append(cell)
        } else {
          flapCells.append(cell)
        }
      }
    } else {
      flapCells.append(contentsOf: sortedCells)
    }

    return PeelFrameState(
      fold: fold,
      residueFade: residueFade,
      stickerAlpha: stickerAlpha,
      scrollDeltaY: scrollDeltaY
    )
  }

  func packStickerCells(
    _ cells: [PreSortedCell],
    into destination: UnsafeMutablePointer<StickerVertex>
  ) {
    var out = destination
    let s = stride
    grid.withUnsafeBufferPointer { buf in
      for cell in cells {
        let i00 = cell.j * s + cell.i
        let i10 = i00 + 1
        let i01 = i00 + s
        let i11 = i01 + 1

        let v00 = Self.makeStickerVertex(buf[i00])
        let v10 = Self.makeStickerVertex(buf[i10])
        let v01 = Self.makeStickerVertex(buf[i01])
        let v11 = Self.makeStickerVertex(buf[i11])

        out[0] = v00
        out[1] = v10
        out[2] = v01
        out[3] = v01
        out[4] = v10
        out[5] = v11
        out = out.advanced(by: 6)
      }
    }
  }

  func packShadowCells(
    _ cells: [PreSortedCell],
    into destination: UnsafeMutablePointer<ShadowVertex>
  ) {
    var out = destination
    let s = stride
    let c = cols
    let r = rows
    let hw = width * 0.5
    let hh = height * 0.5
    grid.withUnsafeBufferPointer { buf in
      for cell in cells {
        let i = cell.i
        let j = cell.j
        let i00 = j * s + i
        let i10 = i00 + 1
        let i01 = i00 + s
        let i11 = i01 + 1

        let sv00 = Self.makeShadowVertex(buf[i00], i: i, j: j, cols: c, rows: r, hw: hw, hh: hh)
        let sv10 = Self.makeShadowVertex(buf[i10], i: i + 1, j: j, cols: c, rows: r, hw: hw, hh: hh)
        let sv01 = Self.makeShadowVertex(buf[i01], i: i, j: j + 1, cols: c, rows: r, hw: hw, hh: hh)
        let sv11 = Self.makeShadowVertex(buf[i11], i: i + 1, j: j + 1, cols: c, rows: r, hw: hw, hh: hh)

        out[0] = sv00
        out[1] = sv10
        out[2] = sv01
        out[3] = sv01
        out[4] = sv10
        out[5] = sv11
        out = out.advanced(by: 6)
      }
    }
  }

  // MARK: Ruled-Surface Pull Kinematics

  @discardableResult
  private func evalPullGrid(
    at t: Float,
    scrollDeltaY: Float,
    into outGrid: inout ContiguousArray<GridPoint>
  ) -> Float {
    let pullSec = Float(PeelDeleteCoordinator.pullDuration)
    let p = PeelMath.clamp(t / pullSec, 0.0, 1.0)
    let fold = reach * p * p * (1.6 - 0.6 * p)
    let bend: Float = 1.3 + 0.5 * p
    let r: Float = 20.0 * scaleFactorK
    let R: Float = 420.0 * scaleFactorK
    let e0 = r * bend
    let sinB = sinf(bend)
    let cosB = cosf(bend)
    let along0 = fold - r * sinB
    let z0 = r * (1.0 - cosB)
    let ox = originX
    let oy = originY - scrollDeltaY
    let creaseW: Float = 16.0 * scaleFactorK

    let invCols = 1.0 / Float(cols)
    let invRows = 1.0 / Float(rows)

    var idx = 0
    for j in 0...rows {
      let ly = Float(j) * invRows * height
      let ry = ly - cornerY
      for i in 0...cols {
        let lx = Float(i) * invCols * width
        let rx = lx - cornerX
        let proj = rx * dirX + ry * dirY
        let q = rx * perpX + ry * perpY
        let e = fold - proj

        let along: Float
        let z: Float
        let nx: Float
        let ny: Float
        let nz: Float
        let crease: Float
        let bendAng: Float

        if e <= 0.0 {
          along = proj
          z = 0.0
          nx = 0.0
          ny = 0.0
          nz = 1.0
          crease = 1.0 - PeelMath.smoothstep(0.0, creaseW, -e)
          bendAng = 0.0
        } else if e <= e0 {
          let th = e / r
          let st = sinf(th)
          let ct = cosf(th)
          along = fold - r * st
          z = r * (1.0 - ct)
          nx = dirX * st
          ny = dirY * st
          nz = ct
          crease = 0.0
          bendAng = th
        } else {
          let s = e - e0
          let al = bend + s / R
          let sa = sinf(al)
          let ca = cosf(al)
          along = along0 - R * (sa - sinB)
          z = z0 + R * (cosB - ca)
          nx = dirX * sa
          ny = dirY * sa
          nz = ca
          crease = 0.0
          bendAng = al
        }

        let px = ox + cornerX + along * dirX + q * perpX
        let py = oy + cornerY + along * dirY + q * perpY
        outGrid[idx] = GridPoint(
          pos: SIMD3<Float>(px, py, z),
          local: SIMD2<Float>(lx, ly),
          normal: SIMD3<Float>(nx, ny, nz),
          crease: crease,
          bendAng: bendAng
        )
        idx += 1
      }
    }
    return fold
  }

  private func freezeReleaseState(scrollDeltaY: Float) {
    let pullSec = Float(PeelDeleteCoordinator.pullDuration)
    let dtStep: Float = 0.03
    var v0 = ContiguousArray<GridPoint>(repeating: grid[0], count: grid.count)
    var v1 = ContiguousArray<GridPoint>(repeating: grid[0], count: grid.count)

    evalPullGrid(at: pullSec - dtStep, scrollDeltaY: scrollDeltaY, into: &v0)
    evalPullGrid(at: pullSec, scrollDeltaY: scrollDeltaY, into: &v1)

    var c0 = SIMD3<Float>.zero
    var c1 = SIMD3<Float>.zero
    for idx in 0..<v1.count {
      c0 += v0[idx].pos
      c1 += v1[idx].pos
    }
    let invN = 1.0 / Float(max(1, v1.count))
    c0 *= invN
    c1 *= invN

    releaseCom = c1
    releaseScrollDeltaY = scrollDeltaY
    releaseVel = SIMD3<Float>(
      (c1.x - c0.x) / dtStep,
      (c1.y - c0.y) / dtStep,
      PeelMath.clamp((c1.z - c0.z) / dtStep, -240.0, 340.0)
    )

    // Store frozen release geometry relative to center of mass.
    for idx in 0..<v1.count {
      v1[idx].pos -= c1
    }
    releaseGrid = v1
    released = true
  }

  @inline(__always)
  private static func makeStickerVertex(_ pt: GridPoint) -> StickerVertex {
    StickerVertex(
      pos3AndCrease: SIMD4<Float>(pt.pos.x, pt.pos.y, pt.pos.z, pt.crease),
      normalAndBend: SIMD4<Float>(pt.normal.x, pt.normal.y, pt.normal.z, pt.bendAng),
      localAndPad: SIMD4<Float>(pt.local.x, pt.local.y, 0, 0)
    )
  }

  @inline(__always)
  private static func makeShadowVertex(
    _ pt: GridPoint,
    i: Int,
    j: Int,
    cols: Int,
    rows: Int,
    hw: Float,
    hh: Float
  ) -> ShadowVertex {
    let z = max(0.0, pt.pos.z)
    var lx = pt.local.x
    var ly = pt.local.y
    var sx = pt.pos.x + 0.14 * z
    var sy = pt.pos.y + 0.22 * z

    // Expand perimeter vertices outward by the SDF blur pad so feathered shadow edges never clip.
    if i == 0 || i == cols || j == 0 || j == rows {
      let pad = 10.0 + 0.24 * z
      let ex: Float = i == 0 ? -pad : (i == cols ? pad : 0.0)
      let ey: Float = j == 0 ? -pad : (j == rows ? pad : 0.0)
      lx += ex
      ly += ey
      let dx = lx - hw
      let dy = ly - hh
      let len = max(1.0, hypotf(dx, dy))
      sx += (dx / len) * pad * 0.75
      sy += (dy / len) * pad * 0.75
    }

    return ShadowVertex(
      pos: SIMD2<Float>(sx, sy),
      local: SIMD2<Float>(lx, ly),
      zAndPad: SIMD2<Float>(z, 0)
    )
  }

  private static func makeTexture(from cgImage: CGImage, device: MTLDevice) -> MTLTexture? {
    let width = min(cgImage.width, 4096)
    let height = min(cgImage.height, 4096)
    guard width > 0, height > 0 else { return nil }

    let bytesPerRow = width * 4
    var pixels = [UInt8](repeating: 0, count: bytesPerRow * height)
    let colorSpace = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()
    let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue

    guard let context = CGContext(
      data: &pixels,
      width: width,
      height: height,
      bitsPerComponent: 8,
      bytesPerRow: bytesPerRow,
      space: colorSpace,
      bitmapInfo: bitmapInfo
    ) else {
      return nil
    }

    context.clear(CGRect(x: 0, y: 0, width: width, height: height))
    context.draw(cgImage, in: CGRect(x: 0, y: 0, width: width, height: height))

    let descriptor = MTLTextureDescriptor.texture2DDescriptor(
      pixelFormat: .rgba8Unorm,
      width: width,
      height: height,
      mipmapped: false
    )
    descriptor.usage = [.shaderRead]

    guard let texture = device.makeTexture(descriptor: descriptor) else { return nil }
    pixels.withUnsafeBytes { rawBuffer in
      if let baseAddress = rawBuffer.baseAddress {
        texture.replace(
          region: MTLRegionMake2D(0, 0, width, height),
          mipmapLevel: 0,
          withBytes: baseAddress,
          bytesPerRow: bytesPerRow
        )
      }
    }
    return texture
  }
}

// MARK: - Shared Metal Device & Runtime-Compiled Pipeline Cache

@MainActor
private final class PeelMetalResources {
  static let shared: PeelMetalResources? = PeelMetalResources()

  let device: MTLDevice
  let commandQueue: MTLCommandQueue
  let residuePipeline: MTLRenderPipelineState
  let shadowPipeline: MTLRenderPipelineState
  let blitPipeline: MTLRenderPipelineState
  let stickerPipeline: MTLRenderPipelineState
  let fullscreenQuadBuffer: MTLBuffer

  private init?() {
    guard let device = MTLCreateSystemDefaultDevice(),
      let commandQueue = device.makeCommandQueue()
    else {
      return nil
    }

    let library: MTLLibrary
    do {
      library = try device.makeLibrary(source: Self.metalShaderSource, options: nil)
    } catch {
      return nil
    }

    guard let residueVS = library.makeFunction(name: "peelResidueVS"),
      let residueFS = library.makeFunction(name: "peelResidueFS"),
      let shadowVS = library.makeFunction(name: "peelShadowVS"),
      let shadowFS = library.makeFunction(name: "peelShadowFS"),
      let blitVS = library.makeFunction(name: "peelBlitVS"),
      let blitFS = library.makeFunction(name: "peelBlitFS"),
      let stickerVS = library.makeFunction(name: "peelStickerVS"),
      let stickerFS = library.makeFunction(name: "peelStickerFS")
    else {
      return nil
    }

    do {
      self.residuePipeline = try Self.makePremultipliedPipeline(
        device: device,
        vertex: residueVS,
        fragment: residueFS,
        pixelFormat: .bgra8Unorm
      )
      self.blitPipeline = try Self.makePremultipliedPipeline(
        device: device,
        vertex: blitVS,
        fragment: blitFS,
        pixelFormat: .bgra8Unorm
      )
      self.stickerPipeline = try Self.makePremultipliedPipeline(
        device: device,
        vertex: stickerVS,
        fragment: stickerFS,
        pixelFormat: .bgra8Unorm
      )
      self.shadowPipeline = try Self.makeMaxBlendShadowPipeline(
        device: device,
        vertex: shadowVS,
        fragment: shadowFS
      )
    } catch {
      return nil
    }

    let quad: [SIMD2<Float>] = [
      SIMD2<Float>(-1, -1),
      SIMD2<Float>(1, -1),
      SIMD2<Float>(-1, 1),
      SIMD2<Float>(-1, 1),
      SIMD2<Float>(1, -1),
      SIMD2<Float>(1, 1),
    ]
    guard let quadBuffer = device.makeBuffer(
      bytes: quad,
      length: quad.count * MemoryLayout<SIMD2<Float>>.stride,
      options: .storageModeShared
    ) else {
      return nil
    }

    self.device = device
    self.commandQueue = commandQueue
    self.fullscreenQuadBuffer = quadBuffer
  }

  private static func makePremultipliedPipeline(
    device: MTLDevice,
    vertex: MTLFunction,
    fragment: MTLFunction,
    pixelFormat: MTLPixelFormat
  ) throws -> MTLRenderPipelineState {
    let desc = MTLRenderPipelineDescriptor()
    desc.vertexFunction = vertex
    desc.fragmentFunction = fragment
    let attachment = desc.colorAttachments[0]!
    attachment.pixelFormat = pixelFormat
    attachment.isBlendingEnabled = true
    attachment.rgbBlendOperation = .add
    attachment.alphaBlendOperation = .add
    attachment.sourceRGBBlendFactor = .one
    attachment.destinationRGBBlendFactor = .oneMinusSourceAlpha
    attachment.sourceAlphaBlendFactor = .one
    attachment.destinationAlphaBlendFactor = .oneMinusSourceAlpha
    return try device.makeRenderPipelineState(descriptor: desc)
  }

  private static func makeMaxBlendShadowPipeline(
    device: MTLDevice,
    vertex: MTLFunction,
    fragment: MTLFunction
  ) throws -> MTLRenderPipelineState {
    let desc = MTLRenderPipelineDescriptor()
    desc.vertexFunction = vertex
    desc.fragmentFunction = fragment
    let attachment = desc.colorAttachments[0]!
    attachment.pixelFormat = .r8Unorm
    attachment.isBlendingEnabled = true
    attachment.rgbBlendOperation = .max
    attachment.alphaBlendOperation = .max
    attachment.sourceRGBBlendFactor = .one
    attachment.destinationRGBBlendFactor = .one
    attachment.sourceAlphaBlendFactor = .one
    attachment.destinationAlphaBlendFactor = .one
    return try device.makeRenderPipelineState(descriptor: desc)
  }

  // MARK: Embedded Metal Shading Language (Runtime-Compiled, Zero .metal Target Setup)

  private static let metalShaderSource = """
  #include <metal_stdlib>
  using namespace metal;

  struct ResidueUniforms {
    float2 origin;
    float2 viewport;
    float2 cardSize;
    float2 corner;
    float2 dir;
    float cornerSpan;
    float cornerExponent;
    float fold;
    float fade;
    float isDark;
    float pad0;
  };

  struct ShadowUniforms {
    float2 viewport;
    float2 cardSize;
    float cornerSpan;
    float cornerExponent;
    float isDark;
    float alpha;
  };

  struct ShadowVertex {
    float2 pos;
    float2 local;
    float2 zAndPad;
  };

  struct StickerUniforms {
    float2 viewport;
    float2 cardSize;
    float4 backColorAndDark;
    float focal;
    float cornerSpan;
    float cornerExponent;
    float alpha;
  };

  struct StickerVertex {
    float4 pos3AndCrease;
    float4 normalAndBend;
    float4 localAndPad;
  };

  constexpr sampler peelLinearSampler(
    coord::normalized,
    address::clamp_to_edge,
    filter::linear
  );

  // Continuous superellipse SDF matching Apple `.continuous` corners (`|x|^n + |y|^n <= 1`, n ~= 4.5),
  // gradient-normalized so the 6pt die-cut white back border stays uniformly 6.0pt around corners.
  static inline float continuousCardSDF(
    float2 pos,
    float2 size,
    float cornerSpan,
    float cornerExponent
  ) {
    float2 hs = size * 0.5;
    if (cornerSpan <= 0.5) {
      float2 q = abs(pos - hs) - hs;
      return max(q.x, q.y);
    }
    float2 q = abs(pos - hs) - (hs - float2(cornerSpan));
    if (q.x > 0.0 && q.y > 0.0) {
      float rr = max(cornerSpan, 0.001);
      float ux = max(q.x / rr, 1e-5);
      float uy = max(q.y / rr, 1e-5);
      float n = max(cornerExponent, 2.0);
      float nm1 = n - 1.0;
      float lp = pow(pow(ux, n) + pow(uy, n), 1.0 / n);
      float lpPow = max(pow(lp, nm1), 1e-5);
      float gx = pow(ux, nm1) / lpPow;
      float gy = pow(uy, nm1) / lpPow;
      float gnorm = max(length(float2(gx, gy)), 0.25);
      return ((lp - 1.0) * rr) / gnorm;
    }
    return max(q.x, q.y) - cornerSpan;
  }

  // ----- Pass 1: Adhesive Residue -----

  struct ResidueOut {
    float4 position [[position]];
    float2 local;
  };

  vertex ResidueOut peelResidueVS(
    uint vid [[vertex_id]],
    const device float2 *verts [[buffer(0)]],
    constant ResidueUniforms &u [[buffer(1)]]
  ) {
    float2 local = verts[vid];
    float2 px = u.origin + local;
    float2 ndc = float2(
      (px.x / u.viewport.x) * 2.0 - 1.0,
      1.0 - (px.y / u.viewport.y) * 2.0
    );
    ResidueOut out;
    out.position = float4(ndc, 0.0, 1.0);
    out.local = local;
    return out;
  }

  fragment float4 peelResidueFS(
    ResidueOut in [[stage_in]],
    constant ResidueUniforms &u [[buffer(0)]]
  ) {
    float sdf = continuousCardSDF(in.local, u.cardSize, u.cornerSpan, u.cornerExponent);
    float cardMask = 1.0 - smoothstep(-0.6, 0.6, sdf);
    if (cardMask <= 0.001) {
      discard_fragment();
    }
    float e = u.fold - dot(in.local - u.corner, u.dir);
    float peelMask = smoothstep(0.0, 10.0, e);
    float2 cell = floor(in.local * 0.5);
    float h = fract(sin(dot(cell, float2(127.1, 311.7))) * 43758.5453);
    float speck = step(0.58, h) * (0.45 + 0.55 * fract(h * 19.37));
    float rimBoost = 0.65 + 0.35 * smoothstep(-20.0, -2.0, sdf);
    float baseA = mix(0.34, 0.12, u.isDark);
    float a = baseA * speck * rimBoost * cardMask * peelMask * u.fade;
    return float4(float3(a), a);
  }

  // ----- Pass 3a: Half-Res MAX Shadow Accumulation -----

  struct ShadowOut {
    float4 position [[position]];
    float2 local;
    float z;
  };

  vertex ShadowOut peelShadowVS(
    uint vid [[vertex_id]],
    const device ShadowVertex *verts [[buffer(0)]],
    constant ShadowUniforms &u [[buffer(1)]]
  ) {
    ShadowVertex v = verts[vid];
    float2 ndc = float2(
      (v.pos.x / u.viewport.x) * 2.0 - 1.0,
      1.0 - (v.pos.y / u.viewport.y) * 2.0
    );
    ShadowOut out;
    out.position = float4(ndc, 0.0, 1.0);
    out.local = v.local;
    out.z = v.zAndPad.x;
    return out;
  }

  fragment float4 peelShadowFS(
    ShadowOut in [[stage_in]],
    constant ShadowUniforms &u [[buffer(0)]]
  ) {
    float z = max(in.z, 0.0);
    float sdf = continuousCardSDF(in.local, u.cardSize, u.cornerSpan, u.cornerExponent);
    float blur = 8.0 + 0.24 * z;
    float edge = 1.0 - smoothstep(-blur * 0.35, blur, sdf);
    float lift = smoothstep(0.0, 14.0, z);
    float maxA = mix(0.34, 0.50, u.isDark);
    float a = (maxA / (1.0 + z / 170.0)) * lift * edge * u.alpha;
    return float4(a, 0.0, 0.0, a);
  }

  // ----- Pass 3b: Fullscreen Shadow Composite Blit -----

  struct BlitOut {
    float4 position [[position]];
    float2 uv;
  };

  vertex BlitOut peelBlitVS(
    uint vid [[vertex_id]],
    const device float2 *verts [[buffer(0)]]
  ) {
    float2 pos = verts[vid];
    BlitOut out;
    out.position = float4(pos, 0.0, 1.0);
    // Metal texture origin is top-left (ndc y=+1 -> v=0, ndc y=-1 -> v=1).
    out.uv = float2(pos.x * 0.5 + 0.5, 0.5 - pos.y * 0.5);
    return out;
  }

  fragment float4 peelBlitFS(
    BlitOut in [[stage_in]],
    texture2d<float> shadowTex [[texture(0)]]
  ) {
    float a = shadowTex.sample(peelLinearSampler, in.uv).r;
    return float4(0.0, 0.0, 0.0, a);
  }

  // ----- Pass 2 & Pass 4: Sticker Front / Back Surface -----

  struct StickerOut {
    float4 position [[position]];
    float3 pos3;
    float2 local;
    float3 normal;
    float crease;
    float bendAng;
  };

  vertex StickerOut peelStickerVS(
    uint vid [[vertex_id]],
    const device StickerVertex *verts [[buffer(0)]],
    constant StickerUniforms &u [[buffer(1)]]
  ) {
    StickerVertex v = verts[vid];
    float3 pos3 = v.pos3AndCrease.xyz;
    float2 center = u.viewport * 0.5;
    float s = u.focal / max(80.0, u.focal - pos3.z);
    float2 sp = center + (pos3.xy - center) * s;
    float2 ndc = float2(
      (sp.x / u.viewport.x) * 2.0 - 1.0,
      1.0 - (sp.y / u.viewport.y) * 2.0
    );
    StickerOut out;
    out.position = float4(ndc, 0.0, 1.0);
    out.pos3 = pos3;
    out.local = v.localAndPad.xy;
    out.normal = v.normalAndBend.xyz;
    out.crease = v.pos3AndCrease.w;
    out.bendAng = v.normalAndBend.w;
    return out;
  }

  fragment float4 peelStickerFS(
    StickerOut in [[stage_in]],
    constant StickerUniforms &u [[buffer(0)]],
    texture2d<float> cardTex [[texture(0)]]
  ) {
    float sdf = continuousCardSDF(in.local, u.cardSize, u.cornerSpan, u.cornerExponent);
    float shapeA = 1.0 - smoothstep(-0.65, 0.65, sdf);
    if (shapeA <= 0.001) {
      discard_fragment();
    }

    float2 center = u.viewport * 0.5;
    float3 V = normalize(float3(center - in.pos3.xy, max(80.0, u.focal - in.pos3.z)));
    float3 N = normalize(in.normal);
    float ndv = dot(N, V);
    bool isFront = ndv >= 0.0;
    if (!isFront) {
      N = -N;
    }

    float3 baseCol;
    float faceAlpha = 1.0;
    if (isFront) {
      float2 uv = clamp(in.local / u.cardSize, 0.0, 1.0);
      float4 sampled = cardTex.sample(peelLinearSampler, uv);
      // Un-premultiply snapshot RGB before shading to prevent dark edge fringes.
      baseCol = sampled.a > 0.001 ? clamp(sampled.rgb / sampled.a, 0.0, 1.0) : sampled.rgb;
      baseCol *= (1.0 - 0.16 * in.crease);
      faceAlpha = sampled.a;
    } else {
      float dieBorder = smoothstep(-6.6, -5.4, sdf);
      float3 dieWhite = mix(float3(0.978, 0.982, 0.994), float3(0.92, 0.93, 0.96), u.backColorAndDark.w);
      baseCol = mix(u.backColorAndDark.xyz, dieWhite, dieBorder);
    }

    float3 L = normalize(float3(-0.35, -0.55, 0.76));
    float ndl = max(dot(N, L), 0.0);
    float diff = 0.74 + 0.26 * (ndl / L.z);
    float bendAng = in.bendAng;
    float3 H = normalize(L + V);
    float ndh = max(dot(N, H), 0.0);
    float ndh2 = ndh * ndh;
    float ndh4 = ndh2 * ndh2;
    float ndh8 = ndh4 * ndh4;
    float ndh24 = ndh8 * ndh8 * ndh8;
    float spec = ndh24 * 0.14 * smoothstep(0.0, 0.5, bendAng);
    float rimBase = 1.0 - clamp(abs(N.z), 0.0, 1.0);
    float rim2 = rimBase * rimBase;
    float rim5 = rim2 * rim2 * rimBase;
    float rim = rim5 * 0.50 * smoothstep(0.0, 0.35, bendAng);

    float3 lit = clamp(baseCol * diff + float3(spec + rim * 0.85), 0.0, 1.0);
    float a = shapeA * faceAlpha * u.alpha;
    return float4(lit * a, a);
  }
  """
}

// MARK: - Metal CPU/GPU Shared Buffer Layouts (Strictly 8/16-Byte Aligned)

private struct ResidueUniforms {
  var origin: SIMD2<Float>
  var viewport: SIMD2<Float>
  var cardSize: SIMD2<Float>
  var corner: SIMD2<Float>
  var dir: SIMD2<Float>
  var cornerSpan: Float
  var cornerExponent: Float
  var fold: Float
  var fade: Float
  var isDark: Float
  var pad0: Float
}

private struct ShadowUniforms {
  var viewport: SIMD2<Float>
  var cardSize: SIMD2<Float>
  var cornerSpan: Float
  var cornerExponent: Float
  var isDark: Float
  var alpha: Float
}

private struct ShadowVertex {
  var pos: SIMD2<Float>
  var local: SIMD2<Float>
  var zAndPad: SIMD2<Float>
}

private struct StickerUniforms {
  var viewport: SIMD2<Float>
  var cardSize: SIMD2<Float>
  var backColorAndDark: SIMD4<Float>
  var focal: Float
  var cornerSpan: Float
  var cornerExponent: Float
  var alpha: Float
}

private struct StickerVertex {
  var pos3AndCrease: SIMD4<Float>
  var normalAndBend: SIMD4<Float>
  var localAndPad: SIMD4<Float>
}

// MARK: - Pure Math, Continuous Corner & Color Tuning Helpers

private enum PeelMath {
  static let focalLength: Float = 1400.0

  @inline(__always)
  static func clamp(_ v: Float, _ lo: Float, _ hi: Float) -> Float {
    min(max(v, lo), hi)
  }

  @inline(__always)
  static func smoothstep(_ edge0: Float, _ edge1: Float, _ x: Float) -> Float {
    guard edge1 > edge0 else { return x >= edge1 ? 1.0 : 0.0 }
    let t = clamp((x - edge0) / (edge1 - edge0), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)
  }

  /// Rodrigues' rotation formula about unit axis `axis`.
  @inline(__always)
  static func rotate(
    _ v: SIMD3<Float>,
    axis: SIMD3<Float>,
    cosA: Float,
    sinA: Float,
    oneMinusCos: Float
  ) -> SIMD3<Float> {
    let dotAV = simd_dot(axis, v)
    let crossAV = simd_cross(axis, v)
    return v * cosA + crossAV * sinA + axis * (dotAV * oneMinusCos)
  }
}

private enum PeelCornerMetrics {
  /// Solves continuous superellipse corner span and exponent (`n ≈ 4.5` for standard cards,
  /// adapting smoothly toward `2.0` for full pills) so the 45° corner inset matches Apple's
  /// `.continuous` rounded-rectangle geometry.
  static func compute(width: Float, height: Float, cornerRadius: Float) -> (span: Float, exponent: Float) {
    let halfMin = min(width, height) * 0.5
    let r = PeelMath.clamp(cornerRadius, 0.0, halfMin)
    guard r > 0.5 else { return (0.0, 2.0) }

    let targetInset = (1.0 - sqrtf(0.5)) * r
    let span = min(halfMin, r * 2.0518)
    let ratio = PeelMath.clamp(targetInset / max(span, 1e-3), 0.01, 0.99)
    let exponent = PeelMath.clamp(-logf(2.0) / logf(1.0 - ratio), 2.0, 4.5)
    return (span, exponent)
  }
}

private enum PeelColorTuning {
  /// Resolves `SwiftUI.Color` for `isDark` and applies Section 6 vivid vinyl sticker-back tuning:
  /// boost HSL saturation ×1.5, pull 12% toward white, and lift brightness (+6% light / -4% dark).
  static func tunedBackRGB(from color: Color, isDark: Bool) -> SIMD3<Float> {
    let traits = UITraitCollection(userInterfaceStyle: isDark ? .dark : .light)
    let resolved = UIColor(color).resolvedColor(with: traits)

    var r: CGFloat = 0.17
    var g: CGFloat = 0.37
    var b: CGFloat = 0.93
    var a: CGFloat = 1.0

    if !resolved.getRed(&r, green: &g, blue: &b, alpha: &a) {
      if let srgb = CGColorSpace(name: CGColorSpace.sRGB),
        let converted = resolved.cgColor.converted(to: srgb, intent: .defaultIntent, options: nil),
        let comps = converted.components,
        comps.count >= 3
      {
        r = comps[0]
        g = comps[1]
        b = comps[2]
      }
    }

    var rf = PeelMath.clamp(Float(r), 0.0, 1.0)
    var gf = PeelMath.clamp(Float(g), 0.0, 1.0)
    var bf = PeelMath.clamp(Float(b), 0.0, 1.0)

    let maxC = max(rf, max(gf, bf))
    let minC = min(rf, min(gf, bf))
    let l = (maxC + minC) * 0.5
    var h: Float = 0.0
    var s: Float = 0.0

    if maxC != minC {
      let d = maxC - minC
      s = l > 0.5 ? d / (2.0 - maxC - minC) : d / (maxC + minC)
      if maxC == rf {
        h = ((gf - bf) / d + (gf < bf ? 6.0 : 0.0)) / 6.0
      } else if maxC == gf {
        h = ((bf - rf) / d + 2.0) / 6.0
      } else {
        h = ((rf - gf) / d + 4.0) / 6.0
      }
    }

    s = PeelMath.clamp(s * 1.5, 0.0, 1.0)
    let q = l < 0.5 ? l * (1.0 + s) : l + s - l * s
    let p = 2.0 * l - q
    rf = hueToRGB(p: p, q: q, t: h + 1.0 / 3.0)
    gf = hueToRGB(p: p, q: q, t: h)
    bf = hueToRGB(p: p, q: q, t: h - 1.0 / 3.0)

    let lift: Float = isDark ? 0.96 : 1.06
    rf = PeelMath.clamp((rf + (1.0 - rf) * 0.12) * lift, 0.0, 1.0)
    gf = PeelMath.clamp((gf + (1.0 - gf) * 0.12) * lift, 0.0, 1.0)
    bf = PeelMath.clamp((bf + (1.0 - bf) * 0.12) * lift, 0.0, 1.0)
    return SIMD3<Float>(rf, gf, bf)
  }

  private static func hueToRGB(p: Float, q: Float, t: Float) -> Float {
    var tt = t
    if tt < 0.0 { tt += 1.0 }
    if tt > 1.0 { tt -= 1.0 }
    if tt < 1.0 / 6.0 { return p + (q - p) * 6.0 * tt }
    if tt < 0.5 { return q }
    if tt < 2.0 / 3.0 { return p + (q - p) * (2.0 / 3.0 - tt) * 6.0 }
    return p
  }
}
