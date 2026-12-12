import OpenLessShared
import UIKit

/// Pure gesture tracker for the arc translation selector (testable independently in `OpenLessAppTests`).
struct TranslationSelectionGesture: Equatable, Sendable {
  private(set) var isSelecting = false
  private(set) var selectedID: String?

  mutating func begin() {
    isSelecting = true
    selectedID = nil
  }

  mutating func move(hitID: String?) {
    guard isSelecting else { return }
    selectedID = hitID
  }

  mutating func release() -> String? {
    guard isSelecting else { return nil }
    let chosen = selectedID
    isSelecting = false
    selectedID = nil
    return chosen
  }

  mutating func cancel() {
    isSelecting = false
    selectedID = nil
  }
}

/// Option displayed on an arc button in `TranslationArcView`.
struct TranslationArcOption: Equatable, Hashable, Identifiable, Sendable {
  let id: String
  let title: String

  init(id: String, title: String? = nil) {
    self.id = id
    self.title = title ?? id
  }
}

/// Fast arc-shaped translation target picker with explicit cancellation zone and paging.
/// Three visible targets form an arc per page so every configured target stays reachable.
/// Compiled into both `OpenLessKeyboard` and `OpenLessAppTests` — zero dependency on
/// other Keyboard-private files.
@MainActor
final class TranslationArcView: UIView {
  var onChoose: ((String) -> Void)?
  var onCancel: (() -> Void)?

  var appLanguage: AppLanguage = .system {
    didSet {
      guard appLanguage != oldValue else { return }
      previous.setTitle(uiText.text("‹ 上一组"), for: .normal)
      nextPage.setTitle(uiText.text("下一组 ›"), for: .normal)
      cancel.accessibilityLabel = uiText.text("取消翻译选择")
      rebuild()
    }
  }

  private var uiText: InterfaceLocalizer { InterfaceLocalizer(language: appLanguage) }
  private let scroll = UIScrollView()
  private let content = UIView()
  private let hint = UILabel()
  private let cancellationSurface = TranslationCancellationSurface()
  private let pages = UIStackView()
  private let previous = GlassArcButton(cornerRadius: 16)
  private let nextPage = GlassArcButton(cornerRadius: 16)
  private let cancel = UIButton(type: .system)
  private var buttons: [GlassArcButton] = []
  private let slotButtons: [GlassArcButton] = (0..<3).map { _ in GlassArcButton(cornerRadius: 14) }
  private var slotOptionIDs: [String] = []
  private var targets: [TranslationArcOption] = []
  private var activeOptionID: String?
  private var page = 0
  private var edgeHeld = false
  private(set) var gesture = TranslationSelectionGesture()
  private let measureLabel = UILabel()
  private var cachedButtonHeightKey: String = ""
  private var cachedButtonHeight: CGFloat = 52
  private var pageAnimator: UIViewPropertyAnimator?

