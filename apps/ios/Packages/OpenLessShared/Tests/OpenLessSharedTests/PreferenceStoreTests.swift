import Foundation
import Testing
@testable import OpenLessShared

@Suite("PreferenceStore Contracts")
struct PreferenceStoreTests {
  @Test("MemoryPreferenceStore mirrors UserDefaults keyed semantics including set(nil) removal")
  func memoryStoreKeyedValueSemantics() {
    let store = MemoryPreferenceStore()

    // An empty store reads like missing UserDefaults keys.
    #expect(store.object(forKey: "missing") == nil)
    #expect(store.string(forKey: "missing") == nil)
    #expect(store.bool(forKey: "missing") == false)

    store.set("en", forKey: "language")
    #expect(store.string(forKey: "language") == "en")
    #expect(store.object(forKey: "language") as? String == "en")
    #expect(store.bool(forKey: "language") == false)

    store.set(true, forKey: "flag")
    #expect(store.bool(forKey: "flag") == true)
    store.set(false, forKey: "flag")
    #expect(store.bool(forKey: "flag") == false)

    store.set(42, forKey: "count")
    #expect(store.bool(forKey: "count") == true)
    #expect(store.string(forKey: "count") == "42")
    #expect(store.object(forKey: "count") as? Int == 42)

    // `set(nil, forKey:)` removes the entry exactly like UserDefaults.
    store.set(nil, forKey: "language")
    #expect(store.object(forKey: "language") == nil)
    #expect(store.string(forKey: "language") == nil)

    store.removeObject(forKey: "count")
    #expect(store.object(forKey: "count") == nil)
    store.removeObject(forKey: "never-existed")
  }

  @Test("Production preference types accept any PreferenceStore and round-trip through memory storage")
  func productionTypesRoundTripThroughMemoryStore() {
    let store = MemoryPreferenceStore()

    let savedState = KeyboardStyleSelection.State(
      selectedStyleID: "custom.doubao",
      explicitRaw: false,
      lastSyncedAppStyleID: "builtin.light"
    )
    KeyboardStyleSelection.saveState(savedState, to: store)
    KeyboardStyleSelection.saveMode(.translation, to: store)
    KeyboardStyleSelection.saveTranslationTarget("en", to: store)

    #expect(KeyboardStyleSelection.loadState(from: store) == savedState)
    #expect(KeyboardStyleSelection.loadMode(from: store) == .translation)
    #expect(KeyboardStyleSelection.loadTranslationTarget(from: store) == "en")

    let preferences = InterfacePreferences(language: .en, appearance: .dark, accentColor: .teal)
    let interfaceStore = InterfacePreferenceStore(defaults: store)
    interfaceStore.save(preferences)
    #expect(interfaceStore.load() == preferences)
  }

  @Test("MemoryPreferenceStore instances are isolated from each other")
  func memoryStoreIsSelfContained() {
    let first = MemoryPreferenceStore()
    let second = MemoryPreferenceStore()
    first.set(VoiceIntentMode.translation.rawValue, forKey: KeyboardStyleSelection.activeModeKey)

    #expect(second.object(forKey: KeyboardStyleSelection.activeModeKey) == nil)
    #expect(first.object(forKey: KeyboardStyleSelection.activeModeKey) as? String == VoiceIntentMode.translation.rawValue)
    // Unpersisted state keeps production default fallbacks intact.
    #expect(KeyboardStyleSelection.loadMode(from: second) == .dictation)
    #expect(KeyboardStyleSelection.loadState(from: second) == KeyboardStyleSelection.State())
  }
}
