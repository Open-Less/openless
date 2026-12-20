/**
 * ImeMicButton —— T24 圆形麦克风按钮（HarmonyOS ArkUI）
 *
 * 对齐安卓真源 `ImeVoiceButton.kt`（dp → vp 1:1）：
 * - 圆形按钮：外半径 = min(w, h) / 2 - 5vp；填充 pressed ? palette.pressed :
 *   palette.key；外环宽 3vp、半径 radius - 2vp；环色优先级：
 *   cloudNoteActive → palette.error；
 *   rawModeActive || quickNoteActive || isRecording → palette.accent；
 *   否则 palette.separator。arm 状态变化即时重绘（无需重建节点）。
 * - 绘制分支（Canvas + CanvasRenderingContext2D）：
 *   1) isProcessing → 三点旋转环（120ms 步进、相位 0..2，透明度 255/150/80，
 *      间距 radius * 0.42、点半径 5vp）；reducedMotion 时冻结相位、统一 α≈170；
 *   2) isRecording || sampleCount > 0 → 真实电平波形：21 个环形样本，横向跨度
 *      radius * 1.28，逐条绘制圆头竖线（半高 = clamp(level * radius * 0.52,
 *      1vp, radius * 0.52)）；sampleCount === 0（无有效样本）时不绘制波形；
 *   3) 否则 → 麦克风图标：胶囊 + U 形支架 + 竖杆（全 Path/Arc 绘制）。
 * - 电平契约（AC-06）：`level` 经 T06 `normalizeVoiceLevel` 钳制到 [0, 1]；
 *   仅 `isRecording` 且 `level >= IME_VOICE_SILENCE_THRESHOLD (0.02)` 时推入环形
 *   样本，静音不推进、不产生合成动画；`isRecording` 变为 false 时清空样本并
 *   复位 pressed。
 * - 交互契约：点击触发 `onTap`，长按 500ms 触发 `onLongPress`；isEnabled=false
 *   时忽略全部手势与按下态。长按后残留的点击被单次压制，避免双触发。
 * - 依赖：T01（ImeThemeTokens）、T06（ImeVoiceModel）。
 */

import { ImePalette, resolveImePalette } from './ImeThemeTokens';
import {
  IME_VOICE_SILENCE_THRESHOLD,
  normalizeVoiceLevel
} from './ImeVoiceModel';

/* ------------------------------------------------------------------ */
/* 几何 / 动画常量（安卓 dp → 鸿蒙 vp 1:1）                             */
/* ------------------------------------------------------------------ */

/** 环形真实电平样本数（安卓 `SAMPLE_COUNT = 21`）。 */
export const IME_MIC_SAMPLE_COUNT: number = 21;
/** 语音页默认按钮直径（安卓 ImeVoicePanel voiceButton 150dp）。 */
export const IME_MIC_DEFAULT_SIZE_VP: number = 150;
/** 处理态三点旋转步进（安卓 postInvalidateDelayed 120ms）。 */
export const IME_MIC_PROCESSING_FRAME_MS: number = 120;
/** 长按触发阈值（与 ImeHeader / ImeExpandedOverlay 保持一致）。 */
export const IME_MIC_LONG_PRESS_DURATION_MS: number = 500;

