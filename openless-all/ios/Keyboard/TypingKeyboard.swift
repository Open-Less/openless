import CoreText
import OpenLessShared
import UIKit

/// Native UIKit keyboard canvas eliminating SwiftUI hosting overhead in the
/// extension hot path (~15-20 MB RAM savings under Jetsam), with multi-touch
/// key rollover, nearest-key edge forgiveness, floating callouts, long-press
/// alternate popups, cursor trackpad, and integrated Spacebar + Mic entry.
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
    case space
    case mic
    case primary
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
  var micState: MicVisualState = .idle {
    didSet { if oldValue != micState { updateDynamicKeyVisuals() } }
  }
  var calloutsAllowed: Bool = true

  // MARK: - Internal Models
  private struct KeySlot {
    let spec: KeySpec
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

  private var rows: [[KeySpec]] = []
  private var slots: [KeySlot] = []
  private var keyContainer = UIView()
  private var spaceMicDivider = CALayer()
  private var tracked: [ObjectIdentifier: TrackedTouch] = [:]
  private var touchSerial: UInt64 = 0
  private var lastShiftTapUptime: TimeInterval = 0
  private var calloutView = KeyCalloutView()
  private var alternatesView = KeyAlternatesPopupView()
  private var voiceHoldTouchID: ObjectIdentifier?
  private var cursorTouchID: ObjectIdentifier?
  private var alternatesTouchID: ObjectIdentifier?
  private var cachedBoundsSize: CGSize = .zero
  private var a11yElements: [UIAccessibilityElement] = []

  private var uiText: InterfaceLocalizer { InterfaceLocalizer(language: interfaceLanguage) }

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

    spaceMicDivider.isHidden = true
    keyContainer.layer.addSublayer(spaceMicDivider)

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
    calloutView.isHidden = true
    alternatesView.isHidden = true
    updateDynamicKeyVisuals()
  }

  // MARK: - Layout Definition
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
      let r1 = ["q","w","e","r","t","y","u","i","o","p"].map { makeLetter($0, upper: upper) }
      let r2 = ["a","s","d","f","g","h","j","k","l"].map { makeLetter($0, upper: upper) }
      let r3Letters = ["z","x","c","v","b","n","m"].map { makeLetter($0, upper: upper) }
      let shift = KeySpec(kind: .shift, title: "", symbol: shiftSymbolName(), weight: 1.32,
        alternates: [], accessibilityID: "keyboardShift", accessibilityLabel: uiText.text("切换大小写"))
      let backspace = KeySpec(kind: .backspace, title: "", symbol: "delete.left", weight: 1.32,
        alternates: [], accessibilityID: "keyboardBackspace", accessibilityLabel: uiText.text("删除"))
      let r3 = [shift] + r3Letters + [backspace]
      let r4 = buildBottomRow(leftPage: .numeric, leftTitle: "123", leftID: "keyboardNumbers", leftLabel: uiText.text("数字与标点"))
      return [r1, r2, r3, r4]

    case .numeric:
      let r1 = ["1","2","3","4","5","6","7","8","9","0"].map { makeChar($0) }
      let r2Chars = language == .chinese
        ? ["-","/","：","；","（","）","￥","@","“","”"]
        : ["-","/",":",";","(",")","$","&","@","\""]
      let r2 = r2Chars.map { makeChar($0) }
      let symToggle = KeySpec(kind: .page(.symbolic), title: "#+=", symbol: nil, weight: 1.38,
        alternates: [], accessibilityID: "keyboardSymbols", accessibilityLabel: uiText.text("更多符号"))
      let r3Chars = language == .chinese
        ? ["。","，","、","？","！","."]
        : [".",",","?","!","'"]
      let r3Weight: CGFloat = language == .chinese ? 1.18 : 1.42
      let r3Mid = r3Chars.map { makeChar($0, weight: r3Weight) }
      let backspace = KeySpec(kind: .backspace, title: "", symbol: "delete.left", weight: 1.38,
        alternates: [], accessibilityID: "keyboardBackspace", accessibilityLabel: uiText.text("删除"))
      let r3 = [symToggle] + r3Mid + [backspace]
      let r4 = buildBottomRow(leftPage: .alphabetic, leftTitle: language == .chinese ? "拼音" : "ABC",
        leftID: "keyboardLetters", leftLabel: uiText.text("字母"))
      return [r1, r2, r3, r4]

    case .symbolic:
      let r1Chars = language == .chinese
        ? ["【","】","｛","｝","#","%","^","*","+","="]
        : ["[","]","{","}","#","%","^","*","+","="]
      let r1 = r1Chars.map { makeChar($0) }
      let r2Chars = language == .chinese
        ? ["_","—","\\","|","~","《","》","€","£","·"]
        : ["_","\\","|","~","<",">","€","£","¥","•"]
      let r2 = r2Chars.map { makeChar($0) }
      let numToggle = KeySpec(kind: .page(.numeric), title: "123", symbol: nil, weight: 1.38,
        alternates: [], accessibilityID: "keyboardNumbers", accessibilityLabel: uiText.text("数字与标点"))
      let r3Chars = language == .chinese
        ? ["。","，","、","？","！","……"]
        : [".",",","?","!","'"]
      let r3Weight: CGFloat = language == .chinese ? 1.18 : 1.42
      let r3Mid = r3Chars.map { makeChar($0, weight: r3Weight) }
      let backspace = KeySpec(kind: .backspace, title: "", symbol: "delete.left", weight: 1.38,
        alternates: [], accessibilityID: "keyboardBackspace", accessibilityLabel: uiText.text("删除"))
      let r3 = [numToggle] + r3Mid + [backspace]
      let r4 = buildBottomRow(leftPage: .alphabetic, leftTitle: language == .chinese ? "拼音" : "ABC",
        leftID: "keyboardLetters", leftLabel: uiText.text("字母"))
      return [r1, r2, r3, r4]
    }
  }

  private func buildBottomRow(leftPage: LayoutPage, leftTitle: String, leftID: String, leftLabel: String) -> [KeySpec] {
    let pageKey = KeySpec(kind: .page(leftPage), title: leftTitle, symbol: nil, weight: 1.20,
      alternates: [], accessibilityID: leftID, accessibilityLabel: leftLabel)
    let langKey = KeySpec(kind: .languageToggle, title: language == .chinese ? "中" : "EN",
      symbol: nil, weight: 1.20, alternates: [],
      accessibilityID: "keyboardLanguageToggle", accessibilityLabel: uiText.text("切换中英文"))
    let spaceTitle = language == .chinese ? "空格" : "space"
    let spaceKey = KeySpec(kind: .space, title: spaceTitle, symbol: nil, weight: 3.70,
      alternates: [], accessibilityID: "keyboardSpace",
      accessibilityLabel: uiText.text(spaceHoldRecording ? "空格，按住说话" : "空格"))
    let micKey = KeySpec(kind: .mic, title: "", symbol: "mic.fill", weight: 1.45,
      alternates: [], accessibilityID: "keyboardMic", accessibilityLabel: uiText.text("语音输入"))
    let returnKey = KeySpec(kind: .primary, title: primaryTitle, symbol: primarySymbol, weight: 2.45,
      alternates: [], accessibilityID: "keyboardReturn", accessibilityLabel: uiText.text(primaryTitle))
    return [pageKey, langKey, spaceKey, micKey, returnKey]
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
      "？": ["？","?","¿"], "！": ["！","!","¡"],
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
    spaceMicDivider.isHidden = true
    guard bounds.width > 1, bounds.height > 1, !rows.isEmpty else { return }

    let compact = bounds.height < 180
    let horizontalGap: CGFloat = bounds.width < 350 ? 4.5 : 5.5
    let verticalGap: CGFloat = compact ? 5.5 : 8.5
    let topInset: CGFloat = 2
    let bottomInset: CGFloat = 2
    let rowCount = CGFloat(rows.count)
    let rowHeight = max(30, (bounds.height - topInset - bottomInset - verticalGap * (rowCount - 1)) / rowCount)
    let scale = traitCollection.displayScale > 0 ? traitCollection.displayScale : 3.0
    let radius: CGFloat = compact ? 5 : 6.5

    var spaceFrame: CGRect?
    var micFrame: CGRect?

    for (rowIndex, row) in rows.enumerated() {
      let y = topInset + CGFloat(rowIndex) * (rowHeight + verticalGap)
      let rowInset: CGFloat = (layoutPage == .alphabetic && rowIndex == 1) ? bounds.width * 0.048 : 1.5
      let availableWidth = max(1, bounds.width - rowInset * 2)
      let isBottom = rowIndex == rows.count - 1

      // Gap between space and mic is 0 so they form one cohesive dual-zone Spacebar+Mic capsule!
      var gapTotal: CGFloat = 0
      for idx in 0..<max(0, row.count - 1) {
        let joined = isBottom && row[idx].kind == .space && row[idx + 1].kind == .mic
        gapTotal += joined ? 0 : horizontalGap
      }
      let totalWeight = row.reduce(CGFloat(0)) { $0 + $1.weight }
      let usableWidth = max(1, availableWidth - gapTotal)

      var x = rowInset
      for (colIndex, spec) in row.enumerated() {
        var width = usableWidth * (spec.weight / max(0.01, totalWeight))
        if spec.kind == .mic { width = max(44, width) }
        if colIndex == row.count - 1 {
          width = max(24, (bounds.width - rowInset) - x)
        }
        let frame = CGRect(x: x, y: y, width: width, height: rowHeight)
        if spec.kind == .space { spaceFrame = frame }
        if spec.kind == .mic { micFrame = frame }

        let shadow = CALayer()
        shadow.frame = frame.offsetBy(dx: 0, dy: 1)
        shadow.cornerRadius = radius
        shadow.cornerCurve = .continuous
        if spec.kind == .space {
          shadow.maskedCorners = [.layerMinXMinYCorner, .layerMinXMaxYCorner]
        } else if spec.kind == .mic {
          shadow.maskedCorners = [.layerMaxXMinYCorner, .layerMaxXMaxYCorner]
        }
        keyContainer.layer.addSublayer(shadow)

        let bg = CALayer()
        bg.frame = frame
        bg.cornerRadius = radius
        bg.cornerCurve = .continuous
        if spec.kind == .space {
          bg.maskedCorners = [.layerMinXMinYCorner, .layerMinXMaxYCorner]
        } else if spec.kind == .mic {
          bg.maskedCorners = [.layerMaxXMinYCorner, .layerMaxXMaxYCorner]
        }
        keyContainer.layer.addSublayer(bg)

        let label = CATextLayer()
        label.contentsScale = scale
        label.alignmentMode = .center
        label.truncationMode = .end
        let fontSize = fontSize(for: spec.kind, compact: compact)
        let fontWeight = fontWeight(for: spec.kind)
        let uiFont = UIFont.systemFont(ofSize: fontSize, weight: fontWeight)
        label.font = uiFont as CTFont
        label.fontSize = fontSize
        let lineHeight = uiFont.lineHeight
        label.frame = CGRect(x: 2, y: (frame.height - lineHeight) / 2, width: max(0, frame.width - 4), height: lineHeight + 2)
        bg.addSublayer(label)

        var imageView: UIImageView?
        if spec.symbol != nil || spec.kind == .primary || spec.kind == .mic || spec.kind == .shift || spec.kind == .backspace {
          let iv = UIImageView()
          iv.contentMode = .center
          iv.frame = frame
          iv.isUserInteractionEnabled = false
          keyContainer.addSubview(iv)
          imageView = iv
        }

        slots.append(KeySlot(spec: spec, frame: frame, layer: bg, shadowLayer: shadow, labelLayer: label, imageView: imageView))

        let joinedNext = isBottom && colIndex + 1 < row.count && spec.kind == .space && row[colIndex + 1].kind == .mic
        x += width + (joinedNext ? 0 : horizontalGap)
      }
    }

    if let sf = spaceFrame, let mf = micFrame {
      spaceMicDivider.isHidden = false
      spaceMicDivider.frame = CGRect(x: sf.maxX - 0.5, y: sf.minY + 8, width: 1, height: max(4, sf.height - 16))
      keyContainer.layer.addSublayer(spaceMicDivider)
      _ = mf
    }

    rebuildAccessibilityElements()
  }

  private func fontSize(for kind: KeyKind, compact: Bool) -> CGFloat {
    switch kind {
    case .character: return compact ? 19 : 22
    case .languageToggle: return compact ? 15 : 17
    case .space: return compact ? 13 : 14
    case .primary: return compact ? 14 : 16
    default: return compact ? 14 : 15
    }
  }

  private func fontWeight(for kind: KeyKind) -> UIFont.Weight {
    switch kind {
    case .character: return .regular
    case .primary, .languageToggle: return .medium
    default: return .regular
    }
  }

  private func updateDynamicKeyVisuals() {
    CATransaction.begin()
    CATransaction.setDisableActions(true)

    let pressedIndices = Set(tracked.values.map(\.slotIndex))
    let resolvedKey = KeyboardStyle.key.resolvedColor(with: traitCollection)
    let resolvedKeyHL = KeyboardStyle.keyHighlighted.resolvedColor(with: traitCollection)
    let resolvedAux = KeyboardStyle.auxiliary.resolvedColor(with: traitCollection)
    let resolvedAuxHL = KeyboardStyle.auxiliaryHighlighted.resolvedColor(with: traitCollection)
    let resolvedShadow = KeyboardStyle.keyShadow.resolvedColor(with: traitCollection)
    let resolvedAccent = KeyboardStyle.accent.resolvedColor(with: traitCollection)
    let resolvedLabel = UIColor.label.resolvedColor(with: traitCollection)
    let resolvedSecondary = UIColor.secondaryLabel.resolvedColor(with: traitCollection)
    let resolvedMicIdle = KeyboardStyle.micSurface.resolvedColor(with: traitCollection)
    spaceMicDivider.backgroundColor = KeyboardStyle.micDivider.resolvedColor(with: traitCollection).cgColor

    let isDraggingCursor = cursorTouchID != nil

    for (index, slot) in slots.enumerated() {
      let pressed = pressedIndices.contains(index)
      slot.shadowLayer.backgroundColor = resolvedShadow.cgColor

      switch slot.spec.kind {
      case .character(let text):
        let display: String
        if layoutPage == .alphabetic && language == .english {
          display = shiftState == .lowercased ? text.lowercased() : text.uppercased()
        } else {
          display = text
        }
        slot.layer.backgroundColor = (pressed ? resolvedKeyHL : resolvedKey).cgColor
        slot.labelLayer.string = display
        slot.labelLayer.foregroundColor = resolvedLabel.cgColor
        slot.imageView?.isHidden = true

      case .shift:
        let active = shiftState != .lowercased
        let bg = pressed ? resolvedAuxHL : (active ? resolvedKey : resolvedAux)
        slot.layer.backgroundColor = bg.cgColor
        slot.labelLayer.string = nil
        if let iv = slot.imageView {
          iv.isHidden = false
          iv.image = UIImage(systemName: shiftSymbolName(),
            withConfiguration: UIImage.SymbolConfiguration(pointSize: 17, weight: .medium))
          iv.tintColor = resolvedLabel
        }

      case .backspace:
        slot.layer.backgroundColor = (pressed ? resolvedAuxHL : resolvedAux).cgColor
        slot.labelLayer.string = nil
        if let iv = slot.imageView {
          iv.isHidden = false
          iv.image = UIImage(systemName: pressed ? "delete.left.fill" : "delete.left",
            withConfiguration: UIImage.SymbolConfiguration(pointSize: 17, weight: .regular))
          iv.tintColor = resolvedLabel
        }

      case .page, .languageToggle:
        slot.layer.backgroundColor = (pressed ? resolvedAuxHL : resolvedAux).cgColor
        slot.labelLayer.string = slot.spec.title
        slot.labelLayer.foregroundColor = resolvedLabel.cgColor
        slot.imageView?.isHidden = true

      case .space:
        slot.layer.backgroundColor = (pressed || isDraggingCursor ? resolvedKeyHL : resolvedKey).cgColor
        if isDraggingCursor {
          slot.labelLayer.string = uiText.text("移动光标")
          slot.labelLayer.foregroundColor = resolvedAccent.cgColor
        } else {
          slot.labelLayer.string = spaceHoldRecording
            ? uiText.text("按住说话")
            : (language == .chinese ? uiText.text("空格") : "space")
          slot.labelLayer.foregroundColor = resolvedSecondary.cgColor
        }
        slot.imageView?.isHidden = true

      case .mic:
        let bg: UIColor
        let tint: UIColor
        let symbol: String
        switch micState {
        case .idle:
          bg = pressed ? resolvedKeyHL : resolvedMicIdle
          tint = resolvedAccent
          symbol = "mic.fill"
        case .preparing:
          bg = resolvedAccent.withAlphaComponent(0.24)
          tint = resolvedAccent
          symbol = "waveform"
        case .recording:
          bg = KeyboardStyle.micRecording
          tint = .white
          symbol = "stop.fill"
        case .processing:
          bg = resolvedAux
          tint = resolvedSecondary
          symbol = "ellipsis"
        }
        slot.layer.backgroundColor = bg.cgColor
        slot.labelLayer.string = nil
        if let iv = slot.imageView {
          iv.isHidden = false
          iv.image = UIImage(systemName: symbol,
            withConfiguration: UIImage.SymbolConfiguration(pointSize: 16, weight: .semibold))
          iv.tintColor = tint
        }

      case .primary:
        let prominent = primaryIsProminent && primaryEnabled
        let bg: UIColor
        if prominent {
          bg = pressed ? resolvedAccent.withAlphaComponent(0.72) : resolvedAccent
        } else {
          bg = pressed ? resolvedAuxHL : resolvedAux
        }
        slot.layer.backgroundColor = bg.cgColor
        slot.layer.opacity = primaryEnabled ? 1 : 0.42
        let fg: UIColor = prominent ? .white : resolvedLabel
        if let symbol = primarySymbol, primaryTitle.isEmpty {
          slot.labelLayer.string = nil
          slot.imageView?.isHidden = false
          slot.imageView?.image = UIImage(systemName: symbol,
            withConfiguration: UIImage.SymbolConfiguration(pointSize: 17, weight: .semibold))
          slot.imageView?.tintColor = fg
        } else {
          slot.labelLayer.string = uiText.text(primaryTitle)
          slot.labelLayer.foregroundColor = fg.cgColor
          slot.imageView?.isHidden = true
        }
      }
    }

    CATransaction.commit()
    syncAccessibilityElements()
  }

  // MARK: - Nearest-Key Hit Testing (Sloppy-Typing Forgiveness)
  private func slotIndex(at point: CGPoint) -> Int? {
    // 1. Direct hit inside key frame
    for (index, slot) in slots.enumerated() where slot.frame.contains(point) {
      return index
    }
    // 2. Nearest key within generous 12pt sloppy-typing gutter
    var bestIndex: Int?
    var bestDistance: CGFloat = 12 * 12
    for (index, slot) in slots.enumerated() {
      let dx = max(0, max(slot.frame.minX - point.x, point.x - slot.frame.maxX))
      let dy = max(0, max(slot.frame.minY - point.y, point.y - slot.frame.maxY))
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
    // Do not accept new canvas typing touches while a voice hold owns the canvas.
    guard voiceHoldTouchID == nil else { return }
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
      case .shift, .backspace, .mic:
        break
      }

      let state = TrackedTouch(slotIndex: index, spec: slot.spec, downSerial: serial, origin: point)
      tracked[id] = state

      switch slot.spec.kind {
      case .character(let raw):
        onKeyFeedback?(slot.spec.kind)
        showCalloutIfEligible(for: slot)
        if !slot.spec.alternates.isEmpty {
          state.holdTimer = Timer.scheduledTimer(withTimeInterval: 0.36, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.activateAlternates(for: id) }
          }
          if let timer = state.holdTimer { RunLoop.main.add(timer, forMode: .common) }
        }
        _ = raw

      case .backspace:
        onBackspaceDown?()

      case .shift, .page, .languageToggle, .primary:
        onKeyFeedback?(slot.spec.kind)

      case .space:
        onKeyFeedback?(.space)
        let delay: TimeInterval = spaceHoldRecording ? 0.28 : 0.32
        state.holdTimer = Timer.scheduledTimer(withTimeInterval: delay, repeats: false) { [weak self] _ in
          MainActor.assumeIsolated { self?.handleSpaceHoldFired(for: id) }
        }
        if let timer = state.holdTimer { RunLoop.main.add(timer, forMode: .common) }

      case .mic:
        onKeyFeedback?(.mic)
        if micState == .idle {
          state.holdTimer = Timer.scheduledTimer(withTimeInterval: 0.28, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.activateVoiceHold(for: id) }
          }
          if let timer = state.holdTimer { RunLoop.main.add(timer, forMode: .common) }
        }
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

      // Quick upward slide from mic immediately activates voice hold without waiting!
      if currentKind == .mic && micState == .idle && (state.origin.y - point.y) > 18 {
        state.holdTimer?.invalidate()
        state.holdTimer = nil
        activateVoiceHold(for: id)
        onVoiceHoldMove?(point)
        continue
      }

      // Horizontal slide on spacebar when spaceHold == .cursor enters cursor mode early!
      if currentKind == .space && !spaceHoldRecording && abs(point.x - state.origin.x) > 14 {
        state.holdTimer?.invalidate()
        state.holdTimer = nil
        activateCursor(for: id)
        continue
      }

      // Slide-over correction for character keys (native iOS finger slide between adjacent letters)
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

      calloutView.isHidden = true
      guard !state.committed else { continue }

      if state.boundSpec.kind == .backspace {
        onBackspaceUp?()
        continue
      }

      // Forgiving release bounds (up to 16pt drift for letters); fall back to boundSpec if layout changed.
      let releaseFrame = slots.indices.contains(state.slotIndex) ? slots[state.slotIndex].frame : CGRect(origin: state.origin, size: CGSize(width: 44, height: 44)).insetBy(dx: -22, dy: -22)
      let inside = releaseFrame.insetBy(dx: -16, dy: -16).contains(point)
      if inside {
        if case .page = state.boundSpec.kind {
          commitEarlierPendingCharacters(before: state.downSerial)
        }
        commitSpec(state.boundSpec)
      }
    }
    if tracked.isEmpty { calloutView.isHidden = true }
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
    if tracked.isEmpty { calloutView.isHidden = true }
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
    calloutView.isHidden = true
    onVoiceHoldBegin?()
    updateDynamicKeyVisuals()
  }

  private func activateAlternates(for id: ObjectIdentifier) {
    guard voiceHoldTouchID == nil, let state = tracked[id], !state.committed, slots.indices.contains(state.slotIndex) else { return }
    let slot = slots[state.slotIndex]
    guard !slot.spec.alternates.isEmpty else { return }
    // Enforce single owner for the shared alternates popup.
    if let previousID = alternatesTouchID, previousID != id, let previous = tracked[previousID] {
      previous.alternatesActive = false
      previous.committed = true
    }
    alternatesTouchID = id
    state.alternatesActive = true
    calloutView.isHidden = true
    alternatesView.configure(characters: slot.spec.alternates, anchor: slot.frame, in: bounds)
    alternatesView.isHidden = false
    bringSubviewToFront(alternatesView)
  }

  private func showCalloutIfEligible(for slot: KeySlot) {
    guard calloutsAllowed, case .character(let raw) = slot.spec.kind else {
      calloutView.isHidden = true
      return
    }
    let display = (layoutPage == .alphabetic && language == .english)
      ? (shiftState == .lowercased ? raw.lowercased() : raw.uppercased()) : raw
    calloutView.show(text: display, over: slot.frame, in: bounds)
    bringSubviewToFront(calloutView)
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
    case .backspace:
      break
    }
  }

  // MARK: - Accessibility
  private func rebuildAccessibilityElements() {
    a11yElements = slots.enumerated().map { index, slot in
      let element = KeyAccessibilityElement(accessibilityContainer: self, index: index) { [weak self] idx in
        self?.activateAccessibleSlot(idx) ?? false
      }
      element.accessibilityFrameInContainerSpace = slot.frame
      element.accessibilityIdentifier = slot.spec.accessibilityID
      element.accessibilityLabel = slot.spec.accessibilityLabel
      element.accessibilityTraits = [.keyboardKey, .button]
      return element
    }
    syncAccessibilityElements()
    accessibilityElements = a11yElements
  }

  private func syncAccessibilityElements() {
    guard a11yElements.count == slots.count else { return }
    for (index, slot) in slots.enumerated() {
      let element = a11yElements[index]
      switch slot.spec.kind {
      case .space:
        element.accessibilityLabel = uiText.text(spaceHoldRecording ? "空格，按住说话" : "空格")
        element.accessibilityTraits = [.keyboardKey, .button]
      case .primary:
        element.accessibilityLabel = uiText.text(primaryTitle.isEmpty ? "换行" : primaryTitle)
        element.accessibilityTraits = primaryEnabled ? [.keyboardKey, .button] : [.keyboardKey, .button, .notEnabled]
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

// MARK: - Floating Keycap Callout Popup
@MainActor
private final class KeyCalloutView: UIView {
  private let label = UILabel()
  override init(frame: CGRect) {
    super.init(frame: frame)
    layer.cornerRadius = 10
    layer.cornerCurve = .continuous
    layer.shadowColor = UIColor.black.cgColor
    layer.shadowOpacity = 0.22
    layer.shadowRadius = 6
    layer.shadowOffset = CGSize(width: 0, height: 3)
    label.font = .systemFont(ofSize: 30, weight: .regular)
    label.textAlignment = .center
    addSubview(label)
  }
  required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }
  func show(text: String, over keyFrame: CGRect, in container: CGRect) {
    backgroundColor = KeyboardStyle.calloutSurface
    label.textColor = .label
    label.text = text
    let width = max(50, keyFrame.width + 18)
    let height: CGFloat = 54
    let x = min(max(4, keyFrame.midX - width / 2), container.width - width - 4)
    let y = keyFrame.minY - height - 6
    frame = CGRect(x: x, y: y, width: width, height: height)
    label.frame = bounds
    isHidden = false
  }
}

// MARK: - Long-Press Alternate Characters / Punctuation Strip
@MainActor
private final class KeyAlternatesPopupView: UIView {
  private var characters: [String] = []
  private var labels: [UILabel] = []
  private var selectedIndex: Int = 0
  private let itemWidth: CGFloat = 34
  private let itemHeight: CGFloat = 44

  override init(frame: CGRect) {
    super.init(frame: frame)
    layer.cornerRadius = 10
    layer.cornerCurve = .continuous
    layer.shadowColor = UIColor.black.cgColor
    layer.shadowOpacity = 0.26
    layer.shadowRadius = 8
    layer.shadowOffset = CGSize(width: 0, height: 4)
  }
  required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

  func configure(characters: [String], anchor: CGRect, in container: CGRect) {
    self.characters = characters
    labels.forEach { $0.removeFromSuperview() }
    labels.removeAll()
    selectedIndex = 0
    backgroundColor = KeyboardStyle.calloutSurface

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
      lbl.font = .systemFont(ofSize: 21, weight: .regular)
      lbl.layer.cornerRadius = 7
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
    for (index, lbl) in labels.enumerated() {
      let selected = index == selectedIndex
      lbl.backgroundColor = selected ? KeyboardStyle.accent : .clear
      lbl.textColor = selected ? .white : .label
    }
  }
}
