import { BackendState, BackendToken, BackendResult, InputSessionPort } from './ImeBackendExecutor';
// Captured inputSession abstraction. All operations are queued on its native editor domain.
// commitGuarded MUST combine final native identity/revision/selection + stillAuthorized check
// and mutation without yielding in between. A JS Promise wrapper alone cannot guarantee this.
export interface InputSessionApi {
  onEditorThread(): boolean;
  snapshot(): Promise<BackendState>;
  beginBatchEdit(): Promise<boolean>;
  setComposingText(text: string): Promise<boolean>;
  commitGuarded(expected: BackendState, text: string, stillAuthorized: () => boolean): Promise<'blocked' | 'returned_true' | 'returned_false'>;
  deleteSurroundingText(beforeUtf16: number, afterUtf16: number): Promise<boolean>;
  endBatchEdit(): Promise<boolean>;
  replaceGuarded?(expected: BackendState, start: number, end: number, text: string, expectedInserted: string, stillAuthorized: () => boolean): Promise<BackendResult>;
  confirmedApplied(expected: BackendState, text: string): Promise<boolean>;
  recoveryReady(token: BackendToken): Promise<boolean>;
}
export class ImeInputSessionAdapter implements InputSessionPort {
  constructor(private api: InputSessionApi) {}
  onEditorThread(): boolean { return this.api.onEditorThread(); }
  inspect(): Promise<BackendState> { return this.api.snapshot(); }
  beginBatchEdit(): Promise<boolean> { return this.api.beginBatchEdit(); }
  endBatchEdit(): Promise<boolean> { return this.api.endBatchEdit(); }
  setComposingText(text: string): Promise<boolean> { return this.api.setComposingText(text); }
  deleteSurroundingText(beforeUtf16: number, afterUtf16: number): Promise<boolean> { return this.api.deleteSurroundingText(beforeUtf16, afterUtf16); }
  recoveryReady(token: BackendToken): Promise<boolean> { return this.api.recoveryReady(token); }
  async undoCommit(expected: BackendState, start: number, end: number, text: string, expectedInserted: string, stillAuthorized: () => boolean): Promise<BackendResult> {
    if (!this.api.replaceGuarded) return 'not_applied';
    return this.api.replaceGuarded(expected, start, end, text, expectedInserted, stillAuthorized);
  }
  async commitText(expected: BackendState, text: string, stillAuthorized: () => boolean): Promise<BackendResult> {
    const receipt = await this.api.commitGuarded(expected, text, stillAuthorized);
    if (receipt === 'blocked') return 'not_applied';
    if (receipt !== 'returned_true') return 'outcome_unknown';
    return await this.api.confirmedApplied(expected, text) ? 'applied' : 'outcome_unknown';
  }
}
