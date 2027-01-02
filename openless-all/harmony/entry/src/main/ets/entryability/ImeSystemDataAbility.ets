import { UIAbility } from '@kit.AbilityKit';
import { window } from '@kit.ArkUI';

/** Native-only, unexported permission boundary. No Web routes or provider configuration. */
export default class ImeSystemDataAbility extends UIAbility {
  onWindowStageCreate(stage:window.WindowStage):void{stage.loadContent('pages/ImeSystemDataPage');}
}
