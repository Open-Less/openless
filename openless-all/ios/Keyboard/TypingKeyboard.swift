import CoreText
import OpenLessShared
import UIKit

/// Native UIKit keyboard canvas with exact Apple 10-unit proportions, iOS 26+ / legacy
/// visual fidelity, multi-touch key rollover, nearest-key edge forgiveness, continuous-neck
/// key callouts, long-press alternate popups, spacebar trackpad mode, App Store 4.4.1 globe
/// overlay, and configurable voice button placement.
@MainActor
final class NativeKeyboardCanvasView: UIView {
  enum LayoutPage: Equatable { case alphabetic, numeric, symbolic }
  enum ShiftState: Equatable { case lowercased, uppercased, capsLocked }
  enum MicVisualState: Equatable { case idle, preparing, recording, processing }

  enum KeyKind: Equatable {
    case character(String)
    case shift
    case backspace
    case page(LayoutPage)
    case languageToggle
    case globe
    case space
    case mic
    case primary
    case spacer
  }

  struct KeySpec {
    let kind: KeyKind
    let title: String
    let symbol: String?
    let weight: CGFloat
    let alternates: [String]
    let accessibilityID: String
    let accessibilityLabel: String
  }

  // MARK: - Callbacks
  var onCharacter: ((String) -> Void)?
  var onShiftTap: (() -> Void)?
  var onShiftDoubleTap: (() -> Void)?
  var onBackspaceDown: (() -> Void)?
  var onBackspaceUp: (() -> Void)?
  var onLanguageToggle: (() -> Void)?
  var onGlobeTouch: ((UIView, UIEvent) -> Void)?
  var onPageChange: ((LayoutPage) -> Void)?
  var onSpaceTap: (() -> Void)?
  var onSpaceCursorMove: ((Int) -> Void)?
  var onSpaceCursorStateChange: ((Bool) -> Void)?
  var onPrimaryTap: (() -> Void)?
  var onMicTap: (() -> Void)?
  var onVoiceHoldBegin: (() -> Void)?
  var onVoiceHoldMove: ((CGPoint) -> Void)?
  var onVoiceHoldEnd: ((CGPoint) -> Void)?
  var onVoiceHoldCancel: (() -> Void)?
  var onKeyFeedback: ((KeyKind) -> Void)?

  // MARK: - Configuration State
  var language: KeyboardLanguage = .chinese {
    didSet { if oldValue != language { rebuildLayout() } }
  }
  var interfaceLanguage: InterfaceLanguage = .system {
    didSet { if oldValue != interfaceLanguage { rebuildLayout() } }
  }
  var layoutPage: LayoutPage = .alphabetic {
    didSet { if oldValue != layoutPage { rebuildLayout() } }
  }
  var shiftState: ShiftState = .lowercased {
    didSet { if oldValue != shiftState { updateDynamicKeyVisuals() } }
  }
  var isComposingPinyin: Bool = false {
    didSet { if oldValue != isComposingPinyin { updateDynamicKeyVisuals() } }
  }
  var primaryTitle: String = "换行" {
    didSet { if oldValue != primaryTitle { updateDynamicKeyVisuals() } }
  }
  var primarySymbol: String? = "return" {
    didSet { if oldValue != primarySymbol { updateDynamicKeyVisuals() } }
  }
  var primaryEnabled: Bool = true {
    didSet { if oldValue != primaryEnabled { updateDynamicKeyVisuals() } }
  }
  var primaryIsProminent: Bool = false {
    didSet { if oldValue != primaryIsProminent { updateDynamicKeyVisuals() } }
  }
  var spaceHoldRecording: Bool = false {
    didSet { if oldValue != spaceHoldRecording { updateDynamicKeyVisuals() } }
  }
  var voiceButtonPlacement: VoiceButtonPlacement = .toolbar {
    didSet { if oldValue != voiceButtonPlacement { rebuildLayout() } }
  }
  var needsGlobe: Bool = false {
    didSet { if oldValue != needsGlobe { rebuildLayout() } }
  }
  var micState: MicVisualState = .idle {
    didSet { if oldValue != micState { updateDynamicKeyVisuals() } }
  }
  var calloutsAllowed: Bool = true

  // MARK: - Internal Models
  private struct KeySlot {
    let spec: KeySpec
    let cellFrame: CGRect
    let frame: CGRect
    let layer: CALayer
    let shadowLayer: CALayer
    let labelLayer: CATextLayer
    let imageView: UIImageView?
  }

  private final class TrackedTouch {
    var slotIndex: Int
    var boundSpec: KeySpec
    let downSerial: UInt64
    let origin: CGPoint
    var lastPoint: CGPoint
    var holdTimer: Timer?
    var cursorActive = false
    var cursorRemainder: CGFloat = 0
    var voiceHoldActive = false
    var alternatesActive = false
    var selectedAlternateIndex: Int = 0
    var committed = false

    init(slotIndex: Int, spec: KeySpec, downSerial: UInt64, origin: CGPoint) {
      self.slotIndex = slotIndex
      self.boundSpec = spec
      self.downSerial = downSerial
      self.origin = origin
      self.lastPoint = origin
    }
  }

  private static let calloutDismissDelay: TimeInterval = 0.04
  private static let micPulseAnimationKey = "openless.bottomRightMicPulse"

  private var rows: [[KeySpec]] = []
  private var slots: [KeySlot] = []
  private let keyContainer = UIView()
  private let globeOverlayButton = UIButton(type: .custom)
  private var globePressed = false
  private var tracked: [ObjectIdentifier: TrackedTouch] = [:]
  private var touchSerial: UInt64 = 0
  private var lastShiftTapUptime: TimeInterval = 0
  private let calloutView = KeyCalloutView()
  private var calloutDismissTimer: Timer?
  private let alternatesView = KeyAlternatesPopupView()
  private var voiceHoldTouchID: ObjectIdentifier?
  private var cursorTouchID: ObjectIdentifier?
  private var alternatesTouchID: ObjectIdentifier?
  private var isTrackpadVisualMode = false
  private var cachedBoundsSize: CGSize = .zero
  private var a11yElements: [UIAccessibilityElement] = []

  private var uiText: InterfaceLocalizer { InterfaceLocalizer(language: interfaceLanguage) }
  private var isLandscapeLayout: Bool { bounds.width > 600 || (bounds.height > 1 && bounds.height < 180) }

