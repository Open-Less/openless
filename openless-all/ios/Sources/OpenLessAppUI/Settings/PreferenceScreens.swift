import OpenLessApplication
import OpenLessDomain
import SwiftUI

struct VoiceSettingsScreen: View {
    let session: AppSession

    private var preferences: Preferences { session.snapshot.preferences }

    var body: some View {
        SecondaryCanvas {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    SectionLabel(text: "识别")
                    RigidGroupCard {
                        MenuSettingRow(icon: "waveform",
                                       title: "语音引擎",
                                       selection: preferences.engine,
                                       options: [(.senseVoice, "SenseVoice"), (.apple, "Apple 语音"), (.custom, "自定义")],
                                       onSelect: { set(\.engine, to: $0) })
                        CardDivider()
                        MenuSettingRow(icon: "sliders",
                                       title: "语音增强",
                                       selection: preferences.enhancement,
                                       options: [(.automatic, "自动"), (.noiseReduction, "降噪"), (.off, "关闭")],
                                       onSelect: { set(\.enhancement, to: $0) })
                        CardDivider()
                        MenuSettingRow(icon: "braces",
                                       title: "处理管线",
                                       selection: preferences.pipeline,
                                       options: [(.asr, "仅识别"), (.llm, "识别 + 润色"), (.omni, "多模态直出")],
                                       onSelect: { set(\.pipeline, to: $0) })
                    }

                    SectionLabel(text: "保活与润色")
                    RigidGroupCard {
                        ToggleSettingRow(icon: "notes", title: "画中画隐藏保活", isOn: binding(\.pipEnabled))
                        CardDivider()
                        ToggleSettingRow(icon: "sparkles", title: "自动润色", isOn: binding(\.automaticPolish))
                    }
                }
                .padding(.horizontal, Tokens.Metric.cardMargin)
                .padding(.bottom, 40)
            }
        }
        .navigationTitle("语音设置")
        .navigationBarTitleDisplayMode(.inline)
    }

    private func set<Value>(_ keyPath: WritableKeyPath<Preferences, Value>, to value: Value) {
        try? session.change(keyPath, to: value)
    }

    private func binding(_ keyPath: WritableKeyPath<Preferences, Bool>) -> Binding<Bool> {
        Binding(get: { session.snapshot.preferences[keyPath: keyPath] },
                set: { set(keyPath, to: $0) })
    }
}

struct TypingSettingsScreen: View {
    let session: AppSession

    private var keyboard: KeyboardPreferences { session.snapshot.preferences.keyboard }

    var body: some View {
        SecondaryCanvas {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    SectionLabel(text: "输入语言")
                    RigidGroupCard {
                        MenuSettingRow(icon: "translate",
                                       title: "打字语言",
                                       selection: keyboard.language,
                                       options: [(.english, "English"), (.pinyin, "拼音")],
                                       onSelect: { set(\.language, to: $0) })
                    }

                    SectionLabel(text: "按键")
                    RigidGroupCard {
                        MenuSettingRow(icon: "sliders",
                                       title: "触感反馈",
                                       selection: keyboard.haptics,
                                       options: [(0, "关闭"), (1, "轻"), (2, "强")],
                                       onSelect: { set(\.haptics, to: $0) })
                        CardDivider()
                        ToggleSettingRow(icon: "keyboard", title: "按键音", isOn: binding(\.clicks))
                        CardDivider()
                        ToggleSettingRow(icon: "doc", title: "长按候选气泡", isOn: binding(\.keyPopups))
                    }

                    SectionLabel(text: "辅助输入")
                    RigidGroupCard {
                        ToggleSettingRow(icon: "sparkles", title: "自动大写", isOn: binding(\.automaticCapitalization))
                        CardDivider()
                        ToggleSettingRow(icon: "book", title: "输入预测", isOn: binding(\.predictions))
                        CardDivider()
                        ToggleSettingRow(icon: "pencil", title: "自动纠错", isOn: binding(\.automaticCorrection))
                        CardDivider()
                        ToggleSettingRow(icon: "notes", title: "学习新词", isOn: binding(\.learnWords))
                    }
                }
                .padding(.horizontal, Tokens.Metric.cardMargin)
                .padding(.bottom, 40)
            }
        }
        .navigationTitle("打字设置")
        .navigationBarTitleDisplayMode(.inline)
    }

    private func set<Value>(_ keyPath: WritableKeyPath<KeyboardPreferences, Value>, to value: Value) {
        var next = session.snapshot.preferences
        next.keyboard[keyPath: keyPath] = value
        try? session.change(\.keyboard, to: next.keyboard)
    }

    private func binding(_ keyPath: WritableKeyPath<KeyboardPreferences, Bool>) -> Binding<Bool> {
        Binding(get: { session.snapshot.preferences.keyboard[keyPath: keyPath] },
                set: { set(keyPath, to: $0) })
    }
}

