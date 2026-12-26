import { IME_CLIPBOARD_EPOCH_KEY, IME_CLIPBOARD_HISTORY_KEY, imeGroupDir, openImePreferences } from '../../common/ImeSharing';
import { fileIo } from '@kit.CoreFileKit';
import { Nav } from '../Nav';
import { common } from '@kit.AbilityKit';
import { preferences } from '@kit.ArkData';
import { LengthMetrics } from '@kit.ArkUI';
import { LiveProConfig, LiveSnippet } from '../../imeactor/ImeLiveController';
import { ImePhraseCatalog } from '../../imeactor/ImePhraseCatalog';
import { HarmonyContactNames } from '../../imeactor/HarmonyContactNames';
import { FUZZY_GROUPS, FuzzyGroup, applyFuzzyGroup, fuzzyGroupsFromMask, normalizeFuzzyMask, parseFuzzyGroups, serializeFuzzyGroups } from '../../inputmethod/ImeFuzzyPinyin';
import { Palette, Radius } from '../../common/Theme';
import { RowItem, notify } from '../Kit';
import { ImeSettingSwitch } from './ImeSettingSwitch';
import { SettingsEntryRow } from './SettingsEntryRow';
import { SettingsSection } from './SettingsSection';
import { I18n } from '../../common/I18n';
import { SettingsActionSheet, SettingsSheetHeader } from './SettingsOverlays';

const SCHEMES: string[] = ['full', 'flypy', 'natural', 'microsoft', 'sogou', 'abc', 'pyjj', 'ziguang', 'wubi86', 'wubi98'];
const SCHEME_NAMES: string[] = ['全拼', '小鹤双拼', '自然码双拼', '微软双拼', '搜狗双拼', '智能 ABC 双拼', '拼音加加双拼', '紫光双拼', '五笔 86', '五笔 98'];
interface ClipboardWireRow { id?: string; text?: string; }
// FUZZY_GROUPS (ImeFuzzyPinyin) is the 7-group main-path model; the old
// per-bit rows are kept only as the experimental-mask sync target.

/** Shared with InputSession, not Core's unrelated desktop preferences.
 * Writes are acknowledged only after flush; an existing editor is never retargeted.
 */
