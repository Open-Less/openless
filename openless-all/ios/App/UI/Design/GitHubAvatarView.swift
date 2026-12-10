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

  func cachedImage(for key: String) -> UIImage? {
    if let hit = memoryCache.object(forKey: key as NSString) {
      return hit
    }
    if let diskURL = diskFileURL(for: key),
       let data = try? Data(contentsOf: diskURL),
       let image = UIImage(data: data)
    {
      memoryCache.setObject(image, forKey: key as NSString)
      return image
    }
    return nil
  }

  func loadImage(primaryURL: URL, fallbackURL: URL?, cacheKey: String) async -> UIImage? {
    if let cached = cachedImage(for: cacheKey) {
      return cached
    }
    if let existing = inFlightTasks[cacheKey] {
      return await existing.value
    }

    let task = Task<UIImage?, Never> {
      let candidates = [primaryURL, fallbackURL].compactMap { $0 }
      for url in candidates {
        if Task.isCancelled { return nil }
        if let fetched = await fetchImage(from: url) {
          saveToDisk(data: fetched.data, for: cacheKey)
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

  private func fetchImage(from url: URL) async -> (image: UIImage, data: Data)? {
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

  private func cacheDirectory() -> URL? {
    guard let base = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first else {
      return nil
    }
    let dir = base.appendingPathComponent("OpenLessGitHubAvatars", isDirectory: true)
    try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    return dir
  }

  private func diskFileURL(for key: String) -> URL? {
    guard let dir = cacheDirectory() else { return nil }
    let digest = SHA256.hash(data: Data(key.utf8))
    let hex = digest.map { String(format: "%02x", $0) }.joined()
    return dir.appendingPathComponent("\(hex).img")
  }

  private func saveToDisk(data: Data, for key: String) {
    guard let url = diskFileURL(for: key) else { return }
    try? data.write(to: url, options: .atomic)
  }
}

// MARK: - Circular GitHub Avatar View (with Instant Offline Cache & Kubai Fallback)

struct GitHubAvatarView: View {
  let status: AccountStatus?
  var size: CGFloat = 48
  var fallbackIconSize: CGFloat = 28

  @State private var loadedImage: UIImage?
  @State private var loadedKey: String?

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
        .fill(AppDesign.accentSoft)

      if let image = displayedImage {
        Image(uiImage: image)
          .resizable()
          .scaledToFill()
          .clipShape(Circle())
          .transition(.opacity)
      } else {
        KubaiDuotoneIcon(
          isSignedIn ? .userCheck : .user,
          tint: AppDesign.accent,
          size: fallbackIconSize
        )
      }
    }
    .frame(width: size, height: size)
    .overlay(
      Circle()
        .strokeBorder(AppDesign.cardBorder, lineWidth: displayedImage == nil ? 0 : 0.75)
    )
    .clipShape(Circle())
    .task(id: cacheKey) {
      guard let key = cacheKey, let primaryURL = status?.profileAvatarURL else {
        loadedImage = nil
        loadedKey = nil
        return
      }
      if let cached = GitHubAvatarLoader.shared.cachedImage(for: key) {
        loadedImage = cached
        loadedKey = key
        return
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
