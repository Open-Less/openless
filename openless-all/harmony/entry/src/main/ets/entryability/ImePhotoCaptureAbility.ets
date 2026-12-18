import { common, UIAbility, Want } from '@kit.AbilityKit';
import { window } from '@kit.ArkUI';
import { cameraPicker } from '@kit.CameraKit';
import { fileIo, fileUri } from '@kit.CoreFileKit';
import { photoMediaTypes, photoPickerProfile } from '../inputmethod/ImePhotoOcr';

class CaptureState {
  // The page asks the ability to pick once, then reads these back.
  photoPath: string = '';
  photoStatus: string = '';
  photoDone: boolean = false;
}

/**
 * System-camera bridge for the IME photo panel. The input-method extension
 * has no UIAbility and `cameraPicker.pick` requires one ("must call these
 * APIs within a UIAbility"), so the extension starts this ability, the
 * system camera captures into the shared data-group sandbox, and the IME
 * session picks the file up from the same group directory when the user
 * returns to the text field. Nothing is uploaded anywhere.
 */
export default class ImePhotoCaptureAbility extends UIAbility {
  private state: CaptureState = new CaptureState();
  private picked: boolean = false;

  onWindowStageCreate(stage: window.WindowStage): void {
    stage.loadContent('pages/ImePhotoCapturePage', new LocalStorage(this.state));
  }

  /** Run the system camera once into [savePath]; returns the local path. */
  async captureInto(savePath: string): Promise<string> {
    if (this.picked) return this.state.photoPath;
    this.picked = true;
    this.state.photoPath = '';
    this.state.photoStatus = '正在打开系统相机…';
    this.state.photoDone = false;
    try {
      // cameraPicker writes through saveUri; the file must already exist.
      const dir: string = savePath.substring(0, savePath.lastIndexOf('/'));
      try { fileIo.mkdirSync(dir, true); } catch (_) {}
      try {
        fileIo.closeSync(fileIo.openSync(savePath,
          fileIo.OpenMode.CREATE | fileIo.OpenMode.READ_WRITE).fd);
      } catch (_) {}
      const context: common.UIAbilityContext = this.context;
      const result: cameraPicker.PickerResult = await cameraPicker.pick(
        context, photoMediaTypes(), photoPickerProfile(fileUri.getUriFromPath(savePath)));
      if (result.resultCode !== 0) {
        this.state.photoStatus = '拍照已取消或失败（code ' + result.resultCode + '）';
        this.state.photoDone = true;
        return '';
      }
      const uri: string = result.resultUri || '';
      // A sandbox saveUri echoes back as the file URI; strip it back to a
      // path. A media-library URI is unreadable from the IME sandbox, so
      // prefer the local path we prepared.
      this.state.photoPath = uri.startsWith('file://') ? uri.substring('file://'.length) : savePath;
      this.state.photoStatus = '已拍照，返回输入法查看识别结果';
      this.state.photoDone = true;
      return this.state.photoPath;
    } catch (error) {
      const detail: string = error instanceof Error ? error.message : String(error);
      this.state.photoStatus = '相机不可用：' + detail;
      this.state.photoDone = true;
      return '';
    }
  }

  /** The capture page reaches the ability through the host context. */
  static of(context: common.Context): ImePhotoCaptureAbility | undefined {
    return context instanceof ImePhotoCaptureAbility ? context as ImePhotoCaptureAbility : undefined;
  }
}
