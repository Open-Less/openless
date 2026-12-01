import OpenLessShared
import SwiftUI
import UIKit

@main
struct OpenLessApp: App {
  @UIApplicationDelegateAdaptor(KeyboardVoiceAppDelegate.self) private var voiceLifecycle
  @StateObject private var controller = AppController.shared
  @StateObject private var dialogAPI = DialogAPI.shared
  @State private var selectedTab = 0
  @Environment(\.scenePhase) private var scenePhase

  init() {
    UIScrollView.appearance().showsVerticalScrollIndicator = false
    UIScrollView.appearance().showsHorizontalScrollIndicator = false
  }

  var body: some Scene {
    WindowGroup {
      RootView(controller: controller, dialogAPI: dialogAPI, tab: $selectedTab)
        .id(controller.runtimeID)
        .overlay {
          if controller.restarting {
            HStack(spacing: 10) {
              ProgressView()
                .controlSize(.small)
              Text("正在重载应用…")
                .font(.subheadline.weight(.medium))
                .foregroundStyle(.primary)
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 14)
            .liquidGlass(in: RoundedRectangle(cornerRadius: AppDesign.Radius.panel, style: .continuous))
          }
        }
        .tint(AppDesign.accent)
        .modifier(InterfacePreferenceModifier(preferences: controller.interfacePreferences))
        .overlay {
          if controller.preferences.backgroundKeepAlive {
            PiPInlineSource(keepAlive: controller.keepAlive)
              .frame(width: 300, height: 1)
              .allowsHitTesting(false)
              .accessibilityHidden(true)
          }
        }
        .onChange(of: scenePhase) { phase in
          if phase == .active {
            controller.interfacePreferences.reload()
            controller.refreshHistory()
          } else {
            dialogAPI.flushPendingDeletionImmediately()
          }
          controller.foregroundChanged(phase == .active)
        }
    }
  }
}

