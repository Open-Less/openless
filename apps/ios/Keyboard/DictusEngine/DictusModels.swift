import CoreGraphics
import Foundation
import OpenLessShared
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
