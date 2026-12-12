import {test} from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
const read=p=>readFileSync(new URL('../'+p,import.meta.url),'utf8');
const android='openless-all/android/';const harmony='openless-all/harmony/entry/src/main/';
test('Android system OTP uses sender-protected User Consent, not broad SMS permissions or inbox scraping',()=>{
 const manifest=read(android+'app/src/main/AndroidManifest.xml');const activity=read(android+'kotlin/ImeSmsConsentActivity.kt');
 assert.match(activity,/startSmsUserConsent\(null\)/);assert.match(activity,/SmsRetriever.SEND_PERMISSION/);assert.match(activity,/EXTRA_CONSENT_INTENT/);assert.match(activity,/RESULT_OK.*elapsedRealtime\(\)<deadline/);
 assert.doesNotMatch(manifest,/android.permission.(READ_SMS|RECEIVE_SMS)/);assert.match(manifest,/ImeSmsConsentActivity[^>]*exported="false"/);
 assert.match(activity,/unregisterReceiver/);assert.match(activity,/removeCallbacks/);
 const service=read(android+'kotlin/OpenLessImeService.kt');assert.match(service,/ImeSystemCode.take\(\)/);assert.match(service,/model.offerSuggestions\("验证码 \$code"\)/);
});
test('Contacts remain in separate local source files and stale source/permission revokes native write authority',()=>{
 const a=read(android+'kotlin/ImeContactNames.kt');const h=read(harmony+'ets/imeactor/HarmonyContactNames.ets');
 assert.match(a,/noBackupFilesDir/);assert.match(a,/arrayOf\(ContactsContract.Contacts.DISPLAY_NAME_PRIMARY\)/);
 // Harmony uses the API-12+ user-selected Contacts Picker, not a privileged
 // READ_CONTACTS address-book query. Keep name-only local projection and denial.
 assert.match(h,/await contact.selectContacts\(\)/);
 assert.match(h,/normalizeContactNames\(rows.slice\(0,2048\).map/);
 assert.match(h,/row.name\?\.fullName\|\|''/);
 assert.match(h,/contact_picker_cancelled/);
 assert.doesNotMatch(h,/queryContacts|ATTR_PHONE|ATTR_EMAIL/);
 assert.doesNotMatch(read(harmony+'module.json5'),/ohos.permission.READ_CONTACTS/);
 for(const source of [a,h]){assert.match(source,/contacts_local_v1/);assert.doesNotMatch(source,/nativeInvoke|invokeAsync|hotword|set_settings|set_credentials/);}
 assert.match(read(android+'kotlin/OpenLessImeService.kt'),/contactsLease.valid\(\)/);
 assert.match(read(harmony+'ets/inputmethod/InputSession.ets'),/contactsLease.valid\(\)/);
 assert.match(read(android+'kotlin/OpenLessImeService.kt'),/learning = .*ImeContactNames.names\(this\).isEmpty\(\)/);
 assert.match(read(harmony+'ets/inputmethod/InputSession.ets'),/actorLearning.*HarmonyContactNames.names\(context\).length===0/);
});
test('Harmony normal app checks actual system SMS capability/permission and fails closed without restricted requests',()=>{
 const source=read(harmony+'ets/imeactor/HarmonySystemCode.ets');const manifest=read(harmony+'module.json5');
 assert.match(source,/sms.hasSmsCapability\(\)/);assert.match(source,/checkAccessTokenSync/);assert.match(source,/SYSTEM-only/);
 assert.doesNotMatch(manifest,/ohos.permission.(READ_MESSAGES|RECEIVE_SMS)/);assert.doesNotMatch(source,/createSubscriber|pasteboard|requestPermissionsFromUser|querySms/);
 assert.match(manifest,/ImeSystemDataAbility[\s\S]*?"exported": false/);
});
