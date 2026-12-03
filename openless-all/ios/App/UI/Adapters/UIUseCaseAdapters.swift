import Combine
import Foundation
import OpenLessShared
import SwiftUI

/// Thin View-level adapter protocols isolating `App/UI/**` from concrete `AppController` /
/// `ProductLibrary` / `StyleLibrary` / `AccountSettings` / `DeveloperSettings` classes.
/// During Track B integration, concrete implementations can be swapped to `Application/*UseCase`
/// with zero changes to View hierarchies.

@MainActor
protocol ContentLibraryUIAdapter: AnyObject {
  var history: [CoreHistoryEntry] { get }
  var activity: [CoreActivityDay] { get }
  var libraryStyles: [LibraryStyle] { get }
  var canPolish: Bool { get }
  var pendingInsertions: [InsertionRequest] { get }
  var vocabulary: [CoreVocabularyEntry] { get }
  var vocabularyTotal: Int { get }
  var vocabularyLoading: Bool { get }
  var vocabularyError: String? { get }
  var historyResults: [CoreHistoryEntry] { get }
  var historySearching: Bool { get }
  var historySearchError: String? { get }

  func refreshLibrary()
  func discardPendingInsertion(_ id: UUID)
  func searchHistory(_ query: String) async
  func clearHistorySearch()
  func historyDetail(_ id: String) async throws -> CoreHistoryEntry
  func historyAudioURL(_ id: String) async throws -> URL
  func repolishHistory(_ id: String, styleID: String) async throws -> String
  func deleteHistoryEntries(_ ids: [String]) async -> Bool
  func clearAllHistory() async -> Bool

  func loadVocabulary(query: String, source: VocabularySource, more: Bool) async
  func saveVocabulary(phrase: String, entryID: String?) async -> Bool
  func setVocabularyEnabled(id: String, enabled: Bool) async -> Bool
  func deleteVocabularyEntries(_ ids: [String]) async -> Bool
  func syncVocabularyToKeyboard()
}

@MainActor
protocol PreferencesUIAdapter: AnyObject {
  var preferences: KeyboardPreferences { get set }
  var interfacePreferences: InterfacePreferences { get }
  var groupAvailable: Bool { get }
  var hasKeyboardExtension: Bool { get }
  var developerMode: Bool { get }
  var asrTitle: String { get }
  var speechPrepared: Bool { get }
  var preparingSpeech: Bool { get }
  var needsSpeechDownload: Bool { get }
  var speechErrorMessage: String? { get }
  var pipActive: Bool { get }
  var pipStatusTitle: String { get }
  var isPiPSupported: Bool { get }

  func prepareSpeech(allowDownload: Bool) async
  func activatePiPKeepAlive()
  func reloadDeveloperMode(_ enabled: Bool) async
  func resetLocalSyncStateAndReload() async
}

/// Default live adapter backed by current `AppController` & `ProductLibrary` types.
@MainActor
final class LiveAppUIAdapter: ObservableObject, ContentLibraryUIAdapter, PreferencesUIAdapter {
  let controller: AppController
  private var cancellables: Set<AnyCancellable> = []

  init(controller: AppController) {
    self.controller = controller
    controller.objectWillChange
      .sink { [weak self] _ in self?.objectWillChange.send() }
      .store(in: &cancellables)
    controller.library.objectWillChange
      .sink { [weak self] _ in self?.objectWillChange.send() }
      .store(in: &cancellables)
    controller.developer.objectWillChange
      .sink { [weak self] _ in self?.objectWillChange.send() }
      .store(in: &cancellables)
    controller.interfacePreferences.objectWillChange
      .sink { [weak self] _ in self?.objectWillChange.send() }
      .store(in: &cancellables)
  }

  // MARK: - ContentLibraryUIAdapter

  var history: [CoreHistoryEntry] { controller.library.history }
  var activity: [CoreActivityDay] { controller.library.activity }
  var libraryStyles: [LibraryStyle] { controller.library.styles }
  var canPolish: Bool { controller.library.canPolish }
  var pendingInsertions: [InsertionRequest] { controller.pending }
  var vocabulary: [CoreVocabularyEntry] { controller.library.vocabulary }
  var vocabularyTotal: Int { controller.library.vocabularyTotal }
  var vocabularyLoading: Bool { controller.library.vocabularyLoading }
  var vocabularyError: String? { controller.library.vocabularyError }
  var historyResults: [CoreHistoryEntry] { controller.library.historyResults }
  var historySearching: Bool { controller.library.historySearching }
  var historySearchError: String? { controller.library.historySearchError }

  func refreshLibrary() { controller.refreshHistory() }
  func discardPendingInsertion(_ id: UUID) { controller.discardPending(id) }
  func searchHistory(_ query: String) async { await controller.library.searchHistory(query) }
  func clearHistorySearch() { controller.library.clearHistorySearch() }
  func historyDetail(_ id: String) async throws -> CoreHistoryEntry { try await controller.library.detail(id) }
  func historyAudioURL(_ id: String) async throws -> URL { try await controller.library.audioURL(id) }
  func repolishHistory(_ id: String, styleID: String) async throws -> String {
    try await controller.library.repolish(id, style: styleID)
  }
  func deleteHistoryEntries(_ ids: [String]) async -> Bool {
    await controller.library.deleteHistoryEntries(ids)
  }
  func clearAllHistory() async -> Bool {
    await controller.library.mutate(["action": "clearLibraryHistory"])
  }

  func loadVocabulary(query: String, source: VocabularySource, more: Bool) async {
    await controller.library.loadVocabulary(query: query, source: source, more: more)
  }
  func saveVocabulary(phrase: String, entryID: String?) async -> Bool {
    await controller.library.saveVocabulary(phrase: phrase, entryID: entryID) != nil
  }
  func setVocabularyEnabled(id: String, enabled: Bool) async -> Bool {
    await controller.library.mutate([
      "action": "setVocabularyEnabled",
      "id": id,
      "enabled": enabled,
    ])
  }
  func deleteVocabularyEntries(_ ids: [String]) async -> Bool {
    await controller.library.deleteVocabularyEntries(ids)
  }
  func syncVocabularyToKeyboard() {
    controller.refreshVocabularyBridge()
  }

  // MARK: - PreferencesUIAdapter

  var preferences: KeyboardPreferences {
    get { controller.preferences }
    set { controller.preferences = newValue }
  }
  var interfacePreferences: InterfacePreferences { controller.interfacePreferences }
  var groupAvailable: Bool { controller.groupAvailable }
  var hasKeyboardExtension: Bool { controller.keyboardExtensionStatus != nil }
  var developerMode: Bool { controller.developerMode }
  var asrTitle: String { controller.asrTitle }
  var speechPrepared: Bool { controller.speechPrepared }
  var preparingSpeech: Bool { controller.preparing }
  var needsSpeechDownload: Bool { controller.needsDownload }
  var speechErrorMessage: String? { controller.errorMessage }
  var pipActive: Bool { controller.pipActive }
  var pipStatusTitle: String { controller.pipStatusTitle }
  var isPiPSupported: Bool { controller.isPiPSupported }

  func prepareSpeech(allowDownload: Bool) async {
    await controller.prepareSpeech(allowDownload: allowDownload)
  }
  func activatePiPKeepAlive() {
    controller.activatePiPKeepAlive()
  }
  func reloadDeveloperMode(_ enabled: Bool) async {
    await controller.reloadDeveloperMode(enabled)
  }
  func resetLocalSyncStateAndReload() async {
    await controller.resetLocalSyncStateAndReload()
  }
}
