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
  @State private var openDetailTabs: Set<Int> = []
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  /// Per-tab detail visibility prevents off-tab callbacks or URL tab switches from showing
  /// the dock over an open detail or leaving the dock stuck hidden (P1-9).
  private var dockVisible: Bool {
    !keyboardVisible && !searchDockHidden && !openDetailTabs.contains(tab) && !(tab == 0 && !homePath.isEmpty)
  }

  /// Keeps ScrollView additionalSafeAreaInsets stable during card-expand zoom transitions
  /// so source card frames never shift by 74pt on close/shrink-back (UI feedback #3).
  private var stableDockInsetHeight: CGFloat {
    (!keyboardVisible && !searchDockHidden && !(tab == 0 && !homePath.isEmpty)) ? AppDesign.dockClearance : 0
  }

  private func setDetailOpen(_ open: Bool, for tabID: Int) {
    if open { openDetailTabs.insert(tabID) } else { openDetailTabs.remove(tabID) }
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
            onSearchActiveChanged: { searchDockHidden = $0 },
            onDetailActiveChanged: { setDetailOpen($0, for: 1) }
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
            onSearchActiveChanged: { searchDockHidden = $0 },
            onDetailActiveChanged: { setDetailOpen($0, for: 4) }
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

        if let undo = dialogAPI.activeUndoToast {
          LiquidGlassUndoBar(state: undo) {
            dialogAPI.triggerUndo()
          }
          .padding(.bottom, AppDesign.dockClearance + 12)
          .transition(
            reduceMotion
              ? .opacity
              : .scale(scale: 0.88).combined(with: .opacity)
          )
        }
      }
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
      .animation(
        ProductMotion.resolve(dialogAPI.activeUndoToast != nil ? ProductMotion.enter : ProductMotion.exit, reduce: reduceMotion),
        value: dialogAPI.activeUndoToast
      )
      .animation(
        ProductMotion.resolve(dockVisible ? ProductMotion.enter : ProductMotion.exit, reduce: reduceMotion),
        value: dockVisible
      )
      .zIndex(25)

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

      // Layer 5: Top-center confirmation toast & top-right floating progress notification
      VStack(spacing: 8) {
        if let toast = dialogAPI.activeTopToast {
          TopConfirmationToastView(state: toast)
            .id(toast.id)
            .transition(reduceMotion ? .opacity : .move(edge: .top).combined(with: .opacity))
        }
        if let progress = dialogAPI.activeProgressNotification {
          HStack {
            Spacer(minLength: 0)
            FloatingProgressNotificationCard(state: progress) {
              dialogAPI.dismissProgressNotification(id: progress.id)
            }
            .id(progress.id)
          }
          .padding(.horizontal, AppDesign.Space.page)
          .transition(reduceMotion ? .opacity : .move(edge: .top).combined(with: .scale(scale: 0.96)).combined(with: .opacity))
        }
        Spacer(minLength: 0)
      }
      .padding(.top, 8)
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
      .animation(
        ProductMotion.resolve(dialogAPI.activeTopToast != nil ? ProductMotion.enter : ProductMotion.exit, reduce: reduceMotion),
        value: dialogAPI.activeTopToast
      )
      .animation(
        ProductMotion.resolve(dialogAPI.activeProgressNotification != nil ? ProductMotion.enterPanel : ProductMotion.exitPanel, reduce: reduceMotion),
        value: dialogAPI.activeProgressNotification?.id
      )
      .zIndex(48)
    }
    .background(AppDesign.canvas)
    .onAppear {
      dialogAPI.onUndoRestoredIDs = { ids in
        PeelDeleteCoordinator.shared.cancel(itemIDs: ids)
      }
    }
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
