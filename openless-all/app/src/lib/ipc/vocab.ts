import type { CorrectionRule, DictionaryEntry, VocabPreset, VocabPresetStore } from '../types';
import { invokeOrMock, isTauriNow } from './shared';
import { isLinuxHost } from '../../runtime/environment';

// The focused native window owns the Wayland clipboard; a headless fcitx5
// process may only update its own history while falsely reporting success.
declare global {
  interface Window {
    __openlessCopyText?: (text: string) => Promise<void>;
  }
}
import { mockVocab, mockCorrectionRules } from './mock-data';

export function listVocab(): Promise<DictionaryEntry[]> {
  return invokeOrMock('list_vocab', undefined, () => mockVocab.map((entry) => ({ ...entry })));
}

export function addLearnedVocab(phrase: string): Promise<void> {
  return invokeOrMock('add_learned_vocab', { phrase }, () => {
    if (!mockVocab.some((entry) => entry.phrase === phrase.trim())) {
      mockVocab.unshift({
        id: crypto.randomUUID(),
        phrase: phrase.trim(),
        note: '从手改中自动收集',
        enabled: true,
        hits: 0,
        createdAt: new Date().toISOString(),
      });
    }
  });
}

export function addVocab(phrase: string, note?: string): Promise<DictionaryEntry> {
  return invokeOrMock('add_vocab', { phrase, note }, () => {
    const entry = {
      id: crypto.randomUUID(),
      phrase,
      note: note ?? null,
      enabled: true,
      hits: 0,
      createdAt: new Date().toISOString(),
    };
    mockVocab.unshift(entry);
    return { ...entry };
  });
}

export function removeVocab(id: string): Promise<void> {
  return invokeOrMock('remove_vocab', { id }, () => {
    const index = mockVocab.findIndex((entry) => entry.id === id);
    if (index >= 0) mockVocab.splice(index, 1);
  });
}

export function setVocabEnabled(id: string, enabled: boolean): Promise<void> {
  return invokeOrMock('set_vocab_enabled', { id, enabled }, () => {
    const entry = mockVocab.find((entry) => entry.id === id);
    if (entry) entry.enabled = enabled;
  });
}

/** Edit an entry's text: id / hits / enabled stay unchanged (backend update_vocab). */
export function updateVocab(id: string, phrase: string): Promise<void> {
  return invokeOrMock('update_vocab', { id, phrase }, () => {
    const entry = mockVocab.find((entry) => entry.id === id);
    if (entry) entry.phrase = phrase;
  });
}

export function listCorrectionRules(): Promise<CorrectionRule[]> {
  return invokeOrMock('list_correction_rules', undefined, () => mockCorrectionRules);
}

export function addCorrectionRule(pattern: string, replacement: string): Promise<CorrectionRule> {
  return invokeOrMock('add_correction_rule', { pattern, replacement }, () => ({
    id: `rule-new-${Date.now()}`,
    pattern,
    replacement,
    enabled: true,
    createdAt: new Date().toISOString(),
    source: 'manual' as const,
  }));
}

/** Check mark clicked on the card: add this word to the vocab list with the "auto-collected"
 *  flag. */
export function acceptPendingCorrection(id: string): Promise<void> {
  return invokeOrMock('accept_pending_correction', { id }, () => undefined);
}

/** Cross clicked on the card: drop this item, recording nothing — there is no denylist. */
export function rejectPendingCorrection(id: string): Promise<void> {
  return invokeOrMock('reject_pending_correction', { id }, () => undefined);
}

/** Dismiss on the configured deadline or the next dictation round. */
export function dismissVocabSuggestions(): Promise<void> {
  return invokeOrMock('dismiss_vocab_suggestions', undefined, () => undefined);
}

/**
 * Put text into the clipboard.
 *
 * Goes through the backend rather than `navigator.clipboard`: the fallback card floats over
 * another app and the buttons deliberately do not steal focus, while an unfocused document calling
 * that API throws `Document is not focused`.
 */
export function copyTextToClipboard(text: string): Promise<void> {
  if (isLinuxHost()) {
    if (window.__openlessCopyText) return window.__openlessCopyText(text);
    // Compatibility with older Qt shells which inject only writeText.
    if (navigator.clipboard?.writeText) return navigator.clipboard.writeText(text);
    return Promise.reject(new Error('Native clipboard unavailable'));
  }
  return invokeOrMock('copy_text_to_clipboard', { text }, () => undefined);
}

/** The insert-fallback card closed (user clicked close / TTL expired). */
export function dismissInsertFallbackCard(): Promise<void> {
  return invokeOrMock('dismiss_insert_fallback_card', undefined, () => undefined);
}

/** Sync the card's real browser-wrapped height to the native shared window. */
export function reportInsertFallbackCardHeight(
  presentationId: number,
  height: number,
): Promise<void> {
  return invokeOrMock(
    'report_insert_fallback_card_height',
    { presentationId, height },
    () => undefined,
  );
}

