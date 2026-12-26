import CryptoKit
import SwiftUI
import UIKit

// MARK: - Persistent In-Memory + Disk GitHub Avatar Cache

@MainActor
final class GitHubAvatarLoader {
  static let shared = GitHubAvatarLoader()

  private let memoryCache = NSCache<NSString, UIImage>()
  private var inFlightTasks: [String: Task<UIImage?, Never>] = [:]
  private let session: URLSession

  private init() {
    let config = URLSessionConfiguration.default
    config.requestCachePolicy = .returnCacheDataElseLoad
    config.timeoutIntervalForRequest = 12
    config.timeoutIntervalForResource = 20
    self.session = URLSession(configuration: config)
    self.memoryCache.countLimit = 32
  }

  /// Fast O(1) memory-only lookup safe for synchronous SwiftUI `body` evaluation.
  /// Never performs disk I/O or PNG/JPEG decoding on `@MainActor`.
  func cachedImage(for key: String) -> UIImage? {
    memoryCache.object(forKey: key as NSString)
  }

  func loadImage(primaryURL: URL, fallbackURL: URL?, cacheKey: String) async -> UIImage? {
    if let cached = cachedImage(for: cacheKey) {
      return cached
    }
    if let existing = inFlightTasks[cacheKey] {
      return await existing.value
    }

    let diskURL = Self.diskFileURL(for: cacheKey)
    let session = self.session
    let task = Task.detached(priority: .utility) { () -> UIImage? in
      if let diskURL,
         let data = try? Data(contentsOf: diskURL),
         let image = UIImage(data: data)
      {
        return image
      }

      let candidates = [primaryURL, fallbackURL].compactMap { $0 }
      for url in candidates {
        if Task.isCancelled { return nil }
        if let fetched = await Self.fetchImage(from: url, using: session) {
          if let diskURL {
            try? fetched.data.write(to: diskURL, options: .atomic)
          }
          return fetched.image
        }
      }
      return nil
    }

    inFlightTasks[cacheKey] = task
    let image = await task.value
    inFlightTasks[cacheKey] = nil
    if let image {
      memoryCache.setObject(image, forKey: cacheKey as NSString)
    }
    return image
  }

  private nonisolated static func fetchImage(
    from url: URL,
    using session: URLSession
  ) async -> (image: UIImage, data: Data)? {
    var request = URLRequest(url: url)
    request.setValue("image/*", forHTTPHeaderField: "Accept")
    guard let (data, response) = try? await session.data(for: request),
          let http = response as? HTTPURLResponse,
          (200..<300).contains(http.statusCode),
          !data.isEmpty,
          let image = UIImage(data: data)
    else {
      return nil
    }
    return (image, data)
  }

  private nonisolated static func cacheDirectory() -> URL? {
    guard let base = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first else {
      return nil
    }
    let dir = base.appendingPathComponent("OpenLessGitHubAvatars", isDirectory: true)
    try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    return dir
  }

  private nonisolated static func diskFileURL(for key: String) -> URL? {
    guard let dir = cacheDirectory() else { return nil }
    let digest = SHA256.hash(data: Data(key.utf8))
    let hex = digest.map { String(format: "%02x", $0) }.joined()
    return dir.appendingPathComponent("\(hex).img")
  }
}

// MARK: - Circular GitHub Avatar View (with Instant Offline Cache & Kubai Fallback)

struct GitHubAvatarView: View {
  let status: AccountStatus?
  var size: CGFloat = 48
  var fallbackIconSize: CGFloat = 28

  @State private var loadedImage: UIImage?
  @State private var loadedKey: String?
  @State private var isFetchingAvatar = false
  @StateObject private var skeletonGate = DelayedLoadingController()
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var isSignedIn: Bool {
    status?.profileLogin != nil
  }

  private var cacheKey: String? {
    guard let login = status?.profileLogin else { return nil }
    if let githubID = status?.profileGitHubID {
      return "gh-id-\(githubID)"
    }
    return "gh-login-\(login.lowercased())"
  }

  private var displayedImage: UIImage? {
    guard let cacheKey else { return nil }
    if loadedKey == cacheKey, let loadedImage {
      return loadedImage
    }
    return GitHubAvatarLoader.shared.cachedImage(for: cacheKey)
  }

  var body: some View {
    ZStack {
      Circle()
        .fill(AppDesign.surfaceSecondary)

      if let image = displayedImage {
        Image(uiImage: image)
          .resizable()
          .scaledToFill()
          .clipShape(Circle())
          .transition(.opacity)
      } else if isSignedIn && skeletonGate.isVisible {
        SkeletonBlock(width: size, height: size, cornerRadius: size * 0.5)
          .transition(.opacity)
      } else {
        KubaiLineIcon(
          isSignedIn ? .userCheck : .person,
          size: fallbackIconSize * 0.78,
          strokeWidth: 1.85
        )
        .foregroundStyle(AppDesign.ink)
      }
    }
    .frame(width: size, height: size)
    .animation(.easeOut(duration: 0.20), value: displayedImage != nil)
    .overlay(
      Circle()
        .strokeBorder(AppDesign.cardBorder, lineWidth: displayedImage == nil ? 0 : 0.75)
    )
    .clipShape(Circle())
    .task(id: cacheKey) {
      guard let key = cacheKey, let primaryURL = status?.profileAvatarURL else {
        loadedImage = nil
        loadedKey = nil
        isFetchingAvatar = false
        skeletonGate.update(active: false)
        return
      }
      if let cached = GitHubAvatarLoader.shared.cachedImage(for: key) {
        loadedImage = cached
        loadedKey = key
        isFetchingAvatar = false
        skeletonGate.update(active: false)
        return
      }
      isFetchingAvatar = true
      skeletonGate.update(active: true)
      defer {
        isFetchingAvatar = false
        skeletonGate.update(active: false)
      }
      let fetched = await GitHubAvatarLoader.shared.loadImage(
        primaryURL: primaryURL,
        fallbackURL: status?.profileFallbackAvatarURL,
        cacheKey: key
      )
      guard !Task.isCancelled else { return }
      if let fetched {
        withAnimation(.easeOut(duration: 0.18)) {
          loadedImage = fetched
          loadedKey = key
        }
      }
    }
  }
}
