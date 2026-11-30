import SwiftUI

struct HelpView: View {
  private struct HelpItem: Identifiable {
    let id = UUID()
    let icon: KubaiIconName
    let title: String
    let body: String
  }

  private let items: [HelpItem] = [
    HelpItem(
      icon: .keyboard,
      title: "键盘与完全访问",
      body: "在系统设置开启 OpenLess 键盘与完全访问后，即可在任意应用直接语音输入与润色。"
    ),
    HelpItem(
      icon: .sparkles,
      title: "风格、翻译与帮写",
      body: "在风格页切换默认润色风格；在键盘空格区触发语音后可上滑选择翻译语言。"
    ),
    HelpItem(
      icon: .book,
      title: "历史与词典",
      body: "历史记录保存最近转写与可恢复录音；词典词条会自动用于提升识别与候选准确度。"
    ),
    HelpItem(
      icon: .sliders,
      title: "基础打字与语音",
      body: "可在键盘布局与反馈中自定义键盘高度、默认打字布局、轻触反馈与按键声音。"
    ),
  ]

  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassSubpageNavBar(title: "帮助中心")

      ScrollView {
        VStack(alignment: .leading, spacing: 14) {
          ForEach(items) { item in
            VStack(alignment: .leading, spacing: 8) {
              HStack(spacing: 12) {
                IconTile(icon: item.icon, size: 28)
                Text(LocalizedStringKey(item.title))
                  .font(.subheadline.weight(.semibold))
              }
              Text(LocalizedStringKey(item.body))
                .font(.subheadline)
                .foregroundStyle(AppDesign.ink2)
                .lineSpacing(4)
                .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .productCard()
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 8)
        .padding(.bottom, 24)
      }
      .dockScrollClearance()
    }
    .background(AppDesign.canvas)
    .background(InteractivePopEnabler().frame(width: 0, height: 0))
    .navigationBarBackButtonHidden(true)
    .toolbar(.hidden, for: .navigationBar)
  }
}

struct ReleaseNotesView: View {
  private var version: String {
    Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.1.0"
  }

  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassSubpageNavBar(title: "版本说明")

      ScrollView {
        VStack(alignment: .leading, spacing: 20) {
          SettingsCard(title: "OpenLess · \(version)") {
            noteRow(icon: .waveform, text: "本地语音识别与中文全拼键盘")
            Divider().padding(.leading, 50)
            noteRow(icon: .sparkles, text: "风格库、市场安装、翻译与帮写")
            Divider().padding(.leading, 50)
            noteRow(icon: .book, text: "词典管理与键盘候选共享")
            Divider().padding(.leading, 50)
            noteRow(icon: .clock, text: "历史详情、录音恢复与重新润色")
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 8)
        .padding(.bottom, 24)
      }
      .dockScrollClearance()
    }
    .background(AppDesign.canvas)
    .background(InteractivePopEnabler().frame(width: 0, height: 0))
    .navigationBarBackButtonHidden(true)
    .toolbar(.hidden, for: .navigationBar)
  }

  private func noteRow(icon: KubaiIconName, text: String) -> some View {
    HStack(spacing: 12) {
      KubaiIconView(icon, size: 16, strokeWidth: 1.85, color: AppDesign.accent)
        .frame(width: 22)
      Text(LocalizedStringKey(text))
        .font(.subheadline)
        .foregroundStyle(.primary)
      Spacer()
    }
    .padding(.horizontal, 16)
    .frame(minHeight: 48)
  }
}
