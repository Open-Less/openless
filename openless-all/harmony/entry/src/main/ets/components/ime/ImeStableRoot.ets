/**
 * ImeStableRoot —— T10 稳定输入根容器（ArkUI）
 *
 * 对齐安卓真源：
 * - ImeSurfaceHost.kt：输入根只换展示子 View，根容器不重建；草稿独立
 *   ScrollView（isVerticalScrollBarEnabled / draftKey 变化才重置滚动）；
 *   onMeasure 用 ImeSurfaceLayout.resolve 分配 keyboard/draft 高度，
 *   重复测量稳定、不累积缩小。
 * - ImeSurfaceLayout.kt：ImeSurfaceSize / resolve(preferredKeyboard,
 *   desiredDraft, available, minimumKeyboard)。
 * - ImeWindowGeometry.kt（经 ImeInsetsModel.safeFrame）：安全区只预留一次，
 *   框架已应用的 origin 先从 insets 扣除；窗口/面板几何未知时按本地尺寸兜底。
 * - ImeSurfaceBackground：统一 surface 底色（亮色 0xFFD3D5DA 浅灰，非纯白）。
 *
 * 组件契约：
 * - 根为弹性 Column：先草稿区（固定预算，Visibility 切换，不增删节点），
 *   后键盘槽（layoutWeight(1) 占据剩余高度）；
 * - 主题/面板内容刷新只改 @Prop / 子槽内容，不重建根节点；
 * - 安全区经 root padding 仅避让一次；clip(true) 裁剪所有子层；
 * - 尺寸经 onAreaChange 实测 + T02 resolveSurfaceSize / T08 safeFrame 纯函数。
 * - 对外通过 keyboard/draft 两个 @BuilderParam 供 T11 注入内容（等价
 *   render(keyboard, draft, draftKey)），并用 onSurfaceSize 回传预算。
 */

import { ImePalette, resolveImePalette } from './ImeThemeTokens';
import {
  IME_KEYBOARD_HEIGHT_DEFAULT_VP,
  IME_KEYBOARD_HEIGHT_MIN_VP,
  ImeSurfaceSize,
  resolveSurfaceSize
} from './ImeMetricsModel';
import {
  ImeFrame,
  ImeInsets,
  insetsOf,
  safeFrame,
  zeroInsets
} from './ImeInsetsModel';

/** 安卓 ImeSurfaceHost.onMeasure：编辑区最小留白上限 48dp。 */
export const IME_SURFACE_EDITOR_MARGIN_MAX_VP: number = 48;
/** 安卓 ImeSurfaceHost.onMeasure：编辑区留白 = min(48dp, screenHeight/5)。 */
export const IME_SURFACE_EDITOR_MARGIN_DIVISOR: number = 5;

/** 空槽默认实现：未注入内容时保持稳定空树，不产生额外节点行为。 */
@Builder
function emptyStableRootSlot() {}

/**
 * 计算面板可用高度（vp），镜像 ImeSurfaceHost.onMeasure：
 * - limitHeight <= 0 / 非有限值视为 UNSPECIFIED，上限取 screenHeight；
 * - editorMargin = min(48, screenHeight / 5)；
 * - available = max(0, min(limit, max(0, screenHeight - editorMargin)) - bottomPadding)。
 */
export function resolveSurfaceAvailableHeight(
  limitHeight: number,
  screenHeight: number,
  bottomPadding: number = 0
): number {
  const finiteLimit: number = Number.isFinite(limitHeight) && limitHeight > 0 ? limitHeight : 0;
  const finiteScreen: number = Number.isFinite(screenHeight) && screenHeight > 0
    ? screenHeight
    : finiteLimit;
  if (finiteScreen <= 0) {
    return 0;
  }
  const limit: number = finiteLimit > 0 ? Math.min(finiteLimit, finiteScreen) : finiteScreen;
  const editorMargin: number = Math.min(
    IME_SURFACE_EDITOR_MARGIN_MAX_VP,
    finiteScreen / IME_SURFACE_EDITOR_MARGIN_DIVISOR
  );
  const usableScreen: number = Math.max(0, finiteScreen - editorMargin);
  const safeBottom: number = Number.isFinite(bottomPadding) ? Math.max(0, bottomPadding) : 0;
  return Math.max(0, Math.min(limit, usableScreen) - safeBottom);
}

/**
 * T10 尺寸预算（vp）：包装 T02 resolveSurfaceSize，供根容器与 T11 复用。
 * 输入非法值由 resolveSurfaceSize 做钳制，输出幂等且不会随重复测量缩小。
 */
export function resolveStableSurfaceSize(
  preferredKeyboard: number,
  desiredDraft: number,
  availableHeight: number,
  minimumKeyboard: number = IME_KEYBOARD_HEIGHT_MIN_VP
): ImeSurfaceSize {
  return resolveSurfaceSize(preferredKeyboard, desiredDraft, availableHeight, minimumKeyboard);
}

