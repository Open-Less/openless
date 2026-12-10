import OpenLessApplication
import OpenLessDomain
import SwiftUI

struct VocabularyScreen: View {
    let session: AppSession
    @Environment(\.dialogs) private var dialogs

    @State private var filter: WordFilter = .all
    @State private var selecting = false
    @State private var selection: Set<String> = []

    private enum WordFilter: String, CaseIterable, Hashable {
        case all = "全部", automatic = "自动记忆", manual = "手动添加"
    }

    private var words: [Word] {
        let all = session.snapshot.library.words
        switch filter {
        case .all: return all
        case .automatic: return all.filter(\.automatic)
        case .manual: return all.filter { !$0.automatic }
        }
    }

    var body: some View {
        RootScroll {
            VStack(alignment: .leading, spacing: 12) {
                Picker("范围", selection: $filter) {
                    ForEach(WordFilter.allCases, id: \.self) { Text($0.rawValue).tag($0) }
                }
                .pickerStyle(.segmented)
                .padding(.top, 8)

                if words.isEmpty {
                    EmptyHint(icon: "book", text: "词库为空")
                } else {
                    RigidGroupCard {
                        ForEach(Array(words.enumerated()), id: \.element.id) { index, word in
                            if index > 0 { CardDivider() }
                            row(word)
                        }
                    }
                }
            }
        }
        .navigationTitle("词典")
        .navigationBarTitleDisplayMode(.large)
        .background(AppCanvas())
        .toolbar { menu }
        .animation(.snappy, value: filter)
    }

    private func row(_ word: Word) -> some View {
        HStack(spacing: 10) {
            if selecting {
                Image(systemName: selection.contains(word.id) ? "checkmark.circle.fill" : "circle")
                    .font(.system(size: 22))
                    .foregroundStyle(selection.contains(word.id) ? Tokens.Palette.brand : Tokens.Palette.textSecondary.opacity(0.5))
            }
            Text(word.text)
                .font(.body)
                .foregroundStyle(Tokens.Palette.textPrimary)
            Spacer(minLength: 8)
            Text(word.automatic ? "自动" : "手动")
                .font(.caption)
                .foregroundStyle(Tokens.Palette.textSecondary)
        }
        .padding(.horizontal, 14)
        .frame(minHeight: Tokens.Metric.rowMinHeight)
        .contentShape(Rectangle())
        .onTapGesture {
            if selecting {
                if selection.contains(word.id) { selection.remove(word.id) } else { selection.insert(word.id) }
            } else {
                edit(word)
            }
        }
        .contextMenu {
            Button("编辑", systemImage: "pencil") { edit(word) }
            Button("删除", systemImage: "trash", role: .destructive) { confirmDelete([word.id]) }
        }
    }

    @ToolbarContentBuilder private var menu: some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) {
            Menu {
                Button(selecting ? "完成" : "选择词条") {
                    withAnimation(.snappy) {
                        selecting.toggle()
                        if !selecting { selection.removeAll() }
                    }
                }
                Button("同步至键盘") { dialogs.showToast("词库已同步至键盘") }
                Button("清空词库", role: .destructive) {
                    confirmDelete(Set(words.map(\.id)))
                }
                .disabled(words.isEmpty)
            } label: {
                Image(systemName: "ellipsis")
                    .font(.system(size: 17, weight: .semibold))
                    .frame(width: Tokens.Metric.touchTarget, height: Tokens.Metric.touchTarget)
                    .contentShape(Rectangle())
            }
        }
    }

    private func edit(_ word: Word) {
        dialogs.ask(DialogAPI.Prompt(
            title: "编辑词条",
            initial: word.text,
            placeholder: "输入词条",
            validate: { validate($0, excluding: word.id) },
            onCommit: { text in try? session.saveWord(text, editing: word.id) }
        ))
    }

    private func validate(_ text: String, excluding id: String?) -> String? {
        switch session.wordIssue(text, excluding: id) {
        case .wordLength: "词条长度需在 1–64 个字符之间"
        case .duplicateWord: "该词条已存在"
        default: nil
        }
    }

    private func confirmDelete(_ ids: Set<String>) {
        guard !ids.isEmpty else { return }
        dialogs.confirm(DialogAPI.Confirmation(
            title: ids.count == 1 ? "删除词条？" : "删除 \(ids.count) 个词条？",
            message: "删除后可撤销一次。",
            confirmTitle: "删除",
            onConfirm: { delete(ids) }
        ))
    }

    private func delete(_ ids: Set<String>) {
        guard let token = try? session.remove(.words(ids)) else { return }
        selection.subtract(ids)
        if selecting, selection.isEmpty { selecting = false }
        dialogs.offerUndo(token: token) { try? session.restore(token) }
    }
}