/** 按钮外圈内缩（安卓 dp(5)）。 */
const MIC_OUTER_INSET_VP: number = 5;
/** 描边环相对外半径内缩（安卓 dp(2)）。 */
const MIC_RING_INSET_VP: number = 2;
/** 描边环线宽（安卓 dp(3)）。 */
const MIC_RING_STROKE_VP: number = 3;
/** 处理态圆点半径（安卓 dp(5)）。 */
const MIC_PROCESSING_DOT_RADIUS_VP: number = 5;
/** 处理态圆点间距 / 半径（安卓 0.42f）。 */
const MIC_PROCESSING_DOT_GAP_RATIO: number = 0.42;
/** 波形横向跨度 / 半径（安卓 1.28f）。 */
const MIC_WAVE_SPAN_RATIO: number = 1.28;
/** 波形最大半高 / 半径（安卓 0.52f）。 */
const MIC_WAVE_MAX_HALF_RATIO: number = 0.52;
/** 波形最小半高（安卓 dp(1)）。 */
const MIC_WAVE_MIN_HALF_VP: number = 1;
/** 波形最小线宽（安卓 dp(2)）。 */
const MIC_WAVE_MIN_STROKE_VP: number = 2;
/** 图标整体缩放 / 半径（安卓 0.92f）。 */
const MIC_GLYPH_SCALE_RATIO: number = 0.92;
/** 图标描边宽 / 缩放后尺寸（安卓 0.095f）。 */
const MIC_GLYPH_STROKE_RATIO: number = 0.095;
/** 胶囊半宽 / 缩放后尺寸（安卓 0.155f）。 */
const MIC_GLYPH_CAPSULE_HALF_WIDTH_RATIO: number = 0.155;
/** 胶囊顶 / 缩放后尺寸（安卓 -0.45f）。 */
const MIC_GLYPH_CAPSULE_TOP_RATIO: number = -0.45;
/** 胶囊底 / 缩放后尺寸（安卓 0.09f）。 */
const MIC_GLYPH_CAPSULE_BOTTOM_RATIO: number = 0.09;
/** U 形支架圆心纵向偏移 / 缩放后尺寸（安卓 0.10f）。 */
const MIC_GLYPH_CRADLE_CENTER_OFFSET_RATIO: number = 0.10;
/** U 形支架半径 / 缩放后尺寸（安卓 0.27f）。 */
const MIC_GLYPH_CRADLE_RADIUS_RATIO: number = 0.27;
/** 竖杆顶 / 缩放后尺寸（安卓 0.37f）。 */
const MIC_GLYPH_STEM_TOP_RATIO: number = 0.37;
/** 竖杆底 / 缩放后尺寸（安卓 0.45f）。 */
const MIC_GLYPH_STEM_BOTTOM_RATIO: number = 0.45;
/** 无障碍描述（对齐安卓 contentDescription）。 */
const MIC_ACCESSIBILITY_LABEL: string = '语音输入 / Voice input';

/* ------------------------------------------------------------------ */
/* 纯工具函数                                                          */
/* ------------------------------------------------------------------ */

/**
 * 将 T01 的 0xAARRGGBB 数字色转为 Canvas 可用的 rgba() 字符串。
 * 不使用位运算符：ArkTS 位运算会得到有符号 32 位整数，破坏高 alpha 的颜色。
 * `alphaOverride >= 0` 时覆盖透明度（0..1）。
 */
export function imeMicColorCss(color: number, alphaOverride: number = -1): string {
  const value: number = Number.isFinite(color) ? Math.floor(color) : 0;
  const alphaByte: number = Math.floor(value / 16777216) % 256;
  const red: number = Math.floor(value / 65536) % 256;
  const green: number = Math.floor(value / 256) % 256;
  const blue: number = Math.floor(value) % 256;
  let alpha: number = alphaByte / 255;
  if (alphaOverride >= 0) {
    alpha = Math.min(1, alphaOverride);
  }
  return 'rgba(' + red.toString() + ', ' + green.toString() + ', ' + blue.toString() +
    ', ' + alpha.toFixed(3) + ')';
}

/**
 * 圆环颜色（对齐安卓 `ImeVoiceButton.ringColor()`）：
 * 云笔记 armed 用 error，其余 armed / 录音用 accent，空闲用 separator。
 */
export function resolveImeMicRingColor(
  palette: ImePalette,
  isRecording: boolean,
  rawModeActive: boolean,
  quickNoteActive: boolean,
  cloudNoteActive: boolean
): number {
  if (cloudNoteActive) return palette.error;
  if (rawModeActive || quickNoteActive || isRecording) return palette.accent;
  return palette.separator;
}

/** 构造全零样本缓冲（纯函数，避免依赖 Array.fill）。 */
function createZeroSamples(): number[] {
  const samples: number[] = [];
  for (let i = 0; i < IME_MIC_SAMPLE_COUNT; i++) {
    samples.push(0);
  }
  return samples;
}

/** 合法化按钮直径：非有限或非正数回退到默认 150vp。 */
function resolveMicSize(size: number): number {
  return Number.isFinite(size) && size > 0 ? size : IME_MIC_DEFAULT_SIZE_VP;
}

/* ------------------------------------------------------------------ */
/* 组件                                                                */
/* ------------------------------------------------------------------ */

