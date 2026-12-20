import { AnimatorResult } from '@ohos.animator';
import { ColorMetrics } from '@kit.ArkUI';
import { common, ConfigurationConstant } from '@kit.AbilityKit';
import { Nav } from './Nav';

// generate-home-illustrations.mjs samples the wireframe's Kubai controllers.
// Keep the texture mounted and move its viewport on the display clock. Frame 0
// is the unmodified SVG, including the complete lettering of the translate icon.
@Component
export struct DockIcon {
  @Prop tab: string;
  @Prop ink: ResourceColor;
  @Prop active: boolean = false;
  @Link @Watch('replay') tap: string;
  @StorageLink('reduceMotion') reduceMotion: boolean = false;
  delay: number = 0;
  @State private frame: number = 0;
  private clock?: AnimatorResult;

  private texture(): Resource {
    switch (this.tab) {
      case Nav.OVERVIEW: return $r('app.media.dock_chart');
      case Nav.VOCAB: return $r('app.media.dock_book');
      case Nav.STYLE: return $r('app.media.dock_sparkles');
      case Nav.SETTINGS: return $r('app.media.dock_sliders');
      case Nav.MARKET: return $r('app.media.dock_grid');
      case Nav.TRANSLATION: return $r('app.media.dock_translate');
      case 'plus': return $r('app.media.dock_plus');
      default: return $r('app.media.dock_clock');
    }
  }

  private tint(): ColorFilter {
    const ink = ColorMetrics.resourceColor(this.ink);
    const dark = (this.getUIContext().getHostContext() as common.UIAbilityContext).config.colorMode ===
      ConfigurationConstant.ColorMode.COLOR_MODE_DARK;
    const light = this.active && this.tab === Nav.OVERVIEW ?
      ColorMetrics.resourceColor(dark ? '#7AAAFF' : '#70A0F5') : ink;
    return new ColorFilter([
      ink.red / 255, 0, light.red / 255, 0, 0,
      ink.green / 255, 0, light.green / 255, 0, 0,
      ink.blue / 255, 0, light.blue / 255, 0, 0,
      0, 0, 0, 1, 0
    ]);
  }

  private duration(): number {
    switch (this.tab) {
      case Nav.VOCAB: return 780;
      case Nav.STYLE: return 800;
      case Nav.SETTINGS: return 910;
      case Nav.TRANSLATION: return 860;
      case Nav.HISTORY: return 1050;
      case 'plus': return 820;
      default: return 830;
    }
  }

  private replay(): void {
    if (this.tap.startsWith(this.tab + ':')) this.play(0);
  }

  private play(delay: number): void {
    this.clock?.cancel();
    this.frame = 0;
    if (this.reduceMotion) return;
    const clock = this.getUIContext().createAnimator({ duration: this.duration(), delay, easing: 'linear', fill: 'none',
      direction: 'normal', iterations: 1, begin: 0, end: 63 });
    this.clock = clock;
    clock.onFrame = (value: number) => {
      if (this.clock === clock) this.frame = Math.min(63, 1 + Math.floor(value));
    };
    clock.onFinish = () => { if (this.clock === clock) this.frame = 0; };
    clock.play();
  }

  aboutToDisappear(): void {
    this.clock?.cancel();
    this.clock = undefined;
  }

  build() {
    Stack({ alignContent: Alignment.TopStart }) {
      Image(this.texture()).width(20).height(1280).objectFit(ImageFit.Fill)
        .position({ x: 0, y: 0 })
        .colorFilter(this.tint())
        .translate({ y: -20 * this.frame })
    }
    .width(20).height(20).clip(true).accessibilityLevel('no')
    .scale({ x: this.tab === 'plus' ? 1.1 : 1, y: this.tab === 'plus' ? 1.1 : 1 })
    .onAppear(() => { if (this.delay > 0) this.play(this.delay); })
  }
}
