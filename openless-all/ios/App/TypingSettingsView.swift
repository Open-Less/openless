import OpenLessShared
import SwiftUI

struct TypingSettingsView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var styleLibrary: StyleLibrary
  @ObservedObject var router: AppRouter
  @ObservedObject var dialogAPI: DialogAPI

  private var translationTargets: [String] {
    styleLibrary.translation?.orderedTargets ?? []
  }

  private var catalogByCode: [String: String] {
    Dictionary(uniqueKeysWithValues: (styleLibrary.translation?.catalog ?? []).map { ($0.code, $0.nativeName) })
  }

  private var currentTranslationLabel: String {
    guard let code = controller.preferences.translationOutputLanguage,
          translationTargets.contains(code)
    else {
      return translationTargets.first.map { catalogByCode[$0] ?? $0 } ?? "未配置"
    }
    return catalogByCode[code] ?? code
  }

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: AppDesign.Space.section) {
        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "输入布局")
          FlatGroupContainer {
            Button {
              AppHaptics.selection()
              let items = KeyboardLanguage.allCases.map { lang in
                DialogAPI.OriginMenuItem(
                  title: lang.title,
                  isSelected: controller.preferences.language == lang
                ) {
                  controller.preferences.language = lang
                }
              }
              dialogAPI.presentOriginMenu(anchorID: "typing.language", width: 204, items: items)
            } label: {
              HStack {
                Text("默认打字布局")
                  .font(.subheadline)
                  .foregroundStyle(AppDesign.ink)
                Spacer()
                Text(controller.preferences.language.title)
                  .font(.subheadline.weight(.medium))
                  .foregroundStyle(AppDesign.accent)
                Image(systemName: "chevron.up.chevron.down")
                  .font(.caption.weight(.semibold))
                  .foregroundStyle(AppDesign.inkTertiary)
              }
              .padding(.horizontal, 16)
              .frame(height: 50)
              .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .originMenuAnchor("typing.language", dialogAPI: dialogAPI)
          }
        }

        VStack(alignment: .leading, spacing: 0) {
          FlatSectionHeader(title: "翻译输出")
          FlatGroupContainer {
            if translationTargets.isEmpty {
              Button {
                AppHaptics.selection()
                router.push(.translation)
              } label: {
                HStack {
                  Text("翻译输出语言")
                    .font(.subheadline)
                    .foregroundStyle(AppDesign.ink)
                  Spacer()
                  Text("配置翻译")
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(AppDesign.accent)
                  Image(systemName: "chevron.right")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(AppDesign.inkTertiary)
                }
                .padding(.horizontal, 16)
                .frame(height: 50)
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
            } else {
              Button {
                AppHaptics.selection()
                var items = translationTargets.map { code in
                  DialogAPI.OriginMenuItem(
                    title: LocalizedStringKey(catalogByCode[code] ?? code),
                    isSelected: controller.preferences.translationOutputLanguage == code
                  ) {
                    Task {
                      let success = await styleLibrary.changeTranslationTargets(action: "selectTranslationTarget", target: code)
                      if success {
                        controller.preferences.translationOutputLanguage = code
                        dialogAPI.showToast("默认翻译输出：\(catalogByCode[code] ?? code)", tone: .success)
                      } else {
                        dialogAPI.showToast(styleLibrary.error ?? "无法保存翻译目标", tone: .error)
                      }
                    }
                  }
                }
                items.append(DialogAPI.OriginMenuItem(
                  title: "管理目标语言…",
                  glyph: .gear,
                  isDividerBefore: true
                ) {
                  router.push(.translation)
                })
                dialogAPI.presentOriginMenu(anchorID: "typing.translationTarget", width: 214, items: items)
              } label: {
                HStack {
                  Text("翻译输出语言")
                    .font(.subheadline)
                    .foregroundStyle(AppDesign.ink)
                  Spacer()
                  Text(currentTranslationLabel)
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(AppDesign.accent)
                  Image(systemName: "chevron.up.chevron.down")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(AppDesign.inkTertiary)
                }
                .padding(.horizontal, 16)
                .frame(height: 50)
                .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
              .originMenuAnchor("typing.translationTarget", dialogAPI: dialogAPI)
            }
                .padding(.horizontal, 16)
                .frame(height: 50)
                .contentShape(Rectangle())
              }
            }
          }
        }
      }
      .padding(AppDesign.Space.page)
      .padding(.bottom, 24)
    }
    .softScrollEdges([.top, .bottom])
    .navigationTitle("打字设置")
    .navigationBarTitleDisplayMode(.large)
    .onAppear {
      Task { await styleLibrary.loadTranslation(force: false) }
    }
  }
}
