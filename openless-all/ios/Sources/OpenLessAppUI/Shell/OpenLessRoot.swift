import OpenLessApplication
import OpenLessDomain
import SwiftUI
import UniformTypeIdentifiers

enum RootTab: Hashable { case overview, vocabulary, styles, settings }

enum Route: Hashable {
    case history
    case historyDetail(String)
    case addKeyboard
    case styleMarket
    case styleDetail(String)
    case translation
    case keyboardSettings
    case voiceSettings
    case typingSettings
    case appearance
    case information
    case developer
    case account
}

@MainActor @Observable final class RootRouter {
    var selected: RootTab = .overview
    var overview = NavigationPath()
    var vocabulary = NavigationPath()
    var styles = NavigationPath()
    var settings = NavigationPath()

    func push(_ route: Route) {
        switch selected {
        case .overview: overview.append(route)
        case .vocabulary: vocabulary.append(route)
        case .styles: styles.append(route)
        case .settings: settings.append(route)
        }
    }

    func path(for tab: RootTab) -> NavigationPath {
        switch tab {
        case .overview: overview
        case .vocabulary: vocabulary
        case .styles: styles
        case .settings: settings
        }
    }
}

/// L0–L7 shell. Canvas, viewport, native chrome, scrim, dialogs and non-blocking hints are
/// mounted as separate layers with mutually exclusive responsibilities.
public struct OpenLessRoot: View {
    let session: AppSession
    @State private var router = RootRouter()
    @State private var dialogs = DialogAPI()
    @State private var fabOpen = false
    @State private var importingStyle = false
    @Namespace private var zoom
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    public init(session: AppSession) { self.session = session }

    public var body: some View {
        ZStack(alignment: .bottomTrailing) {
            AppCanvas()
            tabs
            if fabOpen {
                Color.black.opacity(0.28)
                    .ignoresSafeArea(.all)
                    .onTapGesture { closeFab() }
                    .transition(.opacity)
            }
            if showsFab { fabLayer }
        }
        .environment(\.dialogs, dialogs)
        .environment(\.zoomNamespace, zoom)
        .environment(router)
        .dialogHost(dialogs)
        .fileImporter(isPresented: $importingStyle, allowedContentTypes: [.json]) { result in
            if case .success(let url) = result { importStyle(from: url) }
        }
        .tint(Tokens.accent(session.snapshot.preferences.accent))
        .preferredColorScheme(colorScheme)
    }

    private var colorScheme: ColorScheme? {
        switch session.snapshot.preferences.theme {
        case .system: nil
        case .light: .light
        case .dark: .dark
        }
    }

    /// The FAB is a creation affordance: only on tab roots that own one.
    private var showsFab: Bool {
        router.selected != .settings && router.path(for: router.selected).isEmpty
    }

    private var tabs: some View {
        TabView(selection: $router.selected) {
            NavigationStack(path: $router.overview) {
                HomeScreen(session: session)
                    .navigationDestination(for: Route.self) { RouteView(route: $0, session: session) }
            }
            .tabItem { Label { Text("概览") } icon: { Image("Line-chart", bundle: .module) } }
            .tag(RootTab.overview)

            NavigationStack(path: $router.vocabulary) {
                VocabularyScreen(session: session)
                    .navigationDestination(for: Route.self) { RouteView(route: $0, session: session) }
            }
            .tabItem { Label { Text("词典") } icon: { Image("Line-book", bundle: .module) } }
            .tag(RootTab.vocabulary)

            NavigationStack(path: $router.styles) {
                StylesScreen(session: session)
                    .navigationDestination(for: Route.self) { RouteView(route: $0, session: session) }
            }
            .tabItem { Label { Text("风格") } icon: { Image("Line-sparkles", bundle: .module) } }
            .tag(RootTab.styles)

            NavigationStack(path: $router.settings) {
                SettingsScreen(session: session)
                    .navigationDestination(for: Route.self) { RouteView(route: $0, session: session) }
            }
            .tabItem { Label { Text("设置") } icon: { Image("Line-sliders", bundle: .module) } }
            .tag(RootTab.settings)
        }
    }

