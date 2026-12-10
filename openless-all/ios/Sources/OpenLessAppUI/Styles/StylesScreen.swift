import OpenLessApplication
import OpenLessDomain
import SwiftUI

struct StylesScreen: View {
    let session: AppSession
    @Environment(\.dialogs) private var dialogs
    @Environment(RootRouter.self) private var router
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    @State private var editing = false
    @State private var selection: Set<String> = []
    @State private var floating: StylePack?
    @State private var query = ""

    private var styles: [StylePack] {
        let all = session.snapshot.library.styles
        guard !query.isEmpty else { return all }
        return all.filter { $0.title.localizedCaseInsensitiveContains(query) }
    }

    private var activeID: String { session.snapshot.library.activeStyle }

    var body: some View {
        RootScroll {
            VStack(alignment: .leading, spacing: 10) {
                if styles.isEmpty {
                    EmptyHint(icon: "sparkles", text: "没有匹配的风格")
                }
                ForEach(styles) { style in
                    card(style)
                }
            }
            .padding(.top, 8)
        }
        .searchable(text: $query, prompt: "搜索风格")
        .navigationTitle("风格")
        .navigationBarTitleDisplayMode(.large)
        .background(AppCanvas())
        .toolbar { menu }
        .overlay { floatingLayer }
        .animation(reduceMotion ? .none : .spring(response: 0.3, dampingFraction: 0.82), value: floating?.id)
    }

    private func card(_ style: StylePack) -> some View {
        let isSelected = selection.contains(style.id)
        return Button {
            if editing {
                if isSelected { selection.remove(style.id) } else { selection.insert(style.id) }
            } else {
                router.push(.styleDetail(style.id))
            }
        } label: {
            RigidCardContainer(padding: 12) {
                HStack(spacing: 10) {
                    if editing {
                        Image(systemName: isSelected ? "checkmark.circle.fill" : "circle")
                            .font(.system(size: 22))
                            .foregroundStyle(isSelected ? Tokens.Palette.brand : Tokens.Palette.textSecondary.opacity(0.5))
                            .transition(.move(edge: .leading).combined(with: .opacity))
                    }
                    VStack(alignment: .leading, spacing: 2) {
                        Text(style.title)
                            .font(.body.weight(.medium))
                            .foregroundStyle(Tokens.Palette.textPrimary)
                        Text(style.prompt)
                            .font(.footnote)
                            .foregroundStyle(Tokens.Palette.textSecondary)
                            .lineLimit(2)
                    }
                    Spacer(minLength: 8)
                    if style.id == activeID {
                        Text("当前")
                            .font(.caption.weight(.medium))
                            .foregroundStyle(Tokens.Palette.brand)
                    }
                }
                .frame(minHeight: 30)
            }
            .zoomSource(id: style.id)
            .offset(x: editing ? 12 : 0)
        }
        .buttonStyle(.plain)
        .simultaneousGesture(LongPressGesture(minimumDuration: 0.45).onEnded { _ in floating = style })
        .contextMenu {
            Button("设为当前", systemImage: "checkmark") { try? session.activateStyle(style) }
            if style.id != StylePack.original.id {
                Button("删除", systemImage: "trash", role: .destructive) { confirmDelete([style.id]) }
            }
        }
    }

    @ViewBuilder private var floatingLayer: some View {
        if let floating {
            ZStack {
                Color.black.opacity(0.28)
                    .ignoresSafeArea(.all)
                    .onTapGesture { self.floating = nil }
                Menu {
                    Button("设为当前", systemImage: "checkmark") {
                        try? session.activateStyle(floating)
                        self.floating = nil
                    }
                    if floating.id != StylePack.original.id {
                        Button("删除", systemImage: "trash", role: .destructive) {
                            self.floating = nil
                            confirmDelete([floating.id])
                        }
                    }
                } label: {
                    RigidCardContainer(padding: 20) {
                        VStack(spacing: 8) {
                            Text(floating.title)
                                .font(.title3.weight(.semibold))
                                .foregroundStyle(Tokens.Palette.textPrimary)
                            Text(floating.author)
                                .font(.footnote)
                                .foregroundStyle(Tokens.Palette.textSecondary)
                        }
                        .frame(width: 240)
                    }
                }
                .buttonStyle(.plain)
                .transition(.scale(scale: 0.92).combined(with: .opacity))
            }
        }
    }

