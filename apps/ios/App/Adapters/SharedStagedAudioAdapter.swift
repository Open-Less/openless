import Foundation
import OpenLessShared

/// Real App Group staged audio store backed by `StreamingStagedAudio` path validation
/// and atomic `Mailbox` KV persistence. Never scans the directory for unknown files.
@MainActor
final class SharedStagedAudioAdapter: StagedAudioPort {
  private let containerURLProvider: () -> URL?
  private let mailboxProvider: () -> Mailbox?

  init(
    containerURLProvider: @escaping () -> URL?,
    mailboxProvider: @escaping () -> Mailbox?
  ) {
    self.containerURLProvider = containerURLProvider
    self.mailboxProvider = mailboxProvider
  }

  convenience init(containerURL: URL, mailbox: Mailbox?) {
    self.init(containerURLProvider: { containerURL }, mailboxProvider: { mailbox })
  }

  func resolveStagedAudioURL(filename: String) -> URL? {
    guard let containerURL = containerURLProvider(),
          let candidate = StreamingStagedAudio.fileURL(in: containerURL, filename: filename)
    else {
      return nil
    }
    let baseDir = StreamingStagedAudio.directoryURL(in: containerURL)
    guard Self.isSafeRegularFile(
      candidate,
      inside: baseDir,
      containerURL: containerURL,
      expectedFilename: filename
    ) else {
      return nil
    }
    return candidate.resolvingSymlinksInPath().standardizedFileURL
  }

  func removeStagedAudio(at url: URL) {
    guard let safeURL = resolveStagedAudioURL(filename: url.lastPathComponent),
          safeURL == url.resolvingSymlinksInPath().standardizedFileURL
    else {
      return
    }
    try? FileManager.default.removeItem(at: safeURL)
  }

  func loadRecoverableStagedAudios() throws -> [PersistedStagedAudioRecord] {
    guard containerURLProvider() != nil, let mailbox = mailboxProvider() else { throw ContractError.unavailable }
    return try mailbox.value([PersistedStagedAudioRecord].self, for: PersistedStagedAudioRecord.mailboxKey) ?? []
  }

  func saveRecoverableStagedAudios(_ records: [PersistedStagedAudioRecord]) throws {
    guard let mailbox = mailboxProvider() else { throw ContractError.unavailable }
    if records.isEmpty {
      try mailbox.remove(for: PersistedStagedAudioRecord.mailboxKey)
    } else {
      try mailbox.set(records, for: PersistedStagedAudioRecord.mailboxKey)
    }
  }

  private static func isSafeRegularFile(
    _ candidate: URL,
    inside baseDir: URL,
    containerURL: URL,
    expectedFilename: String
  ) -> Bool {
    let fm = FileManager.default
    guard let baseAttrs = try? fm.attributesOfItem(atPath: baseDir.path),
          (baseAttrs[.type] as? FileAttributeType) == .typeDirectory
    else {
      return false
    }
    let resolvedContainer = containerURL.resolvingSymlinksInPath().standardizedFileURL
    let resolvedBase = baseDir.resolvingSymlinksInPath().standardizedFileURL
    guard resolvedBase.deletingLastPathComponent().path == resolvedContainer.path,
          resolvedBase.lastPathComponent == StreamingStagedAudio.directoryName
    else {
      return false
    }
    guard let fileAttrs = try? fm.attributesOfItem(atPath: candidate.path),
          (fileAttrs[.type] as? FileAttributeType) == .typeRegular,
          (fileAttrs[.referenceCount] as? NSNumber)?.intValue == 1
    else {
      return false
    }
    let resolvedFile = candidate.resolvingSymlinksInPath().standardizedFileURL
    return resolvedFile.deletingLastPathComponent().path == resolvedBase.path
      && resolvedFile.lastPathComponent == expectedFilename
  }
}
