import SwiftUI

// MARK: - L2 Help, Privacy & Open-Source Licenses Screen (P16)

struct HelpAboutScreen: View {
  enum SectionKind {
    case help
    case releaseNotes
    case privacy
    case licenses
  }

  let section: SectionKind
  let router: AppRouter

  @State private var licenseFiles: [(name: String, content: String)]
  private static var cachedLicenses: [(name: String, content: String)]?

  init(section: SectionKind, router: AppRouter) {
    self.section = section
    self.router = router
    self._licenseFiles = State(
      initialValue: section == .licenses ? (Self.cachedLicenses ?? []) : []
    )
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        switch section {
        case .help:
          helpContent
        case .releaseNotes:
          releaseNotesContent
        case .privacy:
          privacyContent
        case .licenses:
          licensesContent
        }
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges()
    .opaqueRouteSurface()
    .navigationTitle(navigationTitle)
    .navigationBarTitleDisplayMode(.inline)
    .task {
      guard section == .licenses, licenseFiles.isEmpty else { return }
      if let cached = Self.cachedLicenses {
        licenseFiles = cached
        return
      }
      let baseURL = Bundle.main.resourceURL?.appendingPathComponent("Licenses", isDirectory: true)
      let loaded = await Task.detached(priority: .userInitiated) {
        Self.loadBundledLicenses(from: baseURL)
      }.value
      Self.cachedLicenses = loaded
      licenseFiles = loaded
    }
  }

  private var navigationTitle: String {
    switch section {
    case .help: "帮助中心"
    case .releaseNotes: "版本说明"
    case .privacy: "数据与认证"
    case .licenses: "开源许可"
    }
  }

  private var helpContent: some View {
    VStack(alignment: .leading, spacing: AppDesign.Space.section) {
      VStack(alignment: .leading, spacing: 0) {
        FlatSectionHeader(title: "添加与切换键盘")
        RigidCardContainer {
          VStack(alignment: .leading, spacing: 10) {
            Text("在系统设置 → 通用 → 键盘中添加 OpenLess，然后在输入框长按地球键切换。基础中文和英文打字不需要完全访问；共享偏好和语音控制需要。")
              .font(.subheadline)
              .foregroundStyle(AppDesign.ink)
              .fixedSize(horizontal: false, vertical: true)
            Button {
              AppHaptics.selection()
              router.push(.keyboardInstallation)
            } label: {
              Text("添加键盘")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(.white)
                .padding(.horizontal, 16)
                .frame(height: 36)
                .contentShape(Capsule())
                .liquidGlassProminent(tint: AppDesign.accent)
            }
            .buttonStyle(LiquidGlassPressButtonStyle())
          }
          .padding(16)
          .frame(maxWidth: .infinity, alignment: .leading)
        }
      }

      VStack(alignment: .leading, spacing: 0) {
        FlatSectionHeader(title: "系统限制")
        RigidCardContainer {
          Text("第三方键盘不能用于系统密码框；部分应用可能禁止第三方键盘。系统语音识别能力与离线资源由 iOS 系统统一管理。")
            .font(.subheadline)
            .foregroundStyle(AppDesign.inkSecondary)
            .fixedSize(horizontal: false, vertical: true)
            .padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
      }
    }
  }

  private var releaseNotesContent: some View {
    RigidCardContainer {
      VStack(alignment: .leading, spacing: 10) {
        Text("OpenLess 移动版")
          .font(.headline)
          .foregroundStyle(AppDesign.ink)
        Text("支持双本地语音引擎（系统神经引擎与本地离线模型）、键盘免跳转采集与画中画保活、原生液态玻璃界面与端到端加密云同步。")
          .font(.subheadline)
          .foregroundStyle(AppDesign.inkSecondary)
          .fixedSize(horizontal: false, vertical: true)
      }
      .padding(16)
      .frame(maxWidth: .infinity, alignment: .leading)
    }
  }

  private var privacyContent: some View {
    VStack(alignment: .leading, spacing: AppDesign.Space.section) {
      RigidCardContainer {
        VStack(alignment: .leading, spacing: 12) {
          privacyPoint(icon: .mic, title: "只在你主动录音时采集", body: "录音结束后立即释放麦克风，绝不在空闲后台监听。")
          FlatRowDivider(leadingInset: 0)
          privacyPoint(icon: .lock, title: "密钥仅保存在本机钥匙串", body: "所有云端密钥与端到端加密密钥均由系统钥匙串加密保护，绝不进入键盘扩展。")
          FlatRowDivider(leadingInset: 0)
          privacyPoint(icon: .shield, title: "键盘不联网，不上传输入内容", body: "打字引擎完全运行在本机，仅在你主动触发语音时按已选提供商处理语音。")
        }
        .padding(16)
      }
    }
  }

  private func privacyPoint(icon: KubaiLineName, title: String, body: String) -> some View {
    HStack(alignment: .top, spacing: 12) {
      KubaiLineIcon(icon, size: 18, strokeWidth: 2.0)
        .foregroundStyle(AppDesign.accent)
        .padding(.top, 2)
      VStack(alignment: .leading, spacing: 3) {
        Text(title)
          .font(.subheadline.weight(.semibold))
          .foregroundStyle(AppDesign.ink)
        Text(body)
          .font(.caption)
          .foregroundStyle(AppDesign.inkSecondary)
          .fixedSize(horizontal: false, vertical: true)
      }
    }
  }

  private var licensesContent: some View {
    Group {
      if licenseFiles.isEmpty {
        RigidCardContainer {
          Text("请参阅工程中的许可文件。")
            .font(.subheadline)
            .foregroundStyle(AppDesign.inkSecondary)
            .padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
      } else {
        VStack(spacing: 12) {
          ForEach(licenseFiles, id: \.name) { file in
            RigidCardContainer {
              VStack(alignment: .leading, spacing: 8) {
                Text(file.name)
                  .font(.subheadline.weight(.semibold))
                  .foregroundStyle(AppDesign.ink)
                Text(file.content)
                  .font(.caption2.monospaced())
                  .foregroundStyle(AppDesign.inkSecondary)
                  .lineLimit(12)
              }
              .padding(14)
              .frame(maxWidth: .infinity, alignment: .leading)
            }
          }
        }
      }
    }
  }

  private nonisolated static func loadBundledLicenses(from baseURL: URL?) -> [(name: String, content: String)] {
    guard let baseURL,
          let items = try? FileManager.default.contentsOfDirectory(at: baseURL, includingPropertiesForKeys: nil)
    else {
      return []
    }
    return items
      .filter { $0.pathExtension.lowercased() == "txt" }
      .sorted { $0.lastPathComponent < $1.lastPathComponent }
      .compactMap { url in
        guard let text = try? String(contentsOf: url, encoding: .utf8) else { return nil }
        return (url.deletingPathExtension().lastPathComponent, text)
      }
  }
}
