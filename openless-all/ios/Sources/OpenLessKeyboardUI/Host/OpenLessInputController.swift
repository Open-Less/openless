import OpenLessApplication
import OpenLessDomain
import SwiftUI
import UIKit

/// Bridges `UITextDocumentProxy` to the domain port. The keyboard extension owns the proxy,
/// so this adapter is the only place that knows about `UIInputViewController` text APIs.
@MainActor
final class ProxyTextInput: TextInputPort {
    weak var proxy: UITextDocumentProxy?

    var inputTarget: InputTarget? {
        guard let proxy else { return nil }
        return InputTarget(documentID: proxy.documentIdentifier.uuidString,
                           before: proxy.documentContextBeforeInput,
                           after: proxy.documentContextAfterInput)
    }

    var contextBefore: String? { proxy?.documentContextBeforeInput }

    func insert(_ text: String) { proxy?.insertText(text) }
    func deleteBackward() { proxy?.deleteBackward() }
    func moveCursor(by offset: Int) { proxy?.adjustTextPosition(byCharacterOffset: offset) }
}

/// Keyboard extension host. SwiftUI chrome on top, pure-UIKit key plane below.
open class OpenLessInputController: UIInputViewController, KeyPlaneViewDelegate, UIInputViewAudioFeedback {
    public var enableInputClicksWhenVisible: Bool { true }

    private let session: KeyboardSession
    private let input = ProxyTextInput()
    private let keyPlane = KeyPlaneView()
    private let backdrop = UIVisualEffectView(effect: UIBlurEffect(style: .systemChromeMaterial))
    private let trackpad = TrackpadCursor()
    private var chromeHost: UIHostingController<KeyboardChrome>?
    private var heightConstraint: NSLayoutConstraint?
    private var geometry = KeyPlaneGeometry.standardPortrait
    private var lastDragTimestamp = CACurrentMediaTime()
    private var lastDocumentID: String?

    public init(preferences: KeyboardPreferences, voice: (any KeyboardVoicePort)?, prediction: (any PredictionPort)?, clipboardHistory: (any ClipboardHistoryPort)? = nil) {
        session = KeyboardSession(preferences: preferences, input: input, voice: voice, prediction: prediction, clipboardHistory: clipboardHistory)
        super.init(nibName: nil, bundle: nil)
    }

    public override init(nibName nibNameOrNil: String?, bundle nibBundleOrNil: Bundle?) {
        session = KeyboardSession(preferences: KeyboardPreferences(), input: input, voice: nil, prediction: nil)
        super.init(nibName: nibNameOrNil, bundle: nibBundleOrNil)
    }

    public required init?(coder: NSCoder) {
        session = KeyboardSession(preferences: KeyboardPreferences(), input: input, voice: nil, prediction: nil)
        super.init(coder: coder)
    }

    open override func viewDidLoad() {
        super.viewDidLoad()
        input.proxy = textDocumentProxy
        keyPlane.delegate = self
        view.addSubview(backdrop)
        view.addSubview(keyPlane)

        let host = UIHostingController(rootView: makeChrome())
        host.view.backgroundColor = .clear
        addChild(host)
        view.addSubview(host.view)
        host.didMove(toParent: self)
        chromeHost = host

        let constraint = view.heightAnchor.constraint(equalToConstant: geometry.totalHeight)
        constraint.priority = UILayoutPriority(999)
        constraint.isActive = true
        heightConstraint = constraint

        observe()
    }

    public override func viewWillLayoutSubviews() {
        super.viewWillLayoutSubviews()
        resolveGeometry()
        refresh()
    }

    public override func textDidChange(_ textInput: UITextInput?) {
        super.textDidChange(textInput)
        let id = textDocumentProxy.documentIdentifier.uuidString
        if id != lastDocumentID {
            lastDocumentID = id
            session.hostDidChange()
        }
        session.updateContext()
        refresh()
    }

    // MARK: - Layout

    private func resolveGeometry() {
        let size = view.bounds.size
        guard size.width > 0, size.height > 0 else { return }
        let isLandscape = traitCollection.verticalSizeClass == .compact || size.width > size.height
        geometry = KeyPlaneGeometry.resolve(width: size.width,
                                            height: size.height,
                                            isPad: traitCollection.userInterfaceIdiom == .pad,
                                            isLandscape: isLandscape)
    }

    private func refresh() {
        let overlayHeight: CGFloat = session.clipboardOpen ? 220 : (session.expandedCandidates ? 132 : 0)
        let barHeight: CGFloat = session.translationArcOpen ? 236 : geometry.toolbarHeight
        let chromeHeight = overlayHeight + barHeight

        heightConstraint?.constant = chromeHeight + geometry.planeHeight + geometry.bottomInset
        backdrop.frame = view.bounds
        chromeHost?.view.frame = CGRect(x: 0, y: 0, width: view.bounds.width, height: chromeHeight)
        keyPlane.frame = CGRect(x: 0, y: chromeHeight, width: view.bounds.width, height: geometry.planeHeight)
        keyPlane.spaceHoldMode = session.preferences.voicePlacement == .space ? .record : .trackpad
        keyPlane.apply(page: session.page,
                       geometry: geometry,
                       needsGlobe: needsInputModeSwitchKey,
                       micInRow: session.preferences.voicePlacement == .bottom,
                       language: session.language,
                       returnTitle: returnTitle,
                       returnHighlighted: returnHighlighted)
    }

