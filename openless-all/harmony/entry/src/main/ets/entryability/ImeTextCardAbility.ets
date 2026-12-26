import { UIAbility, Want } from '@kit.AbilityKit';
import { window } from '@kit.ArkUI';

class CardState { cardText:string=''; }

/** Unexported, local-only preview. No web IPC or provider access. */
export default class ImeTextCardAbility extends UIAbility {
  private text:string='';
  onCreate(want:Want):void {
    const value=want.parameters?.cardText;
    if(typeof value==='string'&&value.trim()&&Array.from(value).length<=1024)this.text=value;
  }
  onWindowStageCreate(stage:window.WindowStage):void {
    const state=new CardState();state.cardText=this.text;
    stage.loadContent('pages/ImeTextCardPage',new LocalStorage(state));
    this.text='';
  }
}
