/**
 * ImeGestureModel —— T04 纯手势仲裁模型（鸿蒙输入法）
 *
 * 纯模型文件：无 UI、无框架导入、无计时器；可直接单测。
 * 坐标单位 vp（安卓 dp 1:1）；时间单位 ms。
 *
 * 对齐安卓真源（android-native-main-ui / PR #1513）：
 * - ImeGestureSession.kt：GestureSession（轴锁定 slop + axisDominance 1.5；
 *   begin/move/release/cancel；水平/垂直/上/下方向；非有限坐标使序列失效）；
 * - ImeTouchArbiter.kt：TouchArbiter（全部按键语义唯一 owner；State = PRESSED/SWIPE/
 *   POPUP/CURSOR/DELETE_PREVIEW/DELETE_CLEAR/REPEAT/VOICE/SUPPRESSED；多指互斥压制；
 *   退格左滑预览上限 128 步、上滑清除 -dy > clearEnter 且 > 1.3|dx|；副字符上滑阈值
 *   swipe×(前 35ms 1.18) 且比例 1.4/0.75；tick 无独立提交权，REPEAT 每脉冲至多一次 +
 *   acknowledgeRepeat；取消永远可用；页面切换/失焦取消全部交互，防幽灵点击）；
 * - ImeInteractionPolicy.kt：InteractionPolicy（连发 30–200ms，默认 60，越界取边界）；
 * - ImeFeedbackRecipe.kt：FeedbackRecipe（触觉三档意图增益，时长/幅度有界）；
 * - ImeFractionalMotion：亚像素余量累积，不丢弃小数位移。
 *
 * 交互契约：
 * - 定时器只驱动 tick(at)，无独立提交权；UP/MOVE 与 deadline 同时间戳时 UP/MOVE 优先
 *   （tick 判定 at <= deadline 不触发）；
 * - UP 先从 sessions 移除再派发回调，重入的页面切换/取消不能重复提交终态动作；
 * - DOWN/UP 不双重反馈（每次手势内同类语义事件只反馈一次）；
 * - 取消（cancel）清空全部会话并抑制，不产出任何提交动作。
 */

/** 单指手势轴锁定结果。 */
export enum GestureAxis {
  NONE = 0,
  HORIZONTAL = 1,
  VERTICAL = 2,
}

/** 单指手势释放方向。 */
export enum GestureDirection {
  LEFT = 0,
  RIGHT = 1,
  UP = 2,
  DOWN = 3,
}

/**
 * 纯单指手势仲裁：在触摸 slop 与轴优势（axisDominance）约束下锁定主轴，
 * 释放时仅当仍处于已锁定轴且位移超过阈值才提交方向。
 */
export class GestureSession {
  private readonly touchSlop: number;
  private readonly axisDominance: number;
  private currentAxis: GestureAxis = GestureAxis.NONE;
  private active: boolean = false;
  private startX: number = 0;
  private startY: number = 0;
  private horizontalAllowed: boolean = false;
  private upAllowed: boolean = false;
  private downAllowed: boolean = false;

  constructor(touchSlop: number, axisDominance: number = 1.5) {
    if (!Number.isFinite(touchSlop) || touchSlop < 0) {
      throw new Error('touchSlop must be finite and >= 0');
    }
    if (!Number.isFinite(axisDominance) || axisDominance < 1) {
      throw new Error('axisDominance must be finite and >= 1');
    }
    this.touchSlop = touchSlop;
    this.axisDominance = axisDominance;
  }

  /** 当前已锁定的轴；未锁定为 NONE。 */
  get axis(): GestureAxis {
    return this.currentAxis;
  }

  /** 是否存在进行中的手势序列。 */
  get isActive(): boolean {
    return this.active;
  }

