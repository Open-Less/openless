import { common } from '@kit.AbilityKit';
import { preferences } from '@kit.ArkData';

/** Process-owned mailbox: consumed speech outlives the page that requested it.
 * Separate from the editable draft, so a departing page cannot overwrite it. */
export class DictationInbox {
  private static serial: Promise<void> = Promise.resolve();
  private static next: number = 0;
  private static pending: Map<string, string[]> = new Map();

  static session(owner: string): string {
    return owner + '-' + Date.now().toString() + '-' + (++DictationInbox.next).toString();
  }

  static append(context: common.UIAbilityContext, owner: string, text: string): Promise<void> {
    const pending = DictationInbox.pending.get(owner) ?? [];
    pending.push(text);
    DictationInbox.pending.set(owner, pending);
    const work = DictationInbox.serial.then(() => DictationInbox.persistPending(context, owner));
    DictationInbox.serial = work.catch(() => {});
    return work;
  }

  private static async persistPending(context: common.UIAbilityContext, owner: string): Promise<void> {
    const pending = DictationInbox.pending.get(owner) ?? [];
    const count = pending.length;
    if (count === 0) return;
    const text = pending.slice(0, count).join('\n');
    const store = await preferences.getPreferences(context, { name: 'dictation_inbox' });
    const previous = String(await store.get(owner, ''));
    await store.put(owner, previous.length > 0 ? previous + '\n' + text : text);
    await store.flush();
    pending.splice(0, count);
  }

  /** The synchronous acceptance callback checks the current page generation before
   * removing anything. A stale page leaves the persisted mailbox untouched. */
  static accept(context: common.UIAbilityContext, owner: string, receive: (text: string) => boolean): Promise<void> {
    const work = DictationInbox.serial.then(async () => {
      await DictationInbox.persistPending(context, owner);
      const store = await preferences.getPreferences(context, { name: 'dictation_inbox' });
      const text = String(await store.get(owner, ''));
      if (text.length === 0 || !receive(text)) return;
      await store.delete(owner);
      await store.flush();
    });
    DictationInbox.serial = work.catch(() => {});
    return work;
  }
}
