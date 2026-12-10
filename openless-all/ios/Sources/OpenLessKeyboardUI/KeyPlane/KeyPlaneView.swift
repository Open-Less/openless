import OpenLessApplication
import OpenLessDomain
import UIKit

public enum SpaceHoldMode { case trackpad, record }

@MainActor public protocol KeyPlaneViewDelegate: AnyObject {
    func keyPlane(_ plane: KeyPlaneView, trigger key: Key, wordDelete: Bool)
    func keyPlane(_ plane: KeyPlaneView, inputModeListFrom view: UIView, event: UIEvent?)
    func keyPlane(_ plane: KeyPlaneView, variantsFor key: Key) -> [String]
    func keyPlane(_ plane: KeyPlaneView, selectVariant variant: String, for key: Key)
    func keyPlane(_ plane: KeyPlaneView, cursorMoved delta: CGPoint, at position: CGPoint)
    func keyPlane(_ plane: KeyPlaneView, spaceHoldBegan mode: SpaceHoldMode)
    func keyPlane(_ plane: KeyPlaneView, spaceHoldEnded cancelled: Bool)
}

/// UIKit key plane driven by direct UITouch tracking. No SwiftUI gestures over the plane.
public final class KeyPlaneView: UIView {
    public weak var delegate: (any KeyPlaneViewDelegate)?
    public var spaceHoldMode: SpaceHoldMode = .trackpad

    private var geometry = KeyPlaneGeometry.standardPortrait
    private var frames: [KeyFrame] = []
    private var cells: [KeyCell] = []
    private let popup = KeyPopupOverlay()

    private var activeTouch: UITouch?
    private var activeIndex: Int?
    private var triggeredOnDown = false
    private var holdTimer: Timer?
    private var repeatTimer: Timer?
    private var deleteCount = 0
    private var inVariantMode = false
    private var inSpaceHold = false
    private var lastPoint: CGPoint = .zero
    private var holdOrigin: CGPoint = .zero

    private let longPressDelay: TimeInterval = 0.35
    private let backspaceRepeatDelay: TimeInterval = 0.5
    private let backspaceRepeatInterval: TimeInterval = 0.1
    private let wordDeleteInterval: TimeInterval = 0.35
    private let wordDeleteThreshold = 20
    private let spaceMoveTolerance: CGFloat = 10
    private let recordCancelDistance: CGFloat = 60

    public init() {
        super.init(frame: .zero)
        backgroundColor = .clear
        addSubview(popup)
        popup.hide()
    }

    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    public func apply(page: KeyboardPage, geometry: KeyPlaneGeometry, needsGlobe: Bool, micInRow: Bool, language: TypingLanguage, returnTitle: String, returnHighlighted: Bool) {
        self.geometry = geometry
        let rows = KeyLayout.rows(page: page, needsGlobe: needsGlobe, micInRow: micInRow, language: language)
        frames = KeyPlaneSolver.solve(rows: rows, geometry: geometry, width: bounds.width)
        rebuildCells(page: page, returnTitle: returnTitle, returnHighlighted: returnHighlighted)
        setNeedsLayout()
    }

    public override func layoutSubviews() {
        super.layoutSubviews()
        for (index, frame) in frames.enumerated() where index < cells.count {
            cells[index].frame = frame.rect
        }
        popup.frame = bounds
    }

    private func rebuildCells(page: KeyboardPage, returnTitle: String, returnHighlighted: Bool) {
        cells.forEach { $0.removeFromSuperview() }
        cells = frames.map { frame in
            let cell = KeyCell(key: frame.key, cornerRadius: geometry.keyCornerRadius)
            configure(cell, page: page, returnTitle: returnTitle, returnHighlighted: returnHighlighted)
            addSubview(cell)
            return cell
        }
        bringSubviewToFront(popup)
    }

    private func configure(_ cell: KeyCell, page: KeyboardPage, returnTitle: String, returnHighlighted: Bool) {
        switch cell.key {
        case .character(let text): cell.title = text
        case .space: cell.title = "空格"
        case .language: cell.title = "中/EN"
        case .return:
            cell.title = returnTitle
            cell.backgroundColor = returnHighlighted ? KeyboardTheme.voiceBlue : KeyboardTheme.functionKeyFill
        case .shift:
            cell.setSymbol(page == .capslock ? "capslock.fill" : (page == .shifted ? "shift.fill" : "shift"))
        case .shiftSymbols: cell.title = page == .symbols1 ? "#+=" : "123"
        case .symbols: cell.title = page.isSymbol ? "ABC" : "123"
        case .backspace: cell.setSymbol("delete.left")
        case .globe: cell.setSymbol("globe")
        case .microphone: cell.setSymbol("mic.fill")
        }
    }

