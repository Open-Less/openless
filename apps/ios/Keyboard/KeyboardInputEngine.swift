import Combine
import Foundation
import OpenLessShared
import UIKit

/// Pure input state machine extracted out of `KeyboardViewController`.
/// Owns Chinese/English mode, Shift/CapsLock/Auto-Capitalization, Rime Pinyin composition,
/// offline SQLite SymSpell/bigram/continuation predictions, supplementary `UILexicon`,
/// dynamic Return key appearance, and Clipboard-search text routing.
@MainActor
final class KeyboardInputEngine: ObservableObject {
  struct SearchSink {
    var getText: () -> String
    var setText: (String) -> Void
    var onReturn: () -> Void
  }

  @Published private(set) var language: KeyboardLanguage = .chinese
  @Published private(set) var page: KeyboardPage = .normal
  @Published private(set) var preedit: String = ""
  @Published private(set) var rawInput: String = ""
  @Published private(set) var candidates: [String] = []
  @Published private(set) var hasMoreCandidates: Bool = false
  @Published private(set) var isCandidateDrawerExpanded: Bool = false
  @Published private(set) var returnKeyAppearance: ReturnKeyAppearance = .standard

  var preferences: KeyboardPreferences = KeyboardPreferences() {
    didSet {
      if oldValue.language != preferences.language {
        setLanguage(preferences.language, persist: false)
      }
      if !preferences.englishPredictions && language == .english && preedit.isEmpty {
        candidates = []
        hasMoreCandidates = false
      }
    }
  }

  var onLayoutInvalidated: (() -> Void)?
  var onLanguageChanged: ((KeyboardLanguage) -> Void)?
  var onPageChanged: ((KeyboardPage) -> Void)?
  var onReturnKeyAppearanceChanged: ((ReturnKeyAppearance) -> Void)?
  var onDocumentMutated: (() -> Void)?

  var searchSink: SearchSink? {
    didSet {
      clearComposition()
      if searchSink == nil {
        refreshContextPredictions(using: nil)
      }
    }
  }

  private enum CandidateOrigin {
    case supplementary(String)
    case rime(Int)
  }

  private var rimeSession: OLRimeSession?
  private let predictionEngine: KeyboardPredictionEngine
  private var textChecker: UITextChecker?

  private var lexiconEntries: [KeyboardPredictionEngine.SupplementaryEntry] = []
  private var vocabularyEntries: [KeyboardPredictionEngine.SupplementaryEntry] = []
  private var candidateOrigins: [CandidateOrigin] = []
  private var loadedRimeCandidateCount: Int = 0
  private var lastSpaceTimestamp: TimeInterval = 0
  private var hasCommittedTextInCurrentField = false
  private var trackedDocumentID: UUID?
  private var lastVocabularyRevision: String?
  private var lastPredictionKey: String?

  private static let doubleSpaceInterval: TimeInterval = 0.45

  init(bundle: Bundle = .main) {
    let predictionURL = bundle.resourceURL?
      .appendingPathComponent("Prediction", isDirectory: true)
      .appendingPathComponent("lexicon.sqlite3")
    let validURL = predictionURL.flatMap { FileManager.default.fileExists(atPath: $0.path) ? $0 : nil }
    self.predictionEngine = KeyboardPredictionEngine(url: validURL)
    self.rimeSession = Self.makeRimeSession(bundle: bundle)
  }

  // MARK: - Memory & Resource Lifecycle

  func handleMemoryWarning() {
    textChecker = nil
    lastPredictionKey = nil
    lexiconEntries.removeAll(keepingCapacity: false)
    rebuildSupplementaryIndex()
    predictionEngine.clearMemoryCaches()
    if preedit.isEmpty {
      candidates = []
      hasMoreCandidates = false
      isCandidateDrawerExpanded = false
    }
  }

