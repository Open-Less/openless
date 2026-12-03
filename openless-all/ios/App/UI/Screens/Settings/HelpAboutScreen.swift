import SwiftUI

// MARK: - L2 Help, Release Notes, Privacy & Licenses Screen

struct HelpAboutScreen: View {
  enum SectionKind {
    case help
    case releaseNotes
    case privacy
    case licenses

    var navigationTitle: String {
      switch self {
      case .help: "使用帮助"
      case .releaseNotes: "更新日志"
      case .privacy: "隐私与安全"
      case .licenses: "开源许可"
      }
    }
  }

  let section: SectionKind

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.item) {
        switch section {
        case .help:
          infoCard(
            title: "如何启用 OpenLess 键盘",
            detail: "前往 系统设置 > 通用 > 键盘 > 添加新键盘，选择 OpenLess，然后打开「允许完全访问」。"
          )
          infoCard(
            title: "如何使用语音润色与翻译",
            detail: "在键盘工具栏或样式页切换当前风格；进入「设置 > 翻译语言」添加目标语种即可快速输出译文。"
          )
          infoCard(
            title: "词典自动记忆与手动词条",
            detail: "在词典页面手动添加人名与专有名词，可提升识别准确度；也支持批量多选管理或同步至键盘。"
          )

        case .releaseNotes:
          infoCard(
            title: "界面与交互重构",
            detail: "采用 8 层空间骨架、原生 Liquid Glass 导航与底栏、轻量级悬浮词条编辑器及端到端加密同步。"
          )

        case .privacy:
          infoCard(
            title: "端到端加密与本地存储",
            detail: "录音与识别历史默认保存在本机应用沙盒中；开启云同步后，词典、风格及配置均使用您的同步密码进行端到端加密。"
          )

        case .licenses:
          infoCard(
            title: "开源组件声明",
            detail: "OpenLess 使用来自开源社区的语音识别与音频处理组件，详细许可协议随应用构建附带。"
          )
        }
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges()
    .opaqueRouteSurface()
    .navigationTitle(section.navigationTitle)
    .navigationBarTitleDisplayMode(.inline)
  }

  private func infoCard(title: String, detail: String) -> some View {
    RigidCardContainer {
      VStack(alignment: .leading, spacing: 6) {
        Text(title)
          .font(.headline.weight(.semibold))
          .foregroundStyle(AppDesign.ink)
        Text(detail)
          .font(.subheadline)
          .foregroundStyle(AppDesign.inkSecondary)
          .fixedSize(horizontal: false, vertical: true)
      }
      .padding(AppDesign.Space.card)
      .frame(maxWidth: .infinity, alignment: .leading)
    }
  }
}
