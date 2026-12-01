import SwiftUI
import UIKit

/// Official Apple `UITabBar`-backed 4+1 ⇄ 1+3 Liquid Glass Dock.
///
/// - Renders genuine Apple iOS 26 `UITabBar` instances for both dock capsules so the
///   bar height (62pt), active highlight pill geometry, refraction, and horizontal
///   finger-scrub glass lens are 100% system-native.
/// - Same-group tab switching never replaces items or forces `layoutIfNeeded`, keeping
///   Apple's native Liquid Glass selection lens completely uninterrupted, while playing
///   the Kubai animation directly on the selected tab's icon.
/// - Cross-group (`4+1 ⇄ 1+3`) morphing uses a fast 0.22s critically-damped spring with
///   zero main-thread `CIContext`/`CIGaussianBlur` rasterization.
struct ProductDock: View {
  @Binding var tab: Int
  @Binding var section: StyleLibrarySection
  let hapticsEnabled: Bool

  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.locale) private var locale

  private var expanded: Bool { tab == 4 }

  private var primary: [DockItem] {
    expanded
      ? [DockItem(id: 3, title: "词典", symbol: "character.book.closed")]
      : [
          DockItem(id: 0, title: "概览", symbol: "chart.bar.xaxis"),
          DockItem(id: 1, title: "历史", symbol: "clock"),
          DockItem(id: 3, title: "词典", symbol: "character.book.closed"),
          DockItem(id: 2, title: "设置", symbol: "slider.horizontal.3"),
        ]
  }

  private var styles: [DockItem] {
    expanded
      ? StyleLibrarySection.allCases.enumerated().map {
          DockItem(id: $0.offset, title: $0.element.dockTitle, symbol: $0.element.symbol)
        }
      : [DockItem(id: 4, title: "风格", symbol: "sparkles")]
  }

  var body: some View {
    NativeDockPair(
      primary: primary,
      styles: styles,
      primarySelection: expanded ? nil : tab,
      styleSelection: expanded ? StyleLibrarySection.allCases.firstIndex(of: section) : nil,
      expanded: expanded,
      reduceMotion: reduceMotion,
      locale: locale,
      onPrimary: { id in
        guard tab != id else { return }
        if expanded {
          InterfaceFeedback.expansionChanged(enabled: hapticsEnabled)
        } else {
          InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
        }
        tab = id
      },
      onStyle: { id in
        let nextSection = StyleLibrarySection.allCases.indices.contains(id)
          ? StyleLibrarySection.allCases[id]
          : section
        guard !expanded || section != nextSection else { return }
        if expanded {
          InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
        } else {
          InterfaceFeedback.expansionChanged(enabled: hapticsEnabled)
        }
        section = nextSection
        tab = 4
      }
    )
    .frame(height: 62)
    .transaction { $0.animation = nil }
  }
}

struct DockItem: Equatable {
  let id: Int
  let title: String
  let symbol: String
}

private struct NativeDockPair: UIViewRepresentable {
  let primary: [DockItem]
  let styles: [DockItem]
  let primarySelection: Int?
  let styleSelection: Int?
  let expanded: Bool
  let reduceMotion: Bool
  let locale: Locale
  let onPrimary: (Int) -> Void
  let onStyle: (Int) -> Void

  func makeCoordinator() -> Coordinator { Coordinator() }

  func makeUIView(context: Context) -> DockPairHost {
    let host = DockPairHost()
    host.primary.bar.delegate = context.coordinator
    host.styles.bar.delegate = context.coordinator
    context.coordinator.host = host
    context.coordinator.primary = host.primary.bar
    host.primary.onItemSelect = { [weak coordinator = context.coordinator] in coordinator?.onPrimary?($0) }
    host.styles.onItemSelect = { [weak coordinator = context.coordinator] in coordinator?.onStyle?($0) }
    return host
  }