  func updateSupplementaryLexicon(pairs: [[String]]) {
    var parsed: [KeyboardPredictionEngine.SupplementaryEntry] = []
    parsed.reserveCapacity(min(pairs.count, 2048))
    for pair in pairs.prefix(2048) {
      guard pair.count == 2 else { continue }
      let input = pair[0]
      let text = pair[1]
      let reading = KeyboardPredictionEngine.reading(for: text)
      parsed.append(.init(input: input, text: text, reading: reading))
    }
    lexiconEntries = parsed
    rebuildSupplementaryIndex()
  }

  /// Applies App Group confirmed vocabulary snapshot asynchronously at idle boundaries
  /// so first-frame keyboard layout is never blocked.
  func applyVocabularySnapshot(_ snapshot: VocabularySnapshot?) {
    let phrases = snapshot?.words ?? []
    let revision = snapshot.map { "\($0.scope):\($0.generation)" } ?? "empty:0"
    guard revision != lastVocabularyRevision || rimeSession?.vocabularyImportError != nil else { return }

    vocabularyEntries = phrases.prefix(512).map { phrase in
      KeyboardPredictionEngine.SupplementaryEntry(
        input: phrase,
        text: phrase,
        reading: KeyboardPredictionEngine.reading(for: phrase)
      )
    }
    rebuildSupplementaryIndex()

    lastVocabularyRevision = revision
    guard let rimeSession else { return }
    let cappedPhrases = Array(phrases.prefix(256))
    _ = rimeSession.importConfirmedPhrases(cappedPhrases, revision: revision, error: nil)
  }

  private func rebuildSupplementaryIndex() {
    // Combine vocabulary phrases first (higher priority) + system UILexicon, capped at 2048 purely in memory.
    lastPredictionKey = nil
    predictionEngine.setSupplementaryEntries(Array((vocabularyEntries + lexiconEntries).prefix(2048)))
  }

  // MARK: - Language & Page State

  func setLanguage(_ newLanguage: KeyboardLanguage, persist: Bool = true) {
    guard language != newLanguage else { return }
    clearComposition()
    let pageChanged = page != .normal
    language = newLanguage
    page = .normal
    isCandidateDrawerExpanded = false
    onLanguageChanged?(newLanguage)
    if pageChanged {
      onPageChanged?(page)
    }
    onLayoutInvalidated?()
    if persist {
      preferences.language = newLanguage
    }
  }

  func toggleLanguage(proxy: UITextDocumentProxy) {
    let next: KeyboardLanguage = (language == .chinese) ? .english : .chinese
    setLanguage(next)
    syncAutoCapitalization(proxy: proxy)
    refreshContextPredictions(using: proxy)
  }

  func toggleCandidateDrawer() {
    guard !candidates.isEmpty else {
      isCandidateDrawerExpanded = false
      return
    }
    isCandidateDrawerExpanded.toggle()
  }

  func collapseCandidateDrawer() {
    isCandidateDrawerExpanded = false
  }

  func markExternalTextInserted(proxy: UITextDocumentProxy) {
    hasCommittedTextInCurrentField = true
    trackedDocumentID = DocumentIdentity.read(from: proxy)
    clearComposition()
    syncReturnKey(proxy: proxy)
    syncAutoCapitalization(proxy: proxy)
    refreshContextPredictions(using: proxy)
  }

  // MARK: - Key Handling

  func handleKey(_ key: KeyDefinition, proxy: UITextDocumentProxy) {
    switch key.type {
    case let .input(text, _):
      handleCharacterInput(text, proxy: proxy)
    case .shift:
      handleShiftTap()
    case .symbols:
      handleSymbolsToggle()
    case .shiftSymbols:
      handleShiftSymbolsToggle()
    case .backspace:
      _ = handleBackspace(wordMode: false, proxy: proxy)
    case .spacebar:
      handleSpace(proxy: proxy)
    case .returnKey:
      handleReturn(proxy: proxy)
    case .languageSwitch:
      toggleLanguage(proxy: proxy)
    case .spacer, .globe, .voiceMic:
      break
    }
  }

  func handleDoubleTap(for key: KeyDefinition) {
    guard key.type == .shift else { return }
    setPage(page == .capslock ? .normal : .capslock)
  }

