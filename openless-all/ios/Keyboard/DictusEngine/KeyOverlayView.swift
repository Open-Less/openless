// Ported from getdictus/dictus-ios (MIT License):
// DictusKeyboard/Vendored/Views/KeyOverlayView.swift
import UIKit

@MainActor
final class DictusKeyOverlayView: UIView {
  private let ghostKeyView: DictusGhostKeyView
  private let theme: DictusTheme

  let overlayContentView: UIView
  private let shapeLayer = CAShapeLayer()
  private var lastOverlayFrame: CGRect = .zero
  private var lastContentFrame: CGRect = .zero
  private var lastContentHeight: CGFloat = 0

  init(ghostKeyView: DictusGhostKeyView, key: KeyDefinition, theme: DictusTheme) {
    self.ghostKeyView = ghostKeyView
    self.theme = theme
    overlayContentView = UIView(frame: ghostKeyView.bounds)
    overlayContentView.clipsToBounds = false
    overlayContentView.translatesAutoresizingMaskIntoConstraints = false

    super.init(frame: CGRect(x: 0, y: 0, width: ghostKeyView.frame.width, height: ghostKeyView.frame.height * 2))
    translatesAutoresizingMaskIntoConstraints = false
    backgroundColor = .clear
    isOpaque = false

    shapeLayer.fillColor = theme.colors.popup.cgColor
    if theme.colors.popupBorder != .clear {
      shapeLayer.strokeColor = theme.colors.popupBorder.cgColor
      shapeLayer.lineWidth = 0.75
    } else {
      shapeLayer.strokeColor = nil
      shapeLayer.lineWidth = 0
    }
    shapeLayer.shadowColor = UIColor.black.cgColor
    shapeLayer.shadowOffset = CGSize(width: 0, height: theme.popupCornerRadius / 2.0)
    shapeLayer.shadowOpacity = 0.28
    shapeLayer.shadowRadius = 8.0
    layer.insertSublayer(shapeLayer, at: 0)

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

  override func layoutSubviews() {
    super.layoutSubviews()
    guard superview != nil, bounds.width > 0, bounds.height > 0 else { return }
    let contentFrame = ghostKeyView.convert(ghostKeyView.contentView.frame, to: superview)
    let contentHeight = overlayContentView.frame.height
    if frame != lastOverlayFrame
      || contentFrame != lastContentFrame
      || contentHeight != lastContentHeight
      || shapeLayer.path == nil
    {
      lastOverlayFrame = frame
      lastContentFrame = contentFrame
      lastContentHeight = contentHeight
      let path = createPath(contentFrame: contentFrame)
      CATransaction.begin()
      CATransaction.setDisableActions(true)
      shapeLayer.frame = bounds
      shapeLayer.path = path
      shapeLayer.shadowPath = path
      CATransaction.commit()
    }
  }

  fileprivate struct PopupPathPoint {
    let radius: CGFloat
    let point: CGPoint
  }

  private func createPath(contentFrame: CGRect) -> CGPath {
    let points = getOverlayPoints(contentFrame: contentFrame)
    let path = CGMutablePath()
    path.move(to: CGPoint(x: bounds.midX, y: 0.0))
    for (index, pt) in points.enumerated() where index < points.count - 1 {
      path.addArc(tangent1End: pt.point, tangent2End: points[index + 1].point, radius: pt.radius)
    }
    path.closeSubpath()
    return path
  }

  private func getOverlayPoints(contentFrame: CGRect) -> [PopupPathPoint] {
    let bubbleHeight = overlayContentView.frame.height + theme.popupCornerRadius * 2
    let topCenter = CGPoint(x: bounds.midX, y: 0.0).withPopupRadius(theme.popupCornerRadius)
    let topLeft = CGPoint.zero.withPopupRadius(theme.popupCornerRadius)
    let letterBottomLeft = CGPoint(x: 0, y: bubbleHeight).withPopupRadius(theme.popupCornerRadius)
    let letterBottomRight = CGPoint(x: bounds.width, y: bubbleHeight).withPopupRadius(theme.popupCornerRadius)
    let topRight = CGPoint(x: bounds.width, y: 0.0).withPopupRadius(theme.popupCornerRadius)

    let shouldShowRoundedRect = bounds.maxY < bubbleHeight
    let shouldShowRegularBubble = bounds.width < ghostKeyView.frame.width * 2

    // Clamp stem coordinates strictly inside `bounds` so edge keys or mid-layout frames never
    // produce a stretched horizontal tail outside the popup bubble.
    let stemWidth = min(bounds.width, max(1, contentFrame.width))
    let stemMinX = max(0, min(bounds.width - stemWidth, contentFrame.minX - frame.minX))
    let stemMaxX = min(bounds.width, stemMinX + stemWidth)

    if shouldShowRoundedRect {
      return [topCenter, topLeft, letterBottomLeft, letterBottomRight, topRight, topCenter]
    } else if shouldShowRegularBubble {
      let y = overlayContentView.frame.height + theme.popupCornerRadius * 3
      let keyTopLeft = CGPoint(x: stemMinX, y: y).withPopupRadius(theme.popupCornerRadius)
      let keyTopRight = CGPoint(x: stemMaxX, y: y).withPopupRadius(theme.popupCornerRadius)
      let bottomLeft = CGPoint(x: stemMinX, y: bounds.maxY).withPopupRadius(theme.keyCornerRadius)
      let bottomRight = CGPoint(x: stemMaxX, y: bounds.maxY).withPopupRadius(theme.keyCornerRadius)
      return [
        topCenter, topLeft, letterBottomLeft, keyTopLeft, bottomLeft,
        bottomRight, keyTopRight, letterBottomRight, topRight, topCenter,
      ]
    } else {
      var bubbleConnectionCornerRadius = theme.popupCornerRadius
      var keyRadius = theme.keyCornerRadius
      let space = bounds.height - bubbleHeight
      if space >= 0 {
        if space <= keyRadius {
          bubbleConnectionCornerRadius = 0
          keyRadius = space
        } else if space < keyRadius + bubbleConnectionCornerRadius {
          bubbleConnectionCornerRadius = space - keyRadius
        }
      }
      let leftRadius = stemMinX < theme.popupCornerRadius ? 0 : theme.popupCornerRadius
      let rightRadius = stemMaxX > bounds.width - theme.popupCornerRadius ? 0 : theme.popupCornerRadius
      return [
        topCenter,
        topLeft,
        CGPoint(x: 0, y: bubbleHeight).withPopupRadius(leftRadius),
        CGPoint(x: stemMinX, y: bubbleHeight).withPopupRadius(bubbleConnectionCornerRadius),
        CGPoint(x: stemMinX, y: bounds.maxY).withPopupRadius(keyRadius),
        CGPoint(x: stemMaxX, y: bounds.maxY).withPopupRadius(keyRadius),
        CGPoint(x: stemMaxX, y: bubbleHeight).withPopupRadius(bubbleConnectionCornerRadius),
        CGPoint(x: bounds.width, y: bubbleHeight).withPopupRadius(rightRadius),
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
    // Store `contentView` in `keyView` (local) coordinates so `ghostKeyView.convert(contentView.frame, to: superview)`
    // never double-adds `translatedFrame.origin` before AutoLayout runs its first pass.
    let localContentFrame = keyView.contentView.convert(keyView.contentView.bounds, to: keyView)
    contentView = UIView(frame: localContentFrame)
    contentView.translatesAutoresizingMaskIntoConstraints = false
    super.init(frame: translatedFrame)
    addSubview(contentView)
    contentView.centerXAnchor.constraint(equalTo: centerXAnchor).dictusEnable(priority: .required)
    contentView.centerYAnchor.constraint(equalTo: centerYAnchor).dictusEnable(priority: .required)
    contentView.widthAnchor.constraint(equalToConstant: localContentFrame.width).dictusEnable(priority: .required)
    contentView.heightAnchor.constraint(equalToConstant: localContentFrame.height).dictusEnable(priority: .required)
    isUserInteractionEnabled = false
  }

  required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
}
