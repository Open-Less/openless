// Shared by the native panel sizing pass and the ArkUI content tree (vp).
export const HEADER_HEIGHT: number = 54;
export const PREEDIT_HEIGHT: number = 18;
export const CANDIDATE_HEIGHT: number = HEADER_HEIGHT - PREEDIT_HEIGHT;
export const KEYBOARD_CHROME: number = HEADER_HEIGHT + 6 + 4 + 8;
export const ROW_GAP: number = 7;
export const KEY_GAP: number = 5;
export const DEFAULT_HEIGHT: number = KEYBOARD_CHROME + 4 * 44 + 3 * ROW_GAP;
export const DIGIT_HEIGHT: number = 28;
// Reclaim 2vp above the header and 4vp below the last row, not the safe area.
export const DIGIT_PADDING_SAVING: number = 6;
export const DIGIT_EXTENSION: number = 290 - DEFAULT_HEIGHT;
export const SPACE_VOICE_DELAY: number = 250;
