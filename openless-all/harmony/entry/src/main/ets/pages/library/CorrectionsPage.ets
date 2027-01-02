import { CorrectionRuleRow } from '../../components/library/LibraryPresentation';
import { Fmt } from '../../common/Format';
import { LengthMetrics } from '@kit.ArkUI';
import { Layout, Leading, Palette, Radius, Space, Type } from '../../common/Theme';
import {
  EmptyHint,
  ErrorNote,
  Group,
  InputField,
  PageScaffold,
  PrimaryButton,
  SearchField,
  Segmented,
  SettingSwitch,
  SheetTitle,
  Skeleton,
  Surface,
  Tag,
  TextButton,
  TonalButton,
  notify
} from '../../components/Kit';
import { Nav } from '../../components/Nav';
import { Api, PendingCorrection } from '../../data/Api';
import { CorrectionRule } from '../../data/Types';
import { SHEET_ADD, SHEET_DETAIL } from './SheetModes';

const SHEET_SUGGEST: string = 'suggest';
const LIBRARY_FILTERS: string[] = ['全部', '已启用', '已停用'];

@Component
export struct CorrectionsPage {
  @StorageLink('bp') bp: string = 'md';
  @StorageLink('navBarBottomVp') navBarBottomVp: number = 0;
  @StorageLink('phoneLayout') phoneLayout: boolean = true;

  @State private rules: CorrectionRule[] = [];
  @State private pending: PendingCorrection[] = [];
  @State private pattern: string = '';
  @State private replacement: string = '';
  @State private query: string = '';
  @State private filter: number = 0;
  @State private error: string = '';
  @State private loading: boolean = false;
  @State private busy: boolean = false;
  @State private selectedId: string = '';
  @State @Watch('onSheetOwnership') private sheetOpen: boolean = false;
  private onSheetOwnership(): void {
    if (this.sheetOpen) Nav.acquireOverlay('library-sheet');
  }
  @StorageLink('overlayBackRequest') @Watch('onOverlayBack') overlayBackRequest: number = 0;
  private onOverlayBack(): void { if (!this.busy) this.closeSheet(); }
  @State private sheetMode: string = SHEET_ADD;

  private readGeneration: number = 0;
  private viewActive: boolean = false;

  aboutToAppear(): void {
    this.viewActive = true;
    this.reload();
  }

  aboutToDisappear(): void {
    this.viewActive = false;
    this.readGeneration++;
    this.loading = false;
  }

  private isWide(): boolean {
    // Portrait tablets present the phone UI, so they stay single-column too.
    return !this.phoneLayout && (this.bp === Layout.LG || this.bp === Layout.XL);
  }

  private async reload(): Promise<void> {
    if (!this.viewActive) return;
    const generation: number = ++this.readGeneration;
    this.error = '';
    this.loading = true;
    try {
      const rules: CorrectionRule[] = await Api.correctionRules();
      if (generation !== this.readGeneration) return;
      this.rules = rules;
      const pending: PendingCorrection[] = await Api.pendingCorrections();
      if (generation === this.readGeneration) this.pending = pending;
    } catch (error) {
      if (generation === this.readGeneration && !this.error) this.error = (error as Error).message;
    } finally {
      if (generation === this.readGeneration) this.loading = false;
    }
  }

  private filtered(): CorrectionRule[] {
    const needle: string = this.query.trim().toLowerCase();
    const result: CorrectionRule[] = [];
    for (let index = 0; index < this.rules.length; index++) {
      const rule: CorrectionRule = this.rules[index];
      if (this.filter === 1 && rule.enabled !== true) continue;
      if (this.filter === 2 && rule.enabled === true) continue;
      if (needle.length > 0 &&
        (rule.pattern + ' ' + rule.replacement).toLowerCase().indexOf(needle) < 0) continue;
      result.push(rule);
    }
    return result;
  }

  private detailIndex(): number {
    for (let index = 0; index < this.rules.length; index++) {
      if (this.rules[index].id === this.selectedId) return index;
    }
    return -1;
  }

  private detailPattern(): string {
    const index: number = this.detailIndex();
    return index < 0 ? '' : this.rules[index].pattern;
  }

  private detailReplacement(): string {
    const index: number = this.detailIndex();
    return index < 0 ? '' : this.rules[index].replacement;
  }

  private detailEnabled(): boolean {
    const index: number = this.detailIndex();
    return index >= 0 && this.rules[index].enabled === true;
  }

  private detailLearned(): boolean {
    const index: number = this.detailIndex();
    return index >= 0 && this.rules[index].source === 'learned';
  }

