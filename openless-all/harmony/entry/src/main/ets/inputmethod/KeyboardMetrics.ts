// Shared by the native panel sizing pass and the ArkUI content tree (vp).
// The header is an honest in-flow column inside the fixed panel: when a draft
// exists it stacks 拼音条 (PREEDIT_HEIGHT) above the candidate strip
// (CANDIDATE_HEIGHT) so the two never overlap or squeeze each other. It must
// NOT float into a transparent top gutter (the old preedit chip was absolutely
// positioned over the strip and leaned on the top gradient for headroom) —
// the panel height is fixed by PanelLayout, so extra layout height is paid
// from HEADER_HEIGHT itself, never by asking the window for more room.
export const HEADER_HEIGHT: number = 54;
export const PREEDIT_HEIGHT: number = 18;
export const CANDIDATE_HEIGHT: number = HEADER_HEIGHT - PREEDIT_HEIGHT;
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
