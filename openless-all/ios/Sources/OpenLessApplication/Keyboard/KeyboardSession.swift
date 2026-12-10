import Foundation
import Observation
import OpenLessDomain

public enum KeyboardPage: Equatable { case normal, shifted, capslock, symbols1, symbols2 }

@MainActor @Observable public final class KeyboardSession {
    public enum VoiceState: Equatable { case idle, recording(Date), processing }
    public enum Notice: Equatable { case voiceUnavailable, inputChanged }

    public struct KeyState {
        public let page: KeyboardPage
        public let language: TypingLanguage
        public let preferences: KeyboardPreferences
    }

    public struct ToolbarState {
        public let style: StylePack
        public let target: TargetLanguage?
        public let prefix: String
        public let candidates: [String]
        public let expandedCandidates: Bool
        public let voice: VoiceState
        public let notice: Notice?
        public let canUndo: Bool
        public let translationArcOpen: Bool
    }

    public struct ClipboardState {
        public let open: Bool
        public let searching: Bool
        public let query: String
        public let entries: [String]
    }

    public var keys: KeyState { KeyState(page: page, language: language, preferences: preferences) }
    public var toolbar: ToolbarState {
        ToolbarState(style: style, target: target, prefix: prefix, candidates: candidates, expandedCandidates: expandedCandidates,
                     voice: voiceState, notice: notice, canUndo: canUndo, translationArcOpen: translationArcOpen)
    }
    public var clipboardState: ClipboardState {
        ClipboardState(open: clipboardOpen, searching: clipboardSearch, query: query, entries: clipboard)
    }

    public private(set) var preferences: KeyboardPreferences
    public private(set) var page: KeyboardPage = .normal
    public private(set) var language: TypingLanguage
    public private(set) var candidates: [String] = []
    public private(set) var prefix = ""
    public private(set) var voiceState: VoiceState = .idle
    public private(set) var notice: Notice?
    public private(set) var canUndo = false
    @ObservationIgnored public private(set) var level: Float = 0
    public private(set) var style = StylePack.original
    public private(set) var target: TargetLanguage?
    public private(set) var clipboardOpen = false
    public private(set) var clipboardSearch = false
    public private(set) var query = ""
    public private(set) var clipboard: [String] = []
    public private(set) var expandedCandidates = false
    public private(set) var translationArcOpen = false
    public var voiceConnected: Bool { voice != nil }

    private weak var input: (any TextInputPort)?
    private let voice: (any KeyboardVoicePort)?
    private let clipboardHistory: (any ClipboardHistoryPort)?
    private let prediction: (any PredictionPort)?
    private var lastShift = -Double.infinity
    private var automaticShift = false
    private var suppressedAutoShift = false
    private var voiceID: String?
    private var voiceAnchor: InputTarget?
    private var voiceTask: Task<Void, Never>?
    private var undo: (InputTarget, String)?

    public init(preferences: KeyboardPreferences, input: (any TextInputPort)?, voice: (any KeyboardVoicePort)?, prediction: (any PredictionPort)?, clipboardHistory: (any ClipboardHistoryPort)? = nil) {
        self.preferences = preferences
        self.language = preferences.language
        self.input = input
        self.voice = voice
        self.prediction = prediction
        self.clipboardHistory = clipboardHistory
    }

    public func updatePreferences(_ preferences: KeyboardPreferences) {
        if self.preferences.language != preferences.language { language = preferences.language; clearCandidates() }
        self.preferences = preferences
        updateContext()
    }

    public func shift(at timestamp: Double) {
        guard page != .symbols1 && page != .symbols2 else { return }
        if page == .capslock {
            page = .normal
            lastShift = -.infinity
        } else if timestamp - lastShift < 0.30 {
            page = .capslock
            lastShift = -.infinity
        } else {
            page = page == .shifted && !automaticShift ? .normal : .shifted
            if automaticShift { page = .normal }
            lastShift = timestamp
        }
        automaticShift = false
        suppressedAutoShift = true
    }

