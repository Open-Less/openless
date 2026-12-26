import Foundation
import OpenLessShared

/// Only the host app edits the recovery index. The keyboard hands it a filename
/// once a writer has finalized the clip in the shared container.
nonisolated struct StagedAudioClip: Equatable, Identifiable, Sendable {
  let intent: KeyboardVoiceIntent
  let filename: String
  let audioURL: URL
  let recordedAt: Date

  var sessionID: UUID { intent.sessionID }
  var id: UUID { sessionID }

  var record: PersistedStagedAudioRecord {
    PersistedStagedAudioRecord(
      sessionID: sessionID, filename: filename, mode: intent.mode, stylePackID: intent.stylePackID,
      targetLanguage: intent.targetLanguage, recordedAt: recordedAt
    )
  }

  func matches(_ other: StagedAudioClip) -> Bool {
    sessionID == other.sessionID || filename == other.filename || audioURL == other.audioURL
  }
}

@MainActor
struct StagedAudioRecovery {
  static let capacity = 8
  private let storage: any StagedAudioPort
  private(set) var pending: [StagedAudioClip] = []
  private var active: StagedAudioClip?
  // A failed read is distinct from an empty index. Never replace an unreadable
  // index. Retry on the next activation, merging any live clips first.
  private var saved: [PersistedStagedAudioRecord]?

  init(storage: any StagedAudioPort) {
    self.storage = storage
    reconcile()
  }

  func resolve(_ filename: String) -> URL? {
    storage.resolveStagedAudioURL(filename: filename)
  }

  mutating func start(_ clip: StagedAudioClip) {
    active = clip
    pending.removeAll { $0.matches(clip) }
    reconcile()
  }

  mutating func retain(_ clip: StagedAudioClip) {
    if active?.sessionID == clip.sessionID { active = nil }
    pending.removeAll { $0.matches(clip) }
    pending.append(clip)
    reconcile()
  }

  mutating func interrupt(sessionID: UUID, discard: Bool = false) {
    guard let clip = active, clip.sessionID == sessionID else { return }
    if discard {
      finish(clip)
    } else {
      retain(clip)
    }
  }

  mutating func finish(_ clip: StagedAudioClip) {
    if active?.sessionID == clip.sessionID { active = nil }
    discard(url: clip.audioURL)
  }

  mutating func discard(sessionID: UUID) {
    guard let clip = pending.first(where: { $0.sessionID == sessionID }) else { return }
    discard(url: clip.audioURL)
  }

  mutating func discard(url: URL) {
    pending.removeAll { $0.audioURL == url }
    removeIfUnreferenced(url)
    reconcile()
  }

  func removeIfUnreferenced(_ url: URL) {
    guard active?.audioURL != url, !pending.contains(where: { $0.audioURL == url }) else { return }
    storage.removeStagedAudio(at: url)
  }

  mutating func reconcile(now: Date = Date()) {
    if saved == nil, let records = try? storage.loadRecoverableStagedAudios() {
      saved = records
      let live = pending
      pending = []
      for record in records {
        guard let url = resolve(record.filename) else { continue }
        let intent = KeyboardVoiceIntent(
          sessionID: record.sessionID, mode: record.mode, stylePackID: record.stylePackID,
          targetLanguage: record.targetLanguage, inputTarget: InputTarget(documentIdentifier: ""),
          createdAt: record.recordedAt
        )
        let clip = StagedAudioClip(
          intent: intent, filename: record.filename, audioURL: url, recordedAt: record.recordedAt
        )
        guard active?.matches(clip) != true, !live.contains(where: { $0.matches(clip) }) else { continue }
        pending.removeAll { $0.matches(clip) }
        pending.append(clip)
      }
      pending.append(contentsOf: live)
    }

    var expired: [URL] = []
    pending = pending.filter { clip in
      guard now.timeIntervalSince(clip.recordedAt) <= StreamingStagedAudio.retention else {
        expired.append(clip.audioURL)
        return false
      }
      return resolve(clip.filename) == clip.audioURL
    }
    while pending.count > Self.capacity {
      expired.append(pending.removeFirst().audioURL)
    }
    for url in expired { removeIfUnreferenced(url) }

    guard let saved else { return }
    var records = pending.map(\.record)
    if let active { records.append(active.record) }
    guard records != saved else { return }
    do {
      try storage.saveRecoverableStagedAudios(records)
      self.saved = records
    } catch {
      // The write may have committed. The next pass re-reads before merging.
      self.saved = nil
    }
  }
}