  override init(frame: CGRect) {
    super.init(frame: frame)
    backgroundColor = .clear
    accessibilityViewIsModal = true

    scroll.contentInsetAdjustmentBehavior = .never
    scroll.showsVerticalScrollIndicator = false
    addSubview(scroll)
    scroll.addSubview(content)

    cancellationSurface.isUserInteractionEnabled = false
    content.addSubview(cancellationSurface)

    hint.font = .preferredFont(forTextStyle: .footnote)
    hint.adjustsFontForContentSizeCategory = true
    hint.textAlignment = .center
    hint.numberOfLines = 0
    hint.textColor = .secondaryLabel
    content.addSubview(hint)

    pages.axis = .horizontal
    pages.distribution = .equalSpacing
    previous.setTitle(uiText.text("‹ 上一组"), for: .normal)
    nextPage.setTitle(uiText.text("下一组 ›"), for: .normal)
    for button in [previous, nextPage] {
      button.titleLabel?.font = .preferredFont(forTextStyle: .footnote)
      button.titleLabel?.adjustsFontForContentSizeCategory = true
      button.horizontalPadding = 12
      button.verticalPadding = 5
      button.setTitleColor(.label, for: .normal)
      button.setTitleColor(.tertiaryLabel, for: .disabled)
    }
    previous.accessibilityIdentifier = "translationPreviousPage"
    nextPage.accessibilityIdentifier = "translationNextPage"
    previous.addAction(UIAction { [weak self] _ in self?.turn(-1) }, for: .touchUpInside)
    nextPage.addAction(UIAction { [weak self] _ in self?.turn(1) }, for: .touchUpInside)
    pages.addArrangedSubview(previous)
    pages.addArrangedSubview(nextPage)
    content.addSubview(pages)

    cancel.titleLabel?.font = .preferredFont(forTextStyle: .body)
    cancel.titleLabel?.adjustsFontForContentSizeCategory = true
    cancel.titleLabel?.numberOfLines = 0
    cancel.titleLabel?.textAlignment = .center
    cancel.tintColor = .label
    cancel.contentVerticalAlignment = .top
    cancel.accessibilityLabel = uiText.text("取消翻译选择")
    cancel.accessibilityIdentifier = "translationCancel"
    cancel.addAction(UIAction { [weak self] _ in self?.onCancel?() }, for: .touchUpInside)
    content.addSubview(cancel)

    measureLabel.numberOfLines = 2
    for (slotIndex, button) in slotButtons.enumerated() {
      button.titleLabel?.font = .preferredFont(forTextStyle: .subheadline)
      button.titleLabel?.adjustsFontForContentSizeCategory = true
      button.titleLabel?.numberOfLines = 2
      button.titleLabel?.textAlignment = .center
      button.isHidden = true
      button.addAction(UIAction { [weak self] _ in
        guard let self, slotIndex < self.slotOptionIDs.count else { return }
        self.onChoose?(self.slotOptionIDs[slotIndex])
      }, for: .touchUpInside)
      content.addSubview(button)
    }

    if #available(iOS 17.0, *) {
      registerForTraitChanges(
        [UITraitUserInterfaceStyle.self, UITraitPreferredContentSizeCategory.self]
      ) { (self: Self, _) in
        self.updateSelection()
        self.setNeedsLayout()
      }
    }
  }

  required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

  override func traitCollectionDidChange(_ previousTraitCollection: UITraitCollection?) {
    super.traitCollectionDidChange(previousTraitCollection)
    guard #unavailable(iOS 17.0) else { return }
    if traitCollection.userInterfaceStyle != previousTraitCollection?.userInterfaceStyle
      || traitCollection.preferredContentSizeCategory != previousTraitCollection?.preferredContentSizeCategory
    {
      updateSelection()
      setNeedsLayout()
    }
  }

  func configure(targets languages: [String], activeLanguage: String? = nil, startGesture: Bool = false) {
    let options = languages
      .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
      .filter { !$0.isEmpty }
      .map { TranslationArcOption(id: $0, title: $0) }
    configure(options: options, activeID: activeLanguage, startGesture: startGesture)
  }

  func configure(options: [TranslationArcOption], activeID: String? = nil, startGesture: Bool = false) {
    targets = options
    activeOptionID = activeID
    if let activeID, let idx = options.firstIndex(where: { $0.id == activeID }) {
      page = idx / 3
    } else {
      page = 0
    }
    edgeHeld = false
    if startGesture {
      gesture.begin()
    } else {
      gesture.cancel()
    }
    rebuild()
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    scroll.frame = bounds
    let width = bounds.width
    guard width > 0 else { return }

    let vertical = traitCollection.preferredContentSizeCategory.isAccessibilityCategory
    let compact = !vertical && bounds.height <= 240
    let hintHeight = max(20, hint.sizeThatFits(CGSize(width: max(1, width - 32), height: .greatestFiniteMagnitude)).height)
    hint.frame = CGRect(x: 16, y: compact ? 6 : 18, width: max(1, width - 32), height: hintHeight)

    let count = max(1, buttons.count)
    let canonicalSlotCount = min(3, max(1, targets.count))
    let gap: CGFloat = 10
    let buttonWidth = vertical
      ? max(44, width - 32)
      : min(190, max(44, (width - 32 - CGFloat(canonicalSlotCount - 1) * gap) / CGFloat(canonicalSlotCount)))
    // Measure uniform button height across ALL targets (cached per width/targets/language/Dynamic Type).
    let heightCacheKey = "\(Int(buttonWidth.rounded()))|\(appLanguage.rawValue)|\(traitCollection.preferredContentSizeCategory.rawValue)|\(targets.map(\.id).joined(separator: ","))"
    let buttonHeight: CGFloat
    if heightCacheKey == cachedButtonHeightKey {
      buttonHeight = cachedButtonHeight
    } else {
      measureLabel.font = UIFont.preferredFont(forTextStyle: .subheadline)
      let maxTitleHeight = targets.map { option -> CGFloat in
        measureLabel.text = TranslationLanguageDisplay.displayName(for: option.title, language: appLanguage)
        return measureLabel.sizeThatFits(CGSize(width: max(20, buttonWidth - 16), height: .greatestFiniteMagnitude)).height
      }.max() ?? 20
      buttonHeight = max(52, ceil(maxTitleHeight) + 20)
      cachedButtonHeightKey = heightCacheKey
      cachedButtonHeight = buttonHeight
    }
    let rowWidth = CGFloat(count) * buttonWidth + CGFloat(count - 1) * gap
    let rowY = hint.frame.maxY + (compact ? 8 : 20)
    let arcDropUnit: CGFloat = compact ? 10 : 18

    for (index, button) in buttons.enumerated() {
      let offset = CGFloat(index) - CGFloat(buttons.count - 1) / 2
      button.transform = .identity
      button.bounds = CGRect(x: 0, y: 0, width: buttonWidth, height: buttonHeight)
      button.center = vertical
        ? CGPoint(x: width / 2, y: rowY + buttonHeight / 2 + CGFloat(index) * (buttonHeight + gap))
        : CGPoint(
          x: (width - rowWidth) / 2 + buttonWidth / 2 + CGFloat(index) * (buttonWidth + gap),
          y: rowY + buttonHeight / 2 + abs(offset) * arcDropUnit
        )
      button.layer.cornerRadius = 14
      button.layer.cornerCurve = .continuous
      if !vertical {
        button.transform = CGAffineTransform(rotationAngle: offset * 0.08)
      }
    }

    // Reserve canonical 3-slot envelope bottom so paging bar & cancel button stay pinned on every page.
    let maxCanonicalOffset = CGFloat(canonicalSlotCount - 1) / 2
    let canonicalButtonsBottom: CGFloat = vertical
      ? rowY + CGFloat(canonicalSlotCount) * buttonHeight + CGFloat(max(0, canonicalSlotCount - 1)) * gap
      : rowY + buttonHeight + maxCanonicalOffset * arcDropUnit + 6
    let buttonsBottom = max(canonicalButtonsBottom, buttons.map(\.frame.maxY).max() ?? rowY)
    let pagesY = buttonsBottom + (compact ? 6 : 14)
    let pagesHeight: CGFloat = pages.isHidden ? 0 : 32
    pages.frame = CGRect(x: 16, y: pagesY, width: max(1, width - 32), height: pagesHeight)

    let cancelTop = pages.frame.maxY + (compact ? 6 : 12)
    let cancelHeight = max(48, bounds.height - cancelTop)
    cancellationSurface.frame = CGRect(x: 0, y: max(0, cancelTop - 16), width: width, height: cancelHeight + 16)
    cancel.frame = CGRect(x: 16, y: cancelTop + 8, width: max(1, width - 32), height: max(40, cancelHeight - 12))

    let contentHeight = max(bounds.height, cancel.frame.maxY + 8)
    content.frame = CGRect(x: 0, y: 0, width: width, height: contentHeight)
    scroll.contentSize = content.frame.size
  }

  private func turn(_ delta: Int) {
    guard !targets.isEmpty else { return }
    let maxPage = max(0, (targets.count - 1) / 3)
    let next = min(maxPage, max(0, page + delta))
    guard next != page else { return }
    page = next
    gesture.move(hitID: nil)
    rebuild(slideDirection: delta > 0 ? 1 : -1)
  }

  private func rebuild(slideDirection: CGFloat = 0) {
    pageAnimator?.stopAnimation(true)
    pageAnimator = nil

    let visibleOptions = Array(targets.dropFirst(page * 3).prefix(3))
    slotOptionIDs = visibleOptions.map(\.id)
    var activeButtons: [GlassArcButton] = []
    for (index, button) in slotButtons.enumerated() {
      if index < visibleOptions.count {
        let option = visibleOptions[index]
        let displayTitle = TranslationLanguageDisplay.displayName(for: option.title, language: appLanguage)
        button.setTitle(displayTitle, for: .normal)
        button.accessibilityIdentifier = "translationTarget.\(option.id)"
        button.accessibilityHint = uiText.text("选择此语言并开始翻译录音")
        button.isHidden = false
        button.alpha = 1
        activeButtons.append(button)
      } else {
        button.isHidden = true
      }
    }
    buttons = activeButtons
    previous.isEnabled = page > 0
    nextPage.isEnabled = (page + 1) * 3 < targets.count
    pages.isHidden = targets.count <= 3
    updateSelection(animated: false)
    setNeedsLayout()
    layoutIfNeeded()

    if slideDirection != 0 && !UIAccessibility.isReduceMotionEnabled {
      let restingTransforms = buttons.map(\.transform)
      for (index, button) in buttons.enumerated() {
        button.alpha = 0.25
        button.transform = restingTransforms[index].translatedBy(x: slideDirection * 18, y: 0)
      }
      let timing = UICubicTimingParameters(controlPoint1: CGPoint(x: 0.22, y: 1.0), controlPoint2: CGPoint(x: 0.36, y: 1.0))
      let animator = UIViewPropertyAnimator(duration: 0.22, timingParameters: timing)
      animator.addAnimations {
        for (index, button) in self.buttons.enumerated() {
          button.alpha = 1
          button.transform = restingTransforms[index]
        }
      }
      pageAnimator = animator
      animator.startAnimation()
    }
  }

  func move(to point: CGPoint) {
    guard gesture.isSelecting else { return }
    let edge = bounds.contains(point) && point.y < bounds.midY && (point.x < 12 || point.x > bounds.width - 12)
    if edge && !edgeHeld { turn(point.x < 12 ? -1 : 1) }
    edgeHeld = edge
    let previousID = gesture.selectedID
    gesture.move(hitID: target(at: point))
    if gesture.selectedID != previousID {
      updateSelection(animated: true)
    }
  }

  /// Terminal touch is authoritative even if UIKit coalesced the last move.
  /// Releasing at a paging edge never changes pages or selects an unseen target.
  func release(at point: CGPoint) -> String? {
    guard !isHidden else {
      interrupt()
      return nil
    }
    layoutIfNeeded()
    gesture.move(hitID: target(at: point))
    let selected = gesture.release()
    edgeHeld = false
    updateSelection(animated: false)
    return selected
  }

  func interrupt() {
    gesture.cancel()
    edgeHeld = false
    updateSelection(animated: false)
  }

  private func target(at point: CGPoint) -> String? {
    guard bounds.contains(point), gesture.isSelecting else { return nil }
    // Convert into each rotated button rather than its enclosing axis-aligned frame.
    return buttons.enumerated().first { _, button in
      button.point(inside: button.convert(point, from: self), with: nil)
    }.map { targets[page * 3 + $0.offset].id }
  }

  private func updateSelection(animated: Bool = false) {
    let accessible = traitCollection.preferredContentSizeCategory.isAccessibilityCategory
    let isDark = traitCollection.userInterfaceStyle == .dark
    let isDragGesture = gesture.isSelecting
    if isDragGesture {
      hint.text = uiText.text(gesture.selectedID == nil ? (accessible ? "选择翻译语言" : "向上滑动以选择") : "释放以翻译")
      cancel.setTitle(uiText.text(gesture.selectedID == nil && !accessible ? "松开以取消" : "取消"), for: .normal)
    } else {
      hint.text = uiText.text("选择翻译语言")
      cancel.setTitle(uiText.text("取消"), for: .normal)
    }
    previous.applyGlassAppearance(selected: false, isDark: isDark, animated: false)
    nextPage.applyGlassAppearance(selected: false, isDark: isDark, animated: false)
    let highlightedID = isDragGesture ? gesture.selectedID : activeOptionID
    for (index, button) in buttons.enumerated() {
      guard page * 3 + index < targets.count else { continue }
      let selected = targets[page * 3 + index].id == highlightedID
      button.applyGlassAppearance(selected: selected, isDark: isDark, animated: animated)
      button.setTitleColor(selected ? .white : .label, for: .normal)
      button.accessibilityTraits = selected ? [.button, .selected] : .button
    }
  }

  override func didMoveToWindow() {
    super.didMoveToWindow()
    if window == nil { interrupt() }
  }
}

