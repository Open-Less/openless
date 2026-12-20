import { inputMethodEngine } from '@kit.IMEKit';
import { BusinessError } from '@kit.BasicServicesKit';

// 宿主编辑区实时预编辑所有者（jpreview，按 jvcheck 核查结论与 SDK d.ts 原注释实现）。
//
// SDK 依据（本机 @ohos.inputMethodEngine.d.ts，SDK 26.0.1.450）：
// - setPreviewTextSync/finishTextPreviewSync 自 since API 12；
//   EditorAttribute.isTextPreviewSupported 自 since 12。
// - Range 原注释：{-1,-1} 替换当前预览区全文；start==end 在指定光标插入；
//   start!=end 替换指定区间；负值（除 -1,-1）报 401；已有预览时 range 不得超出
//   预览区间，无预览时不得超出文本区间。本所有者一律用精确自维护区间，禁止 {-1,-1}。
// - finishTextPreviewSync 原注释 NOTE：有预览文本时调用将把预览显示到屏幕上，
//   即「提交上屏」，绝不是清除/撤销。本所有者只在用户确认路径调用它一次，
//   且调用前消费确认（见 finishWith），失败按 outcome_unknown 处理，禁止补 insertText。
// - 错误码 12800011=宿主不支持预览，12800003=编辑框未聚焦/未绑定/IPC 失败。
// - 全文件无 clearPreviewText、无预览区读回 API：撤销只能靠路径①
//   setPreviewTextSync('', 精确区间) 在 finish 之前清空预览区。
//
// 所有权证明是「尽力而为」而非原生证明（与 jvcheck 结论一致）：API 无预览读回，
// 本所有者用普通文本读回（getForwardSync/getBackwardSync 的文档与光标）维护
// before/after 两种期望形态（宿主 textChange/selectionChange 可能滞后），
// 任一形态不符即视为外部漂移：文档仍匹配期望形态时才允许按精确区间清空，
// 文档已变则放弃撤销、标记 lostOwnership，绝不盲删用户文本、绝不跨编辑器误写。
// 宿主悄悄结束预览而普通文本读回无变化的情形无法感知，这是已知残余风险，
// 只能靠真机验证；开关默认关，不支持/低版本/无法证明时由调用方回退键盘内预览。
export interface VoiceHostSnapshot {
  document: string;
  cursor: number;
  begin: number;
  end: number;
}

export type VoicePreviewFinishResult = 'finished' | 'not_started' | 'unknown';

export class HarmonyVoicePreview {
  private client: inputMethodEngine.InputClient;
  private snapshot: () => VoiceHostSnapshot | undefined;
  private alive: () => boolean;
  private active: boolean;
  private supported: boolean | undefined = undefined;
  private touched: boolean = false;
  private lost: boolean = false;
  private consumed: boolean = false;
  private revision: number = 0;
  private lastText: string = '';
  // 自维护精确区间与双形态期望（before=上一次写入前，after=写入后）。
  private ownedStart: number = -1;
  private beforeDoc: string = '';
  private beforeEnd: number = -1;
  private beforeCursor: number = -1;
  private afterDoc: string = '';
  private afterEnd: number = -1;
  private afterCursor: number = -1;

  constructor(client: inputMethodEngine.InputClient,
    snapshot: () => VoiceHostSnapshot | undefined,
    alive: () => boolean, enabled: boolean) {
    this.client = client;
    this.snapshot = snapshot;
    this.alive = alive;
    const hasSyncApis = typeof client.setPreviewTextSync === 'function' &&
      typeof client.finishTextPreviewSync === 'function';
    this.active = enabled && hasSyncApis;
  }

  isTouched(): boolean { return this.touched; }
  hasLostOwnership(): boolean { return this.lost; }
  isActive(): boolean { return this.active && !this.lost && !this.consumed; }

  // isTextPreviewSupported 门控（since 12）。低版本属性缺失、为 false 或读属性抛错
  // 一律判不支持：调用方据此（apply 返回 false 且从未写入）回退现行键盘路径。
  probeSupported(): boolean {
    if (this.supported !== undefined) return this.supported;
    const ok = this.active && this.alive() && this.probeSupportedInner();
    if (!ok) this.active = false;
    this.supported = ok;
    return ok;
  }

  private probeSupportedInner(): boolean {
    try {
      return this.client.getEditorAttributeSync().isTextPreviewSupported === true;
    } catch (_) {
      return false; // 含 12800003 等一切失败： fail-closed 回退。
    }
  }

  private errorCode(error: Object | null): number {
    if (error instanceof Error) return (error as BusinessError).code || 0;
    return 0;
  }

  private safe(text: string): boolean {
    for (const c of Array.from(text)) {
      const code = c.codePointAt(0);
      if (code === undefined || (code >= 0xD800 && code <= 0xDFFF) ||
        (code < 32 && code !== 9 && code !== 10) || (code >= 127 && code <= 159)) return false;
    }
    return true;
  }

  private lowAt(doc: string, index: number): boolean {
    return index > 0 && index < doc.length &&
      doc.charCodeAt(index) >= 0xDC00 && doc.charCodeAt(index) <= 0xDFFF;
  }

