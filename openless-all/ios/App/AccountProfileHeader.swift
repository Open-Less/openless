import SwiftUI
import UIKit

/// Memory + disk cache for GitHub user avatars so Settings & Account screens render
/// the user's avatar immediately on frame 0 across restarts without placeholder flashes.
@MainActor
private final class GitHubAvatarCache {
  static let shared = GitHubAvatarCache()
  private let memory = NSCache<NSString, UIImage>()
  private var inFlight: Set<String> = []
  private let refreshInterval: TimeInterval = 24 * 60 * 60

  private init() {
    memory.countLimit = 16
  }

  private func fileURL(for login: String) -> URL? {
    guard let root = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first else {
      return nil
    }
    let dir = root.appendingPathComponent("OpenLessAvatars", isDirectory: true)
    try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let safe = login.lowercased().filter { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-") }
    guard !safe.isEmpty else { return nil }
    return dir.appendingPathComponent("\(safe).png")
  }

  func cachedImage(for login: String) -> (image: UIImage, stale: Bool)? {
    let key = login.lowercased() as NSString
    if let mem = memory.object(forKey: key) {
      let stale = isDiskFileStale(for: login)
      return (mem, stale)
    }
    guard let url = fileURL(for: login),
          let data = try? Data(contentsOf: url),
          let image = UIImage(data: data) else {
      return nil
    }
    memory.setObject(image, forKey: key)
    return (image, isDiskFileStale(for: login))
  }

  private func isDiskFileStale(for login: String) -> Bool {
    guard let url = fileURL(for: login),
          let attrs = try? FileManager.default.attributesOfItem(atPath: url.path),
          let modified = attrs[.modificationDate] as? Date else {
      return true
    }
    return Date().timeIntervalSince(modified) > refreshInterval
  }

  func fetch(login: String, githubID: UInt64?) async -> UIImage? {
    let normalized = login.lowercased()
    if inFlight.contains(normalized) { return memory.object(forKey: normalized as NSString) }
    inFlight.insert(normalized)
    defer { inFlight.remove(normalized) }

    var candidateURLs: [URL] = []
    if let githubID, let url = URL(string: "https://avatars.githubusercontent.com/u/\(githubID)?s=256&v=4") {
      candidateURLs.append(url)
    }
    if let url = URL(string: "https://github.com/\(login).png?size=256") {
      candidateURLs.append(url)
    }

    for url in candidateURLs {
      var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 10)
      request.setValue("image/*", forHTTPHeaderField: "Accept")
      if let (data, response) = try? await URLSession.shared.data(for: request),
         let http = response as? HTTPURLResponse,
         (200..<300).contains(http.statusCode),
         let image = UIImage(data: data) {
        memory.setObject(image, forKey: normalized as NSString)
        if let fileURL = fileURL(for: login), let png = image.pngData() {
          try? png.write(to: fileURL, options: .atomic)
        }
        return image
      }
    }
    return memory.object(forKey: normalized as NSString)
  }
}

private struct CachedGitHubAvatarView<Placeholder: View>: View {
  let login: String
  let githubID: UInt64?
  @ViewBuilder let placeholder: () -> Placeholder
  @State private var image: UIImage?

  init(login: String, githubID: UInt64?, @ViewBuilder placeholder: @escaping () -> Placeholder) {
    self.login = login
    self.githubID = githubID
    self.placeholder = placeholder
    _image = State(initialValue: GitHubAvatarCache.shared.cachedImage(for: login)?.image)
  }

  var body: some View {
    Group {
      if let image {
        Image(uiImage: image)
          .resizable()
          .scaledToFill()
      } else {
        placeholder()
      }
    }
    .task(id: "\(login)|\(githubID.map(String.init) ?? "")") {
      if let cached = GitHubAvatarCache.shared.cachedImage(for: login) {
        if image !== cached.image { image = cached.image }
        guard cached.stale else { return }
      }
      if let fetched = await GitHubAvatarCache.shared.fetch(login: login, githubID: githubID) {
        image = fetched
      }
    }
  }
}

extension AccountStatus {
  var profileLogin: String? {
    switch authentication {
    case .verifiedLogin(let login), .cachedOfflineLogin(let login):
      return login
    default:
      return nil
    }
  }
}

struct AccountProfileHeader: View {
  let status: AccountStatus?
  var compact = false

  private var login: String? { status?.profileLogin }
  private var isUnverifiedToken: Bool { status?.authentication == .unverified }
  private var isOfflineCached: Bool { status?.isOfflineCached == true }
  private var isCustomServerSignedIn: Bool {
    status?.sync.isCustomServerConfigured == true && status?.sync.e2ee?.authState == "signed_in"
  }
  private var avatarURL: URL? {
    login.flatMap { URL(string: "https://github.com/\($0).png?size=256") }
  }

