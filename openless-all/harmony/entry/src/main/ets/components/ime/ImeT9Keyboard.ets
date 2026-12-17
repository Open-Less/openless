import { inputSession as session } from '../../inputmethod/InputSession'
import { ImeKey, ImeBottomRow } from './ImeKey'

@Component
export struct ImeT9Keyboard {
  @Link panel: string
  @Prop h: number = 44
  @LocalStorageProp('t9Queries') queries: string[] = []
  private groups: string[] = ['，。', 'ABC', 'DEF', 'GHI', 'JKL', 'MNO', 'PQRS', 'TUV', 'WXYZ']
  build() {
    Column({ space: 6 }) {
      Row({ space: 4 }) {
        Column({ space: 4 }) {
          ForEach(['，', '。', '？', '！'], (mark: string) => {
            Text(mark).textAlign(TextAlign.Center).width('100%').layoutWeight(1).backgroundColor('#CFD5DE')
              .borderRadius(6).onClick(() => session.insertSymbol(mark))
          })
        }.width('13%').height('100%')
        Column({ space: 6 }) {
          ForEach([0, 3, 6], (base: number) => {
            Row({ space: 4 }) {
              ForEach([1, 2, 3], (n: number) => {
                ImeKey({ label: this.groups[base+n-1], hint: `${base+n}`, hold: `${base+n}`,
                  tap: () => session.t9Key(`${base+n}`) })
              })
            }.width('100%').height(this.h)
          })
        }.layoutWeight(1)
        Column({ space: 6 }) {
          Text('⌫').width('100%').height(this.h).textAlign(TextAlign.Center).backgroundColor('#CFD5DE')
            .borderRadius(6).onClick(() => session.backspace())
          List() {
            ForEach(this.queries, (q: string) => {
              ListItem() { Text(q).height(32).width('100%').textAlign(TextAlign.Center).onClick(() => session.t9Query(q)) }
            })
          }.scrollBar(BarState.Off).layoutWeight(1).width('100%')
        }.width('16%').height('100%')
      }.height(this.h*3+12).width('100%')
      ImeBottomRow({ panel: $panel, h: this.h })
    }
  }
}
