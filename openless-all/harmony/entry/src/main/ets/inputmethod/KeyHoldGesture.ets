// 纯按键按住状态策略（无 ArkUI 导入、无计时器），供键盘键的长按/滑动取消使用。
//
// 设计依据（SDK 26.0.0.821 component/gesture.d.ts、common.d.ts）：
// - LongPressGesture onActionEnd 在"所有参与手指抬起"时触发（@since 7），不校验抬起位置；
// - onActionCancel 仅在收到 TouchCancel 时触发（@since 7）；
// - 本页使用 LongPressGesture 的基础 fingers/repeat/duration 重载（@since 7），默认 duration=500ms、
//   repeat 间隔即 duration；本策略不改变这两个节奏，只补"实际键范围内滑出即取消"的应用边界；
// - TouchEvent.touches/changedTouches/TouchObject.id/x/y 均为 @since 7，x/y 为相对响应组件 vp。
//
// 安全约束：
// - 真实键宽高由 Panel 的 onAreaChange 注入（setBounds），几何未知时 fail-safe：
//   不按猜测的 hitbox 取消，仍保留无 touch 的可访问性点击；
// - Move 出界后 permanent cancelled，移回不复活；
// - 结束状态保留到下次 Down，用于拦截长按后补发的 click/tap；
// - release/cancel 只允许真正持有 hold voice 的 keyId 发出，其它键（如 split 的另一半空格）
//   结束时不触碰当前语音会话；
// - 系统/多指 Cancel 只结束本键按住的 hold，不取消 voicePanel 按钮发起的会话。

class KeyPress {
  pointerId: number = -1;
  width: number = 0;
  height: number = 0;
  hasBounds: boolean = false;
  active: boolean = false;
  cancelled: boolean = false;
  longPressed: boolean = false;
  finished: boolean = false;
  tapConsumed: boolean = false;
  ownsVoice: boolean = false;
}

export class KeyHoldGesture {
  private presses: Map<string, KeyPress> = new Map();
  // onAreaChange 实测的键宽高（vp），与按压状态分开保存，避免误把测量当成一次 Down。
  private widths: Map<string, number> = new Map();
  private heights: Map<string, number> = new Map();
  private context: string = '';
  private voiceOwner: string = '';

  /** 上下文（editor/layout/lang/安全模式等）变化时使旧 hold 失效；返回是否取消了持有的 hold voice。 */
  setContext(context: string): boolean {
    if (context === this.context) return false;
    this.context = context;
    return this.invalidate();
  }

  invalidate(): boolean {
    const ownerHeld = this.voiceOwner.length > 0;
    this.presses.clear();
    this.voiceOwner = '';
    return ownerHeld;
  }

  /**
   * onAreaChange 注入真实键宽高（vp）。非有限值/非正数表示几何未知：
   * 必须删除该键旧缓存，避免布局变化后仍用旧 bounds 判断滑出。
   */
  setBounds(keyId: string, width: number, height: number): void {
    if (!Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0) {
      this.widths.delete(keyId);
      this.heights.delete(keyId);
      return;
    }
    this.widths.set(keyId, width);
    this.heights.set(keyId, height);
  }

  /** Touch Down：只有当前键没有进行中按压时才认第一个触点；多指后续不抢占。 */
  begin(keyId: string, pointerId: number, x: number, y: number): void {
    const existing = this.presses.get(keyId);
    if (existing && existing.active && !existing.finished) return;
    const press = new KeyPress();
    press.pointerId = pointerId;
    press.active = true;
    const width = this.widths.get(keyId);
    const height = this.heights.get(keyId);
    if (width !== undefined && height !== undefined && width > 0 && height > 0) {
      press.width = width;
      press.height = height;
      press.hasBounds = true;
      if (!this.inside(press, x, y)) press.cancelled = true;
    }
    this.presses.set(keyId, press);
  }

  pointerId(keyId: string): number {
    const press = this.presses.get(keyId);
    if (!press || !press.active || press.finished) return -1;
    return press.pointerId;
  }

  isCancelled(keyId: string): boolean {
    const press = this.presses.get(keyId);
    return !!press && press.cancelled;
  }

  /** Touch Move：只处理本键首个触点；出界永久取消；几何未知时不取消（fail-safe）。 */
  move(keyId: string, pointerId: number, x: number, y: number): boolean {
    const press = this.presses.get(keyId);
    if (!press || !press.active || press.finished || press.pointerId !== pointerId) return false;
    if (!press.cancelled && press.hasBounds && !this.inside(press, x, y)) press.cancelled = true;
    return press.cancelled;
  }

