import Foundation
import OpenLessShared

/// Projects confirmed enabled vocabulary entries from CoreHost into a bounded
/// `OpenLessShared.VocabularySnapshot` for Rime hot-deployment & English prediction boosting.
nonisolated enum VocabularyBridge {
  static func makeSnapshot(
    from entries: [CoreVocabularyEntry],
    generation: UInt64,
    scope: String = "localOffline"
  ) -> VocabularySnapshot {
    let effectiveGeneration = max(1, generation)
    var seenIDs: Set<String> = []
    var seenPhrases: Set<String> = []
    var confirmed: [ConfirmedVocabularyEntry] = []
    confirmed.reserveCapacity(min(entries.count, VocabularySnapshot.maxEntries))

    for entry in entries where entry.enabled {
      guard confirmed.count < VocabularySnapshot.maxEntries else { break }
      let phrase = VocabularyInput.normalized(entry.phrase)
      guard VocabularyValidation.phrase(phrase),
            !entry.id.isEmpty,
            entry.id.utf8.count <= 128,
            !seenIDs.contains(entry.id),
            !seenPhrases.contains(phrase)
      else {
        continue
      }
      seenIDs.insert(entry.id)
      seenPhrases.insert(phrase)
      confirmed.append(
        ConfirmedVocabularyEntry(
          id: entry.id,
          phrase: phrase,
          confirmationGeneration: effectiveGeneration
        )
      )
    }

    // Trim if encoded size exceeds the 64 KiB shared container budget.
    while !confirmed.isEmpty {
      let candidate = VocabularySnapshot(
        generation: effectiveGeneration,
        entries: confirmed,
        scope: scope
      )
      if (try? candidate.validate()) != nil {
        return candidate
      }
      confirmed.removeLast()
    }

    return VocabularySnapshot(generation: effectiveGeneration, entries: [], scope: scope)
  }
}
