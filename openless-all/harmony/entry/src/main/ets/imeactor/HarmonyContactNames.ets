import { common, abilityAccessCtrl } from '@kit.AbilityKit';
import fs from '@ohos.file.fs';
import util from '@ohos.util';
import contact from '@ohos.contact';
import { ContactNameGroup, normalizeContactNames } from './ImeLocalContacts';

export class ContactNameLease {
  private initial:string;
  private revoked:boolean=false;
  private context:common.Context;
  constructor(context:common.Context){this.context=context;this.initial=HarmonyContactNames.stamp(context);}
  valid():boolean{if(HarmonyContactNames.stamp(this.context)!==this.initial)this.revoked=true;return !this.revoked;}
}
export class HarmonyContactNames {
  static lease(context:common.Context):ContactNameLease{return new ContactNameLease(context);}
  static permitted(context:common.Context):boolean{
    try{return abilityAccessCtrl.createAtManager().checkAccessTokenSync(context.applicationInfo.accessTokenId,'ohos.permission.READ_CONTACTS')===abilityAccessCtrl.GrantStatus.PERMISSION_GRANTED;}catch(_){return false;}
  }
  private static path(context:common.Context):string{return context.filesDir+'/ime-contact-names-v1.json';}
  private static group(context:common.Context):ContactNameGroup|undefined{
    if(!HarmonyContactNames.permitted(context))return undefined;
    try{
      const path=HarmonyContactNames.path(context);if(!fs.accessSync(path)||fs.statSync(path).size>131072)return undefined;
      const group=JSON.parse(fs.readTextSync(path)) as ContactNameGroup;
      if(group.source!=='contacts_local_v1'||typeof group.generation!=='string'||!group.generation||!Array.isArray(group.names)||group.names.length>256)return undefined;
      return group;
    }catch(_){return undefined;}
  }
  static stamp(context:common.Context):string{return !HarmonyContactNames.permitted(context)?'denied':HarmonyContactNames.group(context)?.generation||'empty';}
  static names(context:common.Context):string[]{return normalizeContactNames(HarmonyContactNames.group(context)?.names||[]);}
  static async queryNames(context:common.Context):Promise<string[]>{
    if(!HarmonyContactNames.permitted(context))throw new Error('contact_permission_denied');
    const rows=await contact.queryContacts(context,undefined,{attributes:[contact.Attribute.ATTR_NAME]});
    if(!HarmonyContactNames.permitted(context))throw new Error('contact_permission_revoked');
    return normalizeContactNames(rows.slice(0,2048).map((row:contact.Contact):string=>row.name?.fullName||''));
  }
  static clear(context:common.Context):void{const path=HarmonyContactNames.path(context);for(const name of [path,path+'.tmp'])if(fs.accessSync(name))fs.unlinkSync(name);}
  static save(context:common.Context,names:string[]):void{
    if(!HarmonyContactNames.permitted(context))throw new Error('contact_permission_revoked');
    const group:ContactNameGroup={source:'contacts_local_v1',generation:util.generateRandomUUID(true),names:normalizeContactNames(names)};
    const path=HarmonyContactNames.path(context);const temporary=path+'.tmp';
    const file=fs.openSync(temporary,fs.OpenMode.CREATE|fs.OpenMode.WRITE_ONLY|fs.OpenMode.TRUNC);
    try{try{const text=JSON.stringify(group);if(fs.writeSync(file.fd,text)!==new util.TextEncoder().encodeInto(text).byteLength)throw new Error('contact_write_incomplete');fs.fsyncSync(file.fd);}finally{fs.closeSync(file);}fs.renameSync(temporary,path);}
    catch(_){if(fs.accessSync(temporary))fs.unlinkSync(temporary);throw new Error('contact_store_failed');}
    if(!HarmonyContactNames.permitted(context)){HarmonyContactNames.clear(context);throw new Error('contact_permission_revoked');}
  }
}