  override init(frame: CGRect) {
    super.init(frame: frame)
    backgroundColor = .clear
    isOpaque = false
    isMultipleTouchEnabled = true
    clipsToBounds = false

    keyContainer.backgroundColor = .clear
    keyContainer.isUserInteractionEnabled = false
    keyContainer.clipsToBounds = false
    addSubview(keyContainer)

    // Created once to avoid view-hierarchy mutations during layout passes.
    globeOverlayButton.backgroundColor = .clear
    globeOverlayButton.isHidden = true
    globeOverlayButton.isAccessibilityElement = true
    globeOverlayButton.accessibilityTraits = [.keyboardKey, .button]
    globeOverlayButton.accessibilityIdentifier = "keyboardGlobe"
    globeOverlayButton.addTarget(self, action: #selector(handleGlobeOverlayEvent(_:forEvent:)), for: .allTouchEvents)
    globeOverlayButton.addTarget(self, action: #selector(handleGlobeHighlightDown), for: [.touchDown, .touchDragEnter])
    globeOverlayButton.addTarget(self, action: #selector(handleGlobeHighlightUp),
      for: [.touchUpInside, .touchUpOutside, .touchCancel, .touchDragExit])
    addSubview(globeOverlayButton)

    calloutView.isHidden = true
    calloutView.isUserInteractionEnabled = false
    addSubview(calloutView)

    alternatesView.isHidden = true
    alternatesView.isUserInteractionEnabled = false
    addSubview(alternatesView)

    rebuildLayout()
  }

  required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

  override func layoutSubviews() {
    super.layoutSubviews()
    keyContainer.frame = bounds
    guard bounds.width > 1, bounds.height > 1 else { return }
    if cachedBoundsSize != bounds.size || slots.isEmpty {
      cachedBoundsSize = bounds.size
      layoutKeySlots()
    }
    updateDynamicKeyVisuals()
  }

  override func traitCollectionDidChange(_ previousTraitCollection: UITraitCollection?) {
    super.traitCollectionDidChange(previousTraitCollection)
    updateDynamicKeyVisuals()
  }

  func cancelAllTouches() {
    calloutDismissTimer?.invalidate()
    calloutDismissTimer = nil
    for (_, item) in tracked {
      item.holdTimer?.invalidate()
      item.holdTimer = nil
      if item.cursorActive { onSpaceCursorStateChange?(false) }
      if item.voiceHoldActive { onVoiceHoldCancel?() }
      if item.boundSpec.kind == .backspace {
        onBackspaceUp?()
      }
    }
    tracked.removeAll()
    voiceHoldTouchID = nil
    cursorTouchID = nil
    alternatesTouchID = nil
    globePressed = false
    calloutView.isHidden = true
    alternatesView.isHidden = true
    setTrackpadVisualMode(false, animated: false)
    updateDynamicKeyVisuals()
  }

  @objc private func handleGlobeOverlayEvent(_ sender: UIButton, forEvent event: UIEvent) {
    onGlobeTouch?(sender, event)
  }

  @objc private func handleGlobeHighlightDown() {
    globePressed = true
    onKeyFeedback?(.globe)
    updateDynamicKeyVisuals()
  }

  @objc private func handleGlobeHighlightUp() {
    guard globePressed else { return }
    globePressed = false
    updateDynamicKeyVisuals()
  }

  // MARK: - Layout Definition (Exact Apple 10-Unit Proportions)
  private func rebuildLayout() {
    cancelAllTouches()
    rows = buildRows()
    layoutKeySlots()
    updateDynamicKeyVisuals()
  }

  private func buildRows() -> [[KeySpec]] {
    switch layoutPage {
    case .alphabetic:
      let upper = language == .english && shiftState != .lowercased
      // Row 1: 10 letters = 10.0 units
      let r1 = ["q","w","e","r","t","y","u","i","o","p"].map { makeLetter($0, upper: upper) }
      // Row 2: 0.5 leading spacer + 9 letters + 0.5 trailing spacer = 10.0 units
      let r2 = [makeSpacer(0.5)]
        + ["a","s","d","f","g","h","j","k","l"].map { makeLetter($0, upper: upper) }
        + [makeSpacer(0.5)]
      // Row 3: 1.5 Shift + 7 letters + 1.5 Backspace = 10.0 units
      let r3Letters = ["z","x","c","v","b","n","m"].map { makeLetter($0, upper: upper) }
      let shift = KeySpec(kind: .shift, title: "", symbol: shiftSymbolName(), weight: 1.5,
        alternates: [], accessibilityID: "keyboardShift",
        accessibilityLabel: uiText.text(language == .chinese ? "分词" : "切换大小写"))
      let backspace = KeySpec(kind: .backspace, title: "", symbol: "delete.backward", weight: 1.5,
        alternates: [], accessibilityID: "keyboardBackspace", accessibilityLabel: uiText.text("删除"))
      let r3 = [shift] + r3Letters + [backspace]
      // Row 4: Unified bottom row = 10.0 units
      let r4 = buildBottomRow(leftPage: .numeric, leftTitle: "123", leftID: "keyboardNumbers",
        leftLabel: uiText.text("数字与标点"))
      return [r1, r2, r3, r4]

    case .numeric:
      // Row 1: 10 digits = 10.0 units
      let r1 = ["1","2","3","4","5","6","7","8","9","0"].map { makeChar($0) }
      // Row 2: 10 punctuation/symbols = 10.0 units
      let r2Chars = language == .chinese
        ? ["-","/","：","；","（","）","￥","@","“","”"]
        : ["-","/",":",";","(",")","$","&","@","\""]
      let r2 = r2Chars.map { makeChar($0) }
      // Row 3: 1.5 (#+=) + 0.5 spacer + 5 × 1.2 punctuation + 0.5 spacer + 1.5 Backspace = 10.0 units
      let symToggle = KeySpec(kind: .page(.symbolic), title: "#+=", symbol: nil, weight: 1.5,
        alternates: [], accessibilityID: "keyboardSymbols", accessibilityLabel: uiText.text("更多符号"))
      let r3Chars = language == .chinese
        ? ["，","。","？","！","、"]
        : [".",",","?","!","'"]
      let r3Mid = r3Chars.map { makeChar($0, weight: 1.2) }
      let backspace = KeySpec(kind: .backspace, title: "", symbol: "delete.backward", weight: 1.5,
        alternates: [], accessibilityID: "keyboardBackspace", accessibilityLabel: uiText.text("删除"))
      let r3 = [symToggle, makeSpacer(0.5)] + r3Mid + [makeSpacer(0.5), backspace]
      let r4 = buildBottomRow(leftPage: .alphabetic, leftTitle: language == .chinese ? "拼音" : "ABC",
        leftID: "keyboardLetters", leftLabel: uiText.text("字母"))
      return [r1, r2, r3, r4]

    case .symbolic:
      // Row 1: 10 symbols = 10.0 units
      let r1Chars = language == .chinese
        ? ["【","】","｛","｝","#","%","^","*","+","="]
        : ["[","]","{","}","#","%","^","*","+","="]
      let r1 = r1Chars.map { makeChar($0) }
      // Row 2: 10 symbols = 10.0 units
      let r2Chars = language == .chinese
        ? ["_","—","\\","|","~","《","》","€","£","·"]
        : ["_","\\","|","~","<",">","€","£","¥","•"]
      let r2 = r2Chars.map { makeChar($0) }
      // Row 3: 1.5 (123) + 0.5 spacer + 5 × 1.2 punctuation + 0.5 spacer + 1.5 Backspace = 10.0 units
      let numToggle = KeySpec(kind: .page(.numeric), title: "123", symbol: nil, weight: 1.5,
        alternates: [], accessibilityID: "keyboardNumbers", accessibilityLabel: uiText.text("数字与标点"))
      let r3Chars = language == .chinese
        ? ["，","。","？","！","、"]
        : [".",",","?","!","'"]
      let r3Mid = r3Chars.map { makeChar($0, weight: 1.2) }
      let backspace = KeySpec(kind: .backspace, title: "", symbol: "delete.backward", weight: 1.5,
        alternates: [], accessibilityID: "keyboardBackspace", accessibilityLabel: uiText.text("删除"))
      let r3 = [numToggle, makeSpacer(0.5)] + r3Mid + [makeSpacer(0.5), backspace]
      let r4 = buildBottomRow(leftPage: .alphabetic, leftTitle: language == .chinese ? "拼音" : "ABC",
        leftID: "keyboardLetters", leftLabel: uiText.text("字母"))
      return [r1, r2, r3, r4]
    }
  }

  /// Bottom row is identical across alphabetic, numeric, and symbolic pages so toggling
  /// 123 <-> ABC never shifts keys. Always sums to 10.0 units.
  private func buildBottomRow(leftPage: LayoutPage, leftTitle: String, leftID: String, leftLabel: String) -> [KeySpec] {
    var row: [KeySpec] = []
    if needsGlobe {
      row.append(KeySpec(kind: .globe, title: "", symbol: "globe", weight: 1.0,
        alternates: [], accessibilityID: "keyboardGlobe", accessibilityLabel: uiText.text("切换输入法")))
    }

    let spaceTitle = language == .chinese ? "空格" : "space"

    switch voiceButtonPlacement {
    case .toolbar:
      // Without globe: [123/ABC 1.25] [中/EN 1.25] [Space 5.5] [Return 2.0] = 10.0
      // With globe:    [🌐 1.0] [123/ABC 1.25] [中/EN 1.25] [Space 4.5] [Return 2.0] = 10.0
      let sideWidth: CGFloat = 1.25
      let spaceWidth: CGFloat = needsGlobe ? 4.5 : 5.5
      let returnWidth: CGFloat = 2.0
      row.append(KeySpec(kind: .page(leftPage), title: leftTitle, symbol: nil, weight: sideWidth,
        alternates: [], accessibilityID: leftID, accessibilityLabel: leftLabel))
      row.append(KeySpec(kind: .languageToggle, title: language == .chinese ? "中" : "EN",
        symbol: nil, weight: sideWidth, alternates: [],
        accessibilityID: "keyboardLanguageToggle", accessibilityLabel: uiText.text("切换中英文")))
      row.append(KeySpec(kind: .space, title: spaceTitle, symbol: nil, weight: spaceWidth,
        alternates: [], accessibilityID: "keyboardSpace",
        accessibilityLabel: uiText.text(spaceHoldRecording ? "空格，按住说话" : "空格")))
      row.append(KeySpec(kind: .primary, title: primaryTitle, symbol: primarySymbol, weight: returnWidth,
        alternates: [], accessibilityID: "keyboardReturn", accessibilityLabel: uiText.text(primaryTitle)))

    case .bottomRight:
      // Without globe: [123/ABC 1.25] [中/EN 1.25] [Space 4.5] [Return 1.5] [🎤 1.5] = 10.0
      // With globe:    [🌐 1.0] [123/ABC 1.15] [中/EN 1.15] [Space 3.7] [Return 1.5] [🎤 1.5] = 10.0
      let sideWidth: CGFloat = needsGlobe ? 1.15 : 1.25
      let spaceWidth: CGFloat = needsGlobe ? 3.7 : 4.5
      let returnWidth: CGFloat = 1.5
      let micWidth: CGFloat = 1.5
      row.append(KeySpec(kind: .page(leftPage), title: leftTitle, symbol: nil, weight: sideWidth,
        alternates: [], accessibilityID: leftID, accessibilityLabel: leftLabel))
      row.append(KeySpec(kind: .languageToggle, title: language == .chinese ? "中" : "EN",
        symbol: nil, weight: sideWidth, alternates: [],
        accessibilityID: "keyboardLanguageToggle", accessibilityLabel: uiText.text("切换中英文")))
      row.append(KeySpec(kind: .space, title: spaceTitle, symbol: nil, weight: spaceWidth,
        alternates: [], accessibilityID: "keyboardSpace",
        accessibilityLabel: uiText.text(spaceHoldRecording ? "空格，按住说话" : "空格")))
      row.append(KeySpec(kind: .primary, title: primaryTitle, symbol: primarySymbol, weight: returnWidth,
        alternates: [], accessibilityID: "keyboardReturn", accessibilityLabel: uiText.text(primaryTitle)))
      row.append(KeySpec(kind: .mic, title: "", symbol: "mic.fill", weight: micWidth,
        alternates: [], accessibilityID: "keyboardMic", accessibilityLabel: uiText.text("语音输入")))
    }

    return row
  }

  private func makeSpacer(_ weight: CGFloat) -> KeySpec {
    KeySpec(kind: .spacer, title: "", symbol: nil, weight: weight,
      alternates: [], accessibilityID: "", accessibilityLabel: "")
  }

  private func makeLetter(_ raw: String, upper: Bool) -> KeySpec {
    let displayed = upper ? raw.uppercased() : raw
    let alts = Self.alternates(for: displayed, chinese: language == .chinese)
    return KeySpec(kind: .character(displayed), title: displayed, symbol: nil, weight: 1.0,
      alternates: alts, accessibilityID: "keyboardKey-" + raw, accessibilityLabel: displayed)
  }

  private func makeChar(_ raw: String, weight: CGFloat = 1.0) -> KeySpec {
    let alts = Self.alternates(for: raw, chinese: language == .chinese)
    return KeySpec(kind: .character(raw), title: raw, symbol: nil, weight: weight,
      alternates: alts, accessibilityID: "keyboardKey-" + raw, accessibilityLabel: raw)
  }

  private static func alternates(for key: String, chinese: Bool) -> [String] {
    let map: [String: [String]] = [
      "a": ["a","á","à","â","ä","ã","å","ā"], "A": ["A","Á","À","Â","Ä","Ã","Å","Ā"],
      "e": ["e","é","è","ê","ë","ē"], "E": ["E","É","È","Ê","Ë","Ē"],
      "i": ["i","í","ì","î","ï","ī"], "I": ["I","Í","Ì","Î","Ï","Ī"],
      "o": ["o","ó","ò","ô","ö","õ","ø","ō"], "O": ["O","Ó","Ò","Ô","Ö","Õ","Ø","Ō"],
      "u": ["u","ú","ù","û","ü","ū"], "U": ["U","Ú","Ù","Û","Ü","Ū"],
      "c": ["c","ç","ć","č"], "C": ["C","Ç","Ć","Č"],
      "n": ["n","ñ","ń"], "N": ["N","Ñ","Ń"],
      "s": ["s","ß","ś","š"], "z": ["z","ž","ź"],
      "-": ["-","–","—","•"], "\"": ["\"","“","”","«","»"], "'": ["'","’","‘","`"],
      ".": [".","…","。"], ",": [",","，","、"], "?": ["?","¿","？"], "!": ["!","¡","！"],
      "，": ["，","、","；","："], "。": ["。","……","·","."],
      "？": ["？","?","¿"], "！": ["！","!","¡"], "、": ["、","，","；"],
      "￥": ["￥","$","€","£","¥"], "$": ["$","￥","€","£","¥"],
    ]
    if chinese && key.count == 1 && key.unicodeScalars.allSatisfy({ (97...122).contains($0.value) }) {
      return []
    }
    return map[key] ?? []
  }

  private func shiftSymbolName() -> String {
    switch shiftState {
    case .lowercased: return "shift"
    case .uppercased: return "shift.fill"
    case .capsLocked: return "capslock.fill"
    }
  }

  // MARK: - Slot Rendering
  private func layoutKeySlots() {
    slots.forEach {
      $0.shadowLayer.removeFromSuperlayer()
      $0.layer.removeFromSuperlayer()
      $0.imageView?.removeFromSuperview()
    }
    slots.removeAll()
    guard bounds.width > 1, bounds.height > 1, !rows.isEmpty else {
      globeOverlayButton.isHidden = true
      return
    }

    let landscape = isLandscapeLayout
    let hMargin = KeyboardStyle.keyHorizontalMargin
    let vMargin = KeyboardStyle.keyVerticalMargin(landscape: landscape)
    let rowCount = CGFloat(rows.count)
    let rowHeight = max(32, bounds.height / rowCount)
    let scale = traitCollection.displayScale > 0 ? traitCollection.displayScale : 3.0
    let radius = KeyboardStyle.keyCornerRadius
    let showLegacyShadow = !KeyboardStyle.isIOS26OrNewer

    var globeCellFrame: CGRect?

    for (rowIndex, row) in rows.enumerated() {
      let rowY = CGFloat(rowIndex) * rowHeight
      let totalWeight = row.reduce(CGFloat(0)) { $0 + $1.weight }
      var x: CGFloat = 0

      for spec in row {
        let cellWidth = bounds.width * (spec.weight / max(0.01, totalWeight))
        let cellFrame = CGRect(x: x, y: rowY, width: cellWidth, height: rowHeight)
        x += cellWidth

        if spec.kind == .spacer { continue }

        let capFrame = cellFrame.insetBy(dx: hMargin, dy: vMargin)
        if spec.kind == .globe {
          globeCellFrame = cellFrame
        }

        let shadow = CALayer()
        shadow.frame = capFrame.offsetBy(dx: 0, dy: 1)
        shadow.cornerRadius = radius
        shadow.cornerCurve = .continuous
        shadow.isHidden = !showLegacyShadow
        keyContainer.layer.addSublayer(shadow)

        let bg = CALayer()
        bg.frame = capFrame
        bg.cornerRadius = radius
        bg.cornerCurve = .continuous
        keyContainer.layer.addSublayer(bg)

        let label = CATextLayer()
        label.contentsScale = scale
        label.alignmentMode = .center
        label.truncationMode = .end
        bg.addSublayer(label)

        var imageView: UIImageView?
        if spec.symbol != nil || spec.kind == .primary || spec.kind == .mic || spec.kind == .shift
          || spec.kind == .backspace || spec.kind == .globe {
          let iv = UIImageView()
          iv.contentMode = .center
          iv.frame = capFrame
          iv.isUserInteractionEnabled = false
          keyContainer.addSubview(iv)
          imageView = iv
        }

        slots.append(KeySlot(spec: spec, cellFrame: cellFrame, frame: capFrame, layer: bg,
          shadowLayer: shadow, labelLayer: label, imageView: imageView))
      }
    }

    if let globeFrame = globeCellFrame {
      globeOverlayButton.frame = globeFrame
      globeOverlayButton.accessibilityLabel = uiText.text("切换输入法")
      globeOverlayButton.isHidden = false
      bringSubviewToFront(globeOverlayButton)
    } else {
      globeOverlayButton.isHidden = true
      globePressed = false
    }

    rebuildAccessibilityElements()
  }

  private func configureLabel(_ label: CATextLayer, text: String?, font: UIFont, color: UIColor,
                              in capFrame: CGRect, yOffset: CGFloat = 0.0) {
    label.string = text
    label.font = font as CTFont
    label.fontSize = font.pointSize
    label.foregroundColor = color.cgColor
    let lineHeight = font.lineHeight
    label.frame = CGRect(
      x: 2,
      y: (capFrame.height - lineHeight) / 2.0 + yOffset,
      width: max(0, capFrame.width - 4),
      height: lineHeight + 2
    )
  }

  private func isLowercaseLetterKey(_ display: String) -> Bool {
    guard layoutPage == .alphabetic, display.count == 1, let ch = display.first else { return false }
    return ch.isLetter && ch.isLowercase
  }

  private func updateDynamicKeyVisuals() {
    CATransaction.begin()
    CATransaction.setDisableActions(true)

    let pressedIndices = Set(tracked.values.map(\.slotIndex))
    let landscape = isLandscapeLayout
    let isIOS26 = KeyboardStyle.isIOS26OrNewer
    let resolvedKey = KeyboardStyle.key.resolvedColor(with: traitCollection)
    let resolvedKeyHL = KeyboardStyle.keyHighlighted.resolvedColor(with: traitCollection)
    let resolvedAux = KeyboardStyle.auxiliary.resolvedColor(with: traitCollection)
    let resolvedAuxHL = KeyboardStyle.auxiliaryHighlighted.resolvedColor(with: traitCollection)
    let resolvedShiftActive = KeyboardStyle.shiftActive.resolvedColor(with: traitCollection)
    let resolvedShiftTint = KeyboardStyle.shiftTint.resolvedColor(with: traitCollection)
    let resolvedShadow = KeyboardStyle.keyShadow.resolvedColor(with: traitCollection)
    let resolvedAccent = KeyboardStyle.accent.resolvedColor(with: traitCollection)
    let resolvedLabel = KeyboardStyle.keyText.resolvedColor(with: traitCollection)
    let resolvedSecondary = KeyboardStyle.keySecondaryText.resolvedColor(with: traitCollection)
    let resolvedMicIdle = KeyboardStyle.micSurface.resolvedColor(with: traitCollection)
    let resolvedMicBorder = KeyboardStyle.micBorder.resolvedColor(with: traitCollection)

    let lowerFont = KeyboardStyle.lowerKeyFont
    let capitalFont = KeyboardStyle.capitalKeyFont
    let modifierFont = KeyboardStyle.modifierKeyFont
    let regularSymbolConfig = KeyboardStyle.keySymbolConfiguration(landscape: landscape, weight: .regular)
    let actionSymbolConfig = KeyboardStyle.keySymbolConfiguration(landscape: landscape, weight: .semibold)
    let trackpadLabelOpacity: Float = isTrackpadVisualMode ? 0.0 : 1.0
    let trackpadImageAlpha: CGFloat = isTrackpadVisualMode ? 0.0 : 1.0

    for (index, slot) in slots.enumerated() {
      let pressed = pressedIndices.contains(index)
      slot.shadowLayer.isHidden = isIOS26
      slot.shadowLayer.backgroundColor = resolvedShadow.cgColor
      slot.layer.borderWidth = 0
      slot.layer.borderColor = nil
      slot.layer.opacity = 1.0
      slot.labelLayer.opacity = trackpadLabelOpacity
      slot.imageView?.alpha = trackpadImageAlpha

      switch slot.spec.kind {
      case .spacer:
        break

      case .character(let text):
        let display: String
        if layoutPage == .alphabetic && language == .english {
          display = shiftState == .lowercased ? text.lowercased() : text.uppercased()
        } else {
          display = text
        }
        let lower = isLowercaseLetterKey(display)
        let font = lower ? lowerFont : capitalFont
        let yOffset = lower ? KeyboardStyle.lowerKeyOpticalYOffset : 0.0
        slot.layer.backgroundColor = (pressed ? resolvedKeyHL : resolvedKey).cgColor
        configureLabel(slot.labelLayer, text: display, font: font, color: resolvedLabel,
          in: slot.frame, yOffset: yOffset)
        slot.imageView?.isHidden = true

      case .shift:
        if language == .chinese && isComposingPinyin {
          slot.layer.backgroundColor = (pressed ? resolvedAuxHL : resolvedAux).cgColor
          configureLabel(slot.labelLayer, text: uiText.text("分词"), font: modifierFont,
            color: resolvedLabel, in: slot.frame)
          slot.imageView?.isHidden = true
        } else {
          let active = language == .english && shiftState != .lowercased
          let bg = pressed ? resolvedAuxHL : (active ? resolvedShiftActive : resolvedAux)
          slot.layer.backgroundColor = bg.cgColor
          slot.labelLayer.string = nil
          if let iv = slot.imageView {
            iv.isHidden = false
            let name = language == .chinese ? "shift" : shiftSymbolName()
            iv.image = UIImage(systemName: name, withConfiguration: regularSymbolConfig)
            iv.tintColor = active ? resolvedShiftTint : resolvedLabel
          }
        }

      case .backspace:
        slot.layer.backgroundColor = (pressed ? resolvedAuxHL : resolvedAux).cgColor
        slot.labelLayer.string = nil
        if let iv = slot.imageView {
          iv.isHidden = false
          iv.image = UIImage(systemName: pressed ? "delete.backward.fill" : "delete.backward",
            withConfiguration: regularSymbolConfig)
          iv.tintColor = resolvedLabel
        }

      case .globe:
        slot.layer.backgroundColor = (globePressed ? resolvedAuxHL : resolvedAux).cgColor
        slot.labelLayer.string = nil
        if let iv = slot.imageView {
          iv.isHidden = false
          iv.image = UIImage(systemName: "globe", withConfiguration: regularSymbolConfig)
          iv.tintColor = resolvedLabel
        }

      case .page, .languageToggle:
        slot.layer.backgroundColor = (pressed ? resolvedAuxHL : resolvedAux).cgColor
        configureLabel(slot.labelLayer, text: slot.spec.title, font: modifierFont,
          color: resolvedLabel, in: slot.frame)
        slot.imageView?.isHidden = true

      case .space:
        slot.layer.backgroundColor = (pressed || isTrackpadVisualMode ? resolvedKeyHL : resolvedKey).cgColor
        let spaceTitle = spaceHoldRecording
          ? uiText.text("按住说话")
          : (language == .chinese ? uiText.text("空格") : "space")
        configureLabel(slot.labelLayer, text: spaceTitle, font: modifierFont,
          color: resolvedLabel, in: slot.frame)
        slot.imageView?.isHidden = true

      case .mic:
        let bg: UIColor
        let tint: UIColor
        let symbol: String
        let showBorder: Bool
        switch micState {
        case .idle:
          bg = pressed ? resolvedKeyHL : resolvedMicIdle
          tint = resolvedAccent
          symbol = "mic.fill"
          showBorder = true
        case .preparing:
          bg = resolvedAccent.withAlphaComponent(0.22)
          tint = resolvedAccent
          symbol = "waveform"
          showBorder = true
        case .recording:
          bg = KeyboardStyle.micRecording
          tint = .white
          symbol = "stop.fill"
          showBorder = false
        case .processing:
          bg = resolvedAux
          tint = resolvedSecondary
          symbol = "ellipsis"
          showBorder = false
        }
        slot.layer.backgroundColor = bg.cgColor
        slot.layer.borderWidth = showBorder ? 0.75 : 0
        slot.layer.borderColor = showBorder ? resolvedMicBorder.cgColor : nil
        slot.labelLayer.string = nil
        if let iv = slot.imageView {
          iv.isHidden = false
          iv.image = UIImage(systemName: symbol, withConfiguration: actionSymbolConfig)
          iv.tintColor = tint
        }
        updateMicPulseAnimation(on: slot.layer, active: micState == .recording)

      case .primary:
        let prominent = primaryIsProminent && primaryEnabled
        let bg: UIColor
        if prominent {
          bg = pressed
            ? KeyboardStyle.returnAction.withAlphaComponent(0.75)
            : KeyboardStyle.returnAction
        } else {
          bg = pressed ? resolvedAuxHL : resolvedAux
        }
        slot.layer.backgroundColor = bg.cgColor
        let fg: UIColor
        if !primaryEnabled {
          fg = resolvedLabel.withAlphaComponent(KeyboardStyle.returnActionDisabledAlpha)
        } else {
          fg = prominent ? .white : resolvedLabel
        }
        if let symbol = primarySymbol, !symbol.isEmpty {
          slot.labelLayer.string = nil
          slot.imageView?.isHidden = false
          slot.imageView?.image = UIImage(
            systemName: symbol,
            withConfiguration: prominent ? actionSymbolConfig : regularSymbolConfig)
          slot.imageView?.tintColor = fg
        } else {
          configureLabel(slot.labelLayer, text: uiText.text(primaryTitle), font: modifierFont,
            color: fg, in: slot.frame)
          slot.imageView?.isHidden = true
        }
      }
    }

    CATransaction.commit()
    syncAccessibilityElements()
  }

  private func updateMicPulseAnimation(on layer: CALayer, active: Bool) {
    if active && !UIAccessibility.isReduceMotionEnabled {
      if layer.animation(forKey: Self.micPulseAnimationKey) == nil {
        let pulse = CABasicAnimation(keyPath: "opacity")
        pulse.fromValue = 1.0
        pulse.toValue = 0.74
        pulse.duration = 0.65
        pulse.autoreverses = true
        pulse.repeatCount = .infinity
        pulse.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
        layer.add(pulse, forKey: Self.micPulseAnimationKey)
      }
    } else {
      layer.removeAnimation(forKey: Self.micPulseAnimationKey)
    }
  }

  private func setTrackpadVisualMode(_ active: Bool, animated: Bool = true) {
    guard isTrackpadVisualMode != active else { return }
    isTrackpadVisualMode = active
    let targetLabelOpacity: Float = active ? 0.0 : 1.0
    let targetImageAlpha: CGFloat = active ? 0.0 : 1.0
    let duration: TimeInterval = (animated && !UIAccessibility.isReduceMotionEnabled) ? 0.16 : 0.0

    if duration > 0 {
      CATransaction.begin()
      CATransaction.setAnimationDuration(duration)
      CATransaction.setAnimationTimingFunction(CAMediaTimingFunction(name: .easeInEaseOut))
      for slot in slots {
        slot.labelLayer.opacity = targetLabelOpacity
      }
      CATransaction.commit()
      UIView.animate(withDuration: duration, delay: 0, options: [.curveEaseInOut, .beginFromCurrentState]) {
        for slot in self.slots {
          slot.imageView?.alpha = targetImageAlpha
        }
      }
    } else {
      CATransaction.begin()
      CATransaction.setDisableActions(true)
      for slot in slots {
        slot.labelLayer.opacity = targetLabelOpacity
        slot.imageView?.alpha = targetImageAlpha
      }
      CATransaction.commit()
    }
  }

  // MARK: - Zero-Dead-Zone Cell + Edge-Forgiveness Hit Testing
  private func slotIndex(at point: CGPoint) -> Int? {
    // 1. Direct cell hit (includes key margins, so there are zero dead gaps between keys)
    for (index, slot) in slots.enumerated() where slot.spec.kind != .globe && slot.cellFrame.contains(point) {
      return index
    }
    // 2. Clamped edge & spacer forgiveness (e.g., tapping left of 'a', right of 'l', or outside edges)
    let clamped = CGPoint(
      x: min(max(point.x, 2), max(2, bounds.width - 2)),
      y: min(max(point.y, 2), max(2, bounds.height - 2))
    )
    var bestIndex: Int?
    var bestDistance: CGFloat = 28 * 28
    for (index, slot) in slots.enumerated() where slot.spec.kind != .globe {
      let dx = max(0, max(slot.cellFrame.minX - clamped.x, clamped.x - slot.cellFrame.maxX))
      let dy = max(0, max(slot.cellFrame.minY - clamped.y, clamped.y - slot.cellFrame.maxY))
      let d2 = dx * dx + dy * dy
      if d2 < bestDistance {
        bestDistance = d2
        bestIndex = index
      }
    }
    return bestIndex
  }

  // MARK: - Multi-Touch Pipeline (Zero-Latency Ordered Rollover)
  private func commitEarlierPendingCharacters(before serial: UInt64) {
    let candidates = tracked.values
      .filter { !$0.committed && !$0.alternatesActive && !$0.cursorActive && !$0.voiceHoldActive && $0.downSerial < serial }
      .sorted { $0.downSerial < $1.downSerial }
    for earlier in candidates {
      guard case .character = earlier.boundSpec.kind else { continue }
      earlier.committed = true
      earlier.holdTimer?.invalidate()
      earlier.holdTimer = nil
      commitSpec(earlier.boundSpec)
    }
  }

  override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
    // Do not accept new canvas typing touches while a voice hold or trackpad owns the canvas.
    guard voiceHoldTouchID == nil, cursorTouchID == nil else { return }
    let ordered = touches.sorted { $0.timestamp < $1.timestamp }
    for touch in ordered {
      guard voiceHoldTouchID == nil else { break }
      let point = touch.location(in: self)
      guard let index = slotIndex(at: point) else { continue }
      let slot = slots[index]
      if slot.spec.kind == .primary && !primaryEnabled { continue }

      touchSerial &+= 1
      let serial = touchSerial
      let id = ObjectIdentifier(touch)

      // Ordered two-thumb rollover: commit earlier pending characters in
      // touch-down order before any subsequent text, space, page, or action key.
      switch slot.spec.kind {
      case .character, .space, .page, .languageToggle, .primary:
        commitEarlierPendingCharacters(before: serial)
      case .shift, .backspace, .mic, .globe, .spacer:
        break
      }

      let state = TrackedTouch(slotIndex: index, spec: slot.spec, downSerial: serial, origin: point)
      tracked[id] = state

      switch slot.spec.kind {
      case .character:
        onKeyFeedback?(slot.spec.kind)
        showCalloutIfEligible(for: slot)
        if !slot.spec.alternates.isEmpty {
          state.holdTimer = Timer.scheduledTimer(withTimeInterval: 0.36, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.activateAlternates(for: id) }
          }
          if let timer = state.holdTimer { RunLoop.main.add(timer, forMode: .common) }
        }

      case .backspace:
        hideCalloutImmediately()
        onBackspaceDown?()

      case .shift, .page, .languageToggle, .primary:
        hideCalloutImmediately()
        onKeyFeedback?(slot.spec.kind)

      case .space:
        hideCalloutImmediately()
        onKeyFeedback?(.space)
        let delay: TimeInterval = spaceHoldRecording ? 0.28 : 0.35
        state.holdTimer = Timer.scheduledTimer(withTimeInterval: delay, repeats: false) { [weak self] _ in
          MainActor.assumeIsolated { self?.handleSpaceHoldFired(for: id) }
        }
        if let timer = state.holdTimer { RunLoop.main.add(timer, forMode: .common) }

      case .mic:
        hideCalloutImmediately()
        onKeyFeedback?(.mic)
        if micState == .idle {
          state.holdTimer = Timer.scheduledTimer(withTimeInterval: 0.28, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.activateVoiceHold(for: id) }
          }
          if let timer = state.holdTimer { RunLoop.main.add(timer, forMode: .common) }
        }

      case .globe, .spacer:
        break
      }
    }
    updateDynamicKeyVisuals()
  }

  override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
    for touch in touches {
      let id = ObjectIdentifier(touch)
      guard let state = tracked[id], !state.committed else { continue }
      let point = touch.location(in: self)
      let prev = state.lastPoint
      state.lastPoint = point

      if state.voiceHoldActive {
        onVoiceHoldMove?(point)
        continue
      }

      if state.cursorActive {
        let delta = point.x - prev.x + state.cursorRemainder
        let step: CGFloat = 8.0
        let chars = Int(delta / step)
        if chars != 0 {
          state.cursorRemainder = delta - CGFloat(chars) * step
          onSpaceCursorMove?(chars)
        } else {
          state.cursorRemainder = delta
        }
        continue
      }

      if state.alternatesActive && alternatesTouchID == id {
        let altIndex = alternatesView.select(at: alternatesView.convert(point, from: self))
        state.selectedAlternateIndex = altIndex
        continue
      }

      let currentKind = state.boundSpec.kind

      // Quick upward slide from mic immediately activates voice hold without waiting.
      if currentKind == .mic && micState == .idle && (state.origin.y - point.y) > 18 {
        state.holdTimer?.invalidate()
        state.holdTimer = nil
        activateVoiceHold(for: id)
        onVoiceHoldMove?(point)
        continue
      }

      // Horizontal slide on spacebar when spaceHold == .cursor enters trackpad mode early.
      if currentKind == .space && !spaceHoldRecording && abs(point.x - state.origin.x) > 14 {
        state.holdTimer?.invalidate()
        state.holdTimer = nil
        activateCursor(for: id)
        continue
      }

      // Slide-over correction for character keys (native iOS finger slide between adjacent letters).
      if case .character = currentKind, let nextIndex = slotIndex(at: point),
        nextIndex != state.slotIndex, case .character = slots[nextIndex].spec.kind {
        state.holdTimer?.invalidate()
        state.holdTimer = nil
        state.slotIndex = nextIndex
        state.boundSpec = slots[nextIndex].spec
        showCalloutIfEligible(for: slots[nextIndex])
        if !slots[nextIndex].spec.alternates.isEmpty {
          state.holdTimer = Timer.scheduledTimer(withTimeInterval: 0.36, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.activateAlternates(for: id) }
          }
          if let timer = state.holdTimer { RunLoop.main.add(timer, forMode: .common) }
        }
      }
    }
    updateDynamicKeyVisuals()
  }

  override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
    // Process ended touches in touch-down serial order so simultaneous lifts preserve typing order.
    let ordered = touches.sorted { lhs, rhs in
      let lSerial = tracked[ObjectIdentifier(lhs)]?.downSerial ?? .max
      let rSerial = tracked[ObjectIdentifier(rhs)]?.downSerial ?? .max
      return lSerial < rSerial
    }
    for touch in ordered {
      let id = ObjectIdentifier(touch)
      guard let state = tracked.removeValue(forKey: id) else { continue }
      state.holdTimer?.invalidate()
      state.holdTimer = nil
      let point = touch.location(in: self)

      if state.voiceHoldActive {
        voiceHoldTouchID = nil
        onVoiceHoldEnd?(point)
        continue
      }

      if state.cursorActive {
        cursorTouchID = nil
        setTrackpadVisualMode(false, animated: true)
        onSpaceCursorStateChange?(false)
        continue
      }

      if state.alternatesActive {
        if alternatesTouchID == id {
          let chosen = alternatesView.chosenCharacter(at: alternatesView.convert(point, from: self))
          alternatesView.isHidden = true
          alternatesTouchID = nil
          if let chosen { onCharacter?(chosen) }
        }
        continue
      }

      guard !state.committed else { continue }

      if state.boundSpec.kind == .backspace {
        onBackspaceUp?()
        continue
      }

      // Forgiving release bounds (up to 16pt drift for letters); fall back to boundSpec if layout changed.
      let releaseFrame = slots.indices.contains(state.slotIndex)
        ? slots[state.slotIndex].cellFrame
        : CGRect(origin: state.origin, size: CGSize(width: 44, height: 44)).insetBy(dx: -22, dy: -22)
      let inside = releaseFrame.insetBy(dx: -16, dy: -16).contains(point)
      if inside {
        if case .page = state.boundSpec.kind {
          commitEarlierPendingCharacters(before: state.downSerial)
        }
        commitSpec(state.boundSpec)
      }
    }
    if tracked.isEmpty {
      scheduleCalloutDismiss()
    }
    updateDynamicKeyVisuals()
  }

  override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
    for touch in touches {
      let id = ObjectIdentifier(touch)
      guard let state = tracked.removeValue(forKey: id) else { continue }
      state.holdTimer?.invalidate()
      state.holdTimer = nil
      if state.voiceHoldActive {
        voiceHoldTouchID = nil
        onVoiceHoldCancel?()
      }
      if state.cursorActive {
        cursorTouchID = nil
        setTrackpadVisualMode(false, animated: true)
        onSpaceCursorStateChange?(false)
      }
      if state.alternatesActive && alternatesTouchID == id {
        alternatesView.isHidden = true
        alternatesTouchID = nil
      }
      if state.boundSpec.kind == .backspace {
        onBackspaceUp?()
      }
    }
    if tracked.isEmpty { hideCalloutImmediately() }
    updateDynamicKeyVisuals()
  }

  // MARK: - Gesture Activation Helpers
  private func handleSpaceHoldFired(for id: ObjectIdentifier) {
    guard let state = tracked[id], !state.committed else { return }
    state.holdTimer = nil
    if spaceHoldRecording {
      activateVoiceHold(for: id)
    } else {
      activateCursor(for: id)
    }
  }

  private func activateCursor(for id: ObjectIdentifier) {
    guard cursorTouchID == nil, voiceHoldTouchID == nil, let state = tracked[id] else { return }
    state.cursorActive = true
    cursorTouchID = id
    hideCalloutImmediately()
    if alternatesTouchID != nil {
      alternatesView.isHidden = true
      alternatesTouchID = nil
    }
    setTrackpadVisualMode(true, animated: true)
    onSpaceCursorStateChange?(true)
    updateDynamicKeyVisuals()
  }

  private func activateVoiceHold(for id: ObjectIdentifier) {
    guard voiceHoldTouchID == nil, cursorTouchID == nil, let state = tracked[id] else { return }
    // Discard all non-owner tracked touches so a second resting finger cannot
    // type through the overlay and cancel the newly started voice session.
    for otherID in Array(tracked.keys) where otherID != id {
      if let other = tracked.removeValue(forKey: otherID) {
        other.holdTimer?.invalidate()
        other.holdTimer = nil
        if other.boundSpec.kind == .backspace { onBackspaceUp?() }
      }
    }
    if alternatesTouchID != nil {
      alternatesView.isHidden = true
      alternatesTouchID = nil
    }
    state.voiceHoldActive = true
    voiceHoldTouchID = id
    hideCalloutImmediately()
    onVoiceHoldBegin?()
    updateDynamicKeyVisuals()
  }

  private func activateAlternates(for id: ObjectIdentifier) {
    guard voiceHoldTouchID == nil, let state = tracked[id], !state.committed, slots.indices.contains(state.slotIndex) else { return }
    let slot = slots[state.slotIndex]
    let candidates: [String]
    if case .character(let raw) = slot.spec.kind {
      let display = (layoutPage == .alphabetic && language == .english)
        ? (shiftState == .lowercased ? raw.lowercased() : raw.uppercased()) : raw
      candidates = Self.alternates(for: display, chinese: language == .chinese)
    } else {
      candidates = slot.spec.alternates
    }
    guard !candidates.isEmpty else { return }
    // Enforce single owner for the shared alternates popup.
    if let previousID = alternatesTouchID, previousID != id, let previous = tracked[previousID] {
      previous.alternatesActive = false
      previous.committed = true
    }
    alternatesTouchID = id
    state.alternatesActive = true
    hideCalloutImmediately()
    alternatesView.configure(characters: candidates, anchor: slot.frame, in: bounds, traits: traitCollection)
    alternatesView.isHidden = false
    bringSubviewToFront(alternatesView)
  }

  private func showCalloutIfEligible(for slot: KeySlot) {
    calloutDismissTimer?.invalidate()
    calloutDismissTimer = nil
    guard calloutsAllowed, case .character(let raw) = slot.spec.kind else {
      calloutView.isHidden = true
      return
    }
    let display = (layoutPage == .alphabetic && language == .english)
      ? (shiftState == .lowercased ? raw.lowercased() : raw.uppercased()) : raw
    let lower = isLowercaseLetterKey(display)
    calloutView.show(text: display, isLowercase: lower, over: slot.frame, in: bounds, traits: traitCollection)
    bringSubviewToFront(calloutView)
  }

  private func scheduleCalloutDismiss() {
    calloutDismissTimer?.invalidate()
    calloutDismissTimer = nil
    guard !calloutView.isHidden else { return }
    let timer = Timer(timeInterval: Self.calloutDismissDelay, repeats: false) { [weak self] _ in
      MainActor.assumeIsolated {
        guard let self else { return }
        self.calloutDismissTimer = nil
        if self.tracked.isEmpty {
          self.calloutView.isHidden = true
        }
      }
    }
    calloutDismissTimer = timer
    RunLoop.main.add(timer, forMode: .common)
  }

  private func hideCalloutImmediately() {
    calloutDismissTimer?.invalidate()
    calloutDismissTimer = nil
    calloutView.isHidden = true
  }

  private func commitSlot(_ index: Int) {
    guard slots.indices.contains(index) else { return }
    commitSpec(slots[index].spec)
  }

  private func commitSpec(_ spec: KeySpec) {
    switch spec.kind {
    case .character(let raw):
      let text: String
      if layoutPage == .alphabetic && language == .english {
        text = shiftState == .lowercased ? raw.lowercased() : raw.uppercased()
      } else {
        text = raw
      }
      onCharacter?(text)
    case .shift:
      if language == .chinese {
        onShiftTap?()
        return
      }
      let now = ProcessInfo.processInfo.systemUptime
      if now - lastShiftTapUptime < 0.35 {
        lastShiftTapUptime = 0
        onShiftDoubleTap?()
      } else {
        lastShiftTapUptime = now
        onShiftTap?()
      }
    case .page(let next):
      layoutPage = next
      onPageChange?(next)
    case .languageToggle:
      onLanguageToggle?()
    case .space:
      onSpaceTap?()
    case .mic:
      onMicTap?()
    case .primary:
      if primaryEnabled { onPrimaryTap?() }
    case .backspace, .globe, .spacer:
      break
    }
  }

  // MARK: - Accessibility
  private func rebuildAccessibilityElements() {
    var elements: [Any] = []
    a11yElements = slots.enumerated().compactMap { index, slot in
      guard slot.spec.kind != .globe && slot.spec.kind != .spacer else { return nil }
      let element = KeyAccessibilityElement(accessibilityContainer: self, index: index) { [weak self] idx in
        self?.activateAccessibleSlot(idx) ?? false
      }
      element.accessibilityFrameInContainerSpace = slot.frame
      element.accessibilityIdentifier = slot.spec.accessibilityID
      element.accessibilityLabel = slot.spec.accessibilityLabel
      element.accessibilityTraits = [.keyboardKey, .button]
      return element
    }
    elements.append(contentsOf: a11yElements)
    if !globeOverlayButton.isHidden {
      elements.append(globeOverlayButton)
    }
    syncAccessibilityElements()
    accessibilityElements = elements
  }

  private func syncAccessibilityElements() {
    let interactiveSlots = slots.filter { $0.spec.kind != .globe && $0.spec.kind != .spacer }
    guard a11yElements.count == interactiveSlots.count else { return }
    for (element, slot) in zip(a11yElements, interactiveSlots) {
      switch slot.spec.kind {
      case .space:
        element.accessibilityLabel = uiText.text(spaceHoldRecording ? "空格，按住说话" : "空格")
        element.accessibilityTraits = [.keyboardKey, .button]
      case .primary:
        element.accessibilityLabel = uiText.text(primaryTitle.isEmpty ? "换行" : primaryTitle)
        element.accessibilityTraits = primaryEnabled ? [.keyboardKey, .button] : [.keyboardKey, .button, .notEnabled]
      case .shift:
        element.accessibilityLabel = uiText.text(language == .chinese ? "分词" : "切换大小写")
        element.accessibilityTraits = [.keyboardKey, .button]
      default:
        element.accessibilityLabel = slot.spec.accessibilityLabel
        element.accessibilityTraits = [.keyboardKey, .button]
      }
    }
  }

  private func activateAccessibleSlot(_ index: Int) -> Bool {
    guard slots.indices.contains(index) else { return false }
    let kind = slots[index].spec.kind
    if kind == .primary && !primaryEnabled { return false }
    if kind == .backspace {
      onBackspaceDown?()
      onBackspaceUp?()
      return true
    }
    commitSlot(index)
    return true
  }
}