    public func toggleSymbols() {
        page = page == .symbols1 || page == .symbols2 ? .normal : .symbols1
        resetShiftTracking()
        clearCandidates()
        if page == .normal { updateContext() }
    }

    public func nextSymbols() { page = page == .symbols1 ? .symbols2 : .symbols1 }

    public func toggleLanguage() {
        language = language == .english ? .pinyin : .english
        page = .normal
        resetShiftTracking()
        clearCandidates()
        updateContext()
    }

    public func type(_ text: String) {
        if clipboardSearch {
            if text != "\n", query.count < 128 { query += text }
        } else if language == .pinyin, prediction != nil, text.allSatisfy(\.isLetter) {
            prefix += text.lowercased()
            refreshCandidates()
        } else {
            if language == .pinyin && !prefix.isEmpty { input?.insert(prefix) }
            input?.insert(text)
            clearCandidates()
            refreshEnglish()
        }
        if page == .shifted { page = .normal }
        automaticShift = false
        suppressedAutoShift = false
        lastShift = -.infinity
        updateContext()
    }

    public func choose(_ candidate: String) {
        if language == .english {
            for _ in prefix { input?.deleteBackward() }
        }
        input?.insert(candidate)
        clearCandidates()
        updateContext()
    }

    public func backspace(word: Bool = false) {
        if clipboardSearch {
            if !query.isEmpty { query.removeLast() }
        } else if language == .pinyin && !prefix.isEmpty {
            prefix.removeLast()
            refreshCandidates()
        } else {
            if word, let context = input?.contextBefore, !context.isEmpty {
                let space = context.reversed().prefix(while: \.isWhitespace).count
                let token = context.dropLast(space).reversed().prefix { !$0.isWhitespace }.count
                for _ in 0..<max(1, space + token) { input?.deleteBackward() }
            } else { input?.deleteBackward() }
            refreshEnglish()
        }
        suppressedAutoShift = false
        updateContext()
    }

    public func move(by offset: Int) {
        guard !clipboardSearch else { return }
        clearCandidates()
        input?.moveCursor(by: offset)
        updateContext()
    }

    public func updateContext() {
        canUndo = undo?.0 == input?.inputTarget && undo != nil
        if page == .normal || automaticShift {
            let context = input?.contextBefore ?? ""
            let tail = context.reversed().drop(while: { $0.isWhitespace && !$0.isNewline }).first
            automaticShift = !clipboardSearch && preferences.automaticCapitalization && language == .english && !suppressedAutoShift
                && (tail == nil || tail?.isNewline == true || (context.last?.isWhitespace == true && tail.map { ".!?".contains($0) } == true))
            page = automaticShift ? .shifted : .normal
        }
    }

    public func hostDidChange() {
        clearCandidates()
        suppressedAutoShift = false
        if let target = input?.inputTarget, target.documentID != undo?.0.documentID { undo = nil }
        updateContext()
    }

    public func activateStyle(_ style: StylePack) { self.style = style; target = nil }
    public func translate(to target: TargetLanguage) { self.target = target; translationArcOpen = false }
    public func openTranslationArc() { translationArcOpen = true; clipboardOpen = false; expandedCandidates = false }
    public func closeTranslationArc() { translationArcOpen = false }
    public func toggleCandidates() { if !candidates.isEmpty { expandedCandidates.toggle() } }
    public func openClipboard() {
        if let clipboardHistory { clipboard = clipboardHistory.entries() }
        clipboardOpen = true
        expandedCandidates = false
        translationArcOpen = false
    }
    public func toggleClipboardSearch() {
        guard clipboardOpen else { return }
        clipboardSearch.toggle()
        if !clipboardSearch { query = "" }
        updateContext()
    }
    public func closeClipboard() {
        clipboardOpen = false
        clipboardSearch = false
        query = ""
        updateContext()
    }
    public func collect(_ text: String) {
        guard !text.isEmpty, text.utf8.count <= 64_000 else { return }
        if let clipboardHistory {
            clipboard = clipboardHistory.collect(text)
            return
        }
        clipboard.removeAll { $0 == text }
        clipboard.insert(text, at: 0)
        if clipboard.count > 24 { clipboard.removeLast() }
    }
    public func removeClip(_ text: String) {
        if let clipboardHistory { clipboard = clipboardHistory.remove(text) }
        else { clipboard.removeAll { $0 == text } }
    }