  private detailSince(): string {
    const index: number = this.detailIndex();
    if (index < 0) return '';
    return Fmt.relative(this.rules[index].createdAt ?? '');
  }

  private openSheet(mode: string): void {
    if (!this.sheetOpen && Nav.ownsOverlay('library-sheet')) return;
    this.sheetMode = mode;
    this.sheetOpen = true;
  }

  private closeSheet(): void {
    this.sheetOpen = false;
  }

  private selectRule(id: string): void {
    this.selectedId = id;
    if (!this.isWide()) this.openSheet(SHEET_DETAIL);
  }

  private async add(): Promise<void> {
    const pattern: string = this.pattern.trim();
    const replacement: string = this.replacement.trim();
    if (pattern.length === 0) return;
    this.busy = true;
    try {
      await Api.addCorrectionRule(pattern, replacement);
      this.pattern = '';
      this.replacement = '';
      this.closeSheet();
      notify('已添加纠正规则');
      await this.reload();
    } catch (error) {
      const message: string = (error as Error).message;
      this.error = message;
      notify('添加失败：' + message);
    } finally {
      this.busy = false;
    }
  }

  private async setEnabled(enabled: boolean): Promise<void> {
    const id: string = this.selectedId;
    if (id.length === 0) return;
    try {
      await Api.setCorrectionRuleEnabled(id, enabled);
      notify(enabled ? '规则已启用' : '规则已停用');
      await this.reload();
    } catch (error) {
      this.error = (error as Error).message;
      notify('操作失败：' + this.error);
    }
  }

  private async removeSelected(): Promise<void> {
    const id: string = this.selectedId;
    if (id.length === 0) return;
    try {
      await Api.removeCorrectionRule(id);
      this.selectedId = '';
      this.closeSheet();
      notify('已删除规则');
      await this.reload();
    } catch (error) {
      this.error = (error as Error).message;
      notify('删除失败：' + this.error);
    }
  }

  private async acceptSuggestion(id: string): Promise<void> {
    try {
      await Api.acceptCorrection(id);
      notify('已采纳为规则');
      await this.reload();
    } catch (error) {
      this.error = (error as Error).message;
      notify('操作失败：' + this.error);
    }
  }

  private async rejectSuggestion(id: string): Promise<void> {
    try {
      await Api.rejectCorrection(id);
      notify('已忽略该建议');
      await this.reload();
    } catch (error) {
      this.error = (error as Error).message;
      notify('操作失败：' + this.error);
    }
  }

  private async dismissAllSuggestions(): Promise<void> {
    if (this.busy || this.pending.length === 0) return;
    this.busy = true;
    try {
      await Api.dismissSuggestions();
      notify('已忽略全部建议');
      await this.reload();
    } catch (error) {
      this.error = (error as Error).message;
      notify('操作失败：' + this.error);
    } finally {
      this.busy = false;
    }
  }

  build() {
    PageScaffold({
      title: '纠正规则',
      subtitle: this.rules.length.toString() + ' 条规则 · 在润色前替换',
      actionLabel: '新建规则',
      actionSymbol: 'add',
      scrollable: false,
      gap: Space.sm,
      onAction: () => {
        this.pattern = '';
        this.replacement = '';
        this.openSheet(SHEET_ADD);
      }
    }) {
      if (this.error.length > 0) {
        ErrorNote({
          message: this.error,
          onRetry: () => {
            this.reload();
          }
        })
      }
      this.filterRow()
      if (this.isWide()) {
        this.wideBody()
      } else {
        this.narrowBody()
      }
      this.sheetHost()
    }
  }