  // 当前读回是否匹配 before/after 任一期望形态；返回匹配形态的区间终点，-1 为不匹配。
  private matchVariant(snap: VoiceHostSnapshot): number {
    if (snap.document === this.afterDoc && snap.cursor === this.afterCursor) return this.afterEnd;
    if (snap.document === this.beforeDoc && snap.cursor === this.beforeCursor) return this.beforeEnd;
    return -1;
  }

  private markLost(): void {
    this.lost = true;
    this.active = false;
  }

  // 路径①撤销：仅当普通文本读回仍匹配某期望形态（或读回不可用但区间由本所有者
  // 自维护且从未被外部写入触碰过时用 after 区间）才按精确区间清空预览区。
  // 禁止用 finishTextPreviewSync 冒充清除（那会提交）。失败/文档已变 → lost。
  clearPreview(): boolean {
    if (!this.touched) return true;
    if (this.lost || this.consumed) return false;
    // [cfix] The host preview region is always [ownedStart, afterEnd) once
    // touched, regardless of which plain-text readback shape matches. Using
    // beforeEnd here (== ownedStart on the first write) would clear an empty
    // range and leave the preview text behind / insert on the next apply.
    const end = this.afterEnd;
    try {
      const snap = this.snapshot();
      if (snap) {
        // 清空只取决于普通文本是否仍等于期望文档形态（区间内容即我们的预览）；
        // 光标已移走时仍可按精确区间安全清空，文档已变才放弃。
        if (snap.document !== this.afterDoc && snap.document !== this.beforeDoc) { this.markLost(); return false; }
      }
      this.client.setPreviewTextSync('', { start: this.ownedStart, end: end });
    } catch (_) {
      this.markLost();
      return false;
    }
    // [cfix] Cleared plain text is the before-shape document (preview removed);
    // computing it from afterDoc with the API end is identical, kept explicit.
    const clearedDoc = this.beforeDoc.slice(0, this.ownedStart) + this.beforeDoc.slice(this.beforeEnd);
    this.touched = false;
    this.beforeDoc = clearedDoc;
    this.beforeEnd = this.ownedStart;
    this.beforeCursor = this.ownedStart;
    this.afterDoc = clearedDoc;
    this.afterEnd = this.ownedStart;
    this.afterCursor = this.ownedStart;
    this.lastText = '';
    return true;
  }

  // 外部变化（textChange/selectionChange/焦点变化）时的观察：仍匹配期望形态 → ok；
  // 文档匹配但光标已移走 → 路径①清空；文档已变 → 不盲删，标记 lost。
  observeExternal(): boolean {
    if (!this.touched) return true;
    if (this.lost) return false;
    let snap: VoiceHostSnapshot | undefined = undefined;
    try { snap = this.snapshot(); } catch (_) { snap = undefined; }
    if (snap && this.matchVariant(snap) >= 0) return true;
    if (snap && (snap.document === this.afterDoc || snap.document === this.beforeDoc)) {
      return this.clearPreview();
    }
    this.markLost();
    return false;
  }

  // 宿主 textChange/selectionChange 可能先于另一事件到达：仅文档或仅光标匹配
  // 任一期望形态即视为本所有者写入的回声，不触发外部漂移失效（仍由完整形态校验把关后续 apply）。
  matchesDocument(text: string): boolean {
    return this.touched && (text === this.afterDoc || text === this.beforeDoc);
  }
  matchesCursor(begin: number, end: number): boolean {
    return this.touched && begin === end && (begin === this.afterCursor || begin === this.beforeCursor);
  }
  acceptsDocument(text: string, begin: number, end: number): boolean {
    if (!this.touched) return true;
    if (begin !== end) return false;
    return (text === this.afterDoc && begin === this.afterCursor) ||
      (text === this.beforeDoc && begin === this.beforeCursor);
  }

  acceptsSelection(begin: number, end: number): boolean {
    if (!this.touched) return true;
    if (begin !== end) return false;
    if (begin !== this.afterCursor && begin !== this.beforeCursor) return this.observeExternal();
    let snap: VoiceHostSnapshot | undefined = undefined;
    try { snap = this.snapshot(); } catch (_) { snap = undefined; }
    if (!snap) return false;
    return this.matchVariant(snap) >= 0;
  }

  // 录音中 partial 更新（finish=false）。返回 false 表示本所有者已失效：
  // 调用方须据「是否曾写入」决定回退键盘预览或 outcome_unknown，禁止改走 insertText。
  apply(revision: number, text: string): boolean {
    if (!this.isActive() || !this.alive()) { if (this.touched) this.markLost(); this.active = false; return false; }
    if (revision <= this.revision) return this.touched && !this.lost;
    if (text === this.lastText && this.touched) { this.revision = revision; return true; }
    if (!text || text.length > 4096 || !this.safe(text)) {
      // 不安全/超限文本只回退键盘预览；若已写入过预览，先路径①清空再回退。
      if (this.touched) { this.clearPreview(); }
      this.active = false;
      return false;
    }
    if (!this.probeSupported()) {
      if (this.touched) { this.clearPreview(); }
      return false;
    }
    return this.applyInternal(revision, text);
  }

