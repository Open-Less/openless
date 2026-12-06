import { Fmt } from '../common/Format';
import { Labels } from '../common/Labels';
import { Layout, Leading, Palette, Size, Space, Type } from '../common/Theme';
import {
  Banner,
  CardPressModifier,
  EmptyHint,
  ErrorNote,
  Group,
  InputField,
  PageScaffold,
  PrimaryButton,
  RowItem,
  SectionTitle,
  Segmented,
  SettingSwitch,
  SheetTitle,
  Skeleton,
  Surface,
  Tag,
  TextButton,
  TonalButton,
  notify
} from '../components/Kit';
import { Nav } from '../components/Nav';
import { symbolOf } from '../components/Icons';
import { MarketSearchBar } from '../components/library/MarketSearchBar';
import { Api, CredentialStatus } from '../data/Api';
import { PlatformCapabilities, SettingsSnapshot, TranslationConfig, TranslationLanguage, UserPreferences } from '../data/Types';

/** One dictation result kept on the 问答 page for the current session. */
interface QaTurn {
  key: string;
  text: string;
  at: string;
}

/**
 * Tools v2: 翻译 / 问答 / 速记 / 模型设置.
 *
 * The four share one shape: a PageScaffold title, one primary action, an editable
 * draft, and a card that states what the host can actually do. Everything is
 * composed from Kit (Surface / Group / RowItem / Segmented / InputField / ...) so
 * the tool pages look like the rest of the app; the business wiring is the same
 * as v1 (settings pointers, repolish, dictation, clipboard).
 */
@Component
export struct TranslationPage {
  @StorageLink('bp') bp: string = 'md';
  @StorageLink('phoneLayout') phoneLayout: boolean = true;
  @StorageLink('navBarBottomVp') navBarBottomVp: number = 0;

  @State private prefs: UserPreferences = {};
  @State private config: TranslationConfig = { catalog: [], targetLanguage: '', effective: false, revision: 0, writable: false };
  @State private pickerOpen: boolean = false;
  @State private draftTarget: string = '';
  @State private pickerQuery: string = '';
  @State private pickerError: string = '';
  @State private loaded: boolean = false;
  @State private modelStatus: string = '加载中…';
  @State private llmConfigured: boolean = false;
  private viewActive: boolean = false;
  private generation: number = 0;
  @State private error: string = '';
  @State private busy: boolean = false;
  @State private query: string = '';
  @State private searchExpanded: boolean = false;
  @State private editing: boolean = false;

  aboutToAppear(): void {
    this.viewActive = true;
    this.reload();
  }

  aboutToDisappear(): void {
    this.viewActive = false;
    this.generation++;
    this.pickerOpen = false;
  }

  private async reload(): Promise<void> {
    const generation: number = ++this.generation;
    try {
      const config: TranslationConfig = await Api.translationConfig();
      const snapshot: SettingsSnapshot = await Api.settings();
      if (!this.viewActive || generation !== this.generation) return;
      this.config = config;
      this.prefs = snapshot.preferences;
      this.loaded = true;
      this.error = '';
      try {
        const status: CredentialStatus = await Api.credentialStatus();
        if (!this.viewActive || generation !== this.generation) return;
        this.llmConfigured = status.llmConfigured === true;
        this.modelStatus = this.llmConfigured ? '已配置' : '尚未配置';
      } catch (_) {
        if (this.viewActive && generation === this.generation) this.modelStatus = '暂时无法读取';
      }
    } catch (error) {
      if (this.viewActive && generation === this.generation) this.error = (error as Error).message;
    }
  }

  private translationOn(): boolean {
    return this.config.targetLanguage.length > 0;
  }

  private targetName(): string {
    return this.config.targetLanguage || '尚未设置目标语言';
  }

  private toggleEditing(): void {
    if (this.busy || !this.loaded || !this.config.writable) return;
    this.editing = !this.editing;
  }

  private openPicker(clear: boolean = false): void {
    if (this.busy || !this.loaded || !this.config.writable || this.pickerOpen) return;
    this.draftTarget = clear ? '' : this.config.targetLanguage;
    this.pickerQuery = '';
    this.pickerError = '';
    this.pickerOpen = true;
  }

  private cancelPicker(): void {
    if (this.busy) return;
    this.pickerOpen = false;
    this.draftTarget = this.config.targetLanguage;
    this.pickerError = '';
  }

