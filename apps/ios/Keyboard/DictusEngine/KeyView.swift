// Ported from getdictus/dictus-ios (MIT License):
// DictusKeyboard/Vendored/Views/KeyView.swift
import OpenLessShared
import UIKit

@MainActor
final class DictusKeyView: UIView {
  private var key: KeyDefinition
  private let theme: DictusTheme
  private var page: KeyboardPage
  private var returnKey: ReturnKeyAppearance
  private var voiceRecording: Bool
  private let localizer: InterfaceLocalizer
  private var isShowingStreamingText = false
  private var lastCapInsets: UIEdgeInsets?

  var contentView: UIView!
  private var label: UILabel = UILabel()
  private var alternateLabel: UILabel?
  private var labelCenterYConstraint: NSLayoutConstraint?
  private var fontSize: CGFloat = 0.0
  private var altFontSize: CGFloat = 0.0
  private let isPad: Bool
  private let compact: Bool

  var swipeLayoutConstraint: NSLayoutConstraint?
  var imageView: UIImageView?
  private var lastShadowFrame: CGRect = .zero

  static let returnActionColor = UIColor.systemBlue
  private static let offGlyphAlpha: CGFloat = 0.25

  var isSwipeKey: Bool {
    if case let .input(_, alt) = key.type, alt != nil { return true }
    return false
  }

  var active: Bool = false {
    didSet {
      if let contentView {
        let regularColor = backgroundColor(for: key, page: page)
        let activeColor: UIColor
        if case .voiceMic = key.type {
          activeColor = regularColor.withAlphaComponent(0.75)
        } else if DictusOSVersion.isIOS26OrNewer {
          activeColor = theme.colors.pressedKey
        } else {
          activeColor = key.type.isSpecialKeyStyle ? theme.colors.regularKey : theme.colors.specialKey
        }
        contentView.backgroundColor = active ? activeColor : regularColor
      }
      if !active { percentageAlternative = 0.0 }
    }
  }

  var percentageAlternative: CGFloat = 0.0 {
    didSet {
      let minValue = theme.altLabelTopAnchorConstant
      let maxValue = frame.height / 6.5
      swipeLayoutConstraint?.constant = minValue + (maxValue * percentageAlternative)
      if isSwipeKey {
        let delta = fontSize - theme.modifierKeyFontSize
        if let alternateLabel {
          alternateLabel.textColor = UIColor.dictusInterpolate(
            from: theme.colors.inactiveText,
            to: theme.colors.text,
            with: percentageAlternative
          )
          alternateLabel.font = alternateLabel.font.withSize(altFontSize + delta * percentageAlternative)
        }
        label.textColor = UIColor.dictusInterpolate(
          from: theme.colors.text,
          to: .clear,
          with: percentageAlternative
        )
        label.font = label.font.withSize(fontSize - delta * percentageAlternative)
      }
    }
  }

  init(
    page: KeyboardPage,
    key: KeyDefinition,
    theme: DictusTheme,
    traits: UITraitCollection,
    returnKey: ReturnKeyAppearance = .standard,
    voiceRecording: Bool = false,
    spacebarStreamingText: String? = nil,
    localizer: InterfaceLocalizer = InterfaceLocalizer(language: .system),
    capInsets: UIEdgeInsets? = nil
  ) {
    self.page = page
    self.key = key
    self.theme = theme
    self.returnKey = returnKey
    self.voiceRecording = voiceRecording
    self.localizer = localizer
    self.lastCapInsets = capInsets
    isPad = traits.userInterfaceIdiom == .pad && traits.horizontalSizeClass == .regular
    compact = traits.verticalSizeClass == .compact

    super.init(frame: .zero)
    backgroundColor = UIColor(white: 0.001, alpha: 0.001)
    setupContentView(key, page, traits, theme)
    if let spacebarStreamingText, !spacebarStreamingText.isEmpty {
      applySpacebarStreamingText(spacebarStreamingText, animated: false)
    }

    layer.shadowColor = theme.colors.keyShadow.cgColor
    layer.shadowOffset = CGSize(width: 0, height: 1)
    layer.shadowOpacity = theme.colors.keyShadow == .clear ? 0.0 : 1.0
    layer.shadowRadius = 0.0

    contentView.dictusFill(
      superview: self,
      margins: capInsets ?? UIEdgeInsets(
        top: theme.keyVerticalMargin,
        left: theme.keyHorizontalMargin,
        bottom: theme.keyVerticalMargin,
        right: theme.keyHorizontalMargin
      )
    )
    contentView.clipsToBounds = false
    contentView.backgroundColor = backgroundColor(for: key, page: page)
  }