  @Builder
  filterRow() {
    Column({ space: Space.sm }) {
      SearchField({
        placeholder: '搜索规则，例如错字或正确写法',
        value: this.query,
        onInput: (value: string) => {
          this.query = value;
        }
      })
      Segmented({
        items: LIBRARY_FILTERS,
        selected: this.filter,
        onSelect: (index: number) => {
          this.filter = index;
        }
      })
      Row({ space: Space.sm }) {
        TonalButton({
          label: this.pending.length > 0 ? '学习建议 ' + this.pending.length.toString() : '学习建议',
          symbol: 'sparkles',
          usable: this.pending.length > 0,
          onTap: () => {
            this.openSheet(SHEET_SUGGEST);
          }
        })
      }
      .width('100%')
      .justifyContent(FlexAlign.Start)
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }

  @Builder
  narrowBody() {
    Scroll() {
      Column({ space: Space.sm }) {
        this.listBody()
      }
      .width('100%')
      .padding({ bottom: Layout.dockClearance(this.navBarBottomVp, this.bp) })
    }
    .width('100%')
    .layoutWeight(1)
    .align(Alignment.Top)
    .scrollBar(BarState.Off)
    .edgeEffect(EdgeEffect.Spring)
  }

  @Builder
  wideBody() {
    Row({ space: Space.md }) {
      Column() {
        Scroll() {
          Column({ space: Space.sm }) {
            this.listBody()
          }
          .width('100%')
          .padding({ bottom: Layout.dockClearance(this.navBarBottomVp, this.bp) })
        }
        .width('100%')
        .layoutWeight(1)
        .align(Alignment.Top)
        .scrollBar(BarState.Off)
        .edgeEffect(EdgeEffect.Spring)
      }
      .layoutWeight(5)
      .height('100%')

      Column() {
        if (this.detailIndex() >= 0) {
          Scroll() {
            Surface({ inset: Space.md }) {
              this.detailBody()
            }
          }
          .width('100%')
          .layoutWeight(1)
          .align(Alignment.Top)
          .scrollBar(BarState.Off)
          .edgeEffect(EdgeEffect.Spring)
        } else {
          Surface({ inset: Space.md }) {
            EmptyHint({
              symbol: 'corrections',
              title: '选一条规则',
              hint: '右侧可以启停或删除这条替换规则'
            })
          }
        }
      }
      .layoutWeight(4)
      .height('100%')
    }
    .width('100%')
    .layoutWeight(1)
    .alignItems(VerticalAlign.Top)
  }

  @Builder
  listBody() {
    this.correctionRows(this.filtered())
  }

  @Builder
  correctionRows(rows: CorrectionRule[]) {
    if (this.loading && this.rules.length === 0) {
      Skeleton({ rows: 4 })
    } else if (rows.length === 0) {
      if (this.rules.length === 0) {
        EmptyHint({
          symbol: 'corrections',
          title: '还没有规则',
          hint: '规则越具体越好，避免误伤正常文本'
        })
      } else {
        EmptyHint({
          symbol: 'search',
          title: '没有匹配的规则',
          hint: '换个关键词，或把筛选切回「全部」'
        })
      }
    } else {
      // Same row geometry as 词典: the replacement is the big line and the
      // original pattern sits above it, struck through.
      Group() {
        ForEach(rows, (rule: CorrectionRule, index: number) => {
          CorrectionRuleRow({
            pattern: rule.pattern,
            replacement: rule.replacement,
            source: rule.source === 'learned' ? 'learned' : 'manual',
            isEnabled: rule.enabled === true,
            selected: this.selectedId === rule.id,
            divider: index < rows.length - 1,
            onSelect: () => {
              this.selectRule(rule.id);
            }
          })
        }, (rule: CorrectionRule, index: number) => rule.id + (index === rows.length - 1 ? ':last' : ':row'))
      }
      Text('点按规则可查看来源、启停或删除。')
        .fontSize(Type.caption)
        .lineHeight(Leading.caption)
        .fontColor(Palette.text2())
        .width('100%')
    }
  }

  @Builder
  detailBody() {
    Column({ space: Space.sm }) {
      Column({ space: Space.xs }) {
        Text(this.detailPattern())
          .fontSize(Type.cardTitle)
          .lineHeight(Leading.cardTitle)
          .fontWeight(FontWeight.Medium)
          .fontColor(Palette.text2())
          .decoration({ type: TextDecorationType.LineThrough, color: Palette.text3() })
          .width('100%')
        Text('↓')
          .fontSize(Type.caption)
          .fontColor(Palette.text3())
        Text(this.detailReplacement())
          .fontSize(Type.cardTitle)
          .lineHeight(Leading.cardTitle)
          .fontWeight(FontWeight.Medium)
          .fontColor(Palette.text1())
          .width('100%')
      }
      .width('100%')
      .alignItems(HorizontalAlign.Start)

      Row({ space: Space.xs }) {
        if (this.detailLearned()) {
          Tag({ text: '自动学习', tone: 'accent' })
        } else {
          Tag({ text: '手动添加', tone: 'neutral' })
        }
        Tag({
          text: this.detailEnabled() ? '已启用' : '已停用',
          tone: this.detailEnabled() ? 'success' : 'neutral'
        })
      }
      .width('100%')
      .justifyContent(FlexAlign.Start)

      Text('创建于 ' + this.detailSince())
        .fontSize(Type.caption)
        .lineHeight(Leading.caption)
        .fontColor(Palette.text3())
        .width('100%')

      SettingSwitch({
        label: '启用这条规则',
        hint: '停用后润色阶段会跳过它',
        checked: this.detailEnabled(),
        showDivider: false,
        onToggle: (value: boolean) => {
          this.setEnabled(value);
        }
      })

      Row({ space: Space.sm }) {
        if (!this.isWide()) {
          PrimaryButton({
            label: '完成',
            onTap: () => {
              this.closeSheet();
            }
          })
        }
        TextButton({
          label: '删除规则',
          symbol: 'trash',
          tone: 'danger',
          onTap: () => {
            this.removeSelected();
          }
        })
      }
      .width('100%')
      .justifyContent(FlexAlign.Start)
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }

  @Builder
  addBody() {
    Column({ space: Space.md }) {
      SheetTitle({
        title: '新建规则',
        hint: '把「听错的样子」替换成「正确的写法」'
      })
      InputField({
        label: '错误的写法',
        placeholder: '例如「霍姆式」',
        value: this.pattern,
        onInput: (value: string) => {
          this.pattern = value;
        }
      })
      InputField({
        label: '正确的写法',
        placeholder: '例如「HarmonyOS」',
        value: this.replacement,
        onInput: (value: string) => {
          this.replacement = value;
        }
      })
      Row({ space: Space.sm }) {
        PrimaryButton({
          label: this.busy ? '保存中…' : '添加规则',
          usable: !this.busy && this.pattern.trim().length > 0,
          onTap: () => {
            this.add();
          }
        })
        TextButton({
          label: '取消',
          tone: 'quiet',
          onTap: () => {
            this.closeSheet();
          }
        })
      }
      .width('100%')
      .justifyContent(FlexAlign.End)
    }
    .width('100%')
  }

  @Builder
  suggestionsBody() {
    Scroll() {
    Column({ space: Space.md }) {
      SheetTitle({
        title: '学习建议',
        hint: '模型从历史里发现的重复纠正，采纳后成为规则'
      })
      if (this.pending.length === 0) {
        EmptyHint({
          symbol: 'sparkles',
          title: '暂时没有新建议',
          hint: '多改几处同样的错字，模型会把它提出来'
        })
      } else {
        Column({ space: Space.sm }) {
          Row() {
            TextButton({
              label: '全部忽略',
              tone: 'quiet',
              usable: !this.busy,
              onTap: () => {
                this.dismissAllSuggestions();
              }
            })
          }
          .width('100%')
          .justifyContent(FlexAlign.End)
          ForEach(this.pending, (item: PendingCorrection) => {
            Surface({ inset: Space.sm }) {
              Column({ space: Space.xs }) {
                Text(item.pattern + ' → ' + item.replacement)
                  .fontSize(Type.body)
                  .lineHeight(Leading.body)
                  .fontColor(Palette.text1())
                  .width('100%')
                Row({ space: Space.xs }) {
                  TonalButton({
                    label: '接受',
                    symbol: 'check',
                    onTap: () => {
                      this.acceptSuggestion(item.id);
                    }
                  })
                  TextButton({
                    label: '忽略',
                    tone: 'quiet',
                    onTap: () => {
                      this.rejectSuggestion(item.id);
                    }
                  })
                }
                .width('100%')
                .justifyContent(FlexAlign.Start)
              }
              .width('100%')
              .alignItems(HorizontalAlign.Start)
            }
          }, (item: PendingCorrection) => item.id)
        }
        .width('100%')
      }
    }
    .width('100%')
    }
    .width('100%')
    .scrollBar(BarState.Off)
  }

  @Builder
  sheetBody() {
    Column({ space: Space.md }) {
      if (this.sheetMode === SHEET_ADD) {
        this.addBody()
      } else if (this.sheetMode === SHEET_SUGGEST) {
        this.suggestionsBody()
      } else if (this.sheetMode === SHEET_DETAIL) {
        this.detailBody()
      }
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
    .padding({ left: Space.md, right: Space.md, top: Space.sm, bottom: Space.xl })
  }

  @Builder
  sheetHost() {
    Row()
      .width(0)
      .height(0)
      .bindSheet($$this.sheetOpen, this.sheetBody, {
        preferType: this.isWide() ? SheetType.CENTER : SheetType.BOTTOM,
        width: this.isWide() ? 560 : '100%',
        height: this.isWide() ? SheetSize.FIT_CONTENT : SheetSize.MEDIUM,
        dragBar: true,
        showClose: this.sheetMode !== SHEET_DETAIL,
        radius: LengthMetrics.vp(Radius.sheet),
        onDisappear: () => {
          this.sheetOpen = false;
          Nav.releaseOverlay('library-sheet');
        }
      })
  }
}