  private validDraft(): boolean {
    return this.draftTarget === '' || this.config.catalog.some((language: TranslationLanguage) => language.nativeName === this.draftTarget);
  }

  private async saveTarget(): Promise<void> {
    if (this.busy || !this.pickerOpen || !this.config.writable || !this.validDraft()) return;
    const target: string = this.draftTarget;
    if (target === this.config.targetLanguage) { this.cancelPicker(); return; }
    const revision: number = this.config.revision;
    const generation: number = this.generation;
    this.busy = true;
    try {
      const snapshot: SettingsSnapshot = await Api.saveTranslationTarget(target, revision);
      if (snapshot.revision <= revision || snapshot.preferences.translationTargetLanguage !== target) {
        throw new Error('目标语言保存结果不一致，请重新加载后核对');
      }
      const config: TranslationConfig = await Api.translationConfig();
      if (!this.viewActive || generation !== this.generation) return;
      this.prefs = snapshot.preferences;
      this.config = config;
      this.error = '';
      this.pickerOpen = false;
    } catch (error) {
      if (!this.viewActive || generation !== this.generation) return;
      this.pickerError = (error as Error).message;
      // A post-commit publication failure is ambiguous: reconcile, never retry
      // automatically or let a stale revision overwrite another page's change.
      try {
        const config: TranslationConfig = await Api.translationConfig();
        if (this.viewActive && generation === this.generation) {
          this.config = config;
          this.draftTarget = config.targetLanguage;
        }
      } catch (_) { this.pickerError += '；请取消后重新加载'; }
    } finally {
      this.busy = false;
    }
  }

  private visibleLanguages(): string[] {
    const target: string = this.config.targetLanguage;
    const needle: string = this.query.trim().toLowerCase();
    return target.length > 0 && target.toLowerCase().indexOf(needle) >= 0 ? [target] : [];
  }

  private pickerLanguages(): TranslationLanguage[] {
    const needle: string = this.pickerQuery.trim().toLowerCase();
    return this.config.catalog.filter((language: TranslationLanguage) =>
      language.nativeName.toLowerCase().indexOf(needle) >= 0 || language.code.toLowerCase().indexOf(needle) >= 0);
  }

  private closeSearch(): void {
    this.query = '';
    this.searchExpanded = false;
    this.getUIContext().getFocusController().clearFocus();
  }

