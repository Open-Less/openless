import { inputSession as session, imeStorage } from '../../../inputmethod/InputSession'
import { ImeCameraPreview } from '../ImeCameraPreview'
import type { ImeOcrBlock } from '../../../inputmethod/ImePhotoOcr'
import { ImeTheme } from '../../../inputmethod/ImeTheme'
import { ImeToolIcon } from '../ImeToolIcon'

/**
 * Photo input (Android ImeCameraOcrOverlay parity). Flow:
 *  header(拍照输入 + ✕) → status line → preview-or-placeholder frame with a
 *  big shutter when idle → capture starts the REAL system camera through
 *  ImePhotoCaptureAbility (InputSession.openPhotoCapture) → the captured
 *  JPEG returns via the shared group dir, InputSession.refreshPhotoResult
 *  runs OCR. Show the selected text and retain row toggles when the
 *  photo cannot provide a selectable box for every block.
 *  Re-entering the panel re-checks for a fresh capture automatically.
 */
@Component
export struct PhotoInputPanel {
  @Link panel: string
  @State private availableHeight: number = 0
  @State private availableWidth: number = 0
  @LocalStorageProp('photoPhase') phase: string = 'idle'
  @LocalStorageProp('photoPath') photoPath: string = ''
  @LocalStorageProp('photoStatus') photoStatus: string = ''
  @LocalStorageProp('photoBlocks') blocks: string[] = []
  @LocalStorageProp('photoSelected') selected: number[] = []
  @LocalStorageProp('photoPolished') polished: string = ''
  @LocalStorageProp('photoBusy') busy: boolean = false
  @LocalStorageProp('photoRegions') regions: ImeOcrBlock[] = []
  @LocalStorageProp('photoResultId') resultId: number = 0
  @LocalStorageProp('photoImageSize') imageSize: number[] = []
  @State private rubber: ContainRect = { x: 0, y: 0, width: 0, height: 0 }
  private dragResult: number = -1
  private anchorX: number = 0
  private anchorY: number = 0
  private cancelPhotoDrag(): void {
    this.dragResult = -1
    this.rubber = { x: 0, y: 0, width: 0, height: 0 }
  }
  private startPhotoDrag(event: GestureEvent): void {
    this.cancelPhotoDrag()
    const finger = event.fingerList[0]
    if (!finger || this.busy || !this.hasResult() || !this.hasRegions()) return
    this.dragResult = this.resultId
    this.anchorX = finger.localX - event.offsetX
    this.anchorY = finger.localY - event.offsetY
    this.movePhotoDrag(event)
  }
  private movePhotoDrag(event: GestureEvent): void {
    if (this.dragResult < 0 || this.dragResult !== this.resultId || this.busy) return
    this.rubber = { x: this.anchorX + Math.min(0, event.offsetX), y: this.anchorY + Math.min(0, event.offsetY),
      width: Math.abs(event.offsetX), height: Math.abs(event.offsetY) }
  }
  private endPhotoDrag(event: GestureEvent): void {
    this.movePhotoDrag(event)
    const id = this.dragResult
    const area = this.rubber
    this.cancelPhotoDrag()
    if (id < 0 || id !== this.resultId || this.busy || this.panel !== '拍照输入' || !this.hasResult()) return
    const frame = containRect(this.frameWidth, this.frameHeight, this.imageSize[0], this.imageSize[1])
    const hits = photoDragHits(frame, this.regions, area)
    if (hits.length > 0) session.photoAddBlocks(hits, id)
  }
  @State private frameWidth: number = 0
  @State private frameHeight: number = 0
  private appearance: number = 0
  aboutToAppear(): void {
    const ticket = ++this.appearance
    // The tools branch may briefly build this panel before the parent switches branches.
    setTimeout(() => {
      if (ticket === this.appearance && this.panel === '拍照输入') session.photoPanelMounted()
    }, 0)
  }
  aboutToDisappear(): void { this.appearance++; this.cancelPhotoDrag(); session.closeInlineCamera() }
  private commitPhoto(polish: boolean, resultId: number): () => void {
    const ticket = this.appearance
    const current = (): boolean => ticket === this.appearance && this.panel === '拍照输入' && resultId === this.resultId
    const close = (): void => { this.panel = '' }
    return (): void => {
      if (!current() || this.busy) return
      if (polish) session.photoPolishCommit(current, close, resultId)
      else session.photoCommit(false, current, close, resultId)
    }
  }
  private selectedCount(): number { return this.selected.length }
  private hasResult(): boolean { return this.blocks.length > 0 && (this.phase === 'result' || this.polished !== '') }
  private allSelected(): boolean { return this.blocks.length > 0 && this.selected.length === this.blocks.length }
  private previewUri(): string {
    return this.photoPath ? fileUriOf(this.photoPath) : '';
  }
  private hasRegions(): boolean {
    return this.regions.length === this.blocks.length && this.regions.some((region: ImeOcrBlock): boolean =>
      region.right - region.left > 0.004 && region.bottom - region.top > 0.004);
  }
  private widePhotoResult(): boolean {
    return this.hasResult() && !!this.photoPath && this.availableWidth >= 620 &&
      this.availableHeight >= 184 && this.availableWidth >= this.availableHeight * 1.30
  }
  private needsPhotoRows(): boolean {
    if (!this.photoPath || this.previewHeight() <= 0 || !this.hasRegions()) return true
    // photoBox clips its 18vp minimum target to the actual letterboxed bitmap.
    const frame = containRect(this.frameWidth, this.frameHeight, this.imageSize[0] || 0, this.imageSize[1] || 0)
    if (frame.width < 18 || frame.height < 18) return true
    return this.regions.some((region: ImeOcrBlock): boolean =>
      region.right - region.left <= 0.004 || region.bottom - region.top <= 0.004)
  }
  private previewHeight(): number {
    // Wide pane reserves padding, the selection toolbar and up to two status lines.
    const status = this.photoStatus && !this.photoStatus.startsWith('识别到 ')
    const limit = this.widePhotoResult() ? this.availableHeight - (status ? 94 : 52) :
      photoPreviewHeight(this.availableHeight, this.hasResult(), this.hasRegions());
    if (!this.hasResult() || this.frameWidth <= 0 || !(this.imageSize[0] > 0 && this.imageSize[1] > 0)) return limit;
    return Math.min(limit, Math.max(1, Math.round(this.frameWidth * this.imageSize[1] / this.imageSize[0])));
  }
  private regionRect(region: ImeOcrBlock): ContainRect {
    const frame = containRect(this.frameWidth, this.frameHeight, this.imageSize[0] || 0, this.imageSize[1] || 0);
    return photoBox(frame, region);
  }
  private photoSelection(resultId: number, index?: number): () => void {
    return (): void => {
      if (index === undefined) session.photoSelectAll(resultId);
      else session.photoToggleBlock(index, resultId);
    };
  }
  @Builder
  private photoRegion(region: ImeOcrBlock, index: number, rect: ContainRect, picked: boolean, resultId: number) {
    Row()
      .width(rect.width).height(rect.height)
      .position({ x: rect.x, y: rect.y })
      .borderRadius(4)
      .border({ width: 1.5, color: picked ? $r('app.color.ime_choice_highlight') : '#B3FFFFFF' })
      .backgroundColor(picked ? '#330A58F8' : '#14000000')
      .accessibilityText(region.text + (picked ? '，已选' : '，未选'))
      .enabled(!this.busy).opacity(this.busy ? 0.5 : 1)
      .onClick((event: ClickEvent) => {
        if (this.busy || resultId !== this.resultId || !this.regions[index]) return;
        const frame = containRect(this.frameWidth, this.frameHeight, this.imageSize[0] || 0, this.imageSize[1] || 0);
        const current = photoBox(frame, this.regions[index]);
        if (current.x !== rect.x || current.y !== rect.y || current.width !== rect.width || current.height !== rect.height) return;
        if (event.source !== SourceType.TouchScreen) {
          session.photoToggleBlock(index, resultId);
          return;
        }
        const target = photoHit(frame, this.regions, index, rect.x + event.x, rect.y + event.y);
        if (target >= 0) session.photoToggleBlock(target, resultId);
      })
  }
  build() {
    if (this.phase === 'preview') {
      ImeCameraPreview({
        onPhoto: (path: string, discard: () => void) => {
          if (this.panel === '拍照输入') session.acceptInlinePhoto(path, discard)
          else discard()
        },
        onClose: () => { session.closeInlineCamera(); this.panel = '' },
        onFallback: () => {
          session.closeInlineCamera()
          imeStorage.setOrCreate('photoStatus', '键盘内取景不可用')
          imeStorage.setOrCreate('photoPhase', 'fallback')
        }
      })
    } else if (this.phase === 'recognizing' && this.photoPath) {
      // Keep the full viewfinder area until OCR has boxes and actions to display.
      Column() {
        Row() {
          Text(this.photoStatus || '正在识别…').fontSize('14vp').fontColor(ImeTheme.label).layoutWeight(1).maxLines(1)
          Text('✕').width(40).height(40).textAlign(TextAlign.Center).fontColor(ImeTheme.secondary)
            .accessibilityText('关闭').onClick(() => { this.panel = '' })
        }.width('100%').height(40).padding({ left: 12 })
        Image(this.previewUri()).width('100%').layoutWeight(1).objectFit(ImageFit.Contain)
      }.width('100%').height('100%')
    } else if (this.phase === 'fallback') {
      Column({ space: 12 }) {
        Text('键盘内取景不可用').fontSize('14vp').fontColor(ImeTheme.secondary)
        Row({ space: 8 }) {
          Button('返回键盘').layoutWeight(1).height(38).borderRadius(10).padding({ left: 4, right: 4 }).fontSize('14vp')
            .backgroundColor(ImeTheme.key).fontColor(ImeTheme.label)
            .onClick(() => { this.panel = '' })
          Button('使用系统相机').layoutWeight(1.4).height(38).borderRadius(10).padding({ left: 4, right: 4 }).fontSize('14vp')
            .backgroundColor($r('app.color.ime_choice_highlight')).fontColor($r('app.color.ime_popup_accent_foreground'))
            .onClick(() => session.openPhotoCapture(true))
        }.width('100%').constraintSize({ maxWidth: 340 })
      }.width('100%').height('100%').padding({ left: 10, right: 10 }).justifyContent(FlexAlign.Center)
    } else {
      this.results()
    }
  }
  @Builder
  private shutterButton() {
    Button(this.phase === 'capturing' ? '…' : this.phase === 'retake' ? '重拍' : '拍照', { type: ButtonType.Circle })
      .width(60).height(60).fontSize('15vp').fontColor($r('app.color.ime_popup_accent_foreground'))
      .backgroundColor(this.busy ? ImeTheme.secondary : $r('app.color.ime_choice_highlight'))
      .enabled(!this.busy)
      .accessibilityText(this.phase === 'retake' ? '重拍' : '拍照')
      .onClick(() => session.openPhotoCapture())
  }
  private scrollPhotoOverview(): boolean {
    return this.hasResult() && this.availableHeight < 300
  }
  @Builder
  private photoOverview() {
    Column({ space: 6 }) {
      if (!this.hasResult() || (this.photoStatus && !this.photoStatus.startsWith('识别到 '))) {
        Text(this.photoStatus || '点“拍照”打开系统相机，把文字放进画面后拍摄')
          .fontSize('12vp').fontColor(ImeTheme.secondary).maxLines(this.phase === 'blocked' ? 6 : 2).width('100%')
      }
      // Preview frame (HM-Fix-7): the captured photo, clearly rounded and
      // larger once a result exists; an honest placeholder otherwise
      // (never a fake viewfinder). The shutter only shows pre-result.
      Stack({ alignContent: Alignment.Center }) {
        if (this.photoPath) {
          Image(this.previewUri()).width('100%').height('100%')
            .objectFit(ImageFit.Contain).borderRadius(14).clip(true)
        } else if (!this.hasResult()) {
          Column({ space: 6 }) {
            if (this.phase !== 'retake' && this.previewHeight() >= 104) {
              if (this.previewHeight() >= 138) {
                ImeToolIcon({ glyph: 'photo', iconSize: 28, foreground: ImeTheme.secondary })
              }
              Text(this.phase === 'capturing' ? '正在拍照…' : '把要识别的文字放进画面')
                .fontSize('13vp').lineHeight(18).maxLines(1).fontColor(ImeTheme.secondary)
            }
            this.shutterButton()
          }.width('100%').justifyContent(FlexAlign.Center).alignItems(HorizontalAlign.Center)
        }
        // cam53: tap-to-toggle boxes over the photographed words, mirroring
        // the Android overlay (position-based selection instead of a bare
        // text list). Boxes map normalized OCR bounds through the Contain
        // rectangle; degenerate full-frame fallbacks stay untappable.
        if (this.hasResult() && this.frameWidth > 0 && this.frameHeight > 0 && this.hasRegions()) {
          ForEach(this.regions, (region: ImeOcrBlock, index: number) => {
            if (region.right - region.left > 0.004 && region.bottom - region.top > 0.004) {
              this.photoRegion(region, index, this.regionRect(region), this.selected.includes(index), this.resultId)
            }
          }, (region: ImeOcrBlock, index: number) => this.resultId.toString() + '-' + photoRegionKey(index, this.selected.includes(index), this.regionRect(region)))
        }
        if (this.rubber.width > 0 && this.rubber.height > 0 && this.dragResult === this.resultId) {
          Row().width(this.rubber.width).height(this.rubber.height)
            .position({ x: this.rubber.x, y: this.rubber.y }).hitTestBehavior(HitTestMode.None)
            .border({ width: 1.5, color: $r('app.color.ime_choice_highlight') }).backgroundColor('#330A58F8')
        }
        if (this.photoPath && !this.hasResult()) {
          Stack() { this.shutterButton() }
            .width(60).height(60).position({ x: '50%', y: '100%' }).translate({ x: -30, y: -72 })
        }
      }.width('100%').height(this.previewHeight())
        .priorityGesture(PanGesture({ direction: PanDirection.All, distance: 5 })
          .onActionStart((event: GestureEvent) => this.startPhotoDrag(event))
          .onActionUpdate((event: GestureEvent) => this.movePhotoDrag(event))
          .onActionEnd((event: GestureEvent) => this.endPhotoDrag(event))
          .onActionCancel(() => this.cancelPhotoDrag()))
        .backgroundColor(ImeTheme.key).borderRadius(14).clip(true)
        .onAreaChange((_oldArea: Area, area: Area) => {
          const w: number = Number(area.width);
          const h: number = Number(area.height);
          const width: number = Number.isFinite(w) && w > 0 ? Math.floor(w) : 0;
          const height: number = Number.isFinite(h) && h > 0 ? Math.floor(h) : 0;
          if (this.frameWidth !== width || this.frameHeight !== height) this.cancelPhotoDrag();
          if (this.frameWidth !== width) this.frameWidth = width;
          if (this.frameHeight !== height) this.frameHeight = height;
        })
      if (this.hasResult()) {
        Row() {
          Text(`已识别 ${this.blocks.length} 段 · 已选 ${this.selectedCount()} 段`)
            .fontSize('12vp').fontColor(ImeTheme.secondary).layoutWeight(1).maxLines(2)
          Text('重拍').fontSize('13vp').fontColor($r('app.color.ime_choice_highlight')).width(48).height(30)
            .textAlign(TextAlign.Center).enabled(!this.busy).opacity(this.busy ? 0.5 : 1)
            .onClick(() => session.openPhotoCapture())
          Text(this.allSelected() ? '全不选' : '全选').fontSize('13vp').fontColor($r('app.color.ime_choice_highlight')).width(52).height(30)
            .textAlign(TextAlign.Center).accessibilityText('全选或全不选')
            .enabled(!this.busy).opacity(this.busy ? 0.5 : 1)
            .onClick(this.photoSelection(this.resultId))
        }.width('100%').alignItems(VerticalAlign.Center)
      }
    }.width('100%')
  }
  @Builder
  results() {
    // Measure the host, not the capped portrait column, so rotation works both ways.
    Column() {
      if (this.widePhotoResult()) {
        Row({ space: 12 }) {
          Column() {
            this.photoOverview()
          }.layoutWeight(1).height('100%').justifyContent(FlexAlign.Center)
          Column() {
            this.photoDetails(true)
          }.layoutWeight(1).height('100%')
        }.width('100%').height('100%').padding({ left: 12, right: 12, top: 5, bottom: 5 })
      } else {
        Column() {
          this.photoDetails(false)
        }.width('100%').constraintSize({ maxWidth: 520 }).height('100%')
          .padding({ left: 16, right: 16, top: 4, bottom: 6 })
      }
    }.width('100%').height('100%')
      .onAreaChange((_old: Area, area: Area) => {
        const width = Math.floor(Number(area.width))
        const height = Math.floor(Number(area.height))
        if (width > 0 && this.availableWidth !== width) this.availableWidth = width
        if (height > 0 && this.availableHeight !== height) this.availableHeight = height
      })
  }
  @Builder
  private photoDetails(split: boolean) {
    Column({ space: 6 }) {
      Row() {
        Text('拍照输入').fontSize('17vp').fontColor(ImeTheme.label).layoutWeight(1)
        Text('✕').fontSize('16vp').fontColor(ImeTheme.secondary).width(40).height(40)
          .textAlign(TextAlign.Center).accessibilityText('关闭')
          .onClick(() => { this.panel = '工具' })
      }.width('100%').height(40).alignItems(VerticalAlign.Center)
      if (!this.hasResult() && this.phase === 'blocked') {
        Scroll() {
          this.photoOverview()
        }.layoutWeight(1).width('100%').scrollBar(BarState.Auto)
      } else if (!split && !this.scrollPhotoOverview()) {
        this.photoOverview()
      }
      if (this.hasResult()) {
        Scroll() {
          Column({ space: 4 }) {
            if (!split && this.scrollPhotoOverview()) {
              this.photoOverview()
            }
            Text(this.selected.length > 0 ? session.photoSelectedText() : '点选或按住拖拽框选要上屏的文字')
              .fontSize('13vp').fontColor(this.selected.length > 0 ? ImeTheme.label : ImeTheme.secondary)
              .height(58).padding({ left: 10, right: 10, top: 4, bottom: 4 }).backgroundColor(ImeTheme.key)
              .border({ width: 1, color: ImeTheme.separator }).borderRadius(10)
              .width('100%').maxLines(3).textOverflow({ overflow: TextOverflow.Ellipsis })
            if (this.needsPhotoRows()) {
              ForEach(this.blocks, (line: string, index: number) => {
                // Tappable text line: ✓ in a tinted chip when selected (row
                // tint follows), ○ when not — tap anywhere on the row toggles.
                Row({ space: 8 }) {
                  Text(this.selected.includes(index) ? '✓' : '○').fontSize('14vp')
                    .fontColor(this.selected.includes(index) ? $r('app.color.ime_popup_accent_foreground') : ImeTheme.secondary)
                    .width(22).height(22).borderRadius(11).textAlign(TextAlign.Center)
                    .backgroundColor(this.selected.includes(index) ? $r('app.color.ime_choice_highlight') : ImeTheme.panel)
                  Text(line).fontSize('15vp').fontColor(ImeTheme.label).layoutWeight(1)
                }.width('100%').constraintSize({ minHeight: 44 }).padding({ left: 8, right: 8, top: 4, bottom: 4 })
                  .backgroundColor(this.selected.includes(index) ? ImeTheme.selected : ImeTheme.key)
                  .borderRadius(8).accessibilityText(line + (this.selected.includes(index) ? '，已选' : '，未选'))
                  .enabled(!this.busy).opacity(this.busy ? 0.75 : 1)
                  .onClick(this.photoSelection(this.resultId, index))
              }, (_line: string, index: number) => `ocr-${this.resultId}-${index}`)
            }
            if (this.polished) {
              Text('润色预览：' + this.polished).fontSize('13vp').fontColor($r('app.color.ime_choice_highlight'))
                .width('100%').padding(8).backgroundColor(ImeTheme.selected).borderRadius(8)
            }
          }.width('100%')
        }.layoutWeight(1).width('100%').scrollBar(BarState.Off)
        Row({ space: 8 }) {
          Button('润色').layoutWeight(1).height(38).borderRadius(10).padding({ left: 4, right: 4 }).fontSize('14vp')
            .backgroundColor(ImeTheme.key).fontColor($r('app.color.ime_choice_highlight'))
            .enabled(!this.busy && this.selectedCount() > 0)
            .onClick(this.commitPhoto(true, this.resultId))
          Button('直接上屏').layoutWeight(1.2).height(38).borderRadius(10).padding({ left: 4, right: 4 }).fontSize('14vp')
            .backgroundColor($r('app.color.ime_choice_highlight')).fontColor($r('app.color.ime_popup_accent_foreground')).enabled(!this.busy && this.selectedCount() > 0)
            .onClick(this.commitPhoto(false, this.resultId))
          Button('取消').layoutWeight(1).height(38).borderRadius(10).padding({ left: 4, right: 4 }).fontSize('14vp')
            .backgroundColor(ImeTheme.key).fontColor(ImeTheme.label)
            .onClick(() => { this.panel = '工具' })
        }.width('100%')
      } else if (this.phase === 'blocked') {
        Row({ space: 8 }) {
          Button('重试检测').layoutWeight(1).height(38).borderRadius(10).padding({ left: 4, right: 4 }).fontSize('14vp')
            .backgroundColor($r('app.color.ime_choice_highlight')).fontColor($r('app.color.ime_popup_accent_foreground')).onClick(() => session.refreshPhotoResult())
          Button('打开设置').layoutWeight(1).height(38).borderRadius(10).padding({ left: 4, right: 4 }).fontSize('14vp')
            .backgroundColor(ImeTheme.key).fontColor(ImeTheme.label)
            .onClick(() => session.settings())
        }.width('100%')
      }
    }.width('100%').height('100%')
  }
}

