import { VocabPreset } from '../../data/Api';
import { ImeVocabulary, LocalVocabulary, LocalPack, LocalWord, optionalPackList, installOptionalPack, enableOptionalPack } from '../../data/ImeVocabulary';
import { OptionalPackInfo, OPTIONAL_PACKS, OPTIONAL_PACK_GROUPS, optionalPackCatalogCount, optionalPackCatalogTotal, optionalPackCategory } from '../../data/ImeOptionalPacks';
import { fileIo as fs, picker } from '@kit.CoreFileKit';
import { UpstreamVocabFetcher, MAX_UPSTREAM_WORDS } from '../../data/UpstreamVocabFetcher';
import { UpstreamVocabSource } from '../../data/BuiltinPresets';
import { imeVocabularyDir } from '../../common/ImeSharing';
import { maybeSyncContactsVocabulary } from '../../inputmethod/ContactsVocabSync';
import { Motion, Palette, Space, Type } from '../../common/Theme';
import { Group, InputField, PrimaryButton, Tag, TextButton, notify } from '../Kit';
import { symbolOf } from '../Icons';
import { common } from '@kit.AbilityKit';

interface OptMeta { id: string; name: string; category: string; catalogCount: number; }

// Fixed 16 optional OPENLESS1 categories. The registry of record is
// OPTIONAL_PACKS in data/ImeOptionalPacks.ets (id / name / category /
// built-in available count); this page only derives display metadata
// from it. Install/enable state always comes from the backend via
// optionalPackList() and is keyed by the namespaced pack id, so the
// preset pack literally named 'medical' (joined codes) is never
// conflated with the optional 'openless1:medical' pack (spaced codes):
// the two stay isolated in storage, counts, and toggles.
const OPT_META: OptMeta[] = OPTIONAL_PACKS.map((pack: OptionalPackInfo): OptMeta => ({
  id: pack.id,
  name: pack.name,
  category: pack.category ?? optionalPackCategory(pack.id),
  catalogCount: pack.catalogCount ?? pack.count
}));

const OPT_GROUPS: string[] = OPTIONAL_PACK_GROUPS.slice();
const OPT_MAX_BYTES: number = 65536;

@Component
export struct MemorySections {
  @Prop presets: VocabPreset[] = [];
  @Prop @Watch('resetPackSearch') query: string = '';
  @State private searchCollapsed: string[] = [];
  @Prop reduceMotion: boolean = false;
  @State private data: LocalVocabulary = new LocalVocabulary();
  @State private expanded: string[] = [];
  @State private editing: string = '';
  @State private draft: string = '';
  @State private confirming: boolean = false;
  @State private confirmingPack: string = '';
  @State private limit: number = 40;
  @State private downloading: string[] = [];
  @State private downloadFailed: string[] = [];
  @State private optList: OptionalPackInfo[] = [];
  // False until the first successful optionalPackList() read. Until then
  // installed counts are unknown and must be shown as such, never as 0.
  @State private optLoaded: boolean = false;
  @State private optBusy: string = '';
  @State private optError: string = '';
  private optDestroyed: boolean = false;
  private optGeneration: number = 0;
  private dir: string = '';
  private legacyDir: string = '';
  private dirReady: boolean = false;
  private resolvingDir: boolean = false;

  aboutToAppear(): void {
    try {
      this.legacyDir = this.getUIContext().getHostContext()?.filesDir ?? '';
      if (!this.legacyDir) throw new Error('context');
      // Paint immediately from this process's own file, then upgrade to the
      // shared data-group directory where the IME extension actually learns.
      this.dir = this.legacyDir;
      this.data = ImeVocabulary.read(this.dir);
      this.data.learning = true;
      this.resolveVocabDir();
    } catch (_) { notify('本机词库读取失败'); }
  }

  // VocabPage bumps 'vocabFilesTick' on every onPageShow (returning to the
  // dictionary tab / app foreground); the IME process may have learned new
  // words meanwhile, so re-read the shared file then. Editing rows are
  // skipped so an in-progress draft is never clobbered.
  @StorageLink('vocabFilesTick') @Watch('onVocabFilesTick') private vocabFilesTick: number = 0;

  private onVocabFilesTick(): void {
    if (!this.dirReady) {
      this.resolveVocabDir();
      return;
    }
    this.refreshFromDisk();
  }

  aboutToDisappear(): void {
    // Invalidate any in-flight picker/import/toggle so its continuation
    // cannot update state after this component is gone.
    this.optDestroyed = true;
    this.optGeneration++;
  }

  private optAlive(generation: number): boolean {
    return !this.optDestroyed && generation === this.optGeneration;
  }

  private refreshOptional(): void {
    if (!this.dir || !this.dirReady) return;
    try {
      const list = optionalPackList(this.dir);
      if (Array.isArray(list)) {
        this.optList = list;
        this.optLoaded = true;
      }
    } catch (_) { /* keep last good snapshot (and its loaded flag) */ }
  }