  build() {
    Column({ space: Space.sm }) {
      Row({ space: Space.sm }) {
        Text('翻译目标').fontSize(Type.pageTitle).fontWeight(FontWeight.Bold)
          .fontColor(Palette.text1()).layoutWeight(1)
        Button({ type: ButtonType.Circle }) {
          if (this.editing) {
            SymbolGlyph(symbolOf('check')).fontSize(Size.icon).fontColor([Palette.text1()])
          } else {
            Image($r('app.media.style_edit')).width(Size.icon).height(Size.icon)
              .objectFit(ImageFit.Contain).accessibilityLevel('no')
          }
        }.width(44).height(44).backgroundColor(Palette.card()).stateEffect(false)
          .attributeModifier(new CardPressModifier(1, false))
          .id('translation-edit').accessibilityText(this.editing ? '完成编辑' : '编辑目标语言')
          .enabled(!this.busy && this.loaded && this.config.writable)
          .onClick(() => this.toggleEditing())
      }.width('100%').height(52)
      if (this.error.length > 0) {
        ErrorNote({ message: this.error, onRetry: () => this.reload() })
      }
      Scroll() {
        Column({ space: Space.md }) {
          Group({ radius: 24 }) {
            Column() {
              Button({ type: ButtonType.Normal }) {
                Row() {
                Text('默认输出语言').fontSize(Type.body).fontColor(Palette.text1()).layoutWeight(1)
                Text(this.targetName()).fontSize(Type.label).fontWeight(FontWeight.Medium)
                  .fontColor(this.translationOn() ? Palette.accent() : Palette.text3())
                SymbolGlyph(symbolOf('chevron_down')).fontSize(Size.iconSmall).fontColor([Palette.text3()])
                }.width('100%')
              }.width('100%').constraintSize({ minHeight: 52 }).padding({ left: Space.md, right: Space.md })
                .backgroundColor(Color.Transparent).borderRadius(24)
                .id('translation-default-language').accessibilityText('默认输出语言：' + this.targetName())
                .enabled(!this.busy && this.loaded && this.config.writable)
                .onClick(() => this.openPicker())
            }.width('100%')
          }
          Group({ radius: 24 }) {
            Column() {
              ForEach(this.visibleLanguages(), (language: string, index: number) => {
                Row({ space: Space.sm }) {
                  if (this.editing) {
                    Button({ type: ButtonType.Circle }) {
                      SymbolGlyph(symbolOf('remove')).fontSize(Type.caption).fontColor([Palette.danger()])
                    }.width(28).height(28).backgroundColor(Palette.dangerSoft())
                      .accessibilityText('移除' + language).enabled(!this.busy)
                      .onClick(() => this.openPicker(true))
                  }
                  Text(language).fontSize(Type.body).fontColor(Palette.text1()).layoutWeight(1)
                  SymbolGlyph(symbolOf('check')).fontSize(Size.iconSmall).fontColor([Palette.accent()])
                }.width('100%').constraintSize({ minHeight: 52 }).padding({ left: Space.md, right: Space.md })
                  .backgroundColor(Palette.accentSoft())
                  .enabled(!this.busy && this.config.writable)
                  .onClick(() => { if (!this.editing) this.openPicker(); })
              }, (language: string) => language)
              if (!this.editing) {
                Button({ type: ButtonType.Capsule }) {
                  Row({ space: Space.xs }) {
                    SymbolGlyph(symbolOf('add')).fontSize(Size.iconSmall).fontColor([Palette.accent()])
                    Text('添加语言').fontSize(Type.label).fontWeight(FontWeight.Medium).fontColor(Palette.accent())
                  }
                }.constraintSize({ minHeight: Size.touch }).width('100%')
                  .backgroundColor(Palette.accentSoft()).stateEffect(false)
                  .attributeModifier(new CardPressModifier(1, false))
                  .id('translation-add-language').accessibilityText('添加目标语言')
                  .enabled(!this.busy && this.loaded && this.config.writable).onClick(() => this.openPicker())
                  .margin({ top: Space.xs, bottom: Space.sm })
              }
              if (this.visibleLanguages().length === 0) {
                EmptyHint({ symbol: 'translation', title: this.query.trim() ? '未找到相关目标语言' : '暂未添加目标语言',
                  hint: this.query.trim() ? '换个关键词试试' : '添加语言后即可用于翻译听写' })
              }
            }.width('100%')
          }
          Text('当前支持一个翻译目标，可选择语言或关闭翻译。')
            .fontSize(Type.caption).fontColor(Palette.text3()).width('100%')
          if (this.translationOn() && !this.config.effective) {
            Text('目标与唯一工作语言相同，不会触发翻译').fontSize(Type.caption).fontColor(Palette.text3()).width('100%')
          }
          SectionTitle({ title: '翻译模型' })
          Group({ radius: 24 }) {
            Column() {
              RowItem({ title: '文字处理渠道', value: this.modelStatus,
                subtitle: this.llmConfigured ? '未验证模型的目标语言支持' : '' })
              RowItem({ title: '配置文字模型', showChevron: true, showDivider: false,
                onTap: () => Nav.go(Nav.CREDENTIALS) })
            }.width('100%')
          }
        }.width('100%').padding({ top: Space.xs, bottom: Layout.dockClearance(this.navBarBottomVp, this.bp) })
      }.width('100%').layoutWeight(1).align(Alignment.Top).scrollBar(BarState.Off).edgeEffect(EdgeEffect.Spring)
      MarketSearchBar({ placeholder: '搜索目标语言…', value: this.query, expanded: this.searchExpanded,
        onExpand: () => { this.searchExpanded = true; },
        onInput: (value: string) => { this.query = value; },
        onClose: () => this.closeSearch() })
    }.width('100%').height('100%').padding({ left: Space.md, right: Space.md })
      .bindSheet($$this.pickerOpen, this.languagePicker, {
        height: SheetSize.LARGE, showClose: false, dragBar: false,
        shouldDismiss: (action: SheetDismiss) => { if (!this.busy) action.dismiss(); }
      })
  }

