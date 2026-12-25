import Combine
import Foundation
import OpenLessShared

/// Single-responsibility UseCase managing History, Activity Stats, Vocabulary, Installed Styles,
/// Style Marketplace, and Translation Targets.
/// Each domain owns an independent `ApplicationLoadState` channel with monotonic revision guards
/// and independent `Task` cancellation so loading/errors never block or bleed across screens.
@MainActor
final class ContentLibraryUseCase: ObservableObject {
  enum DeferredDeletionKind: Equatable, Sendable {
    case history(ids: [String])
    case vocabulary(ids: [String])
  }

  struct PendingDeletion: Identifiable, Equatable, Sendable {
    let id: UUID
    let kind: DeferredDeletionKind
    let label: String
  }

  // MARK: - Independent Domain State Channels

  @Published private(set) var historyState = ApplicationLoadState<[CoreHistoryEntry]>()
  @Published private(set) var activityState = ApplicationLoadState<CoreActivityStats>()
  @Published private(set) var vocabularyState = ApplicationLoadState<[CoreVocabularyEntry]>()
  @Published private(set) var activeVocabularyGroupID: String?
  @Published private(set) var vocabularyGroups: [CoreVocabularyGroup] = []
  @Published private(set) var builtinVocabularyPresets: [CoreVocabularyGroup] = []
  @Published private(set) var correctionsState = ApplicationLoadState<[CoreCorrectionEntry]>()
  @Published private(set) var installedStylesState = ApplicationLoadState<StyleLibrarySnapshot>()
  @Published private(set) var marketState = ApplicationLoadState<[MarketStyle]>()
  @Published private(set) var translationState = ApplicationLoadState<StyleTranslationConfiguration>()
  @Published private(set) var pendingDeletions: [PendingDeletion] = []
  @Published private(set) var deletionError: String?

  var onLibraryCapabilitiesChanged: (@MainActor ([InstalledStyle]?, String?, [String]?, String?) -> Void)?
  var onActiveStyleChanged: (@MainActor () async -> Void)?

  private let core: any CoreControlPort
  private let mailbox: any ContentMailboxPort

  private var historyTask: Task<Void, Never>?
  private var activityTask: Task<Void, Never>?
  private var vocabularyTask: Task<Void, Never>?
  private var correctionsTask: Task<Void, Never>?
  private var stylesTask: Task<Void, Never>?
  private var marketTask: Task<Void, Never>?
  private var translationTask: Task<Void, Never>?

  private var marketLastFetchedAt: Date?
  private var marketLastCacheKey: String?
  private var failedMarketRequest: (query: String, category: String?, sort: String)?
  private let marketCacheTTL: TimeInterval = 180
  private var vocabularySyncGeneration: UInt64 = 0
  private var vocabularyGroupsRevision: UInt64 = 0
  private var lastHistoryQuery: String?
  private var lastHistoryFromDate: Date?
  private var lastHistoryToDate: Date?

  private var deferredTasks: [UUID: Task<Void, Never>] = [:]
  private var deletionCommits: [UUID: Task<Void, Never>] = [:]
  @Published private var hiddenHistoryIDs: Set<String> = []
  @Published private var hiddenVocabularyIDs: Set<String> = []

  init(core: any CoreControlPort, mailbox: any ContentMailboxPort) {
    self.core = core
    self.mailbox = mailbox
  }

  deinit {
    historyTask?.cancel()
    activityTask?.cancel()
    vocabularyTask?.cancel()
    correctionsTask?.cancel()
    stylesTask?.cancel()
    marketTask?.cancel()
    translationTask?.cancel()
  }

  // MARK: - Filtered Visible Snapshots (Respecting Undoable Deferred Deletions)

  var visibleHistory: [CoreHistoryEntry] {
    (historyState.value ?? []).filter { !hiddenHistoryIDs.contains($0.id) }
  }

  var visibleVocabulary: [CoreVocabularyEntry] {
    (vocabularyState.value ?? []).filter { !hiddenVocabularyIDs.contains($0.id) }
  }

  var activeVocabularyGroup: CoreVocabularyGroup? {
    guard let id = activeVocabularyGroupID else { return nil }
    return vocabularyGroups.first { $0.id == id }
  }

  // MARK: - History & Activity Channel