  func handleBackspace(
    wordMode: Bool,
    isRepeating: Bool = false,
    proxy: UITextDocumentProxy
  ) -> DictusKeyRepeatOutcome {
    lastSpaceTimestamp = 0

    if !preedit.isEmpty, let rimeSession {
      let snapshot = wordMode ? rimeSession.clearComposition() : rimeSession.processKey(0xff08)
      applyRimeSnapshot(snapshot, proxy: proxy)
      return .deleted
    }

    if let sink = searchSink {
      var text = sink.getText()
      guard !text.isEmpty else { return .nothingToDelete }
      if wordMode {
        text = dropLastWord(from: text)
      } else {
        text.removeLast()
      }
      sink.setText(text)
      return .deleted
    }

    let before = proxy.documentContextBeforeInput ?? ""
    let hasSelection = !(proxy.selectedText?.isEmpty ?? true)
    if before.isEmpty && !hasSelection && !proxy.hasText {
      return .nothingToDelete
    }

    if wordMode && !hasSelection && !before.isEmpty {
      let deleteCount = lastWordCharacterCount(in: before)
      for _ in 0..<max(1, deleteCount) {
        proxy.deleteBackward()
      }
    } else {
      proxy.deleteBackward()
    }

    if !proxy.hasText
      && (proxy.documentContextBeforeInput?.isEmpty ?? true)
      && (proxy.documentContextAfterInput?.isEmpty ?? true)
    {
      hasCommittedTextInCurrentField = false
    }

    onDocumentMutated?()
    syncReturnKey(proxy: proxy)
    syncAutoCapitalization(proxy: proxy)
    if isRepeating {
      // Skip expensive UITextChecker + SQLite prediction lookups during rapid backspace repeat
      // so key repeat runs smoothly at 120Hz; predictions refresh automatically on release.
      lastPredictionKey = nil
      if !candidates.isEmpty {
        candidates = []
        hasMoreCandidates = false
      }
    } else {
      refreshContextPredictions(using: proxy)
    }
    return .deleted
  }

  func selectCandidate(at index: Int, proxy: UITextDocumentProxy) {
    guard candidates.indices.contains(index) else { return }

    if !preedit.isEmpty, let rimeSession {
      if candidateOrigins.indices.contains(index) {
        switch candidateOrigins[index] {
        case .supplementary(let chosen):
          _ = rimeSession.clearComposition()
          resetCompositionState()
          insertCommittedText(chosen, proxy: proxy)
          refreshChineseContinuations(proxy: proxy)
          return
        case .rime(let globalIndex):
          let snapshot = rimeSession.selectCandidate(UInt(globalIndex))
          applyRimeSnapshot(snapshot, proxy: proxy)
          if preedit.isEmpty {
            isCandidateDrawerExpanded = false
            refreshChineseContinuations(proxy: proxy)
          }
          return
        }
      }
      let snapshot = rimeSession.selectCandidate(UInt(index))
      applyRimeSnapshot(snapshot, proxy: proxy)
      if preedit.isEmpty {
        isCandidateDrawerExpanded = false
        refreshChineseContinuations(proxy: proxy)
      }
      return
    }

    let chosen = candidates[index]
    isCandidateDrawerExpanded = false

    if language == .chinese {
      // Chinese continuation appends only the remaining suffix cleanly.
      insertCommittedText(chosen, proxy: proxy)
      refreshChineseContinuations(proxy: proxy)
      return
    }

    // English prefix completion or next-word prediction.
    let context = activeBeforeContext(proxy: proxy)
    let parsed = KeyboardPredictionEngine.EnglishInput.parse(context)
    if !parsed.prefix.isEmpty {
      deleteBackward(count: parsed.prefix.count, proxy: proxy)
    }
    let needsTrailingSpace = !chosen.hasSuffix(" ")
    insertCommittedText(needsTrailingSpace ? chosen + " " : chosen, proxy: proxy)
    syncAutoCapitalization(proxy: proxy)
    refreshContextPredictions(using: proxy)
  }