private final class KeyAccessibilityElement: UIAccessibilityElement {
  private let index: Int
  private let handler: @MainActor (Int) -> Bool
  init(accessibilityContainer container: Any, index: Int, handler: @escaping @MainActor (Int) -> Bool) {
    self.index = index
    self.handler = handler
    super.init(accessibilityContainer: container)
  }
  override func accessibilityActivate() -> Bool {
    handler(index)
  }
}

// MARK: - Apple-Style Continuous-Neck Key Callout Popup
@MainActor
private final class KeyCalloutView: UIView {
  private let shapeLayer = CAShapeLayer()
  private let label = UILabel()

  override init(frame: CGRect) {
    super.init(frame: frame)
    backgroundColor = .clear
    isOpaque = false
    clipsToBounds = false

    shapeLayer.shadowColor = UIColor.black.cgColor
    shapeLayer.shadowOpacity = 0.24
    shapeLayer.shadowRadius = 7.0
    shapeLayer.shadowOffset = CGSize(width: 0, height: 3.0)
    layer.addSublayer(shapeLayer)

    label.textAlignment = .center
    label.backgroundColor = .clear
    addSubview(label)
  }

  required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

  func show(text: String, isLowercase: Bool, over keyFrame: CGRect, in container: CGRect, traits: UITraitCollection) {
    let isDark = traits.userInterfaceStyle == .dark
    let bubbleHeight: CGFloat = max(50.0, keyFrame.height + 10.0)
    let neckHeight: CGFloat = 14.0
    let bubbleWidth: CGFloat = max(keyFrame.width + 22.0, 54.0)
    let edgeInset: CGFloat = 3.0

    // Clamp horizontally so outer keys (q / p) remain flush with screen edge without clipping.
    let idealX = keyFrame.midX - bubbleWidth / 2.0
    let maxX = max(edgeInset, container.width - bubbleWidth - edgeInset)
    let clampedX = min(max(edgeInset, idealX), maxX)
    let calloutX = max(min(clampedX, keyFrame.minX), keyFrame.maxX - bubbleWidth)
    let calloutY = keyFrame.minY - bubbleHeight - 4.0
    let totalHeight = keyFrame.maxY - calloutY

    frame = CGRect(x: calloutX, y: calloutY, width: bubbleWidth, height: totalHeight)

    let stemLeft = max(0, keyFrame.minX - calloutX)
    let stemRight = min(bubbleWidth, keyFrame.maxX - calloutX)
    let neckBottom = min(totalHeight - KeyboardStyle.keyCornerRadius - 2.0, bubbleHeight + neckHeight)

    let path = buildContinuousNeckPath(
      width: bubbleWidth,
      height: totalHeight,
      bubbleBottom: bubbleHeight,
      neckBottom: neckBottom,
      stemLeft: stemLeft,
      stemRight: stemRight,
      topRadius: KeyboardStyle.popupCornerRadius,
      bottomRadius: KeyboardStyle.keyCornerRadius
    )

    CATransaction.begin()
    CATransaction.setDisableActions(true)
    shapeLayer.frame = bounds
    shapeLayer.path = path
    shapeLayer.shadowPath = path
    shapeLayer.fillColor = KeyboardStyle.calloutSurface.resolvedColor(with: traits).cgColor
    let borderColor = KeyboardStyle.calloutBorder.resolvedColor(with: traits)
    shapeLayer.strokeColor = borderColor.cgColor
    shapeLayer.lineWidth = borderColor.cgColor.alpha <= 0.001 ? 0.0 : 0.5
    CATransaction.commit()

    label.text = text
    label.textColor = KeyboardStyle.keyText.resolvedColor(with: traits)
    label.font = KeyboardStyle.popupKeyFont(isLowercase: isLowercase, isDark: isDark)
    let opticalOffset: CGFloat = isLowercase ? -2.0 : 0.0
    label.frame = CGRect(x: 0, y: opticalOffset, width: bubbleWidth, height: bubbleHeight)

    isHidden = false
  }