  func loadHistory(
    limit: Int = 100,
    offset: Int = 0,
    query: String? = nil,
    fromDate: Date? = nil,
    toDate: Date? = nil
  ) async {
    if let fromDate, let toDate, fromDate > toDate {
      historyState.error = ApplicationFailure.invalidDateRange.localizedDescription
      return
    }

    historyTask?.cancel()
    historyState.revision &+= 1
    let revision = historyState.revision
    historyState.isLoading = true
    historyState.error = nil
    lastHistoryQuery = query
    lastHistoryFromDate = fromDate
    lastHistoryToDate = toDate

    let calendar = Calendar.current
    let pageLimit = max(1, limit)
    let trimmedQuery = query?.trimmingCharacters(in: .whitespacesAndNewlines)
    let normalizedQuery = (trimmedQuery?.isEmpty == false) ? trimmedQuery : nil
    let fromDateISO = fromDate.map { HistoryFormatting.isoString(calendar.startOfDay(for: $0)) }
    let toDateExclusiveISO = toDate
      .flatMap { calendar.date(byAdding: .day, value: 1, to: calendar.startOfDay(for: $0)) }
      .map(HistoryFormatting.isoString)

    let task = Task { @MainActor [weak self] in
      guard let self else { return }
      func makePayload(pageOffset: Int) -> [String: Any] {
        var payload: [String: Any] = ["limit": pageLimit, "offset": pageOffset]
        if let normalizedQuery { payload["query"] = normalizedQuery }
        if let fromDateISO { payload["fromDate"] = fromDateISO }
        if let toDateExclusiveISO { payload["toDateExclusive"] = toDateExclusiveISO }
        return payload
      }
      do {
        let firstData = try await self.core.send(action: "listHistory", payload: makePayload(pageOffset: offset))
        try Task.checkCancellation()
        guard self.historyState.revision == revision else { return }
        let firstPage = try Self.decodeHistoryList(from: firstData)

        var collected = firstPage.entries
        if offset == 0, var targetTotal = firstPage.total, targetTotal > collected.count, !firstPage.entries.isEmpty {
          var seenIDs = Set(collected.map(\.id))
          var nextOffset = firstPage.entries.count
          var remainingPages = 100
          while nextOffset < targetTotal && remainingPages > 0 {
            remainingPages -= 1
            let nextData = try await self.core.send(action: "listHistory", payload: makePayload(pageOffset: nextOffset))
            try Task.checkCancellation()
            guard self.historyState.revision == revision else { return }
            let nextPage = try Self.decodeHistoryList(from: nextData)
            if nextPage.entries.isEmpty { break }
            for entry in nextPage.entries where seenIDs.insert(entry.id).inserted {
              collected.append(entry)
            }
            nextOffset += nextPage.entries.count
            if let latestTotal = nextPage.total {
              targetTotal = min(targetTotal, latestTotal)
            }
          }
        }

        let sorted = HistoryFormatting.newestFirst(collected)
        if offset > 0, let existing = self.historyState.value {
          let existingIDs = Set(existing.map(\.id))
          self.historyState.value = existing + sorted.filter { !existingIDs.contains($0.id) }
        } else {
          self.historyState.value = sorted
        }
        self.historyState.error = nil
      } catch is CancellationError {
        return
      } catch {
        guard self.historyState.revision == revision else { return }
        self.historyState.error = error.localizedDescription
      }
      if self.historyState.revision == revision {
        self.historyState.isLoading = false
      }
    }
    historyTask = task
    await task.value
  }

  func reloadHistoryPreservingFilter() async {
    await loadHistory(
      query: lastHistoryQuery,
      fromDate: lastHistoryFromDate,
      toDate: lastHistoryToDate
    )
  }

  func loadActivityStats() async {
    activityTask?.cancel()
    activityState.revision &+= 1
    let revision = activityState.revision
    activityState.isLoading = true
    activityState.error = nil

    let task = Task { @MainActor [weak self] in
      guard let self else { return }
      do {
        let data = try await self.core.send(action: "getActivityStats", payload: [:])
        try Task.checkCancellation()
        guard self.activityState.revision == revision else { return }
        let stats = try Self.decodeActivityStats(from: data)
        self.activityState.value = stats
        self.activityState.error = nil
      } catch is CancellationError {
        return
      } catch {
        guard self.activityState.revision == revision else { return }
        self.activityState.error = error.localizedDescription
      }
      if self.activityState.revision == revision {
        self.activityState.isLoading = false
      }
    }
    activityTask = task
    await task.value
  }

  func getHistoryAudioPath(id: String) async -> URL? {
    guard let data = try? await core.send(action: "getHistoryAudioPath", payload: ["id": id]),
          let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
          let path = (object["path"] as? String) ?? (object["audioPath"] as? String),
          !path.isEmpty
    else {
      return nil
    }
    return URL(fileURLWithPath: path)
  }

  func repolishHistory(id: String, stylePackID: String) async throws -> String {
    let data = try await core.send(action: "repolishHistory", payload: [
      "id": id,
      "stylePackId": stylePackID,
    ])
    struct EntryWrapper: Decodable { let entry: CoreHistoryEntry }
    if let wrapped = try? JSONDecoder().decode(EntryWrapper.self, from: data),
       !wrapped.entry.displayText.isEmpty
    {
      await loadHistory()
      return wrapped.entry.displayText
    }
    guard let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
          let text = (object["finalText"] as? String) ?? (object["text"] as? String),
          !text.isEmpty
    else {
      throw ApplicationFailure.emptyResult
    }
    await loadHistory()
    return text
  }

  func retranscribeHistory(id: String) async throws -> String {
    let data = try await core.send(action: "retranscribeHistory", payload: ["id": id])
    struct EntryWrapper: Decodable { let entry: CoreHistoryEntry }
    if let wrapped = try? JSONDecoder().decode(EntryWrapper.self, from: data) {
      await loadHistory()
      return wrapped.entry.displayText
    }
    guard let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
          let text = (object["finalText"] as? String) ?? (object["rawText"] as? String) ?? (object["text"] as? String)
    else {
      throw ApplicationFailure.emptyResult
    }
    await loadHistory()
    return text
  }

  func clearAllHistory() async throws {
    historyTask?.cancel()
    historyState.revision &+= 1
    historyState.isLoading = false
    await flushPendingDeletionsImmediately()
    _ = try await core.send(action: "clearHistory", payload: [:])
    historyState.value = []
    hiddenHistoryIDs.removeAll()
  }

  // MARK: - Vocabulary Channel (Case-Insensitive Dedup + Length Validation + Keyboard Snapshot)

  func loadVocabulary(
    query: String? = nil,
    source: VocabularySource = .all,
    limit: Int = 500,
    offset: Int = 0
  ) async {
    vocabularyTask?.cancel()
    vocabularyState.revision &+= 1
    let revision = vocabularyState.revision
    vocabularyState.isLoading = true
    vocabularyState.error = nil

    var selection = VocabularySelection()
    selection.query = query?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    selection.source = source

    let task = Task { @MainActor [weak self] in
      guard let self else { return }
      do {
        let data = try await self.core.control(selection.request(offset: offset, limit: limit))
        try Task.checkCancellation()
        guard self.vocabularyState.revision == revision else { return }
        let entries = try Self.decodeVocabularyList(from: data)
        self.vocabularyState.value = entries
        self.vocabularyState.error = nil
      } catch is CancellationError {
        return
      } catch {
        guard self.vocabularyState.revision == revision else { return }
        self.vocabularyState.error = error.localizedDescription
      }
      if self.vocabularyState.revision == revision {
        self.vocabularyState.isLoading = false
      }
    }
    vocabularyTask = task
    await task.value
    if vocabularyState.revision == revision {
      await loadVocabularyGroups()
    }
  }

