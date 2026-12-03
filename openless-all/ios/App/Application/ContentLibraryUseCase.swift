import Combine
import Foundation
import OpenLessShared

@MainActor final class ApplicationStateChannel<Value>: ObservableObject {
  @Published private(set) var state = ApplicationLoadState<Value>()
  private var request: Task<Void, Never>?
  private var revision: UInt64 = 0

  /// A force refresh always replaces the previous request, including during initial loading.
  func load(force: Bool = true, operation: @escaping @MainActor () async throws -> Value) async {
    if !force, state.isLoading { return }
    request?.cancel()
    revision &+= 1
    let current = revision
    state.isLoading = true; state.error = nil; state.revision = current
    let task = Task { @MainActor [weak self] in
      do {
        let value = try await operation()
        try Task.checkCancellation()
        guard let self, self.revision == current else { return }
        self.state.value = value
      } catch is CancellationError {
      } catch {
        guard let self, self.revision == current else { return }
        self.state.error = error.localizedDescription
      }
      guard let self, self.revision == current else { return }
      self.state.isLoading = false
      self.request = nil
    }
    request = task
    await withTaskCancellationHandler { await task.value } onCancel: { task.cancel() }
  }

  func seed(_ value: Value) { state.value = value }
  func cancel() {
    revision &+= 1
    request?.cancel(); request = nil
    state.isLoading = false
  }
}

struct ContentHistorySnapshot: Decodable {
  let history: [CoreHistoryEntry]
  let activity: [CoreActivityDay]
}
struct ContentVocabularySnapshot: Decodable {
  let entries: [CoreVocabularyEntry]
  let total: Int
}
struct ContentMarketSnapshot: Decodable {
  let items: [MarketStyle]
}

struct DeferredContentDeletion: Codable, Equatable {
  enum Kind: String, Codable { case history, vocabulary, style }
  let id: UUID
  let kind: Kind
  let entryID: String
  let commitAfter: Date
}

@MainActor protocol ContentDeletionJournalPort: AnyObject, Sendable {
  func load() throws -> [DeferredContentDeletion]
  func save(_ deletions: [DeferredContentDeletion]) throws
}

@MainActor final class FileContentDeletionJournal: ContentDeletionJournalPort {
  private let url: URL
  init(url: URL) { self.url = url }
  func load() throws -> [DeferredContentDeletion] {
    guard FileManager.default.fileExists(atPath: url.path) else { return [] }
    return try JSONDecoder().decode([DeferredContentDeletion].self, from: Data(contentsOf: url))
  }
  func save(_ deletions: [DeferredContentDeletion]) throws {
    try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
    try JSONEncoder().encode(deletions).write(to: url, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
  }
}

/// Each page owns a request, value and error. A market outage cannot block installed styles.
@MainActor final class ContentLibraryUseCase: ObservableObject {
  let historyState = ApplicationStateChannel<ContentHistorySnapshot>()
  let vocabularyState = ApplicationStateChannel<ContentVocabularySnapshot>()
  let installedStylesState = ApplicationStateChannel<StyleLibrarySnapshot>()
  let marketState = ApplicationStateChannel<ContentMarketSnapshot>()
  let translationState = ApplicationStateChannel<StyleTranslationConfiguration>()
  private let core: any CoreControlPort
  private let journal: any ContentDeletionJournalPort
  private let mailbox: (any ContentMailboxPort)?
  @Published private(set) var keyboardVocabulary = VocabularySnapshot(generation: 0, entries: [])
  @Published private(set) var vocabularyProposals = VocabularyProposals(generation: 0, proposals: [])
  private var vocabularyProjectionID = UUID()
  private var isClosed = false
  @Published private(set) var pendingDeletions: [DeferredContentDeletion]
  @Published private(set) var deletionError: String?
  private var deletionTask: Task<Void, Never>?
  private var flushing = false
  private var savingVocabulary = false
  private var marketCache: [String: (Date, ContentMarketSnapshot)] = [:]
  var onCapabilitiesChanged: (@MainActor () async throws -> Void)?

  init(core: any CoreControlPort, journal: any ContentDeletionJournalPort,
    mailbox: (any ContentMailboxPort)? = nil) throws {
    self.core = core; self.journal = journal; self.mailbox = mailbox
    pendingDeletions = try journal.load()
    scheduleDeletionFlush()
  }

