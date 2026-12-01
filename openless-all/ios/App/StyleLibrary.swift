import Combine
import Foundation
import SwiftUI

@MainActor
private enum StyleLibraryDiskCache {
  struct Payload: Codable {
    var snapshot: StyleLibrarySnapshot?
    var capabilities: StyleCapabilities?
    var translation: StyleTranslationConfiguration?
    var market: [MarketStyle]
    var marketPageLimit: Int
    var marketHasMore: Bool
    var marketFetchedAt: Date?
  }

  private static var memory: Payload?
  private static var loadedFromDisk = false

  private static var fileURL: URL? {
    FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first?
      .appendingPathComponent("OpenLessStyleLibraryCache.json")
  }

  static func load() -> Payload? {
    if loadedFromDisk { return memory }
    loadedFromDisk = true
    guard let url = fileURL, let data = try? Data(contentsOf: url),
          let decoded = try? JSONDecoder().decode(Payload.self, from: data) else {
      return nil
    }
    memory = decoded
    return decoded
  }

  static func update(_ mutate: (inout Payload) -> Void) {
    var current = load() ?? Payload(
      snapshot: nil,
      capabilities: nil,
      translation: nil,
      market: [],
      marketPageLimit: 20,
      marketHasMore: false,
      marketFetchedAt: nil
    )
    mutate(&current)
    memory = current
    loadedFromDisk = true
    if let url = fileURL, let data = try? JSONEncoder().encode(current) {
      try? data.write(to: url, options: .atomic)
    }
  }
}

/// Independent three-section state machine for Style Library (Installed / Market / Translation).
/// Eliminates cross-tab request drops (`load(silent: true)` racing `searchMarket`),
/// stale error bleed across tabs, and infinite loading traps (#1, #5).
@MainActor
final class StyleLibrary: ObservableObject {
  typealias Request = @MainActor ([String: Any]) async throws -> Data

  // MARK: - Section 1: Installed Styles
  @Published private(set) var snapshot: StyleLibrarySnapshot?
  @Published private(set) var capabilities: StyleCapabilities?
  @Published private(set) var localLoading = false
  @Published var installedError: String?

  // MARK: - Section 2: Style Market (independent from local load & translation)
  @Published private(set) var market: [MarketStyle] = []
  @Published private(set) var marketLoaded = false
  @Published private(set) var marketQuery = ""
  @Published private(set) var marketLoading = false
  @Published private(set) var marketLoadingMore = false
  @Published private(set) var marketHasMore = false
  @Published var marketError: String?

  // MARK: - Section 3: Translation Targets (independent loader + error state)
  @Published private(set) var translation: StyleTranslationConfiguration?
  @Published private(set) var translationLoading = false
  @Published var translationError: String?

  // MARK: - Shared Mutations & Feedback
  @Published private(set) var operation: String?
  @Published private(set) var activityBusy = false
  @Published private(set) var canCancelRead = false
  @Published private(set) var notice: String?
  @Published private(set) var activatingStyleID: String?
  @Published private(set) var silentReading = false
  @Published var error: String?
  @Published var pendingImport: URL?

  private var request: Request?
  private var connectionID = UUID()
  private let persistentCacheEnabled: Bool
  private var discardRead = false
  private var marketRequestEpoch: UInt64 = 0
  private var localRequestEpoch: UInt64 = 0
  private var translationRequestEpoch: UInt64 = 0
  private var marketCache: [String: (items: [MarketStyle], limit: Int, hasMore: Bool, fetchedAt: Date)] = [:]
  private let marketCacheTTL: TimeInterval = 90
  private let marketPageSize = 20
  private let marketMaxLimit = 200
  private var marketPageLimit = 20

  var ready: Bool { request != nil }
  /// Only blocks destructive/mutating operations; independent section reads queue cleanly on CoreBridge.
  var blocked: Bool { !ready || activityBusy || operation != nil }

  init(core: CoreBridge?) {
    persistentCacheEnabled = true
    connect(core)
  }
  init(request: @escaping Request) {
    persistentCacheEnabled = false
    self.request = request
  }