/**
 * Rectangle an Image with objectFit Contain actually paints inside a frame
 * of [frameWidth x frameHeight] when the bitmap is [imageWidth x imageHeight].
 * The region overlay maps normalized 0..1 OCR bounds through this rectangle
 * so a box sits exactly on the photographed words (task cam53).
 */
export interface ContainRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export function containRect(frameWidth: number, frameHeight: number,
  imageWidth: number, imageHeight: number): ContainRect {
  if (!(frameWidth > 0) || !(frameHeight > 0)) return { x: 0, y: 0, width: 0, height: 0 };
  if (!(imageWidth > 0) || !(imageHeight > 0)) {
    return { x: 0, y: 0, width: frameWidth, height: frameHeight };
  }
  const scale: number = Math.min(frameWidth / imageWidth, frameHeight / imageHeight);
  const width: number = imageWidth * scale;
  const height: number = imageHeight * scale;
  return { x: (frameWidth - width) / 2, y: (frameHeight - height) / 2, width: width, height: height };
}

// Use actual text bounds, not the enlarged tap targets, for additive marquee selection.
export function photoDragHits(frame: ContainRect, regions: ImeOcrBlock[], area: ContainRect): number[] {
  const hits: number[] = [];
  if (!(area.width > 0 && area.height > 0 && frame.width > 0 && frame.height > 0)) return hits;
  for (let i = 0; i < regions.length; i++) {
    const r = regions[i];
    if (!(r.right - r.left > 0.004 && r.bottom - r.top > 0.004)) continue;
    if (frame.x + r.left * frame.width < area.x + area.width && frame.x + r.right * frame.width > area.x &&
      frame.y + r.top * frame.height < area.y + area.height && frame.y + r.bottom * frame.height > area.y) hits.push(i);
  }
  return hits;
}