  func refreshKeyboardVocabulary() async throws {
    guard !isClosed else { throw CancellationError() }
    let id = UUID(); vocabularyProjectionID = id
    let snapshot = try VocabularySnapshot.decode(await core.control([
      "action": "vocabularyBridge", "request": ["command": "snapshot"]]))
    let proposals = try JSONDecoder().decode(VocabularyProposals.self, from: await core.control([
      "action": "vocabularyBridge", "request": ["command": "proposals"]]))
    try proposals.validate()
    guard vocabularyProjectionID == id, snapshot.generation == proposals.generation else { throw ContractError.invalidTransition }
    try mailbox?.publishVocabulary(snapshot, proposals: proposals)
    keyboardVocabulary = snapshot; vocabularyProposals = proposals
  }
  func invalidateConnection() {
    isClosed = true; vocabularyProjectionID = UUID()
    deletionTask?.cancel(); deletionTask = nil
    onCapabilitiesChanged = nil
    historyState.cancel(); vocabularyState.cancel(); installedStylesState.cancel()
    marketState.cancel(); translationState.cancel()
  }
  func applyVocabularyDecision(_ decision: VocabularyDecision) async throws {
    guard decision.expectedGeneration == vocabularyProposals.generation else { throw ContractError.invalidTransition }
    var request: [String: Any] = ["command": decision.action.rawValue]
    if decision.action != .dismiss {
      guard let id = decision.proposalID, vocabularyProposals.visible().contains(where: { $0.id == id }) else {
        throw ContractError.invalidTransition
      }
      request["id"] = id
    }
    if decision.action == .accept { request["expectedGeneration"] = decision.expectedGeneration }
    _ = try await core.control(["action": "vocabularyBridge", "request": request])
    try await refreshKeyboardVocabulary()
    await refreshVocabulary()
  }

  func refreshHistory(force: Bool = true) async {
    await historyState.load(force: force) { [core] in
      try JSONDecoder().decode(ContentHistorySnapshot.self, from: await core.control(["action": "library"]))
    }
  }
  func searchHistory(_ query: String) async {
    let activity = historyState.state.value?.activity ?? []
    await historyState.load { [core] in
      struct Search: Decodable { let entries: [CoreHistoryEntry] }
      let result = try JSONDecoder().decode(Search.self,
        from: await core.control(["action": "searchHistory", "query": query]))
      return ContentHistorySnapshot(history: result.entries, activity: activity)
    }
  }
  func historyDetail(_ id: String) async throws -> CoreHistoryEntry {
    try JSONDecoder().decode(CoreHistoryEntry.self, from: await core.control(["action": "historyDetail", "id": id]))
  }
  func installStyle(_ id: String) async throws {
    _ = try await core.control(["action": "marketplaceInstall", "id": id])
    await refreshInstalledStyles()
    try await onCapabilitiesChanged?()
  }
  func setStyleEnabled(_ id: String, enabled: Bool) async throws {
    _ = try await core.control(["action": "setStyleEnabled", "id": id, "enabled": enabled])
    await refreshInstalledStyles()
    try await onCapabilitiesChanged?()
  }
  func activateStyle(_ id: String) async throws {
    _ = try await core.control(["action": "activateStyle", "id": id])
    await refreshInstalledStyles()
    try await onCapabilitiesChanged?()
  }
  func changeTranslationTargets(action: String, target: String? = nil, targets: [String]? = nil) async throws {
    guard ["addTranslationTarget", "deleteTranslationTarget", "reorderTranslationTargets", "selectTranslationTarget"]
      .contains(action) else { throw ContractError.invalidTransition }
    var payload: [String: Any] = ["action": action]
    if let target { payload["target"] = target }
    if let targets { payload["targets"] = targets }
    _ = try await core.control(payload)
    await refreshTranslation()
    try await onCapabilitiesChanged?()
  }
  func refreshVocabulary(query: String = "", source: VocabularySource = .all, force: Bool = true) async {
    await vocabularyState.load(force: force) { [core] in
      try JSONDecoder().decode(ContentVocabularySnapshot.self,
        from: await core.control(VocabularySelection(query: query, source: source).request(offset: 0)))
    }
  }
  func refreshInstalledStyles(force: Bool = true) async {
    await installedStylesState.load(force: force) { [core] in
      try JSONDecoder().decode(StyleLibrarySnapshot.self, from: await core.control(["action": "styleLibrary"]))
    }
  }
  func refreshTranslation(force: Bool = true) async {
    await translationState.load(force: force) { [core] in
      try JSONDecoder().decode(StyleTranslationConfiguration.self,
        from: await core.control(["action": "translationConfiguration"]))
    }
  }
  func refreshMarket(query: String = "", force: Bool = true) async {
    let query = query.trimmingCharacters(in: .whitespacesAndNewlines)
    if let (date, cached) = marketCache[query], Date().timeIntervalSince(date) < 120 {
      marketState.seed(cached)
    }
    await marketState.load(force: force) { [weak self, core] in
      for attempt in 0..<3 {
        do {
          let value = try JSONDecoder().decode(ContentMarketSnapshot.self,
            from: await core.control(["action": "marketplaceList", "query": query, "limit": 50]))
          try Task.checkCancellation()
          if let self {
            if self.marketCache.count >= 8 { self.marketCache.removeAll() }
            self.marketCache[query] = (Date(), value)
          }
          return value
        } catch is CancellationError { throw CancellationError() }
        catch {
          if attempt == 2 { throw error }
          try await Task.sleep(for: .milliseconds(200 * (1 << attempt)))
        }
      }
      throw ApplicationFailure.emptyResult
    }
  }