  required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

  private func labelYOffset(on page: KeyboardPage) -> CGFloat {
    guard case .normal = page, key.type.isInputKey, !key.type.isDigit else { return 0.0 }
    return -2.0
  }

  private func configureKeyLabel(_ label: UILabel, page: KeyboardPage, text: String) {
    label.textColor = theme.colors.text
    label.numberOfLines = 0
    label.minimumScaleFactor = 0.1
    label.textAlignment = .center
    label.backgroundColor = .clear
    label.clipsToBounds = false
    label.translatesAutoresizingMaskIntoConstraints = false
    label.lineBreakMode = .byWordWrapping
    label.setContentHuggingPriority(.defaultLow, for: .horizontal)
    label.setContentHuggingPriority(.defaultLow, for: .vertical)
    label.adjustsFontSizeToFitWidth = false
    label.text = text

    if case .input = key.type {
      switch page {
      case .shifted, .capslock, .symbols1, .symbols2:
        label.font = theme.capitalKeyFont
      case .normal:
        label.font = key.type.isDigit ? theme.capitalKeyFont : theme.lowerKeyFont
      }
    } else {
      label.numberOfLines = text.count > 6 ? 2 : 1
      label.lineBreakMode = .byTruncatingTail
      label.font = theme.capitalKeyFont.withSize(theme.modifierKeyFontSize)
      label.adjustsFontSizeToFitWidth = true
      label.sizeToFit()
    }
    fontSize = label.font.pointSize
  }

  private func configureAltKeyLabel(_ alternateLabel: UILabel) {
    alternateLabel.textColor = theme.colors.inactiveText
    alternateLabel.adjustsFontSizeToFitWidth = false
    alternateLabel.numberOfLines = 0
    alternateLabel.textAlignment = .center
    alternateLabel.backgroundColor = .clear
    alternateLabel.clipsToBounds = false
    alternateLabel.translatesAutoresizingMaskIntoConstraints = false
    alternateLabel.font = theme.altKeyFont
    altFontSize = alternateLabel.font.pointSize
  }

  private func input(string: String, alt: String?, page: KeyboardPage) {
    let container = UIView(frame: .zero)
    container.translatesAutoresizingMaskIntoConstraints = false
    container.backgroundColor = .clear
    container.clipsToBounds = false
    configureKeyLabel(label, page: page, text: string)
    if let alt {
      let altLbl = UILabel(frame: .zero)
      configureAltKeyLabel(altLbl)
      altLbl.text = alt
      alternateLabel = altLbl
      container.addSubview(altLbl)
    }
    container.addSubview(label)
    addSubview(container)

    label.centerXAnchor.constraint(equalTo: container.centerXAnchor).dictusEnable()
    label.widthAnchor.constraint(equalTo: container.widthAnchor).dictusEnable()
    let yConstant = labelYOffset(on: page)
    if let alternateLabel {
      swipeLayoutConstraint = alternateLabel.topAnchor
        .constraint(equalTo: container.topAnchor, constant: theme.altLabelTopAnchorConstant)
        .dictusEnable()
      label.bottomAnchor
        .constraint(equalTo: container.bottomAnchor, constant: theme.altLabelBottomAnchorConstant)
        .dictusEnable()
      alternateLabel.centerXAnchor.constraint(equalTo: container.centerXAnchor).dictusEnable()
      alternateLabel.widthAnchor.constraint(equalTo: container.widthAnchor, constant: -4.0).dictusEnable()
    } else {
      let centerY = label.centerYAnchor.constraint(equalTo: container.centerYAnchor, constant: yConstant)
      centerY.dictusEnable()
      labelCenterYConstraint = centerY
      swipeLayoutConstraint = nil
    }
    contentView = container
  }

