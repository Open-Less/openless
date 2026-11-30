import SwiftUI
import UIKit

/// Pure SwiftUI Liquid Glass 4+1 ⇄ 1+3 Morphing Dock (v15).
/// Eliminates UITabBar layout-snap flicker, main-thread CIGaussianBlur hitches,
/// and SVG lingering ghosts during group transitions, while playing authentic Kubai Line
/// icon animations on every tab tap and supporting continuous horizontal scrub.
struct ProductDock: View {
  @Binding var tab: Int
  @Binding var section: StyleLibrarySection
  let hapticsEnabled: Bool

  @Namespace private var dockNamespace
  @Namespace private var primarySelectionNS
  @Namespace private var styleSelectionNS
  @State private var iconTriggers: [String: Int] = [:]
  @GestureState private var scrubbingPrimaryIndex: Int? = nil
  @GestureState private var scrubbingStyleIndex: Int? = nil
  @State private var primaryWidth: CGFloat = 0
  @State private var styleWidth: CGFloat = 0
  @State private var pillTravelPulse = false
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.colorScheme) private var colorScheme

  private var expanded: Bool { tab == 4 }

  private var primaryItems: [DockItem] {
    expanded
      ? [DockItem(id: 3, key: "p-dict", title: "词典", icon: .book)]
      : [
          DockItem(id: 0, key: "p-home", title: "概览", icon: .chart),
          DockItem(id: 1, key: "p-hist", title: "历史", icon: .clock),
          DockItem(id: 3, key: "p-dict", title: "词典", icon: .book),
          DockItem(id: 2, key: "p-set", title: "设置", icon: .sliders),
        ]
  }

  private var styleItems: [DockItem] {
    expanded
      ? StyleLibrarySection.allCases.enumerated().map { idx, sec in
          DockItem(
            id: idx,
            key: "s-\(sec.rawValue)",
            title: sec.title,
            icon: KubaiIconName.fromSymbol(sec.symbol) ?? .sparkles
          )
        }
      : [DockItem(id: 4, key: "s-collapsed", title: "风格", icon: .sparkles)]
  }

  var body: some View {
    dockContent
      .frame(height: 56)
      .animation(
        ProductMotion.resolve(ProductMotion.move, reduce: reduceMotion),
        value: expanded
      )
      .animation(
        ProductMotion.resolve(scrubbingPrimaryIndex != nil ? ProductMotion.spring : ProductMotion.move, reduce: reduceMotion),
        value: tab
      )
      .animation(
        ProductMotion.resolve(scrubbingStyleIndex != nil ? ProductMotion.spring : ProductMotion.move, reduce: reduceMotion),
        value: section
      )
      .onChange(of: tab) { _ in triggerPillTravelStretch() }
      .onChange(of: section) { _ in triggerPillTravelStretch() }
  }

  private func triggerPillTravelStretch() {
    guard !reduceMotion else { return }
    withAnimation(ProductMotion.press) {
      pillTravelPulse = true
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) {
      withAnimation(ProductMotion.settle) {
        pillTravelPulse = false
      }
    }
  }

  @ViewBuilder
  private var dockContent: some View {
    if #available(iOS 26.0, *) {
      GlassEffectContainer(spacing: 10) {
        dockPairRow
      }
    } else {
      dockPairRow
    }
  }

  private var dockPairRow: some View {
    HStack(spacing: 10) {
      dockCapsule(
        items: primaryItems,
        selectedID: expanded ? nil : tab,
        scrubIndex: scrubbingPrimaryIndex,
        scrubState: $scrubbingPrimaryIndex,
        measuredWidth: $primaryWidth,
        isCircle: expanded,
        selectionNamespace: primarySelectionNS,
        glassID: "dockLeft",
        accessibilityID: "primaryDock",
        onSelect: selectPrimary
      )

      dockCapsule(
        items: styleItems,
        selectedID: expanded ? StyleLibrarySection.allCases.firstIndex(of: section) : nil,
        scrubIndex: scrubbingStyleIndex,
        scrubState: $scrubbingStyleIndex,
        measuredWidth: $styleWidth,
        isCircle: !expanded,
        selectionNamespace: styleSelectionNS,
        glassID: "dockRight",
        accessibilityID: "styleDock",
        onSelect: selectStyle
      )
    }
  }

  @ViewBuilder
  private func dockCapsule(
    items: [DockItem],
    selectedID: Int?,
    scrubIndex: Int?,
    scrubState: GestureState<Int?>,
    measuredWidth: Binding<CGFloat>,
    isCircle: Bool,
    selectionNamespace: Namespace.ID,
    glassID: String,
    accessibilityID: String,
    onSelect: @escaping (DockItem) -> Void
  ) -> some View {
    let activeIdx: Int? = scrubIndex ?? items.firstIndex(where: { $0.id == selectedID })

    HStack(spacing: 0) {
      ForEach(Array(items.enumerated()), id: \.element.key) { idx, item in
        let isSelected = activeIdx == idx
        Button {
          onSelect(item)
        } label: {
          VStack(spacing: 2) {
            KubaiIconView(
              item.icon,
              size: 21,
              strokeWidth: isSelected ? 2.0 : 1.85,
              color: isSelected ? AppDesign.accent : .primary,
              secondaryColor: (isSelected && item.icon == .chart) ? AppDesign.teal : nil,
              trigger: iconTriggers[item.key] ?? 0
            )
            Text(LocalizedStringKey(item.title))
              .font(.system(size: 10, weight: isSelected ? .semibold : .medium))
              .lineLimit(1)
              .minimumScaleFactor(0.85)
              .foregroundStyle(isSelected ? AppDesign.accent : .primary)
          }
          .frame(maxWidth: .infinity, maxHeight: .infinity)
          .background {
            if isSelected && !isCircle {
              Capsule(style: .continuous)
                .fill(
                  colorScheme == .dark
                    ? Color.white.opacity(0.14)
                    : Color.black.opacity(0.08)
                )
                .matchedGeometryEffect(id: "selectionPill", in: selectionNamespace)
                .scaleEffect(x: pillTravelPulse && !reduceMotion ? 1.10 : 1.0, y: pillTravelPulse && !reduceMotion ? 0.90 : 1.0)
                .padding(4)
            }
          }
          .contentShape(Capsule())
        }
        .buttonStyle(DockItemPressStyle())
        .transition(.asymmetric(
          insertion: .opacity.combined(with: .scale(scale: 0.86))
            .animation(ProductMotion.resolve(ProductMotion.easeOutStrong(ProductMotion.durationSmOut).delay(0.05), reduce: reduceMotion)),
          removal: .opacity.combined(with: .scale(scale: 0.82))
            .animation(ProductMotion.resolve(ProductMotion.easeIn(0.12), reduce: reduceMotion))
        ))
        .accessibilityIdentifier(itemAccessibilityID(item: item, isPrimary: accessibilityID == "primaryDock", count: items.count))
      }
    }
    .frame(width: isCircle ? 56 : nil, height: 56)
    .frame(maxWidth: isCircle ? 56 : .infinity)
    .compositingGroup()
    .clipShape(Capsule(style: .continuous))
    .background(
      GeometryReader { geo in
        Color.clear
          .onAppear { measuredWidth.wrappedValue = geo.size.width }
          .onChange(of: geo.size.width) { measuredWidth.wrappedValue = $0 }
      }
    )
    .contentShape(Capsule())
    .simultaneousGesture(
      DragGesture(minimumDistance: 10)
        .updating(scrubState) { value, state, _ in
          let width = measuredWidth.wrappedValue
          guard items.count > 1, width > 1 else { return }
          let raw = Int(floor((value.location.x / width) * CGFloat(items.count)))
          let clamped = min(max(raw, 0), items.count - 1)
          if state != clamped {
            state = clamped
            InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
          }
        }
        .onEnded { value in
          let width = measuredWidth.wrappedValue
          guard items.count > 1, width > 1 else { return }
          let raw = Int(floor((value.location.x / width) * CGFloat(items.count)))
          let clamped = min(max(raw, 0), items.count - 1)
          if items.indices.contains(clamped) {
            withAnimation(ProductMotion.resolve(ProductMotion.spring, reduce: reduceMotion)) {
              onSelect(items[clamped])
            }
          }
        }
    )
    .modifier(DockGlassCapsuleModifier(glassID: glassID, namespace: dockNamespace))
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier(accessibilityID)
  }

  private func itemAccessibilityID(item: DockItem, isPrimary: Bool, count: Int) -> String {
    if isPrimary {
      return count == 1 ? "dockDictionary" : "dockTab-\(item.id)"
    }
    if count == 1 {
      return "dockStyles"
    }
    let sections = StyleLibrarySection.allCases
    if sections.indices.contains(item.id) {
      return "dockStyle-\(sections[item.id].rawValue)"
    }
    return "dockStyle-\(item.id)"
  }

  private func selectPrimary(_ item: DockItem) {
    let wasExpanded = expanded
    iconTriggers[item.key, default: 0] &+= 1
    guard tab != item.id else { return }
    if wasExpanded {
      InterfaceFeedback.expansionChanged(enabled: hapticsEnabled)
    } else {
      InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
    }
    tab = item.id
    if wasExpanded {
      let targetKey = item.key
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.06) {
        iconTriggers[targetKey, default: 0] &+= 1
      }
    }
  }

  private func selectStyle(_ item: DockItem) {
    let wasExpanded = expanded
    let sections = StyleLibrarySection.allCases
    let nextSection = (wasExpanded && sections.indices.contains(item.id)) ? sections[item.id] : section
    let destKey = "s-\(nextSection.rawValue)"
    if wasExpanded {
      iconTriggers[destKey, default: 0] &+= 1
    }
    guard !wasExpanded || section != nextSection else { return }
    if wasExpanded {
      InterfaceFeedback.selectionChanged(enabled: hapticsEnabled)
    } else {
      InterfaceFeedback.expansionChanged(enabled: hapticsEnabled)
    }
    section = nextSection
    tab = 4
    if !wasExpanded {
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.06) {
        iconTriggers[destKey, default: 0] &+= 1
      }
    }
  }
}

private struct DockGlassCapsuleModifier: ViewModifier {
  let glassID: String
  let namespace: Namespace.ID

  func body(content: Content) -> some View {
    if #available(iOS 26.0, *) {
      content
        .liquidGlass(in: Capsule(), interactive: true)
        .glassEffectID(glassID, in: namespace)
    } else {
      content
        .liquidGlass(in: Capsule(), interactive: true)
    }
  }
}

private struct DockItemPressStyle: ButtonStyle {
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  func makeBody(configuration: Configuration) -> some View {
    configuration.label
      .scaleEffect(configuration.isPressed && !reduceMotion ? 0.92 : 1.0)
      .animation(ProductMotion.resolve(ProductMotion.press, reduce: reduceMotion), value: configuration.isPressed)
  }
}

struct DockItem: Equatable {
  let id: Int
  let key: String
  let title: String
  let icon: KubaiIconName
}
