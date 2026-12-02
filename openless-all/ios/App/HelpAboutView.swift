import SwiftUI

struct HelpAboutView: View {
  enum Section {
    case help, releaseNotes, privacy, licenses

    var title: String {
      switch self {
      case .help: "帮助中心"
      case .releaseNotes: "版本说明"
      case .privacy: "隐私与数据"
      case .licenses: "开源许可"
      }
    }
  }

  let section: Section
  @State private var licenseFiles: [(name: String, content: String)] = []

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 14) {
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
    .softScrollEdges([.top, .bottom])
    .navigationTitle(section.title)
    .navigationBarTitleDisplayMode(.inline)
    .task {
      if section == .licenses && licenseFiles.isEmpty {
        licenseFiles = loadLicenses()
      }
    }
  }

  private var helpContent: some View {
    VStack(spacing: 12) {
      infoCard(title: "如何开始语音输入", body: "在系统设置中启用 OpenLess 键盘并允许完全访问，切至 OpenLess 键盘后按住蓝色麦克风按钮说话即可。")
      infoCard(title: "切换表达风格与翻译", body: "在键盘顶栏轻点模式胶囊，可切换原文、已安装的风格润色或目标翻译语言。")
      infoCard(title: "自定义个人词典", body: "在词典页添加专有名词或人名，并同步至键盘，可提升识别准确率。")
    }
  }

  private var releaseNotesContent: some View {
    VStack(spacing: 12) {
      let version = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0.1.0"
      infoCard(title: "OpenLess \(version)", body: "全新 Apple Liquid Glass 导航与悬浮控制体验，优化历史、词典、风格市场、翻译及端到端加密云同步流程。")
    }
  }

  private var privacyContent: some View {
    VStack(spacing: 12) {
      infoCard(title: "本机优先", body: "默认语音识别（SenseVoice Small）完全在设备本机离线运行，录音仅在您主动触发时采集，结束后立即释放麦克风。")
      infoCard(title: "端到端加密云同步", body: "历史文本、词典、风格和润色模式在本机加密后同步。录音、模型配置、密钥和界面设置保留在本机。")
      infoCard(title: "数据管理", body: "您可随时在历史页面删除单条或全部记录，或在账户页面删除云端加密备份。")
    }
  }

  private var licensesContent: some View {
    VStack(alignment: .leading, spacing: 12) {
      infoCard(title: "特别鸣谢", body: "OpenLess 基于众多优秀的开源项目构建，包括 Rime、SenseVoice、Dictus、RNNoise 等。")

      if licenseFiles.isEmpty {
        FlatEmptyStateView(icon: "doc.plaintext", title: "开源许可文件已随应用打包")
          .flatCard(padding: 8)
      } else {
        ForEach(licenseFiles, id: \.name) { item in
          DisclosureGroup {
            Text(item.content)
              .font(.system(.caption2, design: .monospaced))
              .foregroundStyle(AppDesign.inkSecondary)
              .frame(maxWidth: .infinity, alignment: .leading)
              .padding(.top, 8)
          } label: {
            Text(item.name)
              .font(.subheadline.weight(.medium))
              .foregroundStyle(AppDesign.ink)
          }
          .flatCard(padding: 14)
        }
      }
    }
  }

  private func infoCard(title: String, body: String) -> some View {
    VStack(alignment: .leading, spacing: 6) {
      Text(title)
        .font(.headline)
        .foregroundStyle(AppDesign.ink)
      Text(body)
        .font(.subheadline)
        .foregroundStyle(AppDesign.inkSecondary)
        .fixedSize(horizontal: false, vertical: true)
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .flatCard()
  }

  private func loadLicenses() -> [(name: String, content: String)] {
    guard let dir = Bundle.main.url(forResource: "Licenses", withExtension: nil),
          let urls = try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil)
    else { return [] }
    var seen = Set<String>()
    return urls
      .filter { $0.pathExtension == "txt" }
      .sorted { $0.lastPathComponent.localizedCaseInsensitiveCompare($1.lastPathComponent) == .orderedAscending }
      .compactMap { url in
        let name = url.deletingPathExtension().lastPathComponent
        guard seen.insert(name).inserted,
              let content = try? String(contentsOf: url, encoding: .utf8)
        else { return nil }
        return (name, content)
      }
  }
}