@Component
export struct ImeSettings {
  @Prop group: string = 'schemes';
  @StorageLink('bp') private bp: string = 'md';
  @StorageLink('phoneLayout') private phoneLayout: boolean = true;
  private isWide(): boolean { return !this.phoneLayout && (this.bp === 'lg' || this.bp === 'xl'); }
  @State private config: LiveProConfig = {};
  @State private actorEnabled: boolean = false;
  @State private ready: boolean = false;
  @State private failed: boolean = false;
  @State private busy: boolean = false;
  @State private values: Map<string, preferences.ValueType> = new Map();
  @State @Watch('syncOverlay') private sheet: boolean = false;
  @State overlayOpen: boolean = false;
  private readonly modalOwner: string = Nav.newOverlayOwner('ime-settings');
  @StorageLink('overlayBackRequest') @Watch('closeOverlay') overlayBackRequest: number = 0;
  private syncOverlay(): void {
    this.overlayOpen = this.sheet;
    if (this.sheet) Nav.acquireOverlay(this.modalOwner);
  }
  private closeOverlay(): void { if (!this.busy) this.sheet = false; }
  @State private choice: string = '';
  @State private title: string = '';
  @State private options: string[] = [];
  @State private phraseTrigger: string = '';
  @State private phraseText: string = '';
  @State private phraseCategory: string = '';
  @State private phrasePinned: boolean = false;
  @State private previous: string = '';
  @State private status: string = '加载输入法本机设置…';
  @State private keyFontPreview: number = 22;
  // G1 read-only summaries (spec #1.4/#1.5): floating scale/position are
  // edited in-keyboard (PanelLayout drag/edges); here they are displayed
  // and resettable, never faked as editable sliders.
  @State private floatScale: number = 1;
  @State private floatSummary: string = '—';
  @State private model: string = '检查本机资产…';
  private store?: preferences.Preferences;
  private layout?: preferences.Preferences;
  private epoch: number = 0;
  private alive: boolean = false;
  private context(): common.UIAbilityContext { return this.getUIContext().getHostContext() as common.UIAbilityContext; }
  aboutToAppear(): void { this.alive = true; this.load(); }
  aboutToDisappear(): void { this.alive = false; this.epoch++; this.sheet = false; this.overlayOpen = false; }
  private async load(): Promise<void> {
    const epoch = ++this.epoch;
    this.ready = false;
    this.failed = false;
    this.status = '加载输入法本机设置…';
    try {
      const store = await openImePreferences(this.context(), 'ime_cloud_candidates');
      const layout = await openImePreferences(this.context(), 'ime_panel_layout');
      const all = await store.getAll() as Record<string, preferences.ValueType>;
      const values: Map<string, preferences.ValueType> = new Map();
      Object.keys(all).forEach((key: string) => { values.set(key, all[key]); });
      values.set('mode', await layout.get('mode', 'standard'));
      values.set('scale', await layout.get('scale', 1));
      values.set('float_width', await layout.get('float_width', 0));
      values.set('float_height', await layout.get('float_height', 0));
      values.set('x', await layout.get('x', 0.5));
      values.set('y', await layout.get('y', 0.7));
      const raw = await store.get('actorPro', '{}');
      const config = JSON.parse(typeof raw === 'string' ? raw : '{}') as LiveProConfig;
      if (!config || typeof config !== 'object' || Array.isArray(config)) throw new Error('invalid IME config');
      if (config.snippets && !ImePhraseCatalog.validate(config.snippets)) throw new Error('invalid phrase catalog');
      if (!this.alive || epoch !== this.epoch) return;
      this.keyFontPreview = [20, 22, 24, 26].includes(this.numFrom(values, 'key_font_size', 22))
        ? this.numFrom(values, 'key_font_size', 22) : 22;
      const scaleRaw = Number(values.get('scale'));
      this.floatScale = Number.isFinite(scaleRaw) ? Math.max(0.8, Math.min(1.2, scaleRaw)) : 1;
      const fw = Number(values.get('float_width'));
      const fh = Number(values.get('float_height'));
      this.floatSummary = fw >= 240 && fh >= 220
        ? Math.round(fw) + ' × ' + Math.round(fh) + ' vp'
        : Math.round(400 * this.floatScale) + ' × ' + Math.round(304 * this.floatScale) + ' vp（按缩放）';
      this.store = store; this.layout = layout; this.config = config; this.values = values;
      this.actorEnabled = values.get('actorEnabled') === true; this.ready = true;
      this.status = '修改会自动保存。';
      const files = this.context().resourceManager.getRawFileListSync('rime');
      this.model = files.includes('wanxiang-lts-zh-hans.gram') ? '已随包安装 · 离线可用' : '未安装 · 按需构建资产';
    } catch (_) { if (this.alive && epoch === this.epoch) { this.ready = false; this.failed = true; this.status = '无法加载输入法设置，请重试。'; } }
  }
  private flag(key: string, fallback: boolean = false): boolean { return this.values.has(key) ? this.values.get(key) === true : fallback; }
  private num(key: string, fallback: number): number { const value = this.values.get(key); return typeof value === 'number' ? value : fallback; }
  private numFrom(values: Map<string, preferences.ValueType>, key: string, fallback: number): number {
    const value = values.get(key); return typeof value === 'number' ? value : fallback;
  }
  // Resolve the effective fuzzy group selection: the dedicated
  // `pinyin_fuzzy_groups` key is authoritative when present in the
  // store; otherwise derive from the legacy 10-bit actorPro mask.
  private fuzzyGroups(): string[] {
    const raw = this.values.get('pinyin_fuzzy_groups');
    if (typeof raw === 'string') return parseFuzzyGroups(raw);
    return fuzzyGroupsFromMask(normalizeFuzzyMask(this.config.fuzzy));
  }
  private fuzzyGroupChecked(groupId: string): boolean {
    // Authoritative key present -> read it; legacy-only -> fully-on bits.
    if (typeof this.values.get('pinyin_fuzzy_groups') === 'string') {
      return this.fuzzyGroups().includes(groupId);
    }
    const group = FUZZY_GROUPS.find((row) => row.id === groupId);
    if (!group || group.bits.length === 0) return false;
    const mask = normalizeFuzzyMask(this.config.fuzzy);
    return group.bits.every((bit: number) => (mask & (1 << bit)) !== 0);
  }
  /** Master switch: explicit key wins; legacy installs derive it from the selection. */
  private fuzzyEnabled(): boolean {
    const raw = this.values.get('pinyin_fuzzy_enabled');
    if (typeof raw === 'boolean') return raw;
    return this.fuzzyGroups().length > 0 || normalizeFuzzyMask(this.config.fuzzy) !== 0;
  }
  private fuzzyRetainedGroups(): string[] {
    const raw = this.values.get('pinyin_fuzzy_groups_retained');
    if (typeof raw === 'string') return parseFuzzyGroups(raw);
    return this.fuzzyGroups();
  }
  private fuzzySummary(): string {
    return this.fuzzyEnabled() ? '已开启 · ' + this.fuzzyGroups().length.toString() + ' 组' : '已关闭';
  }
  private async saveFuzzyEnabled(enabled: boolean): Promise<boolean> {
    if (!this.ready || this.busy || !this.store) return false;
    if (enabled) {
      const groups = this.fuzzyGroups().length > 0 ? this.fuzzyGroups() : this.fuzzyRetainedGroups();
      if (groups.length > 0 && this.fuzzyGroups().length === 0) {
        // Keep groups empty until the mask is durable so a retry rebuilds both.
        const next = JSON.parse(JSON.stringify(this.config)) as LiveProConfig;
        let mask = 0;
        groups.forEach((id: string) => { mask = applyFuzzyGroup(mask, id, true); });
        next.fuzzy = mask;
        if (!await this.save('actorPro', JSON.stringify(next))) return false;
        if (!await this.save('pinyin_fuzzy_groups', serializeFuzzyGroups(groups))) return false;
      }
      return this.save('pinyin_fuzzy_enabled', true);
    }
    // Gate the keyboard before clearing either representation. Otherwise an
    // interrupted disable can overwrite the retained selection on retry.
    if (!await this.save('pinyin_fuzzy_groups_retained', serializeFuzzyGroups(this.fuzzyGroups()))) return false;
    if (!await this.save('pinyin_fuzzy_enabled', false)) return false;
    if (!await this.save('pinyin_fuzzy_groups', '')) return false;
    const next = JSON.parse(JSON.stringify(this.config)) as LiveProConfig;
    next.fuzzy = 0;
    return this.save('actorPro', JSON.stringify(next), true);
  }
  private async saveFuzzyGroup(groupId: string, enabled: boolean): Promise<boolean> {
    if (!this.ready || this.busy || !this.store || !this.fuzzyEnabled()) return false;
    const groups = enabled
      ? this.fuzzyGroups().concat(groupId)
      : this.fuzzyGroups().filter((id: string) => id !== groupId);
    const serialized = serializeFuzzyGroups(groups);
    const next = JSON.parse(JSON.stringify(this.config)) as LiveProConfig;
    next.fuzzy = applyFuzzyGroup(normalizeFuzzyMask(next.fuzzy), groupId, enabled);
    // Persist both keys atomically-ish: groups first (authoritative),
    // then the experimental mask. A groups-only failure keeps state.
    if (!await this.save('pinyin_fuzzy_groups', serialized)) return false;
    return this.save('actorPro', JSON.stringify(next));
  }
  private async save(key: string, value: preferences.ValueType, activePro: boolean = false): Promise<boolean> {
    if (!this.ready || this.busy || !this.store || !this.layout) return false;
    this.busy = true; const epoch = this.epoch;
    const target = key === 'mode' || key === 'height' || key === 'scale' || key === 'float_width' ||
      key === 'float_height' || key === 'x' || key === 'y' ? this.layout : this.store;
    try {
      await target.put(key, value);
      if (key === 'height') await target.put('height_customized', value !== 300);
      await target.flush();
      if (!this.alive || epoch !== this.epoch) return false;
      const values = new Map(this.values); values.set(key, value); this.values = values;
      if (key === 'actorEnabled') this.actorEnabled = value === true;
      if (key === 'key_font_size' && typeof value === 'number') this.keyFontPreview = value;
      if (key === 'actorPro' && typeof value === 'string') this.config = JSON.parse(value) as LiveProConfig;
      this.failed = false;
      const reserved = (key === 'actorPro' && !activePro) || ['pinyin_fuzzy_groups', 'pinyin_fuzzy_groups_retained', 'actorLearning',
        'actorCalibration', 'letterGestureMode', 'autoSpaceDigits', 'autoSpaceLetters', 'doubleSpace'].includes(key);
      this.status = reserved ? '偏好已保存，当前默认键盘不使用此设置。' : '已保存 · 键盘重新加载时生效。';
      return true;
    } catch (_) {
      if (this.alive && epoch === this.epoch) {
        this.failed = true; this.ready = false; this.status = '保存失败，未确认生效。请重新读取后再修改。';
      }
      return false;
    }
    finally { if (this.alive && epoch === this.epoch) this.busy = false; }
  }
  private pro(flag: string, value: boolean): Promise<boolean> {
    const next = JSON.parse(JSON.stringify(this.config)) as LiveProConfig;
    if (flag === 'traditional') next.traditional = value;
    else if (flag === 'clipboard') next.clipboard = value;
    else if (flag === 'clipboard_auto') next.clipboard_auto = value;
    else if (flag === 'handwriting') next.handwriting = value;
    else if (flag === 'ai_panel') next.ai_panel = value;
    else if (flag === 'translation') next.translation = value;
    else if (flag === 'translation_cloud') next.translation_cloud = value;
    else if (flag === 'emoji') next.emoji = value;
    else if (flag === 'templates') next.templates = value;
    else if (flag === 'snippet_prefix') next.snippet_prefix = value;
    else return Promise.resolve(false);
    return this.save('actorPro', JSON.stringify(next), ['ai_panel', 'translation', 'translation_cloud'].includes(flag));
  }
  private open(key: string, title: string, options: string[]): void {
    if (!this.ready || this.busy) return;
    this.choice = key; this.title = title; this.options = options; this.sheet = true;
  }
  private selected(): number {
    if (this.choice === 'scheme') return SCHEMES.indexOf(this.config.scheme || 'full');
    if (this.choice === 'mode') return ['standard', 'split', 'floating', 'onehand'].indexOf(String(this.values.get('mode') || 'standard'));
    if (this.choice === 'letterGestureMode') return ['NormalTap', 'Glide', 'OverlayHandwriting', 'SwipeCursor'].indexOf(String(this.values.get('letterGestureMode') || (this.flag('actorGlide') ? 'Glide' : 'NormalTap')));
    if (this.choice === 'holdDelay') return [250, 350, 500, 650, 800].indexOf(this.num('holdDelay', 350));
    if (this.choice === 'swipeDistance') return [18, 26, 36, 48, 64].indexOf(this.num('swipeDistance', 26));
    if (this.choice === 'inkWidth') return [1, 3, 5, 8].indexOf(this.num('inkWidth', 3));
    if (this.choice === 'key_font_size') return [20, 22, 24, 26].indexOf(this.num('key_font_size', 22));
    if (this.choice === 'candidateSize') return this.num('candidateSize', 1);
    if (this.choice === 'inkColor') return this.num('inkColor', 0);
    if (this.choice === 'key_haptic_level') return ['light', 'medium', 'strong'].indexOf(String(this.values.get('key_haptic_level') || 'medium'));
    return -1;
  }
  private choose(index: number): void {
    if (!this.sheet || this.busy || index < 0 || index >= this.options.length) return;
    this.sheet = false;
    if (this.choice === 'scheme') {
      const next = JSON.parse(JSON.stringify(this.config)) as LiveProConfig; next.scheme = SCHEMES[index];
      this.save('actorPro', JSON.stringify(next));
    } else if (this.choice === 'letterGestureMode') this.save(this.choice, ['NormalTap', 'Glide', 'OverlayHandwriting', 'SwipeCursor'][index]);
    else if (this.choice === 'mode') this.save('mode', ['standard', 'split', 'floating', 'onehand'][index]);
    else if (this.choice === 'holdDelay') this.save(this.choice, [250, 350, 500, 650, 800][index]);
    else if (this.choice === 'swipeDistance') this.save(this.choice, [18, 26, 36, 48, 64][index]);
    else if (this.choice === 'key_font_size') this.save(this.choice, [20, 22, 24, 26][index]);
    else if (this.choice === 'inkWidth') this.save(this.choice, [1, 3, 5, 8][index]);
    else if (this.choice === 'candidateSize' || this.choice === 'inkColor') this.save(this.choice, index);
    else if (this.choice === 'key_haptic_level') this.save(this.choice, ['light', 'medium', 'strong'][index]);
  }
  private edit(row?: LiveSnippet): void {
    this.previous = row?.trigger || ''; this.phraseTrigger = row?.trigger || '';
    this.phraseText = row?.template || ''; this.phraseCategory = row?.category || ''; this.phrasePinned = row?.pinned === true;
    this.open('phrase', row ? '编辑常用语' : '新增常用语', []);
  }
  private savePhrase(remove: boolean = false): void {
    const next = JSON.parse(JSON.stringify(this.config)) as LiveProConfig;
    const rows = (next.snippets || []).filter((row: LiveSnippet) => row.trigger !== this.previous);
    if (!remove) rows.push({ trigger: this.phraseTrigger, template: this.phraseText, category: this.phraseCategory, pinned: this.phrasePinned });
    if (!ImePhraseCatalog.validate(rows)) { notify('触发码须为 1–24 位小写字母/数字/下划线，内容不可为空、重复或超限'); return; }
    next.snippets = rows; this.sheet = false; this.save('actorPro', JSON.stringify(next), true);
  }
  private async contacts(remove: boolean): Promise<void> {
    if (this.busy) return;
    this.busy = true; const epoch = this.epoch;
    try {
      const context = this.context();
      if (remove) HarmonyContactNames.clear(context);
      else {
        const names = await HarmonyContactNames.queryNames(context);
        if (!this.alive || epoch !== this.epoch || !HarmonyContactNames.permitted(context)) return;
        if (!names.length) { this.status = '未选择有效姓名，原联系人词库未更改。'; return; }
        HarmonyContactNames.save(context, names);
        this.status = '已导入 ' + names.length + ' 个本机姓名；不含号码/邮箱，不上传云端。';
      }
      if (remove && this.alive && epoch === this.epoch) this.status = '已删除联系人整个本地来源组';
    } catch (_) { if (this.alive && epoch === this.epoch) this.status = '联系人操作失败，未确认更改'; }
    finally { if (this.alive && epoch === this.epoch) this.busy = false; }
  }
  @Builder
  private editor() {
    if (this.choice === 'deletePhrase' || this.choice === 'deleteContacts' || this.choice === 'clearSessionData') {
      SettingsActionSheet({ title: this.choice === 'deletePhrase' ? '删除此常用语' : (this.choice === 'deleteContacts' ? '删除联系人来源组' : '清除输入法临时数据'),
        message: this.choice === 'clearSessionData'
          ? '将删除本机剪贴板历史（含置顶项）与拍照输入缓存，无法撤销。手动词库、联系人词库、常用语与核心设置不会删除。'
          : '仅删除本机数据，无法撤销。', busy: this.busy, label: this.choice === 'clearSessionData' ? '清除' : '删除',
        onConfirm: () => {
          if (this.choice === 'deletePhrase') this.savePhrase(true);
          else if (this.choice === 'deleteContacts') { this.sheet = false; this.contacts(true); }
          else { this.sheet = false; this.clearSessionData(); }
        }, onCancel: () => { this.sheet = false; } })
    } else {
    Column({ space: 12 }) {
      SettingsSheetHeader({ title: I18n.t(this.title), onClose: () => { this.sheet = false; } })
      Scroll() {
        Column({ space: 8 }) {
          if (this.choice === 'phrase') {
            TextInput({ text: this.phraseTrigger, placeholder: '触发码，如 hello' }).maxLength(24).onChange((value: string) => { this.phraseTrigger = value; })
            TextInput({ text: this.phraseCategory, placeholder: '分类' }).maxLength(32).onChange((value: string) => { this.phraseCategory = value; })
            TextArea({ text: this.phraseText, placeholder: '常用语；支持 {date} / {time}' }).height(160).maxLength(512).onChange((value: string) => { this.phraseText = value; })
            ImeSettingSwitch({ label: '置顶常用语', checked: this.phrasePinned,
              onToggle: async (value: boolean) => { this.phrasePinned = value; return true; } })
            RowItem({ title: '保存常用语', onTap: () => { this.savePhrase(); } })
            if (this.previous) { RowItem({ title: '删除此常用语', onTap: () => { this.open('deletePhrase', '删除此常用语', []); } }) }
          } else {
            ForEach(this.options, (label: string, index: number) => {
              RowItem({ title: label, value: index === this.selected() ? '✓' : '', valueAccent: true,
                onTap: () => { this.choose(index); } })
            }, (label: string) => label)
          }
        }.width('100%')
      }.layoutWeight(1).width('100%')
    }.padding(16).width('100%').height('100%').backgroundColor(Palette.bgElevated())
    }
  }
  /** G6: 清除会话临时数据 — 真实清理，仅限白名单，绝不触碰词库/设置。
   * 实际删除：(1) 剪贴板历史键 `clipboard_history`（含置顶项，用户明确确认）
   * + 递增 `clipboard_history_epoch` 墓碑代次，防输入法进程凭旧内存缓存复活；
   * (2) 拍照输入缓存图 `<groupDir>/ime-photo.jpg`（不存在视为已清）。
   * 绝不删除：手动/学习词库（ImeVocabulary 文件）、联系人来源组、常用语、
   * actorPro 与全部核心设置键、Rime 用户词典（rime-user 目录）——均不在白名单内。
   * 完成后状态行给出条数+是否含拍照缓存的明确提示；仅菜单项不算完成。 */
  private async clearSessionData(): Promise<void> {
    if (!this.ready || this.busy || !this.store) return;
    this.busy = true;
    const epoch = this.epoch;
    try {
      const store = this.store;
      const before = await store.get(IME_CLIPBOARD_HISTORY_KEY, '[]');
      const wire = typeof before === 'string' ? before : '[]';
      let clipCount = 0;
      try {
        const parsed = JSON.parse(wire) as ClipboardWireRow[];
        if (Array.isArray(parsed)) clipCount = parsed.length;
      } catch (_) { clipCount = 0; }
      const epochRaw = await store.get(IME_CLIPBOARD_EPOCH_KEY, 0);
      const prevEpoch = typeof epochRaw === 'number' && Number.isFinite(epochRaw) && epochRaw >= 0 ? Math.floor(epochRaw) : 0;
      // Tombstone first, then the payload: a concurrent IME-process write
      // racing between the two is caught by its epoch guard on save and
      // discarded instead of resurrecting cleared rows.
      await store.put(IME_CLIPBOARD_EPOCH_KEY, prevEpoch + 1);
      await store.flush();
      await store.delete(IME_CLIPBOARD_HISTORY_KEY);
      await store.flush();
      const verify = await store.get(IME_CLIPBOARD_HISTORY_KEY, '');
      if (typeof verify === 'string' && verify.length > 0) throw new Error('clipboard verify failed');
      let photoCleared = false;
      try {
        const dir = await imeGroupDir(this.context());
        const base = dir.endsWith('/') ? dir : dir + '/';
        try { fileIo.unlinkSync(base + 'ime-photo.jpg'); photoCleared = true; }
        catch (_) { try { fileIo.statSync(base + 'ime-photo.jpg'); } catch (__) { photoCleared = true; } }
      } catch (_) { photoCleared = false; }
      if (!this.alive || epoch !== this.epoch) return;
      const values = new Map(this.values);
      values.delete(IME_CLIPBOARD_HISTORY_KEY);
      values.set(IME_CLIPBOARD_EPOCH_KEY, prevEpoch + 1);
      this.values = values;
      this.failed = false;
      this.status = '已清除输入法临时数据：剪贴板历史 ' + clipCount + ' 条' +
        (photoCleared ? '、拍照缓存已删除。' : '（拍照缓存清理未确认，请重试）。') +
        '手动词库、常用语与核心设置未受影响。';
    } catch (_) {
      if (this.alive && epoch === this.epoch) {
        this.failed = true; this.ready = false;
        this.status = '清除临时数据未确认完成，请重新读取后重试；词库与设置未被删除。';
      }
    } finally { if (this.alive && epoch === this.epoch) this.busy = false; }
  }
  private async resetFloat(): Promise<void> {
    if (this.busy || !this.ready) return;
    this.busy = true; const epoch = this.epoch;
    try {
      if (!this.layout) return;
      await this.layout.put('scale', 1);
      await this.layout.put('float_width', 0);
      await this.layout.put('float_height', 0);
      await this.layout.flush();
      if (!this.alive || epoch !== this.epoch) return;
      const values = new Map(this.values);
      values.set('scale', 1); values.set('float_width', 0); values.set('float_height', 0);
      this.values = values;
      this.floatScale = 1;
      this.floatSummary = '400 × 304 vp（按缩放）';
      this.failed = false;
      this.status = '已保存 · 键盘重新加载时生效。';
    } catch (_) {
      if (this.alive && epoch === this.epoch) {
        this.failed = true; this.ready = false; this.status = '保存失败，未确认生效。请重新读取后再修改。';
      }
    } finally { if (this.alive && epoch === this.epoch) this.busy = false; }
  }
  private async setKeyFontSize(size: number): Promise<void> {
    this.keyFontPreview = size;
    if (!await this.save('key_font_size', size)) this.keyFontPreview = this.num('key_font_size', 22);
  }