  private static func userFacingMutationError(_ error: Error) -> String {
    let raw = error.localizedDescription.lowercased()
    if raw.contains("developer mode required") {
      return "请在开发者模式中配置文字模型后使用此风格。"
    }
    if raw.contains("recovery_required") || raw.contains("recoveryrequired") {
      return "本机同步状态需要恢复，请前往账户与云同步处理。"
    }
    if raw.contains("recording or processing is active") {
      return "语音活动进行中，请稍后重试。"
    }
    return "保存未完成，请重试。"
  }

  private func hydrateFromDiskCache() {
    guard persistentCacheEnabled, let cached = StyleLibraryDiskCache.load() else { return }
    snapshot = cached.snapshot
    capabilities = cached.capabilities
    translation = cached.translation
    if !cached.market.isEmpty {
      market = cached.market
      marketLoaded = true
      marketPageLimit = max(marketPageSize, cached.marketPageLimit)
      marketHasMore = cached.marketHasMore
      if let fetchedAt = cached.marketFetchedAt {
        marketCache[""] = (
          items: cached.market,
          limit: marketPageLimit,
          hasMore: cached.marketHasMore,
          fetchedAt: fetchedAt
        )
      }
    }
  }

  func connect(_ core: CoreBridge?) {
    connectionID = UUID()
    if let core {
      request = { [weak core] action in
        guard let core else { throw DeveloperError.unavailable }
        return try await core.control(action)
      }
    } else {
      request = nil
    }
    snapshot = nil; capabilities = nil; translation = nil
    market = []; marketLoaded = false; marketQuery = ""; marketCache = [:]
    marketPageLimit = marketPageSize; marketLoadingMore = false; marketHasMore = false
    localLoading = false; marketLoading = false; translationLoading = false
    installedError = nil; marketError = nil; translationError = nil
    operation = nil; canCancelRead = false; activatingStyleID = nil; silentReading = false
    error = nil; notice = nil; pendingImport = nil
    if core != nil {
      hydrateFromDiskCache()
    }
  }

  func setActivityBusy(_ value: Bool) { activityBusy = value }

  func cancelRead() {
    guard canCancelRead else { return }
    discardRead = true
    canCancelRead = false
    operation = nil
    notice = "已取消"
  }

  private func beginMutation(_ title: String, read: Bool = false) -> UUID? {
    guard !blocked, activatingStyleID == nil else { return nil }
    operation = title
    error = nil
    notice = nil
    discardRead = false
    canCancelRead = read
    return connectionID
  }

  private func finishMutation(_ id: UUID) {
    if connectionID == id {
      operation = nil
      canCancelRead = false
    }
  }

  private func call<T: Decodable>(_ action: [String: Any], id: UUID) async throws -> T {
    guard let request, connectionID == id else { throw CancellationError() }
    let data = try await request(action)
    try Task.checkCancellation()
    guard connectionID == id else { throw CancellationError() }
    return try JSONDecoder().decode(T.self, from: data)
  }

  private func readInstalled(_ id: UUID) async throws {
    let library: StyleLibrarySnapshot = try await call(["action": "styleLibrary"], id: id)
    let capability: StyleCapabilities = try await call(["action": "capabilitySnapshot"], id: id)
    snapshot = library
    capabilities = capability
    installedError = nil
    if persistentCacheEnabled {
      StyleLibraryDiskCache.update {
        $0.snapshot = library
        $0.capabilities = capability
      }
    }
  }

  /// Loads installed styles and capabilities independently without racing Translation or Market reads (P1-3).
  func load(silent: Bool = false) async {
    guard ready, !activityBusy, !localLoading else { return }
    let id = connectionID
    localRequestEpoch &+= 1
    let epoch = localRequestEpoch
    localLoading = true
    if silent { silentReading = true }
    defer {
      if connectionID == id && localRequestEpoch == epoch {
        localLoading = false
        silentReading = false
      }
    }
    do {
      try await readInstalled(id)
      if connectionID == id && localRequestEpoch == epoch {
        error = nil
      }
    } catch {
      if connectionID == id && localRequestEpoch == epoch && !(error is CancellationError) {
        let msg = error.localizedDescription
        installedError = msg
        if !silent { self.error = msg }
      }
    }
  }

