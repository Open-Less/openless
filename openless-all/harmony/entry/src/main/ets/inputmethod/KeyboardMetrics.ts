// Shared by the native panel sizing pass and the ArkUI content tree (vp).
// The pinyin bar is a protruding pill that floats UP above the candidate
// strip (Android-style), never shrinking into the candidate row: the header
// ALWAYS reserves a PREEDIT_HEIGHT raise band at its top (empty when there
// is no draft), so the candidate strip keeps its exact height and Y slot
// with or without a composition. PanelLayout adds PILL_RAISE_VP of real
// window height for that band; the pill itself is absolutely positioned
// over the band. The band is a purely TRANSPARENT reservation (candidate
// r8): no panel ground is painted there, and PanelLayout pushes the
// system avoid line / input region below it (EnhancedPanelRect), so the
// band never pushes the host editor up and never reads as a grey
// placeholder strip above the candidates.
// jicons: 工具栏上下留白去除 54->50(候选条36->32同步派生)。PREEDIT 18
// 透明带与 PILL_RAISE 冻结不动(candidate/jfreeze 锁定的候选Y槽);本降幅
// 只收工具行居中于 HEADER 的上下空白,KEYBOARD_CHROME=HEADER+18 自动-4。
export const HEADER_HEIGHT: number = 50;
export const PREEDIT_HEIGHT: number = 18;
export const CANDIDATE_HEIGHT: number = HEADER_HEIGHT - PREEDIT_HEIGHT;
// Extra window height reserved for the raised pinyin pill (the band above).
// Equal to PREEDIT_HEIGHT so the band sits exactly over the pill row.
export const PILL_RAISE_VP: number = PREEDIT_HEIGHT;
// The pill rests at the very top (y=0) of the reserved band; the band's
// remaining height below the pill is see-through reservation only.
export const KEYBOARD_CHROME: number = HEADER_HEIGHT + 6 + 4 + 8;
// Widths of the Android expanded-candidate rails (ImeExpandedCandidates): a
// 60dp syllable choice rail on the left, a 52dp action rail on the right.
export const EXPANDED_LEFT_RAIL_WIDTH: number = 60;
export const EXPANDED_RIGHT_RAIL_WIDTH: number = 52;
export const ROW_GAP: number = 7;
export const KEY_GAP: number = 5;
export const DEFAULT_HEIGHT: number = KEYBOARD_CHROME + 4 * 44 + 3 * ROW_GAP;
export const DIGIT_HEIGHT: number = 28;
// Reclaim 2vp above the header and 4vp below the last row, not the safe area.
export const DIGIT_PADDING_SAVING: number = 6;
export const DIGIT_EXTENSION: number = 290 - DEFAULT_HEIGHT;
export const SPACE_VOICE_DELAY: number = 250;
// Raised extension cards (Android RaisedKeyboardHost / ImeToolEditor parity):
// translation, polish and computer-input open as a compact card protruding
// UP above the candidate strip while the keyboard and toolbar stay fully
// visible and typable. PanelLayout adds this much real window height on top
// of the unchanged keyboard height; closing the card releases it. The
// Android editor reserves 180dp for header + source + action rows; the
// Harmony cards keep the same three-row structure at a tighter 136vp.
export const RAISED_ASSISTANT_HEIGHT: number = 136;
export const RAISED_COMPUTER_HEIGHT: number = 132;