  @Builder
  private keyboardSize() {
    SettingsSection({ title: '按键字号', footer: '拖动调整，保存后键盘重新加载时生效。' }) {
      Column() {
        Row({ space: 10 }) {
          Text('按键字号').fontSize(16).fontWeight(500).fontColor(Palette.text1()).layoutWeight(1)
          Text(this.keyFontPreview.toString() + ' vp').fontSize(13).fontColor(Palette.text2())
        }.width('100%').height(44)
        Slider({ value: this.keyFontPreview, min: 20, max: 26, step: 2 })
          .width('100%').selectedColor(Palette.accent()).accessibilityText('按键字号')
          .onChange((value: number, mode: SliderChangeMode) => {
            if (this.busy || !this.ready) return;
            const size = Math.max(20, Math.min(26, Math.round(value / 2) * 2));
            this.keyFontPreview = size;
            if (mode === SliderChangeMode.End || mode === SliderChangeMode.Click) this.setKeyFontSize(size);
          })
      }.width('100%').padding({ left: 16, right: 16, bottom: 10 })
    }
  }

  build() {
    Column({ space: 12 }) {
      if (this.ready) { this.controls() }
      Text(this.status).fontSize(13).fontColor(this.failed ? Palette.danger() : Palette.text2()).width('100%')
        .padding({ left: 16, right: 16 })
      if (this.failed) { Button('重新读取设置').onClick(() => { this.load(); }) }
    }.width('100%')
  }
  @Builder
  private controls() {
    Column({ space: 20 }) {
      if (this.group === 'experimental') {
        SettingsSection({ title: '隐私与安全', footer: '清除仅删除剪贴板历史与拍照缓存等会话临时数据；手动词库、联系人词库、常用语与核心设置保留不变。清除不可撤销，下次复制内容会重新开始记录。' }) {
          RowItem({ title: '清除输入法临时数据', subtitle: '剪贴板历史（含置顶项）与拍照输入缓存', onTap: () => { this.open('clearSessionData', '清除输入法临时数据', []); } })
        }
        SettingsSection({ title: '实验功能', footer: '使用语音草稿需同时开启以下两项。密码输入框中不可用。' }) {
          ImeSettingSwitch({ label: '允许实验功能', hint: '默认关闭，需允许完整访问', checked: this.actorEnabled, onToggle: (value: boolean) => this.save('actorEnabled', value) })
          ImeSettingSwitch({ label: '实验语音草稿', hint: '词级替代仅修改本次识别草稿', checked: this.flag('speechDraftEnabled'), onToggle: (value: boolean) => this.save('speechDraftEnabled', value) })
        }
      }
      if (this.group === 'layout') {
        this.keyboardSize()
        SettingsSection({ title: '键盘布局' }) {
          ImeSettingSwitch({ label: '单手靠左', hint: '关闭为单手靠右；在键盘内切换单手形态后生效', checked: this.flag('actorLeftHand'), onToggle: (value: boolean) => this.save('actorLeftHand', value) })
        }
      }
      if (this.group === 'feedback') {
        SettingsSection({ title: '按键反馈与手势' }) {
          ImeSettingSwitch({ label: '上滑输入副符号', checked: this.flag('swipe_symbols', true), onToggle: (value: boolean) => this.save('swipe_symbols', value) })
          RowItem({ title: '长按延迟', value: this.num('holdDelay', 350) + ' ms', onTap: () => this.open('holdDelay', '长按延迟', ['250 ms', '350 ms', '500 ms', '650 ms', '800 ms']) })
          RowItem({ title: '上滑距离', value: this.num('swipeDistance', 26) + ' vp', onTap: () => this.open('swipeDistance', '上滑触发距离', ['18 vp', '26 vp', '36 vp', '48 vp', '64 vp']) })
        }
        SettingsSection({ title: '显示与反馈' }) {
          ImeSettingSwitch({ label: '按键气泡', checked: this.flag('keyPopup', true), onToggle: (value: boolean) => this.save('keyPopup', value) })
          ImeSettingSwitch({ label: '按键提示音', checked: this.flag('key_sound'), onToggle: (value: boolean) => this.save('key_sound', value) })
          ImeSettingSwitch({ label: '副符号预览', checked: this.flag('secondaryPreview', true), onToggle: (value: boolean) => this.save('secondaryPreview', value) })
          ImeSettingSwitch({ label: '按键震动', hint: '轻量短震；安全模式非 FULL 时不触发', checked: this.flag('key_haptic_enabled', true), onToggle: (value: boolean) => this.save('key_haptic_enabled', value) })
          RowItem({ title: '震动强度', value: ['轻', '中', '强'][Math.max(0, ['light', 'medium', 'strong'].indexOf(String(this.values.get('key_haptic_level') || 'medium')))], showChevron: true, onTap: () => this.open('key_haptic_level', '震动强度', ['轻', '中', '强']) })
        }
      }
      if (this.group === 'feedback') {
        SettingsSection({ title: '字母区手势（仅保存）', footer: '当前键盘不支持滑行输入、叠加手写和滑动光标。独立手写键盘不受此设置影响。' }) {
          RowItem({ title: '字母区手势', value: ['普通点按', '滑行输入', '叠加手写', '滑动光标'][Math.max(0, ['NormalTap', 'Glide', 'OverlayHandwriting', 'SwipeCursor'].indexOf(String(this.values.get('letterGestureMode') || (this.flag('actorGlide') ? 'Glide' : 'NormalTap'))))], showChevron: true, onTap: () => this.open('letterGestureMode', '字母区手势', ['普通点按', '滑行输入', '叠加手写', '滑动光标']) })
          ImeSettingSwitch({ label: '叠加手写识别', checked: this.config.handwriting === true, onToggle: (value: boolean) => this.pro('handwriting', value) })
        }
      }
      if (this.group === 'layout') {
        SettingsSection({ title: '候选与手写外观' }) {
          ImeSettingSwitch({ label: '显示数字行', checked: this.flag('numberRowEnabled', true), onToggle: (value: boolean) => this.save('numberRowEnabled', value) })
          ImeSettingSwitch({ label: '拼音显示在候选栏', hint: '开启：拼音与候选同行；关闭：拼音浮在候选栏上方；展开候选或横向空间不足时仍在上方', checked: this.flag('preeditCandidates'), onToggle: (value: boolean) => this.save('preeditCandidates', value) })
          ImeSettingSwitch({ label: '医学词优先', hint: '开启：非首位医学候选提升到首位之后（首位不变）；关闭：保持原排序。医学词始终可召回', checked: this.flag('medicalPriority'), onToggle: (value: boolean) => this.save('medicalPriority', value) })
          RowItem({ title: '候选字号', value: ['小', '标准', '大'][this.num('candidateSize', 1)], onTap: () => this.open('candidateSize', '候选字号', ['小 · 16', '标准 · 18.5', '大 · 22']) })
          RowItem({ title: '手写笔锋粗细', value: String(this.num('inkWidth', 3)), onTap: () => this.open('inkWidth', '手写笔锋', ['纤细 · 1', '标准 · 3', '粗 · 5', '特粗 · 8']) })
          RowItem({ title: '手写颜色', value: ['蓝', '黑', '红'][this.num('inkColor', 0)], onTap: () => this.open('inkColor', '手写颜色', ['蓝', '黑', '红']) })
          ImeSettingSwitch({ label: '笔迹渐隐', checked: this.flag('inkFade', true), onToggle: (value: boolean) => this.save('inkFade', value) })
        }
      }
      if (this.group === 'schemes') {
        SettingsSection({ title: '方案与输入', footer: '可在键盘上切换输入方式。下次打开时使用键盘内上次选择的键盘面。' }) {
          ImeSettingSwitch({ label: '云拼音候选', hint: '开启后将当前拼音发送查询云候选；默认关闭，密码框与基础模式不发送', checked: this.flag('enabled'), onToggle: (value: boolean) => this.save('enabled', value) })
          ImeSettingSwitch({ label: 'Shift 单击锁定大写', hint: '开启后单击 Shift 直接锁定大写，再次单击释放；关闭时大写只保持一个字母', checked: this.flag('shiftLock'), onToggle: (value: boolean) => this.save('shiftLock', value) })
          RowItem({ title: '万象 LTS 模型', value: this.model, subtitle: '可选离线语言模型 · 382 MB，未安装时使用基础词库。' })
        }
        SettingsSection({ title: '备用方案偏好', footer: '仅保存偏好，不会切换当前键盘。默认全拼不使用这些设置。' }) {
          RowItem({ title: '中文输入方案', value: SCHEME_NAMES[Math.max(0, SCHEMES.indexOf(this.config.scheme || 'full'))], showChevron: true, onTap: () => this.open('scheme', '输入方案', SCHEME_NAMES) })
          ImeSettingSwitch({ label: '繁体输出', checked: this.config.traditional === true, onToggle: (value: boolean) => this.pro('traditional', value) })
        }

      }
      if (this.group === 'fuzzy') {
        SettingsSection({ title: '模糊拼音', footer: '关闭时保留已选分项，重新开启后恢复生效。仅兼容的 Rime 方案使用，默认全拼不生效。' }) {
          ImeSettingSwitch({ label: '模糊拼音', hint: '开启后按下方分项匹配近似拼音', checked: this.fuzzyEnabled(), onToggle: (value: boolean) => this.saveFuzzyEnabled(value) })
        }
        SettingsSection({ title: '分项', footer: '可多选。总开关关闭时分项保持原选择，重新开启后恢复生效。' }) {
          ForEach(FUZZY_GROUPS, (group: FuzzyGroup) => {
            ImeSettingSwitch({ label: group.labelZh, checked: this.fuzzyGroupChecked(group.id), disabled: !this.fuzzyEnabled(), onToggle: (value: boolean) => this.saveFuzzyGroup(group.id, value) })
          }, (group: FuzzyGroup) => group.id)
        }
      }
      if (this.group === 'assist') {
        SettingsSection({ title: '模糊拼音' }) {
          SettingsEntryRow({
            title: '模糊拼音', subtitle: '总开关与各音组分项', symbol: 'sparkles', color: '#FF9500',
            value: this.fuzzySummary(), showDivider: false,
            onTap: () => Nav.go('settings-keyboard-fuzzy')
          }).id('settings-entry-settings-keyboard-fuzzy')
        }
        SettingsSection({ title: '润色与翻译', footer: '从键盘工具栏手动发起，需允许完整访问。' }) {
          ImeSettingSwitch({ label: 'AI 润色', hint: '生成与写入分别确认，不发送字段全文', checked: this.config.ai_panel !== false, onToggle: (value: boolean) => this.pro('ai_panel', value) })
          ImeSettingSwitch({ label: '翻译输入', checked: this.config.translation !== false, onToggle: (value: boolean) => this.pro('translation', value) })
          ImeSettingSwitch({ label: '使用大模型翻译', hint: '显式发送源文，失败保留原文', checked: this.config.translation_cloud === true, onToggle: (value: boolean) => this.pro('translation_cloud', value) })
        }
        SettingsSection({ title: '推荐与学习（仅保存）', footer: '当前键盘不使用这些偏好，不会自动读取剪贴板。' }) {
          ImeSettingSwitch({ label: '统一剪贴板推荐', checked: this.config.clipboard === true, onToggle: (value: boolean) => this.pro('clipboard', value) })
          ImeSettingSwitch({ label: '自动推荐剪贴板', hint: '仅已保存的本机历史；不自动读取系统剪贴板', checked: this.config.clipboard_auto === true, onToggle: (value: boolean) => this.pro('clipboard_auto', value) })
          ImeSettingSwitch({ label: '本机候选学习', hint: '存在联系人来源组时停用实验学习', checked: this.flag('actorLearning'), onToggle: (value: boolean) => this.save('actorLearning', value) })
          ImeSettingSwitch({ label: 'Emoji 联想', checked: this.config.emoji === true, onToggle: (value: boolean) => this.pro('emoji', value) })
          ImeSettingSwitch({ label: '日期 / 时间模板', checked: this.config.templates === true, onToggle: (value: boolean) => this.pro('templates', value) })
          ImeSettingSwitch({ label: '常用语前缀匹配', checked: this.config.snippet_prefix === true, onToggle: (value: boolean) => this.pro('snippet_prefix', value) })
          ImeSettingSwitch({ label: '原文确认触控校准', checked: this.flag('actorCalibration'), onToggle: (value: boolean) => this.save('actorCalibration', value) })
        }
        SettingsSection({ title: '自动排版（仅保存）', footer: '默认关闭。当前键盘不会自动插入空格或句号。' }) {
          ImeSettingSwitch({ label: '双空格句号', checked: this.flag('doubleSpace'), onToggle: (value: boolean) => this.save('doubleSpace', value) })
          ImeSettingSwitch({ label: '字母间自动空格', checked: this.flag('autoSpaceLetters'), onToggle: (value: boolean) => this.save('autoSpaceLetters', value) })
          ImeSettingSwitch({ label: '数字间自动空格', checked: this.flag('autoSpaceDigits'), onToggle: (value: boolean) => this.save('autoSpaceDigits', value) })
        }
      }
      if (this.group === 'schemes') {
        SettingsSection({ title: '常用语管理', footer: '仅保存在本机，最多 64 条。可从键盘剪贴板手动选择。' }) {
          ForEach(ImePhraseCatalog.filter(this.config.snippets || [], ''), (row: LiveSnippet) => {
            RowItem({ localize: false, title: (row.pinned ? '↑  ' : '') + row.trigger, subtitle: row.template, value: row.category || '', showChevron: true, onTap: () => this.edit(row) })
          }, (row: LiveSnippet) => JSON.stringify([row.trigger, row.template, row.category, row.pinned]))
          RowItem({ title: '新增常用语', showChevron: true, onTap: () => this.edit() })
        }
        SettingsSection({ title: '联系人本地词库', footer: '仅导入所选姓名，最多 256 个，整组替换原词库。取消或无有效姓名时保留原词库。不保存号码或邮箱，不上传。' }) {
          RowItem({ title: '授权并整组导入姓名', showChevron: true, onTap: () => { this.contacts(false); } })
          RowItem({ title: '删除联系人来源组', onTap: () => { this.open('deleteContacts', '删除联系人来源组', []); } })
        }
      }
      if (this.group === 'experimental') {
        SettingsSection({ title: '跨端连接' }) {
          RowItem({ title: '输入到电脑', subtitle: '扫码配对、管理电脑或使用远程麦克风', showChevron: true, onTap: () => { this.getUIContext().getRouter().pushUrl({ url: 'pages/RemoteMicrophonePage' }).catch(() => notify('配对页面不可用')); } })
        }
      }
    }.width('100%').enabled(this.ready && !this.busy)
      .bindSheet($$this.sheet, this.editor(), {
        preferType: this.isWide() ? SheetType.CENTER : SheetType.BOTTOM, width: this.isWide() ? 480 : '100%',
        height: this.choice.startsWith('delete') ? 240 : '75%', showClose: false, dragBar: false,
        onWillDismiss: (action: DismissSheetAction) => { if (!this.busy) action.dismiss(); },
        radius: LengthMetrics.vp(Radius.settingsSheet),
        backgroundColor: this.choice.startsWith('delete') ? Color.Transparent : Palette.bgElevated(), maskColor: Palette.scrim(),
        onDisappear: () => { this.sheet = false; Nav.releaseOverlay(this.modalOwner); }
      })
  }
}