  func loadMoreCandidates() {
    guard !preedit.isEmpty, hasMoreCandidates, let rimeSession else { return }
    let snapshot = rimeSession.nextPage()
    let incoming = snapshot.candidates
    var merged = candidates
    var origins = candidateOrigins
    var seen = Set(merged)
    let pageOffset = loadedRimeCandidateCount
    for (localIdx, word) in incoming.enumerated() where seen.insert(word).inserted {
      merged.append(word)
      origins.append(.rime(pageOffset + localIdx))
    }
    loadedRimeCandidateCount += incoming.count
    candidates = merged
    candidateOrigins = origins
    hasMoreCandidates = snapshot.hasNextPage
  }

  func clearComposition() {
    if let rimeSession, !preedit.isEmpty {
      _ = rimeSession.clearComposition()
    }
    resetCompositionState()
  }

  func textDidChange(proxy: UITextDocumentProxy) {
    syncReturnKey(proxy: proxy)
    if preedit.isEmpty && searchSink == nil {
      syncAutoCapitalization(proxy: proxy)
      refreshContextPredictions(using: proxy)
    }
  }

  func syncReturnKey(proxy: UITextDocumentProxy) {
    if let currentDocID = DocumentIdentity.read(from: proxy) {
      if let tracked = trackedDocumentID, tracked != currentDocID {
        hasCommittedTextInCurrentField = false
      }
      trackedDocumentID = currentDocID
    }
    let proxyReportsText = proxy.hasText
      || !(proxy.documentContextBeforeInput?.isEmpty ?? true)
      || !(proxy.documentContextAfterInput?.isEmpty ?? true)
    let hasText = proxyReportsText
      || !preedit.isEmpty
      || hasCommittedTextInCurrentField

    let appearance = ReturnKeyAppearance(
      returnKeyTypeRawValue: proxy.returnKeyType?.rawValue,
      enablesReturnKeyAutomatically: proxy.enablesReturnKeyAutomatically,
      hasText: hasText
    )
    if appearance != returnKeyAppearance {
      returnKeyAppearance = appearance
      onReturnKeyAppearanceChanged?(appearance)
    }
  }

  // MARK: - Internal Character & Control Key Logic

  private func handleCharacterInput(_ character: String, proxy: UITextDocumentProxy) {
    lastSpaceTimestamp = 0

    // Chinese Pinyin mode: lowercase ASCII letters go directly to Rime on main thread.
    if language == .chinese,
       page == .normal,
       character.count == 1,
       let ascii = character.utf8.first,
       (97...122).contains(ascii),
       let rimeSession
    {
      let snapshot = rimeSession.processKey(Int32(ascii))
      applyRimeSnapshot(snapshot, proxy: proxy)
      return
    }

    // If user types punctuation or uppercase while composing Chinese Pinyin, commit first candidate first.
    if !preedit.isEmpty, let rimeSession {
      let committed = rimeSession.commitComposition()
      applyRimeSnapshot(committed, proxy: proxy)
    }

    // English punctuation auto-correction before inserting trailing punctuation.
    if language == .english,
       preferences.englishPredictions,
       searchSink == nil,
       character.count == 1,
       ".,!?;:".contains(character)
    {
      applyEnglishAutoCorrectionIfNeeded(proxy: proxy)
    }

    insertCommittedText(character, proxy: proxy)

    // Drop single-shot Shift back to lowercase after typing a character.
    if page == .shifted {
      setPage(.normal)
    }

    syncReturnKey(proxy: proxy)
    syncAutoCapitalization(proxy: proxy)
    refreshContextPredictions(using: proxy)
  }

