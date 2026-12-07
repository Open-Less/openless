import { common, abilityAccessCtrl } from '@kit.AbilityKit';
import { HarmonyContactNames } from '../imeactor/HarmonyContactNames';
import { systemCodeStatus } from '../imeactor/HarmonySystemCode';

@Entry
@Component
struct ImeSystemDataPage {
  @State private status:string='默认不读取联系人。仅显式授权后导入最多256个姓名，独立本地来源组；绝不自动上传云 ASR 热词。';
  @State private busy:boolean=false;
  private epoch:number=0;
  private alive:boolean=true;
  aboutToAppear():void{this.alive=true;this.busy=false;this.epoch++;}
  aboutToDisappear():void{this.alive=false;this.busy=false;this.epoch++;}
  private context():common.UIAbilityContext{return this.getUIContext().getHostContext() as common.UIAbilityContext;}
  private async importNames():Promise<void>{
    if(!this.alive||this.busy)return;this.busy=true;const epoch=++this.epoch;const context=this.context();
    try{
      const response=await abilityAccessCtrl.createAtManager().requestPermissionsFromUser(context,['ohos.permission.READ_CONTACTS']);
      if(!this.alive||epoch!==this.epoch)return;
      if(response.authResults.length!==1||response.authResults[0]!==abilityAccessCtrl.GrantStatus.PERMISSION_GRANTED)throw new Error('permission_denied');
      // Attribute projection excludes phone/email/notes/avatar; API still returns its mandatory id/key metadata.
      const names=await HarmonyContactNames.queryNames(context);
      if(!this.alive||epoch!==this.epoch||!HarmonyContactNames.permitted(context))return;
      HarmonyContactNames.save(context,names);this.status='已导入 '+String(names.length)+' 个本机姓名。新聚焦后用于候选补全；不会自动更新。';
    }catch(_){if(this.alive&&epoch===this.epoch)this.status='未导入：授权或联系人系统服务不可用，原来源组不更改。';}
    finally{if(this.alive&&epoch===this.epoch)this.busy=false;}
  }
  private clear():void{this.epoch++;this.busy=false;try{HarmonyContactNames.clear(this.context());this.status='已删除整个联系人本地来源组，并撤销本页在途导入。';}catch(_){this.status='删除失败，请重试；不宣称已删除。';}}
  build(){
    Column({space:16}){
      Text('输入法 · 系统资料（仅本机）').fontSize(22)
      Text(this.status).fontSize(16)
      Button('授权并导入联系人姓名').enabled(!this.busy).onClick(()=>{
        this.getUIContext().showAlertDialog({title:'仅本机联系人姓名',message:'读取最小姓名字段，整组替换旧导入。不读取号码/邮箱/照片，不上传云 ASR；可随时整组删除。',primaryButton:{value:'取消',action:()=>{}},secondaryButton:{value:'确认授权导入',action:()=>{this.importNames();}}});
      })
      Button('删除联系人来源组 / 取消在途导入').onClick(()=>{this.clear();})
      Button('手机说话、电脑上屏（原生 LAN 麦克风）').onClick(()=>{this.getUIContext().getRouter().pushUrl({url:'pages/RemoteMicrophonePage'});})
      Button('检查系统短信验证码通道').onClick(()=>{this.status=systemCodeStatus(this.context());})
      Text('系统验证码不可用时不申请系统专属权限、不监听通知、不后台读取剪贴板。联系人组存在时关闭实验会话学习，避免复制到不能整组删除的学习库。').fontSize(14)
      Button('完成').onClick(()=>{this.context().terminateSelf();})
    }.padding(24).width('100%').height('100%')
  }
}