struct AppearanceScreen: View {
    let session: AppSession

    private var preferences: Preferences { session.snapshot.preferences }

    var body: some View {
        SecondaryCanvas {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    SectionLabel(text: "外观")
                    RigidGroupCard {
                        MenuSettingRow(icon: "appearance",
                                       title: "外观模式",
                                       selection: preferences.theme,
                                       options: [(.system, "跟随系统"), (.light, "浅色"), (.dark, "深色")],
                                       onSelect: { set(\.theme, to: $0) })
                        CardDivider()
                        MenuSettingRow(icon: "sliders",
                                       title: "强调色",
                                       selection: preferences.accent,
                                       options: Accent.allCases.map { ($0, accentLabel($0)) },
                                       onSelect: { set(\.accent, to: $0) })
                        CardDivider()
                        MenuSettingRow(icon: "translate",
                                       title: "界面语言",
                                       selection: preferences.language,
                                       options: [(.system, "跟随系统"), (.chinese, "简体中文"), (.english, "English")],
                                       onSelect: { set(\.language, to: $0) })
                    }
                }
                .padding(.horizontal, Tokens.Metric.cardMargin)
                .padding(.bottom, 40)
            }
        }
        .navigationTitle("界面语言与外观")
        .navigationBarTitleDisplayMode(.inline)
    }

    private func accentLabel(_ accent: Accent) -> String {
        switch accent {
        case .blue: "蓝"; case .purple: "紫"; case .teal: "青绿"; case .orange: "橙"
        case .pink: "粉"; case .sky: "天蓝"; case .cyan: "青"; case .emerald: "翠绿"
        }
    }

    private func set<Value>(_ keyPath: WritableKeyPath<Preferences, Value>, to value: Value) {
        try? session.change(keyPath, to: value)
    }
}

struct InformationScreen: View {
    private let version = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "1.0"

    var body: some View {
        SecondaryCanvas {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    SectionLabel(text: "关于")
                    RigidGroupCard {
                        HStack(spacing: 12) {
                            DuoIconTile(name: "help")
                            Text("版本")
                                .font(.body)
                                .foregroundStyle(Tokens.Palette.textPrimary)
                            Spacer(minLength: 8)
                            Text(version)
                                .font(.system(size: 17))
                                .foregroundStyle(Tokens.Palette.textSecondary)
                        }
                        .padding(.horizontal, 14)
                        .frame(minHeight: Tokens.Metric.rowMinHeight)
                    }

                    SectionLabel(text: "帮助")
                    RigidCardContainer(padding: 16) {
                        VStack(alignment: .leading, spacing: 10) {
                            Text("常见问题")
                                .font(.headline)
                                .foregroundStyle(Tokens.Palette.textPrimary)
                            Text("键盘无响应时，请确认已在系统设置中开启「完全访问」。录音需要麦克风权限，语音识别在本机完成。")
                                .font(.footnote)
                                .foregroundStyle(Tokens.Palette.textSecondary)
                        }
                    }
                }
                .padding(.horizontal, Tokens.Metric.cardMargin)
                .padding(.bottom, 40)
            }
        }
        .navigationTitle("关于与帮助")
        .navigationBarTitleDisplayMode(.inline)
    }
}