  private func handleSpace(proxy: UITextDocumentProxy) {
    if !preedit.isEmpty, let rimeSession {
      let snapshot = rimeSession.processKey(Int32(UnicodeScalar(" ").value))
      applyRimeSnapshot(snapshot, proxy: proxy)
      isCandidateDrawerExpanded = false
      if preedit.isEmpty {
        refreshChineseContinuations(proxy: proxy)
      }
      return
    }

    let now = ProcessInfo.processInfo.systemUptime
    if language == .english,
       preferences.smartPunctuation,
       searchSink == nil,
       now - lastSpaceTimestamp <= Self.doubleSpaceInterval,
       let before = proxy.documentContextBeforeInput,
       before.hasSuffix(" "),
       let prevChar = before.dropLast().last,
       prevChar.isLetter || prevChar.isNumber
    {
      proxy.deleteBackward()
      insertCommittedText(". ", proxy: proxy)
      lastSpaceTimestamp = 0
      if page == .symbols1 || page == .symbols2 {
        setPage(.normal)
      }
      syncAutoCapitalization(proxy: proxy)
      refreshContextPredictions(using: proxy)
      return
    }

    if language == .english, preferences.englishPredictions, searchSink == nil {
      applyEnglishAutoCorrectionIfNeeded(proxy: proxy)
    }

    insertCommittedText(" ", proxy: proxy)
    lastSpaceTimestamp = now

    if page == .symbols1 || page == .symbols2 {
      setPage(.normal)
    }
    syncAutoCapitalization(proxy: proxy)
    refreshContextPredictions(using: proxy)
  }

  private func handleReturn(proxy: UITextDocumentProxy) {
    lastSpaceTimestamp = 0

    // Return during Chinese Pinyin composition commits the exact raw Latin letters typed.
    if !preedit.isEmpty, let rimeSession {
      let snapshot = rimeSession.commitRawInput()
      applyRimeSnapshot(snapshot, proxy: proxy)
      isCandidateDrawerExpanded = false
      return
    }

    if let sink = searchSink {
      sink.onReturn()
      return
    }

    syncReturnKey(proxy: proxy)

    // Always forward an explicit Return/Send tap to the host app: third-party
    // custom inputs and WebViews often lag on `UITextDocumentProxy.hasText`, and
    // host apps themselves guard against sending genuinely empty messages.
    let wasActionKey = returnKeyAppearance.style.isAction
    proxy.insertText("\n")
    if wasActionKey {
      hasCommittedTextInCurrentField = false
    }
    onDocumentMutated?()
    if page == .symbols1 || page == .symbols2 {
      setPage(.normal)
    }
    syncReturnKey(proxy: proxy)
    syncAutoCapitalization(proxy: proxy)
    refreshContextPredictions(using: proxy)
  }

  private func handleShiftTap() {
    switch page {
    case .normal:
      setPage(.shifted)
    case .shifted, .capslock:
      setPage(.normal)
    case .symbols1, .symbols2:
      break
    }
  }

  private func handleSymbolsToggle() {
    switch page {
    case .symbols1, .symbols2:
      setPage(.normal)
    case .normal, .shifted, .capslock:
      setPage(.symbols1)
    }
  }

  private func handleShiftSymbolsToggle() {
    switch page {
    case .symbols1:
      setPage(.symbols2)
    case .symbols2:
      setPage(.symbols1)
    case .normal, .shifted, .capslock:
      handleShiftTap()
    }
  }

  private func setPage(_ next: KeyboardPage) {
    guard page != next else { return }
    page = next
    onPageChanged?(next)
  }

  // MARK: - Rime & Prediction Helpers