export function removeCorrectionRule(id: string): Promise<void> {
  return invokeOrMock('remove_correction_rule', { id }, () => undefined);
}

export function setCorrectionRuleEnabled(id: string, enabled: boolean): Promise<void> {
  return invokeOrMock('set_correction_rule_enabled', { id, enabled }, () => undefined);
}

export function listVocabPresets(): Promise<VocabPresetStore> {
  return invokeOrMock('list_vocab_presets', undefined, () => ({
    custom: [],
    overrides: [],
    disabledBuiltinPresetIds: [],
  }));
}

export function saveVocabPresets(store: VocabPresetStore): Promise<void> {
  return invokeOrMock('save_vocab_presets', { store }, () => undefined);
}

type VocabularyGroups = [activeId: string | null, groups: VocabPreset[]];
const PREVIEW_GROUPS_KEY = 'ol.preview.vocabGroups';

function readPreviewGroups(): VocabularyGroups {
  const saved = localStorage.getItem(PREVIEW_GROUPS_KEY);
  return saved ? JSON.parse(saved) : [null, []];
}

function updatePreviewGroups<T>(update: (state: VocabularyGroups) => T): T {
  const state = readPreviewGroups();
  const result = update(state);
  localStorage.setItem(PREVIEW_GROUPS_KEY, JSON.stringify(state));
  return result;
}

export function listVocabGroups(): Promise<VocabularyGroups> {
  return invokeOrMock('list_vocab_groups', undefined, readPreviewGroups);
}

export function setActiveVocabGroup(id: string | null): Promise<void> {
  return invokeOrMock('set_active_vocab_group', { id }, () =>
    updatePreviewGroups((state) => {
      if (id !== null && !state[1].some((group) => group.id === id))
        throw new Error('Vocabulary group no longer exists');
      state[0] = id;
    }),
  );
}

function collectAdditions(phrases: string[], existing: string[]) {
  const keys = new Set(existing.map((phrase) => phrase.trim().toLowerCase()));
  return phrases
    .map((phrase) => phrase.trim())
    .filter((phrase) => {
      const key = phrase.toLowerCase();
      if (!phrase || keys.has(key)) return false;
      keys.add(key);
      return true;
    });
}

export function writeVocabGroup(
  expected: VocabPreset | null,
  draft: VocabPreset,
): Promise<VocabPreset> {
  return invokeOrMock('write_vocab_group', { expected, draft }, () =>
    updatePreviewGroups(([, groups]) => {
      const group = {
        id: draft.id,
        name: draft.name.trim(),
        phrases:
          JSON.stringify(draft.phrases) === JSON.stringify(expected?.phrases)
            ? draft.phrases
            : collectAdditions(draft.phrases, []),
      };
      const index = groups.findIndex(({ id }) => id === draft.id);
      if (JSON.stringify(groups[index]) === JSON.stringify(group)) return group;
      if (JSON.stringify(groups[index] ?? null) !== JSON.stringify(expected)) {
        throw new Error('Vocabulary group changed since it was opened');
      }
      if (index === -1) groups.push(group);
      else groups[index] = group;
      return group;
    }),
  );
}

export function appendVocabPhrases(groupId: string | null, phrases: string[]): Promise<number> {
  return invokeOrMock('append_vocab_phrases', { groupId, phrases }, () => {
    if (groupId !== null) {
      return updatePreviewGroups(([, groups]) => {
        const group = groups.find(({ id }) => id === groupId);
        if (!group) throw new Error('Vocabulary group no longer exists');
        const additions = collectAdditions(phrases, group.phrases);
        group.phrases.push(...additions);
        return additions.length;
      });
    }
    const additions = collectAdditions(
      phrases,
      mockVocab.map(({ phrase }) => phrase),
    );
    mockVocab.unshift(
      ...additions.map((phrase) => ({
        id: crypto.randomUUID(),
        phrase,
        note: null,
        enabled: true,
        hits: 0,
        createdAt: new Date().toISOString(),
      })),
    );
    if (additions.length > 0) window.dispatchEvent(new Event('vocab:updated'));
    return additions.length;
  });
}

export async function deleteVocabGroup(id: string): Promise<void> {
  if (!isTauriNow() && !isLinuxHost()) {
    updatePreviewGroups((state) => {
      state[1] = state[1].filter((group) => group.id !== id);
      if (state[0] === id) state[0] = null;
    });
    return;
  }
  const [activeId] = await listVocabGroups();
  if (activeId === id) {
    await setActiveVocabGroup(null);
  }
  const store = await listVocabPresets();
  await saveVocabPresets({
    ...store,
    custom: store.custom.filter((group) => group.id !== id),
  });
}