  private func text(_ string: String, page: KeyboardPage) {
    let container = UIView(frame: .zero)
    container.translatesAutoresizingMaskIntoConstraints = false
    container.backgroundColor = .clear
    container.clipsToBounds = false
    configureKeyLabel(label, page: page, text: string)
    container.addSubview(label)
    addSubview(container)
    let yConstant = labelYOffset(on: page)
    let horizontalInset: CGFloat
    if case .spacebar = key.type {
      horizontalInset = -20.0
    } else {
      horizontalInset = -4.0
    }
    label.centerXAnchor.constraint(equalTo: container.centerXAnchor).dictusEnable()
    label.centerYAnchor.constraint(equalTo: container.centerYAnchor, constant: yConstant).dictusEnable()
    label.widthAnchor.constraint(equalTo: container.widthAnchor, constant: horizontalInset).dictusEnable()
    swipeLayoutConstraint = nil
    contentView = container
  }

  /// Displays live streaming ASR transcript cleanly inside the spacebar key in place of `"空格"`.
  /// Uses crisp 14.5pt single-line head-truncation so newly spoken words always stay visible at the tail.
  func applySpacebarStreamingText(_ text: String?, animated: Bool = true) {
    guard case let .spacebar(defaultTitle) = key.type else { return }
    let trimmed = text?.trimmingCharacters(in: .whitespacesAndNewlines)
    let nextIsStreaming = !(trimmed?.isEmpty ?? true)
    let modeChanged = (nextIsStreaming != isShowingStreamingText)
    isShowingStreamingText = nextIsStreaming

    let apply = {
      if let live = trimmed, !live.isEmpty {
        self.label.numberOfLines = 1
        self.label.adjustsFontSizeToFitWidth = false
        self.label.lineBreakMode = .byTruncatingHead
        self.label.textAlignment = .natural
        self.label.font = self.theme.capitalKeyFont.withSize(self.theme.modifierKeyFontSize)
        self.label.textColor = self.theme.colors.text
        self.label.text = live
      } else {
        self.label.numberOfLines = defaultTitle.count > 6 ? 2 : 1
        self.label.adjustsFontSizeToFitWidth = true
        self.label.lineBreakMode = .byTruncatingTail
        self.label.textAlignment = .center
        self.label.font = self.theme.capitalKeyFont.withSize(self.theme.modifierKeyFontSize)
        self.label.textColor = self.theme.colors.text
        self.label.text = defaultTitle
      }
    }

    if animated && modeChanged && !UIAccessibility.isReduceMotionEnabled {
      UIView.transition(
        with: label,
        duration: 0.14,
        options: [.transitionCrossDissolve, .allowUserInteraction],
        animations: apply
      )
    } else {
      apply()
    }
  }

  private func sfSymbol(
    named symbolName: String,
    tintColor: UIColor,
    configuration: UIImage.SymbolConfiguration? = nil
  ) {
    let image = UIImage(systemName: symbolName, withConfiguration: configuration ?? theme.sfSymbolConfiguration)
    let container = UIView()
    container.translatesAutoresizingMaskIntoConstraints = false
    let iv = UIImageView()
    iv.translatesAutoresizingMaskIntoConstraints = false
    iv.image = image
    iv.contentMode = .center
    iv.tintColor = tintColor
    container.addSubview(iv)
    iv.centerXAnchor.constraint(equalTo: container.centerXAnchor).isActive = true
    iv.centerYAnchor.constraint(equalTo: container.centerYAnchor).isActive = true
    addSubview(container)
    imageView = iv
    contentView = container
  }