  private func applyRimeSnapshot(_ snapshot: OLRimeSnapshot, proxy: UITextDocumentProxy) {
    if !snapshot.committedText.isEmpty {
      insertCommittedText(snapshot.committedText, proxy: proxy)
    }
    preedit = snapshot.preedit
    rawInput = snapshot.rawInput
    hasMoreCandidates = snapshot.hasNextPage

    if preedit.isEmpty {
      candidates = []
      candidateOrigins = []
      loadedRimeCandidateCount = 0
      isCandidateDrawerExpanded = false
      syncReturnKey(proxy: proxy)
      if !snapshot.committedText.isEmpty {
        refreshChineseContinuations(proxy: proxy)
      }
      return
    }

    syncReturnKey(proxy: proxy)

    let supplementary = predictionEngine.supplementaryCandidates(for: rawInput, chinese: true, limit: 3)
    var seen = Set<String>()
    var merged: [String] = []
    var origins: [CandidateOrigin] = []
    for item in supplementary where seen.insert(item).inserted {
      merged.append(item)
      origins.append(.supplementary(item))
    }
    for (rimeIdx, item) in snapshot.candidates.enumerated() where seen.insert(item).inserted {
      merged.append(item)
      origins.append(.rime(rimeIdx))
    }
    loadedRimeCandidateCount = snapshot.candidates.count
    candidateOrigins = origins
    candidates = merged
  }

  private func resetCompositionState() {
    preedit = ""
    rawInput = ""
    candidates = []
    candidateOrigins = []
    loadedRimeCandidateCount = 0
    hasMoreCandidates = false
    isCandidateDrawerExpanded = false
    lastPredictionKey = nil
  }

  private func refreshContextPredictions(using proxy: UITextDocumentProxy?) {
    guard preedit.isEmpty else { return }
    guard let proxy else {
      lastPredictionKey = nil
      candidates = []
      hasMoreCandidates = false
      return
    }
    if proxy.isSecureTextEntry == true {
      lastPredictionKey = nil
      candidates = []
      hasMoreCandidates = false
      return
    }
    if language == .chinese {
      refreshChineseContinuations(proxy: proxy)
      return
    }
    guard preferences.englishPredictions, searchSink == nil else {
      lastPredictionKey = nil
      candidates = []
      hasMoreCandidates = false
      return
    }
    let context = activeBeforeContext(proxy: proxy)
    let dedupeKey = "en|\(context.suffix(64))"
    if dedupeKey == lastPredictionKey { return }
    lastPredictionKey = dedupeKey

    let input = KeyboardPredictionEngine.EnglishInput.parse(context)
    guard !input.prefix.isEmpty || !input.previousWord.isEmpty else {
      candidates = []
      hasMoreCandidates = false
      return
    }
    let checkerResults = englishCheckerSuggestions(for: input.prefix)
    candidates = predictionEngine.englishCandidates(
      for: input,
      corrections: checkerResults.corrections,
      completions: checkerResults.completions,
      limit: 24
    )
    hasMoreCandidates = false
  }

  private func refreshChineseContinuations(proxy: UITextDocumentProxy) {
    guard preedit.isEmpty, searchSink == nil, proxy.isSecureTextEntry != true else {
      lastPredictionKey = nil
      candidates = []
      hasMoreCandidates = false
      return
    }
    let before = proxy.documentContextBeforeInput ?? ""
    let dedupeKey = "zh|\(before.suffix(32))"
    if dedupeKey == lastPredictionKey { return }
    lastPredictionKey = dedupeKey

    candidates = predictionEngine.chineseCandidates(before: before, limit: 20)
    hasMoreCandidates = false
  }

  private func applyEnglishAutoCorrectionIfNeeded(proxy: UITextDocumentProxy) {
    guard proxy.autocorrectionType != .no, proxy.isSecureTextEntry != true else { return }
    let before = proxy.documentContextBeforeInput ?? ""
    let input = KeyboardPredictionEngine.EnglishInput.parse(before)
    guard (2...32).contains(input.prefix.count) else { return }
    let guesses = englishCheckerSuggestions(for: input.prefix).corrections
    guard let replacement = predictionEngine.autoCorrectionCandidate(for: input, corrections: guesses),
          replacement != input.prefix
    else { return }
    deleteBackward(count: input.prefix.count, proxy: proxy)
    insertCommittedText(replacement, proxy: proxy)
  }

