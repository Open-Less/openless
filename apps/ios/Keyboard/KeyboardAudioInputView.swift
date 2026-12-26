import OpenLessShared
import UIKit

final class KeyboardAudioInputView: UIInputView, UIInputViewAudioFeedback {
  nonisolated var enableInputClicksWhenVisible: Bool { true }
  var onGeometryChange: ((KeyPlaneGeometry) -> Void)?
  private var lastGeometry: KeyPlaneGeometry?
  private var verticalBarTraitRegistration: Any?

  override init(frame: CGRect, inputViewStyle: UIInputView.Style) {
    super.init(frame: frame, inputViewStyle: inputViewStyle)
    registerVerticalBarEdgeTraitsIfAvailable()
  }

  required init?(coder: NSCoder) {
    super.init(coder: coder)
    registerVerticalBarEdgeTraitsIfAvailable()
  }

  private func registerVerticalBarEdgeTraitsIfAvailable() {
    #if compiler(>=6.4) && !OPENLESS_PRE_DUO_SDK && !targetEnvironment(macCatalyst)
    if #available(iOS 27.1, *) {
      verticalBarTraitRegistration = registerForTraitChanges(
        UITraitCollection.systemTraitsAffectingVerticalBarEdge
      ) { (view: Self, _: UITraitCollection) in
        view.setNeedsLayout()
      }
    }
    #endif
  }

  var planeGeometry: KeyPlaneGeometry {
    var hasSideRail = false
    var division: CGRect?
    #if compiler(>=6.4) && !OPENLESS_PRE_DUO_SDK && !targetEnvironment(macCatalyst)
    if #available(iOS 27.1, *) {
      hasSideRail = traitCollection.verticalBarEdge != .unspecified
      division = reservedRegions(kind: .division, options: []).map(\.frame).first {
        $0.intersects(bounds) && $0.height > $0.width
      }
    }
    #endif
    let pad = traitCollection.userInterfaceIdiom == .pad && traitCollection.horizontalSizeClass == .regular
    return KeyPlaneGeometry(
      width: bounds.width, compactHeight: traitCollection.verticalSizeClass == .compact,
      regularPad: pad, hasSideRail: hasSideRail,
      safeLeft: safeAreaInsets.left, safeRight: safeAreaInsets.right, division: division
    )
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    // UIKit tracks reserved regions read during layout. Folding can move a
    // division without changing either the width or the size class.
    let geometry = planeGeometry
    if geometry != lastGeometry {
      lastGeometry = geometry
      onGeometryChange?(geometry)
    }
  }
}
