// Ported directly from getdictus/dictus-ios (MIT License):
// DictusKeyboard/Vendored/GiellaUtils.swift, DeviceContext.swift,
// DictusCore/KeyPlaneGeometry.swift, ReturnKeyStyle.swift, KeyCaseTransform.swift,
// WaveformAnimation.swift, ProcessingWaveform.swift.
import CoreGraphics
import Foundation
import OpenLessShared
import UIKit

// MARK: - iOS Version Detection

nonisolated struct DictusOSVersion {
  static var current: OperatingSystemVersion { ProcessInfo.processInfo.operatingSystemVersion }
  static var majorVersion: Int { current.majorVersion }
  static var isIOS26OrNewer: Bool { majorVersion >= 26 }
}

// MARK: - DeviceContext (Pure UIKit, zero external SPM dependencies)

@MainActor
struct DictusDeviceContext {
  let screenSize: CGSize
  let isPad: Bool
  let isLandscape: Bool

  static var current: DictusDeviceContext {
    let bounds = UIScreen.main.bounds.size
    let idiom = UIDevice.current.userInterfaceIdiom
    return DictusDeviceContext(
      screenSize: bounds,
      isPad: idiom == .pad,
      isLandscape: bounds.width > bounds.height
    )
  }

  var isPhone: Bool { !isPad }

  var longerSide: CGFloat { max(screenSize.width, screenSize.height) }

  var isLargeIPad: Bool { isPad && longerSide >= 1300 }
  var isLargeLandscape: Bool { isLargeIPad && isLandscape }
  var isSmallOrMediumLandscape: Bool { isPad && !isLargeIPad && isLandscape }

  /// Face ID iPhones & modern iPads where iOS renders its own globe below the keyboard.
  var hasSensorHousing: Bool {
    if isPad { return true }
    return longerSide >= 812
  }

  func shouldUseIPadLayout(traitCollection: UITraitCollection) -> Bool {
    guard isPad else { return false }
    return traitCollection.horizontalSizeClass != .compact
  }

  func isIPhoneAppRunningOnIPad(traitCollection: UITraitCollection) -> Bool {
    UIDevice.current.model.lowercased().contains("ipad") && !shouldUseIPadLayout(traitCollection: traitCollection)
  }
}

// MARK: - UIKit / Color / Layout Helpers (GiellaUtils)

extension UIColor {
  convenience init(r: CGFloat, g: CGFloat, b: CGFloat, a: CGFloat = 1.0) {
    self.init(red: r / 255.0, green: g / 255.0, blue: b / 255.0, alpha: a)
  }

  private var rgbaComponents: (r: CGFloat, g: CGFloat, b: CGFloat, a: CGFloat) {
    var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
    if getRed(&r, green: &g, blue: &b, alpha: &a) {
      return (r, g, b, a)
    }
    guard let comps = cgColor.components else { return (0, 0, 0, 1) }
    if comps.count == 2 {
      return (comps[0], comps[0], comps[0], comps[1])
    } else if comps.count >= 4 {
      return (comps[0], comps[1], comps[2], comps[3])
    }
    return (0, 0, 0, 1)
  }

  static func dictusInterpolate(from fromColor: UIColor, to toColor: UIColor, with progress: CGFloat) -> UIColor {
    let f = fromColor.rgbaComponents
    let t = toColor.rgbaComponents
    return UIColor(
      red: (1 - progress) * f.r + progress * t.r,
      green: (1 - progress) * f.g + progress * t.g,
      blue: (1 - progress) * f.b + progress * t.b,
      alpha: (1 - progress) * f.a + progress * t.a
    )
  }
}

extension UIView {
  func dictusFill(superview other: UIView, margins: UIEdgeInsets = .zero) {
    leftAnchor.constraint(equalTo: other.leftAnchor, constant: margins.left).isActive = true
    rightAnchor.constraint(equalTo: other.rightAnchor, constant: -margins.right).isActive = true
    topAnchor.constraint(equalTo: other.topAnchor, constant: margins.top).isActive = true
    bottomAnchor.constraint(equalTo: other.bottomAnchor, constant: -margins.bottom).isActive = true
  }

  func dictusCenterIn(superview other: UIView) {
    centerXAnchor.constraint(equalTo: other.centerXAnchor).isActive = true
    centerYAnchor.constraint(equalTo: other.centerYAnchor).isActive = true
  }