  func loadVocabularyGroups() async {
    vocabularyGroupsRevision &+= 1
    let revision = vocabularyGroupsRevision
    guard let data = try? await core.send(action: "listVocabularyGroups", payload: [:]),
          vocabularyGroupsRevision == revision,
          let snapshot = try? JSONDecoder().decode(CoreVocabularyGroupsSnapshot.self, from: data)
    else {
      return
    }
    activeVocabularyGroupID = snapshot.activeGroupId
    vocabularyGroups = snapshot.groups
    builtinVocabularyPresets = snapshot.builtinPresets
  }

  func selectVocabularyGroup(id: String?) async throws {
    var payload: [String: Any] = [:]
    if let id, !id.isEmpty {
      payload["id"] = id
    }
    let data = try await core.send(action: "setActiveVocabularyGroup", payload: payload)
    if let snapshot = try? JSONDecoder().decode(CoreVocabularyGroupsSnapshot.self, from: data) {
      activeVocabularyGroupID = snapshot.activeGroupId
      vocabularyGroups = snapshot.groups
      builtinVocabularyPresets = snapshot.builtinPresets
    } else {
      activeVocabularyGroupID = id
    }
    try? await syncVocabularyToKeyboard()
  }

  func saveVocabularyGroup(
    id: String?,
    name: String,
    phrases: [String],
    activate: Bool = true
  ) async throws {
    var payload: [String: Any] = [
      "name": name.trimmingCharacters(in: .whitespacesAndNewlines),
      "phrases": phrases,
      "activate": activate,
    ]
    if let id, !id.isEmpty {
      payload["id"] = id
    }
    _ = try await core.send(action: "saveVocabularyGroup", payload: payload)
    await loadVocabularyGroups()
    try await syncVocabularyToKeyboard()
  }

  func deleteVocabularyGroup(id: String) async throws {
    _ = try await core.send(action: "deleteVocabularyGroup", payload: ["id": id])
    await loadVocabularyGroups()
    try await syncVocabularyToKeyboard()
  }

  func appendPhraseToActiveGroup(_ phrase: String) async throws {
    let normalized = VocabularyInput.normalized(phrase)
    if normalized.count > VocabularyInput.maxCharacters || VocabularyInput.validationMessage(normalized) != nil {
      throw ApplicationFailure.invalidVocabulary
    }
    guard let group = activeVocabularyGroup else {
      try await saveVocabulary(phrase: normalized, editingID: nil, source: .manual)
      return
    }
    let lower = normalized.lowercased()
    if group.phrases.contains(where: { $0.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() == lower }) {
      throw ApplicationFailure.duplicateVocabulary
    }
    _ = try await core.send(action: "appendVocabularyGroupPhrases", payload: [
      "groupId": group.id,
      "phrase": normalized,
    ])
    await loadVocabularyGroups()
    try await syncVocabularyToKeyboard()
  }

  func removePhraseFromActiveGroup(_ phrase: String) async throws {
    guard let group = activeVocabularyGroup else { return }
    _ = try await core.send(action: "removeVocabularyGroupPhrase", payload: [
      "groupId": group.id,
      "phrase": phrase,
    ])
    await loadVocabularyGroups()
    try await syncVocabularyToKeyboard()
  }

  func saveVocabulary(phrase: String, editingID: String? = nil, source: VocabularySource = .manual) async throws {
    let normalized = VocabularyInput.normalized(phrase)
    if normalized.count > VocabularyInput.maxCharacters || VocabularyInput.validationMessage(normalized) != nil {
      throw ApplicationFailure.invalidVocabulary
    }
    let existing = visibleVocabulary
    if VocabularyInput.isDuplicate(normalized, in: existing, excludingID: editingID) {
      throw ApplicationFailure.duplicateVocabulary
    }

    _ = try await core.control(VocabularyInput.saveRequest(normalized, entryID: editingID, source: source))
    await loadVocabulary()
    try await syncVocabularyToKeyboard()
  }

  func setVocabularyEnabled(id: String, enabled: Bool) async throws {
    vocabularyTask?.cancel()
    vocabularyState.revision &+= 1
    vocabularyState.isLoading = false
    let previous = vocabularyState.value
    if var entries = vocabularyState.value, let index = entries.firstIndex(where: { $0.id == id }) {
      entries[index] = entries[index].replacing(enabled: enabled)
      vocabularyState.value = entries
    }
    do {
      _ = try await core.send(action: "setVocabularyEnabled", payload: [
        "id": id,
        "enabled": enabled,
      ])
      try await syncVocabularyToKeyboard()
    } catch {
      vocabularyState.value = previous
      throw error
    }
  }

  func clearAllVocabulary() async throws {
    vocabularyTask?.cancel()
    vocabularyState.revision &+= 1
    vocabularyState.isLoading = false
    await flushPendingDeletionsImmediately()
    _ = try await core.send(action: "clearVocabulary", payload: [:])
    vocabularyState.value = []
    hiddenVocabularyIDs.removeAll()
    try await syncVocabularyToKeyboard()
  }