@Component
export struct ImeMicButton {
  /** 语义调色板（T01）；默认浅色预览自包含。 */
  @Prop @Watch('onVisualChanged') palette: ImePalette = resolveImePalette(false);
  /** 真实采集电平原始值（0..1，越界/非有限值由 T06 归一化钳制）。 */
  @Prop @Watch('onLevelChanged') level: number = 0;
  /** 是否正在录音；置 false 清空波形样本并复位按下态。 */
  @Prop @Watch('onRecordingChanged') isRecording: boolean = false;
  /** 是否正在处理（识别/润色中），优先于波形分支显示三点旋转。 */
  @Prop @Watch('onProcessingChanged') isProcessing: boolean = false;
  /** RAW 模式 armed（环色 = accent）。 */
  @Prop @Watch('onVisualChanged') rawModeActive: boolean = false;
  /** 速记模式 armed（环色 = accent）。 */
  @Prop @Watch('onVisualChanged') quickNoteActive: boolean = false;
  /** 云笔记模式 armed（环色 = error）。 */
  @Prop @Watch('onVisualChanged') cloudNoteActive: boolean = false;
  /** 减少动效门禁：为 true 时冻结处理态旋转，圆点统一半透明。 */
  @Prop @Watch('onReducedMotionChanged') reducedMotion: boolean = false;
  /** 按钮直径（vp，默认 150；对应安卓 voiceButton 150dp）。 */
  @Prop @Watch('onSizeChanged') buttonSize: number = IME_MIC_DEFAULT_SIZE_VP;
  /** 可用性门禁：false 时不响应点击/长按/按下态。 */
  @Prop @Watch('onEnabledChanged') isEnabled: boolean = true;

  /** 点击（TAP）回调。 */
  onTap: () => void = () => {};
  /** 长按回调。 */
  onLongPress: () => void = () => {};

  private context: CanvasRenderingContext2D = new CanvasRenderingContext2D(new RenderingContextSettings(true));
  private samples: number[] = createZeroSamples();
  private sampleCount: number = 0;
  private pressed: boolean = false;
  private suppressTap: boolean = false;
  private canvasReady: boolean = false;
  private canvasWidth: number = IME_MIC_DEFAULT_SIZE_VP;
  private canvasHeight: number = IME_MIC_DEFAULT_SIZE_VP;
  private processingPhase: number = 0;
  private processingTimerId: number = -1;

  /* ---------------------------------------------------------------- */
  /* 生命周期                                                          */
  /* ---------------------------------------------------------------- */

  aboutToAppear(): void {
    this.syncProcessingTimer();
  }

  aboutToDisappear(): void {
    this.stopProcessingTimer();
    this.clearSamples();
    this.pressed = false;
    this.suppressTap = false;
  }

  /* ---------------------------------------------------------------- */
  /* 属性变化（@Watch）                                                */
  /* ---------------------------------------------------------------- */

  private onVisualChanged(): void {
    this.redraw();
  }

  private onSizeChanged(): void {
    this.redraw();
  }

  private onLevelChanged(): void {
    const normalized: number = normalizeVoiceLevel(this.level);
    if (this.isRecording && normalized >= IME_VOICE_SILENCE_THRESHOLD) {
      this.pushSample(normalized);
    }
    this.redraw();
  }

  private onRecordingChanged(): void {
    if (!this.isRecording) {
      this.clearSamples();
      this.pressed = false;
    }
    this.redraw();
  }

  private onProcessingChanged(): void {
    if (!this.isProcessing) {
      this.processingPhase = 0;
    }
    this.syncProcessingTimer();
    this.redraw();
  }

  private onReducedMotionChanged(): void {
    this.syncProcessingTimer();
    this.redraw();
  }

  private onEnabledChanged(): void {
    if (!this.isEnabled) {
      this.pressed = false;
      this.suppressTap = false;
    }
    this.redraw();
  }

  /* ---------------------------------------------------------------- */
  /* 样本环形缓冲                                                      */
  /* ---------------------------------------------------------------- */

  private pushSample(value: number): void {
    for (let i = 0; i < IME_MIC_SAMPLE_COUNT - 1; i++) {
      this.samples[i] = this.samples[i + 1];
    }
    this.samples[IME_MIC_SAMPLE_COUNT - 1] = value;
    if (this.sampleCount < IME_MIC_SAMPLE_COUNT) {
      this.sampleCount++;
    }
  }

  private clearSamples(): void {
    for (let i = 0; i < IME_MIC_SAMPLE_COUNT; i++) {
      this.samples[i] = 0;
    }
    this.sampleCount = 0;
  }

  /* ---------------------------------------------------------------- */
  /* 处理态旋转定时器（受 reducedMotion 门禁）                          */
  /* ---------------------------------------------------------------- */