  @Builder
  languagePicker() {
    Column({ space: Space.md }) {
      SheetTitle({ title: '选择目标语言', hint: '当前支持一个翻译目标' })
      TextInput({ placeholder: '搜索语言…', text: this.pickerQuery })
        .onChange((value: string) => { this.pickerQuery = value; }).enabled(!this.busy)
      if (this.pickerError.length > 0) {
        Text(this.pickerError).fontSize(Type.label).fontColor(Palette.danger()).width('100%')
      }
      Scroll() {
        Column() {
          RowItem({ title: '关闭翻译目标', value: this.draftTarget === '' ? '已选择' : '',
            onTap: () => { if (!this.busy) this.draftTarget = ''; } })
          ForEach(this.pickerLanguages(), (language: TranslationLanguage) => {
            RowItem({ title: language.nativeName, value: this.draftTarget === language.nativeName ? '已选择' : '',
              onTap: () => { if (!this.busy) this.draftTarget = language.nativeName; } })
          }, (language: TranslationLanguage) => language.code)
        }.width('100%')
      }.width('100%').layoutWeight(1)
      Row({ space: Space.sm }) {
        TonalButton({ label: '取消', usable: !this.busy, onTap: () => this.cancelPicker() })
        PrimaryButton({ label: this.busy ? '保存中…' : '保存', usable: !this.busy && this.validDraft(),
          onTap: () => this.saveTarget() })
      }.width('100%').justifyContent(FlexAlign.End)
    }.width('100%').height('100%').padding(Space.md)
  }
}

@Component
export struct QaPage {
  @StorageLink('bp') bp: string = 'md';
  @StorageLink('phoneLayout') phoneLayout: boolean = true;
  @StorageLink('dictPhase') phase: string = 'idle';
  @StorageLink('dictError') dictError: string = '';

  @State private question: string = '';
  @State private error: string = '';
  @State private busy: boolean = false;
  @State private capabilities: PlatformCapabilities = { platform: 'harmony' };
  @State private turns: QaTurn[] = [];

  aboutToAppear(): void {
    this.loadCapabilities();
  }

  private isWide(): boolean {
    // Portrait tablets present the phone UI, so they stay single-column too.
    return !this.phoneLayout && (this.bp === Layout.LG || this.bp === Layout.XL);
  }

  private async loadCapabilities(): Promise<void> {
    try {
      this.capabilities = await Api.platformCapabilities();
      this.error = '';
    } catch (error) {
      this.error = (error as Error).message;
    }
  }

  private async dictate(): Promise<void> {
    if (this.busy) return;
    this.busy = true;
    this.error = '';
    try {
      if (this.phase === 'idle' || this.dictError.length > 0) {
        await Api.startDictation();
      } else {
        const voice = await Api.stopDictation();
        const text: string = voice.polishedText.length > 0 ? voice.polishedText : voice.rawText;
        this.question = text;
        this.pushTurn(text);
      }
    } catch (error) {
      this.error = (error as Error).message;
    } finally {
      this.busy = false;
    }
  }

  /** Newest first, capped: this is a scratch pad, not persisted history. */
  private pushTurn(text: string): void {
    if (text.length === 0) return;
    const turn: QaTurn = {
      key: 'turn-' + Date.now().toString() + '-' + this.turns.length.toString(),
      text: text,
      at: new Date().toISOString()
    };
    const next: QaTurn[] = [turn];
    for (let index = 0; index < this.turns.length && index < 19; index++) {
      next.push(this.turns[index]);
    }
    this.turns = next;
  }

  private copyQuestion(): void {
    if (this.question.length === 0) return;
    Api.copyText(this.question);
    notify('已复制问题');
  }

  private phaseLabel(): string {
    if (this.phase === 'recording') return '结束并转写';
    if (this.phase === 'processing') return '正在转写';
    return '开始说话';
  }

  private errorText(): string {
    return this.error.length > 0 ? this.error : this.dictError;
  }

  build() {
    PageScaffold({
      title: '问答',
      subtitle: '把问题说出来，先拿到干净的文本',
      actionLabel: '设置模型',
      actionSymbol: 'settings',
      onAction: () => Nav.go(Nav.SETTINGS)
    }) {
      if (this.capabilities.supportsOverlay !== true) {
        this.answerBanner()
      }
      if (this.errorText().length > 0 && this.phase === 'idle') {
        ErrorNote({
          message: this.errorText(),
          onRetry: () => {
            this.loadCapabilities();
          }
        })
      }
      if (this.isWide()) {
        Row({ space: Space.md }) {
          Column({ space: Space.md }) {
            this.askCard()
            this.turnsCard()
          }
          .layoutWeight(5)
          .alignItems(HorizontalAlign.Start)

          Column({ space: Space.md }) {
            this.capabilityCard()
            this.usageCard()
          }
          .layoutWeight(4)
          .alignItems(HorizontalAlign.Start)
        }
        .width('100%')
        .alignItems(VerticalAlign.Top)
      } else {
        Column({ space: Space.md }) {
          this.askCard()
          this.turnsCard()
          this.capabilityCard()
          this.usageCard()
        }
        .width('100%')
      }
    }
  }