  func sizeThatFits(_ proposal: ProposedViewSize, uiView: DockPairHost, context: Context) -> CGSize? {
    CGSize(width: proposal.width ?? 370, height: 62)
  }

  func updateUIView(_ host: DockPairHost, context: Context) {
    context.coordinator.onPrimary = onPrimary
    context.coordinator.onStyle = onStyle
    context.coordinator.reduceMotion = reduceMotion
    let language = locale.language.languageCode?.identifier ?? "zh"
    host.update(
      primary: primary,
      styles: styles,
      primarySelection: primarySelection,
      styleSelection: styleSelection,
      expanded: expanded,
      language: language,
      reduceMotion: reduceMotion
    )
  }

  @MainActor
  final class Coordinator: NSObject, UITabBarDelegate {
    weak var host: DockPairHost?
    weak var primary: UITabBar?
    var reduceMotion = false
    var onPrimary: ((Int) -> Void)?
    var onStyle: ((Int) -> Void)?

    func tabBar(_ tabBar: UITabBar, didSelect item: UITabBarItem) {
      if tabBar === primary {
        host?.primary.animateSelectedIcon(tag: item.tag, reduceMotion: reduceMotion)
        onPrimary?(item.tag)
      } else {
        host?.styles.animateSelectedIcon(tag: item.tag, reduceMotion: reduceMotion)
        onStyle?(item.tag)
      }
    }
  }
}

@MainActor
final class DockPairHost: UIView {
  let primary = DockBarHost(identifier: "primaryDock")
  let styles = DockBarHost(identifier: "styleDock")
  private var expanded = false
  private var laidOut = false
  private var animator: UIViewPropertyAnimator?
  private var transitionID = UUID()
  private var configuration: Configuration?

  private struct Configuration: Equatable {
    let primary: [DockItem]
    let styles: [DockItem]
    let primarySelection: Int?
    let styleSelection: Int?
    let expanded: Bool
    let language: String
    let reduceMotion: Bool
  }

  override init(frame: CGRect) {
    super.init(frame: frame)
    addSubview(primary)
    addSubview(styles)
  }

  required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

