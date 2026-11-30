import SwiftUI
import UIKit

/// Reserves custom dock clearance strictly on each tab's root navigation screen
/// so pushed detail views (e.g. Style Detail) place sticky bottom actions naturally
/// above the home indicator without inheriting the 74pt dock inset.
struct DockSafeAreaBridge: UIViewControllerRepresentable {
  let height: CGFloat
  var selectedTab: Int = 0
  var openDetailCount: Int = 0

  func makeUIViewController(context: Context) -> DockSafeAreaAnchor { DockSafeAreaAnchor() }
  func updateUIViewController(_ controller: DockSafeAreaAnchor, context: Context) {
    let heightChanged = abs(controller.dockHeight - height) > 0.5
    let contextChanged = controller.selectedTab != selectedTab || controller.openDetailCount != openDetailCount
    guard heightChanged || contextChanged else { return }
    controller.dockHeight = height
    controller.selectedTab = selectedTab
    controller.openDetailCount = openDetailCount
    controller.applyInset()
    if contextChanged {
      DispatchQueue.main.async { [weak controller] in
        controller?.applyInset()
      }
    }
  }
}

final class DockSafeAreaAnchor: UIViewController {
  var dockHeight: CGFloat = 0
  var selectedTab: Int = 0
  var openDetailCount: Int = 0

  override func viewDidAppear(_ animated: Bool) {
    super.viewDidAppear(animated)
    applyInset()
  }

  func applyInset() {
    guard viewIfLoaded?.window != nil else { return }
    var root: UIViewController = self
    while let parent = root.parent { root = parent }
    guard let tabs = findTabs(in: root) else { return }

    if abs(tabs.additionalSafeAreaInsets.bottom) > 0.5 {
      tabs.additionalSafeAreaInsets.bottom = 0
    }

    for tabVC in tabs.viewControllers ?? [] {
      if let nav = findNav(in: tabVC), let rootContent = nav.viewControllers.first {
        if abs(nav.additionalSafeAreaInsets.bottom) > 0.5 {
          nav.additionalSafeAreaInsets.bottom = 0
        }
        if abs(rootContent.additionalSafeAreaInsets.bottom - dockHeight) > 0.5 {
          rootContent.additionalSafeAreaInsets.bottom = dockHeight
        }
        for pushed in nav.viewControllers.dropFirst() where abs(pushed.additionalSafeAreaInsets.bottom) > 0.5 {
          pushed.additionalSafeAreaInsets.bottom = 0
        }
      } else if abs(tabVC.additionalSafeAreaInsets.bottom - dockHeight) > 0.5 {
        tabVC.additionalSafeAreaInsets.bottom = dockHeight
      }
    }
  }

  private func findTabs(in controller: UIViewController) -> UITabBarController? {
    if let tabs = controller as? UITabBarController { return tabs }
    for child in controller.children {
      if let tabs = findTabs(in: child) { return tabs }
    }
    return nil
  }

  private func findNav(in controller: UIViewController) -> UINavigationController? {
    if let nav = controller as? UINavigationController { return nav }
    for child in controller.children {
      if let nav = findNav(in: child) { return nav }
    }
    return nil
  }
}
