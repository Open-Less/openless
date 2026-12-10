import OpenLessApplication
import OpenLessDomain
import SwiftUI

struct HistoryScreen: View {
    let session: AppSession
    @Environment(\.dialogs) private var dialogs
    @Environment(RootRouter.self) private var router
    @Environment(\.zoomNamespace) private var zoom
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var query = ""
    @State private var selecting = false
    @State private var selection: Set<String> = []
    @State private var peeling: Set<String> = []
    @State private var showingFilter = false
    @State private var filterStart: Date?
    @State private var filterEnd: Date?

    private var entries: [HistoryEntry] {
        session.snapshot.library.history
            .filter { entry in
                let matchesQuery = query.isEmpty
                    || entry.text.localizedCaseInsensitiveContains(query)
                    || entry.original.localizedCaseInsensitiveContains(query)
                let matchesRange = Self.inRange(entry.timestamp, filterStart, filterEnd)
                return matchesQuery && matchesRange
            }
            .sorted { $0.timestamp > $1.timestamp }
    }

    private var groups: [(day: Date, items: [HistoryEntry])] {
        let calendar = Calendar.current
        let buckets = Dictionary(grouping: entries) { calendar.startOfDay(for: Date(timeIntervalSince1970: $0.timestamp)) }
        return buckets.keys.sorted(by: >).map { ($0, buckets[$0] ?? []) }
    }

    var body: some View {
        SecondaryCanvas {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 10) {
                    if groups.isEmpty {
                        EmptyHint(icon: "clock", text: query.isEmpty ? "暂无输入记录" : "没有匹配的记录")
                    }
                    ForEach(groups, id: \.day) { group in
                        if !selecting {
                            Text(group.day, format: .dateTime.month(.wide).day().weekday(.wide))
                                .font(.footnote)
                                .foregroundStyle(Tokens.Palette.textSecondary)
                                .padding(.top, 10)
                        }
                        ForEach(group.items) { entry in
                            card(entry)
                        }
                    }
                }
                .padding(.horizontal, Tokens.Metric.cardMargin)
                .padding(.top, 8)
                .padding(.bottom, 96)
            }
            .safeAreaInset(edge: .bottom) { bottomBar }
        }
        .navigationTitle("历史")
        .navigationBarTitleDisplayMode(.large)
        .toolbar { menu }
        .sheet(isPresented: $showingFilter) {
            DateFilterSheet(start: $filterStart, end: $filterEnd)
        }
    }

    private func card(_ entry: HistoryEntry) -> some View {
        let isPeeling = peeling.contains(entry.id)
        return Button {
            if selecting {
                if selection.contains(entry.id) { selection.remove(entry.id) } else { selection.insert(entry.id) }
            } else {
                router.push(.historyDetail(entry.id))
            }
        } label: {
            RigidCardContainer {
                HStack(spacing: 10) {
                    if selecting {
                        Image(systemName: selection.contains(entry.id) ? "checkmark.circle.fill" : "circle")
                            .font(.system(size: 22))
                            .foregroundStyle(selection.contains(entry.id) ? Tokens.Palette.brand : Tokens.Palette.textSecondary.opacity(0.5))
                            .transition(.move(edge: .leading).combined(with: .opacity))
                    }
                    VStack(alignment: .leading, spacing: 4) {
                        Text(entry.text)
                            .font(.body)
                            .foregroundStyle(Tokens.Palette.textPrimary)
                            .lineLimit(2)
                        HStack(spacing: 8) {
                            Text(entry.style)
                            Text(Date(timeIntervalSince1970: entry.timestamp), format: .dateTime.hour().minute())
                        }
                        .font(.caption)
                        .foregroundStyle(Tokens.Palette.textSecondary)
                    }
                }
            }
            .zoomSource(id: entry.id)
        }        .buttonStyle(.plain)
        .zIndex(isPeeling ? 1 : 0)
        .offset(x: isPeeling ? 48 : 0, y: isPeeling ? -36 : 0)
        .rotationEffect(.degrees(isPeeling ? -9 : 0), anchor: .bottomLeading)
        .opacity(isPeeling ? 0 : 1)
        .animation(reduceMotion ? .none : .spring(response: 0.32, dampingFraction: 0.85), value: isPeeling)
        .contextMenu {
            Button("删除", systemImage: "trash", role: .destructive) { delete([entry.id]) }
        }
    }

    @ToolbarContentBuilder private var menu: some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) {
            Menu {
                Button(selecting ? "完成" : "选择记录") {
                    withAnimation(.snappy) {
                        selecting.toggle()
                        if !selecting { selection.removeAll() }
                    }
                }
                Button("按日期筛选") { showingFilter = true }
                Button("清空历史", role: .destructive) { confirmClear() }
            } label: {
                Image(systemName: "ellipsis")
                    .font(.system(size: 17, weight: .semibold))
                    .frame(width: Tokens.Metric.touchTarget, height: Tokens.Metric.touchTarget)
                    .contentShape(Rectangle())
            }
        }
    }

    private var bottomBar: some View {
        HStack(spacing: 10) {
            if selecting {
                Button("全选") { selection = Set(entries.map(\.id)) }
                    .buttonStyle(.bordered)
                Spacer(minLength: 0)
                Button("删除", role: .destructive) { delete(selection) }
                    .buttonStyle(.borderedProminent)
                    .tint(Tokens.Palette.destructive)
                    .disabled(selection.isEmpty)
            } else {
                HStack(spacing: 8) {
                    Kubai.line("search")
                        .renderingMode(.template)
                        .resizable().scaledToFit()
                        .foregroundStyle(Tokens.Palette.textSecondary)
                        .frame(width: 18, height: 18)
                    TextField("搜索记录", text: $query)
                        .textFieldStyle(.plain)
                        .font(.system(size: 17))
                    if !query.isEmpty {
                        Button { query = "" } label: {
                            Image(systemName: "xmark.circle.fill")
                                .foregroundStyle(Tokens.Palette.textSecondary)
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 14)
                .frame(height: 48)
                .glassEffect(.regular, in: Capsule())
            }
        }
        .padding(.horizontal, Tokens.Metric.cardMargin)
        .padding(.bottom, 8)
        .animation(.snappy, value: selecting)
    }

    private func delete(_ ids: Set<String>) {
        guard !ids.isEmpty else { return }
        withAnimation { peeling.formUnion(ids) }
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(180))
            let token = try? session.remove(.history(ids))
            withAnimation { peeling.subtract(ids) }
            selection.subtract(ids)
            if selecting, selection.isEmpty { selecting = false }
            guard let token else { return }
            dialogs.offerUndo(token: token) { try? session.restore(token) }
        }
    }

    private func confirmClear() {
        let ids = Set(session.snapshot.library.history.map(\.id))
        guard !ids.isEmpty else { return }
        dialogs.confirm(DialogAPI.Confirmation(
            title: "清空历史？",
            message: "所有输入记录将被删除，可撤销一次。",
            confirmTitle: "清空",
            onConfirm: { delete(ids) }
        ))
    }

    private static func inRange(_ timestamp: Double, _ start: Date?, _ end: Date?) -> Bool {
        let date = Date(timeIntervalSince1970: timestamp)
        if let start, date < Calendar.current.startOfDay(for: start) { return false }
        if let end, date > Calendar.current.date(byAdding: .day, value: 1, to: Calendar.current.startOfDay(for: end)) ?? end { return false }
        return true
    }
}

