import { VocabPreset } from '../../data/Api';
import { ImeVocabulary, LocalVocabulary, LocalPack, LocalWord } from '../../data/ImeVocabulary';
import { UpstreamVocabFetcher, MAX_UPSTREAM_WORDS } from '../../data/UpstreamVocabFetcher';
import { UpstreamVocabSource } from '../../data/BuiltinPresets';
import { imeVocabularyDir } from '../../common/ImeSharing';
import { maybeSyncContactsVocabulary } from '../../inputmethod/ContactsVocabSync';
import { Motion, Palette, Space, Type } from '../../common/Theme';
import { Group, InputField, PrimaryButton, Tag, TextButton, notify } from '../Kit';
import { symbolOf } from '../Icons';
import { common } from '@kit.AbilityKit';

@Component
export struct MemorySections {
  @Prop presets: VocabPreset[] = [];
  @Prop query: string = '';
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
      this.expanded = this.expanded.includes(id) ? this.expanded.filter((key: string) => key !== id) : this.expanded.concat(id);
    });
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

  private filtered(words: LocalWord[]): LocalWord[] {
    const needle = this.query.trim().toLowerCase();
    return words.filter((word: LocalWord) => word.text.toLowerCase().includes(needle));
  }

  @Builder
  heading(key: string, name: string, hint: string) {
    Button({ type: ButtonType.Normal, stateEffect: true }) {
      Row({ space: Space.sm }) {
        Text('›').fontSize(23).fontColor(Palette.text3()).rotate({ angle: this.expanded.includes(key) ? 90 : 0 })
        Column({ space: 3 }) {
          Text(name).fontSize(Type.body).fontWeight(FontWeight.Medium).fontColor(Palette.text1())
          Text(hint).fontSize(12).fontColor(Palette.text3())
        }.alignItems(HorizontalAlign.Start).layoutWeight(1)
      }.width('100%').padding(14)
    }.layoutWeight(1).height('auto').backgroundColor(Color.Transparent)
    .accessibilityText(name + (this.expanded.includes(key) ? '，已展开' : '，已折叠'))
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
      }, (word: LocalWord) => JSON.stringify([id, word.text, word.enabled]))
      if (words.length > this.limit) {
        Button('显示更多').backgroundColor(Color.Transparent).fontColor(Palette.accent()).onClick(() => { this.limit += 40; })
      }
    }.width('100%').transition(TransitionEffect.OPACITY)
  }

  build() {
    Column({ space: Space.sm }) {
      Group() {
        Row() {
          this.heading('learn', '输入法自动学习词库', this.data.learned.length + ' / 500 词 · 自动学习中')
        }.width('100%')
        if (this.expanded.includes('learn') || this.query.trim().length > 0) {
          this.rows('', this.filtered(this.data.learned))
        }
      }
      Text('整库添加 / 整库删除 · 展开后可逐条编辑').fontSize(14).fontWeight(FontWeight.Medium).fontColor(Palette.text2()).padding({ left: 6, top: 8 })
      ForEach(this.data.packs, (pack: LocalPack) => {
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
