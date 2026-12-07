import { inputMethodEngine } from '@kit.IMEKit';

// UTF-16 offsets. Evidence must come from the native editor owner, never renderer assertions.
export interface SpeechPreviewEvidence {
  editorGeneration: number;
  speechSession: number;
  document: string;
  selectionStart: number;
  selectionEnd: number;
  ownedStart: number;
  ownedEnd: number;
  nativeOwned: boolean;
}
// API 23 exposes preview writes but no preview-range readback getter. Without independently
// proven ownership the evidence callback MUST return undefined and we use keyboard preview.
// Success from setPreviewTextSync, supported=true, text equality and caret equality alone do
// NOT prove that a host has not silently ended preview. No default proof implementation.
export class HarmonySpeechPreedit {
  private active: boolean;
  private revision: number = 0;
  private expected: SpeechPreviewEvidence | undefined = undefined;
  private client: inputMethodEngine.InputClient;
  private editorGeneration: number;
  private speechSession: number;
  private evidence: () => SpeechPreviewEvidence | undefined;
  private alive: () => boolean;
  constructor(client: inputMethodEngine.InputClient,
    editorGeneration: number, speechSession: number,
    evidence: () => SpeechPreviewEvidence | undefined,
    alive: () => boolean, enabled: boolean = false) {
    this.client = client;
    this.editorGeneration = editorGeneration;
    this.speechSession = speechSession;
    this.evidence = evidence;
    this.alive = alive;
    this.active = enabled && editorGeneration > 0 && speechSession > 0;
  }
  revoke(): void { this.active = false; } // Not finishTextPreview: that commits text.
  private same(a: SpeechPreviewEvidence, b: SpeechPreviewEvidence): boolean {
    return a.editorGeneration === b.editorGeneration && a.speechSession === b.speechSession &&
      a.document === b.document && a.selectionStart === b.selectionStart && a.selectionEnd === b.selectionEnd &&
      a.ownedStart === b.ownedStart && a.ownedEnd === b.ownedEnd && a.nativeOwned === b.nativeOwned;
  }
  private copy(e: SpeechPreviewEvidence): SpeechPreviewEvidence {
    return { editorGeneration: e.editorGeneration, speechSession: e.speechSession, document: e.document,
      selectionStart: e.selectionStart, selectionEnd: e.selectionEnd, ownedStart: e.ownedStart,
      ownedEnd: e.ownedEnd, nativeOwned: e.nativeOwned };
  }
  private safe(text: string): boolean {
    for (const c of Array.from(text)) {
      const code = c.codePointAt(0);
      if (code === undefined || (code >= 0xD800 && code <= 0xDFFF) ||
        (code < 32 && code !== 9 && code !== 10) || (code >= 127 && code <= 159)) return false;
    }
    return true;
  }
  observe(): void {
    if (!this.expected) return;
    const current = this.evidence();
    if (!current || !this.same(current, this.expected)) this.revoke();
  }
  apply(revision: number, text: string, finish: boolean = false): boolean {
    if (!this.alive()) { this.revoke(); return false; }
    if (!this.active || revision <= this.revision || !text || text.length > 4096 || !this.safe(text)) return false;
    try {
      if (!this.client.getEditorAttributeSync().isTextPreviewSupported) { this.revoke(); return false; }
      const before = this.evidence();
      if (!before || before.editorGeneration !== this.editorGeneration || before.speechSession !== this.speechSession ||
        before.selectionStart !== before.selectionEnd || before.ownedStart < 0 || before.ownedEnd < before.ownedStart ||
        before.ownedEnd > before.document.length || before.document.length > 4096 || !this.safe(before.document) ||
        (before.selectionStart > 0 && before.selectionStart < before.document.length &&
          before.document.charCodeAt(before.selectionStart) >= 0xDC00 && before.document.charCodeAt(before.selectionStart) <= 0xDFFF)) { this.revoke(); return false; }
      if (!this.expected) {
        if (before.nativeOwned || before.ownedStart !== before.selectionStart || before.ownedEnd !== before.selectionEnd) {
          this.revoke(); return false;
        }
        this.expected = this.copy(before);
      }
      if (!this.same(before, this.expected)) { this.revoke(); return false; }
      const a = before.ownedStart; const b = before.ownedEnd;
      const target = before.document.slice(0, a) + text + before.document.slice(b);
      if (target.length > 4096) { this.revoke(); return false; }
      // Always exact range: never {-1,-1}, select/delete/insert fallback or widened bounds.
      this.client.setPreviewTextSync(text, { start: a, end: b });
      const end = a + text.length;
      const expected: SpeechPreviewEvidence = { editorGeneration: this.editorGeneration,
        speechSession: this.speechSession, document: target, selectionStart: end, selectionEnd: end,
        ownedStart: a, ownedEnd: end, nativeOwned: true };
      const after = this.evidence();
      if (!after || !this.alive() || !this.same(after, expected)) { this.revoke(); return false; }
      this.expected = this.copy(after); this.revision = revision;
      if (finish) {
        this.client.finishTextPreviewSync();
        const settled = this.evidence();
        const expectedSettled: SpeechPreviewEvidence = { editorGeneration: this.editorGeneration,
          speechSession: this.speechSession, document: target, selectionStart: end, selectionEnd: end,
          ownedStart: end, ownedEnd: end, nativeOwned: false };
        this.revoke();
        return settled !== undefined && this.same(settled, expectedSettled);
      }
      return true;
    } catch (_) {
      // 401 / 12800003 / 12800011 and any unknown errors all permanently revoke this owner.
      this.revoke(); return false;
    }
  }
}