/**
 * 安全区避让（vp），只预留一次：
 * - 输入为根已布局外框尺寸、窗口尺寸/根原点与窗口 insets；
 * - 经 ImeInsetsModel.safeFrame 先扣除框架已应用的 origin，再钳制到本地尺寸；
 * - 返回 padding（left/top/right/bottom），可直接交给根 Column.padding；
 * - 尚未测量（宽高为 0）时先按归一化 insets 预留，测量后立即按安全帧收敛。
 */
export function resolveStableRootPadding(
  width: number,
  height: number,
  windowWidth: number,
  windowHeight: number,
  originX: number,
  originY: number,
  insets: ImeInsets
): ImeInsets {
  const localWidth: number = Number.isFinite(width) && width > 0 ? width : 0;
  const localHeight: number = Number.isFinite(height) && height > 0 ? height : 0;
  const normalized: ImeInsets = insetsOf(insets.left, insets.top, insets.right, insets.bottom);
  if (localWidth <= 0 || localHeight <= 0) {
    return normalized;
  }
  const safeWindowWidth: number = Number.isFinite(windowWidth) && windowWidth > 0
    ? windowWidth
    : localWidth;
  const safeWindowHeight: number = Number.isFinite(windowHeight) && windowHeight > 0
    ? windowHeight
    : localHeight;
  const frame: ImeFrame = safeFrame(
    localWidth,
    localHeight,
    originX,
    originY,
    safeWindowWidth,
    safeWindowHeight,
    normalized
  );
  const right: number = Math.max(0, localWidth - frame.right);
  const bottom: number = Math.max(0, localHeight - frame.bottom);
  return insetsOf(frame.left, frame.top, right, bottom);
}

@Component
export struct ImeStableRoot {
  /** 语义调色板；默认亮色 surface=0xFFD3D5DA（统一浅灰底色）。 */
  @Prop palette: ImePalette = resolveImePalette(false);
  /** 窗口安全区 insets（vp）；经 root padding 仅避让一次。 */
  @Prop @Watch('handleLayoutInputChange') insets: ImeInsets = zeroInsets();
  /** 窗口尺寸与根原点（vp）；窗口值 <= 0 时回退到根自身尺寸。 */
  @Prop @Watch('handleLayoutInputChange') windowWidth: number = 0;
  @Prop @Watch('handleLayoutInputChange') windowHeight: number = 0;
  @Prop @Watch('handleLayoutInputChange') originX: number = 0;
  @Prop @Watch('handleLayoutInputChange') originY: number = 0;
  /** 是否在根上避让窗口安全区；宿主已自行避让时传 false。 */
  @Prop @Watch('handleLayoutInputChange') applySafeArea: boolean = true;
  /** 键盘偏好高度（vp）；实际由 resolveSurfaceSize 按可用空间钳制。 */
  @Prop @Watch('handleLayoutInputChange') preferredKeyboardHeight: number = IME_KEYBOARD_HEIGHT_DEFAULT_VP;
  /** 草稿期望高度（vp）；仅 draftVisible 时参与预算。 */
  @Prop @Watch('handleLayoutInputChange') desiredDraftHeight: number = 0;
  /** 草稿挤压时保留的最小键盘高度（vp，默认 220）。 */
  @Prop @Watch('handleLayoutInputChange') minimumKeyboardHeight: number = IME_KEYBOARD_HEIGHT_MIN_VP;
  /** 草稿区可见性；仅切换 Visibility/高度，不增删节点。 */
  @Prop @Watch('handleLayoutInputChange') draftVisible: boolean = false;
  /** 草稿代次；变化时草稿滚动位置重置回顶部（对齐 Android draftKey）。 */
  @Prop @Watch('handleDraftKeyChange') draftKey: string = '';
  /** 可选固定根高度（vp）；<= 0 时根高度 100% 填满父容器。 */
  @Prop @Watch('handleLayoutInputChange') surfaceHeight: number = 0;

  /** 尺寸预算回调（vp），供 T11/宿主同步键盘与草稿高度。 */
  onSurfaceSize: (size: ImeSurfaceSize) => void = (size: ImeSurfaceSize) => {};

  /** 键盘槽内容（主展示区）；T11 在此注入模式路由后的键盘/面板。 */
  @BuilderParam keyboard: () => void = emptyStableRootSlot;
  /** 草稿槽内容；独立滚动，长草稿不挤压键盘最后一键。 */
  @BuilderParam draft: () => void = emptyStableRootSlot;

  @State private measuredWidth: number = 0;
  @State private measuredHeight: number = 0;
  private draftScroller: Scroller = new Scroller();
  private pendingDraftScrollReset: boolean = false;
  private lastReportedKey: string = '';

  /** 根 padding：安全区只避让一次；applySafeArea=false 时为零。 */
  private rootPadding(): Padding {
    const padding: ImeInsets = this.safePaddingFor(this.measuredWidth, this.measuredHeight);
    return {
      left: padding.left,
      top: padding.top,
      right: padding.right,
      bottom: padding.bottom
    };
  }

