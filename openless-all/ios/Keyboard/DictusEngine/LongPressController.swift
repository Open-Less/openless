// Ported from getdictus/dictus-ios (MIT License):
// DictusKeyboard/Vendored/Controllers/LongPressController.swift
import UIKit

@MainActor
protocol DictusLongPressOverlayDelegate: AnyObject {
  func longpress(didCreateOverlayContentView contentView: UIView)
  func longpressDidCancel()
  func longpress(didSelectKey key: KeyDefinition)
  func longpressFrameOfReference() -> CGRect
  func longpressKeySize() -> CGSize
}

@MainActor
protocol DictusLongPressCursorMovementDelegate: AnyObject {
  func longpress(movedCursor: Int)
  func longpressDidCancel()
  func longpressTextContext() -> (before: String, after: String)
}

@MainActor
protocol DictusLongPressBehaviorProvider: AnyObject {
  func touchesBegan(_ point: CGPoint)
  func touchesMoved(_ point: CGPoint)
  func touchesEnded(_ point: CGPoint)
}

// MARK: - Hex Spacebar Trackpad Cursor Movement Controller

@MainActor
final class DictusLongPressCursorMovementController: NSObject, DictusLongPressBehaviorProvider {
  weak var delegate: DictusLongPressCursorMovementDelegate?
  private weak var touch: UITouch?
  private let wrapWidth: CGFloat
  private var gesture: TrackpadCursor.Gesture?
  private var blankKeys: UIView?
  private var refreshTasks: [Task<Void, Never>] = []
  private var lastHapticTimestamp: TimeInterval = 0

  init(touch: UITouch?, keyboardWidth: CGFloat) {
    self.touch = touch
    self.wrapWidth = TrackpadCursor.wrapWidth(forWidth: keyboardWidth)
  }

  func touchesBegan(_ point: CGPoint) {
    guard gesture == nil, let delegate else { return }
    let context = delegate.longpressTextContext()
    let font = Self.font()
    let state = TrackpadCursor.State(
      before: context.before,
      after: context.after,
      wrapWidth: wrapWidth,
      lineHeight: font.lineHeight,
      width: Self.width
    )
    gesture = TrackpadCursor.Gesture(state: state, at: point, time: touch?.timestamp ?? CACurrentMediaTime())
  }

  func touchesMoved(_ point: CGPoint) {
    move(to: point, at: CACurrentMediaTime())
  }

  func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?, in view: UIView) {
    guard let own = ownTouch(in: touches) else { return }
    // Snapshot text context once per touchesMoved batch instead of per 240Hz coalesced sample,
    // eliminating XPC storms on short text fields while preserving smooth cursor velocity.
    let cachedContext = delegate?.longpressTextContext() ?? ("", "")
    let samples = event?.coalescedTouches(for: own) ?? [own]
    var totalOffset = 0
    for sample in samples {
      guard var active = gesture else { break }
      let delta = active.move(
        to: sample.location(in: view),
        at: sample.timestamp,
        context: { cachedContext },
        width: Self.width
      )
      gesture = active
      totalOffset += delta
    }
    if totalOffset != 0 {
      delegate?.longpress(movedCursor: totalOffset)
      let now = CACurrentMediaTime()
      if now - lastHapticTimestamp >= 0.032 {
        lastHapticTimestamp = now
        KeyboardClickSounds.playSelectionFeedback(hapticStrength: .light)
      }
    }
    scheduleRefresh()
  }

  func owns(_ touches: Set<UITouch>) -> Bool {
    ownTouch(in: touches) != nil
  }

  func touchesEnded(_ point: CGPoint) {
    if var gesture {
      let offset = gesture.lift(at: CACurrentMediaTime())
      self.gesture = gesture
      if offset != 0 { delegate?.longpress(movedCursor: offset) }
    }
    finish()
  }

  func cancel() { finish() }

  func showBlankKeys(over collectionView: UICollectionView) {
    guard blankKeys == nil, let container = collectionView.superview else { return }
    let overlay = UIView(frame: collectionView.frame)
    overlay.isUserInteractionEnabled = false
    overlay.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    for cell in collectionView.visibleCells {
      guard let cap = Self.keycap(in: cell), let color = cap.backgroundColor, color.cgColor.alpha > 0 else { continue }
      let blank = UIView(frame: cap.convert(cap.bounds, to: collectionView))
      blank.backgroundColor = color.withAlphaComponent(color.cgColor.alpha * 0.4)
      blank.layer.cornerRadius = cap.layer.cornerRadius
      blank.layer.cornerCurve = cap.layer.cornerCurve
      overlay.addSubview(blank)
    }
    container.insertSubview(overlay, aboveSubview: collectionView)
    blankKeys = overlay
  }

  private func ownTouch(in touches: Set<UITouch>) -> UITouch? {
    guard let touch else { return touches.first }
    return touches.contains(touch) ? touch : nil
  }

  private func move(to point: CGPoint, at time: TimeInterval) {
    guard var gesture, let delegate else { return }
    let offset = gesture.move(to: point, at: time, context: delegate.longpressTextContext, width: Self.width)
    self.gesture = gesture
    if offset != 0 { delegate.longpress(movedCursor: offset) }
    scheduleRefresh()
  }

  private func scheduleRefresh() {
    refreshTasks.forEach { $0.cancel() }
    let delaysMs: [UInt64] = [30, UInt64((TrackpadCursor.edgeTimeout + 0.02) * 1000)]
    refreshTasks = delaysMs.map { delayMs in
      Task { @MainActor [weak self] in
        do { try await Task.sleep(nanoseconds: delayMs * 1_000_000) } catch { return }
        self?.refresh()
      }
    }
  }

  private func refresh() {
    guard var gesture, let delegate else { return }
    let offset = gesture.refresh(at: CACurrentMediaTime(), context: delegate.longpressTextContext, width: Self.width)
    self.gesture = gesture
    if offset != 0 { delegate.longpress(movedCursor: offset) }
  }

  private func finish() {
    refreshTasks.forEach { $0.cancel() }
    refreshTasks = []
    gesture = nil
    blankKeys?.removeFromSuperview()
    blankKeys = nil
    delegate?.longpressDidCancel()
  }

  private static func keycap(in cell: UICollectionViewCell) -> UIView? {
    var stack: [UIView] = [cell]
    while let view = stack.popLast() {
      if let key = view as? DictusKeyView { return key.contentView }
      stack.append(contentsOf: view.subviews)
    }
    return nil
  }

  private static var widths: (font: UIFont, widths: [Character: CGFloat]) = (.systemFont(ofSize: 17), [:])

  private static func font() -> UIFont {
    let font = UIFont.preferredFont(forTextStyle: .body)
    if font != widths.font { widths = (font, [:]) }
    return font
  }

  private static func width(_ character: Character) -> CGFloat {
    if let width = widths.widths[character] { return width }
    let width = character.isNewline
      ? 0
      : (String(character) as NSString).size(withAttributes: [.font: widths.font]).width
    if widths.widths.count > 512 {
      widths.widths.removeAll(keepingCapacity: true)
    }
    widths.widths[character] = width
    return width
  }
}