  /// Builds a C1-continuous closed path joining the enlarged upper bubble smoothly into
  /// the pressed keycap stem, automatically flattening the outer side for edge keys.
  private func buildContinuousNeckPath(
    width: CGFloat,
    height: CGFloat,
    bubbleBottom: CGFloat,
    neckBottom: CGFloat,
    stemLeft: CGFloat,
    stemRight: CGFloat,
    topRadius: CGFloat,
    bottomRadius: CGFloat
  ) -> CGPath {
    let leftFlush = stemLeft < 2.0
    let rightFlush = (width - stemRight) < 2.0
    let effStemLeft: CGFloat = leftFlush ? 0.0 : stemLeft
    let effStemRight: CGFloat = rightFlush ? width : stemRight
    let rTop = min(topRadius, width / 2.0, bubbleBottom / 2.0)
    let stemWidth = max(1.0, effStemRight - effStemLeft)
    let rBot = min(bottomRadius, stemWidth / 2.0, max(1.0, (height - neckBottom) / 2.0))
    let curveTopY = max(rTop, bubbleBottom - 6.0)
    let ctrlTopY = bubbleBottom + (neckBottom - bubbleBottom) * 0.35
    let ctrlBotY = bubbleBottom + (neckBottom - bubbleBottom) * 0.65

    let path = CGMutablePath()
    // Top edge
    path.move(to: CGPoint(x: rTop, y: 0))
    path.addLine(to: CGPoint(x: width - rTop, y: 0))
    path.addArc(tangent1End: CGPoint(x: width, y: 0), tangent2End: CGPoint(x: width, y: rTop), radius: rTop)

    // Right edge + neck
    if rightFlush {
      path.addLine(to: CGPoint(x: width, y: height - rBot))
      path.addArc(tangent1End: CGPoint(x: width, y: height), tangent2End: CGPoint(x: width - rBot, y: height), radius: rBot)
    } else {
      path.addLine(to: CGPoint(x: width, y: curveTopY))
      path.addCurve(
        to: CGPoint(x: effStemRight, y: neckBottom),
        control1: CGPoint(x: width, y: ctrlTopY),
        control2: CGPoint(x: effStemRight, y: ctrlBotY)
      )
      path.addLine(to: CGPoint(x: effStemRight, y: height - rBot))
      path.addArc(tangent1End: CGPoint(x: effStemRight, y: height), tangent2End: CGPoint(x: effStemRight - rBot, y: height), radius: rBot)
    }

    // Bottom edge of keycap stem
    path.addLine(to: CGPoint(x: effStemLeft + rBot, y: height))
    path.addArc(tangent1End: CGPoint(x: effStemLeft, y: height), tangent2End: CGPoint(x: effStemLeft, y: height - rBot), radius: rBot)

    // Left edge + neck
    if leftFlush {
      path.addLine(to: CGPoint(x: 0, y: rTop))
    } else {
      path.addLine(to: CGPoint(x: effStemLeft, y: neckBottom))
      path.addCurve(
        to: CGPoint(x: 0, y: curveTopY),
        control1: CGPoint(x: effStemLeft, y: ctrlBotY),
        control2: CGPoint(x: 0, y: ctrlTopY)
      )
      path.addLine(to: CGPoint(x: 0, y: rTop))
    }

    path.addArc(tangent1End: CGPoint(x: 0, y: 0), tangent2End: CGPoint(x: rTop, y: 0), radius: rTop)
    path.closeSubpath()
    return path
  }
}

