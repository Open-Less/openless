import { VocabPreset } from '../../data/Api';
import { ImeVocabulary, LocalVocabulary, LocalPack, LocalWord } from '../../data/ImeVocabulary';
import { Motion, Palette, Space, Type } from '../../common/Theme';
import { Group, notify } from '../Kit';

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
  @State private limit: number = 40;
  private dir: string = '';

  aboutToAppear(): void {
    try {
      this.dir = this.getUIContext().getHostContext()?.filesDir ?? '';
      if (!this.dir) throw new Error('context');
      this.data = ImeVocabulary.read(this.dir);
    } catch (_) { notify('本机词库读取失败'); }
  }

  private save(change: (data: LocalVocabulary) => boolean): void {
    try {
      if (!this.dir) throw new Error('context');
      this.data = ImeVocabulary.update(this.dir, change);
      this.editing = '';
    } catch (_) { notify('词库未能保存，请重试'); }
  }

  private toggle(id: string): void {
    this.getUIContext().animateTo({ duration: this.reduceMotion ? 0 : Motion.base, curve: Curve.EaseInOut }, () => {
      this.expanded = this.expanded.includes(id) ? this.expanded.filter((key: string) => key !== id) : this.expanded.concat(id);
    });
  }

  private available(): VocabPreset[] {
    return this.presets.filter((p: VocabPreset) => !!p.id && !!p.phrases?.length &&
      !this.data.packs.some((pack: LocalPack) => pack.id === p.id));
  }

  private add(preset: VocabPreset): void {
    const words: LocalWord[] = [];
    const seen = new Set<string>();
    for (const phrase of preset.phrases ?? []) {
      const text = phrase.trim();
      if (!text || seen.has(text)) continue;
      seen.add(text);
      words.push(ImeVocabulary.word(text));
    }
    if (!words.length) { notify('这个词库没有有效词条'); return; }
    const pack: LocalPack = { id: preset.id, name: preset.name || '未命名词库', enabled: true, words };
    this.save((data: LocalVocabulary): boolean => {
      if (data.packs.some((item: LocalPack) => item.id === pack.id)) return false;
      data.packs.push(pack);
      return true;
    });
    this.expanded = this.expanded.filter((id: string) => id !== 'add').concat('pack/' + pack.id);
  }

  private changeWord(id: string, word: LocalWord, action: string): void {
    const text = this.draft.trim();
    if (action === 'edit' && !text) { notify('请输入词条'); return; }
    this.save((data: LocalVocabulary): boolean => {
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

  @Builder
  rows(id: string, words: LocalWord[]) {
    Column() {
      if (!words.length) {
        Text(this.query.trim() ? '没有匹配的词条' : id ? '暂无词条' : '开启学习后，在普通拼音键盘选词上屏即可记录。')
          .fontSize(13).fontColor(Palette.text3()).padding(14)
      }
      ForEach(words.slice(0, this.limit), (word: LocalWord) => {
        Divider().color(Palette.line()).strokeWidth(0.5)
        if (this.editing === JSON.stringify([id, word.text])) {
          Column() {
            TextInput({ text: this.draft }).onChange((value: string) => { this.draft = value; })
            Row() {
              Button(this.confirming ? '确认删除' : '删除').type(ButtonType.Normal).backgroundColor(Color.Transparent)
                .fontColor(Palette.danger()).onClick(() => {
                  if (this.confirming) this.changeWord(id, word, 'delete');
                  else this.confirming = true;
                })
              Blank()
              Button('取消').backgroundColor(Color.Transparent).fontColor(Palette.text2()).onClick(() => { this.editing = ''; })
              Button('保存').backgroundColor(Palette.accent()).onClick(() => this.changeWord(id, word, 'edit'))
            }.width('100%')
          }.padding(10)
        } else {
          Row() {
            Button({ type: ButtonType.Normal }) {
              Text(word.text).fontSize(Type.body).fontColor(word.enabled ? Palette.text1() : Palette.text3())
                .width('100%').padding(14)
            }.layoutWeight(1).height('auto').backgroundColor(Color.Transparent).accessibilityText('编辑 ' + word.text)
            .onClick(() => {
              this.draft = word.text;
              this.confirming = false;
              this.editing = JSON.stringify([id, word.text]);
            })
            Toggle({ type: ToggleType.Switch, isOn: word.enabled }).selectedColor(Palette.accent())
              .accessibilityText('启用 ' + word.text).onChange((value: boolean) => {
                if (value !== word.enabled) this.changeWord(id, word, 'toggle');
              })
          }.width('100%').padding({ right: 14 })
        }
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
          this.heading('learn', '输入法自动学习词库', this.data.learned.length + ' / 500 词 · ' + (this.data.learning ? '正在学习' : '学习已关闭'))
          Toggle({ type: ToggleType.Switch, isOn: this.data.learning }).selectedColor(Palette.accent())
            .accessibilityText('记录本机拼音选词').onChange((value: boolean) => {
              this.save((data: LocalVocabulary): boolean => { data.learning = value; return true; });
            })
        }.width('100%').padding({ right: 14 })
        if (this.expanded.includes('learn') || this.query.trim().length > 0) {
          this.rows('', this.filtered(this.data.learned))
        }
      }
      Text('仅在本机记录普通拼音键盘的中文选词。关闭学习后，已有词条仍可单独停用或删除。')
        .fontSize(12).fontColor(Palette.text3()).padding({ left: 6, right: 6 })
      Text('专业领域词库').fontSize(14).fontWeight(FontWeight.Medium).fontColor(Palette.text2()).padding({ left: 6, top: 8 })
      ForEach(this.data.packs, (pack: LocalPack) => {
        Group() {
          Row() {
            this.heading('pack/' + pack.id, pack.name, pack.words.length + ' 词 · ' + (pack.enabled ? '已启用' : '已停用'))
            Toggle({ type: ToggleType.Switch, isOn: pack.enabled }).selectedColor(Palette.accent())
              .accessibilityText('启用 ' + pack.name).onChange((value: boolean) => {
                this.save((data: LocalVocabulary): boolean => {
                  const target = data.packs.find((item: LocalPack) => item.id === pack.id);
                  if (!target) return false;
                  target.enabled = value;
                  return true;
                });
              })
          }.width('100%').padding({ right: 14 })
          if (this.expanded.includes('pack/' + pack.id) || this.query.trim().length > 0) {
            this.rows(pack.id, this.filtered(pack.words))
          }
        }
      }, (pack: LocalPack) => JSON.stringify(pack))
      Group() {
        Row() {
          this.heading('add', '添加已有专业词库', '添加本机副本，编辑不影响原预设')
        }.width('100%')
        if (this.expanded.includes('add')) {
          if (!this.available().length) {
            Text('暂无可添加的词库').fontSize(13).fontColor(Palette.text3()).padding(14)
          }
          ForEach(this.available(), (preset: VocabPreset) => {
            Divider().color(Palette.line()).strokeWidth(0.5)
            Button('＋ ' + preset.name + ' · ' + preset.phrases?.length + ' 词').type(ButtonType.Normal)
              .width('100%').backgroundColor(Color.Transparent).fontColor(Palette.accent()).onClick(() => this.add(preset))
          }, (preset: VocabPreset) => preset.id)
        }
      }
    }.width('100%').alignItems(HorizontalAlign.Start)
  }
}