  /** 开始新序列；任何旧状态先取消，非有限起点直接忽略。 */
  begin(x: number, y: number, horizontal: boolean = false, up: boolean = false, down: boolean = false): void {
    this.cancel();
    if (!Number.isFinite(x) || !Number.isFinite(y)) return;
    this.active = true;
    this.startX = x;
    this.startY = y;
    this.horizontalAllowed = horizontal;
    this.upAllowed = up;
    this.downAllowed = down;
  }

  /** 移动并尝试锁定轴；一旦锁定不再改变（禁止水平转关闭/垂直转模式切换）。 */
  move(x: number, y: number, allowDown: boolean = true): GestureAxis {
    if (!this.active) return GestureAxis.NONE;
    if (!Number.isFinite(x) || !Number.isFinite(y)) {
      this.cancel();
      return GestureAxis.NONE;
    }
    if (this.currentAxis !== GestureAxis.NONE) return this.currentAxis;
    const dx: number = x - this.startX;
    const dy: number = y - this.startY;
    if (this.horizontalAllowed &&
      Math.abs(dx) > this.touchSlop &&
      Math.abs(dx) > Math.abs(dy) * this.axisDominance) {
      this.currentAxis = GestureAxis.HORIZONTAL;
    } else if (((dy < 0 && this.upAllowed) || (dy > 0 && this.downAllowed && allowDown)) &&
      Math.abs(dy) > this.touchSlop &&
      Math.abs(dy) > Math.abs(dx) * this.axisDominance) {
      this.currentAxis = GestureAxis.VERTICAL;
    }
    return this.currentAxis;
  }

  /**
   * 释放并提交方向；无论结果如何都会 cancel（一次性提交，重复 release 返回 null）。
   * 阈值非有限或为负时视为无效序列，不提交。
   */
  release(x: number, y: number, horizontalThreshold: number, verticalThreshold: number): GestureDirection | null {
    let result: GestureDirection | null = null;
    if (this.active &&
      Number.isFinite(x) && Number.isFinite(y) &&
      Number.isFinite(horizontalThreshold) && horizontalThreshold >= 0 &&
      Number.isFinite(verticalThreshold) && verticalThreshold >= 0) {
      const dx: number = x - this.startX;
      const dy: number = y - this.startY;
      if (this.currentAxis === GestureAxis.HORIZONTAL && Math.abs(dx) > horizontalThreshold) {
        result = dx < 0 ? GestureDirection.LEFT : GestureDirection.RIGHT;
      } else if (this.currentAxis === GestureAxis.VERTICAL && dy < -verticalThreshold && this.upAllowed) {
        result = GestureDirection.UP;
      } else if (this.currentAxis === GestureAxis.VERTICAL && dy > verticalThreshold && this.downAllowed) {
        result = GestureDirection.DOWN;
      }
    }
    this.cancel();
    return result;
  }

  /** 取消当前序列并清空允许轴；之后重复 release 永远 null。 */
  cancel(): void {
    this.active = false;
    this.currentAxis = GestureAxis.NONE;
    this.horizontalAllowed = false;
    this.upAllowed = false;
    this.downAllowed = false;
  }
}

/** 按键连发节奏策略：持久化值按 [30, 200]ms 收敛，默认 60ms。 */
export class InteractionPolicy {
  static readonly MIN_REPEAT_MS: number = 30;
  static readonly MAX_REPEAT_MS: number = 200;
  static readonly DEFAULT_REPEAT_MS: number = 60;

  readonly repeatIntervalMs: number;

  constructor(repeatIntervalMs: number) {
    const safe: number = Number.isFinite(repeatIntervalMs)
      ? Math.round(repeatIntervalMs)
      : InteractionPolicy.DEFAULT_REPEAT_MS;
    this.repeatIntervalMs = Math.min(
      InteractionPolicy.MAX_REPEAT_MS,
      Math.max(InteractionPolicy.MIN_REPEAT_MS, safe)
    );
  }

  /** 把持久化值收敛到受支持区间 [30, 200]ms；越界按边界值处理。 */
  static fromStoredRepeat(value: number): InteractionPolicy {
    return new InteractionPolicy(value);
  }

