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

  var body: some Scene {
    WindowGroup {
      RootView(controller: controller, dialogAPI: dialogAPI, tab: $selectedTab)
        .id(controller.runtimeID)
        .overlay {
          if controller.restarting {
            ProgressView("正在重载应用…")
              .padding(24)
              .liquidGlass(in: RoundedRectangle(cornerRadius: 20, style: .continuous))
          }
        }
        .tint(AppDesign.accent)
        .modifier(InterfacePreferenceModifier(preferences: controller.interfacePreferences))
        .overlay(alignment: .topTrailing) {
          if controller.preferences.backgroundKeepAlive {
            PiPInlineSource(keepAlive: controller.keepAlive)
              .frame(width: 48, height: 27)
              .padding(12)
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

enum HomeRoute: Hashable { case installation }

struct RootView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var dialogAPI: DialogAPI
  @Binding var tab: Int
  @State private var homePath: [HomeRoute] = []
  @State private var styleSection = StyleLibrarySection.library
  @State private var keyboardVisible = false
  @State private var searchDockHidden = false
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var dockVisible: Bool {
    !keyboardVisible && !searchDockHidden && !(tab == 0 && !homePath.isEmpty)
  }

  var body: some View {
    ZStack {
      // Layer 1: Primary tab content
      TabView(selection: $tab) {
        NavigationStack(path: $homePath) {
          HomeView(
            controller: controller,
            onOpenHistory: { tab = 1 },
            onOpenInstallation: { homePath.append(.installation) }
          )
          .navigationDestination(for: HomeRoute.self) { route in
            switch route {
            case .installation:
              KeyboardInstallationView(controller: controller)
            }
          }
        }
        .toolbar(.hidden, for: .tabBar)
        .tabItem { Label("概览", systemImage: "chart.bar.xaxis") }.tag(0)

        NavigationStack {
          HistoryView(
            controller: controller,
            library: controller.library,
            onSearchActiveChanged: { searchDockHidden = $0 }
          )
        }
        .toolbar(.hidden, for: .tabBar)
        .tabItem { Label("历史", systemImage: "clock") }.tag(1)

        NavigationStack {
          VocabularyView(
            library: controller.library,
            controller: controller,
            onSearchActiveChanged: { searchDockHidden = $0 }
          )
        }
        .toolbar(.hidden, for: .tabBar)
        .tabItem { Label("词典", systemImage: "character.book.closed") }.tag(3)

        NavigationStack {
          StyleLibrarySettingsDestination(
            controller: controller,
            section: $styleSection,
            onSearchActiveChanged: { searchDockHidden = $0 }
          )
        }
        .toolbar(.hidden, for: .tabBar)
        .tabItem { Label("风格", systemImage: "sparkles") }.tag(4)

        NavigationStack {
          SettingsView(
            controller: controller,
            onOpenStyles: { tab = 4 },
            onSearchActiveChanged: { searchDockHidden = $0 }
          )
        }
        .toolbar(.hidden, for: .tabBar)
        .tabItem { Label("设置", systemImage: "slider.horizontal.3") }.tag(2)
      }
      .toolbar(.hidden, for: .tabBar)
      .background(DockSafeAreaBridge(height: dockVisible ? AppDesign.dockClearance : 0).frame(width: 0, height: 0))

      // Layer 2 (Mid-Layer): Long-press lifted card context menu.
      // Sits above page content and below the floating Liquid Glass dock so
      // the dock and bottom controls are never blurred.
      if let lifted = dialogAPI.activeLiftedContext {
        MidLayerLiftedCardOverlay(
          state: lifted,
          dismissing: dialogAPI.liftedDismissing,
          onDismiss: { id in dialogAPI.dismissLiftedContext(id: id, reduceMotion: reduceMotion) }
        )
        .id(lifted.id)
        .zIndex(19)
      }

      // Layer 3: Persistent floating Liquid Glass Dock & Undo Toast Bar
      VStack(spacing: 10) {
        Spacer(minLength: 0)
        if let undo = dialogAPI.activeUndoToast {
          LiquidGlassUndoBar(state: undo) {
            dialogAPI.triggerUndo()
          }
          .transition(
            reduceMotion
              ? .opacity
              : .move(edge: .bottom).combined(with: .opacity)
          )
        }
        ZStack(alignment: .bottom) {
          DockScrim()
          ProductDock(tab: $tab, section: $styleSection, hapticsEnabled: controller.preferences.haptics)
            .padding(.horizontal, 16)
            .padding(.top, 8)
            .padding(.bottom, 6)
        }
        .opacity(dockVisible ? 1 : 0)
        .allowsHitTesting(dockVisible)
        .accessibilityHidden(!dockVisible)
      }
      .animation(ProductMotion.resolve(ProductMotion.spring, reduce: reduceMotion), value: dialogAPI.activeUndoToast)
      .animation(ProductMotion.resolve(ProductMotion.quick, reduce: reduceMotion), value: dockVisible)
      .zIndex(25)

      // Layer 4: Top-most Corner-Origin Morph Menus & Prompt Modals
      if let menu = dialogAPI.activeMenu {
        CornerOriginMenuOverlay(menu: menu) { id in
          dialogAPI.dismissMenu(id: id)
        }
        .id(menu.id)
        .zIndex(38)
      }

      if let prompt = dialogAPI.activePrompt {
        DialogPromptOverlay(prompt: prompt) { id in
          dialogAPI.dismissPrompt(id: id)
        }
        .id(prompt.id)
        .zIndex(45)
      }
    }
    .background(AppDesign.canvas)
    .onDisappear {
      dialogAPI.cancelAllConfirmations()
    }
    .onChange(of: tab) { _ in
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
