// Ported from getdictus/dictus-ios (MIT License):
// DictusKeyboard/Vendored/Views/KeyOverlayView.swift
import UIKit

@MainActor
final class DictusKeyOverlayView: UIView {
  private final class OverlayShadowView: UIView {}

  private let ghostKeyView: DictusGhostKeyView
  private let theme: DictusTheme

  let overlayContentView: UIView
  private var shadowView: OverlayShadowView?

  init(ghostKeyView: DictusGhostKeyView, key: KeyDefinition, theme: DictusTheme) {
    self.ghostKeyView = ghostKeyView
    self.theme = theme
    overlayContentView = UIView(frame: ghostKeyView.bounds)
    overlayContentView.clipsToBounds = false
    overlayContentView.translatesAutoresizingMaskIntoConstraints = false

    super.init(frame: CGRect(x: 0, y: 0, width: ghostKeyView.frame.width, height: ghostKeyView.frame.height * 2))
    translatesAutoresizingMaskIntoConstraints = false
    backgroundColor = .clear
    addSubview(overlayContentView)

    overlayContentView.topAnchor
      .constraint(equalTo: topAnchor, constant: theme.popupCornerRadius)
      .dictusEnable(priority: .required)
    overlayContentView.bottomAnchor
      .constraint(greaterThanOrEqualTo: bottomAnchor, constant: -ghostKeyView.frame.height - theme.popupCornerRadius)
      .dictusEnable(priority: .defaultHigh)
    overlayContentView.leftAnchor
      .constraint(equalTo: leftAnchor, constant: theme.popupCornerRadius)
      .dictusEnable(priority: .required)
    overlayContentView.rightAnchor
      .constraint(equalTo: rightAnchor, constant: -theme.popupCornerRadius)
      .dictusEnable(priority: .required)
    overlayContentView.heightAnchor
      .constraint(greaterThanOrEqualToConstant: max(1, ghostKeyView.frame.height - theme.popupCornerRadius * 2))
      .dictusEnable(priority: .defaultHigh)
    overlayContentView.widthAnchor
      .constraint(greaterThanOrEqualToConstant: max(1, ghostKeyView.frame.width))
      .dictusEnable(priority: .required)

    overlayContentView.backgroundColor = .clear
    isUserInteractionEnabled = false
  }

  required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

  private func addShadow() {
    guard shadowView == nil, let superview else { return }
    let shadow = OverlayShadowView()
    shadowView = shadow
    shadow.translatesAutoresizingMaskIntoConstraints = false
    shadow.backgroundColor = .black
    shadow.isUserInteractionEnabled = false
    superview.insertSubview(shadow, belowSubview: self)
    shadow.dictusFill(superview: overlayContentView)
    shadow.layer.shadowColor = UIColor.black.cgColor
    shadow.layer.shadowOffset = CGSize(width: 0, height: theme.popupCornerRadius / 2.0)
    shadow.layer.shadowOpacity = 0.35
    shadow.layer.shadowRadius = 10.0
    shadow.clipsToBounds = false
  }

  override func didMoveToSuperview() {
    shadowView?.removeFromSuperview()
    shadowView = nil
    addShadow()
    super.didMoveToSuperview()
  }

  override func removeFromSuperview() {
    shadowView?.removeFromSuperview()
    shadowView = nil
    super.removeFromSuperview()
  }

  override func draw(_ rect: CGRect) {
    guard superview != nil else { return }
    let path = createPath()
    let bezier = UIBezierPath(cgPath: path)
    theme.colors.popup.setFill()
    bezier.fill()
    if theme.colors.popupBorder != .clear {
      theme.colors.popupBorder.setStroke()
      bezier.stroke()
    }

    let mask = CAShapeLayer()
    mask.path = path
    layer.mask = mask
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    setNeedsDisplay()
  }

  fileprivate struct PopupPathPoint {
    let radius: CGFloat
    let point: CGPoint
  }

  private func createPath() -> CGPath {
    let points = getOverlayPoints()
    let path = CGMutablePath()
    path.move(to: CGPoint(x: frame.midX, y: 0.0))
    for (index, pt) in points.enumerated() where index < points.count - 1 {
      path.addArc(tangent1End: pt.point, tangent2End: points[index + 1].point, radius: pt.radius)
    }
    path.closeSubpath()
    return path
  }