  func syncVocabularyToKeyboard() async throws {
    try Task.checkCancellation()
    // Seed from the last published snapshot so generations survive app restarts.
    let publishedGeneration = try mailbox.currentVocabularyGeneration()
    vocabularySyncGeneration = max(vocabularySyncGeneration, publishedGeneration) &+ 1
    let generation = vocabularySyncGeneration
    if let data = try? await core.send(action: "exportKeyboardVocabularySnapshot", payload: [:]) {
      try Task.checkCancellation()
      guard generation == vocabularySyncGeneration else { return }
      if let coreSnapshot = try? VocabularySnapshot.decode(data) {
        vocabularySyncGeneration = max(generation, coreSnapshot.generation)
        try mailbox.publishVocabulary(VocabularySnapshot(
          generation: vocabularySyncGeneration,
          entries: coreSnapshot.entries,
          scope: coreSnapshot.scope
        ))
        return
      }
      struct CorePhrasesExport: Decodable { let phrases: [String] }
      if let exported = try? JSONDecoder().decode(CorePhrasesExport.self, from: data) {
        let entries = exported.phrases.enumerated().map { idx, phrase in
          CoreVocabularyEntry(id: "core-\(idx)-\(phrase.hashValue)", phrase: phrase, enabled: true)
        }
        let snapshot = VocabularyBridge.makeSnapshot(from: entries, generation: generation)
        try mailbox.publishVocabulary(snapshot)
        return
      }
    }
    try Task.checkCancellation()
    guard generation == vocabularySyncGeneration else { return }
    let snapshot = VocabularyBridge.makeSnapshot(
      from: visibleVocabulary,
      generation: generation
    )
    try mailbox.publishVocabulary(snapshot)
  }

  // MARK: - Correction Rules Channel (Shared Decode/Refresh for UI & Keyboard Mailbox)

  func loadCorrections() async {
    correctionsTask?.cancel()
    correctionsState.revision &+= 1
    let revision = correctionsState.revision
    correctionsState.isLoading = true
    correctionsState.error = nil

    let task = Task { @MainActor [weak self] in
      guard let self else { return }
      do {
        let data = try await self.core.send(action: "listCorrections", payload: [:])
        try Task.checkCancellation()
        guard self.correctionsState.revision == revision else { return }
        let entries = try Self.decodeCorrectionList(from: data)
        self.correctionsState.value = entries
        self.correctionsState.error = nil
        try? self.mailbox.publishCorrectionRules(Self.makeCorrectionRuleSnapshot(from: entries))
      } catch is CancellationError {
        return
      } catch {
        guard self.correctionsState.revision == revision else { return }
        self.correctionsState.error = error.localizedDescription
      }
      if self.correctionsState.revision == revision {
        self.correctionsState.isLoading = false
      }
    }
    correctionsTask = task
    await task.value
  }

  func saveCorrection(
    pattern: String,
    replacement: String,
    editingID: String? = nil,
    enabled: Bool = true,
    isRegex: Bool? = nil
  ) async throws {
    var payload: [String: Any] = [
      "pattern": pattern.trimmingCharacters(in: .whitespacesAndNewlines),
      "replacement": replacement.trimmingCharacters(in: .whitespacesAndNewlines),
      "enabled": enabled,
    ]
    if let editingID, !editingID.isEmpty {
      payload["id"] = editingID
    }
    if let isRegex {
      payload["isRegex"] = isRegex
    }
    _ = try await core.send(action: "saveCorrection", payload: payload)
    await loadCorrections()
  }

  func deleteCorrections(ids: [String]) async throws {
    guard !ids.isEmpty else { return }
    _ = try await core.send(action: "deleteCorrection", payload: ["ids": ids])
    await loadCorrections()
  }

  // MARK: - Undoable Deferred Deletions (Flushed Immediately on Background)

  @discardableResult
  func scheduleDeleteHistory(
    ids: [String],
    delay: TimeInterval? = 4.2,
    hideImmediately: Bool = true
  ) -> UUID {
    let unique = Array(Set(ids))
    guard !unique.isEmpty else { return UUID() }
    if hideImmediately {
      hiddenHistoryIDs.formUnion(unique)
    }
    return enqueueDeferredDeletion(
      kind: .history(ids: unique),
      label: unique.count == 1 ? "已删除记录" : "已删除 \(unique.count) 条记录",
      delay: delay
    )
  }

  func hideScheduledHistory(ids: [String]) {
    let pendingIDs = Set(pendingDeletions.flatMap { deletion -> [String] in
      if case .history(let ids) = deletion.kind { return ids }
      return []
    })
    let valid = ids.filter { pendingIDs.contains($0) }
    if !valid.isEmpty {
      hiddenHistoryIDs.formUnion(valid)
    }
  }

  @discardableResult
  func scheduleDeleteVocabulary(
    ids: [String],
    delay: TimeInterval? = 4.2,
    hideImmediately: Bool = true
  ) -> UUID {
    let unique = Array(Set(ids))
    guard !unique.isEmpty else { return UUID() }
    if hideImmediately {
      hiddenVocabularyIDs.formUnion(unique)
    }
    return enqueueDeferredDeletion(
      kind: .vocabulary(ids: unique),
      label: unique.count == 1 ? "已删除词条" : "已删除 \(unique.count) 个词条",
      delay: delay
    )
  }

  func hideScheduledVocabulary(ids: [String]) {
    let pendingIDs = Set(pendingDeletions.flatMap { deletion -> [String] in
      if case .vocabulary(let ids) = deletion.kind { return ids }
      return []
    })
    let valid = ids.filter { pendingIDs.contains($0) }
    if !valid.isEmpty {
      hiddenVocabularyIDs.formUnion(valid)
    }
  }

  func undoPendingDeletion(id: UUID) {
    deferredTasks[id]?.cancel()
    deferredTasks.removeValue(forKey: id)
    guard let index = pendingDeletions.firstIndex(where: { $0.id == id }) else { return }
    let removed = pendingDeletions.remove(at: index)
    switch removed.kind {
    case .history(let ids):
      hiddenHistoryIDs.subtract(ids)
    case .vocabulary(let ids):
      hiddenVocabularyIDs.subtract(ids)
    }
  }