  /// Dedicated independent loader for Translation Targets screen (#5).
  func loadTranslation(force: Bool = false) async {
    guard ready, !activityBusy else { return }
    if !force && (translation != nil || translationLoading) { return }
    let id = connectionID
    translationRequestEpoch &+= 1
    let epoch = translationRequestEpoch
    translationLoading = true
    translationError = nil
    defer {
      if connectionID == id && translationRequestEpoch == epoch {
        translationLoading = false
      }
    }
    do {
      let languages: StyleTranslationConfiguration = try await call(["action": "translationConfiguration"], id: id)
      let capability: StyleCapabilities = try await call(["action": "capabilitySnapshot"], id: id)
      guard connectionID == id && translationRequestEpoch == epoch else { return }
      translation = languages
      capabilities = capability
      translationError = nil
      if persistentCacheEnabled {
        StyleLibraryDiskCache.update {
          $0.translation = languages
          $0.capabilities = capability
        }
      }
    } catch {
      if connectionID == id && translationRequestEpoch == epoch && !(error is CancellationError) {
        translationError = error.localizedDescription
      }
    }
  }

  func detail(_ styleID: String) async throws -> StyleDetail {
    guard ready else { throw DeveloperError.unavailable }
    return try await call(["action": "styleDetail", "id": styleID], id: connectionID)
  }

  /// Independent Style Market search & refresh with short memory cache, epoch guard on cache hits (P1-2),
  /// and pull-up pagination that appends new items in place without moving existing cards.
  func searchMarket(query: String, force: Bool = false) async {
    struct Response: Decodable { let items: [MarketStyle] }
    guard ready else { return }
    let normalized = query.trimmingCharacters(in: .whitespacesAndNewlines)
    let id = connectionID
    marketRequestEpoch &+= 1
    let epoch = marketRequestEpoch
    if !force, let cached = marketCache[normalized], Date().timeIntervalSince(cached.fetchedAt) < marketCacheTTL {
      market = cached.items
      marketPageLimit = cached.limit
      marketHasMore = cached.hasMore
      marketLoaded = true
      marketLoading = false
      marketLoadingMore = false
      marketQuery = normalized
      marketError = nil
      return
    }
    marketLoading = true
    marketLoadingMore = false
    marketError = nil
    defer {
      if connectionID == id && marketRequestEpoch == epoch {
        marketLoading = false
      }
    }
    do {
      let limit = marketPageSize
      let result: Response = try await call(["action": "marketplaceList", "query": normalized, "limit": limit], id: id)
      guard connectionID == id && marketRequestEpoch == epoch else { return }
      let hasMore = result.items.count >= limit && limit < marketMaxLimit
      market = result.items
      marketPageLimit = limit
      marketHasMore = hasMore
      marketLoaded = true
      marketQuery = normalized
      marketError = nil
      let now = Date()
      marketCache[normalized] = (items: result.items, limit: limit, hasMore: hasMore, fetchedAt: now)
      if persistentCacheEnabled && normalized.isEmpty {
        StyleLibraryDiskCache.update {
          $0.market = result.items
          $0.marketPageLimit = limit
          $0.marketHasMore = hasMore
          $0.marketFetchedAt = now
        }
      }
    } catch {
      if connectionID == id && marketRequestEpoch == epoch && !(error is CancellationError) {
        marketError = error.localizedDescription
        marketQuery = normalized
      }
    }
  }