/// Interactive Liquid Glass / frosted glass button backing arc translation targets & paging pills.
@MainActor
private final class GlassArcButton: UIButton {
  private let glassView = UIVisualEffectView()
  private let cornerRadius: CGFloat
  private var lastAppliedSelected: Bool?
  private var lastAppliedDark: Bool?
  var horizontalPadding: CGFloat = 0
  var verticalPadding: CGFloat = 0

  init(cornerRadius: CGFloat) {
    self.cornerRadius = cornerRadius
    super.init(frame: .zero)
    backgroundColor = .clear
    clipsToBounds = true
    layer.cornerRadius = cornerRadius
    layer.cornerCurve = .continuous

    glassView.isUserInteractionEnabled = false
    glassView.layer.cornerRadius = cornerRadius
    glassView.layer.cornerCurve = .continuous
    glassView.clipsToBounds = true
    addSubview(glassView)
  }

  required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

  override var intrinsicContentSize: CGSize {
    let base = super.intrinsicContentSize
    return CGSize(
      width: base.width + horizontalPadding * 2,
      height: max(32, base.height + verticalPadding * 2)
    )
  }

  override var isHighlighted: Bool {
    didSet {
      alpha = isHighlighted ? 0.82 : 1.0
    }
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    glassView.frame = bounds
    sendSubviewToBack(glassView)
  }