    public override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        chromeHost?.rootView = makeChrome()
    }

    private var mayUseClipboard: Bool {
        hasFullAccess && textDocumentProxy.isSecureTextEntry != true && textDocumentProxy.textContentType != .oneTimeCode
    }

    private func makeChrome() -> KeyboardChrome {
        KeyboardChrome(session: session,
                       styles: [.original, .polish] + StylePack.catalog,
                       targets: TargetLanguage.allCases,
                       showsClipboard: mayUseClipboard,
                       showsMicrophone: session.preferences.voicePlacement == .toolbar,
                       openClipboard: { [weak self] in
                           guard let self, mayUseClipboard else { return }
                           session.openClipboard(importing: UIPasteboard.general.string)
                       })
    }

    /// Re-applies UIKit state whenever the observable session changes.
    private func observe() {
        withObservationTracking {
            _ = session.page
            _ = session.language
            _ = session.preferences
            _ = session.toolbar
            _ = session.clipboardState
        } onChange: { [weak self] in
            Task { @MainActor in
                guard let self else { return }
                self.refresh()
                self.observe()
            }
        }
    }

    private var returnTitle: String {
        switch textDocumentProxy.returnKeyType {
        case .go: "前往"
        case .search, .yahoo, .google: "搜索"
        case .send: "发送"
        case .done: "完成"
        case .next: "下一项"
        case .continue: "继续"
        case .join: "加入"
        case .emergencyCall: "紧急呼叫"
        default: "换行"
        }
    }

    private var returnHighlighted: Bool {
        switch textDocumentProxy.returnKeyType {
        case .go, .search, .send, .done, .join, .continue, .yahoo, .google, .emergencyCall:
            textDocumentProxy.hasText
        default:
            false
        }
    }

    // MARK: - KeyPlaneViewDelegate

    public func keyPlane(_ plane: KeyPlaneView, trigger key: Key, wordDelete: Bool) {
        switch key {
        case .character(let text): session.type(text)
        case .space: session.type(" ")
        case .return: textDocumentProxy.insertText("\n")
        case .backspace: session.backspace(word: wordDelete)
        case .shift: session.shift(at: CACurrentMediaTime())
        case .symbols: session.toggleSymbols()
        case .shiftSymbols: session.nextSymbols()
        case .language: session.toggleLanguage()
        case .microphone: toggleVoice()
        case .globe: break
        }
        refresh()
    }

    public func keyPlane(_ plane: KeyPlaneView, inputModeListFrom view: UIView, event: UIEvent?) {
        guard let event else { return }
        handleInputModeList(from: view, with: event)
    }

    public func keyPlane(_ plane: KeyPlaneView, variantsFor key: Key) -> [String] {
        guard case .character(let text) = key, text.count == 1 else { return [] }
        guard let variants = Self.variants[text.lowercased()] else { return [] }
        return text.first?.isUppercase == true ? variants.map { $0.uppercased() } : variants
    }

    public func keyPlane(_ plane: KeyPlaneView, selectVariant variant: String, for key: Key) {
        session.type(variant)
        refresh()
    }

    public func keyPlane(_ plane: KeyPlaneView, cursorMoved delta: CGPoint, at position: CGPoint) {
        let now = CACurrentMediaTime()
        let offset = trackpad.offset(for: delta, elapsed: now - lastDragTimestamp)
        lastDragTimestamp = now
        if offset != 0 { session.move(by: offset) }
        trackpad.updateEdge(position: position, bounds: plane.bounds) { [weak self] step in
            Task { @MainActor in self?.session.move(by: step) }
        }
    }

    public func keyPlane(_ plane: KeyPlaneView, spaceHoldBegan mode: SpaceHoldMode) {
        switch mode {
        case .trackpad:
            trackpad.reset()
            lastDragTimestamp = CACurrentMediaTime()
        case .record:
            session.startVoice()
        }
        refresh()
    }

    public func keyPlane(_ plane: KeyPlaneView, spaceHoldEnded cancelled: Bool) {
        trackpad.reset()
        if case .recording = session.voiceState {
            cancelled ? session.cancelVoice() : session.finishVoice()
        }
        refresh()
    }

    private func toggleVoice() {
        switch session.voiceState {
        case .idle: session.startVoice()
        case .recording: session.finishVoice()
        case .processing: break
        }
        refresh()
    }

    private static let variants: [String: [String]] = [
        "a": ["à", "á", "â", "ä", "ã", "å"],
        "e": ["è", "é", "ê", "ë"],
        "i": ["ì", "í", "î", "ï"],
        "o": ["ò", "ó", "ô", "ö", "õ", "ø"],
        "u": ["ù", "ú", "û", "ü"],
        "c": ["ç"],
        "n": ["ñ"],
        "s": ["ß", "ś", "š"],
        "y": ["ÿ"],
        "z": ["ž", "ź", "ż"],
        "-": ["–", "—", "•", "·"],
        "/": ["\\", "|", "÷"],
        "$": ["¥", "€", "£", "¢", "₩"],
        "¥": ["$", "€", "£", "¢"],
        "&": ["§", "%", "#"],
        "\"": ["“", "”", "„", "«", "»"],
        "'": ["‘", "’", "‚"],
        "?": ["¿", "‽"],
        "!": ["¡"],
        ".": ["…", "·"],
        ",": ["„", "‚"],
        "0": ["°", "∅", "∞"],
    ]
}
