import Combine
import Foundation

/// Main-app product data. Core remains the only writer of history, activity and
/// vocabulary. No preview or pending result silently replaces a stored original.
final class ProductLibrary: ObservableObject {
  @Published private(set) var history: [CoreHistoryEntry] = []
  @Published private(set) var activity: [CoreActivityDay] = []
  @Published private(set) var styles: [LibraryStyle] = []
  @Published private(set) var canPolish = false
  @Published private(set) var hasLoaded = false
  @Published private(set) var loading = false
  @Published private(set) var busy = false
  @Published var error: String?
  @Published private(set) var vocabulary: [CoreVocabularyEntry] = []
  @Published private(set) var vocabularyTotal = 0
  @Published private(set) var vocabularyLoading = false
  @Published private(set) var vocabularyLoaded = false
  @Published private(set) var vocabularyError: String?
  @Published private(set) var historyResults: [CoreHistoryEntry] = []
  @Published private(set) var historySearching = false
  @Published private(set) var historySearchError: String?
  @Published private(set) var historyQuery = ""
  private var historySearchID = UUID()
  private weak var core: CoreBridge?
  private var vocabularySelection = VocabularySelection()
  private var vocabularyRequestID = UUID()
  private var refreshRequestID = UUID()
  private var pendingRefresh = false

  func connect(_ core: CoreBridge?) {
    self.core = core; history = []; activity = []; styles = []; vocabulary = []
    vocabularyTotal = 0; canPolish = false; hasLoaded = false; error = nil
    vocabularyLoading = false; vocabularyLoaded = false; vocabularyError = nil
    vocabularySelection = VocabularySelection(); vocabularyRequestID = UUID()
    loading = false; pendingRefresh = false; refreshRequestID = UUID()
    historyResults = []; historyQuery = ""; historySearching = false; historySearchError = nil; historySearchID = UUID()
  }
  private func request<T: Decodable>(_ action: [String: Any]) async throws -> T {
    guard let core else { throw DeveloperError.unavailable }
    let data = try await core.control(action)
    try Task.checkCancellation()
    guard self.core === core else { throw CancellationError() }
    return try JSONDecoder().decode(T.self, from: data)
  }
  func refresh() async {
    if loading {
      pendingRefresh = true
      return
    }
    loading = true
    let requestID = UUID(); refreshRequestID = requestID
    defer {
      if refreshRequestID == requestID {
        loading = false
        if pendingRefresh {
          pendingRefresh = false
          Task { @MainActor [weak self] in
            await self?.refresh()
          }
        }
      }
    }
    struct Snapshot: Decodable {
      let history: [CoreHistoryEntry]; let activity: [CoreActivityDay]
      let styles: [LibraryStyle]; let canPolish: Bool
    }
    do {
      let snapshot: Snapshot = try await request(["action": "library"])
      history = HistoryFormatting.newestFirst(snapshot.history); activity = snapshot.activity; styles = snapshot.styles
      canPolish = snapshot.canPolish; hasLoaded = true; error = nil
    } catch is CancellationError {} catch {
      if refreshRequestID == requestID { self.error = error.localizedDescription }
    }
  }
  func clearHistorySearch() {
    historySearchID = UUID()
    historyResults = []
    historyQuery = ""
    historySearching = false
    historySearchError = nil
  }
  func searchHistory(_ query: String) async {
    struct Result: Decodable { let entries: [CoreHistoryEntry] }
    let id = UUID(); historySearchID = id
    historySearching = true; historySearchError = nil
    defer { if historySearchID == id { historySearching = false } }
    do {
      let result: Result = try await request(["action": "searchHistory", "query": query])
      guard historySearchID == id else { return }
      historyResults = HistoryFormatting.newestFirst(result.entries); historyQuery = query
    } catch is CancellationError {} catch {
      if historySearchID == id { historySearchError = error.localizedDescription }
    }
  }
  func detail(_ id: String) async throws -> CoreHistoryEntry {
    try await request(["action": "historyDetail", "id": id])
  }
  func repolish(_ id: String, style: String) async throws -> String {
    guard !busy else { throw DeveloperError.rejected("请等待当前操作完成。") }
    busy = true; defer { busy = false }
    struct Result: Decodable { let text: String }
    let result: Result = try await request(["action": "repolishHistory", "id": id, "stylePackId": style])
    return result.text
  }
  func audioURL(_ id: String) async throws -> URL {
    struct Asset: Decodable { let path: String }
    let asset: Asset = try await request(["action": "audioAsset", "id": id])
    return URL(fileURLWithPath: asset.path)
  }
  @discardableResult func mutate(_ action: [String: Any]) async -> Bool {
    await waitWhileBusy()
    guard !busy else { return false }
    busy = true; error = nil; defer { busy = false }
    do {
      guard let core else { throw DeveloperError.unavailable }
      _ = try await core.control(action)
      guard self.core === core else { throw CancellationError() }
      await refresh()
      return true
    } catch is CancellationError { return false }
      catch { self.error = error.localizedDescription; return false }
  }

