import { IME_CLIPBOARD_EPOCH_KEY, IME_CLIPBOARD_HISTORY_KEY, imeGroupDir, openImePreferences } from '../../common/ImeSharing';
import { fileIo } from '@kit.CoreFileKit';
import { KEYBOARD_SURFACE_IDS, KEYBOARD_SURFACE_LABELS, normalizeKeyboardSurface } from '../../inputmethod/ImeKeyboardMode';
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
import { SettingsSection } from './SettingsSection';
import { ImeMetrics } from '../ime/ImeMetrics';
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
  @State private heightVp: number = 300;
  @State private heightPreview: number = 300;
  // Font task: live key-font-size preview state (20/22/24/26). Seeded from
  // the persisted value on load; a sheet tap animates + saves, reverting
  // to the persisted value if the flush fails (save() leaves values alone).
  @State private fontPreview: number = 22;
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
      const height = Number(await layout.get('height', 300));
      const raw = await store.get('actorPro', '{}');
      const config = JSON.parse(typeof raw === 'string' ? raw : '{}') as LiveProConfig;
      if (!config || typeof config !== 'object' || Array.isArray(config)) throw new Error('invalid IME config');
      if (config.snippets && !ImePhraseCatalog.validate(config.snippets)) throw new Error('invalid phrase catalog');
      if (!this.alive || epoch !== this.epoch) return;
      this.heightVp = Number.isFinite(height) ? Math.max(220, Math.min(420, height)) : 300;
      this.heightPreview = this.heightVp;
      const scaleRaw = Number(values.get('scale'));
      this.floatScale = Number.isFinite(scaleRaw) ? Math.max(0.8, Math.min(1.2, scaleRaw)) : 1;
      const fw = Number(values.get('float_width'));
      const fh = Number(values.get('float_height'));
      this.floatSummary = fw >= 240 && fh >= 220
        ? Math.round(fw) + ' × ' + Math.round(fh) + ' vp'
        : Math.round(400 * this.floatScale) + ' × ' + Math.round(304 * this.floatScale) + ' vp（按缩放）';
      this.store = store; this.layout = layout; this.config = config; this.values = values;
      const persistedFont: number = this.num('key_font_size', 22);
      this.fontPreview = [20, 22, 24, 26].includes(persistedFont) ? persistedFont : 22;
      this.actorEnabled = values.get('actorEnabled') === true; this.ready = true;
      this.status = '修改会自动保存，键盘重新加载时生效。';
      const files = this.context().resourceManager.getRawFileListSync('rime');
      this.model = files.includes('wanxiang-lts-zh-hans.gram') ? '已随包安装 · 离线可用' : '未安装 · 按需构建资产';
    } catch (_) { if (this.alive && epoch === this.epoch) { this.ready = false; this.failed = true; this.status = '无法加载输入法设置，请重试。'; } }
  }
  private flag(key: string, fallback: boolean = false): boolean { return this.values.has(key) ? this.values.get(key) === true : fallback; }
  private num(key: string, fallback: number): number { const value = this.values.get(key); return typeof value === 'number' ? value : fallback; }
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
  private async saveFuzzyGroup(groupId: string, enabled: boolean): Promise<boolean> {
    if (!this.ready || this.busy || !this.store) return false;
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
  private async save(key: string, value: preferences.ValueType): Promise<boolean> {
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
      if (key === 'pinyin_fuzzy_groups') this.status = '已保存 · 键盘重新加载时生效。';
      if (key === 'actorPro' && typeof value === 'string') this.config = JSON.parse(value) as LiveProConfig;
      this.failed = false;
      // inkWidth/inkColor are rendered by ImeInk and inkFade is consumed by
      // its handwriting canvas, so none of them are save-only any more.
      const reserved = ['actorPro', 'actorLearning', 'actorCalibration', 'letterGestureMode', 'autoSpaceDigits',
        'autoSpaceLetters', 'doubleSpace'].includes(key);
      // A fuzzy-group save lands actorPro second (mask sync); the main
      // Rime patch is already persisted via pinyin_fuzzy_groups, so the
      // honest status is the reload-effective one, not the experiment one.
      const fuzzySynced = key === 'actorPro' && typeof this.values.get('pinyin_fuzzy_groups') === 'string';
      this.status = reserved && !fuzzySynced ? '仅保存配置 · 当前版本未提供事务执行能力。' : '已保存 · 键盘重新加载时生效。';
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
    else if (flag === 't9') next.t9 = value;
    else if (flag === 'ai_panel') next.ai_panel = value;
    else if (flag === 'translation') next.translation = value;
    else if (flag === 'translation_cloud') next.translation_cloud = value;
    else if (flag === 'emoji') next.emoji = value;
    else if (flag === 'templates') next.templates = value;
    else if (flag === 'snippet_prefix') next.snippet_prefix = value;
    else return Promise.resolve(false);
    return this.save('actorPro', JSON.stringify(next));
  }
  private open(key: string, title: string, options: string[]): void {
    if (!this.ready || this.busy) return;
    this.choice = key; this.title = title; this.options = options; this.sheet = true;
  }
  private selected(): number {
    if (this.choice === 'scheme') return SCHEMES.indexOf(this.config.scheme || 'full');
    if (this.choice === 'mode') return ['standard', 'split', 'floating', 'onehand'].indexOf(String(this.values.get('mode') || 'standard'));
    if (this.choice === 'keyboard_surface') return KEYBOARD_SURFACE_IDS.indexOf(normalizeKeyboardSurface(String(this.values.get('keyboard_surface') || 'pinyin26')));
    if (this.choice === 'letterGestureMode') return ['NormalTap', 'Glide', 'OverlayHandwriting', 'SwipeCursor'].indexOf(String(this.values.get('letterGestureMode') || 'NormalTap'));
    if (this.choice === 'holdDelay') return [250, 350, 500, 650, 800].indexOf(this.num('holdDelay', 350));
    if (this.choice === 'swipeDistance') return [18, 26, 36, 48, 64].indexOf(this.num('swipeDistance', 26));
    if (this.choice === 'inkWidth') return [1, 3, 5, 8].indexOf(this.num('inkWidth', 3));
    if (this.choice === 'key_font_size') return [20, 22, 24, 26].indexOf(this.num('key_font_size', 22));
    if (this.choice === 'candidateSize') return this.num('candidateSize', 1);
    if (this.choice === 'inkColor') return this.num('inkColor', 0);
    if (this.choice === 'mainInputMode') return this.values.get('mainInputMode') === 'voice' ? 1 : 0;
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
    else if (this.choice === 'keyboard_surface') this.save(this.choice, KEYBOARD_SURFACE_IDS[index]);
    else if (this.choice === 'holdDelay') this.save(this.choice, [250, 350, 500, 650, 800][index]);
    else if (this.choice === 'swipeDistance') this.save(this.choice, [18, 26, 36, 48, 64][index]);
    else if (this.choice === 'key_font_size') this.setKeyFontSize([20, 22, 24, 26][index]);
    else if (this.choice === 'inkWidth') this.save(this.choice, [1, 3, 5, 8][index]);
    else if (this.choice === 'candidateSize' || this.choice === 'inkColor') this.save(this.choice, index);
    else if (this.choice === 'mainInputMode') this.save(this.choice, index === 0 ? 'text' : 'voice');
    else if (this.choice === 'key_haptic_level') this.save(this.choice, ['light', 'medium', 'strong'][index]);
  }
  // Font preview glyph size: 13.2vp at the 22 baseline (the old code
  // multiplied size*0.6*scale, double-counting the stop). Clamped to the
  // estimated preview cap height (heightPreview*0.54/4 rows ≈ cap), minus
  // padding, so 特大 never overflows a short preview keyboard.
  private previewLetterSize(): number {
    const capH: number = Math.max(20, this.heightPreview * 0.54 / 4);
    const want: number = 13.2 * ImeMetrics.keyFontScale(this.fontPreview);
    return Math.max(9, Math.round(Math.min(want, capH * 0.62) * 10) / 10);
  }
  private previewFontAnim(): AnimateParam {
    return { duration: AppStorage.get<boolean>('reduceMotion') ? 0 : 180, curve: Curve.EaseOut };
  }
  private async setKeyFontSize(size: number): Promise<void> {
    const previous: number = this.fontPreview;
    this.fontPreview = size;
    if (!await this.save('key_font_size', size)) this.fontPreview = previous;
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
    next.snippets = rows; this.sheet = false; this.save('actorPro', JSON.stringify(next));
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
        HarmonyContactNames.save(context, names);
      }
      if (this.alive && epoch === this.epoch) this.status = remove ? '已删除联系人整个本地来源组' : '已导入本机姓名；不含号码/邮箱，不上传云端。';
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
            if (this.choice === 'key_font_size') {
              // Font task: live sample row — taps above/below re-render this
              // letter at the preview size before the sheet closes.
              Row({ space: 4 }) {
                ForEach(['Q', 'W', 'E', 'R'], (letter: string) => {
                  Text(letter).fontSize(this.previewLetterSize()).fontWeight(500).fontColor(Palette.text1()).textAlign(TextAlign.Center).animation(this.previewFontAnim())
                    .layoutWeight(1).height(44).backgroundColor(Palette.card()).borderRadius(5)
                    .border({ width: '1px', color: Palette.surfaceEdge() })
                }, (letter: string) => letter)
              }.width('100%')
              Text(`按键字号 ${this.fontPreview} · 保存后键盘重载生效`).fontSize(12).fontColor(Palette.text2()).width('100%')
            }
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
  private async setHeight(height: number): Promise<void> {
    if (this.busy || !this.ready) return;
    this.heightPreview = height;
    if (await this.save('height', height)) this.heightVp = height;
    else this.heightPreview = this.heightVp;
  }

  @Builder
  private keyboardPreview() {
    SettingsSection({ title: '键盘预览', footer: '高度用于固定键盘，悬浮键盘可在输入法工具栏中单独缩放。' }) {
      Column({ space: 5 }) {
        ForEach(['QWERTYUIOP', 'ASDFGHJKL', 'ZXCVBNM'], (letters: string) => {
          Row({ space: 4 }) {
            ForEach(letters.split(''), (letter: string) => {
              Text(letter).fontSize(this.previewLetterSize()).fontWeight(500).fontColor(Palette.text1()).textAlign(TextAlign.Center).animation(this.previewFontAnim())
                .layoutWeight(1).height('100%').backgroundColor(Palette.card()).borderRadius(5)
                .border({ width: '1px', color: Palette.surfaceEdge() })
            }, (letter: string) => letter)
          }.width(letters.length === 10 ? '100%' : letters.length === 9 ? '90%' : '70%').layoutWeight(1)
        }, (letters: string) => letters)
        Row({ space: 5 }) {
          ForEach(['123', '空格', '换行'], (label: string) => {
            Text(label).fontSize(12).fontColor(Palette.text1()).textAlign(TextAlign.Center)
              .layoutWeight(label === '空格' ? 3 : 1).height('100%').backgroundColor(Palette.card()).borderRadius(5)
          }, (label: string) => label)
        }.width('100%').layoutWeight(1)
      }.width('100%').height(this.heightPreview * 0.54).padding(9).backgroundColor(Palette.control())
        .animation({ duration: AppStorage.get<boolean>('reduceMotion') ? 0 : 120, curve: Curve.EaseOut })
        .accessibilityLevel('no-hide-descendants')
      Column() {
        Row({ space: 10 }) {
          Text('键盘高度').fontSize(16).fontWeight(500).fontColor(Palette.text1()).layoutWeight(1)
          Text(Math.round(this.heightPreview / 3).toString() + '%').fontSize(13).fontColor(Palette.text2())
          if (this.heightPreview !== 300) {
            Button('重置').height(36).backgroundColor(Color.Transparent).fontColor(Palette.accent())
              .onClick(() => this.setHeight(300))
          }
        }.width('100%').height(44)
        Slider({ value: this.heightPreview / 3, min: 90, max: 120, step: 5 })
          .width('100%').selectedColor(Palette.accent()).accessibilityText('键盘高度百分比')
          .onChange((value: number, mode: SliderChangeMode) => {
            if (this.busy || !this.ready) return;
            this.heightPreview = Math.round(value * 3);
            if (mode === SliderChangeMode.End || mode === SliderChangeMode.Click) this.setHeight(this.heightPreview);
          })
      }.width('100%').padding({ left: 16, right: 16, bottom: 10 })
    }
    SettingsSection({ title: '显示与按键反馈' }) {
      RowItem({ title: '按键字号', value: this.num('key_font_size', 22).toString(), showChevron: true,
        onTap: () => this.open('key_font_size', '按键字号', ['小 · 20', '标准 · 22', '大 · 24', '特大 · 26']) })
      ImeSettingSwitch({ label: '按键气泡', checked: this.flag('keyPopup', true), onToggle: (value: boolean) => this.save('keyPopup', value) })
      ImeSettingSwitch({ label: '按键提示音', checked: this.flag('key_sound'), onToggle: (value: boolean) => this.save('key_sound', value) })
    }
  }

  build() {
    Column({ space: 12 }) {
      if (this.ready) { this.controls() }
      Text(this.status).fontSize(13).fontColor(this.failed ? Palette.danger() : Palette.text2()).width('100%')
        .padding({ left: 16, right: 16 })
      if (this.failed) { Button('重新读取设置').onClick(() => { this.load(); }) }
      if (this.group !== 'keyboard' && this.ready) {
        Text('本版本支持 Rime 拼音、布局与按键反馈。实验输入方案、手写、滑行、推荐与学习、自动排版、常用语、AI 和翻译仅保存配置。')
          .fontSize(13).fontColor(Palette.text2()).width('100%').padding({ left: 16, right: 16 })
      }
    }.width('100%')
  }
  @Builder
  private controls() {
    Column({ space: 20 }) {
      if (this.group === 'keyboard') { this.keyboardPreview() }
      if (this.group === 'experimental') {
        SettingsSection({ title: '隐私与安全', footer: '清除仅删除剪贴板历史与拍照缓存等会话临时数据；手动词库、联系人词库、常用语与核心设置保留不变。清除不可撤销，下次复制内容会重新开始记录。' }) {
          RowItem({ title: '清除输入法临时数据', subtitle: '剪贴板历史（含置顶项）与拍照输入缓存', onTap: () => { this.open('clearSessionData', '清除输入法临时数据', []); } })
        }
        SettingsSection({ title: '实验输入与安全', footer: '此总开关只控制实验语音草稿的词级替代等增强能力；五笔、双拼、九键、手写、笔画等键盘模式在普通文本框中可直接使用，无需开启本项。' }) {
          ImeSettingSwitch({ label: '实验灰度总开关', hint: '默认关闭；不绕过 FULL / 密码框 / 写入所有权屏障', checked: this.actorEnabled, onToggle: (value: boolean) => this.save('actorEnabled', value) })
          ImeSettingSwitch({ label: '实验语音草稿', hint: '开启后长按空格录音时面板显示实时未确认预览，松手确认才上屏一次；关闭回退原松手识别方式', checked: this.flag('speechDraftEnabled'), onToggle: (value: boolean) => this.save('speechDraftEnabled', value) })
          ImeSettingSwitch({ label: '宿主编辑区实时预编辑', hint: '仅在宿主支持文本预览时把未确认语音预览写入宿主编辑区，确认后提交一次、取消自动清空；不支持时自动回退键盘内预览；默认关闭', checked: this.flag('speechHostPreviewEnabled'), onToggle: (value: boolean) => this.save('speechHostPreviewEnabled', value) })
          RowItem({ title: '主输入模式', value: this.values.get('mainInputMode') === 'voice' ? '语音' : '文字', showChevron: true, onTap: () => this.open('mainInputMode', '主输入模式', ['文字', '语音']) })
        }
      }
      if (this.group === 'layout') {
        SettingsSection({ title: '键盘布局与形态', footer: '保存后在键盘重新加载时生效；悬浮缩放与位置在键盘内「键盘大小」中拖拽调整。' }) {
          RowItem({ title: '默认键盘面', value: KEYBOARD_SURFACE_LABELS[KEYBOARD_SURFACE_IDS.indexOf(normalizeKeyboardSurface(String(this.values.get('keyboard_surface') || 'pinyin26')))], subtitle: '下次聚焦键盘时打开此面；键盘内切换也会更新此项', showChevron: true, onTap: () => this.open('keyboard_surface', '默认键盘面', KEYBOARD_SURFACE_LABELS) })
          RowItem({ title: '键盘形态', value: ['普通', '拇指分体', '悬浮窗', '单手'][Math.max(0, ['standard', 'split', 'floating', 'onehand'].indexOf(String(this.values.get('mode') || 'standard')))], showChevron: true, onTap: () => this.open('mode', '键盘形态', ['普通', '拇指分体', '悬浮窗', '单手']) })
          ImeSettingSwitch({ label: '单手靠左', hint: '关闭为单手靠右；仅「单手」形态生效', checked: this.flag('actorLeftHand'), onToggle: (value: boolean) => this.save('actorLeftHand', value) })
          RowItem({ title: '悬浮键盘缩放', value: '×' + this.floatScale.toFixed(2) + ' · ' + this.floatSummary, subtitle: '在键盘内拖拽四边或工具栏缩放；此处仅显示与重置' })
          RowItem({ title: '重置悬浮缩放至 ×1.00', onTap: () => this.resetFloat() })
        }
      }
      if (this.group === 'feedback') {
        SettingsSection({ title: '按键反馈与手势' }) {
          RowItem({ title: '主手势模式', value: ['普通点按', '滑行输入', '叠加手写', '滑动光标'][Math.max(0, ['NormalTap', 'Glide', 'OverlayHandwriting', 'SwipeCursor'].indexOf(String(this.values.get('letterGestureMode') || 'NormalTap')))], showChevron: true, onTap: () => this.open('letterGestureMode', '互斥主手势', ['普通点按', '滑行输入', '叠加手写', '滑动光标']) })
          ImeSettingSwitch({ label: '手写识别', checked: this.config.handwriting === true, onToggle: (value: boolean) => this.pro('handwriting', value) })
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
      if (this.group === 'layout') {
        SettingsSection({ title: '候选与手写外观' }) {
          ImeSettingSwitch({ label: '显示数字行', checked: this.flag('numberRowEnabled', true), onToggle: (value: boolean) => this.save('numberRowEnabled', value) })
          ImeSettingSwitch({ label: '拼音显示在候选栏', checked: this.flag('preeditCandidates'), onToggle: (value: boolean) => this.save('preeditCandidates', value) })
          RowItem({ title: '候选字号', value: ['小', '标准', '大'][this.num('candidateSize', 1)], onTap: () => this.open('candidateSize', '候选字号', ['小 · 16', '标准 · 18.5', '大 · 22']) })
          RowItem({ title: '手写笔锋粗细', value: String(this.num('inkWidth', 3)), onTap: () => this.open('inkWidth', '手写笔锋', ['纤细 · 1', '标准 · 3', '粗 · 5', '特粗 · 8']) })
          RowItem({ title: '手写颜色', value: ['蓝', '黑', '红'][this.num('inkColor', 0)], onTap: () => this.open('inkColor', '手写颜色', ['蓝', '黑', '红']) })
          ImeSettingSwitch({ label: '笔迹渐隐', checked: this.flag('inkFade', true), onToggle: (value: boolean) => this.save('inkFade', value) })
        }
      }
      if (this.group === 'schemes') {
        SettingsSection({ title: '方案与本地资产', footer: '实验方案仅保存配置，当前使用 Rime 拼音。' }) {
          RowItem({ title: '中文输入方案', value: SCHEME_NAMES[Math.max(0, SCHEMES.indexOf(this.config.scheme || 'full'))], showChevron: true, onTap: () => this.open('scheme', '输入方案', SCHEME_NAMES) })
          ImeSettingSwitch({ label: '繁体输出', checked: this.config.traditional === true, onToggle: (value: boolean) => this.pro('traditional', value) })
          ImeSettingSwitch({ label: '九宫格 T9', checked: this.config.t9 === true, onToggle: (value: boolean) => this.pro('t9', value) })
          ImeSettingSwitch({ label: '云拼音候选', hint: '开启后将当前拼音发送查询云候选；默认关闭，密码框与基础模式不发送', checked: this.flag('enabled'), onToggle: (value: boolean) => this.save('enabled', value) })
          ImeSettingSwitch({ label: 'Shift 单击锁定大写', hint: '开启后单击 Shift 直接锁定大写，再次单击释放；关闭时大写只保持一个字母', checked: this.flag('shiftLock'), onToggle: (value: boolean) => this.save('shiftLock', value) })
          RowItem({ title: '万象 LTS 模型', value: this.model, subtitle: '可选离线语言模型 · 382 MB，未安装时使用基础词库。' })
          RowItem({ title: '公式计算器', value: '当前版本不可用', subtitle: '输入数字与 + - * / ()，以 = 请求本地结果；选择候选才写入。' })
        }
        SettingsSection({ title: '模糊音', footer: '7 组常用模糊音对齐安卓主路径；开启后在键盘重新加载时生效。实验位掩码同步保存。' }) {
          ForEach(FUZZY_GROUPS, (group: FuzzyGroup) => {
            ImeSettingSwitch({ label: group.labelZh, checked: this.fuzzyGroupChecked(group.id), onToggle: (value: boolean) => this.saveFuzzyGroup(group.id, value) })
          }, (group: FuzzyGroup) => group.id)
        }
      }
      if (this.group === 'assist') {
        SettingsSection({ title: '推荐与学习', footer: '剪贴板来源、联系人来源和云端均保持独立授权；不读取密码框。' }) {
          ImeSettingSwitch({ label: '统一剪贴板推荐', checked: this.config.clipboard === true, onToggle: (value: boolean) => this.pro('clipboard', value) })
          ImeSettingSwitch({ label: '自动推荐剪贴板', hint: '仅已保存的本机历史；不自动读取系统剪贴板', checked: this.config.clipboard_auto === true, onToggle: (value: boolean) => this.pro('clipboard_auto', value) })
          ImeSettingSwitch({ label: '本机候选学习', hint: '存在联系人来源组时停用实验学习', checked: this.flag('actorLearning'), onToggle: (value: boolean) => this.save('actorLearning', value) })
          ImeSettingSwitch({ label: 'Emoji 联想', checked: this.config.emoji === true, onToggle: (value: boolean) => this.pro('emoji', value) })
          ImeSettingSwitch({ label: '日期 / 时间模板', checked: this.config.templates === true, onToggle: (value: boolean) => this.pro('templates', value) })
          ImeSettingSwitch({ label: '常用语前缀匹配', checked: this.config.snippet_prefix === true, onToggle: (value: boolean) => this.pro('snippet_prefix', value) })
          ImeSettingSwitch({ label: '统一 AI 面板', hint: '生成与写入分别确认，不发送字段全文', checked: this.config.ai_panel === true, onToggle: (value: boolean) => this.pro('ai_panel', value) })
          ImeSettingSwitch({ label: '翻译输入', checked: this.config.translation === true, onToggle: (value: boolean) => this.pro('translation', value) })
          ImeSettingSwitch({ label: '翻译使用已配置 LLM', hint: '显式发送源文，失败保留原文', checked: this.config.translation_cloud === true, onToggle: (value: boolean) => this.pro('translation_cloud', value) })
          ImeSettingSwitch({ label: '原文确认触控校准', checked: this.flag('actorCalibration'), onToggle: (value: boolean) => this.save('actorCalibration', value) })
          ImeSettingSwitch({ label: '双空格句号', checked: this.flag('doubleSpace'), onToggle: (value: boolean) => this.save('doubleSpace', value) })
          ImeSettingSwitch({ label: '字母间自动空格', checked: this.flag('autoSpaceLetters'), onToggle: (value: boolean) => this.save('autoSpaceLetters', value) })
          ImeSettingSwitch({ label: '数字间自动空格', checked: this.flag('autoSpaceDigits'), onToggle: (value: boolean) => this.save('autoSpaceDigits', value) })
        }
      }
      if (this.group === 'schemes') {
        SettingsSection({ title: '常用语管理', footer: '仅本机，最多 64 条；触发码唯一，保留事务确认。' }) {
          ForEach(this.config.snippets || [], (row: LiveSnippet) => {
            RowItem({ localize: false, title: row.trigger, subtitle: row.template, value: row.category || '', showChevron: true, onTap: () => this.edit(row) })
          }, (row: LiveSnippet) => row.trigger)
          RowItem({ title: '新增常用语', showChevron: true, onTap: () => this.edit() })
        }
        SettingsSection({ title: '联系人本地词库', footer: '仅显式授权后读取最多 256 个姓名，不读号码/邮箱，不上传；删除整组可撤销本地来源。' }) {
          RowItem({ title: '授权并整组导入姓名', showChevron: true, onTap: () => { this.contacts(false); } })
          RowItem({ title: '删除联系人来源组', onTap: () => { this.open('deleteContacts', '删除联系人来源组', []); } })
        }
      }
      if (this.group === 'experimental') {
        SettingsSection({ title: '跨端连接' }) {
          RowItem({ title: 'LAN 远程麦克风配对', subtitle: '原生 TLS 配对，必须校验对端，不自动连接', showChevron: true, onTap: () => { this.getUIContext().getRouter().pushUrl({ url: 'pages/RemoteMicrophonePage' }).catch(() => notify('配对页面不可用')); } })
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