// MARK: - Long-Press Variant Selector Controller

@MainActor
final class DictusLongPressOverlayController: NSObject,
  DictusLongPressBehaviorProvider,
  UICollectionViewDelegate,
  UICollectionViewDataSource,
  UICollectionViewDelegateFlowLayout
{
  private let key: KeyDefinition
  private let theme: DictusTheme
  let longpressValues: [KeyDefinition]

  private var baselinePoint: CGPoint?
  private var collectionView: UICollectionView?
  private let reuseIdentifier = "longpressCell"

  private var selectedKey: KeyDefinition? {
    didSet {
      guard selectedKey?.type != oldValue?.type, let cv = collectionView else { return }
      // Update only visible variant cells in place instead of full collection reload on every drag frame.
      for cell in cv.visibleCells {
        guard let keyCell = cell as? LongpressKeyCell,
              let indexPath = cv.indexPath(for: cell)
        else { continue }
        let idx = indexPath.section * theme.popupLongpressKeysPerRow + indexPath.row
        let cellKey = longpressValues[min(idx, longpressValues.count - 1)]
        if cellKey.type == selectedKey?.type {
          keyCell.select(theme: theme)
        } else {
          keyCell.deselect(theme: theme)
        }
      }
    }
  }

  weak var delegate: DictusLongPressOverlayDelegate?
  private let labelFont: UIFont

  init(key: KeyDefinition, page: KeyboardPage, theme: DictusTheme, longpressValues: [KeyDefinition]) {
    self.key = key
    self.theme = theme
    self.longpressValues = longpressValues
    switch page {
    case .normal: labelFont = theme.popupLongpressLowerKeyFont
    default: labelFont = theme.popupLongpressCapitalKeyFont
    }
  }

  private func setup() {
    let cv = UICollectionView(frame: .zero, collectionViewLayout: UICollectionViewFlowLayout())
    cv.register(LongpressKeyCell.self, forCellWithReuseIdentifier: reuseIdentifier)
    cv.translatesAutoresizingMaskIntoConstraints = false
    cv.delegate = self
    cv.dataSource = self
    cv.backgroundColor = .clear
    cv.isUserInteractionEnabled = false
    if #available(iOS 26.0, *) {
      cv.topEdgeEffect.isHidden = true
      cv.bottomEdgeEffect.isHidden = true
      cv.leftEdgeEffect.isHidden = true
      cv.rightEdgeEffect.isHidden = true
    }
    collectionView = cv
    delegate?.longpress(didCreateOverlayContentView: cv)
  }

  func touchesBegan(_ point: CGPoint) {
    if baselinePoint == nil {
      baselinePoint = point
      setup()
    }
    pointUpdated(point)
  }

  func touchesMoved(_ point: CGPoint) {
    if baselinePoint == nil {
      baselinePoint = point
      setup()
    }
    pointUpdated(point)
  }

  func touchesEnded(_ point: CGPoint) {
    pointUpdated(point)
    if let selectedKey {
      delegate?.longpress(didSelectKey: selectedKey)
    } else {
      delegate?.longpressDidCancel()
    }
  }

  private func longPressTouchPoint(
    at point: CGPoint,
    cellSize: CGSize,
    view collectionView: UICollectionView,
    parentView: UIView
  ) -> CGPoint {
    func clamped(_ pt: CGPoint) -> CGPoint {
      let b = collectionView.bounds
      let hw = cellSize.width / 2.0
      let hh = cellSize.height / 2.0
      let yOffset: CGFloat = collectionView.shouldUseiPadLayout ? 0 : -hh
      var x = pt.x
      if x <= b.minX { x = b.minX + hw } else if x >= b.maxX { x = b.maxX - hw }
      var y = pt.y + yOffset
      if y <= b.minY { y = b.minY + hh } else if y >= b.maxY { y = b.maxY - hh }
      return CGPoint(x: x, y: y)
    }
    let selectionBox = collectionView.frame.insetBy(dx: -cellSize.width, dy: -cellSize.height)
    let converted = parentView.convert(point, to: collectionView)
    return selectionBox.contains(converted) ? clamped(converted) : point
  }

  private func pointUpdated(_ point: CGPoint) {
    guard let delegate, let collectionView else { return }
    let cellSize = delegate.longpressKeySize()
    let bigFrame = delegate.longpressFrameOfReference()
    var superView: UIView? = collectionView
    repeat { superView = superView?.superview } while superView?.bounds != bigFrame && superView != nil
    guard let wholeView = superView else { return }
    let mapped = longPressTouchPoint(at: point, cellSize: cellSize, view: collectionView, parentView: wholeView)
    if let indexPath = collectionView.indexPathForItem(at: mapped) {
      let idx = indexPath.row + Int(ceil(Double(longpressValues.count) / 2.0)) * indexPath.section
      selectedKey = longpressValues.indices.contains(idx) ? longpressValues[idx] : nil
    } else {
      selectedKey = nil
    }
  }

  func numberOfSections(in _: UICollectionView) -> Int {
    longpressValues.count > theme.popupLongpressKeysPerRow ? 2 : 1
  }

  func collectionView(_: UICollectionView, numberOfItemsInSection section: Int) -> Int {
    if longpressValues.count > theme.popupLongpressKeysPerRow {
      return section == 0
        ? Int(ceil(Double(longpressValues.count) / 2.0))
        : Int(floor(Double(longpressValues.count) / 2.0))
    }
    return longpressValues.count
  }

  func collectionView(_ collectionView: UICollectionView, cellForItemAt indexPath: IndexPath) -> UICollectionViewCell {
    let cell = collectionView.dequeueReusableCell(withReuseIdentifier: reuseIdentifier, for: indexPath) as! LongpressKeyCell
    cell.configure(theme: theme)
    let idx = indexPath.row + Int(ceil(Double(longpressValues.count) / 2.0)) * indexPath.section
    let key = longpressValues[min(idx, longpressValues.count - 1)]
    cell.label.font = labelFont.withSize(labelFont.pointSize * 0.8)
    if case let .input(string, _) = key.type {
      cell.label.text = string
    }
    if key.type == selectedKey?.type {
      cell.select(theme: theme)
    } else {
      cell.deselect(theme: theme)
    }
    return cell
  }

  func collectionView(_: UICollectionView, layout _: UICollectionViewLayout, sizeForItemAt _: IndexPath) -> CGSize {
    delegate?.longpressKeySize() ?? CGSize(width: 24, height: 32)
  }

  func collectionView(_: UICollectionView, layout _: UICollectionViewLayout, minimumInteritemSpacingForSectionAt _: Int) -> CGFloat { 0 }
  func collectionView(_: UICollectionView, layout _: UICollectionViewLayout, minimumLineSpacingForSectionAt _: Int) -> CGFloat { 0 }

  func collectionView(
    _ collectionView: UICollectionView,
    layout _: UICollectionViewLayout,
    insetForSectionAt _: Int
  ) -> UIEdgeInsets {
    let cellWidth = (delegate?.longpressKeySize() ?? CGSize(width: 24, height: 32)).width
    let count = CGFloat(longpressValues.count)
    guard count <= 1 else { return .zero }
    let edgeInsets = max(0, (collectionView.frame.size.width - (count * cellWidth)) / (count + 1))
    return UIEdgeInsets(top: 0, left: edgeInsets, bottom: 0, right: edgeInsets)
  }

  final class LongpressKeyCell: UICollectionViewCell {
    let label: UILabel

    override init(frame: CGRect) {
      label = UILabel(frame: frame)
      label.translatesAutoresizingMaskIntoConstraints = false
      label.textAlignment = .center
      label.clipsToBounds = true
      super.init(frame: frame)
      addSubview(label)
      label.dictusFill(superview: self)
    }

    func configure(theme: DictusTheme) {
      label.layer.cornerRadius = theme.keyCornerRadius
      label.layer.cornerCurve = .continuous
    }

    func select(theme: DictusTheme) {
      label.textColor = .white
      label.backgroundColor = theme.colors.longPressActive
    }

    func deselect(theme: DictusTheme) {
      label.textColor = theme.colors.text
      label.backgroundColor = theme.colors.popup
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
  }
}
