import UIKit

/// Reuse Apple's generators so consecutive choices keep the Taptic Engine prepared.
@MainActor
enum InterfaceFeedback {
  private static let selection = UISelectionFeedbackGenerator()
  private static let lightImpact = UIImpactFeedbackGenerator(style: .light)
  private static let mediumImpact = UIImpactFeedbackGenerator(style: .medium)
  private static let notification = UINotificationFeedbackGenerator()

  static func selectionChanged(enabled: Bool) {
    guard enabled else { return }
    selection.selectionChanged()
    selection.prepare()
  }

  static func expansionChanged(enabled: Bool) {
    guard enabled else { return }
    lightImpact.impactOccurred()
    lightImpact.prepare()
  }

  static func cardLifted(enabled: Bool) {
    guard enabled else { return }
    mediumImpact.impactOccurred()
    mediumImpact.prepare()
  }

  static func success(enabled: Bool) {
    guard enabled else { return }
    notification.notificationOccurred(.success)
    notification.prepare()
  }

  static func error(enabled: Bool) {
    guard enabled else { return }
    notification.notificationOccurred(.error)
    notification.prepare()
  }
}