  func update(
    primary items: [DockItem],
    styles styleItems: [DockItem],
    primarySelection: Int?,
    styleSelection: Int?,
    expanded: Bool,
    language: String,
    reduceMotion: Bool
  ) {
    let next = Configuration(
      primary: items,
      styles: styleItems,
      primarySelection: primarySelection,
      styleSelection: styleSelection,
      expanded: expanded,
      language: language,
      reduceMotion: reduceMotion
    )
    guard configuration != next else { return }
    let previous = configuration
    configuration = next

    let changesGroup = previous != nil && self.expanded != expanded
    let itemsOrLanguageChanged = previous == nil
      || previous?.primary != items
      || previous?.styles != styleItems
      || previous?.language != language
    let wasAnimating = animator?.state == .active

    // Same-group selection change: never touch UITabBar items or force layoutIfNeeded,
    // so iOS 26's native Liquid Glass sliding lens runs completely uninterrupted.
    if !changesGroup && !itemsOrLanguageChanged && !wasAnimating {
      primary.syncSelection(primarySelection)
      styles.syncSelection(styleSelection)
      return
    }

    let configure = { [weak self] in
      guard let self else { return }
      _ = self.primary.configure(items: items, selection: primarySelection, language: language)
      _ = self.styles.configure(items: styleItems, selection: styleSelection, language: language)
    }

    let id = UUID()
    transitionID = id
    if let animator, animator.state == .active {
      let restorePrimary = primary.capturePresentation()
      let restoreStyles = styles.capturePresentation()
      animator.stopAnimation(true)
      UIView.performWithoutAnimation {
        restorePrimary()
        restoreStyles()
      }
    }
    animator = nil

    let animated = (changesGroup || wasAnimating) && laidOut && window != nil && !reduceMotion
    if animated {
      primary.beginTransition()
      styles.beginTransition()
      self.expanded = expanded
      UIView.performWithoutAnimation {
        configure()
        self.setNeedsLayout()
        self.layoutIfNeeded()
        self.primary.prepareIncomingItems()
        self.styles.prepareIncomingItems()
      }
      let transition = UIViewPropertyAnimator(duration: 0.22, dampingRatio: 0.92) { [weak self] in
        guard let self else { return }
        self.primary.animateTransition()
        self.styles.animateTransition()
      }
      animator = transition
      transition.addCompletion { [weak self] _ in
        guard let self, self.transitionID == id else { return }
        UIView.performWithoutAnimation {
          self.primary.prepareHandoff()
          self.styles.prepareHandoff()
        }
        let handoff = UIViewPropertyAnimator(duration: 0.08, curve: .easeOut) { [weak self] in
          self?.primary.animateHandoff()
          self?.styles.animateHandoff()
        }
        self.animator = handoff
        handoff.addCompletion { [weak self] _ in
          guard let self, self.transitionID == id else { return }
          self.animator = nil
          UIView.performWithoutAnimation {
            self.primary.finishTransition()
            self.styles.finishTransition()
          }
        }
        handoff.startAnimation()
      }
      transition.startAnimation()
    } else {
      self.expanded = expanded
      UIView.performWithoutAnimation {
        configure()
        setNeedsLayout()
        layoutIfNeeded()
        primary.finishTransition()
        styles.finishTransition()
      }
    }
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    guard bounds.width > 0 else { return }
    let circle: CGFloat = 62
    let gap: CGFloat = 10
    let wide = max(circle, bounds.width - circle - gap)
    let leftWidth = expanded ? circle : wide
    let rightWidth = expanded ? wide : circle
    primary.frame = bounds
    styles.frame = bounds
    primary.platterFrame = CGRect(x: 0, y: 0, width: leftWidth, height: circle)
    styles.platterFrame = CGRect(x: leftWidth + gap, y: 0, width: rightWidth, height: circle)
    primary.setNeedsLayout()
    styles.setNeedsLayout()
    primary.layoutIfNeeded()
    styles.layoutIfNeeded()
    laidOut = true
  }
}

@MainActor
final class DockBarHost: UIView {
  let bar = UITabBar()
  var platterFrame = CGRect.zero
  private var gutter: CGFloat = 0
  private let transitionGlass = UIView()
  private let transitionSelection = UIView()
  private var glassEffect = DockBarHost.makeGlassEffect()
  private var transitioning = false
  private var outgoing: [DockMorphItem] = []
  private var incoming: [DockMorphItem] = []
  private var startFrame = CGRect.zero
  private var destinationFrame = CGRect.zero
  private var destinationSelectionFrame = CGRect.zero
  var onItemSelect: ((Int) -> Void)?
  private let identifier: String
  private var items: [DockItem] = []
  private var language = ""
  private var cached: [Int: UITabBarItem] = [:]
  private var pendingItems: [UITabBarItem]?
  private var selectedID: Int?

