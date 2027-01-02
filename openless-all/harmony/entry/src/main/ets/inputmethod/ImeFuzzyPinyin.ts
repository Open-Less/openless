/**
 * Fuzzy-pinyin group model shared by the settings page, the IME session,
 * and the Rime `speller/algebra` patch (spec G2 #2.2 / task 2-03).
 *
 * Two persisted representations must stay in sync:
 *  - `pinyin_fuzzy_groups` (comma-joined group ids, e.g. `zcs,ing`): the
 *    Android-compatible main-path key (RimeFuzzyPinyin on Android). Seven
 *    groups: zcs, nl, fh, rl, ang, eng, ing.
 *  - `actorPro.fuzzy` (10-bit mask bit0..9 in ImeLiveController's
 *    LiveProConfig, consumed by the experimental decoder): kept in sync
 *    for the 7 groups that have an exact bit counterpart.
 *
 * Bit layout (matches the pre-existing 10-group settings rows and the
 * experimental LiveProConfig.fuzzy definition):
 *   bit0 z/zh, bit1 c/ch, bit2 s/sh, bit3 l/n, bit4 f/h,
 *   bit5 an/ang, bit6 en/eng, bit7 in/ing, bit8 ian/iang, bit9 uan/uang
 *
 * Group <-> mask mapping:
 *   zcs  <-> bits 0,1,2          nl   <-> bit3
 *   fh   <-> bit4               rl   <-> (no bit: legacy 10-bit model has
 *                                        no r/l pair; group still applies
 *                                        to the main Rime path)
 *   ang  <-> bits 5,8,9 (an/ang incl. ian/uan, spec wording)
 *   eng  <-> bit6               ing  <-> bit7
 *
 * A group's mask bits are "fully on" only when every mapped bit is set;
 * partial bits (legacy per-bit toggles) read as off in the 7-group UI,
 * and toggling a group on sets all of its bits while toggling off clears
 * them. The `rl` group has no mask bits, so it never affects the mask.
 */
export interface FuzzyGroup {
  id: string;
  labelZh: string;
  /** 10-bit mask bits this group owns; empty for `rl`. */
  bits: number[];
  rules: string[];
}

export const FUZZY_GROUPS: FuzzyGroup[] = [
  { id: 'zcs', labelZh: 'z c s = zh ch sh', bits: [0, 1, 2],
    rules: ['derive/^([zcs])h/$1/', 'derive/^([zcs])([^h])/$1h$2/'] },
  { id: 'nl', labelZh: 'n = l', bits: [3],
    rules: ['derive/^n/l/', 'derive/^l/n/'] },
  { id: 'fh', labelZh: 'f = h', bits: [4],
    rules: ['derive/^f/h/', 'derive/^h/f/'] },
  { id: 'rl', labelZh: 'r = l', bits: [],
    rules: ['derive/^r/l/', 'derive/^l/r/'] },
  { id: 'ang', labelZh: 'an = ang（含 ian、uan）', bits: [5, 8, 9],
    rules: ['derive/ang$/an/', 'derive/an$/ang/'] },
  { id: 'eng', labelZh: 'en = eng', bits: [6],
    rules: ['derive/eng$/en/', 'derive/en$/eng/'] },
  { id: 'ing', labelZh: 'in = ing', bits: [7],
    rules: ['derive/ing$/in/', 'derive/in$/ing/'] },
];

export const FUZZY_GROUP_IDS: string[] = FUZZY_GROUPS.map((group: FuzzyGroup) => group.id);

// Probe only complete single syllables. Never rewrite the editor's draft or
// reinterpret an explicit syllable boundary. Each probe changes one feature.
export function nativeFuzzySyllables(raw: string, groups: string[], complete: (text: string) => boolean): string[] {
  if (!groups.length || !/^[a-z]{2,6}$/.test(raw) || !complete(raw)) return [];
  const out: string[] = [];
  const add = (value: string): void => {
    if (value !== raw && !out.includes(value) && complete(value)) out.push(value);
  };
  const first = raw.charAt(0);
  if (groups.includes('zcs') && 'zcs'.includes(first)) {
    add(first + (raw.charAt(1) === 'h' ? raw.slice(2) : 'h' + raw.slice(1)));
  }
  for (const pair of ['nl', 'fh', 'rl']) {
    if (groups.includes(pair) && pair.includes(first)) {
      add(pair.charAt(first === pair.charAt(0) ? 1 : 0) + raw.slice(1));
    }
  }
  for (const ending of ['ang', 'eng', 'ing']) {
    if (!groups.includes(ending)) continue;
    if (raw.endsWith(ending)) add(raw.slice(0, -1));
    else if (raw.endsWith(ending.slice(0, 2))) add(raw + 'g');
  }
  return out;
}