  // ---- Optional-pack display helpers (level 1 / level 2) ----
  // Catalog counts (what can be imported) come from OPTIONAL_PACKS;
  // installed counts come only from optionalPackList(). They are kept
  // apart in every label: '可导入 N 词' vs '已装 M 词'.

  private optGroupMeta(category: string): OptMeta[] {
    return OPT_META.filter((m: OptMeta): boolean => m.category === category);
  }

  private resetPackSearch(): void {
    this.searchCollapsed = [];
  }

  private matchingPacks(category: string): OptMeta[] {
    const needle = this.query.trim().toLowerCase();
    return this.optGroupMeta(category).filter((meta: OptMeta): boolean => !needle ||
      category.includes(needle) || meta.id.includes(needle) || meta.name.toLowerCase().includes(needle) ||
      (this.optInstalled(meta.id)?.name || '').toLowerCase().includes(needle));
  }

  private matchingGroups(): string[] {
    return OPT_GROUPS.filter((group: string): boolean => this.matchingPacks(group).length > 0);
  }

  private searchBranch(key: string): boolean {
    return this.query.trim().length > 0 && (key === 'optpacks' || key.startsWith('optcat/'));
  }

  private headingOpen(key: string): boolean {
    return this.searchBranch(key) ? !this.searchCollapsed.includes(key) : this.expanded.includes(key);
  }

  private optInstalled(id: string): OptionalPackInfo | undefined {
    if (!this.optLoaded) return undefined;
    const info = this.optList.find((p: OptionalPackInfo): boolean => p.id === id);
    return info && info.count > 0 ? info : undefined;
  }

  private optGroupInstalledCount(category: string): number {
    let installed = 0;
    for (const meta of this.optGroupMeta(category)) {
      if (this.optInstalled(meta.id)) installed++;
    }
    return installed;
  }

  private optGroupWordCount(category: string, enabledOnly: boolean): number {
    let words = 0;
    for (const meta of this.optGroupMeta(category)) {
      const info = this.optInstalled(meta.id);
      if (info && (!enabledOnly || info.enabled)) words += info.count;
    }
    return words;
  }

  private optGroupCatalogTotal(category: string): number {
    let total = 0;
    for (const meta of this.optGroupMeta(category)) total += meta.catalogCount;
    return total;
  }

  private optTotalInstalledPacks(): number {
    let installed = 0;
    for (const meta of OPT_META) {
      if (this.optInstalled(meta.id)) installed++;
    }
    return installed;
  }

  private optTotalInstalledWords(enabledOnly: boolean): number {
    let words = 0;
    for (const meta of OPT_META) {
      const info = this.optInstalled(meta.id);
      if (info && (!enabledOnly || info.enabled)) words += info.count;
    }
    return words;
  }

  private optLevel1Hint(): string {
    const summary = OPT_GROUPS.length + ' 个分类 · ' + OPT_META.length + ' 个词包 · 可导入 ' + optionalPackCatalogTotal() + ' 词';
    if (!this.optLoaded) return summary + ' · 已装同步中…';
    return summary + ' · 已装 ' + this.optTotalInstalledPacks() + '/' + OPT_META.length +
      ' · ' + this.optTotalInstalledWords(false) + ' 词 · 启用 ' + this.optTotalInstalledWords(true) + ' 词';
  }

  private optGroupHint(category: string): string {
    const metas = this.optGroupMeta(category);
    const catalog = this.optGroupCatalogTotal(category);
    const summary = metas.length + ' 个词包 · 可导入 ' + catalog + ' 词';
    if (!this.optLoaded) return summary + ' · 已装同步中…';
    return summary + ' · 已装 ' + this.optGroupInstalledCount(category) + '/' + metas.length +
      '（' + this.optGroupWordCount(category, false) + ' 词） · 启用 ' + this.optGroupWordCount(category, true) + ' 词';
  }

  private optPackHint(id: string): string {
    const catalog = optionalPackCatalogCount(id);
    const available = catalog >= 0 ? '可导入 ' + catalog + ' 词' : '可导入词数未知';
    if (!this.optLoaded) return available + ' · 已装同步中…';
    const info = this.optInstalled(id);
    if (!info) return available + ' · 未安装';
    return available + ' · 已装 ' + info.count + ' 词 · ' + (info.enabled ? '已启用' : '已停用');
  }

  private resolveVocabDir(): void {
    if (this.resolvingDir || this.dirReady) return;
    const host = this.getUIContext().getHostContext();
    if (!host) return;
    this.resolvingDir = true;
    imeVocabularyDir(host as common.Context).then((groupDir: string) => {
      this.resolvingDir = false;
      // One-time rescue: old installs learned into the IME extension's
      // private filesDir; copy that file into the shared dir exactly once.
      ImeVocabulary.migrateLegacy(groupDir, this.legacyDir);
      this.dir = groupDir;
      this.dirReady = true;
      this.refreshFromDisk();
      // Authorized-only contact sync: writes the shared vocab pack, then
      // re-reads so the new names show up without reopening the page.
      // (IME attach does the same silently; see ContactsVocabSync.)
      maybeSyncContactsVocabulary(host as common.Context);
      setTimeout((): void => { this.refreshFromDisk(); }, 1500);
    }).catch(() => {
      this.resolvingDir = false;
      this.dir = this.legacyDir;
      this.dirReady = true;
      this.refreshFromDisk();
    });
  }