  static readonly DEFAULT: InteractionPolicy = new InteractionPolicy(InteractionPolicy.DEFAULT_REPEAT_MS);
}

/** 触觉反馈语义意图（对齐 ImeFeedbackIntent）。 */
export enum FeedbackIntent {
  TAP = 0,
  FUNCTION = 1,
  SELECTION = 2,
  LOCK = 3,
  DANGER = 4,
}

/** 一次有界触觉脉冲（毫秒/幅度）。 */
export class FeedbackPulse {
  readonly duration: number;
  readonly amplitude: number;

  constructor(duration: number, amplitude: number) {
    this.duration = duration;
    this.amplitude = amplitude;
  }
}

/** 用户强度为主增益；所有配方时长/幅度均有界（对齐 ImeFeedbackRecipe）。 */
export class FeedbackRecipe {
  private static clamp(value: number, min: number, max: number): number {
    const safe: number = Number.isFinite(value) ? value : min;
    return Math.min(max, Math.max(min, safe));
  }

  static pulse(intent: FeedbackIntent, duration: number, amplitude: number): FeedbackPulse {
    let gain: number = 1;
    switch (intent) {
      case FeedbackIntent.TAP:
        gain = 0.65;
        break;
      case FeedbackIntent.FUNCTION:
        gain = 0.9;
        break;
      case FeedbackIntent.SELECTION:
        gain = 1.15;
        break;
      case FeedbackIntent.LOCK:
        gain = 1.35;
        break;
      case FeedbackIntent.DANGER:
        gain = 1.55;
        break;
      default:
        gain = 1;
        break;
    }
    const boundedDuration: number = FeedbackRecipe.clamp(duration, 1, 50);
    const boundedAmplitude: number = FeedbackRecipe.clamp(amplitude, 1, 255);
    const outDuration: number = FeedbackRecipe.clamp(Math.trunc(boundedDuration * gain), 1, 65);
    const outAmplitude: number = FeedbackRecipe.clamp(Math.trunc(boundedAmplitude * gain), 1, 255);
    return new FeedbackPulse(outDuration, outAmplitude);
  }
}

/** 亚像素余量累积：消费整数位移，绝不丢弃小数部分。 */
export class FractionalMotion {
  private remainderValue: number = 0;

  get remainder(): number {
    return this.remainderValue;
  }

  consume(delta: number): number {
    if (!Number.isFinite(delta)) return 0;
    this.remainderValue += delta;
    const whole: number = Math.trunc(this.remainderValue);
    this.remainderValue -= whole;
    return whole === 0 ? 0 : whole;
  }

  reset(): void {
    this.remainderValue = 0;
  }
}

/** 按键语义状态。 */
export enum ArbiterState {
  PRESSED = 0,
  SWIPE = 1,
  POPUP = 2,
  CURSOR = 3,
  DELETE_PREVIEW = 4,
  DELETE_CLEAR = 5,
  REPEAT = 6,
  VOICE = 7,
  SUPPRESSED = 8,
}

/** 按键行为类别。 */
export enum ArbiterKind {
  TEXT = 0,
  SPACE = 1,
  DELETE = 2,
  FUNCTION = 3,
}

/** 发给面板/编辑器的动作效果。 */
export enum ArbiterAction {
  PRESS = 0,
  RELEASE = 1,
  TAP = 2,
  SECONDARY = 3,
  POPUP = 4,
  CHOICE = 5,
  CURSOR = 6,
  DELETE_PREVIEW = 7,
  DELETE_FINISH = 8,
  DELETE_CANCEL = 9,
  DELETE_ONE = 10,
  CLEAR_PREVIEW = 11,
  CLEAR = 12,
  VOICE_START = 13,
  VOICE_END = 14,
  FEEDBACK = 15,
}

