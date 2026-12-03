import OpenLessShared
import SwiftUI

// MARK: - L2 Typing Settings Screen

struct TypingSettingsScreen: View {
  @ObservedObject var controller: AppController
  @ObservedObject var styleLibrary: StyleLibrary
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "键盘输入")
          FlatGroupContainer {
            HStack {
              Text("键盘默认语言")
                .font(.body)
                .foregroundStyle(AppDesign.ink)
              Spacer()
              Picker("键盘默认语言", selection: $controller.preferences.language) {
                ForEach(KeyboardLanguage.allCases, id: \.self) { lang in
                  Text(lang.title).tag(lang)
                }
              }
              .pickerStyle(.menu)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 52)

            FlatRowDivider()

            HStack {
              Text("长按空格行为")
                .font(.body)
                .foregroundStyle(AppDesign.ink)
              Spacer()
              Picker("长按空格行为", selection: $controller.preferences.spaceHold) {
                ForEach(SpaceHoldAction.allCases, id: \.self) { action in
                  Text(action.title).tag(action)
                }
              }
              .pickerStyle(.menu)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 52)
          }
        }

        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "触感与反馈")
          FlatGroupContainer {
            Toggle("按键震动反馈", isOn: $controller.preferences.haptics)
              .padding(.horizontal, 16)
              .frame(minHeight: 52)

            FlatRowDivider()

            Toggle("按键提示音", isOn: $controller.preferences.keySound)
              .padding(.horizontal, 16)
              .frame(minHeight: 52)
          }
        }

        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "翻译联动")
          FlatGroupContainer {
            Button {
              AppHaptics.selection()
              router.push(.translation)
            } label: {
              HStack {
                Text("管理翻译输出语言")
                  .font(.body)
                  .foregroundStyle(AppDesign.ink)
                Spacer()
                KubaiLineIcon(.chevR, size: 13)
                  .foregroundStyle(AppDesign.inkTertiary)
              }
              .padding(.horizontal, 16)
              .frame(minHeight: 52)
              .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
          }
        }
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges()
    .opaqueRouteSurface()
    .navigationTitle("输入习惯")
    .navigationBarTitleDisplayMode(.inline)
  }
}