  private refreshFromDisk(): void {
    if (!this.dir || !this.dirReady || this.editing.length > 0) return;
    try {
      this.data = ImeVocabulary.read(this.dir);
      this.data.learning = true;
    } catch (_) { /* keep the last good snapshot on screen */ }
    this.refreshOptional();
  }

  private save(change: (data: LocalVocabulary) => boolean): boolean {
    try {
      if (!this.dirReady || !this.dir) { notify('词库正在准备，请稍后重试'); return false; }
      let applied = false;
      this.data = ImeVocabulary.update(this.dir, (data: LocalVocabulary): boolean => {
        const ok = change(data);
        if (ok) applied = true;
        return ok;
      });
      this.data.learning = true;
      // update() returns the unchanged data when the change is rejected;
      // only clear the edit state when the change really landed, so a
      // duplicate-word draft is kept for correction instead of vanishing.
      if (!applied) return false;
      this.editing = '';
      this.confirming = false;
      return true;
    } catch (_) { notify('词库未能保存，请重试'); return false; }
  }

  private toggle(id: string): void {
    this.getUIContext().animateTo({ duration: this.reduceMotion ? 0 : Motion.base, curve: Curve.EaseInOut }, () => {
      if (this.searchBranch(id)) {
        this.searchCollapsed = this.headingOpen(id) ? this.searchCollapsed.concat(id) :
          this.searchCollapsed.filter((key: string) => key !== id);
        return;
      }
      this.expanded = this.expanded.includes(id) ? this.expanded.filter((key: string) => key !== id) : this.expanded.concat(id);
    });
    if (id === 'optpacks') this.refreshOptional();
  }

  // A preset is addable when it is not already a local pack and either it
  // carries phrases (legacy synced pack) or it points at an upstream source.
  private isAddable(preset: VocabPreset): boolean {
    return !!preset.id && !this.data.packs.some((pack: LocalPack) => pack.id === preset.id) &&
      (!!(preset.phrases && preset.phrases.length > 0) || !!preset.url);
  }

  private available(): VocabPreset[] {
    return this.presets.filter((p: VocabPreset) => this.isAddable(p));
  }

  private async add(preset: VocabPreset): Promise<void> {
    const id: string = preset.id;
    if (this.downloading.includes(id)) return;
    let texts: string[] = (preset.phrases ?? []).map((phrase: string) => phrase.trim()).filter((t: string) => t.length > 0);
    let truncated: boolean = false;
    if (!texts.length && preset.url) {
      // Download-on-demand from the upstream open-source project.
      const fmt: string = preset.format ?? 'tsv';
      const source: UpstreamVocabSource = {
        id, name: preset.name ?? id, description: preset.description ?? '',
        sourceProject: preset.sourceProject ?? '', url: preset.url,
        format: fmt === 'rime-yaml' ? 'rime-yaml' : (fmt === 'thuocl-txt' ? 'thuocl-txt' : 'tsv')
      };
      this.downloading = this.downloading.concat(id);
      this.downloadFailed = this.downloadFailed.filter((key: string) => key !== id);
      try {
        const result = await UpstreamVocabFetcher.fetch(source);
        texts = result.words;
        truncated = result.truncated;
      } catch (error) {
        this.downloading = this.downloading.filter((key: string) => key !== id);
        this.downloadFailed = this.downloadFailed.concat(id);
        notify('下载失败，请检查网络后重试');
        return;
      }
      this.downloading = this.downloading.filter((key: string) => key !== id);
    }
    const words: LocalWord[] = [];
    const seen = new Set<string>();
    for (const text of texts) {
      if (seen.has(text)) continue;
      seen.add(text);
      words.push(ImeVocabulary.word(text));
      if (words.length >= MAX_UPSTREAM_WORDS) break;
    }
    if (!words.length) { notify('这个词库没有有效词条'); return; }
    const pack: LocalPack = { id, name: preset.name || '未命名词库', enabled: true, words };
    if (!this.save((data: LocalVocabulary): boolean => {
      if (data.packs.some((item: LocalPack) => item.id === pack.id)) return false;
      data.packs.push(pack);
      return true;
    })) { notify('词库添加失败'); return; }
    this.expanded = this.expanded.filter((key: string) => key !== 'add').concat('pack/' + pack.id);
    if (truncated) notify('词条过多，已导入前 ' + MAX_UPSTREAM_WORDS + ' 条');
  }

  private removePack(packId: string): void {
    this.confirmingPack = '';
    if (!this.save((data: LocalVocabulary): boolean => {
      const index = data.packs.findIndex((pack: LocalPack) => pack.id === packId);
      if (index < 0) return false;
      data.packs.splice(index, 1);
      return true;
    })) { notify('整库删除失败'); return; }
    this.expanded = this.expanded.filter((id: string) => id !== 'pack/' + packId);
  }


