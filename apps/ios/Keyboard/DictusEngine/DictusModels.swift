// Authoritative keyboard layout, geometry, and theme tokens live in
// `PlatformShared/SharedKeyboardModels.swift` so `OpenLessKeyboard` and `OpenLess`
// Settings preview cards share a single source of truth.
// This file provides lightweight UIKit-plane convenience extensions.
import CoreGraphics
import Foundation
import UIKit

extension KeyType {
  nonisolated var isDigit: Bool {
    guard case .input(let character, _) = self else { return false }
    return character.count == 1 && "1234567890".contains(character)
  }
}

extension DictusTheme {
  var altKeyFont: UIFont { UIFont.systemFont(ofSize: 13.0) }
  var popupLongpressLowerKeyFont: UIFont { lowerKeyFont }
  var popupLongpressCapitalKeyFont: UIFont { capitalKeyFont }
  var popupLongpressKeysPerRow: Int { 10 }
  var altLabelTopAnchorConstant: CGFloat { 0.0 }
  var altLabelBottomAnchorConstant: CGFloat { 0.0 }
}