  private safePaddingFor(width: number, height: number): ImeInsets {
    if (!this.applySafeArea) {
      return zeroInsets();
    }
    return resolveStableRootPadding(
      width,
      height,
      this.windowWidth,
      this.windowHeight,
      this.originX,
      this.originY,
      this.insets
    );
  }

  /** 按给定外框尺寸计算 T10 预算；重复调用结果稳定。 */
  private surfaceSizeFor(width: number, height: number): ImeSurfaceSize {
    const padding: ImeInsets = this.safePaddingFor(width, height);
    const totalHeight: number = this.surfaceHeight > 0 ? this.surfaceHeight : height;
    const innerHeight: number = Math.max(0, totalHeight - padding.top - padding.bottom);
    const requestedDraft: number = this.draftVisible ? Math.max(0, this.desiredDraftHeight) : 0;
    return resolveStableSurfaceSize(
      this.preferredKeyboardHeight,
      requestedDraft,
      innerHeight,
      this.minimumKeyboardHeight
    );
  }

  private currentSurfaceSize(): ImeSurfaceSize {
    return this.surfaceSizeFor(this.measuredWidth, this.measuredHeight);
  }

  /** 草稿区高度：隐藏/无预算时为 0，始终保留节点。 */
  private draftAreaHeight(): number {
    if (!this.draftVisible) {
      return 0;
    }
    const size: ImeSurfaceSize = this.currentSurfaceSize();
    return Math.max(0, size.draft);
  }

  /** 键盘槽最小高度：守住 resolveSurfaceSize 的 minimumKeyboard 预算。 */
  private keyboardMinHeight(): number {
    return Math.max(0, this.currentSurfaceSize().keyboard);
  }

  private draftAreaVisibility(): Visibility {
    return this.draftVisible && this.draftAreaHeight() > 0 ? Visibility.Visible : Visibility.Hidden;
  }

  private handleLayoutInputChange(): void {
    this.notifySurfaceSizeFor(this.measuredWidth, this.measuredHeight);
  }

  private handleDraftKeyChange(): void {
    this.pendingDraftScrollReset = true;
    this.flushDraftScrollReset();
  }

  /** draftKey 变化才重置滚动；节点尚未布局时延后到首次测量。 */
  private flushDraftScrollReset(): void {
    if (!this.pendingDraftScrollReset || this.measuredWidth <= 0) {
      return;
    }
    this.pendingDraftScrollReset = false;
    this.draftScroller.scrollTo({ xOffset: 0, yOffset: 0, animation: false });
  }

  private notifySurfaceSizeFor(width: number, height: number): void {
    const size: ImeSurfaceSize = this.surfaceSizeFor(width, height);
    const key: string = size.keyboard.toFixed(2) + '|' + size.draft.toFixed(2) + '|' +
      size.total.toFixed(2);
    if (key === this.lastReportedKey) {
      return;
    }
    this.lastReportedKey = key;
    this.onSurfaceSize(size);
  }

  private handleRootAreaChange(width: number, height: number): void {
    const normalizedWidth: number = Number.isFinite(width) ? Math.max(0, width) : 0;
    const normalizedHeight: number = Number.isFinite(height) ? Math.max(0, height) : 0;
    if (this.measuredWidth !== normalizedWidth) {
      this.measuredWidth = normalizedWidth;
    }
    if (this.measuredHeight !== normalizedHeight) {
      this.measuredHeight = normalizedHeight;
    }
    this.notifySurfaceSizeFor(normalizedWidth, normalizedHeight);
    this.flushDraftScrollReset();
  }

  build() {
    Column() {
      // 草稿区独立滚动：长草稿只在本区滚动，键盘保持最小高度预算。
      // 节点始终挂载，仅通过高度 + Visibility 切换（不重建/增删）。
      Scroll(this.draftScroller) {
        Column() {
          this.draft()
        }
        .width('100%')
        .alignItems(HorizontalAlign.Start)
      }
      .width('100%')
      .height(this.draftAreaHeight())
      .visibility(this.draftAreaVisibility())
      .scrollable(ScrollDirection.Vertical)
      .scrollBar(BarState.Auto)
      .edgeEffect(EdgeEffect.None)
      .clip(true)

      // 键盘槽弹性占满剩余高度；根不重建，仅替换槽内展示内容。
      Column() {
        this.keyboard()
      }
      .width('100%')
      .layoutWeight(1)
      .constraintSize({ minHeight: this.keyboardMinHeight() })
      .alignItems(HorizontalAlign.Center)
      .clip(true)
    }
    .width('100%')
    .height(this.surfaceHeight > 0 ? this.surfaceHeight : '100%')
    .padding(this.rootPadding())
    .backgroundColor(this.palette.surface)
    .clip(true)
    .onAreaChange((_oldValue: Area, newValue: Area) => {
      const width: number = Number(newValue.width) || 0;
      const height: number = Number(newValue.height) || 0;
      this.handleRootAreaChange(width, height);
    })
  }
}