  // Whole-pack rows list user-visible packs only. Namespaced optional
  // packs (openless1:<id>) were already shown above under 专业词库 and
  // are removed from this duplicate listing regardless of enabled
  // state; the preset pack with the plain id 'medical' is a different
  // pack and stays visible here. Deletion of optional packs is not
  // offered in this section (they are managed by import/开关 above).
  private visibleUserPacks(): LocalPack[] {
    return this.data.packs.filter((pack: LocalPack): boolean => !pack.id.startsWith('openless1:'));
  }

  private optMetaFor(id: string): OptMeta | undefined {
    return OPT_META.find((m: OptMeta) => m.id === id);
  }

  private optInfoFor(id: string): OptionalPackInfo | undefined {
    // Installed-only view: an absent pack (count 0) or a not-yet-loaded
    // list yields undefined, so the row shows only the import action,
    // never a misleading enable/disable button for a missing pack.
    return this.optInstalled(id);
  }

  private optRowName(id: string): string {
    const info = this.optInfoFor(id);
    if (info && info.name) return info.name;
    const meta = this.optMetaFor(id);
    return meta ? meta.name : id;
  }

  // Bounded read of the single picker-authorized URI: chunked reads, reject
  // as soon as more than 65536 bytes are seen (read-to-65537 semantics),
  // fd always closed, URI never stored, persisted, or logged.
  private readAuthorized(uri: string): Uint8Array {
    const file = fs.openSync(uri, fs.OpenMode.READ_ONLY);
    try {
      const chunks: Uint8Array[] = [];
      let total = 0;
      const buffer = new ArrayBuffer(8192);
      while (true) {
        const read = fs.readSync(file.fd, buffer);
        if (read <= 0) break;
        total += read;
        if (total > OPT_MAX_BYTES) throw new Error('too-large');
        chunks.push(new Uint8Array(buffer.slice(0, read)));
      }
      const out = new Uint8Array(total);
      let offset = 0;
      for (const chunk of chunks) { out.set(chunk, offset); offset += chunk.length; }
      return out;
    } finally {
      try { fs.closeSync(file.fd); } catch (_) {}
    }
  }

  // Import one preselected category: open the system document picker once,
  // read only the URI it returns, verify the OPENLESS1 header id matches
  // the preselected id before handing bytes to the backend. All failures
  // surface as one generic message; file content is never shown.
  private async importOptional(id: string): Promise<void> {
    if (this.optDestroyed || this.optBusy.length > 0 || !id) return;
    if (!this.dirReady || !this.dir || this.editing.length > 0) { notify('词库正在准备，请稍后重试'); return; }
    const host = this.getUIContext().getHostContext();
    if (!host) { this.optError = '导入失败，请重试'; return; }
    const generation = ++this.optGeneration;
    this.optBusy = id;
    this.optError = '';
    let uris: string[] = [];
    try {
      const document = new picker.DocumentViewPicker(host as common.UIAbilityContext);
      const options = new picker.DocumentSelectOptions();
      // Multi-select is scoped to files the user picks in this one
      // dialog (maxSelectNumber 99); each URI is read once, bounded,
      // and never stored. Categories are still enforced per file below.
      options.maxSelectNumber = 99;
      options.fileSuffixFilters = ['.tsv', '.txt'];
      const files = await document.select(options);
      if (!this.optAlive(generation)) return;
      if (!files || files.length === 0) return; // user cancelled
      uris = files;
      let importedWords = 0;
      let importedPacks = 0;
      let skipped = 0;
      for (const uri of uris) {
        if (!this.optAlive(generation)) return;
        try {
          if (!uri || typeof uri !== 'string') throw new Error('bad-uri');
          const bytes = this.readAuthorized(uri);
          if (!this.optAlive(generation)) return;
          // Header check: first line must be OPENLESS1<TAB><known id>.
          // Decode only the header prefix; any mismatch/malformation
          // skips this file before the backend is called, so existing
          // packs are untouched. A single-file pick must still match
          // the preselected category; a multi-pick imports each file
          // into its own header-declared category.
          let header = '';
          for (let i = 0; i < bytes.length && header.length < 128; i++) {
            if (bytes[i] === 10) break;
            header += String.fromCharCode(bytes[i]);
          }
          if (header.endsWith('\r')) header = header.substring(0, header.length - 1);
          const parts = header.split('\t');
          if (parts.length < 2 || parts[0] !== 'OPENLESS1') throw new Error('bad-header');
          const fileId = parts[1].trim();
          const fileMeta = this.optMetaFor(fileId);
          if (!fileMeta) throw new Error('bad-header');
          if (uris.length === 1 && fileId !== id) throw new Error('bad-header');
          const count = await installOptionalPack(this.dir, fileId, bytes);
          if (!this.optAlive(generation)) return;
          importedWords += count;
          importedPacks++;
        } catch (_) {
          skipped++;
        }
      }
      if (!this.optAlive(generation)) return;
      this.refreshOptional();
      this.refreshFromDisk();
      if (importedPacks === 0) {
        this.optError = '导入失败：文件过大、格式不符或与所选分类不一致，未覆盖现有词库';
      } else if (skipped > 0) {
        this.optError = '已导入 ' + importedPacks + ' 个词库（共 ' + importedWords + ' 词），跳过 ' + skipped + ' 个不合规文件';
        notify('已导入 ' + importedWords + ' 词');
      } else {
        notify(importedPacks > 1 ? '已导入 ' + importedPacks + ' 个词库（共 ' + importedWords + ' 词）' : '已导入 ' + importedWords + ' 词');
      }
    } catch (_) {
      if (!this.optAlive(generation)) return;
      this.optError = '导入失败：文件过大、格式不符或与所选分类不一致，未覆盖现有词库';
    } finally {
      uris = [];
      if (this.optAlive(generation)) this.optBusy = '';
      else if (!this.optDestroyed) this.optBusy = '';
    }
  }