  func flushPendingDeletionsImmediately() async {
    let inFlight = Array(deletionCommits.keys)
    for id in inFlight + pendingDeletions.map(\.id) {
      guard !Task.isCancelled else { return }
      await commitPendingDeletion(id: id)
    }
  }

  func commitPendingDeletion(id: UUID) async {
    if let inFlight = deletionCommits[id] {
      await inFlight.value
      return
    }
    guard let index = pendingDeletions.firstIndex(where: { $0.id == id }) else { return }
    let item = pendingDeletions.remove(at: index)
    deferredTasks.removeValue(forKey: id)?.cancel()
    // Once the Undo window is closed, finish settling the mutation even if its caller
    // gets cancelled while CoreHost is committing it.
    let commit = Task {
      await commitDeletion(item)
      deletionCommits.removeValue(forKey: id)
    }
    deletionCommits[id] = commit
    await commit.value
  }

  private func enqueueDeferredDeletion(
    kind: DeferredDeletionKind,
    label: String,
    delay: TimeInterval?
  ) -> UUID {
    let id = UUID()
    let pending = PendingDeletion(id: id, kind: kind, label: label)
    pendingDeletions.append(pending)
    deletionError = nil

    if let delay {
      deferredTasks[id] = Task { @MainActor [weak self] in
        let ns = UInt64(max(0.1, delay) * 1_000_000_000)
        try? await Task.sleep(nanoseconds: ns)
        guard !Task.isCancelled, let self else { return }
        await self.commitPendingDeletion(id: id)
      }
    }
    return id
  }

  private func commitDeletion(_ item: PendingDeletion) async {
    do {
      switch item.kind {
      case .history(let ids):
        _ = try await core.send(action: "deleteHistory", payload: ["ids": ids])
        historyState.value?.removeAll { ids.contains($0.id) }
        hiddenHistoryIDs.subtract(ids)
      case .vocabulary(let ids):
        _ = try await core.send(action: "deleteVocabulary", payload: ["ids": ids])
        vocabularyState.value?.removeAll { ids.contains($0.id) }
        hiddenVocabularyIDs.subtract(ids)
        try? await syncVocabularyToKeyboard()
      }
      deletionError = nil
    } catch {
      // Restore hidden items on persistence error so UI never diverges from CoreHost.
      switch item.kind {
      case .history(let ids): hiddenHistoryIDs.subtract(ids)
      case .vocabulary(let ids): hiddenVocabularyIDs.subtract(ids)
      }
      deletionError = error.localizedDescription
    }
  }

  // MARK: - Installed Styles Channel

  func loadInstalledStyles() async {
    stylesTask?.cancel()
    installedStylesState.revision &+= 1
    let revision = installedStylesState.revision
    installedStylesState.isLoading = true
    installedStylesState.error = nil

    let task = Task { @MainActor [weak self] in
      guard let self else { return }
      do {
        let data = try await self.core.send(action: "listStylePacks", payload: [:])
        try Task.checkCancellation()
        guard self.installedStylesState.revision == revision else { return }
        let snapshot = try Self.decodeStyleLibrary(from: data)
        self.installedStylesState.value = snapshot
        self.installedStylesState.error = nil
        self.notifyCapabilitiesProjection()
      } catch is CancellationError {
        return
      } catch {
        guard self.installedStylesState.revision == revision else { return }
        self.installedStylesState.error = error.localizedDescription
      }
      if self.installedStylesState.revision == revision {
        self.installedStylesState.isLoading = false
      }
    }
    stylesTask = task
    await task.value
  }

  func setActiveStylePack(id: String, clearKeyboardOverride: Bool = true) async throws {
    let previousOverride = clearKeyboardOverride ? try? mailbox.currentKeyboardSelectionOverride() : nil
    stylesTask?.cancel()
    installedStylesState.revision &+= 1
    installedStylesState.isLoading = false
    let previous = installedStylesState.value
    if let snapshot = previous {
      let updated = snapshot.packs.map { $0.replacing(active: $0.id == id) }
      installedStylesState.value = snapshot.replacing(packs: updated, activeStylePackId: id)
    }
    do {
      let data = try await core.send(action: "setActiveStylePack", payload: ["id": id])
      if let previousOverride {
        try? mailbox.clearKeyboardSelectionOverride(matchingID: previousOverride.id)
      }
      if let canonical = try? Self.decodeStyleLibrary(from: data), !canonical.packs.isEmpty {
        installedStylesState.value = canonical
      }
      notifyCapabilitiesProjection()
      await onActiveStyleChanged?()
    } catch {
      installedStylesState.value = previous
      throw error
    }
  }

  func saveStylePack(
    id: String?,
    name: String,
    description: String = "",
    baseMode: String = "light",
    prompt: String,
    enabled: Bool = true,
    activate: Bool = false
  ) async throws -> InstalledStyle? {
    let previousOverride = activate ? try? mailbox.currentKeyboardSelectionOverride() : nil
    stylesTask?.cancel()
    installedStylesState.revision &+= 1
    installedStylesState.isLoading = false
    var payload: [String: Any] = [
      "name": name.trimmingCharacters(in: .whitespacesAndNewlines),
      "description": description.trimmingCharacters(in: .whitespacesAndNewlines),
      "baseMode": baseMode,
      "prompt": prompt,
      "enabled": enabled,
      "activate": activate,
    ]
    if let id, !id.isEmpty {
      payload["id"] = id
    }
    let data = try await core.send(action: "saveStylePack", payload: payload)
    if let previousOverride {
      try? mailbox.clearKeyboardSelectionOverride(matchingID: previousOverride.id)
    }
    struct SaveResponse: Decodable { let stylePack: InstalledStyle? }
    let savedPack = (try? JSONDecoder().decode(SaveResponse.self, from: data))?.stylePack
    if let canonical = try? Self.decodeStyleLibrary(from: data), !canonical.packs.isEmpty {
      installedStylesState.value = canonical
    } else {
      await loadInstalledStyles()
    }
    notifyCapabilitiesProjection()
    await onActiveStyleChanged?()
    return savedPack
  }