  init(identifier: String) {
    self.identifier = identifier
    super.init(frame: .zero)
    bar.accessibilityIdentifier = identifier
    transitionGlass.accessibilityIdentifier = identifier + "-transitionGlass"
    bar.itemPositioning = .fill
    bar.itemSpacing = 0
    bar.tintColor = UIColor(AppDesign.accent)
    if #unavailable(iOS 26) {
      let appearance = UITabBarAppearance()
      appearance.configureWithDefaultBackground()
      appearance.backgroundEffect = UIBlurEffect(style: .systemChromeMaterial)
      appearance.shadowColor = .clear
      bar.standardAppearance = appearance
      bar.scrollEdgeAppearance = appearance
      bar.layer.cornerRadius = 31
      bar.layer.cornerCurve = .continuous
      bar.clipsToBounds = true
    }
    addSubview(bar)
    glassEffect.frame = transitionGlass.bounds
    glassEffect.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    transitionGlass.addSubview(glassEffect)
    transitionGlass.isHidden = true
    addSubview(transitionGlass)
    transitionSelection.accessibilityIdentifier = identifier + "-transitionSelection"
    transitionSelection.backgroundColor = .secondarySystemFill
    transitionSelection.layer.cornerCurve = .continuous
    transitionSelection.isUserInteractionEnabled = false
    transitionSelection.isHidden = true
    addSubview(transitionSelection)
  }

  private static func makeGlassEffect() -> UIVisualEffectView {
    let view: UIVisualEffectView
    if #available(iOS 26, *) {
      let effect = UIGlassEffect(style: .regular)
      effect.isInteractive = true
      view = UIVisualEffectView(effect: effect)
      view.cornerConfiguration = .capsule()
    } else {
      view = UIVisualEffectView(effect: UIBlurEffect(style: .systemMaterial))
    }
    view.layer.cornerRadius = 31
    view.layer.cornerCurve = .continuous
    view.clipsToBounds = true
    return view
  }

  required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

  private static func dockImage(for item: DockItem, selected: Bool, traits: UITraitCollection) -> UIImage? {
    guard let kubai = KubaiIconName.fromSymbol(item.symbol) else {
      return UIImage(systemName: item.symbol)
    }
    if selected && kubai == .chart {
      let accent = UIColor(AppDesign.accent).resolvedColor(with: traits)
      let teal = UIColor(AppDesign.iconSecondary).resolvedColor(with: traits)
      return KubaiIconView.uiImage(
        kubai,
        size: 22,
        strokeWidth: 1.9,
        color: accent,
        secondaryColor: teal,
        renderingMode: .alwaysOriginal
      )
    }
    return KubaiIconView.uiImage(kubai, size: 22, strokeWidth: 1.85, renderingMode: .alwaysTemplate)
  }

  /// Syncs selection on an already-configured `UITabBar` without replacing items or forcing layout.
  func syncSelection(_ selection: Int?) {
    selectedID = selection
    let target = bar.items?.first { $0.tag == selection }
    if bar.selectedItem !== target {
      bar.selectedItem = target
    }
  }

  private var pendingIconTag: Int?
  private var pendingIconReduceMotion = false

  /// Plays the Kubai motion on the tapped item. iOS 26 draws the selected glyph more than
  /// once (button plus the glass lens copy), so every image view showing this item's image
  /// is animated; a tap that starts a 4+1 ⇄ 1+3 morph plays once the real bar is back.
  func animateSelectedIcon(tag: Int, reduceMotion: Bool) {
    guard !reduceMotion else { return }
    if transitioning {
      pendingIconTag = tag
      pendingIconReduceMotion = reduceMotion
      return
    }
    guard let index = items.firstIndex(where: { $0.id == tag }),
          let name = KubaiIconName.fromSymbol(items[index].symbol),
          let item = cached[tag] else { return }
    bar.layoutIfNeeded()
    var views: [UIImageView] = []
    collectImageViews(in: bar, item: item, into: &views)
    if views.isEmpty {
      let layout = nativeLayout()
      if layout.controls.indices.contains(index) {
        collectImageViews(in: layout.controls[index], item: nil, into: &views)
      }
    }
    let selected = bar.selectedItem?.tag == tag
    for iconView in views {
      let color = ((selected ? bar.tintColor : iconView.tintColor) ?? .label).resolvedColor(with: traitCollection)
      let secondary = selected && name == .chart ? UIColor(AppDesign.iconSecondary).resolvedColor(with: traitCollection) : nil
      let frames = (0...20).compactMap { frame in
        KubaiIconView.uiImage(
          name,
          size: 22,
          strokeWidth: secondary == nil ? 1.85 : 1.9,
          color: color,
          secondaryColor: secondary,
          renderingMode: .alwaysOriginal,
          motionProgress: CGFloat(frame) / 20
        ).cgImage
      }
      let motion = CAKeyframeAnimation(keyPath: "contents")
      motion.values = frames
      motion.calculationMode = .discrete
      motion.duration = name == .book ? 0.56 : 0.4
      iconView.layer.add(motion, forKey: "openless.kubaiTap")
    }
  }

  private func collectImageViews(in view: UIView, item: UITabBarItem?, into result: inout [UIImageView]) {
    for subview in view.subviews {
      if let imageView = subview as? UIImageView, let image = imageView.image, !imageView.isHidden {
        if let item {
          if image == item.image || image == item.selectedImage { result.append(imageView) }
        } else if image.size == CGSize(width: 22, height: 22) {
          result.append(imageView)
        }
      }
      collectImageViews(in: subview, item: item, into: &result)
    }
  }

  func configure(items: [DockItem], selection: Int?, language: String) -> Bool {
    let selectionChanged = selectedID != selection
    selectedID = selection
    guard self.items != items || self.language != language else {
      if selectionChanged { syncSelection(selection) }
      return selectionChanged
    }
    self.items = items
    self.language = language
    let bundle = Bundle.main.path(forResource: language == "en" ? "en" : "zh-Hans", ofType: "lproj")
      .flatMap(Bundle.init(path:)) ?? .main
    pendingItems = items.map { item in
      let normalImage = Self.dockImage(for: item, selected: false, traits: traitCollection)
      let selectedImage = Self.dockImage(for: item, selected: true, traits: traitCollection)
      let value = cached[item.id] ?? UITabBarItem(title: nil, image: normalImage, selectedImage: selectedImage)
      value.tag = item.id
      value.image = normalImage
      value.selectedImage = selectedImage
      cached[item.id] = value
      value.title = bundle.localizedString(forKey: item.title, value: item.title, table: nil)
      value.accessibilityIdentifier = identifier == "primaryDock"
        ? (items.count == 1 ? "dockDictionary" : "dockTab-\(item.id)")
        : (items.count == 1 ? "dockStyles" : "dockStyle-" + StyleLibrarySection.allCases[item.id].rawValue)
      return value
    }
    setNeedsLayout()
    return true
  }

  override func traitCollectionDidChange(_ previousTraitCollection: UITraitCollection?) {
    super.traitCollectionDidChange(previousTraitCollection)
    if traitCollection.hasDifferentColorAppearance(comparedTo: previousTraitCollection) {
      for item in items {
        if let tabItem = cached[item.id], item.id == 0 {
          tabItem.selectedImage = Self.dockImage(for: item, selected: true, traits: traitCollection)
        }
      }
    }
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    let fitted = bar.sizeThatFits(platterFrame.size)
    gutter = max(0, fitted.height - platterFrame.height)
    let nextBarFrame = CGRect(
      x: platterFrame.minX - gutter,
      y: platterFrame.minY,
      width: platterFrame.width + 2 * gutter,
      height: fitted.height
    )
    if bar.frame != nextBarFrame {
      bar.frame = nextBarFrame
    }
    commitItems()
    if !transitioning {
      transitionGlass.frame = nativeLayout().frame
    }
  }

  func capturePresentation() -> () -> Void {
    let frame = transitionGlass.layer.presentation()?.frame ?? transitionGlass.frame
    let glassAlpha = CGFloat(transitionGlass.layer.presentation()?.opacity ?? Float(transitionGlass.alpha))
    let barAlpha = CGFloat(bar.layer.presentation()?.opacity ?? Float(bar.alpha))
    let selectionFrame = transitionSelection.layer.presentation()?.frame ?? transitionSelection.frame
    let selectionAlpha = CGFloat(transitionSelection.layer.presentation()?.opacity ?? Float(transitionSelection.alpha))
    let restoreItems = (outgoing + incoming).map { $0.capturePresentation() }
    return { [self] in
      transitionGlass.layer.removeAllAnimations()
      bar.layer.removeAllAnimations()
      transitionSelection.layer.removeAllAnimations()
      transitionGlass.frame = frame
      transitionGlass.alpha = glassAlpha
      bar.alpha = barAlpha
      transitionSelection.frame = selectionFrame
      transitionSelection.alpha = selectionAlpha
      restoreItems.forEach { $0() }
    }
  }

  func beginTransition() {
    if transitioning {
      startFrame = transitionGlass.frame
      outgoing += incoming
      incoming = []
      if !bar.isHidden, bar.alpha > 0 {
        let nativeItems = makeMorphItems()
        nativeItems.forEach { $0.alpha = bar.alpha }
        outgoing += nativeItems
        glassEffect.removeFromSuperview()
        glassEffect = Self.makeGlassEffect()
        glassEffect.frame = transitionGlass.bounds
        glassEffect.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        transitionGlass.addSubview(glassEffect)
      }
    } else {
      let layout = nativeLayout()
      startFrame = layout.frame
      transitionSelection.frame = selectionFrame(in: layout)
      transitionSelection.alpha = selectedID == nil ? 0 : 1
      outgoing = makeMorphItems()
    }
    transitionGlass.frame = startFrame
    transitionGlass.alpha = 1
    transitionGlass.isHidden = false
    transitionSelection.layer.cornerRadius = transitionSelection.bounds.height / 2
    transitionSelection.isHidden = false
    bar.alpha = 0
    bar.isHidden = true
    transitioning = true
  }

  func prepareIncomingItems() {
    let layout = nativeLayout()
    destinationFrame = layout.frame
    destinationSelectionFrame = selectionFrame(in: layout)
    if transitionSelection.alpha == 0 {
      let width = min(max(0, startFrame.width - 6), destinationSelectionFrame.width)
      transitionSelection.frame = CGRect(
        x: startFrame.midX - width / 2,
        y: startFrame.minY + 4,
        width: width,
        height: max(0, startFrame.height - 8)
      )
      transitionSelection.layer.cornerRadius = transitionSelection.bounds.height / 2
    }
    incoming = makeMorphItems(layout: layout)
    for item in incoming {
      item.center = CGPoint(x: startFrame.midX, y: startFrame.midY)
      item.transform = .identity
      item.alpha = 0
    }
  }

  func animateTransition() {
    transitionGlass.frame = destinationFrame
    transitionSelection.frame = destinationSelectionFrame
    transitionSelection.layer.cornerRadius = destinationSelectionFrame.height / 2
    transitionSelection.alpha = selectedID == nil ? 0 : 1
    for item in outgoing {
      item.center = CGPoint(x: destinationFrame.midX, y: destinationFrame.midY)
      item.transform = CGAffineTransform(scaleX: 0.84, y: 0.84)
      item.alpha = 0
    }
    for item in incoming {
      item.center = item.destination
      item.transform = .identity
      item.alpha = 1
    }
  }

  /// Swaps the morph glass for the real bar in one frame, at the same geometry. Fading a
  /// glass `UIVisualEffectView` (or the bar that hosts one) is unsupported and was the
  /// source of the whole-dock flash; only the plain glyph snapshots fade afterwards.
  func prepareHandoff() {
    bar.layer.removeAllAnimations()
    transitionGlass.layer.removeAllAnimations()
    bar.alpha = 1
    bar.isHidden = false
    transitionGlass.isHidden = true
    transitionSelection.isHidden = true
    for item in outgoing { item.alpha = 0 }
  }

  func animateHandoff() {
    for item in incoming { item.alpha = 0 }
  }

  func finishTransition() {
    transitioning = false
    transitionGlass.isHidden = true
    transitionGlass.alpha = 1
    transitionSelection.isHidden = true
    bar.isHidden = false
    bar.alpha = 1
    for item in outgoing + incoming {
      if item.isTracking {
        item.alpha = 0
        item.removeAfterTracking = true
      } else {
        item.removeFromSuperview()
      }
    }
    outgoing = []
    incoming = []
    let requested = pendingIconTag
    pendingIconTag = nil
    if let requested, let tag = items.contains(where: { $0.id == requested }) ? requested : selectedID {
      let reduce = pendingIconReduceMotion
      DispatchQueue.main.async { [weak self] in self?.animateSelectedIcon(tag: tag, reduceMotion: reduce) }
    }
  }

  private struct NativeLayout {
    let frame: CGRect
    let controls: [UIControl]
  }

  private func selectionFrame(in layout: NativeLayout) -> CGRect {
    let index = items.firstIndex { $0.id == selectedID } ?? 0
    let width = layout.frame.width / CGFloat(max(1, items.count))
    return CGRect(
      x: layout.frame.minX + width * CGFloat(index) + 3,
      y: layout.frame.minY + 4,
      width: max(0, width - 6),
      height: max(0, layout.frame.height - 8)
    )
  }

  private func nativeLayout() -> NativeLayout {
    func groups(in parent: UIView) -> [(UIView, [UIControl])] {
      let controls = parent.subviews.compactMap { $0 as? UIControl }.filter {
        !$0.isHidden && $0.bounds.width > 1 && $0.bounds.height > 1
      }
      let own = controls.count == items.count && !controls.isEmpty ? [(parent, controls)] : []
      return own + parent.subviews.flatMap { groups(in: $0) }
    }
    guard let (container, controls) = groups(in: bar).last else {
      return NativeLayout(frame: platterFrame, controls: [])
    }
    var frame = platterFrame
    let candidate = container.convert(container.bounds, to: self)
    if container !== bar,
      candidate.height > 1,
      candidate.height <= platterFrame.height + 1,
      candidate.width > 1,
      candidate.width <= bar.bounds.width
    {
      frame = candidate
    }
    return NativeLayout(
      frame: frame,
      controls: controls.sorted {
        $0.convert($0.bounds, to: self).midX < $1.convert($1.bounds, to: self).midX
      }
    )
  }

  private func makeMorphItems(layout: NativeLayout? = nil) -> [DockMorphItem] {
    let layout = layout ?? nativeLayout()
    let bundle = Bundle.main.path(forResource: language == "en" ? "en" : "zh-Hans", ofType: "lproj")
      .flatMap(Bundle.init(path:)) ?? .main
    let width = layout.frame.width / CGFloat(max(1, items.count))
    let native = layout.controls
    return items.enumerated().map { index, item in
      let title = bundle.localizedString(forKey: item.title, value: item.title, table: nil)
      // Render vector-crisp morph glyphs directly instead of `control.layer.render(in:)`
      // so iOS 26 Liquid Glass UITabBarButtons never stall the main thread or flash solid tint blocks.
      let itemWidth: CGFloat
      let destination: CGPoint
      if native.count == items.count {
        let control = native[index]
        let frame = control.convert(control.bounds, to: self)
        itemWidth = max(44, frame.width)
        destination = CGPoint(x: frame.midX, y: frame.midY)
      } else {
        itemWidth = max(44, width)
        destination = CGPoint(x: layout.frame.minX + width * (CGFloat(index) + 0.5), y: layout.frame.midY)
      }
      let view = DockMorphItem(
        title: title,
        symbol: item.symbol,
        selected: item.id == selectedID,
        width: itemWidth,
        tint: bar.tintColor ?? UIColor(AppDesign.accent)
      )
      view.destination = destination
      view.accessibilityIdentifier = "dockMorph-\(identifier)-\(item.id)"
      view.center = view.destination
      view.addAction(UIAction { [weak self] _ in self?.onItemSelect?(item.id) }, for: .touchUpInside)
      addSubview(view)
      return view
    }
  }

  private func commitItems() {
    guard let pendingItems else { return }
    self.pendingItems = nil
    UIView.performWithoutAnimation {
      bar.setItems(pendingItems, animated: false)
      bar.setNeedsLayout()
      bar.layoutIfNeeded()
      let selection = bar.items?.first { $0.tag == selectedID }
      if bar.selectedItem !== selection {
        bar.selectedItem = selection
        bar.layoutIfNeeded()
      }
    }
  }

  override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
    if transitioning {
      let visible = transitionGlass.layer.presentation()?.frame ?? transitionGlass.frame
      guard visible.contains(point) else { return nil }
      let candidates = (incoming + outgoing).filter { ($0.layer.presentation()?.opacity ?? Float($0.alpha)) > 0.1 }
      return candidates.min { left, right in
        abs((left.layer.presentation()?.position ?? left.center).x - point.x)
          < abs((right.layer.presentation()?.position ?? right.center).x - point.x)
      }
    }
    let visible = bar.layer.presentation()?.frame ?? bar.frame
    let hitArea = CGRect(
      x: visible.minX + gutter,
      y: visible.minY,
      width: max(0, visible.width - 2 * gutter),
      height: platterFrame.height
    )
    guard hitArea.contains(point) else { return nil }
    return super.hitTest(point, with: event)
  }
}

