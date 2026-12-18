import { abilityAccessCtrl, common } from '@kit.AbilityKit';
import { contact } from '@kit.ContactsKit';
import { BusinessError } from '@kit.BasicServicesKit';
import { imeVocabularyDir } from '../common/ImeSharing';
import { ImeVocabulary, LocalPack, LocalWord } from '../data/ImeVocabulary';
import { normalizeContactNames } from '../imeactor/ImeLocalContacts';

// Contact-name vocabulary pack: names read through ContactsKit are written
// only into the shared-sandbox ImeVocabulary store (a removable pack), never
// uploaded, never synced, and pruned of anything no longer in the address
// book on each sync. Sync runs only when READ_CONTACTS is already granted;
// requesting the permission is the caller's explicit, user-facing action.
// NOTE: module.json5 deliberately does NOT declare READ_CONTACTS.
// It is system_basic without provisionBypassForSideload, so declaring it
// makes the whole HAP uninstallable under the local debug profile
// (9568289) and store profiles that do not list it. Without the
// declaration checkAccessTokenSync simply reports not-granted and every
// sync below is a silent no-op; re-add the declaration together with a
// provisioned profile when the feature is turned on deliberately.
export const CONTACTS_PACK_ID: string = 'contacts-names-v1';
const MAX_CONTACT_NAMES: number = 1024;

export function contactsGranted(context: common.Context): boolean {
  try {
    const token: number = context.applicationInfo.accessTokenId;
    if (!token) return false;
    return abilityAccessCtrl.createAtManager().checkAccessTokenSync(token,
      'ohos.permission.READ_CONTACTS') === abilityAccessCtrl.GrantStatus.PERMISSION_GRANTED;
  } catch (_) { return false; }
}

async function queryContactNames(context: common.Context): Promise<string[]> {
  const rows: contact.Contact[] = await contact.queryContacts(context);
  return normalizeContactNames((rows || []).slice(0, MAX_CONTACT_NAMES).map((row: contact.Contact): string =>
    row.name?.fullName || ''));
}

/**
 * Read contact names (already-authorized only) and replace the contacts pack
 * in the shared vocabulary directory. Returns the number of names written.
 * Throws only on a failed read/write; callers surface a neutral message.
 * Never touches the learned-words list, the picker-based contact group, or
 * any network path.
 */
export async function syncContactsVocabulary(context: common.Context): Promise<number> {
  if (!contactsGranted(context)) throw new Error('READ_CONTACTS not granted');
  const names: string[] = await queryContactNames(context);
  if (!contactsGranted(context)) throw new Error('READ_CONTACTS revoked during read');
  const dir: string = await imeVocabularyDir(context);
  const wanted: LocalWord[] = names.map((name: string): LocalWord => ImeVocabulary.word(name));
  ImeVocabulary.update(dir, (data): boolean => {
    const index: number = data.packs.findIndex((pack: LocalPack): boolean => pack.id === CONTACTS_PACK_ID);
    if (wanted.length === 0) {
      if (index < 0) return false;
      data.packs.splice(index, 1);
      return true;
    }
    const pack: LocalPack = {
      id: CONTACTS_PACK_ID,
      name: '联系人姓名（本机）',
      enabled: index >= 0 ? data.packs[index].enabled : true,
      words: wanted
    };
    if (index >= 0) data.packs[index] = pack;
    else data.packs.push(pack);
    return true;
  });
  return wanted.length;
}

/** Fire-and-forget variant for IME attach: silent no-op unless granted. */
export function maybeSyncContactsVocabulary(context: common.Context): void {
  if (!contactsGranted(context)) return;
  syncContactsVocabulary(context).catch((error: BusinessError) => {
    console.warn('[OpenLess IME] contact vocab sync skipped code=' + (error as BusinessError).code);
  });
}