/** 按键行为描述（对齐 ImeTouchArbiter.Behavior）。 */
export class ArbiterBehavior {
  readonly kind: ArbiterKind;
  readonly secondary: boolean;
  readonly popup: boolean;
  readonly cursor: boolean;
  readonly voice: boolean;
  readonly cancelOnKeyExit: boolean;
  /** 容忍长按前漂移（仅合并的中英语言键等）。 */
  readonly lenientHold: boolean;

  constructor(
    kind: ArbiterKind,
    secondary: boolean = false,
    popup: boolean = false,
    cursor: boolean = false,
    voice: boolean = false,
    cancelOnKeyExit: boolean = false,
    lenientHold: boolean = false
  ) {
    this.kind = kind;
    this.secondary = secondary;
    this.popup = popup;
    this.cursor = cursor;
    this.voice = voice;
    this.cancelOnKeyExit = cancelOnKeyExit;
    this.lenientHold = lenientHold;
  }
}

/** 单次按键交互几何/时序策略（vp 与 ms）。 */
export class ArbiterPolicy {
  readonly slop: number;
  readonly swipe: number;
  readonly cursorEnter: number;
  readonly deleteEnter: number;
  readonly clearEnter: number;
  readonly step: number;
  readonly holdMs: number;
  readonly repeatMs: number;
  readonly swipeDelay: number;

  constructor(
    slop: number,
    swipe: number,
    cursorEnter: number,
    deleteEnter: number,
    clearEnter: number,
    step: number,
    holdMs: number,
    repeatMs: number,
    swipeDelay: number = 0
  ) {
    this.slop = slop;
    this.swipe = swipe;
    this.cursorEnter = cursorEnter;
    this.deleteEnter = deleteEnter;
    this.clearEnter = clearEnter;
    this.step = step;
    this.holdMs = holdMs;
    this.repeatMs = repeatMs;
    this.swipeDelay = swipeDelay;
  }
}

/** 仲裁器输出效果；token 用于拒绝过期定时器的重复/提交。 */
export class ArbiterEffect {
  readonly pointer: number;
  readonly token: number;
  readonly action: ArbiterAction;
  readonly value: number;

  constructor(pointer: number, token: number, action: ArbiterAction, value: number = 0) {
    this.pointer = pointer;
    this.token = token;
    this.action = action;
    this.value = value;
  }
}

/** 单个指针的会话状态快照/可变状态；由 TouchArbiter 独占修改。 */
export class ArbiterSession {
  readonly pointer: number;
  readonly token: number;
  readonly behavior: ArbiterBehavior;
  readonly policy: ArbiterPolicy;
  readonly x: number;
  readonly y: number;
  readonly downAt: number;

  state: ArbiterState = ArbiterState.PRESSED;
  deadline: number;
  lastX: number;
  lastY: number;
  remainder: number = 0;
  swipeActive: boolean = false;
  choice: number = 0;
  steps: number = 0;
  deleteRecalled: boolean = false;
  multi: boolean = false;
  exceededHoldBudget: boolean = false;
  repeatPending: boolean = false;
  repeatOrdinal: number = 0;
  readonly feedback: Set<string> = new Set<string>();

  constructor(
    pointer: number,
    token: number,
    behavior: ArbiterBehavior,
    policy: ArbiterPolicy,
    x: number,
    y: number,
    downAt: number
  ) {
    this.pointer = pointer;
    this.token = token;
    this.behavior = behavior;
    this.policy = policy;
    this.x = x;
    this.y = y;
    this.downAt = downAt;
    this.deadline = downAt + policy.holdMs;
    this.lastX = x;
    this.lastY = y;
  }
}

/**
 * 全部按键语义的唯一 owner：纯、可重放状态机。
 * 定时器只调用 tick(at)，没有独立提交权；所有动作经 emit(Effect) 输出。
 */
export class TouchArbiter {
  private readonly autoAckRepeat: boolean;
  private readonly emit: ((effect: ArbiterEffect) => void) | undefined;
  private readonly sessions: Map<number, ArbiterSession> = new Map<number, ArbiterSession>();
  private serial: number = 0;
  private multiCycle: boolean = false;