  func applyGlassAppearance(selected: Bool, isDark: Bool, animated: Bool = false) {
    if lastAppliedSelected == selected && lastAppliedDark == isDark {
      return
    }
    lastAppliedSelected = selected
    lastAppliedDark = isDark
    let apply = {
      self.backgroundColor = .clear
      if #available(iOS 26.0, *) {
        let effect = UIGlassEffect(style: .regular)
        effect.isInteractive = true
        effect.tintColor = selected ? UIColor.systemBlue : nil
        self.glassView.effect = effect
        self.glassView.contentView.backgroundColor = selected ? UIColor.systemBlue.withAlphaComponent(0.34) : .clear
        self.layer.borderWidth = 0
      } else {
        self.glassView.effect = UIBlurEffect(style: .systemUltraThinMaterial)
        self.glassView.contentView.backgroundColor = selected
          ? UIColor.systemBlue.withAlphaComponent(0.84)
          : (isDark ? UIColor(white: 0.16, alpha: 0.45) : UIColor.white.withAlphaComponent(0.48))
        self.layer.borderWidth = 0.75
        self.layer.borderColor = (
          selected
            ? UIColor.white.withAlphaComponent(0.45)
            : (isDark ? UIColor.white.withAlphaComponent(0.20) : UIColor.white.withAlphaComponent(0.82))
        ).cgColor
      }
    }
    if animated && !UIAccessibility.isReduceMotionEnabled {
      UIView.animate(withDuration: 0.16, delay: 0, options: [.curveEaseOut, .allowUserInteraction], animations: apply)
    } else {
      apply()
    }
  }
}