  /// Deletes an exact snapshot of history entry IDs (and their
  /// matching audio recordings) without disturbing newer recordings created
  /// after confirmation.
  @discardableResult func deleteHistoryEntries(_ ids: [String]) async -> Bool {
    guard !ids.isEmpty else { return true }
    await waitWhileBusy()
    guard !busy else { return false }
    busy = true; error = nil; defer { busy = false }
    do {
      guard let core else { throw DeveloperError.unavailable }
      for id in ids {
        _ = try await core.control(["action": "deleteHistory", "id": id])
        guard self.core === core else { throw CancellationError() }
      }
      await refresh()
      return true
    } catch is CancellationError { return false }
      catch { self.error = error.localizedDescription; await refresh(); return false }
  }

  /// Deletes a confirmed snapshot of vocabulary entries in one busy window.
  @discardableResult func deleteVocabularyEntries(_ ids: [String]) async -> Bool {
    guard !ids.isEmpty else { return true }
    await waitWhileBusy()
    guard !busy else { return false }
    busy = true; vocabularyError = nil; defer { busy = false }
    do {
      guard let core else { throw DeveloperError.unavailable }
      for id in ids {
        _ = try await core.control(["action": "removeVocabulary", "id": id])
        guard self.core === core else { throw CancellationError() }
      }
      await refresh()
      return true
    } catch is CancellationError { return false }
      catch { self.vocabularyError = error.localizedDescription; await refresh(); return false }
  }

  private func waitWhileBusy() async {
    for _ in 0..<25 where busy {
      try? await Task.sleep(for: .milliseconds(80))
    }
  }
  func vocabularyMatches(query: String, source: VocabularySource) -> Bool {
    vocabularySelection == VocabularySelection(query: query, source: source)
  }
  func saveVocabulary(phrase: String, entryID: String?) async -> String? {
    if let error = VocabularyInput.validationMessage(phrase) { return error }
    await waitWhileBusy()
    guard !busy else { return "请等待当前操作完成。" }
    busy = true; vocabularyError = nil; defer { busy = false }
    do {
      guard let core else { throw DeveloperError.unavailable }
      let data = try await core.control(VocabularyInput.saveRequest(phrase, entryID: entryID))
      guard self.core === core else { throw CancellationError() }
      if entryID == nil {
        struct Added: Decodable { let entry: CoreVocabularyEntry? }
        if try JSONDecoder().decode(Added.self, from: data).entry == nil {
          return "词典中已存在相同词条"
        }
      }
      await refresh()
      return nil
    } catch DeveloperError.rejected("dictionary phrase already exists") {
      return "词典中已存在相同词条"
    } catch {
      return "保存失败，请重试"
    }
  }

  func clearVocabulary() async -> Bool {
    await mutate(["action": "clearVocabulary"])
  }

  func reloadActiveVocabulary() async {
    guard vocabularyLoaded else { return }
    await loadVocabulary(query: vocabularySelection.query, source: vocabularySelection.source)
  }
  func loadVocabulary(query: String = "", source: VocabularySource = .all, more: Bool = false) async {
    struct Page: Decodable { let entries: [CoreVocabularyEntry]; let total: Int }
    let selection = VocabularySelection(query: query, source: source)
    if more && (vocabularySelection != selection || vocabularyLoading || !vocabularyLoaded) { return }
    if vocabularySelection != selection {
      vocabulary = []; vocabularyTotal = 0; vocabularyLoaded = false
    }
    vocabularySelection = selection; vocabularyError = nil
    let requestID = UUID(); vocabularyRequestID = requestID; vocabularyLoading = true
    defer { if vocabularyRequestID == requestID { vocabularyLoading = false } }
    do {
      let page: Page = try await request(selection.request(offset: more ? vocabulary.count : 0))
      guard vocabularyRequestID == requestID else { return }
      if more { vocabulary += page.entries } else { vocabulary = page.entries }
      vocabularyTotal = page.total; vocabularyLoaded = true
    } catch is CancellationError {} catch {
      if vocabularyRequestID == requestID { vocabularyError = error.localizedDescription }
    }
  }
}