  /// Appends the next marketplace page strictly below existing items so visible card positions never jump.
  func loadMoreMarket() async {
    struct Response: Decodable { let items: [MarketStyle] }
    guard ready, !marketLoading, !marketLoadingMore, marketHasMore, marketPageLimit < marketMaxLimit else { return }
    let id = connectionID
    let epoch = marketRequestEpoch
    let query = marketQuery
    let nextLimit = min(marketPageLimit + marketPageSize, marketMaxLimit)
    marketLoadingMore = true
    defer {
      if connectionID == id && marketRequestEpoch == epoch {
        marketLoadingMore = false
      }
    }
    do {
      let result: Response = try await call(["action": "marketplaceList", "query": query, "limit": nextLimit], id: id)
      guard connectionID == id && marketRequestEpoch == epoch else { return }
      let existingIDs = Set(market.map(\.id))
      let appended = result.items.filter { !existingIDs.contains($0.id) }
      if !appended.isEmpty {
        market.append(contentsOf: appended)
      }
      marketPageLimit = nextLimit
      let hasMore = !appended.isEmpty && result.items.count >= nextLimit && nextLimit < marketMaxLimit
      marketHasMore = hasMore
      marketError = nil
      let now = Date()
      marketCache[query] = (items: market, limit: nextLimit, hasMore: hasMore, fetchedAt: now)
      if persistentCacheEnabled && query.isEmpty {
        StyleLibraryDiskCache.update {
          $0.market = market
          $0.marketPageLimit = nextLimit
          $0.marketHasMore = hasMore
          $0.marketFetchedAt = now
        }
      }
    } catch {
      if connectionID == id && marketRequestEpoch == epoch && !(error is CancellationError) {
        marketError = error.localizedDescription
      }
    }
  }

  func marketDetail(_ styleID: String) async throws -> MarketStyleDetail {
    struct Response: Decodable { let detail: MarketStyleDetail }
    guard ready else { throw DeveloperError.unavailable }
    let result: Response = try await call(["action": "marketplaceDetail", "id": styleID], id: connectionID)
    return result.detail
  }

  /// Optimistically toggles enabled state without layout-jumping top banners; rolls back on Core failure.
  func setEnabled(_ style: InstalledStyle, enabled: Bool) async {
    guard capabilities?.canChangeEnabled(style) == true, !blocked else { return }
    let previous = snapshot
    if let current = snapshot {
      let updatedPacks = current.packs.map { $0.id == style.id ? $0.replacing(enabled: enabled) : $0 }
      snapshot = current.replacing(packs: updatedPacks)
    }
    let id = connectionID
    localRequestEpoch &+= 1
    do {
      struct Response: Decodable {}
      let _: Response = try await call(["action": "setStyleEnabled", "id": style.id, "enabled": enabled], id: id)
      try await readInstalled(id)
    } catch {
      if connectionID == id && !(error is CancellationError) {
        snapshot = previous
        self.error = error.localizedDescription
        self.installedError = error.localizedDescription
        DialogAPI.shared.showTransientNotice(Self.userFacingMutationError(error), isError: true)
      }
    }
  }

  /// Optimistically activates a style card immediately without blocking or spinner jump; rolls back on failure.
  func activate(_ style: InstalledStyle) async {
    guard capabilities?.canActivate(style) == true, !blocked, activatingStyleID == nil else { return }
    let previous = snapshot
    if let current = snapshot {
      let updatedPacks = current.packs.map { $0.replacing(active: $0.id == style.id) }
      snapshot = current.replacing(packs: updatedPacks, activeStylePackId: style.id)
    }
    let id = connectionID
    activatingStyleID = style.id
    localRequestEpoch &+= 1
    defer { if connectionID == id { activatingStyleID = nil } }
    do {
      struct Response: Decodable {}
      let _: Response = try await call(["action": "activateStyle", "id": style.id], id: id)
      try await readInstalled(id)
    } catch {
      if connectionID == id && !(error is CancellationError) {
        snapshot = previous
        self.error = error.localizedDescription
        self.installedError = error.localizedDescription
        DialogAPI.shared.showTransientNotice(Self.userFacingMutationError(error), isError: true)
      }
    }
  }