    @ToolbarContentBuilder private var menu: some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) {
            Menu {
                Button(editing ? "完成" : "编辑") {
                    withAnimation(.snappy) {
                        editing.toggle()
                        if !editing { selection.removeAll() }
                    }
                }
                Button("风格市场") { router.push(.styleMarket) }
                if editing {
                    Button("删除所选", role: .destructive) { confirmDelete(selection) }
                        .disabled(selection.isEmpty)
                }
            } label: {
                Image(systemName: "ellipsis")
                    .font(.system(size: 17, weight: .semibold))
                    .frame(width: Tokens.Metric.touchTarget, height: Tokens.Metric.touchTarget)
                    .contentShape(Rectangle())
            }
        }
    }

    private func confirmDelete(_ ids: Set<String>) {
        guard !ids.isEmpty else { return }
        dialogs.confirm(DialogAPI.Confirmation(
            title: ids.count == 1 ? "删除风格？" : "删除 \(ids.count) 个风格？",
            message: "删除后可撤销一次。",
            confirmTitle: "删除",
            onConfirm: {
                guard let token = try? session.remove(.styles(ids)) else { return }
                selection.subtract(ids)
                if editing, selection.isEmpty { editing = false }
                dialogs.offerUndo(token: token) { try? session.restore(token) }
            }
        ))
    }
}

/// Detail opened from its card with a native zoom transition.
struct StyleDetailScreen: View {
    let session: AppSession
    let styleID: String
    @Environment(\.dismiss) private var dismiss

    private var style: StylePack? { session.snapshot.library.styles.first { $0.id == styleID } }
    private var isActive: Bool { session.snapshot.library.activeStyle == styleID }

    var body: some View {
        SecondaryCanvas {
            ScrollView {
                if let style {
                    VStack(alignment: .leading, spacing: 16) {
                        RigidCardContainer(padding: 16) {
                            VStack(alignment: .leading, spacing: 8) {
                                Text(style.title)
                                    .font(.title3.weight(.semibold))
                                    .foregroundStyle(Tokens.Palette.textPrimary)
                                if let english = style.englishTitle {
                                    Text(english)
                                        .font(.footnote)
                                        .foregroundStyle(Tokens.Palette.textSecondary)
                                }
                                Text(style.author)
                                    .font(.caption)
                                    .foregroundStyle(Tokens.Palette.textSecondary)
                            }
                        }
                        RigidCardContainer(padding: 16) {
                            VStack(alignment: .leading, spacing: 8) {
                                Text("润色提示词")
                                    .font(.footnote)
                                    .foregroundStyle(Tokens.Palette.textSecondary)
                                Text(style.prompt)
                                    .font(.body)
                                    .foregroundStyle(Tokens.Palette.textPrimary)
                            }
                        }
                        Button {
                            try? session.activateStyle(style)
                            dismiss()
                        } label: {
                            Text(isActive ? "当前风格" : "设为当前风格")
                                .font(.body.weight(.medium))
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(.borderedProminent)
                        .controlSize(.large)
                        .disabled(isActive)
                    }
                    .padding(Tokens.Metric.cardMargin)
                } else {
                    EmptyHint(icon: "sparkles", text: "风格已删除")
                }
            }
        }
        .navigationTitle("风格详情")
        .navigationBarTitleDisplayMode(.inline)
        .zoomDestination(id: styleID)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button { dismiss() } label: { Image(systemName: "xmark") }
            }
        }
    }
}

struct StyleMarketScreen: View {
    let session: AppSession
    @Environment(\.dialogs) private var dialogs
    @State private var query = ""

    private var styles: [StylePack] {
        guard !query.isEmpty else { return session.marketStyles }
        return session.marketStyles.filter { $0.title.localizedCaseInsensitiveContains(query) }
    }

    var body: some View {
        SecondaryCanvas {
            ScrollView {
                VStack(alignment: .leading, spacing: 10) {
                    ForEach(styles) { style in
                        RigidCardContainer(padding: 12) {
                            HStack(spacing: 10) {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(style.title)
                                        .font(.body.weight(.medium))
                                        .foregroundStyle(Tokens.Palette.textPrimary)
                                    Text(style.prompt)
                                        .font(.footnote)
                                        .foregroundStyle(Tokens.Palette.textSecondary)
                                        .lineLimit(2)
                                }
                                Spacer(minLength: 8)
                                Button(installed(style) ? "已添加" : "添加") {
                                    try? session.installStyle(style)
                                    dialogs.showToast("已添加「\(style.title)」")
                                }
                                .buttonStyle(.bordered)
                                .disabled(installed(style))
                            }
                        }
                    }
                }
                .padding(Tokens.Metric.cardMargin)
            }
            .searchable(text: $query, prompt: "搜索风格市场")
        }
        .navigationTitle("风格市场")
        .navigationBarTitleDisplayMode(.inline)
    }

    private func installed(_ style: StylePack) -> Bool {
        session.snapshot.library.styles.contains { $0.id == style.id }
    }
}