  private func getOverlayPoints() -> [PopupPathPoint] {
    let bubbleHeight = overlayContentView.frame.height + theme.popupCornerRadius * 2
    let topCenter = CGPoint(x: bounds.midX, y: 0.0).withPopupRadius(theme.popupCornerRadius)
    let topLeft = CGPoint.zero.withPopupRadius(theme.popupCornerRadius)
    let letterBottomLeft = CGPoint(x: 0, y: bubbleHeight).withPopupRadius(theme.popupCornerRadius)
    let letterBottomRight = CGPoint(x: frame.width, y: bubbleHeight).withPopupRadius(theme.popupCornerRadius)
    let topRight = CGPoint(x: frame.width, y: 0.0).withPopupRadius(theme.popupCornerRadius)

    let shouldShowRoundedRect = bounds.maxY < bubbleHeight
    let shouldShowRegularBubble = bounds.width < ghostKeyView.frame.width * 2
    let contentFrame = ghostKeyView.convert(ghostKeyView.contentView.frame, to: superview)

    if shouldShowRoundedRect {
      return [topCenter, topLeft, letterBottomLeft, letterBottomRight, topRight, topCenter]
    } else if shouldShowRegularBubble {
      let y = overlayContentView.frame.height + theme.popupCornerRadius * 3
      let keyTopLeft = CGPoint(x: contentFrame.minX - frame.minX, y: y).withPopupRadius(theme.popupCornerRadius)
      let keyTopRight = CGPoint(x: contentFrame.maxX - frame.minX, y: y).withPopupRadius(theme.popupCornerRadius)
      let bottomLeft = CGPoint(x: contentFrame.minX - frame.minX, y: bounds.maxY).withPopupRadius(theme.keyCornerRadius)
      let bottomRight = CGPoint(x: contentFrame.maxX - frame.minX, y: bounds.maxY).withPopupRadius(theme.keyCornerRadius)
      return [
        topCenter, topLeft, letterBottomLeft, keyTopLeft, bottomLeft,
        bottomRight, keyTopRight, letterBottomRight, topRight, topCenter,
      ]
    } else {
      var bubbleConnectionCornerRadius = theme.popupCornerRadius
      var keyRadius = theme.keyCornerRadius
      let space = frame.height - bubbleHeight
      if space >= 0 {
        if space <= keyRadius {
          bubbleConnectionCornerRadius = 0
          keyRadius = space
        } else if space < keyRadius + bubbleConnectionCornerRadius {
          bubbleConnectionCornerRadius = space - keyRadius
        }
      }
      let leftRadius = contentFrame.minX - frame.minX < theme.popupCornerRadius ? 0 : theme.popupCornerRadius
      let rightRadius = contentFrame.maxX - frame.minX > frame.width - theme.popupCornerRadius ? 0 : theme.popupCornerRadius
      return [
        topCenter,
        topLeft,
        CGPoint(x: 0, y: bubbleHeight).withPopupRadius(leftRadius),
        CGPoint(x: contentFrame.minX - frame.minX, y: bubbleHeight).withPopupRadius(bubbleConnectionCornerRadius),
        CGPoint(x: contentFrame.minX - frame.minX, y: bounds.maxY).withPopupRadius(keyRadius),
        CGPoint(x: contentFrame.maxX - frame.minX, y: bounds.maxY).withPopupRadius(keyRadius),
        CGPoint(x: contentFrame.maxX - frame.minX, y: bubbleHeight).withPopupRadius(bubbleConnectionCornerRadius),
        CGPoint(x: frame.width, y: bubbleHeight).withPopupRadius(rightRadius),
        topRight,
        topCenter,
      ]
    }
  }
}

private extension CGPoint {
  func withPopupRadius(_ radius: CGFloat) -> DictusKeyOverlayView.PopupPathPoint {
    DictusKeyOverlayView.PopupPathPoint(radius: radius, point: self)
  }
}

@MainActor
final class DictusGhostKeyView: UIView {
  let contentView: UIView

  init(keyView: DictusKeyView, in parentView: UIView) {
    let translatedFrame = keyView.convert(keyView.bounds, to: parentView)
    contentView = UIView(frame: keyView.contentView.convert(keyView.contentView.bounds, to: parentView))
    contentView.translatesAutoresizingMaskIntoConstraints = false
    super.init(frame: translatedFrame)
    addSubview(contentView)
    contentView.centerXAnchor.constraint(equalTo: centerXAnchor).dictusEnable(priority: .required)
    contentView.centerYAnchor.constraint(equalTo: centerYAnchor).dictusEnable(priority: .required)
    contentView.widthAnchor.constraint(equalToConstant: contentView.frame.width).dictusEnable(priority: .required)
    contentView.heightAnchor.constraint(equalToConstant: contentView.frame.height).dictusEnable(priority: .required)
    isUserInteractionEnabled = false
  }

  required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
}