struct RootView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var dialogAPI: DialogAPI
  @Binding var tab: Int
  @State private var installationVisible = false
  /// Per-tab counters bumped on each tab entry; pages replay their icon motion once.
  @State private var pageEnterTriggers: [Int: Int] = [:]
  @State private var installationDragOffset: CGFloat = 0
  @State private var historyPath: [CoreHistoryEntry] = []
  @State private var styleSection = StyleLibrarySection.library
  @State private var keyboardVisible = false
  @State private var searchDockHidden = false
  @State private var openDetailTabs: Set<Int> = []
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  /// Per-tab detail visibility prevents off-tab callbacks or URL tab switches from showing
  /// the dock over an open detail or leaving the dock stuck hidden (P1-9).
  private var dockVisible: Bool {
    !installationVisible && !keyboardVisible && !searchDockHidden && !openDetailTabs.contains(tab)
      && (tab != 1 || historyPath.isEmpty)
  }

  /// Keeps ScrollView additionalSafeAreaInsets stable during card-expand zoom transitions
  /// so source card frames never shift by 74pt on close/shrink-back (UI feedback #3).
  private var stableDockInsetHeight: CGFloat {
    (!keyboardVisible && !searchDockHidden) ? AppDesign.dockClearance : 0
  }

  private func setDetailOpen(_ open: Bool, for tabID: Int) {
    if open { openDetailTabs.insert(tabID) } else { openDetailTabs.remove(tabID) }
  }

  /// The installation page is a full-screen layer above the tab root (not a nested
  /// NavigationStack push): nesting the tab stacks inside a root NavigationStack crashed on
  /// open, and an opaque layer keeps the swipe-back from exposing other tabs' content.
  private func openKeyboardInstallation() {
    guard !installationVisible else { return }
    installationDragOffset = 0
    withAnimation(ProductMotion.resolve(ProductMotion.enter, reduce: reduceMotion)) {
      installationVisible = true
    }
  }

  private func closeKeyboardInstallation() {
    guard installationVisible else { return }
    withAnimation(ProductMotion.resolve(ProductMotion.exit, reduce: reduceMotion)) {
      installationVisible = false
      installationDragOffset = 0
    }
  }

  private var installationEdgeSwipe: some Gesture {
    DragGesture(minimumDistance: 12, coordinateSpace: .global)
      .onChanged { value in
        guard value.startLocation.x < 32, value.translation.width > 0,
          abs(value.translation.width) > abs(value.translation.height)
        else { return }
        installationDragOffset = value.translation.width
      }
      .onEnded { value in
        guard value.startLocation.x < 32 else { return }
        let width = UIScreen.main.bounds.width
        if value.translation.width > width * 0.33 || value.predictedEndTranslation.width > width * 0.6 {
          closeKeyboardInstallation()
        } else {
          withAnimation(.interactiveSpring(response: 0.3, dampingFraction: 0.86)) {
            installationDragOffset = 0
          }
        }
      }
  }

  private var tabRoot: some View {
    ZStack {
      // Layer 1: Primary tab content
      TabView(selection: $tab) {
        NavigationStack {
          HomeView(
            controller: controller,
            onOpenHistory: { tab = 1 },
            onOpenInstallation: openKeyboardInstallation
          )
          .environment(\.pageEnterPulse, pageEnterTriggers[0, default: 0])
        }
        .toolbar(.hidden, for: .tabBar)
        .tabItem { Label("概览", systemImage: "chart.bar.xaxis") }.tag(0)

        NavigationStack(path: $historyPath) {
          HistoryView(
            controller: controller,
            library: controller.library,
            detailPath: $historyPath,
            onSearchActiveChanged: { searchDockHidden = $0 }
          )
          .environment(\.pageEnterPulse, pageEnterTriggers[1, default: 0])
        }
        .toolbar(.hidden, for: .tabBar)
        .tabItem { Label("历史", systemImage: "clock") }.tag(1)

        NavigationStack {
          VocabularyView(
            library: controller.library,
            controller: controller,
            onSearchActiveChanged: { searchDockHidden = $0 }
          )
          .environment(\.pageEnterPulse, pageEnterTriggers[3, default: 0])
        }
        .toolbar(.hidden, for: .tabBar)
        .tabItem { Label("词典", systemImage: "character.book.closed") }.tag(3)

        StyleLibrarySettingsDestination(
          controller: controller,
          section: $styleSection,
          onSearchActiveChanged: { searchDockHidden = $0 },
          onDetailActiveChanged: { setDetailOpen($0, for: 4) }
        )
        .toolbar(.hidden, for: .tabBar)
        .tabItem { Label("风格", systemImage: "sparkles") }.tag(4)

        NavigationStack {
          SettingsView(
            controller: controller,
            onOpenStyles: { tab = 4 },
            onOpenKeyboardInstallation: openKeyboardInstallation,
            onSearchActiveChanged: { searchDockHidden = $0 },
            pageEnterTrigger: pageEnterTriggers[2, default: 0]
          )
        }
        .toolbar(.hidden, for: .tabBar)
        .tabItem { Label("设置", systemImage: "slider.horizontal.3") }.tag(2)
      }
      .toolbar(.hidden, for: .tabBar)
      .environment(\.productDockClearance, stableDockInsetHeight)

      // Layer 2: Persistent floating Official UITabBar Liquid Glass Dock & Centered Blue Undo Pill (#12)
      ZStack(alignment: .bottom) {
        ZStack(alignment: .bottom) {
          DockScrim()
          ProductDock(tab: $tab, section: $styleSection, hapticsEnabled: controller.preferences.haptics)
            .padding(.horizontal, 16)
            .padding(.top, 6)
            .padding(.bottom, 6)
        }
        .opacity(dockVisible ? 1 : 0)
        .allowsHitTesting(dockVisible)
        .accessibilityHidden(!dockVisible)

      }
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
      .animation(
        ProductMotion.resolve(dockVisible ? ProductMotion.enter : ProductMotion.exit, reduce: reduceMotion),
        value: dockVisible
      )
      .zIndex(25)

      // Layer 2.5: Keyboard installation page, opaque and above the dock.
      if installationVisible {
        // Dims the tab content exposed by the swipe-back and keeps taps from reaching it.
        Color.black
          .opacity(0.12 * Double(max(0, 1 - installationDragOffset / max(1, UIScreen.main.bounds.width))))
          .ignoresSafeArea()
          .contentShape(Rectangle())
          .transition(.opacity)
          .zIndex(29)
        KeyboardInstallationView(controller: controller, onBack: closeKeyboardInstallation)
          .background { AppDesign.canvas.ignoresSafeArea() }
          .shadow(color: .black.opacity(installationDragOffset > 0 ? 0.18 : 0), radius: 12, x: -4)
          .offset(x: installationDragOffset)
          .simultaneousGesture(installationEdgeSwipe)
          .transition(reduceMotion ? .opacity : .move(edge: .trailing))
          .zIndex(30)
      }

      // Layer 3: Long-press lifted card context overlay (iOS Photos-style full-screen dark dim above Dock, #6).
      if let lifted = dialogAPI.activeLiftedContext {
        MidLayerLiftedCardOverlay(
          state: lifted,
          dismissing: dialogAPI.liftedDismissing,
          onDismiss: { id in dialogAPI.dismissLiftedContext(id: id, reduceMotion: reduceMotion) }
        )
        .id(lifted.id)
        .zIndex(35)
      }

      // Layer 4: Top-most Corner-Origin Morph Menus (Prompts, Toasts & Progress render in DialogAPI's topmost overlay window above all sheets)
      if let menu = dialogAPI.activeMenu {
        CornerOriginMenuOverlay(menu: menu) { id in
          dialogAPI.dismissMenu(id: id)
        }
        .id(menu.id)
        .zIndex(38)
      }
    }
    .background(AppDesign.canvas)
  }

  var body: some View {
    tabRoot
    .scrollIndicators(.hidden)
    .onAppear {
      dialogAPI.attachTopOverlayWindow(preferences: controller.interfacePreferences)
      dialogAPI.onUndoRestoredIDs = { ids in
        PeelDeleteCoordinator.shared.cancel(itemIDs: ids)
      }
    }
    .onDisappear {
      dialogAPI.cancelAllConfirmations()
    }
    .onChange(of: tab) { next in
      pageEnterTriggers[next, default: 0] &+= 1
      if installationVisible { closeKeyboardInstallation() }
      searchDockHidden = false
      dialogAPI.dismissOverlays()
    }
    .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)) { _ in
      DispatchQueue.main.async { keyboardVisible = true }
    }
    .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) { _ in
      DispatchQueue.main.async { keyboardVisible = false }
    }
    .onOpenURL { url in
      guard url.scheme == "openless-ios" else { return }
      if url.host == "settings" { tab = 2 }
      else if url.host == "styles" { tab = 4 }
    }
    .onChange(of: controller.needsDownload) { needs in
      guard needs else { return }
      Task { @MainActor in
        let accepted = await dialogAPI.confirm(
          "speech.download",
          title: "需要下载系统语音资源",
          message: "下载大小由系统提供，建议连接无线网络。",
          confirmTitle: "下载并准备",
          cancelTitle: "暂不下载"
        )
        controller.needsDownload = false
        if accepted {
          await controller.prepareSpeech(allowDownload: true)
        }
      }
    }
    .sheet(item: $dialogAPI.activeSheet, onDismiss: {
      dialogAPI.handleSheetDismissed()
    }) { sheet in
      sheet.content
        .scrollIndicators(.hidden)
        .environmentObject(controller.interfacePreferences)
        .environment(\.locale, controller.interfacePreferences.locale)
        .preferredColorScheme(controller.interfacePreferences.colorScheme)
    }
    .alert(
      LocalizedStringKey(dialogAPI.activeConfirm?.title ?? ""),
      isPresented: Binding(
        get: { dialogAPI.activeConfirm != nil },
        set: { if !$0 { dialogAPI.resolveConfirm(id: dialogAPI.activeConfirm?.id, accepted: false) } }
      )
    ) {
      if let confirm = dialogAPI.activeConfirm {
        Button(LocalizedStringKey(confirm.cancelTitle), role: .cancel) {
          dialogAPI.resolveConfirm(id: confirm.id, accepted: false)
        }
        Button(LocalizedStringKey(confirm.confirmTitle), role: confirm.destructive ? .destructive : nil) {
          dialogAPI.resolveConfirm(id: confirm.id, accepted: true)
        }
      }
    } message: {
      if let message = dialogAPI.activeConfirm?.message, !message.isEmpty {
        Text(LocalizedStringKey(message))
      }
    }
  }
}