/// Static, inexpensive curved glass cancellation zone; never implies active recording.
private final class TranslationCancellationSurface: UIView {
  private let glassView = UIVisualEffectView()
  private let outline = CAShapeLayer()
  private let topRim = CAShapeLayer()

  override init(frame: CGRect) {
    super.init(frame: frame)
    outline.fillColor = UIColor.black.cgColor
    glassView.isUserInteractionEnabled = false
    glassView.layer.mask = outline
    addSubview(glassView)

    topRim.fillColor = UIColor.clear.cgColor
    topRim.lineWidth = 0.75
    layer.addSublayer(topRim)

    applyGlassEffect()

    if #available(iOS 17.0, *) {
      registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (self: Self, _) in
        self.applyGlassEffect()
        self.setNeedsLayout()
      }
    }
  }

  required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

  override func traitCollectionDidChange(_ previousTraitCollection: UITraitCollection?) {
    super.traitCollectionDidChange(previousTraitCollection)
    guard #unavailable(iOS 17.0) else { return }
    if traitCollection.userInterfaceStyle != previousTraitCollection?.userInterfaceStyle {
      applyGlassEffect()
      setNeedsLayout()
    }
  }

  private func applyGlassEffect() {
    let isDark = traitCollection.userInterfaceStyle == .dark
    if #available(iOS 26.0, *) {
      let effect = UIGlassEffect(style: .regular)
      effect.isInteractive = false
      glassView.effect = effect
      glassView.contentView.backgroundColor = .clear
    } else {
      glassView.effect = UIBlurEffect(style: .systemUltraThinMaterial)
      glassView.contentView.backgroundColor = isDark
        ? UIColor(white: 0.12, alpha: 0.35)
        : UIColor.white.withAlphaComponent(0.32)
    }
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    glassView.frame = bounds
    let isDark = traitCollection.userInterfaceStyle == .dark

    CATransaction.begin()
    CATransaction.setDisableActions(true)
    let path = UIBezierPath()
    path.move(to: CGPoint(x: 0, y: 28))
    path.addQuadCurve(to: CGPoint(x: bounds.width, y: 28), controlPoint: CGPoint(x: bounds.midX, y: -24))
    path.addLine(to: CGPoint(x: bounds.width, y: bounds.height))
    path.addLine(to: CGPoint(x: 0, y: bounds.height))
    path.close()
    outline.path = path.cgPath

    let rimPath = UIBezierPath()
    rimPath.move(to: CGPoint(x: 0, y: 28))
    rimPath.addQuadCurve(to: CGPoint(x: bounds.width, y: 28), controlPoint: CGPoint(x: bounds.midX, y: -24))
    topRim.path = rimPath.cgPath
    topRim.strokeColor = (
      isDark ? UIColor.white.withAlphaComponent(0.22) : UIColor.white.withAlphaComponent(0.82)
    ).cgColor
    CATransaction.commit()
  }
}