  @Builder
  answerBanner() {
    Banner({
      title: '回答不在这台设备上',
      text: '鸿蒙端不提供跨应用问答浮窗或选区读取。这一页负责把问题转成干净文本，回答交给桌面端或你常用的模型客户端。',
      tone: 'accent',
      action: '去设置模型',
      actionSymbol: 'settings',
      onAction: () => Nav.go(Nav.SETTINGS)
    })
  }

  @Builder
  askCard() {
    Surface({ inset: Space.md }) {
      Column({ space: Space.sm }) {
        SectionTitle({ title: '语音提问', hint: '转写在本机完成后直接落到输入框' })
        InputField({
          label: '问题',
          placeholder: '说一句话，或直接打字',
          value: this.question,
          multiline: true,
          onInput: (value: string) => {
            this.question = value;
          }
        })
        Flex({ wrap: FlexWrap.Wrap, justifyContent: FlexAlign.Start }) {
          PrimaryButton({
            label: this.phaseLabel(),
            usable: !this.busy && this.phase !== 'processing',
            onTap: () => {
              this.dictate();
            }
          })
          TonalButton({
            label: '复制问题',
            symbol: 'copy',
            usable: this.question.length > 0,
            onTap: () => {
              this.copyQuestion();
            }
          })
          TextButton({
            label: '清空',
            tone: 'quiet',
            usable: this.question.length > 0 && !this.busy,
            onTap: () => {
              this.question = '';
            }
          })
        }
        .width('100%')
      }
      .width('100%')
    }
  }

  @Builder
  turnsCard() {
    Group() {
      Column() {
        Row() {
          SectionTitle({ title: '本次会话', hint: '只留在这一页，离开就清空' })
        }
        .width('100%')
        .padding({ left: Space.md, right: Space.md, top: Space.sm, bottom: Space.xxs })

        if (this.turns.length === 0) {
          EmptyHint({ symbol: 'qa', title: '还没有提问记录', hint: '点「开始说话」，转写结果会留在这里' })
        } else {
          ForEach(this.turns, (turn: QaTurn, index: number) => {
            RowItem({
              title: Fmt.preview(turn.text, 44),
              subtitle: Fmt.relative(turn.at),
              value: '复制',
              showDivider: index < this.turns.length - 1,
              onTap: () => {
                this.question = turn.text;
                Api.copyText(turn.text);
                notify('已复制');
              }
            })
          }, (turn: QaTurn) => turn.key)
        }
      }
      .width('100%')
    }
  }

  @Builder
  capabilityCard() {
    Group() {
      Column() {
        Row() {
          SectionTitle({ title: '平台能力', hint: '能力表来自 Rust Core' })
        }
        .width('100%')
        .padding({ left: Space.md, right: Space.md, top: Space.sm, bottom: Space.xxs })

        RowItem({
          title: '平台',
          value: this.capabilities.platform,
          showDivider: true
        })
        RowItem({
          title: '跨应用浮窗与选区',
          subtitle: '桌面端的「问任何问题」面板依赖的能力',
          value: this.capabilities.supportsOverlay === true ? '支持' : '不支持',
          showDivider: true
        })
        RowItem({
          title: '语音编辑',
          value: this.capabilities.supportsVoiceEdit === true ? '支持' : '不支持',
          showDivider: true
        })
        RowItem({
          title: '应用内听写',
          value: this.capabilities.supportsInAppDictation === true ? '可用' : '不可用',
          showDivider: true
        })
        RowItem({
          title: '回答来源',
          subtitle: '这一页只负责提问文本',
          value: '桌面端 / 外部模型',
          showDivider: false
        })
      }
      .width('100%')
    }
  }

  @Builder
  usageCard() {
    Surface({ tone: 'alt', inset: Space.md }) {
      Column({ space: Space.xs }) {
        SectionTitle({ title: '推荐流程' })
        Text('说一句话 → 转写结果落进输入框 → 复制，粘到你常用的模型客户端；也可以回桌面端用浮窗直接提问。')
          .fontSize(Type.label)
          .lineHeight(Leading.body)
          .fontColor(Palette.text2())
          .width('100%')
      }
      .width('100%')
    }
  }
}
