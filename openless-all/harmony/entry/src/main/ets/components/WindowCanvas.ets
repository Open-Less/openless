import { Palette } from '../common/Theme';

// L1: attached once for boot, retry and every route. Never enters a page snapshot.
@Component
export struct WindowCanvas {
  @StorageLink('accentIndex') accentIndex: number = 0;
  @State private canvasWidth: number = 360;
  @State private canvasHeight: number = 800;

  build() {
    Stack() {
      // CSS ellipse 132% 44% at 50% -3%. Stretch only the paint layer.
      Stack() {}
        .width('100%').height('100%')
        .radialGradient({ center: ['50%', '-3%'], radius: this.canvasHeight * 0.44,
          colors: [[Palette.canvasAccent(this.accentIndex), 0], [$r('app.color.c_canvas_mid'), 0.42],
            [Palette.bg(), 0.74]] })
        .scale({ x: Math.max(1, 3 * this.canvasWidth / this.canvasHeight), y: 1 })
        // Paint layer expands its own drawing into the status-bar/nav-bar
        // safe areas; the sky only reaches the status bar when every layer
        // in this chain expands (Index applies no root inset any more).
        .expandSafeArea([SafeAreaType.SYSTEM], [SafeAreaEdge.TOP, SafeAreaEdge.BOTTOM])
    }
      .onSizeChange((_old: SizeOptions, size: SizeOptions) => {
        this.canvasWidth = Number(size.width) || 360;
        this.canvasHeight = Math.max(1, Number(size.height) || 800);
      })
      .width('100%').height('100%')
      .ignoreLayoutSafeArea([LayoutSafeAreaType.SYSTEM], [LayoutSafeAreaEdge.TOP, LayoutSafeAreaEdge.BOTTOM])
      .expandSafeArea([SafeAreaType.SYSTEM], [SafeAreaEdge.TOP, SafeAreaEdge.BOTTOM])
      .backgroundColor(Palette.bg())
      .hitTestBehavior(HitTestMode.None)
      .accessibilityLevel('no-hide-descendants')
  }
}