    public override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard activeTouch == nil, let touch = touches.first else { return }
        let point = touch.location(in: self)
        guard let index = frames.firstIndex(where: { $0.rect.contains(point) }) else { return }
        activeTouch = touch
        activeIndex = index
        lastPoint = point
        holdOrigin = point
        triggeredOnDown = false
        cells[index].isPressed = true
        let key = frames[index].key
        UIDevice.current.playInputClick()

        if key == .backspace {
            deleteCount = 0
            trigger(key, wordDelete: false)
            triggeredOnDown = true
            scheduleBackspaceRepeat()
            return
        }
        if key == .globe {
            delegate?.keyPlane(self, inputModeListFrom: self, event: event)
            triggeredOnDown = true
            return
        }
        if case .shift = key { trigger(key, wordDelete: false); triggeredOnDown = true; return }
        if case .symbols = key { trigger(key, wordDelete: false); triggeredOnDown = true; return }
        if case .shiftSymbols = key { trigger(key, wordDelete: false); triggeredOnDown = true; return }

        scheduleHoldTimer(for: key, index: index)
    }

    public override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let touch = activeTouch, touches.contains(touch) else { return }
        let point = touch.location(in: self)
        defer { lastPoint = point }

        if inVariantMode {
            popup.updateSelection(with: point)
            return
        }
        if inSpaceHold {
            if spaceHoldMode == .trackpad {
                delegate?.keyPlane(self, cursorMoved: CGPoint(x: point.x - lastPoint.x, y: point.y - lastPoint.y), at: point)
            }
            return
        }
        guard let index = activeIndex else { return }
        let stillInside = frames[index].rect.contains(point)
        cells[index].isPressed = stillInside
        if !stillInside { cancelHoldTimer() }
    }

    public override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let touch = activeTouch, touches.contains(touch) else { return }
        finishTouch(cancelled: false)
    }

    public override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let touch = activeTouch, touches.contains(touch) else { return }
        finishTouch(cancelled: true)
    }

    private func finishTouch(cancelled: Bool) {
        cancelHoldTimer()
        repeatTimer?.invalidate()
        repeatTimer = nil
        guard let index = activeIndex else { reset(); return }
        let key = frames[index].key
        cells[index].isPressed = false

        if inVariantMode {
            if !cancelled, let variant = popup.selectedVariant {
                delegate?.keyPlane(self, selectVariant: variant, for: key)
            }
            popup.hide()
        } else if inSpaceHold {
            let cancelledByGesture = cancelled || (spaceHoldMode == .record && holdOrigin.y - lastPoint.y > recordCancelDistance)
            delegate?.keyPlane(self, spaceHoldEnded: cancelledByGesture)
        } else if !triggeredOnDown && !cancelled {
            trigger(key, wordDelete: false)
        }
        reset()
    }

    private func reset() {
        activeTouch = nil
        activeIndex = nil
        triggeredOnDown = false
        inVariantMode = false
        inSpaceHold = false
        deleteCount = 0
    }

    private func trigger(_ key: Key, wordDelete: Bool) {
        delegate?.keyPlane(self, trigger: key, wordDelete: wordDelete)
    }

    private func scheduleHoldTimer(for key: Key, index: Int) {
        cancelHoldTimer()
        holdTimer = Timer.scheduledTimer(withTimeInterval: longPressDelay, repeats: false) { [weak self] _ in
            guard let self, let index = self.activeIndex, self.activeIndex == index else { return }
            self.beginHold(for: key, index: index)
        }
    }

    private func cancelHoldTimer() {
        holdTimer?.invalidate()
        holdTimer = nil
    }

    private func beginHold(for key: Key, index: Int) {
        if case .space = key {
            inSpaceHold = true
            delegate?.keyPlane(self, spaceHoldBegan: spaceHoldMode)
            return
        }
        let variants = delegate?.keyPlane(self, variantsFor: key) ?? []
        guard !variants.isEmpty else { return }
        inVariantMode = true
        popup.show(text: variants[0], over: frames[index].rect, variants: variants, in: bounds)
    }

    private func scheduleBackspaceRepeat() {
        repeatTimer = Timer.scheduledTimer(withTimeInterval: backspaceRepeatDelay, repeats: false) { [weak self] _ in
            guard let self, self.activeIndex != nil else { return }
            self.startRepeatingDeletes()
        }
    }

    private func startRepeatingDeletes() {
        let interval = deleteCount >= wordDeleteThreshold ? wordDeleteInterval : backspaceRepeatInterval
        repeatTimer = Timer.scheduledTimer(withTimeInterval: interval, repeats: true) { [weak self] _ in
            guard let self, let index = self.activeIndex, self.frames[index].key == .backspace else {
                self?.repeatTimer?.invalidate()
                return
            }
            self.deleteCount += 1
            self.trigger(.backspace, wordDelete: self.deleteCount >= self.wordDeleteThreshold)
        }
    }
}