  private applyInternal(revision: number, text: string): boolean {
    let snap: VoiceHostSnapshot | undefined = undefined;
    try { snap = this.snapshot(); } catch (_) { snap = undefined; }
    if (!snap) {
      if (this.touched) this.clearPreview(); else this.active = false;
      return false;
    }
    let baseDoc = '';
    let replaceStart = -1;
    let replaceEnd = -1;
    if (!this.touched) {
      // 首次必须有塌陷光标与可信文档快照；选区非空或光标在代理对低位边界 → 回退。
      if (snap.begin !== snap.end || snap.cursor !== snap.begin ||
        snap.cursor < 0 || snap.cursor > snap.document.length ||
        snap.document.length > 4096 || !this.safe(snap.document) ||
        this.lowAt(snap.document, snap.cursor)) {
        this.active = false;
        return false;
      }
      baseDoc = snap.document;
      replaceStart = snap.cursor;
      replaceEnd = snap.cursor;
    } else {
      const matchedEnd = this.matchVariant(snap);
      if (matchedEnd < 0) {
        // 外部漂移：文档形态已不证明区间仍是我们的预览 → 先尝试路径①（内部再验），
        // 清不干净即 lost；绝不继续写、绝不 insertText 补写。
        this.clearPreview();
        this.active = false;
        return false;
      }
      baseDoc = snap.document;
      replaceStart = this.ownedStart;
      // [cfix] Two ends: matchedEnd slices the plain readback shape, while
      // the API range must cover the whole host preview region
      // [ownedStart, afterEnd). Using beforeEnd (== ownedStart on first
      // write) as the API end inserted instead of replaced, duplicating
      // preview text on lagging readbacks; using afterEnd to slice the
      // before-shape doc would cut real text. Keep docEnd for the target.
      replaceEnd = matchedEnd;
    }
    const target = baseDoc.slice(0, replaceStart) + text + baseDoc.slice(replaceEnd);
    if (target.length > 4096 || !this.safe(target)) {
      if (this.touched) this.clearPreview(); else this.active = false;
      return false;
    }
    try {
      // 精确区间写入，禁止 {-1,-1} 宽范围（超预览区会 401）。
      // [cfix] API end is the preview-region end (afterEnd once touched),
      // not the readback-shape end replaceEnd.
      const apiEnd: number = this.touched ? this.afterEnd : replaceEnd;
      this.client.setPreviewTextSync(text, { start: replaceStart, end: apiEnd });
    } catch (error) {
      const code = this.errorCode(error as Object | null);
      console.info('[OpenLess VoicePreview] setPreviewTextSync failed code=' + code);
      if (this.touched) this.clearPreview(); else this.active = false;
      return false;
    }
    const newEnd = replaceStart + text.length;
    this.ownedStart = replaceStart;
    this.beforeDoc = baseDoc;
    this.beforeEnd = replaceEnd;
    this.beforeCursor = replaceEnd;
    this.afterDoc = target;
    this.afterEnd = newEnd;
    this.afterCursor = newEnd;
    this.lastText = text;
    this.revision = revision;
    this.touched = true;
    return true;
  }

  // 确认路径（唯一 finish 调用点）：先把最终文本以精确区间写入预览，
  // 再 finishTextPreviewSync 一次提交上屏并消费本所有者。
  // - 从未写入预览 → 'not_started'，调用方走原 insertTextSync 一次；
  // - 已写入但最终写入/finish 任一步失败 → 'unknown'，调用方禁止 insertText 补写
  //   （防双写）、禁止按猜测区间删已提交区，走 outcome_unknown；
  // - finish 成功 → 'finished'，调用方禁止再 insertText。
  finishWith(finalText: string): VoicePreviewFinishResult {
    if (this.consumed) return 'unknown';
    if (this.lost) return 'unknown';
    if (!this.touched) return 'not_started';
    if (!this.alive() || !this.probeSupported()) { this.markLost(); return 'unknown'; }
    if (!finalText || finalText.length > 4096 || !this.safe(finalText)) { this.markLost(); return 'unknown'; }
    if (finalText !== this.lastText) {
      if (!this.applyInternal(this.revision + 1, finalText)) {
        if (this.lost) return 'unknown';
        // applyInternal 已路径①清空旧预览并回退为键盘路径：此时可安全走 insertText。
        // 但该结论只在 clearPreview 成功（touched=false 且非 lost）时成立。
        return this.touched || this.lost ? 'unknown' : 'not_started';
      }
    }
    this.consumed = true; // 分发前消费：finish 抛错也绝不重试、绝不补写。
    try {
      this.client.finishTextPreviewSync();
    } catch (error) {
      const code = this.errorCode(error as Object | null);
      console.info('[OpenLess VoicePreview] finishTextPreviewSync failed code=' + code);
      this.markLost();
      return 'unknown';
    }
    this.touched = false;
    this.active = false;
    return 'finished';
  }
}