// MARK: - Long-Press Alternate Characters / Punctuation Strip
@MainActor
private final class KeyAlternatesPopupView: UIView {
  private var characters: [String] = []
  private var labels: [UILabel] = []
  private var selectedIndex: Int = 0
  private var activeTraits: UITraitCollection = .current
  private let itemWidth: CGFloat = 34
  private let itemHeight: CGFloat = 44

  override init(frame: CGRect) {
    super.init(frame: frame)
    layer.cornerRadius = KeyboardStyle.popupCornerRadius
    layer.cornerCurve = .continuous
    layer.shadowColor = UIColor.black.cgColor
    layer.shadowOpacity = 0.26
    layer.shadowRadius = 8
    layer.shadowOffset = CGSize(width: 0, height: 4)
  }
  required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

  func configure(characters: [String], anchor: CGRect, in container: CGRect, traits: UITraitCollection) {
    self.characters = characters
    self.activeTraits = traits
    labels.forEach { $0.removeFromSuperview() }
    labels.removeAll()
    selectedIndex = 0
    backgroundColor = KeyboardStyle.calloutSurface.resolvedColor(with: traits)
    let borderColor = KeyboardStyle.calloutBorder.resolvedColor(with: traits)
    layer.borderColor = borderColor.cgColor
    layer.borderWidth = borderColor.cgColor.alpha <= 0.001 ? 0 : 0.5

    let padding: CGFloat = 4
    let width = CGFloat(characters.count) * itemWidth + padding * 2
    let height = itemHeight + padding * 2
    let x = min(max(4, anchor.midX - width / 2), max(4, container.width - width - 4))
    let y = anchor.minY - height - 8
    frame = CGRect(x: x, y: y, width: width, height: height)

    for (index, ch) in characters.enumerated() {
      let lbl = UILabel(frame: CGRect(x: padding + CGFloat(index) * itemWidth, y: padding, width: itemWidth, height: itemHeight))
      lbl.text = ch
      lbl.textAlignment = .center
      lbl.font = KeyboardStyle.capitalKeyFont
      lbl.layer.cornerRadius = 8
      lbl.layer.cornerCurve = .continuous
      lbl.clipsToBounds = true
      addSubview(lbl)
      labels.append(lbl)
    }
    updateHighlight()
  }

  @discardableResult
  func select(at point: CGPoint) -> Int {
    guard !characters.isEmpty else { return 0 }
    let clampedX = min(max(0, point.x - 4), CGFloat(characters.count) * itemWidth - 1)
    let index = min(characters.count - 1, max(0, Int(clampedX / itemWidth)))
    if index != selectedIndex {
      selectedIndex = index
      updateHighlight()
    }
    return selectedIndex
  }

  func chosenCharacter(at point: CGPoint) -> String? {
    guard !characters.isEmpty else { return nil }
    let idx = select(at: point)
    return characters.indices.contains(idx) ? characters[idx] : characters.first
  }

  private func updateHighlight() {
    let highlight = KeyboardStyle.longPressActive.resolvedColor(with: activeTraits)
    let normalText = KeyboardStyle.keyText.resolvedColor(with: activeTraits)
    for (index, lbl) in labels.enumerated() {
      let selected = index == selectedIndex
      lbl.backgroundColor = selected ? highlight : .clear
      lbl.textColor = selected ? .white : normalText
    }
  }
}