/// Full-screen detail opened from its card with a native zoom transition.
struct HistoryDetailScreen: View {
    let session: AppSession
    let entryID: String
    @Environment(\.zoomNamespace) private var zoom
    @Environment(\.dismiss) private var dismiss

    private var entry: HistoryEntry? { session.snapshot.library.history.first { $0.id == entryID } }

    var body: some View {
        SecondaryCanvas {
            ScrollView {
                if let entry {
                    VStack(alignment: .leading, spacing: 16) {
                        RigidCardContainer(padding: 16) {
                            VStack(alignment: .leading, spacing: 8) {
                                Text(entry.text)
                                    .font(.body)
                                    .foregroundStyle(Tokens.Palette.textPrimary)
                            }
                        }
                        RigidCardContainer(padding: 16) {
                            VStack(alignment: .leading, spacing: 8) {
                                Text("原始语音")
                                    .font(.footnote)
                                    .foregroundStyle(Tokens.Palette.textSecondary)
                                Text(entry.original)
                                    .font(.body)
                                    .foregroundStyle(Tokens.Palette.textPrimary)
                            }
                        }
                        RigidCardContainer(padding: 16) {
                            VStack(alignment: .leading, spacing: 6) {
                                LabeledContent("风格", value: entry.style)
                                LabeledContent("节省时间", value: "\(entry.secondsSaved) 秒")
                                LabeledContent("时间", value: Date(timeIntervalSince1970: entry.timestamp).formatted(.dateTime.year().month().day().hour().minute()))
                            }
                            .font(.body)
                        }
                    }
                    .padding(Tokens.Metric.cardMargin)
                } else {
                    EmptyHint(icon: "clock", text: "记录已删除")
                }
            }
        }
        .navigationTitle("记录详情")
        .navigationBarTitleDisplayMode(.inline)
        .zoomDestination(id: entryID)
        .toolbar {            ToolbarItem(placement: .topBarTrailing) {
                Button { dismiss() } label: { Image(systemName: "xmark") }
            }
        }
    }
}

/// Native sheet for the date filter. Start must not be later than end.
struct DateFilterSheet: View {
    @Binding var start: Date?
    @Binding var end: Date?
    @Environment(\.dismiss) private var dismiss
    @State private var draftStart = Date()
    @State private var draftEnd = Date()
    @State private var usesStart = false
    @State private var usesEnd = false

    private var invalid: Bool { usesStart && usesEnd && draftStart > draftEnd }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Toggle("起始日期", isOn: $usesStart)
                    if usesStart {
                        DatePicker("起始", selection: $draftStart, displayedComponents: .date)
                    }
                    Toggle("结束日期", isOn: $usesEnd)
                    if usesEnd {
                        DatePicker("结束", selection: $draftEnd, displayedComponents: .date)
                    }
                } footer: {
                    if invalid { Text("起始日期不能晚于结束日期").foregroundStyle(Tokens.Palette.destructive) }
                }
            }
            .navigationTitle("按日期筛选")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("清除") { start = nil; end = nil; dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("应用") {
                        start = usesStart ? draftStart : nil
                        end = usesEnd ? draftEnd : nil
                        dismiss()
                    }
                    .disabled(invalid)
                }
            }
        }
        .presentationDetents([.medium])
        .onAppear {
            draftStart = start ?? Date()
            draftEnd = end ?? Date()
            usesStart = start != nil
            usesEnd = end != nil
        }
    }
}