  /// Optimistically reorders translation targets in-place so consecutive taps glide cleanly; rolls back on failure.
  func reorderTranslationTargetsOptimistic(_ targets: [String], animation: Animation? = nil) async {
    guard ready, !activityBusy else { return }
    let previous = translation
    if let current = translation {
      withAnimation(animation) {
        translation = current.replacing(orderedTargets: targets)
      }
    }
    let id = connectionID
    translationRequestEpoch &+= 1
    let epoch = translationRequestEpoch
    do {
      let result: StyleTranslationConfiguration = try await call(
        ["action": "reorderTranslationTargets", "targets": targets],
        id: id
      )
      guard connectionID == id && translationRequestEpoch == epoch else { return }
      translation = result
      translationError = nil
      capabilities = try await call(["action": "capabilitySnapshot"], id: id)
    } catch {
      if connectionID == id && translationRequestEpoch == epoch && !(error is CancellationError) {
        translation = previous
        translationError = error.localizedDescription
        DialogAPI.shared.showTransientNotice("排序保存失败，已恢复原顺序。", isError: true)
      }
    }
  }

  func remove(_ style: InstalledStyle) async {
    guard style.canRemove else { return }
    await mutate(["action": "removeStyle", "id": style.id])
  }

  func install(_ styleID: String, displayName: String? = nil) async -> Bool {
    guard let id = beginMutation("正在安装风格…") else { return false }
    defer { finishMutation(id) }
    let progressID = DialogAPI.shared.beginProgressNotification(
      "style.install.\(styleID)",
      icon: .sparkles,
      title: displayName.map { "正在安装「\($0)」" } ?? "正在安装风格",
      detail: "正在下载并校验…",
      progress: 0.35
    )
    do {
      struct Response: Decodable {}
      let _: Response = try await call(["action": "marketplaceInstall", "id": styleID], id: id)
      localRequestEpoch &+= 1
      try await readInstalled(id)
      DialogAPI.shared.completeProgressNotification(
        id: progressID,
        title: "已安装到我的风格",
        detail: displayName ?? styleID
      )
      return true
    } catch {
      if connectionID == id && !(error is CancellationError) {
        self.error = error.localizedDescription
        self.installedError = error.localizedDescription
        DialogAPI.shared.completeProgressNotification(
          id: progressID,
          title: "安装未完成",
          detail: "请检查网络后重试",
          failed: true
        )
      } else {
        DialogAPI.shared.dismissProgressNotification(id: progressID)
      }
      return false
    }
  }

  private func mutate(_ action: [String: Any], localStyleID: String? = nil) async {
    let token: UUID
    if let localStyleID {
      guard !blocked, activatingStyleID == nil else { return }
      error = nil
      installedError = nil
      discardRead = false
      activatingStyleID = localStyleID
      token = connectionID
    } else {
      guard let id = beginMutation("正在保存…") else { return }
      token = id
    }
    let id = token
    defer {
      if localStyleID != nil {
        if connectionID == id { activatingStyleID = nil }
      } else {
        finishMutation(id)
      }
    }
    do {
      struct Response: Decodable {}
      let _: Response = try await call(action, id: id)
      if localStyleID == nil { notice = "已保存" }
      localRequestEpoch &+= 1
      do {
        try await readInstalled(id)
      } catch {
        if connectionID == id && !(error is CancellationError) {
          let message = "Core 已保存，但刷新失败；请刷新后再操作。\n" + error.localizedDescription
          self.error = message
          self.installedError = message
        }
      }
    } catch {
      if connectionID == id && !(error is CancellationError) {
        self.error = error.localizedDescription
        self.installedError = error.localizedDescription
      }
    }
  }