  func removeStylePacksLocally(ids: [String]) {
    let removedSet = Set(ids)
    guard !removedSet.isEmpty, let snapshot = installedStylesState.value else { return }
    let remaining = snapshot.packs.filter { !removedSet.contains($0.id) }
    let nextActiveID: String
    if removedSet.contains(snapshot.activeStylePackId) {
      nextActiveID = remaining.first(where: { $0.id == "builtin.raw" })?.id
        ?? remaining.first?.id
        ?? "builtin.raw"
    } else {
      nextActiveID = snapshot.activeStylePackId
    }
    let updated = remaining.map { $0.replacing(active: $0.id == nextActiveID) }
    installedStylesState.value = snapshot.replacing(packs: updated, activeStylePackId: nextActiveID)
    notifyCapabilitiesProjection()
  }

  func commitDeleteStylePacks(ids: [String]) async throws {
    guard !ids.isEmpty else { return }
    _ = try await core.send(action: "deleteStylePacks", payload: ["ids": ids])
    if let pending = try? mailbox.currentKeyboardSelectionOverride(),
       let styleID = pending.stylePackID, ids.contains(styleID)
    {
      try? mailbox.clearKeyboardSelectionOverride(matchingID: pending.id)
    }
    // Sync canonical server/core snapshot silently only if active pack or list drifted.
    if let data = try? await core.send(action: "listStylePacks", payload: [:]),
       let canonical = try? Self.decodeStyleLibrary(from: data)
    {
      let currentIDs = installedStylesState.value?.packs.map(\.id)
      let canonicalIDs = canonical.packs.map(\.id)
      if currentIDs != canonicalIDs || installedStylesState.value?.activeStylePackId != canonical.activeStylePackId {
        installedStylesState.value = canonical
        notifyCapabilitiesProjection()
      }
    }
  }

  func deleteStylePacks(ids: [String]) async throws {
    guard !ids.isEmpty else { return }
    removeStylePacksLocally(ids: ids)
    do {
      try await commitDeleteStylePacks(ids: ids)
    } catch {
      await loadInstalledStyles()
      throw error
    }
  }

  /// Background Home-launch preload for Style Market that populates cache silently
  /// without setting user-visible error banners if the device is currently offline.
  func preloadMarketStylesSilently() async {
    guard marketState.value == nil, !marketState.isLoading else { return }
    let cacheKey = "||popular"
    marketState.revision &+= 1
    let revision = marketState.revision
    do {
      let data = try await core.send(action: "listMarketStyles", payload: ["sort": "popular"])
      guard marketState.revision == revision else { return }
      let styles = try Self.decodeMarketList(from: data)
      marketState.value = styles
      marketState.error = nil
      marketLastFetchedAt = Date()
      marketLastCacheKey = cacheKey
    } catch {
      // Leave `marketState.value == nil` and `error == nil` so opening Style Market
      // retries cleanly with user-visible feedback if still offline.
    }
  }

  func importStyleArchive(base64: String) async throws {
    _ = try await core.send(action: "importStyleArchive", payload: ["base64": base64])
    await loadInstalledStyles()
  }

  // MARK: - Style Marketplace Channel (45s TTL Cache + Backoff Retry)

  func retryFailedMarketRequest() async {
    guard let request = failedMarketRequest, marketState.error != nil, !marketState.isLoading else { return }
    await loadMarketStyles(query: request.query, category: request.category, sort: request.sort, forceRefresh: true)
  }

  func loadMarketStyles(
    query: String = "",
    category: String? = nil,
    sort: String = "popular",
    forceRefresh: Bool = false
  ) async {
    let trimmedQuery = query.trimmingCharacters(in: .whitespacesAndNewlines)
    let cacheKey = "\(trimmedQuery)|\(category ?? "")|\(sort)"
    if !forceRefresh,
       let lastDate = marketLastFetchedAt,
       marketLastCacheKey == cacheKey,
       marketState.value != nil,
       Date().timeIntervalSince(lastDate) < marketCacheTTL
    {
      return
    }

    marketTask?.cancel()
    marketState.revision &+= 1
    let revision = marketState.revision
    marketState.isLoading = true
    marketState.error = nil
    failedMarketRequest = nil

    var payload: [String: Any] = ["sort": sort]
    if !trimmedQuery.isEmpty { payload["query"] = trimmedQuery }
    if let category, !category.isEmpty { payload["category"] = category }

    let task = Task { @MainActor [weak self] in
      guard let self else { return }
      var lastError: Error?
      for attempt in 0..<2 {
        do {
          let data = try await self.core.send(action: "listMarketStyles", payload: payload)
          try Task.checkCancellation()
          guard self.marketState.revision == revision else { return }
          let styles = try Self.decodeMarketList(from: data)
          self.marketState.value = styles
          self.marketState.error = nil
          self.marketLastFetchedAt = Date()
          self.marketLastCacheKey = cacheKey
          lastError = nil
          break
        } catch is CancellationError {
          return
        } catch {
          lastError = error
          if attempt == 0 {
            try? await Task.sleep(nanoseconds: 350_000_000)
          }
        }
      }
      guard self.marketState.revision == revision else { return }
      if let lastError {
        self.failedMarketRequest = (trimmedQuery, category, sort)
        self.marketState.error = lastError.localizedDescription
      }
      self.marketState.isLoading = false
    }
    marketTask = task
    await task.value
  }

  func getMarketStyleDetail(id: String) async throws -> MarketStyleDetail {
    let data = try await core.send(action: "getMarketStyleDetail", payload: ["id": id])
    struct Wrapped: Decodable { let detail: MarketStyleDetail }
    if let wrapped = try? JSONDecoder().decode(Wrapped.self, from: data) {
      return wrapped.detail
    }
    return try JSONDecoder().decode(MarketStyleDetail.self, from: data)
  }