  private syncProcessingTimer(): void {
    if (!this.isProcessing || this.reducedMotion) {
      this.stopProcessingTimer();
      return;
    }
    if (this.processingTimerId !== -1) return;
    this.processingTimerId = setInterval(() => {
      this.processingPhase = (this.processingPhase + 1) % 3;
      this.redraw();
    }, IME_MIC_PROCESSING_FRAME_MS);
  }

  private stopProcessingTimer(): void {
    if (this.processingTimerId === -1) return;
    clearInterval(this.processingTimerId);
    this.processingTimerId = -1;
  }

  /* ---------------------------------------------------------------- */
  /* 手势处理                                                          */
  /* ---------------------------------------------------------------- */

  private setPressed(value: boolean): void {
    if (this.pressed === value) return;
    this.pressed = value;
    this.redraw();
  }

  private handleTouch(event: TouchEvent): void {
    if (!this.isEnabled) {
      this.setPressed(false);
      return;
    }
    if (event.type === TouchType.Down) {
      this.suppressTap = false;
      this.setPressed(true);
    } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
      this.setPressed(false);
    }
  }

  private handleTap(): void {
    if (!this.isEnabled) return;
    if (this.suppressTap) {
      this.suppressTap = false;
      return;
    }
    this.onTap();
  }

  private handleLongPress(): void {
    if (!this.isEnabled) return;
    this.suppressTap = true;
    this.onLongPress();
  }

  /* ---------------------------------------------------------------- */
  /* 几何辅助                                                          */
  /* ---------------------------------------------------------------- */

  private resolvedSize(): number {
    return resolveMicSize(this.buttonSize);
  }

  private ringColor(): number {
    return resolveImeMicRingColor(
      this.palette,
      this.isRecording,
      this.rawModeActive,
      this.quickNoteActive,
      this.cloudNoteActive
    );
  }

  /* ---------------------------------------------------------------- */
  /* Canvas 绘制                                                       */
  /* ---------------------------------------------------------------- */

  private redraw(): void {
    if (!this.canvasReady) return;
    const width: number = this.canvasWidth;
    const height: number = this.canvasHeight;
    if (!(width > 0) || !(height > 0)) return;

    const ctx: CanvasRenderingContext2D = this.context;
    const cx: number = width / 2;
    const cy: number = height / 2;
    const radius: number = Math.min(width, height) / 2 - MIC_OUTER_INSET_VP;

    ctx.clearRect(0, 0, width, height);
    if (radius <= 0) return;

    // 圆形底：按下态用 pressed 填充，其余用 key。
    ctx.beginPath();
    ctx.arc(cx, cy, radius, 0, Math.PI * 2);
    ctx.fillStyle = imeMicColorCss(this.pressed ? this.palette.pressed : this.palette.key);
    ctx.fill();

    // 状态环：3vp 描边，半径内缩 2vp。
    ctx.beginPath();
    ctx.arc(cx, cy, Math.max(0, radius - MIC_RING_INSET_VP), 0, Math.PI * 2);
    ctx.strokeStyle = imeMicColorCss(this.ringColor());
    ctx.lineWidth = MIC_RING_STROKE_VP;
    ctx.stroke();

    if (this.isProcessing) {
      this.drawProcessing(cx, cy, radius);
    } else if (this.isRecording || this.sampleCount > 0) {
      this.drawWaveform(cx, cy, radius);
    } else {
      this.drawMicrophone(cx, cy, radius);
    }
  }

  /** 麦克风图标：胶囊 + U 形支架 + 竖杆（对应安卓 ImeIcons.microphone）。 */
  private drawMicrophone(cx: number, cy: number, radius: number): void {
    const s: number = radius * MIC_GLYPH_SCALE_RATIO;
    if (s <= 0) return;
    const ctx: CanvasRenderingContext2D = this.context;
    const glyphColor: string = imeMicColorCss(this.palette.text);

    // 胶囊：上下半圆 + 两条直边组成的竖直药丸。
    const halfWidth: number = s * MIC_GLYPH_CAPSULE_HALF_WIDTH_RATIO;
    const capsuleTop: number = cy + s * MIC_GLYPH_CAPSULE_TOP_RATIO;
    const capsuleBottom: number = cy + s * MIC_GLYPH_CAPSULE_BOTTOM_RATIO;
    const topCenterY: number = capsuleTop + halfWidth;
    const bottomCenterY: number = capsuleBottom - halfWidth;
    ctx.fillStyle = glyphColor;
    ctx.beginPath();
    ctx.arc(cx, topCenterY, halfWidth, Math.PI, 0, false);
    ctx.lineTo(cx + halfWidth, bottomCenterY);
    ctx.arc(cx, bottomCenterY, halfWidth, 0, Math.PI, false);
    ctx.closePath();
    ctx.fill();

    // U 形支架与竖杆：圆头描边。
    ctx.strokeStyle = glyphColor;
    ctx.lineWidth = s * MIC_GLYPH_STROKE_RATIO;
    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';
    ctx.beginPath();
    ctx.arc(
      cx,
      cy + s * MIC_GLYPH_CRADLE_CENTER_OFFSET_RATIO,
      s * MIC_GLYPH_CRADLE_RADIUS_RATIO,
      0,
      Math.PI,
      false
    );
    ctx.stroke();
    ctx.beginPath();
    ctx.moveTo(cx, cy + s * MIC_GLYPH_STEM_TOP_RATIO);
    ctx.lineTo(cx, cy + s * MIC_GLYPH_STEM_BOTTOM_RATIO);
    ctx.stroke();
  }

  /** 真实电平波形：21 条圆头竖线，按已推入的环形样本绘制。 */
  private drawWaveform(cx: number, cy: number, radius: number): void {
    if (this.sampleCount === 0) return;
    const ctx: CanvasRenderingContext2D = this.context;
    const span: number = radius * MIC_WAVE_SPAN_RATIO;
    const step: number = span / IME_MIC_SAMPLE_COUNT;
    const startX: number = cx - span / 2 + step / 2;
    const maxHalf: number = radius * MIC_WAVE_MAX_HALF_RATIO;
    const minHalf: number = Math.min(MIC_WAVE_MIN_HALF_VP, maxHalf);
    const strokeWidth: number = Math.max(step * 0.5, MIC_WAVE_MIN_STROKE_VP);

    ctx.strokeStyle = imeMicColorCss(this.palette.accent);
    ctx.lineWidth = strokeWidth;
    ctx.lineCap = 'round';

    for (let index = 0; index < IME_MIC_SAMPLE_COUNT; index++) {
      let half: number = this.samples[index] * maxHalf;
      if (half < minHalf) half = minHalf;
      if (half > maxHalf) half = maxHalf;
      const x: number = startX + step * index;
      ctx.beginPath();
      ctx.moveTo(x, cy - half);
      ctx.lineTo(x, cy + half);
      ctx.stroke();
    }
  }

  /** 处理态三点：非 reducedMotion 时按相位 255/150/80 旋转，否则静态 170。 */
  private drawProcessing(cx: number, cy: number, radius: number): void {
    const ctx: CanvasRenderingContext2D = this.context;
    const gap: number = radius * MIC_PROCESSING_DOT_GAP_RATIO;
    for (let index = 0; index < 3; index++) {
      let alpha: number = 170 / 255;
      if (!this.reducedMotion) {
        const distance: number = (this.processingPhase - index + 3) % 3;
        if (distance === 0) {
          alpha = 1;
        } else if (distance === 1) {
          alpha = 150 / 255;
        } else {
          alpha = 80 / 255;
        }
      }
      ctx.beginPath();
      ctx.arc(cx + (index - 1) * gap, cy, MIC_PROCESSING_DOT_RADIUS_VP, 0, Math.PI * 2);
      ctx.fillStyle = imeMicColorCss(this.palette.accent, alpha);
      ctx.fill();
    }
  }

  /* ---------------------------------------------------------------- */
  /* 视图                                                              */
  /* ---------------------------------------------------------------- */

  build() {
    Canvas(this.context)
      .width(this.resolvedSize())
      .height(this.resolvedSize())
      .enabled(this.isEnabled)
      .focusable(true)
      .accessibilityText(MIC_ACCESSIBILITY_LABEL)
      .onReady(() => {
        this.canvasReady = true;
        this.redraw();
      })
      .onAreaChange((_oldValue: Area, newValue: Area) => {
        const width: number = Number(newValue.width) || 0;
        const height: number = Number(newValue.height) || 0;
        if (width > 0) this.canvasWidth = width;
        if (height > 0) this.canvasHeight = height;
        this.redraw();
      })
      .onClick(() => {
        this.handleTap();
      })
      .onTouch((event: TouchEvent) => {
        this.handleTouch(event);
      })
      .gesture(
        LongPressGesture({
          repeat: false,
          fingers: 1,
          duration: IME_MIC_LONG_PRESS_DURATION_MS
        })
          .onAction((_event: GestureEvent) => {
            this.handleLongPress();
          })
      )
  }
}