  constructor(autoAckRepeat: boolean = true, emit?: (effect: ArbiterEffect) => void) {
    this.autoAckRepeat = autoAckRepeat;
    this.emit = emit;
  }

  get active(): boolean {
    return this.sessions.size > 0;
  }

  session(pointer: number): ArbiterSession | undefined {
    return this.sessions.get(pointer);
  }

  private effect(s: ArbiterSession, action: ArbiterAction, value: number = 0): void {
    if (this.emit !== undefined) {
      this.emit(new ArbiterEffect(s.pointer, s.token, action, value));
    }
  }

  /** 同一次手势内同一语义事件只反馈一次（DOWN 与 UP 不双重反馈）。 */
  private feedback(s: ArbiterSession, event: string): void {
    if (s.feedback.has(event)) return;
    s.feedback.add(event);
    this.effect(s, ArbiterAction.FEEDBACK);
  }

  /** 按键按下：多指/特殊态互斥压制；非命中不产生 PRESS 与反馈。 */
  down(
    pointer: number,
    behavior: ArbiterBehavior,
    policy: ArbiterPolicy,
    x: number,
    y: number,
    at: number,
    hit: boolean = true,
    physicalMulti: boolean = false
  ): void {
    if (this.sessions.has(pointer)) return;
    let exclusive: boolean = false;
    this.sessions.forEach((existing: ArbiterSession) => {
      if (existing.state !== ArbiterState.PRESSED && existing.state !== ArbiterState.SUPPRESSED) {
        exclusive = true;
      }
    });
    if (this.sessions.size > 0 || physicalMulti) {
      this.multiCycle = true;
      this.sessions.forEach((existing: ArbiterSession) => {
        existing.multi = true;
      });
    }
    this.serial += 1;
    const s: ArbiterSession = new ArbiterSession(pointer, this.serial, behavior, policy, x, y, at);
    s.multi = this.multiCycle;
    if (exclusive || !hit) s.state = ArbiterState.SUPPRESSED;
    this.sessions.set(pointer, s);
    if (s.state !== ArbiterState.SUPPRESSED) {
      this.effect(s, ArbiterAction.PRESS);
      this.feedback(s, 'down');
    }
  }

