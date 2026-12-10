import OpenLessApplication
import SwiftUI

/// Local clipboard history panel. Search is typed with the live keyboard below.
public struct ClipboardPanel: View {
    public var state: KeyboardSession.ClipboardState
    public var onPaste: (String) -> Void
    public var onImport: (String) -> Void
    public var onDelete: (String) -> Void
    public var onClear: () -> Void
    public var onToggleSearch: () -> Void
    public var onClose: () -> Void

    @State private var confirmingClear = false
    @State private var preview: String?

    private var entries: [String] {
        guard state.searching, !state.query.isEmpty else { return state.entries }
        return state.entries.filter { $0.localizedCaseInsensitiveContains(state.query) }
    }

    public var body: some View {
        VStack(spacing: 0) {
            header
            if entries.isEmpty {
                Text("无剪贴板记录")
                    .font(.system(size: 14))
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ScrollView {
                    LazyVStack(spacing: 6) {
                        ForEach(entries, id: \.self) { entry in
                            row(entry)
                        }
                    }
                    .padding(8)
                }
            }
        }
        .frame(maxHeight: 220)
        .background(.regularMaterial)
        .confirmationDialog("清空剪贴板？", isPresented: $confirmingClear, titleVisibility: .visible) {
            Button("清空", role: .destructive, action: onClear)
            Button("取消", role: .cancel) {}
        }
        .sheet(item: Binding(get: { preview.map { PreviewItem(text: $0) } }, set: { preview = $0?.text })) { item in
            ScrollView {
                Text(item.text)
                    .font(.system(size: 15))
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding()
            }
            .presentationDetents([.medium])
        }
    }

    private var header: some View {
        HStack(spacing: 8) {
            Button(action: onToggleSearch) {
                Image(systemName: state.searching ? "xmark.circle.fill" : "magnifyingglass")
                    .font(.system(size: 16))
                    .frame(width: 32, height: 32)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("搜索剪贴板")

            if state.searching {
                Text(state.query.isEmpty ? "输入关键词" : state.query)
                    .font(.system(size: 15))
                    .foregroundStyle(state.query.isEmpty ? .secondary : .primary)
                    .frame(maxWidth: .infinity, alignment: .leading)
            } else {
                Text("剪贴板")
                    .font(.system(size: 15, weight: .medium))
                    .frame(maxWidth: .infinity, alignment: .leading)
            }

            PasteButton(payloadType: String.self) { items in
                if let first = items.first { onImport(first) }
            }
            .labelStyle(.iconOnly)
            .accessibilityLabel("导入剪贴板")

            Button { confirmingClear = true } label: {
                Image(systemName: "trash")
                    .font(.system(size: 16))
                    .frame(width: 32, height: 32)
            }
            .buttonStyle(.plain)
            .disabled(state.entries.isEmpty)

            Button(action: onClose) {
                Image(systemName: "chevron.down")
                    .font(.system(size: 16, weight: .semibold))
                    .frame(width: 32, height: 32)
            }
            .buttonStyle(.plain)
        }
        .padding(.horizontal, 8)
        .frame(height: 44)
    }

    private func row(_ entry: String) -> some View {
        HStack(spacing: 8) {
            Button { onPaste(entry) } label: {
                Text(entry)
                    .font(.system(size: 15))
                    .lineLimit(2)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.vertical, 8)
            }
            .buttonStyle(.plain)
            .simultaneousGesture(LongPressGesture().onEnded { _ in preview = entry })

            Button { onDelete(entry) } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 12, weight: .semibold))
                    .frame(width: 28, height: 28)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Text("删除", comment: "Delete clipboard entry"))
        }
        .padding(.horizontal, 10)
        .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
    }
}

private struct PreviewItem: Identifiable {
    let id = UUID()
    let text: String
}