  private func englishCheckerSuggestions(for prefix: String) -> (corrections: [String], completions: [String]) {
    guard (2...28).contains(prefix.count) else { return ([], []) }
    let checker = textChecker ?? UITextChecker()
    textChecker = checker
    let nsPrefix = prefix as NSString
    let fullRange = NSRange(location: 0, length: nsPrefix.length)
    let misspelled = checker.rangeOfMisspelledWord(
      in: prefix,
      range: fullRange,
      startingAt: 0,
      wrap: false,
      language: "en_US"
    )
    let corrections = misspelled.location != NSNotFound
      ? (checker.guesses(forWordRange: misspelled, in: prefix, language: "en_US") ?? [])
      : []
    let completions = checker.completions(forPartialWordRange: fullRange, in: prefix, language: "en_US") ?? []
    return (corrections, completions)
  }

  private func syncAutoCapitalization(proxy: UITextDocumentProxy) {
    guard language == .english,
          preferences.autoCapitalization,
          searchSink == nil,
          page == .normal || page == .shifted,
          proxy.isSecureTextEntry != true
    else { return }

    let capType = proxy.autocapitalizationType ?? .sentences
    let shouldCapitalize: Bool
    switch capType {
    case .none:
      shouldCapitalize = false
    case .allCharacters:
      shouldCapitalize = true
    case .words:
      let before = proxy.documentContextBeforeInput ?? ""
      shouldCapitalize = before.isEmpty || before.last?.isWhitespace == true || before.last?.isNewline == true
    case .sentences:
      let before = proxy.documentContextBeforeInput ?? ""
      let trimmed = before.trimmingCharacters(in: .whitespaces)
      shouldCapitalize = trimmed.isEmpty || trimmed.last.map { ".!?\n".contains($0) } == true
    @unknown default:
      shouldCapitalize = false
    }

    if shouldCapitalize && page == .normal {
      setPage(.shifted)
    } else if !shouldCapitalize && page == .shifted {
      setPage(.normal)
    }
  }

  // MARK: - Text Insertion / Deletion Helpers

  private func activeBeforeContext(proxy: UITextDocumentProxy) -> String {
    if let sink = searchSink { return sink.getText() }
    return proxy.documentContextBeforeInput ?? ""
  }

  private func insertCommittedText(_ text: String, proxy: UITextDocumentProxy) {
    guard !text.isEmpty else { return }
    if let sink = searchSink {
      sink.setText(sink.getText() + text)
      return
    }
    proxy.insertText(text)
    hasCommittedTextInCurrentField = true
    trackedDocumentID = DocumentIdentity.read(from: proxy)
    syncReturnKey(proxy: proxy)
    onDocumentMutated?()
  }

  private func deleteBackward(count: Int, proxy: UITextDocumentProxy) {
    guard count > 0 else { return }
    if let sink = searchSink {
      let current = sink.getText()
      sink.setText(String(current.dropLast(min(count, current.count))))
      return
    }
    for _ in 0..<count {
      proxy.deleteBackward()
    }
    onDocumentMutated?()
  }

  private func dropLastWord(from text: String) -> String {
    let count = lastWordCharacterCount(in: text)
    return String(text.dropLast(min(count, text.count)))
  }

  private func lastWordCharacterCount(in text: String) -> Int {
    guard !text.isEmpty else { return 0 }
    var chars = Array(text)
    var removed = 0
    while let last = chars.last, last.isWhitespace && !last.isNewline {
      chars.removeLast()
      removed += 1
    }
    if let last = chars.last, last.isNewline {
      return max(1, removed + 1)
    }
    while let last = chars.last, !last.isWhitespace && !last.isNewline {
      chars.removeLast()
      removed += 1
      if removed >= 24 { break }
    }
    return max(1, removed)
  }

  private static func makeRimeSession(bundle: Bundle) -> OLRimeSession? {
    guard let sharedDir = bundle.resourceURL?.appendingPathComponent("Rime", isDirectory: true) else {
      return nil
    }
    let appSupport = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
      ?? FileManager.default.temporaryDirectory
    let userDir = appSupport.appendingPathComponent("OpenLessRimeUser", isDirectory: true)
    return try? OLRimeSession(sharedDataPath: sharedDir.path, userDataPath: userDir.path)
  }
}