/** Sane mask range: bits 0..9 only (0..1023). */
export const FUZZY_MASK_MAX: number = 1023;

export function normalizeFuzzyMask(mask: number | undefined): number {
  const value = (mask === undefined || !Number.isFinite(mask)) ? 0 : Math.trunc(mask);
  return value & FUZZY_MASK_MAX;
}

/** Parse the persisted `pinyin_fuzzy_groups` string; unknown ids dropped. */
export function parseFuzzyGroups(raw: string | undefined): string[] {
  if (!raw) return [];
  const wanted = raw.split(',').map((id: string) => id.trim());
  return FUZZY_GROUP_IDS.filter((id: string) => wanted.includes(id));
}

/** Serialize selected group ids in canonical group order (empty -> ''). */
export function serializeFuzzyGroups(ids: string[]): string {
  return FUZZY_GROUP_IDS.filter((id: string) => ids.includes(id)).join(',');
}

/** Group ids implied by a Legacy10-bit mask (fully-on groups only). */
export function fuzzyGroupsFromMask(mask: number): string[] {
  const normalized = normalizeFuzzyMask(mask);
  const ids: string[] = [];
  for (const group of FUZZY_GROUPS) {
    if (group.bits.length > 0 && group.bits.every((bit: number) => (normalized & (1 << bit)) !== 0)) {
      ids.push(group.id);
    }
  }
  return ids;
}

/**
 * Mask implied by a group selection: mapped bits set for selected groups;
 * unselected groups' bits cleared. Bits owned by no selected group are
 * cleared, so the result is fully determined by the group set (rl adds
 * nothing). Callers that need to preserve unrelated bits must OR this
 * with the bits they own — see `applyFuzzyGroup`.
 */
export function fuzzyMaskFromGroups(ids: string[]): number {
  let mask = 0;
  for (const group of FUZZY_GROUPS) {
    if (!ids.includes(group.id)) continue;
    for (const bit of group.bits) mask |= (1 << bit);
  }
  return mask;
}

/**
 * Apply one group's on/off state to a mask: on sets all of the group's
 * bits, off clears them; other bits (including partial legacy bits of
 * other groups) are preserved.
 */
export function applyFuzzyGroup(mask: number, groupId: string, enabled: boolean): number {
  const group = FUZZY_GROUPS.find((row: FuzzyGroup) => row.id === groupId);
  if (!group) return normalizeFuzzyMask(mask);
  let next = normalizeFuzzyMask(mask);
  for (const bit of group.bits) {
    next = enabled ? next | (1 << bit) : next & ~(1 << bit);
  }
  return next;
}

/** True when every mapped bit of the group is set (rl: never — no bits). */
export function fuzzyGroupEnabled(mask: number, groupId: string): boolean {
  const group = FUZZY_GROUPS.find((row: FuzzyGroup) => row.id === groupId);
  if (!group || group.bits.length === 0) return false;
  const normalized = normalizeFuzzyMask(mask);
  return group.bits.every((bit: number) => (normalized & (1 << bit)) !== 0);
}

/** Rime `speller/algebra` patch documents for the selected groups, in group order. */
export function fuzzyCustomYaml(ids: string[]): string | null {
  const rules: string[] = [];
  for (const group of FUZZY_GROUPS) {
    if (ids.includes(group.id)) rules.push(...group.rules);
  }
  if (rules.length === 0) return null;
  let yaml = '# Written by OpenLess keyboard settings (fuzzy pinyin); changes here are overwritten.\n';
  yaml += 'patch:\n  "speller/algebra/+":\n';
  for (const rule of rules) yaml += '    - ' + rule + '\n';
  return yaml;
}

/** Main-path schemas the patch file must be written for (Android parity). */
export const FUZZY_PATCH_SCHEMAS: string[] = ['openless_pinyin_learning', 'openless_pinyin_private'];