  /**
   * 退格 repeat 只接受仍在实际键内的真实按压。
   * 无触点的重复回调不派发；无障碍普通单击由 Panel 的显式 API 路径处理。
   */
  repeatAllowed(keyId: string): boolean {
    const press = this.presses.get(keyId);
    // 无 touch 的迟到 repeat 无法与无障碍操作区分，按 Root 决定不再启用 implicit 分支。
    if (!press) return false;
    if (!press.active || press.finished || press.cancelled) return false;
    // 真实触摸必须先拿到 onAreaChange 实测几何，否则无法判定滑出，直接拒绝。
    if (press.pointerId >= 0 && !press.hasBounds) return false;
    press.longPressed = true;
    return true;
  }

  /** 长按已发生（即使因 BASIC/密码/其它键持有 owner 未启动语音），用于拦掉长按后补发的 tap。 */
  markLongPress(keyId: string): void {
    const press = this.presses.get(keyId);
    if (press && press.active && !press.finished) press.longPressed = true;
  }

  /**
   * 短 tap 是否允许：必须不是长按/滑出/多指取消，并 consume 一次；
   * 同一 press 的 TouchUp + Gesture tap + onClick 重复回调最多只实际执行一次。
   * 无 press 的 generic tap 不派发，避免目标切换后的旧回调写入新输入框。
   */
  tapAllowed(keyId: string): boolean {
    const press = this.presses.get(keyId);
    // 无 touch 的 generic tap 无法区分迟到旧回调；无障碍单击由 Panel 的
    // onAccessibilityActionIntercept 显式路径分发，不再从这里放行。
    if (!press) return false;
    if (press.longPressed || press.cancelled || press.tapConsumed) return false;
    press.tapConsumed = true;
    return true;
  }

  /**
   * 空格长按认领 hold voice：仅当本键有真实 Touch Down、未滑出、且没有其他键持有 owner 时成功。
   * 无 touch 的 longpress 不再创建隐式按压（无障碍单击走 Panel 的显式 intercept 路径）。
   */
  claimHoldVoice(keyId: string): boolean {
    const press = this.presses.get(keyId);
    // 只接受真实 Touch Down 建立的按压；无 touch 的 longpress 不再创建 implicit press。
    if (!press || !press.active || press.finished || press.cancelled) return false;
    if (press.pointerId >= 0 && !press.hasBounds) return false;
    if (this.voiceOwner.length > 0 && this.voiceOwner !== keyId) return false;
    press.longPressed = true;
    press.ownsVoice = true;
    this.voiceOwner = keyId;
    return true;
  }

  /** 立即取消本键当前按压（多指第二指、Move 出界）：只在本键为 owner 时返回 'cancel'。 */
  cancelHeld(keyId: string): string {
    const press = this.presses.get(keyId);
    if (!press || !press.active || press.finished) return 'none';
    press.cancelled = true;
    press.active = false;
    press.finished = true;
    if (press.ownsVoice && this.voiceOwner === keyId) {
      press.ownsVoice = false;
      this.voiceOwner = '';
      return 'cancel';
    }
    return 'none';
  }

  /** Touch Up/Cancel：返回 'release'|'cancel'|'none'，且只在 owner 时返回动作（幂等）。 */
  finishTouch(keyId: string, pointerId: number, cancelled: boolean): string {
    const press = this.presses.get(keyId);
    if (!press || !press.active || press.finished) return 'none';
    if (press.pointerId >= 0 && press.pointerId !== pointerId) return 'none';
    if (cancelled) press.cancelled = true;
    return this.finishPress(keyId, press);
  }

  /** LongPress onActionEnd：与 Touch Up 任意顺序安全（先到者结算，后到者返回 none）。 */
  finishGesture(keyId: string): string {
    const press = this.presses.get(keyId);
    if (!press || !press.active || press.finished) return 'none';
    return this.finishPress(keyId, press);
  }

  /** LongPress onActionCancel（TouchCancel）：只取消本键持有的 hold voice。 */
  cancelGesture(keyId: string): string {
    const press = this.presses.get(keyId);
    if (!press || !press.active || press.finished) return 'none';
    press.cancelled = true;
    press.finished = true;
    if (press.ownsVoice && this.voiceOwner === keyId) {
      press.ownsVoice = false;
      this.voiceOwner = '';
      return 'cancel';
    }
    return 'none';
  }

  private finishPress(keyId: string, press: KeyPress): string {
    press.finished = true;
    press.active = false;
    if (!press.ownsVoice || this.voiceOwner !== keyId) return 'none';
    press.ownsVoice = false;
    this.voiceOwner = '';
    return press.cancelled ? 'cancel' : 'release';
  }

  private inside(press: KeyPress, x: number, y: number): boolean {
    return x >= 0 && y >= 0 && x <= press.width && y <= press.height;
  }
}
