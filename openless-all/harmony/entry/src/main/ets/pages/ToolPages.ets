import { common } from '@kit.AbilityKit';
import { curves, LengthMetrics } from '@kit.ArkUI';
import { DictationInbox } from '../common/DictationInbox';
import { TranslationTargets } from '../common/TranslationTargets';
import { Fmt } from '../common/Format';
import { Labels } from '../common/Labels';
import { Layout, Leading, Palette, Radius, Size, Space, Type } from '../common/Theme';
import {
  Banner,
  CardPressModifier,
  PressFeedback,
  CheckMark,
  IconButton,
  EmptyHint,
  ErrorNote,
  Group,
  InputField,
  PageScaffold,
  PrimaryButton,
  RowItem,
  SearchField,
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
import { Api } from '../data/Api';
import { Channel, PlatformCapabilities, SettingsSnapshot, TranslationConfig, TranslationLanguage, UserPreferences } from '../data/Types';

/** Chinese/English search aliases for common language codes only. Lookup uses
 * the primary subtag of TranslationLanguage.code (e.g. zh-CN -> zh); matching
 * itself only ever reads the real `code` and `nativeName` fields. */
interface LanguageAliasEntry {
  code: string;
  aliases: string[];
}

const LANGUAGE_ALIASES: LanguageAliasEntry[] = [
  { code: 'zh', aliases: ['中文', '简体中文', '繁體中文', '繁体中文', '汉语', 'chinese', 'mandarin'] },
  { code: 'en', aliases: ['英语', '英文', 'english'] },
  { code: 'ja', aliases: ['日语', '日文', 'japanese', '日本語'] },
  { code: 'ko', aliases: ['韩语', '韩文', 'korean', '한국어'] },
  { code: 'fr', aliases: ['法语', '法文', 'french', 'français'] },
  { code: 'de', aliases: ['德语', '德文', 'german', 'deutsch'] },
  { code: 'es', aliases: ['西班牙语', '西班牙文', 'spanish', 'español'] },
  { code: 'ru', aliases: ['俄语', '俄文', 'russian', 'русский'] },
  { code: 'pt', aliases: ['葡萄牙语', '葡萄牙文', 'portuguese', 'português'] },
  { code: 'it', aliases: ['意大利语', '意大利文', 'italian', 'italiano'] },
  { code: 'ar', aliases: ['阿拉伯语', '阿拉伯文', 'arabic', 'العربية'] },
  { code: 'hi', aliases: ['印地语', '印地文', 'hindi', 'हिन्दी'] }
];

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
  @State private pickerQuery: string = '';
  @State private pickerCloseReady: boolean = false;
  @StorageLink('overlayBackRequest') @Watch('onPickerBack') private overlayBackRequest: number = 0;
  @State private draftTarget: string = '';
  @State private targets: string[] = [];
  @State private outputOpen: boolean = false;
  @State private pickerError: string = '';
  @State private loaded: boolean = false;
  @State private modelStatus: string = '加载中…';
  private viewActive: boolean = false;
  private generation: number = 0;
  @State private error: string = '';
  @State private busy: boolean = false;
  @State private query: string = '';
  @State private searchExpanded: boolean = false;
  @State private translationScrolled: boolean = false;
  private translationScroller: Scroller = new Scroller();
  @State private draggingLanguage: string = '';
  @State private dragOffset: number = 0;
  @StorageLink('reduceMotion') private reduceMotion: boolean = false;
  @State private editing: boolean = false;
  @State private editPress: PressFeedback = new PressFeedback();

  aboutToAppear(): void {
    this.viewActive = true;
    this.reload();
  }

  aboutToDisappear(): void {
    this.viewActive = false;
    this.generation++;
    this.pickerOpen = false;
    this.outputOpen = false;
  }

  private async reload(): Promise<void> {
    const generation: number = ++this.generation;
    try {
      const config: TranslationConfig = await Api.translationConfig();
      const snapshot: SettingsSnapshot = await Api.settings();
      if (!this.viewActive || generation !== this.generation) return;
      const context = this.getUIContext().getHostContext() as common.UIAbilityContext;
      const targets: string[] = await TranslationTargets.load(context, config);
      if (!this.viewActive || generation !== this.generation) return;
      this.targets = targets;
      this.config = config;
      this.prefs = snapshot.preferences;
      this.loaded = true;
      this.error = '';
      try {
        const active = (await Api.credentialStatus()).activeLlmProvider ?? '';
        const channels: Channel[] = active ? await Api.channels('llm') : [];
        if (!this.viewActive || generation !== this.generation) return;
        const channel: Channel | undefined = channels.find((item: Channel) => item.id === active && item.enabled);
        this.modelStatus = channel?.name || (active ? '激活渠道不可用' : '尚未配置');
        if (channel !== undefined) {
          try {
            const model: string = (await Api.readCredential('ark.model_id', channel.id)) ?? '';
            if (this.viewActive && generation === this.generation && model.trim().length > 0) this.modelStatus = model;
          } catch (_) { /* Retain the real channel name if its optional model id cannot be read. */ }
        }
      } catch (_) {
        if (this.viewActive && generation === this.generation) this.modelStatus = '暂时无法读取';
      }
    } catch (error) {
      if (this.viewActive && generation === this.generation) this.error = (error as Error).message;
    }
  }

  private hasDefaultTarget(): boolean {
    return this.config.targetLanguage.length > 0;
  }

  private targetName(): string {
    return this.config.targetLanguage || '请先添加目标语言';
  }

  private toggleEditing(): void {
    if (this.busy || !this.loaded || !this.config.writable) return;
    this.editing = !this.editing;
  }

  private widePicker(): boolean { return !this.phoneLayout && (this.bp === Layout.LG || this.bp === Layout.XL); }

  private onPickerDisappear(): void {
    this.pickerOpen = false;
    this.pickerQuery = '';
    Nav.releaseOverlay('translation-picker');
  }

  private onPickerBack(): void {
    if (this.pickerOpen && Nav.ownsOverlay('translation-picker')) this.cancelPicker();
  }

  private openPicker(clear: boolean = false): void {
    if (this.busy || !this.loaded || !this.config.writable || this.pickerOpen || Nav.ownsOverlay('translation-picker')) return;
    this.draftTarget = clear ? '' : this.config.targetLanguage;
    this.outputOpen = false;
    this.getUIContext().getFocusController().clearFocus();
    this.pickerError = '';
    this.pickerQuery = '';
    Nav.acquireOverlay('translation-picker');
    this.pickerOpen = true;
  }

  private cancelPicker(): void {
    if (this.busy) return;
    this.pickerOpen = false;
    this.pickerQuery = '';
    this.draftTarget = this.config.targetLanguage;
    this.pickerError = '';
  }

  private validDraft(): boolean {
    return this.draftTarget === '' || this.config.catalog.some((language: TranslationLanguage) => language.nativeName === this.draftTarget);
  }

  private async saveTarget(after: string[] = this.targets, keepSheet: boolean = false): Promise<void> {
    if (this.busy || !this.config.writable || !this.validDraft()) return;
    const target: string = this.draftTarget;
    if (target === this.config.targetLanguage) {
      this.outputOpen = false;
      return;
    }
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
      await this.saveShortlist(after);
      this.error = '';
      if (!keepSheet) this.outputOpen = false;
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

  private async saveShortlist(names: string[]): Promise<void> {
    const context = this.getUIContext().getHostContext() as common.UIAbilityContext;
    await TranslationTargets.save(context, names);
    if (this.viewActive) this.targets = names;
  }

  private async toggleLanguage(name: string, removing: boolean = false): Promise<void> {
    if (this.busy || !this.config.writable || !this.viewActive ||
      !this.config.catalog.some((item: TranslationLanguage) => item.nativeName === name)) return;
    const selected: boolean = this.targets.indexOf(name) >= 0;
    if (selected && this.targets.length <= 1 && !removing) {
      this.pickerError = '至少保留一项目标语言';
      return;
    }
    const after: string[] = selected ? this.targets.filter((item: string) => item !== name) : this.targets.concat([name]);
    this.pickerError = '';
    if (this.config.targetLanguage === '' || (selected && this.config.targetLanguage === name)) {
      this.draftTarget = after[0] ?? '';
      if (this.draftTarget === this.config.targetLanguage) {
        this.busy = true;
        try { await this.saveShortlist(after); }
        catch (error) { this.pickerError = (error as Error).message; }
        finally { this.busy = false; }
      } else { await this.saveTarget(after, true); }
    } else {
      this.busy = true;
      try { await this.saveShortlist(after); }
      catch (error) { this.pickerError = (error as Error).message; }
      finally { this.busy = false; }
    }
  }

  private async moveLanguage(name: string, offsetY: number): Promise<void> {
    if (!this.editing || this.busy || !this.config.writable) return;
    const visible = this.visibleLanguages();
    const from = visible.indexOf(name);
    const to = Math.max(0, Math.min(visible.length - 1, from + Math.round(offsetY / 52)));
    if (from < 0 || from === to) return;
    visible.splice(from, 1);
    visible.splice(to, 0, name);
    let next: number = 0;
    const ordered = this.targets.map((item: string) => visible.includes(item) ? visible[next++] : item);
    this.busy = true;
    try { await this.saveShortlist(ordered); }
    catch (error) { this.error = (error as Error).message; }
    finally { this.busy = false; }
  }

  private chooseOutput(name: string): void {
    this.draftTarget = name;
    this.saveTarget();
  }

  private visibleLanguages(): string[] {
    const needle: string = this.query.trim().toLowerCase();
    return this.targets.filter((name: string) => {
      const language = this.config.catalog.find((item: TranslationLanguage) => item.nativeName === name);
      return language !== undefined ? this.languageMatches(language, needle) :
        name.toLowerCase().indexOf(needle) >= 0;
    });
  }

  private visibleCatalog(): TranslationLanguage[] {
    const needle: string = this.pickerQuery.trim().toLowerCase();
    return this.config.catalog.filter((language: TranslationLanguage) => this.languageMatches(language, needle));
  }

  /** Matches a needle against the real TranslationLanguage fields (`code`
   *  and `nativeName`) plus the small alias table above for common codes, so
   *  users can search by code, the displayed native name, or a Chinese/English
   *  name alike. Needle and fields are trim/lowercase-normalized here so the
   *  check is correct regardless of how the caller prepared the needle. */
  private languageMatches(language: TranslationLanguage, needle: string): boolean {
    const normalizedNeedle: string = needle.trim().toLowerCase();
    if (normalizedNeedle.length === 0) return true;
    const code: string = language.code.trim().toLowerCase();
    if (code.indexOf(normalizedNeedle) >= 0) return true;
    if (language.nativeName.trim().toLowerCase().indexOf(normalizedNeedle) >= 0) return true;
    const separator: number = code.indexOf('-');
    const underscore: number = code.indexOf('_');
    let primaryEnd: number = code.length;
    if (separator >= 0) primaryEnd = Math.min(primaryEnd, separator);
    if (underscore >= 0) primaryEnd = Math.min(primaryEnd, underscore);
    const primary: string = code.substring(0, primaryEnd);
    const entry: LanguageAliasEntry | undefined =
      LANGUAGE_ALIASES.find((item: LanguageAliasEntry) => item.code === primary);
    if (entry === undefined) return false;
    return entry.aliases.some((alias: string) => alias.trim().toLowerCase().indexOf(normalizedNeedle) >= 0);
  }

  private finishDrag(): void {
    this.draggingLanguage = '';
    this.dragOffset = 0;
  }

  private setSearchExpanded(expanded: boolean): void {
    if (this.searchExpanded === expanded) return;
    // Animate both the weighted capsule and the trailing slot in one layout pass.
    this.getUIContext().animateTo({ duration: this.reduceMotion ? 0 : 340,
      curve: curves.cubicBezierCurve(0.32, 0.72, 0, 1) }, () => {
      this.searchExpanded = expanded;
    });
  }

  private closeSearch(): void {
    this.query = '';
    this.setSearchExpanded(false);
    this.getUIContext().getFocusController().clearFocus();
  }

  build() {
    Column({ space: Space.sm }) {
      Row({ space: Space.sm }) {
        IconButton({ symbol: 'chevron_left', onTap: () => Nav.back() }).accessibilityText('返回')
        Text('翻译').fontSize(17).fontWeight(600).textAlign(TextAlign.Center).layoutWeight(1)
          .fontColor($r('app.color.subpage_ink')).opacity(this.translationScrolled ? 1 : 0)
          .translate({ y: this.translationScrolled ? 0 : 4 })
          .animation({ duration: this.reduceMotion ? 0 : 210, curve: Curve.EaseOut })
          .accessibilityLevel(this.translationScrolled ? 'yes' : 'no')
        if (!this.loaded && this.error.length === 0) {
          LoadingProgress().width(20).height(20).color(Palette.accent()).accessibilityText('正在加载翻译配置')
        }
        Button({ type: ButtonType.Circle }) {
          Stack() {
            Image($r('app.media.edit_pencil')).width(18).height(18).fillColor($r('app.color.subpage_ink'))
              .opacity(this.editing ? 0 : 1).animation({ duration: this.reduceMotion ? 0 : 180, curve: Curve.EaseOut })
              .rotate({ angle: this.editing ? 90 : 0 })
              .scale({ x: this.editing ? 0.45 : 1, y: this.editing ? 0.45 : 1 })
              .animation({ duration: this.reduceMotion ? 0 : 280, curve: curves.cubicBezierCurve(0.2, 1.45, 0.35, 1) })
            Image($r('app.media.translation_close')).width(18).height(18).fillColor($r('app.color.subpage_ink'))
              .opacity(this.editing ? 1 : 0)
              .animation({ duration: this.reduceMotion ? 0 : 180, curve: Curve.EaseOut })
              .rotate({ angle: this.editing ? 0 : -90 })
              .scale({ x: this.editing ? 1 : 0.45, y: this.editing ? 1 : 0.45 })
              .animation({ duration: this.reduceMotion ? 0 : 280, curve: curves.cubicBezierCurve(0.2, 1.45, 0.35, 1) })
          }.accessibilityLevel('no')
        }.width(44).height(44).stateEffect(false)
          // Same glass-nav-btn answer as every toolbar icon: hover lifts, press pops.
          .backgroundColor(this.editPress.glassFill())
          .scale({ x: this.editPress.glassScale(), y: this.editPress.glassScale() })
          .onTouch((event: TouchEvent) => this.editPress.touch(this.getUIContext(), event, '', 1.06))
          .onHover((inside: boolean) => this.editPress.hover(this.getUIContext(), inside))
          .animation({ duration: this.reduceMotion ? 0 : 140, curve: Curve.EaseOut })
          .borderWidth(0.75).borderColor(Palette.glassEdge())
          .id('translation-edit').accessibilityText(this.editing ? '完成编辑' : '编辑目标语言')
          .enabled(!this.busy && this.loaded && this.config.writable)
          .onClick(() => this.toggleEditing())
      }.width('100%').height(52)
      if (this.error.length > 0) {
        ErrorNote({ message: this.error, onRetry: () => this.reload() })
      }
      Scroll(this.translationScroller) {
        Column({ space: 14 }) {
          Text('翻译').fontSize(Type.pageTitle).fontWeight(FontWeight.Bold).fontColor($r('app.color.subpage_ink')).width('100%')
          Column({ space: 8 }) {
          this.translationHeading('输出语言')
          Group({ fill: 'sky', flat: true }) {
            Column() {
              Button({ type: ButtonType.Normal }) {
                Row() {
                Text('默认输出语言').fontSize(Type.body).fontColor($r('app.color.subpage_ink')).layoutWeight(1)
                Text(this.targetName()).fontSize(Type.body).fontWeight(FontWeight.Medium)
                  .fontColor(this.hasDefaultTarget() ? Palette.accent() : $r('app.color.subpage_tertiary'))
                SymbolGlyph(symbolOf('chevron_down')).fontSize(14)
                  .fontColor([this.hasDefaultTarget() ? Palette.accent() : $r('app.color.subpage_tertiary')])
                }.width('100%')
              }.width('100%').constraintSize({ minHeight: 52 }).padding({ left: Space.md, right: Space.md })
                .backgroundColor(Color.Transparent).borderRadius(Radius.pill)
                .id('translation-default-language').accessibilityText('默认输出语言：' + this.targetName())
                .enabled(!this.busy && this.loaded && this.config.writable)
                .onClick(() => { if (this.targets.length === 0) this.openPicker(); else this.outputOpen = !this.outputOpen; })
                .bindPopup(this.outputOpen, { builder: this.outputMenu, placement: Placement.BottomRight,
                  width: 192, radius: 22, popupColor: Palette.card(), enableArrow: false,
                  shadow: { radius: 16, offsetY: 4, color: '#14111827' },
                  autoCancel: true, onStateChange: (event) => { this.outputOpen = event.isVisible; } })
            }.width('100%')
          }
          Text('仅在翻译时未指定目标语言的情况下使用。设置默认语言不会自动开启翻译。')
            .fontSize(Type.caption).fontColor(Palette.text3()).width('100%')
          }.width('100%')
          Column({ space: 8 }) {
          this.translationHeading('目标语言')
          Group({ fill: 'sky', flat: true }) {
            Column() {
              ForEach(this.visibleLanguages(), (language: string, index: number) => {
                Row() {
                  Button({ type: ButtonType.Circle }) {
                    Row().width(12).height(2.4).borderRadius(1.5).backgroundColor(Color.White)
                  }.width(this.editing ? 22 : 0).height(22).backgroundColor($r('app.color.subpage_danger'))
                    .margin({ right: this.editing ? 10 : 0 })
                    .animation({ duration: this.reduceMotion ? 0 : 280, curve: curves.cubicBezierCurve(0.32, 0.72, 0, 1) })
                    .opacity(this.editing ? 1 : 0).animation({ duration: this.reduceMotion ? 0 : 180, curve: Curve.EaseOut })
                    .scale({ x: this.editing ? 1 : 0.5, y: this.editing ? 1 : 0.5 })
                    .animation({ duration: this.reduceMotion ? 0 : 300, curve: curves.cubicBezierCurve(0.2, 1.45, 0.35, 1) })
                    .accessibilityLevel(this.editing ? 'yes' : 'no-hide-descendants')
                    .accessibilityText('移除' + language).enabled(this.editing && !this.busy)
                    .onClick(() => this.toggleLanguage(language, true))
                  Text(language).fontSize(Type.body).fontColor($r('app.color.subpage_ink')).layoutWeight(1)
                  Column({ space: 1.1 }) {
                    ForEach([0, 1, 2], () => {
                      Row().width(10.6).height(1.23).borderRadius(1).backgroundColor($r('app.color.subpage_tertiary'))
                    })
                  }.width(this.editing ? 20 : 0).height(44).justifyContent(FlexAlign.Center)
                    .animation({ duration: this.reduceMotion ? 0 : 280, curve: curves.cubicBezierCurve(0.32, 0.72, 0, 1) })
                    .opacity(this.editing ? 1 : 0).animation({ duration: this.reduceMotion ? 0 : 180, curve: Curve.EaseOut })
                    .clip(true).enabled(this.editing && !this.busy)
                    .scale({ x: this.editing ? 1 : 0.5, y: this.editing ? 1 : 0.5 })
                    .animation({ duration: this.reduceMotion ? 0 : 300, curve: curves.cubicBezierCurve(0.2, 1.45, 0.35, 1) })
                    .accessibilityLevel(this.editing ? 'yes' : 'no-hide-descendants').accessibilityText('拖动排序' + language)
                    .priorityGesture(PanGesture({ direction: PanDirection.Vertical })
                      .onActionStart(() => { this.draggingLanguage = language; })
                      .onActionUpdate((event: GestureEvent) => { this.dragOffset = event.offsetY; })
                      .onActionCancel(() => this.finishDrag())
                      .onActionEnd((event: GestureEvent) => {
                        this.finishDrag();
                        this.moveLanguage(language, event.offsetY);
                      }))
                }.width('100%').constraintSize({ minHeight: 52 }).padding({ left: Space.md, right: Space.md })
                  .translate({ y: this.draggingLanguage === language ? this.dragOffset : 0 })
                  .zIndex(this.draggingLanguage === language ? 1 : 0)
                  .backgroundColor(this.draggingLanguage === language ? Palette.card() : Color.Transparent)
                  .border({ width: { bottom: this.query.trim() && index === this.visibleLanguages().length - 1 ? 0 : 0.5 }, color: $r('app.color.subpage_separator') })
                  .enabled(!this.busy && this.config.writable)
              }, (language: string) => language)
              if (!this.query.trim()) {
                Button({ type: ButtonType.Normal }) {
                  Row({ space: Space.xs }) {
                    SymbolGlyph(symbolOf('add')).fontSize(Size.iconSmall).fontColor([Palette.accent()])
                    Text('添加语言').fontSize(Type.body).fontWeight(FontWeight.Medium).fontColor(Palette.accent())
                  }.width('100%')
                }.constraintSize({ minHeight: 52 }).width('100%').padding({ left: 16, right: 16 })
                  .backgroundColor(Color.Transparent).stateEffect(false)
                  .attributeModifier(new CardPressModifier(1, false))
                  .id('translation-add-language').accessibilityText('添加目标语言')
                  .enabled(!this.busy && this.loaded && this.config.writable).onClick(() => this.openPicker())

              }
              if (this.visibleLanguages().length === 0) {
                EmptyHint({ symbol: 'translation', title: this.query.trim() ? '未找到相关目标语言' : '暂未添加目标语言',
                  hint: this.query.trim() ? '换个关键词试试' : '添加语言后即可用于翻译听写' })
              }
            }.width('100%')
          }
          }.width('100%')

          if (this.hasDefaultTarget() && !this.config.effective) {
            Text('默认输出语言与唯一工作语言相同，使用该默认语言时不会翻译').fontSize(Type.caption).fontColor(Palette.text3()).width('100%')
          }
          Column({ space: 8 }) {
          this.translationHeading('模型')
          Group({ fill: 'sky', flat: true }) {
            Button({ type: ButtonType.Normal }) {
              Row({ space: 6 }) {
                Text('翻译模型').fontSize(Type.body).fontColor($r('app.color.subpage_ink')).layoutWeight(1)
                Text(this.modelStatus).fontSize(Type.body).fontColor($r('app.color.subpage_secondary')).maxLines(1)
                  .textOverflow({ overflow: TextOverflow.Ellipsis }).constraintSize({ maxWidth: '50%' })
                SymbolGlyph(symbolOf('chevron')).fontSize(Size.iconSmall).fontColor([Palette.text2()])
              }.width('100%')
            }.width('100%').constraintSize({ minHeight: 52 }).padding({ left: 16, right: 16 })
              .backgroundColor(Color.Transparent).onClick(() => {
                this.closeSearch();
                Nav.go('settings-advanced');
              })
          }
          }.width('100%')
        }.width('100%').padding({ top: Space.xs, bottom: Layout.dockClearance(this.navBarBottomVp, this.bp) })
      }.width('100%').layoutWeight(1).align(Alignment.Top).scrollBar(BarState.Off).edgeEffect(EdgeEffect.Spring).clip(true)
        .onDidScroll(() => { this.translationScrolled = this.translationScroller.currentOffset().yOffset > 20; })
      MarketSearchBar({ placeholder: '搜索目标语言…', value: $query, expanded: this.searchExpanded,
        inputId: 'translation-search-input', closeId: 'translation-search-close',
        onExpand: () => this.setSearchExpanded(true),
        onInput: (value: string) => { this.query = value; },
        onClose: () => this.closeSearch() })
        .width('100%').height(64).flexShrink(0)
      Row().width(0).height(0).hitTestBehavior(HitTestMode.None)
        .bindSheet($$this.pickerOpen, this.languagePicker, {
          height: '75%', showClose: false, dragBar: false,
          preferType: this.widePicker() ? SheetType.CENTER : SheetType.BOTTOM, width: this.widePicker() ? 568 : '100%',
          radius: LengthMetrics.vp(Radius.settingsSheet), backgroundColor: Palette.card(),
          onWillDismiss: (action: DismissSheetAction) => { if (!this.busy) action.dismiss(); },
          onAppear: () => { this.pickerCloseReady = true; },
          onWillDisappear: () => { this.pickerCloseReady = false; },
          onDisappear: () => this.onPickerDisappear()
        })
    }.width('100%').height('100%').padding({ left: Space.md, right: Space.md })
  }

  @Builder
  translationHeading(title: string) {
    Text(title).fontSize(13).fontWeight(FontWeight.Medium).fontColor($r('app.color.subpage_secondary'))
      .width('100%').padding({ left: 16 })
  }

  @Builder
  outputMenu() {
    Column({ space: 2 }) {
      ForEach(this.targets, (name: string) => {
        Button({ type: ButtonType.Normal }) {
          Row() {
            Text(name).fontSize(Type.label).fontWeight(FontWeight.Medium).layoutWeight(1)
              .fontColor(this.config.targetLanguage === name ? Palette.accent() : Palette.text1())
            if (this.config.targetLanguage === name) {
              CheckMark({ iconSize: Type.label, ink: Palette.accent() })
            }
          }.width('100%')
        }.width('100%').height(40).padding({ left: 12, right: 12 }).borderRadius(14)
          .backgroundColor(Color.Transparent).enabled(!this.busy)
          .accessibilityText('选择' + name).onClick(() => this.chooseOutput(name))
      }, (name: string) => name)
      if (this.pickerError.length > 0) {
        Text(this.pickerError).fontSize(Type.caption).fontColor(Palette.danger())
      }
    }.width('100%').padding(6)
  }

  @Builder
  languagePicker() {
    Column({ space: 16 }) {
      Row().width(36).height(4).backgroundColor(Palette.line()).borderRadius(2)
      Row() {
        Button({ type: ButtonType.Circle }) {
          Image($r('app.media.subpage_close')).width(18).height(18)
            .rotate({ angle: this.pickerCloseReady ? 0 : -45, centerX: '50%', centerY: '50%', z: 1 })
            .animation({ duration: this.reduceMotion ? 0 : 340, curve: curves.cubicBezierCurve(0.2, 1.45, 0.35, 1) })
        }.width(44).height(44).backgroundColor(Palette.cardAlt()).accessibilityText('关闭')
          .attributeModifier(new CardPressModifier(1, false, 0.93, 0.90))
          .enabled(!this.busy).onClick(() => this.cancelPicker())
        Text('添加目标语言').fontSize(Type.body).fontWeight(FontWeight.Bold).fontColor(Palette.text1())
          .layoutWeight(1).textAlign(TextAlign.Center)
        Row().width(44).height(44)
      }.width('100%')
      SearchField({ value: this.pickerQuery, placeholder: '搜索可添加的语言…',
        onInput: (value: string) => { this.pickerQuery = value; } })
        .id('translation-picker-search')
      Grid() {
        ForEach(this.visibleCatalog(), (language: TranslationLanguage) => {
          GridItem() {
            Button({ type: ButtonType.Normal }) {
              Row({ space: 8 }) {
                Text(language.nativeName).fontSize(Type.languageTile).fontWeight(FontWeight.Medium)
                  .fontColor(this.targets.indexOf(language.nativeName) >= 0 ? Palette.accent() : $r('app.color.subpage_ink'))
                  .layoutWeight(1).maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
                Row() {
                  if (this.targets.indexOf(language.nativeName) >= 0) {
                    CheckMark({ iconSize: 13 })
                  }
                }.width(22).height(22).borderRadius(11).justifyContent(FlexAlign.Center)
                  .backgroundColor(this.targets.indexOf(language.nativeName) >= 0 ? Palette.accent() : Color.Transparent)
                  .border({ width: 1.5, radius: 11, color: this.targets.indexOf(language.nativeName) >= 0 ? Palette.accent() : $r('app.color.subpage_separator') })
                  .scale({ x: this.targets.includes(language.nativeName) ? 1.04 : 1, y: this.targets.includes(language.nativeName) ? 1.04 : 1 })
                  .animation({ duration: this.reduceMotion ? 0 : 260, curve: curves.cubicBezierCurve(0.2, 1.45, 0.35, 1) })
                  .clip(true)
              }.width('100%')
            }.width('100%').height(54).padding({ left: 12, right: 12 }).borderRadius(Radius.smallCard)
              .backgroundColor(this.targets.includes(language.nativeName) ? $r('app.color.subpage_soft') : $r('app.color.subpage_tile'))
              .border({ width: 1, radius: 16, color: this.targets.includes(language.nativeName) ? $r('app.color.subpage_edge') : Palette.surfaceEdge() })
              .animation({ duration: this.reduceMotion ? 0 : 160, curve: Curve.EaseOut })
              .clip(true)
              .attributeModifier(new CardPressModifier(1, false, 0.95, 0.95)).stateEffect(false)
              .enabled(!this.busy).accessibilityText(language.nativeName + (this.targets.indexOf(language.nativeName) >= 0 ? '，已勾选' : '，未勾选'))
              .onClick(() => this.toggleLanguage(language.nativeName))
          }.borderRadius(Radius.smallCard).clip(true)
        }, (language: TranslationLanguage) => language.code)
      }.columnsTemplate('1fr 1fr').columnsGap(10).rowsGap(10).scrollBar(BarState.Off)
        .layoutWeight(1).width('100%')
      if (this.visibleCatalog().length === 0) {
        EmptyHint({ symbol: 'translation', title: '未找到相关目标语言', hint: '换个关键词试试' })
      }
      if (this.pickerError.length > 0) {
        Text(this.pickerError).fontSize(Type.caption).fontColor(Palette.danger()).width('100%')
      }
    }.width('100%').height('100%').padding(16).borderRadius(Radius.settingsSheet).clip(true)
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
  private pageActive: boolean = false;
  private pageGeneration: number = 0;
  private dictationSession: string = '';

  aboutToAppear(): void {
    this.pageActive = true;
    this.pageGeneration++;
    this.loadCapabilities();
    this.acceptDictation(this.pageGeneration);
  }

  aboutToDisappear(): void {
    this.pageActive = false;
    this.pageGeneration++;
    if (this.dictationSession.length > 0) Api.cancelDictation(this.dictationSession).catch(() => {});
    this.dictationSession = '';
    this.busy = false;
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
    if (this.busy || !this.pageActive) return;
    const generation = this.pageGeneration;
    this.busy = true;
    this.error = '';
    try {
      if (this.phase === 'idle' || this.dictError.length > 0) {
        const session = DictationInbox.session('qa');
        this.dictationSession = session;
        const context = this.getUIContext().getHostContext() as common.UIAbilityContext;
        if (context === undefined) throw new Error('应用上下文未就绪');
        const starting = Api.startDictation(session);
        this.receiveDictation(session, generation, context);
        await starting;
      } else {
        await Api.stopDictation(this.dictationSession);
      }
    } catch (error) {
      if (this.pageActive && generation === this.pageGeneration) this.error = (error as Error).message;
    } finally {
      if (this.pageActive && generation === this.pageGeneration) this.busy = false;
    }
  }

  private async receiveDictation(session: string, generation: number, context: common.UIAbilityContext): Promise<void> {
    try {
      const voice = await Api.takeDictationCompletion(session);
      const text: string = voice.polishedText || voice.rawText;
      if (text.length === 0) return;
      await DictationInbox.append(context, 'qa', text);
      if (this.pageActive && generation === this.pageGeneration && session === this.dictationSession) {
        await this.acceptDictation(generation);
      }
    } catch (error) {
      if (this.pageActive && generation === this.pageGeneration && session === this.dictationSession) this.error = (error as Error).message;
    }
  }

  private async acceptDictation(generation: number): Promise<void> {
    const context = this.getUIContext().getHostContext() as common.UIAbilityContext;
    if (context === undefined) return;
    try {
      await DictationInbox.accept(context, 'qa', (text: string): boolean => {
        if (!this.pageActive || generation !== this.pageGeneration) return false;
        this.question = this.question.length > 0 ? this.question + '\n' + text : text;
        this.pushTurn(text);
        return true;
      });
    } catch (error) {
      if (this.pageActive && generation === this.pageGeneration) this.error = (error as Error).message;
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