  var shouldUseiPadLayout: Bool {
    DictusDeviceContext.current.shouldUseIPadLayout(traitCollection: self.traitCollection)
  }
}

extension NSLayoutConstraint {
  @discardableResult
  func dictusEnable(priority: UILayoutPriority? = nil) -> NSLayoutConstraint {
    if let priority { self.priority = priority }
    self.isActive = true
    return self
  }
}

// MARK: - KeyCaseTransform

nonisolated enum KeyCaseTransform {
  private static let singleCharacterUppercase: [Character: Character] = [
    "\u{00DF}": "\u{1E9E}"
  ]

  static func uppercased(_ key: String) -> String {
    var result = ""
    for character in key {
      let up = character.uppercased()
      if up.count == 1 {
        result += up
      } else if let single = singleCharacterUppercase[character] {
        result.append(single)
      } else {
        result.append(character)
      }
    }
    return result
  }
}

// MARK: - KeyPlaneGeometry (Apple iOS 26 measured key plane from Dictus)

nonisolated enum KeyPlaneSizeClass: String, CaseIterable, Sendable {
  case small
  case standard
  case large

  static func forScreen(_ size: CGSize) -> KeyPlaneSizeClass {
    let tall = max(size.width, size.height)
    if tall < 700 { return .small }
    return tall < 900 ? .standard : .large
  }
}

nonisolated enum KeyPlaneOrientation: String, CaseIterable, Sendable {
  case portrait
  case landscape
}

nonisolated struct KeyPlaneSlot: Equatable, Sendable {
  let hit: CGRect
  let cap: CGRect
}

nonisolated struct KeyPlaneGeometry: Equatable, Sendable {
  let keyHeight: CGFloat
  let rowPitch: CGFloat
  let bottomInset: CGFloat
  let sideInset: CGFloat
  let keyGap: CGFloat

  static let rowCount = 4

  static func apple(_ sizeClass: KeyPlaneSizeClass, _ orientation: KeyPlaneOrientation) -> KeyPlaneGeometry {
    switch (sizeClass, orientation) {
    case (.small, .portrait):
      return KeyPlaneGeometry(keyHeight: 42, rowPitch: 54, bottomInset: 4, sideInset: 6.5, keyGap: 6)
    case (.standard, .portrait):
      return KeyPlaneGeometry(keyHeight: 43, rowPitch: 54, bottomInset: 3, sideInset: 6.5, keyGap: 6)
    case (.large, .portrait):
      return KeyPlaneGeometry(keyHeight: 45, rowPitch: 56, bottomInset: 5.5, sideInset: 6.5, keyGap: 6)
    case (.small, .landscape):
      return KeyPlaneGeometry(keyHeight: 32, rowPitch: 40, bottomInset: 4, sideInset: 72, keyGap: 6)
    case (.standard, .landscape), (.large, .landscape):
      return KeyPlaneGeometry(keyHeight: 82.0 / 3, rowPitch: 106.0 / 3, bottomInset: 4, sideInset: 4, keyGap: 6)
    }
  }

  var requiredHeight: CGFloat {
    CGFloat(Self.rowCount - 1) * rowPitch + keyHeight + bottomInset
  }

  func layout(rows: [[CGFloat]], width: CGFloat, height: CGFloat) -> [[KeyPlaneSlot]]? {
    guard rows.count == Self.rowCount, height >= requiredHeight, width > 2 * sideInset else { return nil }
    let rowGap = rowPitch - keyHeight
    let last = rows.count - 1
    var result: [[KeyPlaneSlot]] = []
    for (r, units) in rows.enumerated() {
      let capBottom = height - bottomInset - CGFloat(last - r) * rowPitch
      let capTop = capBottom - keyHeight
      let hitTop = r == 0 ? 0 : capTop - rowGap / 2
      let hitBottom = r == last ? height : capBottom + rowGap / 2

      let totalUnits = units.reduce(0, +)
      guard totalUnits > 0 else { return nil }
      let slotsStart = sideInset - keyGap / 2
      let unitWidth = (width - 2 * slotsStart) / totalUnits
      var x = slotsStart
      var row: [KeyPlaneSlot] = []
      for (i, unit) in units.enumerated() {
        let slotWidth = unit * unitWidth
        let cap = CGRect(x: x + keyGap / 2, y: capTop, width: slotWidth - keyGap, height: keyHeight)
        let hitLeft = i == 0 ? 0 : x
        let hitRight = i == units.count - 1 ? width : x + slotWidth
        let hit = CGRect(x: hitLeft, y: hitTop, width: hitRight - hitLeft, height: hitBottom - hitTop)
        row.append(KeyPlaneSlot(hit: hit, cap: cap))
        x += slotWidth
      }
      result.append(row)
    }
    return result
  }
}