  /**
   * 指针移动：按状态推进语义（删除预览/清除、光标滑动、副字符上滑、弹窗选择、
   * 语音滑动目标行、连发中越界取消）。取消/移出后滑回不会复活。
   */
  move(
    pointer: number,
    x: number,
    y: number,
    at: number,
    inside: boolean = true,
    choice: number = 0,
    sameKey: boolean = true
  ): void {
    const s: ArbiterSession | undefined = this.sessions.get(pointer);
    if (s === undefined) return;
    if (s.state === ArbiterState.SUPPRESSED) return;
    if (s.behavior.cancelOnKeyExit && !sameKey) {
      this.suppress(s);
      return;
    }
    const dx: number = x - s.x;
    const dy: number = y - s.y;
    const p: ArbiterPolicy = s.policy;
    if (!s.behavior.lenientHold && (Math.abs(dx) > p.slop || Math.abs(dy) > p.slop)) {
      s.exceededHoldBudget = true;
    }
    if (!inside && s.state !== ArbiterState.POPUP && s.state !== ArbiterState.VOICE) {
      this.suppress(s);
      return;
    }
    if (s.state === ArbiterState.PRESSED) {
      if (!s.multi) {
        if (s.behavior.kind === ArbiterKind.DELETE && -dy > p.clearEnter && -dy > Math.abs(dx) * 1.3) {
          s.state = ArbiterState.DELETE_CLEAR;
          this.effect(s, ArbiterAction.CLEAR_PREVIEW);
          this.feedback(s, 'clear');
        } else if (s.behavior.kind === ArbiterKind.DELETE && -dx >= p.deleteEnter && -dx > Math.abs(dy) * 1.3) {
          s.state = ArbiterState.DELETE_PREVIEW;
          this.feedback(s, 'delete');
        } else if (s.behavior.cursor && Math.abs(dx) > p.cursorEnter && Math.abs(dx) > Math.abs(dy) * 1.2) {
          s.state = ArbiterState.CURSOR;
          s.lastX = x;
          this.feedback(s, 'cursor');
        } else if (s.behavior.secondary &&
          at - s.downAt >= p.swipeDelay &&
          -dy > p.swipe * (s.behavior.kind === ArbiterKind.TEXT && at - s.downAt < 35 ? 1.18 : 1) &&
          -dy > Math.abs(dx) * (s.behavior.kind === ArbiterKind.TEXT ? 1.4 : 0.75)) {
          s.state = ArbiterState.SWIPE;
          s.swipeActive = true;
          this.feedback(s, 'swipe');
        }
      }
    } else if (s.state === ArbiterState.SWIPE) {
      s.swipeActive = -dy >= p.swipe * 0.55;
    } else if (s.state === ArbiterState.POPUP) {
      if (choice !== s.choice) {
        s.choice = choice;
        this.effect(s, ArbiterAction.CHOICE, choice);
        this.feedback(s, 'choice:' + choice);
      }
    } else if (s.state === ArbiterState.CURSOR) {
      s.remainder += x - s.lastX;
      const step: number = Math.max(p.step, 1);
      const steps: number = Math.trunc(s.remainder / step);
      if (steps !== 0) {
        s.remainder -= steps * step;
        this.effect(s, ArbiterAction.CURSOR, steps);
      }
    } else if (s.state === ArbiterState.REPEAT) {
      if (-dx > p.deleteEnter || -dy > p.clearEnter) this.suppress(s);
    } else if (s.state === ArbiterState.VOICE) {
      this.effect(s, ArbiterAction.CHOICE, -dy > p.clearEnter ? 1 : 0);
    }
    if (s.state === ArbiterState.DELETE_PREVIEW) {
      const recalled: boolean = dy > p.clearEnter;
      let steps: number = 0;
      if (!recalled && -dx >= p.deleteEnter) {
        steps = Math.min(128, 1 + Math.trunc((-dx - p.deleteEnter) / Math.max(p.step, 1)));
      }
      if (recalled && !s.deleteRecalled) {
        this.effect(s, ArbiterAction.DELETE_CANCEL);
      } else if (steps !== s.steps) {
        this.effect(s, ArbiterAction.DELETE_PREVIEW, steps);
      }
      s.steps = steps;
      s.deleteRecalled = recalled;
    }
    s.lastX = x;
    s.lastY = y;
  }

  /**
   * 定时脉冲：deadline 严格早于 or 等于 at 时不触发（同时间戳 UP/MOVE 优先）。
   * REPEAT 每脉冲至多一次；autoAckRepeat=false 时需 acknowledgeRepeat 确认背压。
   */
  tick(at: number): void {
    const snapshot: ArbiterSession[] = [];
    this.sessions.forEach((s: ArbiterSession) => {
      snapshot.push(s);
    });
    for (const s of snapshot) {
      const live: ArbiterSession | undefined = this.sessions.get(s.pointer);
      if (live === undefined || live.token !== s.token) continue;
      if (s.multi && s.state === ArbiterState.PRESSED) continue;
      if (at <= s.deadline) continue;
      if (s.state === ArbiterState.REPEAT) {
        this.emitRepeat(s);
        s.deadline = at + s.policy.repeatMs;
      } else if (s.state === ArbiterState.PRESSED &&
        (!s.exceededHoldBudget || s.behavior.lenientHold)) {
        if (s.behavior.kind === ArbiterKind.DELETE) {
          s.state = ArbiterState.REPEAT;
          this.emitRepeat(s);
        } else if (s.behavior.voice) {
          s.state = ArbiterState.VOICE;
          this.effect(s, ArbiterAction.VOICE_START);
        } else if (s.behavior.popup) {
          s.state = ArbiterState.POPUP;
          this.effect(s, ArbiterAction.POPUP);
          this.feedback(s, 'popup');
        }
        s.deadline = at + s.policy.repeatMs;
      }
    }
  }

