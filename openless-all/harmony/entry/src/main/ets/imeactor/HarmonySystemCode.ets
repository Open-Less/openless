import { common, abilityAccessCtrl } from '@kit.AbilityKit';
import sms from '@ohos.telephony.sms';

/** API 23 normal third-party builds must not request SYSTEM-only SMS permissions. */
export function systemCodeStatus(context:common.Context):string{
  try{
    if(!sms.hasSmsCapability())return '本设备不具备系统短信能力；请手动输入验证码。';
    const allowed=abilityAccessCtrl.createAtManager().checkAccessTokenSync(context.applicationInfo.accessTokenId,'ohos.permission.RECEIVE_SMS')===abilityAccessCtrl.GrantStatus.PERMISSION_GRANTED;
    if(!allowed)return '当前普通签名无系统短信接收权限（SYSTEM-only）；不申请越权权限、不读取短信库。请手动输入，或显式粘贴后选择一次性建议。';
    return '系统短信权限存在，但本应用 API 23 普通应用通道不提供短信提取回调；安全禁用，勿将剪贴板识别视为系统短信接入。';
  }catch(_){return '系统短信能力/权限查询不可用；安全禁用。请手动输入验证码。';}
}
