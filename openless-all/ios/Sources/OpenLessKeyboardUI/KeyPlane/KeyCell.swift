import UIKit

public final class KeyCell: UIView {
    public let key: Key
    private let label = UILabel()
    private let icon = UIImageView()

    public var title: String? {
        didSet { label.text = title; label.isHidden = title?.isEmpty != false; icon.isHidden = !label.isHidden }
    }

    public var isPressed = false { didSet { applyFill() } }
    public var isVariantSelected = false { didSet { applyFill() } }

    public init(key: Key, cornerRadius: CGFloat) {
        self.key = key
        super.init(frame: .zero)
        layer.cornerRadius = cornerRadius
        layer.cornerCurve = .continuous
        label.textAlignment = .center
        label.adjustsFontSizeToFitWidth = true
        label.minimumScaleFactor = 0.5
        label.textColor = KeyboardTheme.keyText
        icon.contentMode = .scaleAspectFit
        icon.tintColor = KeyboardTheme.keyText
        addSubview(label)
        addSubview(icon)
        isUserInteractionEnabled = false
        applyFill()
    }

    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    public func setSymbol(_ name: String) {
        icon.image = UIImage(systemName: name)
        icon.isHidden = false
        label.isHidden = true
    }

    public override func layoutSubviews() {
        super.layoutSubviews()
        let inset = bounds.insetBy(dx: 2, dy: 4)
        label.frame = inset
        icon.frame = CGRect(x: bounds.midX - 11, y: bounds.midY - 11, width: 22, height: 22)
        label.font = .systemFont(ofSize: key == .space ? 15 : 20, weight: .regular)
    }

    private func applyFill() {
        if isVariantSelected {
            backgroundColor = KeyboardTheme.keySelected
        } else if isPressed {
            backgroundColor = KeyboardTheme.keyPressed
        } else {
            backgroundColor = key.isAction ? KeyboardTheme.functionKeyFill : KeyboardTheme.keyFill
        }
    }
}