  private async toggleOptional(id: string, enabled: boolean): Promise<void> {
    if (this.optDestroyed || this.optBusy.length > 0 || !id) return;
    if (!this.dirReady || !this.dir) { notify('词库正在准备，请稍后重试'); return; }
    const generation = ++this.optGeneration;
    this.optBusy = id;
    this.optError = '';
    try {
      const ok = await enableOptionalPack(this.dir, id, enabled);
      if (!this.optAlive(generation)) return;
      if (!ok) throw new Error('toggle-failed');
      this.refreshOptional();
      this.refreshFromDisk();
    } catch (_) {
      if (!this.optAlive(generation)) return;
      this.optError = '启停失败，请重试';
    } finally {
      if (this.optAlive(generation)) this.optBusy = '';
      else if (!this.optDestroyed) this.optBusy = '';
    }
  }

  // Live validation mirroring the manual-entry editor: empty or duplicate
  // text disables Save and shows the reason under the field.
  private draftError(id: string, word: LocalWord): string {
    const text = this.draft.trim();
    if (!text) return '请输入词条';
    const words = id ? this.data.packs.find((pack: LocalPack) => pack.id === id)?.words : this.data.learned;
    if (words && words.some((item: LocalWord) => item.text === text && item.text !== word.text)) {
      return '该词条已存在';
    }
    return '';
  }

  private changeWord(id: string, word: LocalWord, action: string): void {
    const text = this.draft.trim();
    const editingKey = this.editing;
    if (action === 'edit') {
      const validation = this.draftError(id, word);
      if (validation.length > 0) { notify(validation); return; }
    }
    const ok = this.save((data: LocalVocabulary): boolean => {
      const words = id ? data.packs.find((pack: LocalPack) => pack.id === id)?.words : data.learned;
      if (!words) return false;
      const index = words.findIndex((item: LocalWord) => item.text === word.text);
      if (index < 0) return false;
      if (action === 'delete') words.splice(index, 1);
      else if (action === 'toggle') words[index].enabled = !words[index].enabled;
      else if (text !== word.text) {
        if (words.some((item: LocalWord) => item.text === text)) { notify('该词条已存在'); return false; }
        const next = ImeVocabulary.word(text);
        next.enabled = words[index].enabled;
        words[index] = next;
      }
      return true;
    });
    if (ok && action === 'toggle' && editingKey) this.editing = editingKey;
  }

  private spellingHint(word: LocalWord): string {
    const codes = [word.code].concat(word.alternateCodes ?? []).filter((code: string) => code.length > 0);
    return codes.length ? '已记录拼音：' + codes.join('、') : '';
  }