  private func setupContentView(
    _ key: KeyDefinition,
    _ page: KeyboardPage,
    _ traits: UITraitCollection,
    _ theme: DictusTheme
  ) {
    switch key.type {
    case let .input(string, alt):
      input(string: string, alt: alt, page: page)
    case let .spacebar(string):
      text(string, page: page)
    case let .returnKey(string):
      let style = returnKey.style
      if !DictusOSVersion.isIOS26OrNewer, isPad {
        text(style.role == .newline ? string : style.localizedLabel(localizer: localizer), page: page)
        if !returnKey.isEnabled {
          label.textColor = theme.colors.text.withAlphaComponent(Self.offGlyphAlpha)
        } else if style.isAction {
          label.textColor = .white
        }
      } else {
        sfSymbol(named: style.symbol, tintColor: returnGlyphColor)
      }
    case .symbols:
      if page == .symbols1 || page == .symbols2 {
        text("ABC", page: page)
      } else {
        text(isPad ? ".?123" : "123", page: page)
      }
    case .shiftSymbols:
      if page == .symbols1 {
        text("#+=", page: page)
      } else if page == .symbols2 {
        text("123", page: page)
      } else {
        sfSymbol(named: "shift", tintColor: theme.colors.text)
      }
    case .backspace:
      sfSymbol(named: "delete.backward", tintColor: theme.colors.text)
    case .globe:
      sfSymbol(named: "globe", tintColor: theme.colors.text)
    case .shift:
      switch page {
      case .capslock:
        sfSymbol(named: "capslock.fill", tintColor: theme.colors.shiftTint)
      case .shifted:
        sfSymbol(named: "shift.fill", tintColor: theme.colors.shiftTint)
      default:
        sfSymbol(named: "shift", tintColor: theme.colors.text)
      }
    case let .languageSwitch(title):
      text(title, page: page)
    case .voiceMic:
      let micConfig = UIImage.SymbolConfiguration(pointSize: compact ? 16 : 18, weight: .semibold)
      sfSymbol(named: voiceRecording ? "stop.fill" : "mic.fill", tintColor: .white, configuration: micConfig)
    case .spacer:
      let empty = UIView()
      empty.translatesAutoresizingMaskIntoConstraints = false
      addSubview(empty)
      contentView = empty
    }
  }

  private var returnGlyphColor: UIColor {
    guard returnKey.isEnabled else { return theme.colors.text.withAlphaComponent(Self.offGlyphAlpha) }
    return returnKey.style.isAction ? .white : theme.colors.text
  }

  private var restingColor: UIColor {
    switch key.type {
    case .voiceMic:
      return voiceRecording ? KeyboardThemeColors.recordingRedUIColor : KeyboardThemeColors.voicePrimaryUIColor
    case .returnKey where returnKey.style.isAction && returnKey.isEnabled:
      return Self.returnActionColor
    default:
      return key.type.isSpecialKeyStyle ? theme.colors.specialKey : theme.colors.regularKey
    }
  }

  private func backgroundColor(for key: KeyDefinition, page: KeyboardPage) -> UIColor {
    if key.type == .shift, page == .shifted || page == .capslock {
      return theme.colors.shiftActive
    }
    return restingColor
  }

  /// Zero-allocation in-place case transition (`normal <-> shifted <-> capslock`),
  /// updating glyphs, fonts, and Shift cap visuals without destroying views or AutoLayout constraints.
  func applyInPlaceCaseUpdate(page newPage: KeyboardPage, key newKey: KeyDefinition) {
    self.page = newPage
    self.key = newKey

    switch newKey.type {
    case let .input(string, _):
      label.text = string
      switch newPage {
      case .shifted, .capslock, .symbols1, .symbols2:
        label.font = theme.capitalKeyFont
      case .normal:
        label.font = newKey.type.isDigit ? theme.capitalKeyFont : theme.lowerKeyFont
      }
      fontSize = label.font.pointSize
      labelCenterYConstraint?.constant = labelYOffset(on: newPage)
    case .shift:
      let symbolName: String
      let tint: UIColor
      switch newPage {
      case .capslock:
        symbolName = "capslock.fill"
        tint = theme.colors.shiftTint
      case .shifted:
        symbolName = "shift.fill"
        tint = theme.colors.shiftTint
      default:
        symbolName = "shift"
        tint = theme.colors.text
      }
      imageView?.image = UIImage(systemName: symbolName, withConfiguration: theme.sfSymbolConfiguration)
      imageView?.tintColor = tint
      contentView?.backgroundColor = backgroundColor(for: newKey, page: newPage)
    default:
      break
    }
  }

  /// Smooth in-place trackpad mode dimming (fades glyphs & softens cap alpha without allocating overlay copies).
  func setTrackpadDimmed(_ dimmed: Bool) {
    let glyphAlpha: CGFloat = dimmed ? 0.0 : 1.0
    label.alpha = glyphAlpha
    alternateLabel?.alpha = glyphAlpha
    imageView?.alpha = glyphAlpha
    contentView?.alpha = dimmed ? 0.42 : 1.0
  }