  func installMarketStyle(id: String) async throws {
    _ = try await core.send(action: "installMarketStyle", payload: ["id": id])
    await loadInstalledStyles()
  }

  func toggleMarketLike(id: String) async throws {
    let previous = marketState.value
    if var items = previous, let index = items.firstIndex(where: { $0.id == id }) {
      let current = items[index]
      let optimisticLiked = !(current.liked ?? false)
      let optimisticCount = max(0, current.likeCount + (optimisticLiked ? 1 : -1))
      items[index] = MarketStyle(
        id: current.id,
        name: current.name,
        description: current.description,
        authorLogin: current.authorLogin,
        version: current.version,
        baseMode: current.baseMode,
        tags: current.tags,
        likeCount: optimisticCount,
        downloadCount: current.downloadCount,
        originPackId: current.originPackId,
        originAuthorLogin: current.originAuthorLogin,
        liked: optimisticLiked
      )
      marketState.value = items
    }

    do {
      let data = try await core.send(action: "toggleMarketLike", payload: ["id": id])
      struct LikeResponse: Decodable {
        let likeCount: Int?
        let alreadyLiked: Bool?
      }
      let decoded = try? JSONDecoder().decode(LikeResponse.self, from: data)
      if var items = marketState.value, let index = items.firstIndex(where: { $0.id == id }) {
        let current = items[index]
        let nextLiked = decoded?.alreadyLiked ?? (current.liked ?? false)
        let nextCount = decoded?.likeCount ?? current.likeCount
        items[index] = MarketStyle(
          id: current.id,
          name: current.name,
          description: current.description,
          authorLogin: current.authorLogin,
          version: current.version,
          baseMode: current.baseMode,
          tags: current.tags,
          likeCount: nextCount,
          downloadCount: current.downloadCount,
          originPackId: current.originPackId,
          originAuthorLogin: current.originAuthorLogin,
          liked: nextLiked
        )
        marketState.value = items
      }
    } catch {
      marketState.value = previous
      throw error
    }
  }

  // MARK: - Translation Targets Channel

  func loadTranslationTargets() async {
    translationTask?.cancel()
    translationState.revision &+= 1
    let revision = translationState.revision
    translationState.isLoading = true
    translationState.error = nil

    let task = Task { @MainActor [weak self] in
      guard let self else { return }
      do {
        let data = try await self.core.send(action: "listTranslationTargets", payload: [:])
        try Task.checkCancellation()
        guard self.translationState.revision == revision else { return }
        let config = try Self.decodeTranslationConfig(from: data)
        self.translationState.value = config
        self.translationState.error = nil
        self.notifyCapabilitiesProjection()
      } catch is CancellationError {
        return
      } catch {
        guard self.translationState.revision == revision else { return }
        self.translationState.error = error.localizedDescription
      }
      if self.translationState.revision == revision {
        self.translationState.isLoading = false
      }
    }
    translationTask = task
    await task.value
  }

  func setTranslationDefault(language: String, clearKeyboardOverride: Bool = true) async throws {
    let previousOverride = clearKeyboardOverride ? try? mailbox.currentKeyboardSelectionOverride() : nil
    translationTask?.cancel()
    translationState.revision &+= 1
    translationState.isLoading = false
    let previous = translationState.value
    if let current = previous {
      var updated = current.orderedTargets
      if !updated.contains(language) {
        updated.append(language)
      }
      translationState.value = current.replacing(orderedTargets: updated, targetLanguage: language)
    }
    do {
      let data = try await core.send(action: "setTranslationDefault", payload: ["language": language])
      if let previousOverride {
        try? mailbox.clearKeyboardSelectionOverride(matchingID: previousOverride.id)
      }
      if let canonical = try? Self.decodeTranslationConfig(from: data) {
        translationState.value = canonical
      }
      notifyCapabilitiesProjection()
    } catch {
      translationState.value = previous
      throw error
    }
  }

  func addTranslationTarget(language: String) async throws {
    translationTask?.cancel()
    translationState.revision &+= 1
    translationState.isLoading = false
    let data = try await core.send(action: "addTranslationTarget", payload: ["language": language])
    if let canonical = try? Self.decodeTranslationConfig(from: data) {
      translationState.value = canonical
      notifyCapabilitiesProjection()
    } else {
      await loadTranslationTargets()
    }
  }

  func deleteTranslationTarget(language: String) async throws {
    translationTask?.cancel()
    translationState.revision &+= 1
    translationState.isLoading = false
    let data = try await core.send(action: "deleteTranslationTarget", payload: ["language": language])
    if let pending = try? mailbox.currentKeyboardSelectionOverride(), pending.targetLanguage == language {
      try? mailbox.clearKeyboardSelectionOverride(matchingID: pending.id)
    }
    if let canonical = try? Self.decodeTranslationConfig(from: data) {
      translationState.value = canonical
    } else if let current = translationState.value {
      let remaining = current.orderedTargets.filter { $0 != language }
      translationState.value = current.replacing(orderedTargets: remaining)
    }
    notifyCapabilitiesProjection()
  }

  func reorderTranslationTargets(_ languages: [String]) async throws {
    translationTask?.cancel()
    translationState.revision &+= 1
    translationState.isLoading = false
    let data = try await core.send(action: "reorderTranslationTargets", payload: ["languages": languages])
    if let canonical = try? Self.decodeTranslationConfig(from: data) {
      translationState.value = canonical
    } else if let current = translationState.value {
      translationState.value = current.replacing(orderedTargets: languages)
    }
    notifyCapabilitiesProjection()
  }

  // MARK: - Helpers & Flexible Decoders

