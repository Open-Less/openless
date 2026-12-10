import OpenLessApplication
import OpenLessDomain
import SwiftUI

struct DeveloperScreen: View {
    let session: AppSession
    @Environment(\.dialogs) private var dialogs
    @State private var editing: Provider?

    private var preferences: Preferences { session.snapshot.preferences }

    var body: some View {
        SecondaryCanvas {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    SectionLabel(text: "生效提供商")
                    RigidGroupCard {
                        ForEach(Array(ProviderKind.allCases.enumerated()), id: \.element) { index, kind in
                            if index > 0 { CardDivider() }
                            MenuSettingRow(icon: icon(for: kind),
                                           title: label(for: kind),
                                           selection: preferences.activeProviders[kind] ?? "",
                                           options: [( "", "未选择")]
                                               + providers(of: kind).map { ($0.id, $0.name) },
                                           onSelect: { id in
                                               try? session.selectProvider(id: id.isEmpty ? nil : id, kind: kind)
                                           })
                        }
                    }

                    SectionLabel(text: "已配置提供商")
                    if preferences.providers.isEmpty {
                        EmptyHint(icon: "braces", text: "尚未添加提供商")
                    } else {
                        RigidGroupCard {
                            ForEach(Array(preferences.providers.enumerated()), id: \.element.id) { index, provider in
                                if index > 0 { CardDivider() }
                                Button { editing = provider } label: {
                                    SettingRow(icon: icon(for: provider.kind), title: provider.name, value: provider.model)
                                }
                                .buttonStyle(.plain)
                                .contextMenu {
                                    Button("删除", systemImage: "trash", role: .destructive) { remove(provider) }
                                }
                            }
                        }
                    }

                    Button { editing = Provider(id: UUID().uuidString, kind: .asr, name: "", endpoint: "", model: "") } label: {
                        Label("添加提供商", systemImage: "plus")
                            .font(.body.weight(.medium))
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.large)
                    .padding(.top, 20)
                }
                .padding(.horizontal, Tokens.Metric.cardMargin)
                .padding(.bottom, 40)
            }
        }
        .navigationTitle("开发者模式")
        .navigationBarTitleDisplayMode(.inline)
        .sheet(item: $editing) { provider in
            ProviderEditor(provider: provider, initialAPIKey: session.apiKey(for: provider.id)) { saved, apiKey in
                do {
                    try session.saveProvider(saved, apiKey: apiKey)
                    dialogs.showToast("已保存提供商")
                } catch {
                    dialogs.showToast("提供商配置无效")
                }
            }
        }
    }

    private func providers(of kind: ProviderKind) -> [Provider] {
        preferences.providers.filter { $0.kind == kind }
    }

    private func icon(for kind: ProviderKind) -> String {
        switch kind {
        case .asr: "waveform"
        case .llm: "sparkles"
        case .omni: "braces"
        }
    }

    private func label(for kind: ProviderKind) -> String {
        switch kind {
        case .asr: "语音识别"
        case .llm: "润色模型"
        case .omni: "多模态"
        }
    }

    private func remove(_ provider: Provider) {
        dialogs.confirm(DialogAPI.Confirmation(
            title: "删除「\(provider.name)」？",
            message: "删除后可通过撤销恢复一次。",
            confirmTitle: "删除",
            onConfirm: {
                try? session.removeProvider(provider)
                dialogs.offerUndo(token: UUID()) { try? session.restoreProvider(provider, activateIfEmpty: true) }
            }
        ))
    }
}

private struct ProviderEditor: View {
    let provider: Provider
    let onSave: (Provider, String) -> Void
    @State private var apiKey: String
    @Environment(\.dismiss) private var dismiss
    @State private var draft: Provider

    init(provider: Provider, initialAPIKey: String, onSave: @escaping (Provider, String) -> Void) {
        self.provider = provider
        self.onSave = onSave
        _draft = State(initialValue: provider)
        _apiKey = State(initialValue: initialAPIKey)
    }

    private var valid: Bool {
        !draft.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && !draft.model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && URL(string: draft.endpoint)?.host != nil
    }

    var body: some View {
        NavigationStack {
            Form {
                Section("类型") {
                    Picker("类型", selection: $draft.kind) {
                        Text("语音识别").tag(ProviderKind.asr)
                        Text("润色模型").tag(ProviderKind.llm)
                        Text("多模态").tag(ProviderKind.omni)
                    }
                    .pickerStyle(.segmented)
                }
                Section("连接") {
                    TextField("名称", text: $draft.name)
                    TextField("接口地址", text: $draft.endpoint)
                        .textInputAutocapitalization(.never)
                        .keyboardType(.URL)
                    TextField("模型", text: $draft.model)
                    SecureField("API Key", text: $apiKey)
                        .textInputAutocapitalization(.never)
                }
            }
            .navigationTitle("提供商")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("取消") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("保存") {
                        onSave(draft, apiKey)
                        dismiss()
                    }
                    .disabled(!valid)
                }
            }
        }
        .presentationDetents([.medium, .large])
    }
}