  private var subtitleKey: String {
    guard let status else { return "使用 GitHub 登录与云同步" }
    if isUnverifiedToken {
      return "已检测到登录凭据 · 请联网刷新验证"
    }
    if login != nil {
      if isOfflineCached {
        return "GitHub 已登录（离线缓存） · 待联网验证"
      }
      if let e2ee = status.sync.e2ee {
        switch e2ee.summaryState {
        case .conflict:
          return "GitHub 已登录 · 云同步待处理冲突"
        case .syncing:
          return "GitHub 已登录 · 正在加密云同步"
        case .unlocked where e2ee.enabled:
          return "GitHub 已登录 · E2EE 云同步已开启"
        case .locked:
          return "GitHub 已登录 · E2EE 云同步待解锁"
        case .error:
          return "GitHub 已登录 · 云同步需要处理"
        case .unlocked, .disabled:
          return e2ee.enabled ? "GitHub 已登录 · E2EE 云同步已开启" : "GitHub 已登录 · E2EE 云同步未开启"
        }
      }
      return "GitHub 已登录"
    }
    if isCustomServerSignedIn {
      return "自建同步服务器已连接"
    }
    return "使用 GitHub 登录与云同步"
  }

  private var avatar: some View {
    Group {
      if let login {
        CachedGitHubAvatarView(login: login, githubID: status?.account?.githubID) {
          avatarPlaceholder
        }
      } else {
        avatarPlaceholder
      }
    }
    .frame(width: compact ? 60 : 84, height: compact ? 60 : 84)
    .clipShape(Circle())
    .overlay(Circle().strokeBorder(AppDesign.outline, lineWidth: compact ? 0.5 : 1))
    .accessibilityHidden(true)
  }

  private var avatarPlaceholder: some View {
    let iconColor: Color = {
      if login != nil { return isOfflineCached ? AppDesign.teal : AppDesign.accent }
      if isUnverifiedToken || isCustomServerSignedIn { return AppDesign.teal }
      return AppDesign.ink2
    }()
    let iconName: KubaiDuotoneIconName = {
      if login != nil { return .userCheck }
      if isCustomServerSignedIn { return .server }
      return .user
    }()
    return ZStack {
      Circle()
        .fill(login != nil && !isOfflineCached ? AppDesign.accentSoft : AppDesign.surface2)
      KubaiDuotoneIconView(
        iconName,
        size: compact ? 30 : 40,
        color: iconColor
      )
    }
  }

  var body: some View {
    if compact {
      HStack(spacing: 14) {
        avatar
        VStack(alignment: .leading, spacing: 4) {
          Group {
            if let login {
              Text(verbatim: login)
            } else if isUnverifiedToken {
              Text("GitHub 账户待验证")
            } else if isCustomServerSignedIn {
              Text("自建同步服务")
            } else {
              Text("登录 OpenLess")
            }
          }
          .font(.system(size: 20, weight: .semibold))
          .lineLimit(1)
          .minimumScaleFactor(0.75)
          .foregroundStyle(.primary)
          .accessibilityIdentifier("profileName")

          Text(LocalizedStringKey(subtitleKey))
            .font(.system(size: 13))
            .foregroundStyle(AppDesign.ink2)
            .lineLimit(2)
            .minimumScaleFactor(0.85)
            .fixedSize(horizontal: false, vertical: true)
        }
        Spacer(minLength: 0)
      }
      .frame(minHeight: 88)
    } else {
      VStack(spacing: 10) {
        avatar
        Group {
          if let login {
            Text(verbatim: login)
          } else if isUnverifiedToken {
            Text("GitHub 账户待验证")
          } else if isCustomServerSignedIn {
            Text("自建同步服务")
          } else {
            Text("欢迎使用 OpenLess")
          }
        }
        .font(.title2.weight(.semibold))
        .lineLimit(1)
        .minimumScaleFactor(0.75)
        .foregroundStyle(.primary)
        .accessibilityIdentifier("profileName")

        Text(LocalizedStringKey(subtitleKey))
          .font(.subheadline)
          .foregroundStyle(AppDesign.ink2)
          .multilineTextAlignment(.center)
          .fixedSize(horizontal: false, vertical: true)
      }
      .frame(maxWidth: .infinity)
      .padding(.vertical, 24)
      .padding(.horizontal, 16)
      .background(
        LinearGradient(
          colors: [AppDesign.accentSoft, AppDesign.surface],
          startPoint: .topLeading,
          endPoint: .bottomTrailing
        ),
        in: RoundedRectangle(cornerRadius: AppDesign.Radius.card, style: .continuous)
      )
      .overlay(
        RoundedRectangle(cornerRadius: AppDesign.Radius.card, style: .continuous)
          .strokeBorder(AppDesign.outline, lineWidth: 0.5)
      )
    }
  }
}