  private func notifyCapabilitiesProjection() {
    let packs = installedStylesState.value?.packs
    let activeID = installedStylesState.value?.activeStylePackId
    let targets = translationState.value?.orderedTargets
    let defaultLang = translationState.value?.targetLanguage ?? targets?.first
    onLibraryCapabilitiesChanged?(packs, activeID, targets, defaultLang)
  }

  private struct HistoryPage {
    let entries: [CoreHistoryEntry]
    let total: Int?
  }

  private static func decodeHistoryList(from data: Data) throws -> HistoryPage {
    if let entries = try? JSONDecoder().decode([CoreHistoryEntry].self, from: data) {
      return HistoryPage(entries: entries, total: nil)
    }
    struct Wrapped: Decodable {
      let entries: [CoreHistoryEntry]?
      let items: [CoreHistoryEntry]?
      let total: Int?
    }
    let wrapped = try JSONDecoder().decode(Wrapped.self, from: data)
    return HistoryPage(entries: wrapped.entries ?? wrapped.items ?? [], total: wrapped.total)
  }

  private static func decodeActivityStats(from data: Data) throws -> CoreActivityStats {
    if let direct = try? JSONDecoder().decode(CoreActivityStats.self, from: data) {
      return direct
    }
    struct DaysOnly: Decodable { let days: [CoreActivityDay] }
    if let daysOnly = try? JSONDecoder().decode(DaysOnly.self, from: data) {
      return CoreActivityStats(
        totalCount: HistoryFormatting.sum(daysOnly.days.map(\.count)),
        totalChars: HistoryFormatting.sum(daysOnly.days.map(\.chars)),
        totalDurationMs: HistoryFormatting.sum(daysOnly.days.map(\.durationMs)),
        days: daysOnly.days
      )
    }
    return CoreActivityStats()
  }

  private static func decodeVocabularyList(from data: Data) throws -> [CoreVocabularyEntry] {
    if let entries = try? JSONDecoder().decode([CoreVocabularyEntry].self, from: data) {
      return entries
    }
    struct Wrapped: Decodable {
      let entries: [CoreVocabularyEntry]?
      let items: [CoreVocabularyEntry]?
    }
    let wrapped = try JSONDecoder().decode(Wrapped.self, from: data)
    return wrapped.entries ?? wrapped.items ?? []
  }

  private static func decodeStyleLibrary(from data: Data) throws -> StyleLibrarySnapshot {
    if let snapshot = try? JSONDecoder().decode(StyleLibrarySnapshot.self, from: data) {
      return snapshot
    }
    struct Minimal: Decodable {
      let packs: [InstalledStyle]?
      let items: [InstalledStyle]?
      let activeStylePackId: String?
    }
    let minimal = try JSONDecoder().decode(Minimal.self, from: data)
    return StyleLibrarySnapshot(
      packs: minimal.items ?? minimal.packs ?? [],
      activeStylePackId: minimal.activeStylePackId ?? "builtin.raw"
    )
  }

  private static func decodeMarketList(from data: Data) throws -> [MarketStyle] {
    if let list = try? JSONDecoder().decode([MarketStyle].self, from: data) {
      return list
    }
    struct Wrapped: Decodable {
      let items: [MarketStyle]?
      let styles: [MarketStyle]?
    }
    let wrapped = try JSONDecoder().decode(Wrapped.self, from: data)
    return wrapped.items ?? wrapped.styles ?? []
  }

  private static func decodeTranslationConfig(from data: Data) throws -> StyleTranslationConfiguration {
    if let full = try? JSONDecoder().decode(StyleTranslationConfiguration.self, from: data) {
      return full
    }
    struct Minimal: Decodable {
      let targetLanguage: String?
      let targetLanguages: [String]?
      let languages: [String]?
      let defaultLanguage: String?
      let catalog: [StyleTranslationConfiguration.Language]?
    }
    let minimal = try JSONDecoder().decode(Minimal.self, from: data)
    let rawTargets = (minimal.languages ?? minimal.targetLanguages ?? [])
      .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
      .filter { !$0.isEmpty }
    let rawDefault = (minimal.defaultLanguage ?? minimal.targetLanguage ?? "")
      .trimmingCharacters(in: .whitespacesAndNewlines)
    let defaultLang = !rawDefault.isEmpty ? rawDefault : (rawTargets.first ?? "")
    let targets: [String]
    if rawTargets.isEmpty && !defaultLang.isEmpty {
      targets = [defaultLang]
    } else {
      targets = rawTargets
    }
    let catalog = (minimal.catalog?.isEmpty == false)
      ? minimal.catalog!
      : StyleTranslationConfiguration.defaultCatalog
    return StyleTranslationConfiguration(
      catalog: catalog,
      targetLanguage: defaultLang,
      targetLanguages: targets
    )
  }

  nonisolated static func decodeCorrectionList(from data: Data) throws -> [CoreCorrectionEntry] {
    if let entries = try? JSONDecoder().decode([CoreCorrectionEntry].self, from: data) {
      return entries
    }
    struct Wrapped: Decodable {
      let items: [CoreCorrectionEntry]?
      let rules: [CoreCorrectionEntry]?
    }
    let wrapped = try JSONDecoder().decode(Wrapped.self, from: data)
    return wrapped.items ?? wrapped.rules ?? []
  }

  nonisolated static func makeCorrectionRuleSnapshot(from entries: [CoreCorrectionEntry]) -> CorrectionRuleSnapshot {
    let rules = entries.compactMap { entry -> CorrectionRuleSnapshot.Rule? in
      guard entry.enabled else { return nil }
      let pattern = entry.pattern.trimmingCharacters(in: .whitespacesAndNewlines)
      guard !pattern.isEmpty else { return nil }
      return CorrectionRuleSnapshot.Rule(
        pattern: pattern,
        replacement: entry.replacement.trimmingCharacters(in: .whitespacesAndNewlines),
        isRegex: entry.isRegex
      )
    }
    return CorrectionRuleSnapshot(rules: rules)
  }
}