    public func clearClipboard() {
        clipboard = clipboardHistory?.clear() ?? []
    }
    public func paste(_ text: String) {
        guard clipboardOpen, clipboard.contains(text) else { return }
        closeClipboard()
        clearCandidates()
        input?.insert(text)
        updateContext()
    }

    public func startVoice() {
        guard voiceState == .idle else { return }
        closeClipboard()
        clearCandidates()
        notice = nil
        level = 0
        guard let voice else { notice = .voiceUnavailable; return }
        do {
            guard let target = input?.inputTarget else { return }
            let id = UUID().uuidString
            voiceID = id
            voiceAnchor = target
            do {
                try voice.start(sessionID: id, intent: .init(stylePackID: style.id, targetLanguage: self.target), target: target) { [weak self] level in
                    guard self?.voiceID == id else { return }
                    self?.level = min(1, max(0, level))
                }
            } catch { cancelVoice(); notice = .voiceUnavailable; return }
        }
        voiceState = .recording(Date())
    }

    public func finishVoice() {
        guard case .recording = voiceState else { return }
        guard let voice, let id = voiceID, let anchor = voiceAnchor else {
            voiceState = .idle
            notice = .voiceUnavailable
            return
        }
        voiceState = .processing
        voiceTask = Task { [weak self] in
            do {
                let result = try await voice.finish(sessionID: id)
                guard !Task.isCancelled, let self, self.voiceID == id else { return }
                if result.sessionID == id, result.target == anchor, let input = self.input,
                   input.inputTarget == anchor, !result.text.isEmpty, try voice.claim(result) {
                    input.insert(result.text)
                    if let target = input.inputTarget { self.undo = (target, result.text) }
                    voice.acknowledge(sessionID: id)
                    self.updateContext()
                } else {
                    voice.cancel(sessionID: id)
                    self.notice = .inputChanged
                }
                self.voiceID = nil
                self.voiceAnchor = nil
                self.voiceTask = nil
                self.voiceState = .idle
            } catch {
                guard let self, self.voiceID == id else { return }
                self.cancelVoice()
                self.notice = .voiceUnavailable
            }
        }
    }

    public func cancelVoice() {
        if let voiceID { voice?.cancel(sessionID: voiceID) }
        voiceID = nil
        voiceAnchor = nil
        voiceTask?.cancel()
        voiceTask = nil
        level = 0
        voiceState = .idle
    }

    public func undoVoice() {
        guard let (target, text) = undo, let input, input.inputTarget == target,
              input.contextBefore?.hasSuffix(text) == true else { return }
        for _ in text { input.deleteBackward() }
        undo = nil
        updateContext()
    }

    public func dismissNotice() { notice = nil }

    private func resetShiftTracking() {
        lastShift = -.infinity
        automaticShift = false
        suppressedAutoShift = false
    }

    private func clearCandidates() { prefix = ""; candidates = []; expandedCandidates = false }

    private func refreshEnglish() {
        guard language == .english, preferences.predictions, let prediction,
              let context = input?.contextBefore else { return }
        prefix = String(context.reversed().prefix {
            $0.isLetter || $0 == "'" || $0 == "’"
        }.reversed())
        candidates = prediction.englishCandidates(before: context, prefix: prefix)
        if candidates.isEmpty { expandedCandidates = false }
    }

    private func refreshCandidates() {
        candidates = preferences.predictions && !prefix.isEmpty ? prediction?.candidates(for: prefix, language: language) ?? [] : []
        if candidates.isEmpty { expandedCandidates = false }
    }
}