  func importPending() async {
    guard let source = pendingImport, let policy = snapshot?.archive,
          let id = beginMutation("正在导入风格包…") else { return }
    defer { finishMutation(id) }
    let fileName = source.lastPathComponent
    let progressID = DialogAPI.shared.beginProgressNotification(
      "style.import",
      icon: .doc,
      title: "正在导入风格包",
      detail: fileName,
      progress: 0.25
    )
    var staged: StyleArchiveImport.Staged?
    do {
      let copy = try await Task.detached { try StyleArchiveImport.stage(source: source, policy: policy) }.value
      staged = copy
      try Task.checkCancellation()
      guard connectionID == id else { throw CancellationError() }
      guard !activityBusy else { throw DeveloperError.rejected("语音活动进行中，请稍后重试导入。") }
      DialogAPI.shared.updateProgressNotification(id: progressID, detail: "正在解压与校验…", progress: 0.7)
      struct Response: Decodable {}
      let _: Response = try await call(["action": "importStyleArchive", "stagedFileName": copy.leaf], id: id)
      pendingImport = nil
      DialogAPI.shared.completeProgressNotification(
        id: progressID,
        title: "已导入风格包",
        detail: "可在我的风格中选择使用"
      )
      localRequestEpoch &+= 1
      do {
        try await readInstalled(id)
      } catch {
        if connectionID == id && !(error is CancellationError) {
          let msg = "已导入，但刷新失败；请勿重复导入，请先刷新。\n" + error.localizedDescription
          self.error = msg
          self.installedError = msg
        }
      }
    } catch {
      if connectionID == id && !(error is CancellationError) {
        self.error = error.localizedDescription
        self.installedError = error.localizedDescription
        DialogAPI.shared.completeProgressNotification(
          id: progressID,
          title: "导入未完成",
          detail: "请检查风格包后重试",
          failed: true
        )
      } else {
        DialogAPI.shared.dismissProgressNotification(id: progressID)
      }
    }
    if let staged {
      do { try staged.remove() } catch {
        if connectionID == id {
          self.error = [self.error, "临时 ZIP 清理失败：\(error.localizedDescription)"].compactMap { $0 }.joined(separator: "\n")
        }
      }
    }
  }

  func changeTranslationTargets(action: String, target: String? = nil, targets: [String]? = nil) async {
    guard ["addTranslationTarget", "deleteTranslationTarget", "reorderTranslationTargets", "selectTranslationTarget"].contains(action),
          let id = beginMutation("正在保存翻译目标…") else { return }
    defer { finishMutation(id) }
    var payload: [String: Any] = ["action": action]
    if let targets { payload["targets"] = targets }
    if let target { payload["target"] = target }
    translationRequestEpoch &+= 1
    do {
      let result: StyleTranslationConfiguration = try await call(payload, id: id)
      translation = result
      translationError = nil
      let updatedCapabilities: StyleCapabilities = try await call(["action": "capabilitySnapshot"], id: id)
      capabilities = updatedCapabilities
      if persistentCacheEnabled {
        StyleLibraryDiskCache.update {
          $0.translation = result
          $0.capabilities = updatedCapabilities
        }
      }
    } catch {
      if connectionID == id && !(error is CancellationError) {
        if translation == nil {
          translationError = error.localizedDescription
        }
        self.error = error.localizedDescription
        DialogAPI.shared.showTransientNotice(Self.userFacingMutationError(error), isError: true)
      }
    }
  }

  func setTranslationTarget(_ target: String) async {
    guard let id = beginMutation("正在保存翻译目标…") else { return }
    defer { finishMutation(id) }
    translationRequestEpoch &+= 1
    do {
      let result: StyleTranslationConfiguration = try await call(["action": "setTranslationTarget", "targetLanguage": target], id: id)
      translation = result
      translationError = nil
      let updatedCapabilities: StyleCapabilities = try await call(["action": "capabilitySnapshot"], id: id)
      capabilities = updatedCapabilities
      if persistentCacheEnabled {
        StyleLibraryDiskCache.update {
          $0.translation = result
          $0.capabilities = updatedCapabilities
        }
      }
    } catch {
      if connectionID == id && !(error is CancellationError) {
        if translation == nil {
          translationError = error.localizedDescription
        }
        self.error = error.localizedDescription
        DialogAPI.shared.showTransientNotice(Self.userFacingMutationError(error), isError: true)
      }
    }
  }
}
