// Ported from getdictus/dictus-ios (MIT License):
// DictusKeyboard/Vendored/Views/KeyboardView.swift (GiellaKeyboardView)
import OpenLessShared
import UIKit

nonisolated enum DictusKeyRepeatOutcome: Sendable {
  case deleted
  case nothingToDelete
  case unavailable
}

@MainActor
protocol GiellaKeyboardViewDelegate: AnyObject {
  func didSwipeKey(_ key: KeyDefinition)
  func didTriggerKey(_ key: KeyDefinition)
  func didTriggerDoubleTap(forKey key: KeyDefinition)
  func didTriggerHoldKey(_ key: KeyDefinition)
  func didTriggerRepeat(_ key: KeyDefinition, wordMode: Bool) -> DictusKeyRepeatOutcome
  func didMoveCursor(_ movement: Int)
  func trackpadTextContext() -> (before: String, after: String)
  func didTriggerKeyFeedback(for key: KeyDefinition)
  func didBeginVoiceMicHold()
  func didMoveVoiceMicHold(offsetY: CGFloat)
  func didEndVoiceMicHold(cancelled: Bool)
  func didTriggerKeyboardButton(sender: UIView, forEvent event: UIEvent?)
}

@MainActor
final class GiellaKeyboardView: UIView,
  UICollectionViewDataSource,
  UICollectionViewDelegate,
  DictusLongPressOverlayDelegate,
  DictusLongPressCursorMovementDelegate,
  UIGestureRecognizerDelegate
{
  private static let pauseBeforeRepeatTimeInterval: TimeInterval = 0.38
  private static let keyRepeatTimeInterval: TimeInterval = 0.085
  private static let fastKeyRepeatTimeInterval: TimeInterval = 0.055
  private static let wordModeRepeatTimeInterval: TimeInterval = 0.22
  private static let overlayDismissDelay: TimeInterval = 0.04
  private static let fastRepeatThreshold = 4
  private static let wordModeThreshold = 10
  private static let keyHoldDelay: TimeInterval = 0.5
  private static let micHoldDelay: TimeInterval = VoiceGesture.holdDelay

  private var theme: DictusTheme
  private var definition: KeyboardLayoutDefinition
  var localizer: InterfaceLocalizer = InterfaceLocalizer(language: .system)
  weak var delegate: GiellaKeyboardViewDelegate?

  private var ghostKeyView: DictusGhostKeyView?
  private let reuseIdentifier = "keyCell"
  private let collectionView: KeyPlaneCollectionView
  private let layout = KeyPlaneLayout()
  private var geometry = KeyPlaneGeometry(width: 0)
  private var currentPage: [[KeyDefinition]] = []
  private var dataSourcePage: [[KeyDefinition]] = []
  private var renderedPage: KeyboardPage?
  private var hasPendingReload = true

  private var longpressController: (any DictusLongPressBehaviorProvider)?
  private weak var activeTouch: UITouch?
  private weak var longpressTouch: UITouch?
  private weak var voiceMicHoldTouch: UITouch?
  private var voiceMicHoldStartPoint: CGPoint = .zero
  private var isTrackpadDimmed = false

  var page: KeyboardPage = .normal {
    didSet {
      guard page != oldValue else { return }
      if !hasPendingReload,
         let renderedPage,
         Self.isLetterCasePage(renderedPage),
         Self.isLetterCasePage(page),
         canQueryCollectionViewCells
      {
        let nextRows = definition.rows(for: page, divided: geometry.division != nil)
        if hasMatchingRowCounts(nextRows, dataSourcePage) {
          currentPage = nextRows
          dataSourcePage = nextRows
          self.renderedPage = page
          refreshVisibleCellsInPlaceForCaseChange()
          return
        }
      }
      update()
    }
  }

  private static func isLetterCasePage(_ p: KeyboardPage) -> Bool {
    p == .normal || p == .shifted || p == .capslock
  }

  private var canQueryCollectionViewCells: Bool {
    !hasPendingReload
      && bounds.height > 0
      && bounds.width > 0
      && collectionView.bounds.height > 0
      && collectionView.bounds.width > 0
      && !dataSourcePage.isEmpty
      && dataSourcePage.count == layout.slots.count
  }

  private func hasMatchingRowCounts(_ lhs: [[KeyDefinition]], _ rhs: [[KeyDefinition]]) -> Bool {
    lhs.count == rhs.count && zip(lhs, rhs).allSatisfy { $0.count == $1.count }
  }

  private func visibleKeyCell(at indexPath: IndexPath) -> KeyCell? {
    guard canQueryCollectionViewCells,
          indexPath.section >= 0,
          indexPath.section < dataSourcePage.count,
          indexPath.row >= 0,
          indexPath.row < dataSourcePage[indexPath.section].count
    else { return nil }
    return collectionView.cellForItem(at: indexPath) as? KeyCell
  }

  private func slotHitFrame(at indexPath: IndexPath) -> CGRect? {
    guard canQueryCollectionViewCells,
          indexPath.section >= 0,
          indexPath.section < layout.slots.count,
          indexPath.row >= 0,
          indexPath.row < layout.slots[indexPath.section].count
    else { return nil }
    return layout.slots[indexPath.section][indexPath.row].hit
  }

  private func handleCollectionViewLayoutCompleted() {
    guard hasPendingReload,
          bounds.height > 0,
          bounds.width > 0,
          collectionView.bounds.height > 0,
          collectionView.bounds.width > 0,
          !dataSourcePage.isEmpty,
          dataSourcePage.count == layout.slots.count,
          collectionView.numberOfSections == dataSourcePage.count
    else { return }
    for section in 0..<dataSourcePage.count {
      if collectionView.numberOfItems(inSection: section) != dataSourcePage[section].count {
        return
      }
    }
    hasPendingReload = false
    renderedPage = page
  }

  private func refreshVisibleCellsInPlaceForCaseChange() {
    guard canQueryCollectionViewCells else { return }
    let rows = dataSourcePage
    for indexPath in collectionView.indexPathsForVisibleItems {
      guard indexPath.section < rows.count,
            indexPath.row < rows[indexPath.section].count,
            let cell = visibleKeyCell(at: indexPath),
            let keyView = cell.keyView
      else { continue }
      let key = rows[indexPath.section][indexPath.row]
      keyView.applyInPlaceCaseUpdate(page: page, key: key)
      if let label = key.accessibilityLabel(for: page, localizer: localizer) {
        keyView.accessibilityLabel = label
      }
    }
  }

  private(set) var returnKeyAppearance: ReturnKeyAppearance = .standard
  private(set) var voiceRecording: Bool = false
  private(set) var spacebarStreamingText: String?

  /// Strict mutual exclusion: when `true`, holding Space starts voice recording and NEVER enters TrackpadCursor.
  var spaceHoldUsesRecording = false
  private(set) var lastVoiceHoldWasSpacebar = false

  private var popupSizingRow: [KeyDefinition]? {
    currentPage.first
  }

  private var keyboardButtonExtraButton: UIButton?
  private var keyboardButtonFrame: CGRect? {
    didSet {
      guard keyboardButtonFrame != oldValue else { return }
      if let frame = keyboardButtonFrame {
        let button = keyboardButtonExtraButton ?? makeKeyboardButton()
        button.frame = frame
        button.isHidden = false
        bringSubviewToFront(button)
      } else {
        keyboardButtonExtraButton?.isHidden = true
      }
    }
  }

  private func makeKeyboardButton() -> UIButton {
    let button = UIButton(type: .custom)
    button.backgroundColor = .clear
    button.isAccessibilityElement = true
    button.accessibilityLabel = localizer.text("切换输入法")
    button.accessibilityIdentifier = "keyboardGlobeButton"
    button.accessibilityTraits = .button
    button.addTarget(self, action: #selector(handleGlobeButtonTouch(_:forEvent:)), for: .allTouchEvents)
    addSubview(button)
    keyboardButtonExtraButton = button
    return button
  }

  @objc private func handleGlobeButtonTouch(_ sender: UIView, forEvent event: UIEvent?) {
    delegate?.didTriggerKeyboardButton(sender: sender, forEvent: event)
  }

  private lazy var longpressGestureRecognizer: UILongPressGestureRecognizer = {
    let recognizer = UILongPressGestureRecognizer(target: self, action: #selector(touchesFoundLongpress(_:)))
    recognizer.cancelsTouchesInView = false
    recognizer.delaysTouchesBegan = false
    recognizer.delaysTouchesEnded = false
    recognizer.delegate = self
    return recognizer
  }()

  init(definition: KeyboardLayoutDefinition, theme: DictusTheme) {
    self.definition = definition
    self.theme = theme
    collectionView = KeyPlaneCollectionView(frame: .zero, collectionViewLayout: layout)
    super.init(frame: .zero)

    collectionView.onLayoutPassCompleted = { [weak self] in
      self?.handleCollectionViewLayoutCompleted()
    }
    collectionView.delegate = self
    collectionView.dataSource = self
    collectionView.translatesAutoresizingMaskIntoConstraints = false
    collectionView.register(KeyCell.self, forCellWithReuseIdentifier: reuseIdentifier)
    collectionView.isUserInteractionEnabled = false
    collectionView.isScrollEnabled = false
    collectionView.contentInsetAdjustmentBehavior = .never
    collectionView.showsHorizontalScrollIndicator = false
    collectionView.showsVerticalScrollIndicator = false
    collectionView.backgroundColor = .clear
    if #available(iOS 26.0, *) {
      collectionView.topEdgeEffect.isHidden = true
      collectionView.bottomEdgeEffect.isHidden = true
      collectionView.leftEdgeEffect.isHidden = true
      collectionView.rightEdgeEffect.isHidden = true
    }

    addSubview(collectionView)
    collectionView.dictusFill(superview: self)
    update()
    addGestureRecognizer(longpressGestureRecognizer)
    isMultipleTouchEnabled = true
  }

  required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

  func updateTheme(_ theme: DictusTheme) {
    guard theme != self.theme else { return }
    self.theme = theme
    update()
  }

  func updateDefinition(_ definition: KeyboardLayoutDefinition) {
    guard definition != self.definition else { return }
    cancelActiveInteractions()
    self.definition = definition
    update()
  }

  func updateGeometry(_ next: KeyPlaneGeometry) {
    guard next != geometry else { return }
    cancelActiveInteractions()
    geometry = next
    update()
  }

  func update() {
    if activeKey != nil {
      activeTouch = nil
      activeKey = nil
    }
    currentPage = definition.rows(for: page, divided: geometry.division != nil)
    backgroundColor = .clear
    keyboardButtonExtraButton?.accessibilityLabel = localizer.text("切换输入法")
    let pageHasGlobe = currentPage.contains { row in row.contains { $0.type == .globe } }
    if !pageHasGlobe {
      keyboardButtonFrame = nil
    }
    calculateRows()
  }

  func updateReturnKey(_ appearance: ReturnKeyAppearance) {
    guard appearance != returnKeyAppearance else { return }
    returnKeyAppearance = appearance
    guard canQueryCollectionViewCells else { return }
    for section in 0..<dataSourcePage.count {
      for row in 0..<dataSourcePage[section].count {
        let key = dataSourcePage[section][row]
        guard case .returnKey = key.type else { continue }
        let indexPath = IndexPath(row: row, section: section)
        guard let cell = visibleKeyCell(at: indexPath) else { continue }
        let isPressed = activeKey?.indexPath == indexPath
        if let kv = cell.keyView {
          kv.applyReturnKeyAppearance(appearance, isPressed: isPressed)
          kv.accessibilityLabel = appearance.style.localizedLabel(localizer: localizer)
          kv.accessibilityTraits = appearance.isEnabled ? .keyboardKey : [.keyboardKey, .notEnabled]
        } else {
          cell.configure(
            page: page, key: key, theme: theme, traits: traitCollection,
            returnKey: appearance, voiceRecording: voiceRecording,
            spacebarStreamingText: spacebarStreamingText, localizer: localizer,
            capInsets: capInsets(at: indexPath)
          )
          cell.keyView?.active = isPressed
        }
      }
    }
  }

  func updateVoiceRecording(_ recording: Bool) {
    guard recording != voiceRecording else { return }
    voiceRecording = recording
    guard canQueryCollectionViewCells else { return }
    for section in 0..<dataSourcePage.count {
      for row in 0..<dataSourcePage[section].count {
        let key = dataSourcePage[section][row]
        guard case .voiceMic = key.type else { continue }
        let indexPath = IndexPath(row: row, section: section)
        guard let cell = visibleKeyCell(at: indexPath) else { continue }
        if let kv = cell.keyView {
          kv.applyVoiceRecording(recording)
        } else {
          cell.configure(
            page: page, key: key, theme: theme, traits: traitCollection,
            returnKey: returnKeyAppearance, voiceRecording: voiceRecording,
            spacebarStreamingText: spacebarStreamingText, localizer: localizer,
            capInsets: capInsets(at: indexPath)
          )
        }
      }
    }
  }

  /// Updates the live streaming transcript displayed inside the spacebar key in-place
  /// without reloading the collection view or interrupting touches.
  func updateSpacebarStreamingText(_ text: String?) {
    let trimmed = text?.trimmingCharacters(in: .whitespacesAndNewlines)
    let normalized = (trimmed?.isEmpty ?? true) ? nil : trimmed
    guard normalized != spacebarStreamingText else { return }
    spacebarStreamingText = normalized
    guard canQueryCollectionViewCells else { return }
    for section in 0..<dataSourcePage.count {
      for row in 0..<dataSourcePage[section].count {
        let key = dataSourcePage[section][row]
        guard case .spacebar = key.type else { continue }
        let indexPath = IndexPath(row: row, section: section)
        guard let cell = visibleKeyCell(at: indexPath) else { continue }
        cell.keyView?.applySpacebarStreamingText(normalized)
      }
    }
  }

  // MARK: - Overlays

  private(set) var overlays: [KeyType: DictusKeyOverlayView] = [:]

  private var lastLayoutSize: CGSize = .zero

  override func layoutSubviews() {
    super.layoutSubviews()
    guard bounds.size != lastLayoutSize else { return }
    lastLayoutSize = bounds.size
    cancelActiveInteractions()
    update()
  }

  private func showOverlay(forKeyAtIndexPath indexPath: IndexPath) {
    guard let keyCell = visibleKeyCell(at: indexPath),
          let keyView = keyCell.keyView
    else { return }
    let key = dataSourcePage[indexPath.section][indexPath.row]
    removeAllOverlays()

    let ghost = DictusGhostKeyView(keyView: keyView, in: self)
    ghostKeyView = ghost
    ghost.translatesAutoresizingMaskIntoConstraints = false
    addSubview(ghost)
    ghost.leftAnchor.constraint(equalTo: leftAnchor, constant: ghost.frame.minX).dictusEnable(priority: .required)
    ghost.topAnchor.constraint(equalTo: topAnchor, constant: ghost.frame.minY).dictusEnable(priority: .required)
    ghost.widthAnchor.constraint(equalToConstant: ghost.frame.width).dictusEnable(priority: .required)
    ghost.heightAnchor.constraint(equalToConstant: ghost.frame.height).dictusEnable(priority: .required)
    ghost.layoutIfNeeded()

    let overlay = DictusKeyOverlayView(ghostKeyView: ghost, key: key, theme: theme)
    overlay.translatesAutoresizingMaskIntoConstraints = false
    addSubview(overlay)
    applyOverlayConstraints(to: overlay, ghostKeyView: ghost)
    overlays[key.type] = overlay
    overlay.clipsToBounds = false

    let container = UIView()
    container.backgroundColor = .clear
    container.translatesAutoresizingMaskIntoConstraints = false
    let labelHeight = longpressKeySize().height
    overlay.overlayContentView.addSubview(container)

    let label = UILabel(frame: .zero)
    label.clipsToBounds = false
    if case let .input(title, _) = key.type { label.text = title }
    label.textColor = theme.colors.text
    label.font = page == .normal ? theme.popupLowerKeyFont : theme.popupCapitalKeyFont
    label.textAlignment = .center
    label.translatesAutoresizingMaskIntoConstraints = false
    container.addSubview(label)
    label.dictusCenterIn(superview: container)

    container.heightAnchor.constraint(equalToConstant: labelHeight).dictusEnable(priority: .required)
    container.dictusFill(superview: overlay.overlayContentView)
  }

  private func keyPane(at x: CGFloat) -> CGRect {
    guard let seam = geometry.division else { return bounds }
    let left = x < seam.midX ? bounds.minX : seam.maxX
    let right = x < seam.midX ? seam.minX : bounds.maxX
    return CGRect(x: left, y: 0, width: right - left, height: bounds.height)
  }

  private func applyOverlayConstraints(to overlay: DictusKeyOverlayView, ghostKeyView: DictusGhostKeyView) {
    // Keep constraints mathematically consistent: overlay is wider than ghostKeyView by 2 * popupCornerRadius,
    // centered over ghostKeyView and clamped strictly inside superview bounds (no conflicting left>=ghost / right<=ghost).
    overlay.heightAnchor.constraint(greaterThanOrEqualTo: ghostKeyView.heightAnchor).dictusEnable(priority: .defaultHigh)
    overlay.widthAnchor
      .constraint(greaterThanOrEqualTo: ghostKeyView.widthAnchor, constant: theme.popupCornerRadius * 2)
      .dictusEnable(priority: .required)
    overlay.bottomAnchor
      .constraint(equalTo: ghostKeyView.contentView.bottomAnchor, constant: 0.5)
      .dictusEnable(priority: .required)
    overlay.centerXAnchor.constraint(equalTo: ghostKeyView.centerXAnchor).dictusEnable(priority: .defaultHigh)
    let pane = keyPane(at: ghostKeyView.frame.midX)
    overlay.leftAnchor.constraint(greaterThanOrEqualTo: leftAnchor, constant: pane.minX + 4).dictusEnable()
    overlay.rightAnchor.constraint(lessThanOrEqualTo: leftAnchor, constant: pane.maxX - 4).dictusEnable()
  }

  func cancelActiveInteractions() {
    if voiceMicHoldTouch != nil { endVoiceMicHold(cancelled: true) }
    (longpressController as? DictusLongPressCursorMovementController)?.cancel()
    longpressController = nil
    setTrackpadKeysDimmed(false, animated: false)
    collectionView.alpha = 1.0
    longpressTouch = nil
    activeTouch = nil
    activeKey = nil
    cancelKeyRepeat()
    removeAllOverlays()
  }

  private func setTrackpadKeysDimmed(_ dimmed: Bool, animated: Bool) {
    guard isTrackpadDimmed != dimmed || !animated else { return }
    isTrackpadDimmed = dimmed
    guard canQueryCollectionViewCells else { return }
    let apply = {
      guard self.canQueryCollectionViewCells else { return }
      for cell in self.collectionView.visibleCells {
        (cell as? KeyCell)?.keyView?.setTrackpadDimmed(dimmed)
      }
    }
    if animated && !UIAccessibility.isReduceMotionEnabled {
      UIView.animate(
        withDuration: dimmed ? 0.16 : 0.14,
        delay: 0,
        options: [.beginFromCurrentState, .curveEaseOut],
        animations: apply
      )
    } else {
      apply()
    }
  }

  func removeAllOverlays() {
    dismissOverlayTimer?.invalidate()
    dismissOverlayTimer = nil
    for overlay in overlays.values { overlay.removeFromSuperview() }
    overlays = [:]
    ghostKeyView?.removeFromSuperview()
    ghostKeyView = nil
  }

  // MARK: - LongPress Delegates

  func longpress(didCreateOverlayContentView contentView: UIView, size: CGSize) {
    if overlays.first?.value.overlayContentView == nil, let activeKey {
      showOverlay(forKeyAtIndexPath: activeKey.indexPath)
    }
    guard let overlayContentView = overlays.first?.value.overlayContentView else { return }
    overlayContentView.subviews.forEach { $0.removeFromSuperview() }
    overlayContentView.addSubview(contentView)
    contentView.dictusFill(superview: overlayContentView)
    contentView.widthAnchor.constraint(equalToConstant: size.width).dictusEnable(priority: .defaultHigh)
    contentView.heightAnchor.constraint(equalToConstant: size.height).dictusEnable(priority: .required)
    layoutIfNeeded()
    contentView.layoutIfNeeded()
  }

  func longpressDidCancel() {
    longpressController = nil
    setTrackpadKeysDimmed(false, animated: true)
    if collectionView.alpha < 1.0 {
      UIView.animate(withDuration: 0.14, delay: 0, options: [.beginFromCurrentState, .curveEaseOut]) {
        self.collectionView.alpha = 1.0
      }
    }
  }

  func longpress(didSelectKey key: KeyDefinition) {
    longpressController = nil
    longpressTouch = nil
    activeTouch = nil
    activeKey = nil
    removeAllOverlays()
    delegate?.didTriggerKey(key)
  }

  private func longpressKeySize() -> CGSize {
    let width = bounds.size.width / CGFloat(max(1, popupSizingRow?.count ?? 10))
    let height = max(24.0, ((bounds.size.height / CGFloat(max(1, currentPage.count))) - theme.popupCornerRadius * 2) * 0.6)
    return CGSize(width: width, height: height)
  }

  func longpress(movedCursor: Int) { delegate?.didMoveCursor(movedCursor) }
  func longpressTextContext() -> (before: String, after: String) { delegate?.trackpadTextContext() ?? ("", "") }

  // MARK: - UIGestureRecognizerDelegate

  func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
    guard gestureRecognizer === longpressGestureRecognizer else { return true }
    guard longpressGestureRecognizer.numberOfTouches == 0, longpressController == nil,
          voiceMicHoldTouch == nil,
          let indexPath = resolvedIndexPath(at: touch.location(in: collectionView)) else { return false }
    var delay = Self.keyHoldDelay
    let type = dataSourcePage[indexPath.section][indexPath.row].type
    if case .spacebar = type {
      delay = spaceHoldUsesRecording ? Self.micHoldDelay : TrackpadCursor.holdDelay
    } else if case .voiceMic = type {
      delay = Self.micHoldDelay
    }
    longpressGestureRecognizer.minimumPressDuration = delay
    longpressGestureRecognizer.allowableMovement = TrackpadCursor.holdSlop
    longpressTouch = touch
    return true
  }

  // MARK: - Touch Handling (Direct UIKit UITouch)

  private struct KeyTriggerTiming {
    let time: TimeInterval
    let key: KeyDefinition
    static let doubleTapTime: TimeInterval = 0.4
  }

  private var keyTriggerTiming: KeyTriggerTiming?
  private var keyRepeatTimer: Timer?
  private var dismissOverlayTimer: Timer?
  private var deleteRepeatCount = 0

  struct ActiveKey: Hashable {
    let key: KeyDefinition
    let indexPath: IndexPath
    static func == (lhs: ActiveKey, rhs: ActiveKey) -> Bool {
      lhs.key.type == rhs.key.type && lhs.indexPath == rhs.indexPath
    }
    func hash(into hasher: inout Hasher) {
      hasher.combine(key.type)
      hasher.combine(indexPath)
    }
  }

  private var activeKey: ActiveKey? {
    willSet {
      dismissOverlayTimer?.invalidate()
      dismissOverlayTimer = nil
      if let activeKey, let cell = visibleKeyCell(at: activeKey.indexPath),
         newValue?.indexPath != activeKey.indexPath
      {
        cell.keyView?.active = false
      }
      if newValue == nil, activeKey != nil {
        if !overlays.isEmpty {
          dismissOverlayTimer = Timer.scheduledTimer(withTimeInterval: Self.overlayDismissDelay, repeats: false) { [weak self] timer in
            let identity = ObjectIdentifier(timer)
            MainActor.assumeIsolated {
              guard let self, let scheduled = self.dismissOverlayTimer,
                    ObjectIdentifier(scheduled) == identity else { return }
              self.removeAllOverlays()
            }
          }
        }
        stopKeyRepeat()
      } else if let next = newValue, !next.key.type.isInputKey {
        // Immediately clear any letter popup bubble when transitioning onto a non-input key.
        removeAllOverlays()
      }
      if let key = newValue, key.key.type.supportsRepeatTrigger, keyRepeatTimer == nil {
        keyRepeatTimer = makeKeyRepeatTimer(timeInterval: Self.pauseBeforeRepeatTimeInterval)
      }
    }
    didSet {
      if let activeKey, let cell = visibleKeyCell(at: activeKey.indexPath),
         activeKey.indexPath != oldValue?.indexPath
      {
        cell.keyView?.active = true
        if case .input = activeKey.key.type, !shouldUseiPadLayout {
          showOverlay(forKeyAtIndexPath: activeKey.indexPath)
        }
      }
    }
  }

  private func makeKeyRepeatTimer(timeInterval: TimeInterval) -> Timer {
    Timer.scheduledTimer(withTimeInterval: timeInterval, repeats: true) { [weak self] timer in
      guard let self else { timer.invalidate(); return }
      MainActor.assumeIsolated {
        self.keyRepeatTimerDidTrigger()
      }
    }
  }

  private func stopKeyRepeat() {
    keyRepeatTimer?.invalidate()
    keyRepeatTimer = nil
    deleteRepeatCount = 0
  }

  func cancelKeyRepeat() {
    stopKeyRepeat()
    activeKey = nil
  }

  override func willMove(toWindow newWindow: UIWindow?) {
    super.willMove(toWindow: newWindow)
    if newWindow == nil {
      cancelActiveInteractions()
    }
  }

  /// Resolves an indexPath at `point`, snapping outer `.spacer` margins (left of A / right of L)
  /// to the adjacent edge letter just like Apple's native iOS keyboard hit model.
  private func resolvedIndexPath(at rawPoint: CGPoint) -> IndexPath? {
    guard canQueryCollectionViewCells, bounds.contains(rawPoint) else { return nil }
    let point = clampedPoint(rawPoint)
    guard let indexPath = collectionView.indexPathForItem(at: point),
          indexPath.section < dataSourcePage.count,
          indexPath.row < dataSourcePage[indexPath.section].count else { return nil }
    let row = dataSourcePage[indexPath.section]
    if row[indexPath.row].type != .spacer {
      return indexPath
    }
    if indexPath.row == 0, row.count > 1, row[1].type != .spacer {
      return IndexPath(row: 1, section: indexPath.section)
    }
    if indexPath.row == row.count - 1, row.count > 1, row[row.count - 2].type != .spacer {
      return IndexPath(row: row.count - 2, section: indexPath.section)
    }
    return nil
  }

  override func touchesBegan(_ touches: Set<UITouch>, with _: UIEvent?) {
    guard voiceMicHoldTouch == nil, longpressController == nil else { return }
    // Fast multi-touch rollover: release active touch/key before invoking delegate so any page switch
    // triggered by the delegate never leaves activeKey referencing an old indexPath.
    if let key = activeKey?.key {
      activeTouch = nil
      activeKey = nil
      if key.type.triggersOnTouchUp { delegate?.didTriggerKey(key) }
    }
    handleTouches(touches)
  }

  private func handleTouches(_ touches: Set<UITouch>) {
    let ordered = touches.sorted { $0.timestamp < $1.timestamp }
    for touch in ordered {
      let location = touch.location(in: collectionView)
      guard bounds.contains(location) else { continue }

      // Multi-touch rollover within the same frame: release and commit the prior key before resolving
      // the next touch so page switches take effect cleanly first.
      if let prior = activeKey?.key {
        activeTouch = nil
        activeKey = nil
        if prior.type.triggersOnTouchUp {
          delegate?.didTriggerKey(prior)
        }
      }

      guard let indexPath = resolvedIndexPath(at: location) else { continue }
      let key = dataSourcePage[indexPath.section][indexPath.row]
      guard key.type != .spacer else { continue }

      delegate?.didTriggerKeyFeedback(for: key)

      if key.type.supportsDoubleTap {
        let now = Date.timeIntervalSinceReferenceDate
        if let timing = keyTriggerTiming,
           timing.key.type == key.type,
           max(0.0, now - timing.time) < KeyTriggerTiming.doubleTapTime
        {
          keyTriggerTiming = nil
          activeTouch = nil
          activeKey = nil
          delegate?.didTriggerDoubleTap(forKey: key)
          return
        }
        keyTriggerTiming = KeyTriggerTiming(time: now, key: key)
      } else {
        // Pressing any non-Shift key resets double-tap Shift timing so rapid `Shift -> letter -> Shift`
        // never falsely triggers CapsLock.
        keyTriggerTiming = nil
      }

      if !key.type.isInputKey { removeAllOverlays() }
      if key.type.triggersOnTouchDown {
        activeTouch = nil
        activeKey = nil
        delegate?.didTriggerKey(key)
      }

      let isSymbols = key.type == .symbols || key.type == .shiftSymbols
      if (key.type.triggersOnTouchUp || key.type.supportsRepeatTrigger || key.type.triggersOnTouchDown),
         !isSymbols,
         canQueryCollectionViewCells,
         indexPath.section < dataSourcePage.count,
         indexPath.row < dataSourcePage[indexPath.section].count
      {
        activeTouch = touch
        activeKey = ActiveKey(key: key, indexPath: indexPath)
      }
    }
  }

  private func clampedPoint(_ point: CGPoint) -> CGPoint {
    let margin: CGFloat = 4.0
    return CGPoint(
      x: min(max(point.x, margin), max(margin, collectionView.bounds.width - margin)),
      y: min(max(point.y, margin), max(margin, collectionView.bounds.height - margin))
    )
  }

  override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
    if let touch = voiceMicHoldTouch {
      if touches.contains(touch) {
        let current = touch.location(in: self)
        delegate?.didMoveVoiceMicHold(offsetY: current.y - voiceMicHoldStartPoint.y)
      }
      return
    }
    if let trackpad = longpressController as? DictusLongPressCursorMovementController {
      trackpad.touchesMoved(touches, with: event, in: collectionView)
      return
    }
    if let longpressController {
      if let touch = longpressTouch, touches.contains(touch) {
        longpressController.touchesMoved(touch.location(in: collectionView))
      }
      return
    }
    guard let currentActive = activeKey else { return }
    for touch in touches {
      if let owner = activeTouch, owner !== touch { continue }
      let location = touch.location(in: collectionView)
      if let indexPath = resolvedIndexPath(at: location) {
        let key = dataSourcePage[indexPath.section][indexPath.row]
        guard key.type != .spacer else { continue }
        // If touch began on an input key (e.g. 'm') and finger slides onto an action/modifier key
        // (Return/Send, Backspace, Shift, Space, etc.), apply a 12pt edge hysteresis so minor thumb
        // drift from Row 3 letters doesn't drop the keystroke; beyond hysteresis, cancel cleanly.
        if currentActive.key.type.isInputKey && !key.type.isInputKey {
          if let originRect = slotHitFrame(at: currentActive.indexPath),
             originRect.insetBy(dx: -8, dy: -12).contains(location)
          {
            return
          }
          removeAllOverlays()
          activeTouch = nil
          activeKey = nil
          return
        }
        // Conversely, if touch began on an action key (Return, Space, Backspace), never slide into letters.
        if !currentActive.key.type.isInputKey && indexPath != currentActive.indexPath {
          removeAllOverlays()
          activeTouch = nil
          activeKey = nil
          return
        }
        if indexPath != currentActive.indexPath {
          activeKey = ActiveKey(key: key, indexPath: indexPath)
        }
      } else {
        // Finger slid off the keyboard plane -> cancel touch cleanly.
        removeAllOverlays()
        activeTouch = nil
        activeKey = nil
      }
    }
  }

  override func touchesCancelled(_ touches: Set<UITouch>, with _: UIEvent?) {
    if let touch = voiceMicHoldTouch {
      guard touches.contains(touch) else { return }
    } else if let touch = longpressTouch, longpressController != nil {
      guard touches.contains(touch) else { return }
    } else if let touch = activeTouch, !touches.contains(touch) {
      return
    }
    cancelActiveInteractions()
  }

  override func touchesEnded(_ touches: Set<UITouch>, with _: UIEvent?) {
    if let touch = voiceMicHoldTouch {
      guard touches.contains(touch) else { return }
      let point = touch.location(in: self)
      endVoiceMicHold(cancelled: voiceMicHoldStartPoint.y - point.y > 44 || voiceMicHoldStartPoint.x - point.x > 72)
      return
    }
    if let longpressController {
      guard let touch = longpressTouch, touches.contains(touch) else { return }
      let location = touch.location(in: collectionView)
      longpressTouch = nil
      activeTouch = nil
      activeKey = nil
      longpressController.touchesEnded(location)
      self.longpressController = nil
      removeAllOverlays()
      return
    }
    // Ignore touch-up from an already-committed rollover thumb so it never cancels the active thumb.
    if let owner = activeTouch, !touches.contains(where: { $0 === owner }) {
      return
    }
    let committedKey = activeKey?.key
    activeTouch = nil
    activeKey = nil
    if let committedKey, committedKey.type.triggersOnTouchUp {
      delegate?.didTriggerKey(committedKey)
    }
  }

  private func beginVoiceMicHold(touch: UITouch, fromSpacebar: Bool) {
    lastVoiceHoldWasSpacebar = fromSpacebar
    voiceMicHoldTouch = touch
    voiceMicHoldStartPoint = touch.location(in: self)
    activeTouch = nil
    activeKey = nil
    delegate?.didBeginVoiceMicHold()
  }

  private func endVoiceMicHold(cancelled: Bool) {
    voiceMicHoldTouch = nil
    longpressTouch = nil
    activeTouch = nil
    delegate?.didEndVoiceMicHold(cancelled: cancelled)
  }

  @objc private func touchesFoundLongpress(_ recognizer: UILongPressGestureRecognizer) {
    // Use the recognizer only to admit the hold; the owning touch drives movement and release.
    guard recognizer.state == .began, longpressController == nil, voiceMicHoldTouch == nil,
          let touch = longpressTouch, activeTouch === touch, let activeKey else { return }
    let point = touch.location(in: collectionView)
    switch activeKey.key.type {
    case let .input(string, _):
      guard let values = longpressKeys(for: string), !values.isEmpty,
            let source = slotHitFrame(at: activeKey.indexPath) else { return }
      let maxWidth = keyPane(at: source.midX).width - 8 - theme.popupCornerRadius * 2
      guard maxWidth >= 1 else { return }
      let controller = DictusLongPressOverlayController(
        page: page, theme: theme, longpressValues: values, touchView: collectionView,
        preferredCellSize: longpressKeySize(), sourceKeyFrame: source, maxWidth: maxWidth
      )
      controller.delegate = self
      longpressController = controller
      controller.touchesBegan(point)
    case .spacebar where spaceHoldUsesRecording:
      beginVoiceMicHold(touch: touch, fromSpacebar: true)
    case .spacebar:
      let trackpad = DictusLongPressCursorMovementController(touch: touch, keyboardWidth: bounds.width)
      trackpad.delegate = self
      longpressController = trackpad
      self.activeTouch = nil
      self.activeKey = nil
      KeyboardClickSounds.playVoiceBoundaryFeedback(hapticStrength: .medium)
      setTrackpadKeysDimmed(true, animated: true)
      trackpad.touchesBegan(point)
    case .voiceMic:
      beginVoiceMicHold(touch: touch, fromSpacebar: false)
    case .backspace:
      break
    default:
      let heldKey = activeKey.key
      self.activeTouch = nil
      self.activeKey = nil
      delegate?.didTriggerHoldKey(heldKey)
    }
  }

  private func keyRepeatTimerDidTrigger() {
    guard let activeKey, activeKey.key.type.supportsRepeatTrigger else { return }
    deleteRepeatCount += 1
    let wordMode = deleteRepeatCount > Self.wordModeThreshold
    let outcome = delegate?.didTriggerRepeat(activeKey.key, wordMode: wordMode) ?? .unavailable
    switch outcome {
    case .deleted:
      delegate?.didTriggerKeyFeedback(for: activeKey.key)
    case .nothingToDelete:
      stopKeyRepeat()
      return
    case .unavailable:
      break
    }
    if let timer = keyRepeatTimer {
      if timer.timeInterval == Self.pauseBeforeRepeatTimeInterval {
        keyRepeatTimer?.invalidate()
        keyRepeatTimer = makeKeyRepeatTimer(timeInterval: Self.keyRepeatTimeInterval)
      } else if deleteRepeatCount == Self.fastRepeatThreshold && timer.timeInterval == Self.keyRepeatTimeInterval {
        keyRepeatTimer?.invalidate()
        keyRepeatTimer = makeKeyRepeatTimer(timeInterval: Self.fastKeyRepeatTimeInterval)
      } else if deleteRepeatCount == Self.wordModeThreshold + 1 && timer.timeInterval == Self.fastKeyRepeatTimeInterval {
        keyRepeatTimer?.invalidate()
        keyRepeatTimer = makeKeyRepeatTimer(timeInterval: Self.wordModeRepeatTimeInterval)
      }
    }
  }

  private func longpressKeys(for key: String) -> [KeyDefinition]? {
    guard var keys = definition.longPressVariants[key.lowercased()]?.map({
      KeyDefinition(type: .input(key: $0, alternate: nil))
    }) else {
      return nil
    }
    if page == .shifted || page == .capslock {
      keys = keys.map { item in
        if case let .input(char, alt) = item.type {
          return KeyDefinition(type: .input(key: KeyCaseTransform.uppercased(char), alternate: alt))
        }
        return item
      }
    }
    if !shouldUseiPadLayout {
      let original = KeyDefinition(type: .input(key: key, alternate: nil))
      if !keys.contains(where: { $0.type == original.type }) {
        keys = [original] + keys
      }
    }
    return keys
  }

  // MARK: - UICollectionView Layout (KeyPlaneGeometry)

  private final class KeyPlaneCollectionView: UICollectionView {
    var onLayoutPassCompleted: (() -> Void)?

    override func layoutSubviews() {
      super.layoutSubviews()
      onLayoutPassCompleted?()
    }
  }

  // UICollectionViewFlowLayout may wrap a fractional last key into another
  // line after a width change. Use the same hit frames as the SwiftUI preview.
  private final class KeyPlaneLayout: UICollectionViewLayout {
    var slots: [[KeyPlaneSlot]] = []

    override var collectionViewContentSize: CGSize { collectionView?.bounds.size ?? .zero }

    override func layoutAttributesForElements(in rect: CGRect) -> [UICollectionViewLayoutAttributes]? {
      var items: [UICollectionViewLayoutAttributes] = []
      for (section, row) in slots.enumerated() {
        for (index, slot) in row.enumerated() where rect.intersects(slot.hit) {
          let item = UICollectionViewLayoutAttributes(forCellWith: IndexPath(item: index, section: section))
          item.frame = slot.hit
          items.append(item)
        }
      }
      return items
    }

    override func layoutAttributesForItem(at path: IndexPath) -> UICollectionViewLayoutAttributes? {
      guard slots.indices.contains(path.section), slots[path.section].indices.contains(path.item) else {
        return nil
      }
      let attributes = UICollectionViewLayoutAttributes(forCellWith: path)
      attributes.frame = slots[path.section][path.item].hit
      return attributes
    }
  }

  private func capInsets(at indexPath: IndexPath) -> UIEdgeInsets? {
    let slots = layout.slots
    guard indexPath.section < slots.count,
          indexPath.row < slots[indexPath.section].count
    else { return nil }
    let slot = slots[indexPath.section][indexPath.row]
    return UIEdgeInsets(
      top: max(0, slot.cap.minY - slot.hit.minY),
      left: max(0, slot.cap.minX - slot.hit.minX),
      bottom: max(0, slot.hit.maxY - slot.cap.maxY),
      right: max(0, slot.hit.maxX - slot.cap.maxX)
    )
  }

  private func calculateRows() {
    let nextRows = currentPage
    let nextSlots = bounds.height > 0 && bounds.width > 0
      ? geometry.slots(for: nextRows, height: bounds.height)
      : []
    let hasValidSlots = !nextSlots.isEmpty
      && nextSlots.count == nextRows.count
      && zip(nextSlots, nextRows).allSatisfy { $0.count == $1.count }

    if hasValidSlots {
      dataSourcePage = nextRows
      layout.slots = nextSlots
      renderedPage = nil
      hasPendingReload = true
      collectionView.reloadData()
      layout.invalidateLayout()
    } else {
      let hadData = !dataSourcePage.isEmpty || !layout.slots.isEmpty
      dataSourcePage = []
      layout.slots = []
      renderedPage = nil
      hasPendingReload = true
      keyboardButtonFrame = nil
      if hadData {
        collectionView.reloadData()
        layout.invalidateLayout()
      }
    }
  }

  func numberOfSections(in _: UICollectionView) -> Int { dataSourcePage.count }
  func collectionView(_: UICollectionView, numberOfItemsInSection section: Int) -> Int {
    guard section < dataSourcePage.count else { return 0 }
    return dataSourcePage[section].count
  }

  func collectionView(
    _ collectionView: UICollectionView,
    willDisplay cell: UICollectionViewCell,
    forItemAt indexPath: IndexPath
  ) {
    guard indexPath.section < dataSourcePage.count,
          indexPath.row < dataSourcePage[indexPath.section].count
    else { return }
    let key = dataSourcePage[indexPath.section][indexPath.row]
    if key.type == .globe { keyboardButtonFrame = cell.frame }
    if let keyCell = cell as? KeyCell {
      keyCell.keyView?.active = activeKey?.indexPath == indexPath
    }
  }

  func collectionView(_ collectionView: UICollectionView, cellForItemAt indexPath: IndexPath) -> UICollectionViewCell {
    let cell = collectionView.dequeueReusableCell(withReuseIdentifier: reuseIdentifier, for: indexPath) as! KeyCell
    let key = dataSourcePage[indexPath.section][indexPath.row]
    cell.configure(
      page: page, key: key, theme: theme, traits: traitCollection,
      returnKey: returnKeyAppearance, voiceRecording: voiceRecording,
      spacebarStreamingText: spacebarStreamingText, localizer: localizer,
      capInsets: capInsets(at: indexPath)
    )
    return cell
  }

  final class KeyCell: UICollectionViewCell {
    var keyView: DictusKeyView?

    override init(frame: CGRect) {
      super.init(frame: frame)
      contentView.clipsToBounds = false
      contentView.translatesAutoresizingMaskIntoConstraints = false
      contentView.dictusFill(superview: self)
    }

    func configure(
      page: KeyboardPage,
      key: KeyDefinition,
      theme: DictusTheme,
      traits: UITraitCollection,
      returnKey: ReturnKeyAppearance,
      voiceRecording: Bool,
      spacebarStreamingText: String?,
      localizer: InterfaceLocalizer,
      capInsets: UIEdgeInsets?
    ) {
      if case .spacer = key.type {
        contentView.subviews.forEach { $0.removeFromSuperview() }
        keyView = nil
        let empty = UIView(frame: .zero)
        empty.translatesAutoresizingMaskIntoConstraints = false
        empty.backgroundColor = .clear
        contentView.addSubview(empty)
        empty.dictusFill(superview: contentView)
        return
      }

      let kv: DictusKeyView
      if let existing = keyView,
         existing.canReuseInPlace(for: key, page: page, theme: theme, capInsets: capInsets)
      {
        existing.applyInPlaceUpdate(
          page: page,
          key: key,
          returnKey: returnKey,
          voiceRecording: voiceRecording,
          spacebarStreamingText: spacebarStreamingText
        )
        kv = existing
      } else {
        contentView.subviews.forEach { $0.removeFromSuperview() }
        let created = DictusKeyView(
          page: page, key: key, theme: theme, traits: traits,
          returnKey: returnKey, voiceRecording: voiceRecording,
          spacebarStreamingText: spacebarStreamingText, localizer: localizer, capInsets: capInsets
        )
        created.translatesAutoresizingMaskIntoConstraints = false
        contentView.addSubview(created)
        created.dictusFill(superview: contentView)
        keyView = created
        kv = created
      }

      if case .globe = key.type {
        // The interactive overlay UIButton owns accessibility for the Globe key.
        kv.isAccessibilityElement = false
        kv.accessibilityLabel = nil
        kv.accessibilityIdentifier = nil
        kv.accessibilityValue = nil
      } else if let label = key.accessibilityLabel(for: page, localizer: localizer) {
        kv.isAccessibilityElement = true
        kv.accessibilityLabel = label
        kv.accessibilityIdentifier = nil
        kv.accessibilityValue = nil
        kv.accessibilityTraits = .keyboardKey
        switch key.type {
        case .input(let character, _):
          kv.accessibilityIdentifier = "keyboardKey-" + character.lowercased()
        case .languageSwitch(let currentLanguage):
          kv.accessibilityIdentifier = "keyboardLanguageToggle"
          kv.accessibilityValue = currentLanguage
          kv.accessibilityTraits = .button
        case .returnKey:
          kv.accessibilityLabel = returnKey.style.localizedLabel(localizer: localizer)
          kv.accessibilityTraits = returnKey.isEnabled ? .keyboardKey : [.keyboardKey, .notEnabled]
        default:
          break
        }
      } else {
        kv.isAccessibilityElement = false
        kv.accessibilityLabel = nil
        kv.accessibilityIdentifier = nil
        kv.accessibilityValue = nil
      }
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
  }
}