@MainActor
private final class DockMorphItem: UIButton {
  private let imageViewHost: UIImageView
  var destination = CGPoint.zero
  var removeAfterTracking = false

  private static var imageCache: [String: UIImage] = [:]

  convenience init(title: String, symbol: String, selected: Bool, width: CGFloat, tint: UIColor) {
    let style = UITraitCollection.current.userInterfaceStyle.rawValue
    let key = "\(title)|\(symbol)|\(selected)|\(Int(width.rounded()))|\(style)"
    if let cached = Self.imageCache[key] {
      self.init(image: cached, title: title)
      return
    }
    let size = CGSize(width: width, height: 62)
    let image = UIGraphicsImageRenderer(size: size).image { _ in
      let color = selected ? tint : UIColor.label
      let icon: UIImage?
      if let kubai = KubaiIconName.fromSymbol(symbol) {
        icon = KubaiIconView.uiImage(kubai, size: 22, strokeWidth: 1.85, color: color, renderingMode: .alwaysOriginal)
      } else {
        let configuration = UIImage.SymbolConfiguration(pointSize: 22, weight: .regular)
        icon = UIImage(systemName: symbol, withConfiguration: configuration)?
          .withTintColor(color, renderingMode: .alwaysOriginal)
      }
      if let icon {
        icon.draw(at: CGPoint(x: (width - icon.size.width) / 2, y: 10))
      }
      let attributes: [NSAttributedString.Key: Any] = [
        .font: UIFont.systemFont(ofSize: 10, weight: selected ? .semibold : .medium),
        .foregroundColor: color,
      ]
      let text = title as NSString
      let textSize = text.size(withAttributes: attributes)
      text.draw(at: CGPoint(x: (width - textSize.width) / 2, y: 39), withAttributes: attributes)
    }
    if Self.imageCache.count > 64 { Self.imageCache.removeAll() }
    Self.imageCache[key] = image
    self.init(image: image, title: title)
  }

  init(image: UIImage, title: String) {
    imageViewHost = UIImageView(image: image)
    super.init(frame: CGRect(origin: .zero, size: image.size))
    imageViewHost.frame = bounds
    addSubview(imageViewHost)
    accessibilityLabel = title
  }

  required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

  func capturePresentation() -> () -> Void {
    let position = layer.presentation()?.position ?? center
    let opacity = CGFloat(layer.presentation()?.opacity ?? Float(alpha))
    let currentTransform = layer.presentation().map { CATransform3DGetAffineTransform($0.transform) } ?? transform
    return { [self] in
      layer.removeAllAnimations()
      center = position
      alpha = opacity
      transform = currentTransform
    }
  }

  override func endTracking(_ touch: UITouch?, with event: UIEvent?) {
    super.endTracking(touch, with: event)
    if removeAfterTracking { removeFromSuperview() }
  }

  override func cancelTracking(with event: UIEvent?) {
    super.cancelTracking(with: event)
    if removeAfterTracking { removeFromSuperview() }
  }
}