// Resolve overlapping padded targets by distance to the original OCR bounds.
export function photoHit(frame: ContainRect, regions: ImeOcrBlock[], source: number, x: number, y: number): number {
  if (!Number.isFinite(x) || !Number.isFinite(y) || frame.width <= 0 || frame.height <= 0) return -1;
  let best = -1;
  let distance = Number.MAX_VALUE;
  for (let i = 0; i < regions.length; i++) {
    const r = regions[i];
    if (!(r.right - r.left > 0.004 && r.bottom - r.top > 0.004)) continue;
    const box = photoBox(frame, r);
    if (x < box.x || x > box.x + box.width || y < box.y || y > box.y + box.height) continue;
    const dx = Math.max(0, frame.x + r.left * frame.width - x, x - frame.x - r.right * frame.width);
    const dy = Math.max(0, frame.y + r.top * frame.height - y, y - frame.y - r.bottom * frame.height);
    const score = dx * dx + dy * dy;
    if (score < distance || (score === distance && i === source)) {
      best = i;
      distance = score;
    }
  }
  return best;
}

export function photoRegionKey(index: number, picked: boolean, rect: ContainRect): string {
  return `region-${index}-${picked}-${rect.x}-${rect.y}-${rect.width}-${rect.height}`;
}

// Centre small hit targets on the text and keep them inside the painted bitmap.
export function photoBox(frame: ContainRect, region: ImeOcrBlock): ContainRect {
  const width = Math.min(frame.width, Math.max(18, (region.right - region.left) * frame.width));
  const height = Math.min(frame.height, Math.max(18, (region.bottom - region.top) * frame.height));
  const x = ((region.left + region.right) * frame.width - width) / 2;
  const y = ((region.top + region.bottom) * frame.height - height) / 2;
  return { x: frame.x + Math.max(0, Math.min(frame.width - width, x)),
    y: frame.y + Math.max(0, Math.min(frame.height - height, y)), width: width, height: height };
}

/**
 * Height of the photo preview frame. Keep the committed-photo rows visible:
 * landscape panels are short, so when region boxes exist the preview keeps a
 * usable floor (still capped by what the panel can afford) instead of
 * collapsing to 0 and hiding the tap-to-select boxes (task cam53).
 */
export function photoPreviewHeight(availableHeight: number, hasResult: boolean, hasRegions: boolean): number {
  if (!hasResult) {
    return Math.min(150, Math.max(80, availableHeight - 96));
  }
  if (availableHeight < 268) {
    return hasRegions && availableHeight >= 160 ? Math.min(110, availableHeight - 100) : 0;
  }
  if (hasRegions && availableHeight >= 400) return Math.min(520, Math.round(availableHeight * 0.54), availableHeight - 220);
  return Math.min(120, availableHeight - 220);
}

/** photoPath is a sandbox filesystem path; Image() needs its file:// URI. */
function fileUriOf(path: string): string {
  return path.startsWith('file://') ? path : 'file://' + path;
}