  private emitRepeat(s: ArbiterSession): void {
    if (s.repeatPending) return;
    s.repeatPending = true;
    s.repeatOrdinal += 1;
    this.effect(s, ArbiterAction.DELETE_ONE, s.repeatOrdinal);
    if (this.autoAckRepeat) s.repeatPending = false;
  }

  /** 确认一次连发已消费；过期 token/序号的确认被拒绝，不排队突发。 */
  acknowledgeRepeat(pointer: number, token: number, ordinal: number): void {
    const s: ArbiterSession | undefined = this.sessions.get(pointer);
    if (s !== undefined && s.token === token && s.repeatOrdinal === ordinal) {
      s.repeatPending = false;
    }
  }

  /**
   * 指针抬起：先从 sessions 移除再派发终态动作，重入回调不能重复提交。
   * 无效释放仅取消/收尾，不提交 TAP/SECONDARY/CLEAR。
   */
  up(pointer: number, validRelease: boolean = true): void {
    const s: ArbiterSession | undefined = this.sessions.get(pointer);
    if (s === undefined) return;
    this.sessions.delete(pointer);
    if (this.sessions.size === 0) this.multiCycle = false;
    if (s.state === ArbiterState.PRESSED) {
      if (validRelease) this.effect(s, ArbiterAction.TAP);
    } else if (s.state === ArbiterState.SWIPE) {
      if (validRelease && s.swipeActive) this.effect(s, ArbiterAction.SECONDARY);
    } else if (s.state === ArbiterState.POPUP) {
      if (s.choice >= 0) this.effect(s, ArbiterAction.CHOICE, s.choice + 1000);
    } else if (s.state === ArbiterState.DELETE_PREVIEW) {
      if (!validRelease || s.deleteRecalled) {
        this.effect(s, ArbiterAction.DELETE_CANCEL);
      } else {
        this.effect(s, ArbiterAction.DELETE_FINISH, s.steps);
      }
    } else if (s.state === ArbiterState.DELETE_CLEAR) {
      if (validRelease) this.effect(s, ArbiterAction.CLEAR);
    } else if (s.state === ArbiterState.VOICE) {
      this.effect(s, ArbiterAction.VOICE_END);
    }
    this.effect(s, ArbiterAction.RELEASE);
  }

  /** 压制会话并释放其持有的预览/语音租约（绝不提交文本）。 */
  private suppress(s: ArbiterSession): void {
    const previous: ArbiterState = s.state;
    s.state = ArbiterState.SUPPRESSED;
    if (previous === ArbiterState.DELETE_PREVIEW) this.effect(s, ArbiterAction.DELETE_CANCEL);
    if (previous === ArbiterState.VOICE) this.effect(s, ArbiterAction.VOICE_END, 1);
    this.effect(s, ArbiterAction.RELEASE);
  }

  /** 其它区域发起的手写/笔画会话接管面板：停止全部光标拖动（不算点击也不删除）。 */
  suspendCursor(): void {
    const snapshot: ArbiterSession[] = [];
    this.sessions.forEach((s: ArbiterSession) => {
      snapshot.push(s);
    });
    for (const s of snapshot) {
      if (s.state !== ArbiterState.CURSOR) continue;
      s.state = ArbiterState.SUPPRESSED;
      this.effect(s, ArbiterAction.RELEASE);
    }
  }

  /** 取消全部会话（页面切换/失焦/窗口拆卸），防幽灵点击；不产出任何提交动作。 */
  cancel(): void {
    const old: ArbiterSession[] = [];
    this.sessions.forEach((s: ArbiterSession) => {
      old.push(s);
    });
    this.sessions.clear();
    this.multiCycle = false;
    for (const s of old) {
      this.suppress(s);
    }
  }
}
