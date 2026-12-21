// Ported from getdictus/dictus-ios (MIT License):
// DictusKeyboard/Vendored/GiellaUtils.swift, ReturnKeyStyle.swift, KeyCaseTransform.swift.
import CoreGraphics
import Foundation
import OpenLessShared
import UIKit

// MARK: - UIKit / Color / Layout Helpers

extension UIColor {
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

nonisolated enum KeyCaseTransform: Sendable {
  private static let singleCharacterUppercase: [Character: Character] = [
    "\u{00DF}": "\u{1E9E}",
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

// MARK: - KeyPlaneSlot Calculation (Exact Apple/Dictus Hit & Cap Rects)

nonisolated struct KeyPlaneSlot: Equatable, Sendable {
  let hit: CGRect
  let cap: CGRect
}

extension KeyPlaneGeometry {
  nonisolated func computeSlots(rows: [[CGFloat]], width: CGFloat, height: CGFloat) -> [[KeyPlaneSlot]]? {
    guard rows.count == 4, height > 0, width > 2 * sideInset else { return nil }
    let baseRequired = CGFloat(rows.count - 1) * rowPitch + keyHeight + bottomInset
    let verticalScale = baseRequired > 0 ? (height / baseRequired) : 1.0
    let scaledKeyHeight = keyHeight * verticalScale
    let scaledRowPitch = rowPitch * verticalScale
    let scaledBottomInset = bottomInset * verticalScale
    let rowGap = max(0, scaledRowPitch - scaledKeyHeight)

    let last = rows.count - 1
    var result: [[KeyPlaneSlot]] = []
    for (r, units) in rows.enumerated() {
      let capBottom = height - scaledBottomInset - CGFloat(last - r) * scaledRowPitch
      let capTop = capBottom - scaledKeyHeight
      let hitTop = r == 0 ? 0 : capTop - rowGap / 2
      let hitBottom = r == last ? height : capBottom + rowGap / 2

      let totalUnits = units.reduce(0, +)
      guard totalUnits > 0 else { return nil }
      let slotsStart = sideInset - Self.keyGap / 2
      let unitWidth = (width - 2 * slotsStart) / totalUnits
      var x = slotsStart
      var rowSlots: [KeyPlaneSlot] = []
      for (i, unit) in units.enumerated() {
        let slotWidth = unit * unitWidth
        let cap = CGRect(
          x: x + Self.keyGap / 2,
          y: capTop,
          width: max(1, slotWidth - Self.keyGap),
          height: max(1, scaledKeyHeight)
        )
        let hitLeft = i == 0 ? 0 : x
        let hitRight = i == units.count - 1 ? width : x + slotWidth
        let hit = CGRect(
          x: hitLeft,
          y: hitTop,
          width: max(1, hitRight - hitLeft),
          height: max(1, hitBottom - hitTop)
        )
        rowSlots.append(KeyPlaneSlot(hit: hit, cap: cap))
        x += slotWidth
      }
      result.append(rowSlots)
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
    let requiresText = enablesReturnKeyAutomatically == true
    self.init(style: style, isEnabled: !requiresText || hasText)
  }

  static let standard = ReturnKeyAppearance(style: .newline, isEnabled: true)
}