  /// Zero-allocation in-place Return key update (action color, enabled state, symbol/title).
  func applyReturnKeyAppearance(_ appearance: ReturnKeyAppearance, isPressed: Bool) {
    returnKey = appearance
    if case let .returnKey(string) = key.type {
      let style = appearance.style
      if !DictusOSVersion.isIOS26OrNewer, isPad {
        label.text = style.role == .newline ? string : style.localizedLabel(localizer: localizer)
        if !appearance.isEnabled {
          label.textColor = theme.colors.text.withAlphaComponent(Self.offGlyphAlpha)
        } else if style.isAction {
          label.textColor = .white
        } else {
          label.textColor = theme.colors.text
        }
      } else {
        imageView?.image = UIImage(systemName: style.symbol, withConfiguration: theme.sfSymbolConfiguration)
        imageView?.tintColor = returnGlyphColor
      }
      active = isPressed
    }
  }

  /// Zero-allocation in-place voice mic recording state update.
  func applyVoiceRecording(_ recording: Bool) {
    voiceRecording = recording
    guard case .voiceMic = key.type else { return }
    let micConfig = UIImage.SymbolConfiguration(pointSize: compact ? 16 : 18, weight: .semibold)
    imageView?.image = UIImage(systemName: recording ? "stop.fill" : "mic.fill", withConfiguration: micConfig)
    contentView?.backgroundColor = backgroundColor(for: key, page: page)
  }

  /// Returns true when this `DictusKeyView` can be updated in place without destroying subviews or constraints.
  func canReuseInPlace(
    for newKey: KeyDefinition,
    page newPage: KeyboardPage,
    theme newTheme: DictusTheme,
    capInsets newCapInsets: UIEdgeInsets?
  ) -> Bool {
    guard theme == newTheme, lastCapInsets == newCapInsets else { return false }
    switch (key.type, newKey.type) {
    case (.input(_, nil), .input(_, nil)): return true
    case (.symbols, .symbols): return true
    case (.languageSwitch, .languageSwitch): return true
    case (.spacebar, .spacebar): return true
    case (.backspace, .backspace): return true
    case (.globe, .globe): return true
    case (.returnKey, .returnKey): return true
    case (.voiceMic, .voiceMic): return true
    default: return false
    }
  }

  func applyInPlaceUpdate(
    page newPage: KeyboardPage,
    key newKey: KeyDefinition,
    returnKey newReturnKey: ReturnKeyAppearance,
    voiceRecording newVoiceRecording: Bool,
    spacebarStreamingText: String?
  ) {
    self.page = newPage
    self.key = newKey
    self.returnKey = newReturnKey
    self.voiceRecording = newVoiceRecording
    setTrackpadDimmed(false)

    switch newKey.type {
    case let .input(string, _):
      label.text = string
      switch newPage {
      case .shifted, .capslock, .symbols1, .symbols2:
        label.font = theme.capitalKeyFont
      case .normal:
        label.font = newKey.type.isDigit ? theme.capitalKeyFont : theme.lowerKeyFont
      }
      fontSize = label.font.pointSize
      labelCenterYConstraint?.constant = labelYOffset(on: newPage)
    case .symbols:
      label.text = (newPage == .symbols1 || newPage == .symbols2) ? "ABC" : (isPad ? ".?123" : "123")
    case let .languageSwitch(title):
      label.text = title
    case .spacebar:
      applySpacebarStreamingText(spacebarStreamingText, animated: false)
    case .returnKey:
      applyReturnKeyAppearance(newReturnKey, isPressed: false)
    case .voiceMic:
      applyVoiceRecording(newVoiceRecording)
    default:
      break
    }
    contentView?.backgroundColor = backgroundColor(for: newKey, page: newPage)
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    updateSubviews()
  }

  func updateSubviews() {
    if let subview = contentView {
      subview.layer.borderWidth = 0.0
      subview.layer.cornerRadius = theme.keyCornerRadius
      subview.layer.cornerCurve = .continuous
      subview.clipsToBounds = true
      if subview.frame.width > 0 && subview.frame.height > 0 && theme.colors.keyShadow != .clear {
        if subview.frame != lastShadowFrame || layer.shadowPath == nil {
          lastShadowFrame = subview.frame
          layer.shadowPath = UIBezierPath(roundedRect: subview.frame, cornerRadius: theme.keyCornerRadius).cgPath
        }
      } else {
        lastShadowFrame = .zero
        layer.shadowPath = nil
      }
    }
  }
}