  func saveVocabulary(phrase: String, entryID: String? = nil) async throws {
    guard !savingVocabulary else { throw ApplicationFailure.busy }
    let phrase = phrase.trimmingCharacters(in: .whitespacesAndNewlines).precomposedStringWithCanonicalMapping
    guard VocabularyInput.validationMessage(phrase) == nil,
      !phrase.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) })
    else { throw ApplicationFailure.invalidVocabulary }
    savingVocabulary = true
    defer { savingVocabulary = false }
    // Search the entire dictionary, not just the currently filtered UI page.
    var offset = 0
    let key = phrase.folding(options: [.caseInsensitive], locale: Locale(identifier: "en_US_POSIX"))
    while true {
      let page = try JSONDecoder().decode(ContentVocabularySnapshot.self,
        from: await core.control(VocabularySelection().request(offset: offset)))
      if page.entries.contains(where: {
        $0.id != entryID && $0.phrase.precomposedStringWithCanonicalMapping
          .folding(options: [.caseInsensitive], locale: Locale(identifier: "en_US_POSIX")) == key
      }) { throw ApplicationFailure.duplicateVocabulary }
      offset += page.entries.count
      if offset >= page.total { break }
      guard !page.entries.isEmpty else { throw ApplicationFailure.emptyResult }
      try Task.checkCancellation()
    }
    let data = try await core.control(VocabularyInput.saveRequest(phrase, entryID: entryID))
    if entryID == nil {
      struct Added: Decodable { let entry: CoreVocabularyEntry? }
      guard try JSONDecoder().decode(Added.self, from: data).entry != nil else {
        throw ApplicationFailure.duplicateVocabulary
      }
    }
    await refreshVocabulary()
    if mailbox != nil { try await refreshKeyboardVocabulary() }
  }

  @discardableResult func deferDeletion(_ kind: DeferredContentDeletion.Kind, entryID: String,
    undoSeconds: TimeInterval = 5) throws -> UUID {
    guard !pendingDeletions.contains(where: { $0.kind == kind && $0.entryID == entryID }) else {
      throw ApplicationFailure.busy
    }
    let deletion = DeferredContentDeletion(id: UUID(), kind: kind, entryID: entryID,
      commitAfter: Date().addingTimeInterval(max(0, undoSeconds)))
    let next = pendingDeletions + [deletion]
    try journal.save(next) // Persist the intent before presenting an undo affordance.
    pendingDeletions = next
    scheduleDeletionFlush()
    return deletion.id
  }
  func undoDeletion(_ id: UUID) throws {
    guard !flushing else { throw ApplicationFailure.busy }
    let next = pendingDeletions.filter { $0.id != id }
    try journal.save(next)
    pendingDeletions = next
    scheduleDeletionFlush()
  }

  /// Call before suspension under the bootstrap's finite background-task assertion.
  /// Failed commits remain durably journaled and are retried on next activation.
  func flushPendingDeletions(force: Bool = true) async throws {
    guard !flushing else { throw ApplicationFailure.busy }
    flushing = true
    deletionTask?.cancel(); deletionTask = nil
    defer { flushing = false }
    for deletion in pendingDeletions where force || deletion.commitAfter <= Date() {
      let action: String
      switch deletion.kind {
      case .history: action = "deleteHistory"
      case .vocabulary: action = "removeVocabulary"
      case .style: action = "removeStyle"
      }
      _ = try await core.control(["action": action, "id": deletion.entryID])
      let next = pendingDeletions.filter { $0.id != deletion.id }
      try journal.save(next)
      pendingDeletions = next
      switch deletion.kind {
      case .history:
        if let value = historyState.state.value {
          historyState.seed(ContentHistorySnapshot(history: value.history.filter { $0.id != deletion.entryID }, activity: value.activity))
        }
      case .vocabulary:
        if let value = vocabularyState.state.value {
          let entries = value.entries.filter { $0.id != deletion.entryID }
          vocabularyState.seed(ContentVocabularySnapshot(entries: entries,
            total: max(0, value.total - (value.entries.count - entries.count))))
        }
        if mailbox != nil, !isClosed { try await refreshKeyboardVocabulary() }
      case .style:
        if let value = installedStylesState.state.value {
          installedStylesState.seed(value.replacing(packs: value.packs.filter { $0.id != deletion.entryID }))
        }
        try await onCapabilitiesChanged?()
      }
    }
  }
  private func scheduleDeletionFlush() {
    deletionTask?.cancel(); deletionTask = nil
    guard let deadline = pendingDeletions.map(\.commitAfter).min() else { return }
    deletionTask = Task { @MainActor [weak self] in
      do {
        try await Task.sleep(for: .seconds(max(0, deadline.timeIntervalSinceNow)))
        self?.deletionTask = nil // Do not cancel the task that is about to commit.
        try await self?.flushPendingDeletions(force: false)
        self?.deletionError = nil
        self?.scheduleDeletionFlush()
      } catch { self?.deletionError = error.localizedDescription }
    }
  }
}
