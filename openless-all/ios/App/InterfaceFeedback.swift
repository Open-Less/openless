import UIKit

@MainActor
enum InterfaceFeedback {
  private static let selection = UISelectionFeedbackGenerator()
  private static let impact = UIImpactFeedbackGenerator(style: .light)

  static func selectionChanged(enabled: Bool) {
    guard enabled else { return }
    selection.selectionChanged()
    selection.prepare()
  }

  static func expansionChanged(enabled: Bool) {
    guard enabled else { return }
    impact.impactOccurred()
    impact.prepare()
  }
}
