/** Main app iconography, backed by the API 23 system symbol table. */

export function symbolOf(id: string): Resource {
  if (id === 'overview') return $r('sys.symbol.house');
  if (id === 'history') return $r('sys.symbol.clock');
  if (id === 'vocab') return $r('sys.symbol.character_book');
  if (id === 'style') return $r('sys.symbol.wand_and_stars');
  if (id === 'market' || id === 'marketplace') return $r('sys.symbol.square_grid_2x2');
  if (id === 'selection') return $r('sys.symbol.checkmark_square');
  if (id === 'credentials') return $r('sys.symbol.key');
  if (id === 'translation') return $r('sys.symbol.translate');
  if (id === 'qa') return $r('sys.symbol.message');
  if (id === 'quicknote') return $r('sys.symbol.doc_plaintext');
  if (id === 'corrections') return $r('sys.symbol.wand_and_stars');
  if (id === 'localasr') return $r('sys.symbol.waveform');
  if (id === 'settings') return $r('sys.symbol.slider_horizontal_2');
  if (id === 'keyboard') return $r('sys.symbol.keyboard_badge_gearshape');
  if (id === 'mic') return $r('sys.symbol.mic');
  if (id === 'search') return $r('sys.symbol.magnifyingglass');
  if (id === 'close') return $r('sys.symbol.xmark');
  if (id === 'check') return $r('sys.symbol.checkmark');
  if (id === 'chevron' || id === 'chevron_right') return $r('sys.symbol.chevron_right');
  if (id === 'edit') return $r('sys.symbol.square_and_pencil');
  if (id === 'square_grid_2x2') return $r('sys.symbol.square_grid_2x2');
  if (id === 'chevron_left') return $r('sys.symbol.chevron_left');
  if (id === 'chevron_down') return $r('sys.symbol.chevron_down');
  if (id === 'list') return $r('sys.symbol.list_bullet');
  if (id === 'trash' || id === 'delete') return $r('sys.symbol.trash');
  if (id === 'help') return $r('sys.symbol.questionmark_circle');
  if (id === 'add') return $r('sys.symbol.plus');
  if (id === 'refresh') return $r('sys.symbol.arrow_clockwise');
  if (id === 'copy') return $r('sys.symbol.rectangle_on_rectangle');
  if (id === 'calendar') return $r('sys.symbol.calendar');
  if (id === 'checkmark_square') return $r('sys.symbol.checkmark_square');
  if (id === 'play') return $r('sys.symbol.play_fill');
  // SDK's plain three-dot ellipsis (not ellipsis_message / a speech bubble).
  if (id === 'more') return $r('sys.symbol.more_fill');
  if (id === 'stop') return $r('sys.symbol.square_fill');
  if (id === 'sparkles') return $r('sys.symbol.star');
  if (id === 'person') return $r('sys.symbol.person');
  if (id === 'download') return $r('sys.symbol.square_and_arrow_down');
  if (id === 'install') return $r('sys.symbol.arrow_down_to_line');
  if (id === 'shield') return $r('sys.symbol.checkmark_shield');
  if (id === 'doc') return $r('sys.symbol.doc_text');
  if (id === 'cloud') return $r('sys.symbol.cloud');
  if (id === 'key') return $r('sys.symbol.key');
  if (id === 'verified') return $r('sys.symbol.person_badge_checkmark');
  if (id === 'heart') return $r('sys.symbol.heart');
  if (id === 'heart_fill') return $r('sys.symbol.heart_fill');
  return $r('sys.symbol.circle');
}