// MARK: - ReturnKeyStyle & ReturnKeyAppearance

nonisolated struct ReturnKeyStyle: Equatable, Sendable {
  enum Role: Equatable, Sendable, CaseIterable {
    case newline, send, go, join, route, search, done, emergencyCall, next, `continue`
  }

  let role: Role

  init(role: Role) { self.role = role }

  init(returnKeyTypeRawValue rawValue: Int?) {
    switch rawValue {
    case 1: role = .go
    case 2, 6, 8: role = .search
    case 3: role = .join
    case 4: role = .next
    case 5: role = .route
    case 7: role = .send
    case 9: role = .done
    case 10: role = .emergencyCall
    case 11: role = .continue
    default: role = .newline
    }
  }

  static let newline = ReturnKeyStyle(role: .newline)

  var symbol: String {
    switch role {
    case .newline: "return"
    case .send: "arrow.up"
    case .go, .join, .route: "arrow.right"
    case .search: "magnifyingglass"
    case .done: "checkmark"
    case .emergencyCall: "phone"
    case .next, .continue: "chevron.right"
    }
  }

  var isAction: Bool {
    switch role {
    case .newline, .next, .continue: false
    case .send, .go, .join, .route, .search, .done, .emergencyCall: true
    }
  }

  func localizedLabel(localizer: InterfaceLocalizer) -> String {
    switch role {
    case .newline: localizer.text("换行")
    case .send: localizer.text("发送")
    case .go: localizer.text("前往")
    case .join: localizer.text("加入")
    case .route: localizer.text("前往")
    case .search: localizer.text("搜索")
    case .done: localizer.text("完成")
    case .emergencyCall: localizer.text("完成")
    case .next: localizer.text("下一项")
    case .continue: localizer.text("继续")
    }
  }
}

nonisolated struct ReturnKeyAppearance: Equatable, Sendable {
  let style: ReturnKeyStyle
  let isEnabled: Bool

  init(style: ReturnKeyStyle, isEnabled: Bool) {
    self.style = style
    self.isEnabled = isEnabled
  }

  init(returnKeyTypeRawValue: Int?, enablesReturnKeyAutomatically: Bool?, hasText: Bool) {
    let style = ReturnKeyStyle(returnKeyTypeRawValue: returnKeyTypeRawValue)
    let requiresText = style.role == .send || enablesReturnKeyAutomatically == true
    self.init(style: style, isEnabled: !requiresText || hasText)
  }

  static let standard = ReturnKeyAppearance(style: .newline, isEnabled: true)
}

// MARK: - WaveformAnimation & ProcessingWaveform

nonisolated enum WaveformAnimation: Equatable, Sendable {
  case micLevels
  case sweep
  case travellingPeak
  case still

  var isSelfDriven: Bool { self == .sweep || self == .travellingPeak }
}

nonisolated enum ProcessingWaveform {
  static let barCount = 30
  static let halfWidth: Double = 10
  static let baseline: Float = 0.05
  static let crest: Float = 0.7
  static let phaseRate: Double = 0.5
  static let centredPhase: Double = 0
  static let sweepPhaseRate: Double = 0.5
  static let maxPhaseAdvanceSeconds: Double = 0.1

  static func peakPosition(phase: Double) -> Double {
    Double(barCount - 1) * (1 + sin(2 * .pi * phase)) / 2
  }

  static func level(at index: Int, peakPosition: Double) -> Float {
    let distance = abs(Double(index) - peakPosition)
    guard distance < halfWidth else { return baseline }
    let bump = 0.5 + 0.5 * cos(.pi * distance / halfWidth)
    return baseline + (crest - baseline) * Float(bump)
  }

  static func phaseAdvance(for animation: WaveformAnimation, elapsedSeconds: Double) -> Double {
    let clamped = min(max(elapsedSeconds, 0), maxPhaseAdvanceSeconds)
    switch animation {
    case .sweep: return clamped * sweepPhaseRate
    case .travellingPeak: return clamped * phaseRate
    case .micLevels, .still: return 0
    }
  }
}
