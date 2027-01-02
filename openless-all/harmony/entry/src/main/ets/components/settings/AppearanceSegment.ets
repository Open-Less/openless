import { I18n } from '../../common/I18n';
import { Segmented } from '../Kit';

/** Localized appearance choices; selection, focus and thumb are system-owned. */
@Component
export struct AppearanceSegment {
  @StorageLink('uiLanguage') uiLanguage: string = 'zh-CN';
  @Prop items: string[] = [];
  @Prop selected: number = 0;
  onSelect: (index: number) => void = () => {};

  build() {
    Segmented({ items: this.items.map((item: string) => I18n.t(item, this.uiLanguage)),
      selected: this.selected, onSelect: (index: number) => this.onSelect(index) })
  }
}