    // MARK: - L4 floating action

    private var fabLayer: some View {
        VStack(alignment: .trailing, spacing: 12) {
            if fabOpen {
                ForEach(fabActions, id: \.title) { action in
                    Button {
                        closeFab()
                        action.perform()
                    } label: {
                        HStack(spacing: 8) {
                            Kubai.line(action.icon)
                                .renderingMode(.template)
                                .resizable().scaledToFit()
                                .foregroundStyle(Tokens.Palette.textPrimary)
                                .frame(width: 20, height: 20)
                            Text(action.title)
                                .font(.system(size: 16, weight: .medium))
                                .foregroundStyle(Tokens.Palette.textPrimary)
                        }
                        .padding(.leading, 14)
                        .padding(.trailing, 16)
                        .frame(height: 48)
                        .glassEffect(.regular, in: Capsule())
                    }
                    .buttonStyle(.plain)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
                }
            }

            Button {
                withAnimation(reduceMotion ? .none : .spring(response: 0.32, dampingFraction: 0.78)) { fabOpen.toggle() }
            } label: {
                Image(systemName: fabOpen ? "xmark" : "plus")
                    .font(.system(size: 22, weight: .semibold))
                    .foregroundStyle(Tokens.Palette.textPrimary)
                    .frame(width: Tokens.Metric.fabSize, height: Tokens.Metric.fabSize)
                    .contentShape(Circle())
                    .glassEffect(.regular, in: Circle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Text("更多操作", comment: "More actions"))
        }
        .padding(.trailing, Tokens.Metric.cardMargin)
        .padding(.bottom, 72)
    }

    private func closeFab() {
        withAnimation(reduceMotion ? .none : .spring(response: 0.28, dampingFraction: 0.8)) { fabOpen = false }
    }

    private var fabActions: [(title: String, icon: String, perform: () -> Void)] {
        var actions: [(String, String, () -> Void)] = []
        switch router.selected {
        case .vocabulary:
            actions.append(("添加新词", "pencil", addWord))
        case .styles:
            actions.append(("导入风格包", "keyboardPlus", { importingStyle = true }))
        case .overview, .settings:
            break
        }
        actions.append(("风格市场", "sparkles", { router.push(.styleMarket) }))
        actions.append(("翻译", "translate", { router.push(.translation) }))
        actions.append(("历史", "clock", { router.push(.history) }))
        return actions.map { (title: $0.0, icon: $0.1, perform: $0.2) }
    }

    private func addWord() {
        dialogs.ask(DialogAPI.Prompt(
            title: "添加新词",
            placeholder: "输入词条",
            validate: { text in
                switch session.wordIssue(text) {
                case .wordLength: "词条长度需在 1–64 个字符之间"
                case .duplicateWord: "该词条已存在"
                default: nil
                }
            },
            onCommit: { text in try? session.saveWord(text, editing: nil) }
        ))
    }

    private func importStyle(from url: URL) {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard let data = try? Data(contentsOf: url) else {
            dialogs.showToast("无法读取风格包")
            return
        }
        do {
            try session.importStyle(data: data)
            dialogs.showToast("已导入风格包")
        } catch {
            dialogs.showToast("风格包格式无效")
        }
    }
}

struct RouteView: View {
    let route: Route
    let session: AppSession

    var body: some View {
        switch route {
        case .history: HistoryScreen(session: session)
        case .historyDetail(let id): HistoryDetailScreen(session: session, entryID: id)
        case .addKeyboard: AddKeyboardScreen()
        case .styleMarket: StyleMarketScreen(session: session)
        case .styleDetail(let id): StyleDetailScreen(session: session, styleID: id)
        case .translation: TranslationScreen(session: session)
        case .keyboardSettings: KeyboardSettingsScreen(session: session)
        case .voiceSettings: VoiceSettingsScreen(session: session)
        case .typingSettings: TypingSettingsScreen(session: session)
        case .appearance: AppearanceScreen(session: session)
        case .information: InformationScreen()
        case .developer: DeveloperScreen(session: session)
        case .account: AccountScreen(session: session)
        }
    }
}
