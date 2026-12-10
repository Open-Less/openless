import UIKit

/// Magnified key bubble and long-press variant strip.
public final class KeyPopupOverlay: UIView {
    private let bubble = UIView()
    private let bubbleLabel = UILabel()
    private var variantCells: [UILabel] = []
    private var variants: [String] = []
    private(set) var selectedIndex = 0

    public init() {
        super.init(frame: .zero)
        isUserInteractionEnabled = false
        bubble.layer.cornerRadius = 12
        bubble.layer.cornerCurve = .continuous
        bubble.backgroundColor = KeyboardTheme.popupFill
        bubbleLabel.textAlignment = .center
        bubbleLabel.textColor = KeyboardTheme.keyText
        bubbleLabel.font = .systemFont(ofSize: 30, weight: .regular)
        bubble.addSubview(bubbleLabel)
        addSubview(bubble)
    }

    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    public func show(text: String, over rect: CGRect, variants: [String], in bounds: CGRect) {
        self.variants = variants
        selectedIndex = 0
        variantCells.forEach { $0.removeFromSuperview() }
        variantCells = variants.map { text in
            let cell = UILabel()
            cell.text = text
            cell.textAlignment = .center
            cell.font = .systemFont(ofSize: 22, weight: .regular)
            cell.textColor = KeyboardTheme.keyText
            addSubview(cell)
            return cell
        }
        bubbleLabel.text = variants.first ?? text
        let width = max(rect.width * 1.35, 48)
        let bubbleRect = CGRect(x: rect.midX - width / 2, y: rect.minY - 58, width: width, height: 58)
        bubble.frame = bubbleRect
        bubbleLabel.frame = bubble.bounds
        layoutVariants(around: bubbleRect, in: bounds)
        isHidden = false
        highlightSelected()
    }

    public func updateSelection(with point: CGPoint) {
        guard !variants.isEmpty else { return }
        let index = variantCells.firstIndex { $0.frame.contains(point) } ?? selectedIndex
        guard index != selectedIndex else { return }
        selectedIndex = index
        bubbleLabel.text = variants[index]
        highlightSelected()
    }

    public var selectedVariant: String? { variants.isEmpty ? nil : variants[selectedIndex] }

    public func hide() {
        isHidden = true
        variantCells.forEach { $0.removeFromSuperview() }
        variantCells = []
        variants = []
    }

    private func layoutVariants(around bubbleRect: CGRect, in bounds: CGRect) {
        guard !variantCells.isEmpty else { return }
        let cellWidth: CGFloat = 44
        let total = CGFloat(variantCells.count) * cellWidth
        var x = min(max(bubbleRect.midX - total / 2, 4), bounds.width - total - 4)
        for cell in variantCells {
            cell.frame = CGRect(x: x, y: bubbleRect.minY - 48, width: cellWidth, height: 44)
            x += cellWidth
        }
    }

    private func highlightSelected() {
        for (index, cell) in variantCells.enumerated() {
            cell.backgroundColor = index == selectedIndex ? KeyboardTheme.keySelected : .clear
            cell.layer.cornerRadius = 8
            cell.layer.masksToBounds = true
            cell.textColor = index == selectedIndex ? .white : KeyboardTheme.keyText
        }
    }
}
