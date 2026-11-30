import SwiftUI

extension AccountStatus {
  var profileLogin: String? {
    guard case .verifiedLogin(let login) = authentication else { return nil }
    return login
  }
}

struct AccountProfileHeader: View {
  let status: AccountStatus?
  var compact = false

  private var login: String? { status?.profileLogin }
  private var avatarURL: URL? {
    login.flatMap { URL(string: "https://github.com/\($0).png?size=256") }
  }

  private var avatar: some View {
    Group {
      if let avatarURL {
        AsyncImage(url: avatarURL) { image in
          image.resizable().scaledToFill()
        } placeholder: {
          avatarPlaceholder
        }
      } else {
        avatarPlaceholder
      }
    }
    .frame(width: compact ? 44 : 84, height: compact ? 44 : 84)
    .clipShape(Circle())
    .overlay(Circle().strokeBorder(AppDesign.outline, lineWidth: compact ? 0.5 : 1))
    .accessibilityHidden(true)
  }

  private var avatarPlaceholder: some View {
    ZStack {
      Circle()
        .fill(login != nil ? AppDesign.accentSoft : AppDesign.surface2)
      KubaiIconView(
        login != nil ? .userCheck : .person,
        size: compact ? 22 : 36,
        strokeWidth: 1.85,
        color: login != nil ? AppDesign.accent : AppDesign.ink2
      )
    }
  }

  var body: some View {
    if compact {
      HStack(spacing: 12) {
        avatar
        VStack(alignment: .leading, spacing: 2) {
          Group {
            if let login {
              Text(verbatim: login)
            } else {
              Text("登录 OpenLess")
            }
          }
            .font(.headline)
            .lineLimit(1)
            .minimumScaleFactor(0.75)
            .foregroundStyle(.primary)
            .accessibilityIdentifier("profileName")
          Text(LocalizedStringKey(login == nil ? "使用 GitHub 登录" : "GitHub 已登录"))
            .font(.caption)
            .foregroundStyle(AppDesign.ink2)
            .lineLimit(1)
        }
        Spacer(minLength: 0)
      }
      .frame(minHeight: 48)
    } else {
      VStack(spacing: 10) {
        avatar
        Group {
          if let login {
            Text(verbatim: login)
          } else {
            Text("欢迎使用 OpenLess")
          }
        }
          .font(.title2.weight(.semibold))
          .lineLimit(1)
          .minimumScaleFactor(0.75)
          .foregroundStyle(.primary)
          .accessibilityIdentifier("profileName")
        Text(LocalizedStringKey(login == nil ? "登录 GitHub" : "GitHub 账户"))
          .font(.subheadline)
          .foregroundStyle(AppDesign.ink2)
      }
      .frame(maxWidth: .infinity)
      .padding(.vertical, 24)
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