  private filtered(words: LocalWord[]): LocalWord[] {
    const needle = this.query.trim().toLowerCase();
    if (!needle) return words;
    const spelling = needle.replace(/[\s'’]/g, '');
    const byCode = /^[a-z0-9]+$/.test(spelling);
    return words.filter((word: LocalWord) => {
      if (word.text.toLowerCase().includes(needle)) return true;
      if (!byCode) return false;
      if (word.code.toLowerCase().includes(spelling)) return true;
      return word.alternateCodes?.some((code: string) => code.toLowerCase().includes(spelling)) ?? false;
    });
  }

  @Builder
  heading(key: string, name: string, hint: string) {
    Button({ type: ButtonType.Normal, stateEffect: true }) {
      Row({ space: Space.sm }) {
        Text('›').fontSize(23).fontColor(Palette.text3()).rotate({ angle: this.headingOpen(key) ? 90 : 0 })
        Column({ space: 3 }) {
          Text(name).fontSize(Type.body).fontWeight(FontWeight.Medium).fontColor(Palette.text1())
          Text(hint).fontSize(12).fontColor(Palette.text3())
        }.alignItems(HorizontalAlign.Start).layoutWeight(1)
      }.width('100%').padding(14)
    }.layoutWeight(1).height('auto').backgroundColor(Color.Transparent)
    .accessibilityText(name + (this.headingOpen(key) ? '，已展开' : '，已折叠'))
    .onClick(() => this.toggle(key))
  }

  // Whole-pack delete lives in the title row, immediately right of the pack
  // name. Tapping the trash icon swaps the row below the header for a
  // confirmation strip; nothing is deleted until it is confirmed there.
  @Builder
  packDeleteIcon(pack: LocalPack) {
    Button({ type: ButtonType.Normal, stateEffect: true }) {
      SymbolGlyph(symbolOf('trash')).fontSize(20).fontColor([Palette.danger()])
    }.width(44).height(44).padding(0).margin({ right: 6 }).backgroundColor(Color.Transparent)
    .accessibilityText('删除整库 ' + pack.name)
    .onClick(() => { this.confirmingPack = pack.id; })
  }

  @Builder
  packConfirmStrip(pack: LocalPack) {
    if (this.confirmingPack === pack.id) {
      Divider().color(Palette.line()).strokeWidth(0.5)
      Row({ space: Space.xs }) {
        Text('删除整库「' + pack.name + '」？此操作不可撤销。').fontSize(13).fontColor(Palette.danger()).layoutWeight(1)
        TextButton({ label: '取消', tone: 'quiet', onTap: () => { this.confirmingPack = ''; } })
        TextButton({ label: '确认删除', tone: 'danger', onTap: () => this.removePack(pack.id) })
      }.width('100%').padding({ left: 14, right: 10, top: 6, bottom: 10 })
    }
  }

  // Same action row as the manual-entry editor (LibraryPages.entryAction):
  // 16px medium label on the left, small trailing icon on the right.
  @Builder
  entryActionRow(label: string, icon: Resource, ink: ResourceColor, action: () => void) {
    Button({ type: ButtonType.Normal, stateEffect: true }) {
      Row() {
        Text(label).fontSize(16).fontWeight(FontWeight.Medium).fontColor(ink)
        Image(icon).width(17).height(17).fillColor(ink)
      }.width('100%').justifyContent(FlexAlign.SpaceBetween)
    }.width('100%').constraintSize({ minHeight: 48 }).padding({ left: 6, right: 6 })
      .borderRadius(12).backgroundColor(Color.Transparent).hoverEffect(HoverEffect.Highlight)
      .accessibilityText(label).onClick(action)
  }

  @Builder
  wordRow(id: string, word: LocalWord) {
    Divider().color(Palette.line()).strokeWidth(0.5)
    if (this.editing === JSON.stringify([id, word.text])) {
      // Inline editor styled exactly like the manual-entry detail editor:
      // InputField + live error + PrimaryButton/TextButton row, then the
      // enable/disable and delete actions as full-width entry rows.
      Column({ space: Space.sm }) {
        InputField({
          label: '修改词条',
          placeholder: '输入专有名词或短语',
          value: this.draft,
          onInput: (value: string) => { this.draft = value; }
        })
        if (!id && this.spellingHint(word)) {
          Text(this.spellingHint(word)).fontSize(Type.caption).fontColor(Palette.text2()).width('100%')
          if (this.draft.trim() !== word.text && !this.confirming) {
            Text('改名保存后将重新生成拼音，原有简拼和使用次数会重置。')
              .fontSize(Type.caption).fontColor(Palette.text2()).width('100%')
          }
        }
        if (this.draftError(id, word).length > 0) {
          Text(this.draftError(id, word)).fontSize(Type.caption).fontColor(Palette.danger()).width('100%')
        }
        Row({ space: Space.sm }) {
          PrimaryButton({
            label: '保存',
            usable: this.draftError(id, word).length === 0,
            onTap: () => this.changeWord(id, word, 'edit')
          })
          TextButton({
            label: '取消',
            tone: 'quiet',
            onTap: () => { this.editing = ''; this.confirming = false; }
          })
        }.width('100%')
        Divider().strokeWidth(0.5).color(Palette.line())
        this.entryActionRow(word.enabled ? '停用词条' : '启用词条',
          word.enabled ? $r('app.media.vocab_stop') : $r('app.media.vocab_check'), Palette.text1(),
          () => this.changeWord(id, word, 'toggle'))
        Divider().strokeWidth(0.5).color(Palette.line()).opacity(0.55).width('calc(100% - 12vp)')
        if (this.confirming) {
          Column({ space: Space.sm }) {
            Text('将删除「' + word.text + '」，此操作不可撤销。')
              .fontSize(Type.caption).fontColor(Palette.text2()).width('100%')
            Row({ space: Space.sm }) {
              PrimaryButton({
                label: '确认删除',
                destructive: true,
                onTap: () => this.changeWord(id, word, 'delete')
              })
              TextButton({
                label: '取消',
                tone: 'quiet',
                onTap: () => { this.confirming = false; }
              })
            }.width('100%')
          }.width('100%')
        } else {
          this.entryActionRow('删除词条', $r('app.media.vocab_trash'), Palette.danger(),
            () => { this.confirming = true; })
        }
      }.width('100%').padding(Space.md)
    } else {
      Row({ space: Space.xs }) {
        Text(word.text).fontSize(Type.body).fontColor(word.enabled ? Palette.text1() : Palette.text3())
          .layoutWeight(1).maxLines(1)
        if (!word.enabled) {
          Tag({ text: '已停用', tone: 'neutral' })
        }
        TextButton({
          label: '编辑',
          icon: $r('app.media.edit_pencil'),
          onTap: () => {
            this.draft = word.text;
            this.confirming = false;
            this.editing = JSON.stringify([id, word.text]);
          }
        })
        TextButton({
          label: word.enabled ? '停用' : '启用',
          tone: word.enabled ? 'quiet' : 'accent',
          onTap: () => this.changeWord(id, word, 'toggle')
        })
        Button({ type: ButtonType.Normal, stateEffect: true }) {
          SymbolGlyph(symbolOf('trash')).fontSize(18).fontColor([Palette.danger()])
        }.width(36).height(36).padding(0).backgroundColor(Color.Transparent)
        .accessibilityText('删除 ' + word.text)
        .onClick(() => {
          this.draft = word.text;
          this.confirming = true;
          this.editing = JSON.stringify([id, word.text]);
        })
      }.width('100%').padding({ left: 14, right: 6, top: 8, bottom: 8 })
    }
  }

  @Builder
  rows(id: string, words: LocalWord[]) {
    Column() {
      if (!words.length) {
        Text(this.query.trim() ? '没有匹配的词条' : '暂无词条')
          .fontSize(13).fontColor(Palette.text3()).padding(14)
      }
      ForEach(words.slice(0, this.limit), (word: LocalWord) => {
        this.wordRow(id, word)
      }, (word: LocalWord) => JSON.stringify([id, word.text, word.enabled, word.code, word.alternateCodes]))
      if (words.length > this.limit) {
        Button('显示更多').backgroundColor(Color.Transparent).fontColor(Palette.accent()).onClick(() => { this.limit += 40; })
      }
    }.width('100%').transition(TransitionEffect.OPACITY)
  }

  build() {
    Column({ space: Space.sm }) {
      Group() {
        Row() {
          this.heading('learn', '输入法自动学习词库', this.data.learned.length + ' / ' + ImeVocabulary.learnedLimit +
            (this.data.learned.length >= ImeVocabulary.learnedLimit ? ' 词 · 已满，暂停新增' : ' 词 · 自动学习中'))
        }.width('100%')
        if (this.expanded.includes('learn') || this.query.trim().length > 0) {
          if (this.data.learned.length >= ImeVocabulary.learnedLimit) {
            Text('删除不需要的词条后，可继续学习新词。停用词条仍占用容量。')
              .fontSize(13).fontColor(Palette.text2()).width('100%').padding({ left: 14, right: 14, top: 8, bottom: 4 })
          }
          this.rows('', this.filtered(this.data.learned))
        }
      }
      Group() {
        Row() {
          this.heading('optpacks', '专业词库（文件导入）', this.optLevel1Hint())
        }.width('100%')
        if (this.headingOpen('optpacks')) {
          if (this.optError.length > 0) {
            Text(this.optError).fontSize(12).fontColor(Palette.danger()).width('100%').padding({ left: 14, right: 14, top: 8, bottom: 4 })
          }
          // Level 2: the three display categories from the built-in
          // catalog. Each is itself expandable; tapping a category
          // reveals its packs, and tapping a pack reveals its
          // import / enable actions.
          if (this.matchingGroups().length === 0) {
            Text('没有匹配的专业词包').fontSize(13).fontColor(Palette.text3()).padding(12)
          }
          ForEach(this.matchingGroups(), (category: string) => {
            Divider().color(Palette.line()).strokeWidth(0.5)
            Column() {
              Row() {
                this.heading('optcat/' + category, category, this.optGroupHint(category))
              }.width('100%')
              if (this.headingOpen('optcat/' + category)) {
                ForEach(this.matchingPacks(category), (meta: OptMeta) => {
                  Divider().color(Palette.line()).strokeWidth(0.5)
                  Column() {
                    // Level 3 row header: tapping expands the pack so
                    // import / toggle actions appear only on demand.
                    Row() {
                      this.heading('optpack/' + meta.id, this.optRowName(meta.id), this.optPackHint(meta.id))
                    }.width('100%')
                    if (this.expanded.includes('optpack/' + meta.id)) {
                      Row({ space: Space.xs }) {
                        Text(this.optPackHint(meta.id)).fontSize(12).fontColor(Palette.text3()).layoutWeight(1)
                        if (this.optBusy === meta.id) {
                          Row({ space: 4 }) {
                            LoadingProgress().width(16).height(16).color(Palette.accent())
                            Text('处理中…').fontSize(13).fontColor(Palette.text2())
                          }
                        } else if (this.optInfoFor(meta.id)) {
                          Column({ space: Space.xxs }) {
                            Button('重新导入').type(ButtonType.Normal).backgroundColor(Color.Transparent).fontColor(Palette.accent())
                              .accessibilityText('重新导入 ' + this.optRowName(meta.id))
                              .enabled(this.optBusy.length === 0)
                              .onClick(() => { void this.importOptional(meta.id); })
                            Button((this.optInfoFor(meta.id)?.enabled ?? false) ? '停用' : '启用')
                              .type(ButtonType.Normal).backgroundColor(Color.Transparent).fontColor(Palette.accent())
                              .accessibilityText(((this.optInfoFor(meta.id)?.enabled ?? false) ? '停用 ' : '启用 ') + this.optRowName(meta.id))
                              .enabled(this.optBusy.length === 0)
                              .onClick(() => { void this.toggleOptional(meta.id, !(this.optInfoFor(meta.id)?.enabled ?? false)); })
                          }.alignItems(HorizontalAlign.End)
                        } else {
                          Button('导入文件').type(ButtonType.Normal).backgroundColor(Color.Transparent).fontColor(Palette.accent())
                            .accessibilityText('导入文件到 ' + this.optRowName(meta.id))
                            .enabled(this.optBusy.length === 0)
                            .onClick(() => { void this.importOptional(meta.id); })
                        }
                      }.width('100%').padding({ left: 14, right: 10, top: 8, bottom: 8 })
                    }
                  }.width('100%')
                }, (meta: OptMeta) => JSON.stringify([meta.id, this.optInfoFor(meta.id), this.optBusy === meta.id, this.optBusy.length === 0, this.optLoaded]))
              }
            }.width('100%')
          }, (category: string) => JSON.stringify([category, this.query, this.optLoaded, this.optGroupInstalledCount(category), this.optGroupWordCount(category, false), this.optGroupWordCount(category, true), this.optBusy]))
          Text('仅支持 OPENLESS1 分类文件（≤64 KiB）；导入后在本机启用，可独立启停。可一次多选文件，逐个按文件头分类导入。')
            .fontSize(12).fontColor(Palette.text3()).width('100%').padding({ left: 14, right: 14, top: 8, bottom: 12 })
        }
      }
      Text('整库添加 / 整库删除 · 展开后可逐条编辑').fontSize(14).fontWeight(FontWeight.Medium).fontColor(Palette.text2()).padding({ left: 6, top: 8 })
      ForEach(this.visibleUserPacks(), (pack: LocalPack) => {
        Group() {
          Row() {
            this.heading('pack/' + pack.id, pack.name, pack.words.length + ' 词 · ' + (pack.enabled ? '已启用' : '已停用'))
            this.packDeleteIcon(pack)
          }.width('100%').alignItems(VerticalAlign.Center)
          this.packConfirmStrip(pack)
          if (this.expanded.includes('pack/' + pack.id) || this.query.trim().length > 0) {
            this.rows(pack.id, this.filtered(pack.words))
          }
        }
      }, (pack: LocalPack) => JSON.stringify(pack))
      Group() {
        Row() {
          this.heading('add', '添加专业词库（整库）', '整库添加为本机副本，可整库删除，编辑不影响预置库')
        }.width('100%')
        if (this.expanded.includes('add')) {
          if (!this.available().length) {
            Text('暂无可添加的词库').fontSize(13).fontColor(Palette.text3()).padding(14)
          }
          ForEach(this.available(), (preset: VocabPreset) => {
            Divider().color(Palette.line()).strokeWidth(0.5)
            Column() {
              Row({ space: Space.xs }) {
                Column({ space: 2 }) {
                  Text(preset.name || '未命名词库').fontSize(Type.body).fontColor(Palette.text1())
                  Text(preset.url ?
                    (preset.sourceProject ? preset.sourceProject + ' · ' : '') + '下载后存为本机副本' :
                    (preset.phrases?.length ?? 0) + ' 词')
                    .fontSize(12).fontColor(Palette.text3())
                  if (preset.description) {
                    Text(preset.description).fontSize(12).fontColor(Palette.text3()).maxLines(2)
                  }
                }.alignItems(HorizontalAlign.Start).layoutWeight(1)
                if (this.downloading.includes(preset.id)) {
                  Row({ space: 4 }) {
                    LoadingProgress().width(16).height(16).color(Palette.accent())
                    Text('下载中…').fontSize(13).fontColor(Palette.text2())
                  }
                } else if (this.downloadFailed.includes(preset.id)) {
                  Button('重试').type(ButtonType.Normal).backgroundColor(Color.Transparent).fontColor(Palette.danger())
                    .accessibilityText('重新下载 ' + (preset.name ?? ''))
                    .onClick(() => { void this.add(preset); })
                } else {
                  Button('整库添加').type(ButtonType.Normal).backgroundColor(Color.Transparent).fontColor(Palette.accent())
                    .accessibilityText('整库添加 ' + (preset.name ?? ''))
                    .onClick(() => { void this.add(preset); })
                }
              }.width('100%').padding({ left: 14, right: 10, top: 8, bottom: 8 })
              if (this.downloadFailed.includes(preset.id)) {
                Text('网络请求失败，可能来源暂时不可用，请重试')
                  .fontSize(12).fontColor(Palette.danger()).width('100%').padding({ left: 14, bottom: 10 })
              }
            }.width('100%')
          }, (preset: VocabPreset) => preset.id + '|' + this.downloading.includes(preset.id) + '|' + this.downloadFailed.includes(preset.id))
        }
      }
    }.width('100%').alignItems(HorizontalAlign.Start)
  }
}
