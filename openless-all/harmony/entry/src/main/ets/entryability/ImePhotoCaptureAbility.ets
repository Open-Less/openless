import { AbilityConstant, abilityAccessCtrl, common, UIAbility, Want } from '@kit.AbilityKit';
import { window } from '@kit.ArkUI';
import { cameraPicker } from '@kit.CameraKit';
import { fileIo, fileUri } from '@kit.CoreFileKit';
import { photoMediaTypes, photoPickerProfile } from '../inputmethod/ImePhotoOcr';

/** BusinessError shape without importing the kit type at the top level. */
interface BusinessErrorLike {
  code?: number;
}

class CaptureState {
  // The page asks the ability to pick once, then reads these back.
  photoPath: string = '';
  photoStatus: string = '';
  photoDone: boolean = false;
}

/**
 * System-camera bridge for the IME photo panel (HM-Fix-7). The input-method
 * extension has no UIAbility and `cameraPicker.pick` requires one ("must
 * call these APIs within a UIAbility"), so the extension starts this
 * ability, the system camera captures into the shared data-group sandbox,
 * and the IME session picks the file up from the same group directory when
 * the user returns to the text field. Nothing is uploaded anywhere.
 *
 * Flow: this ability's window loads straight into the system camera
 * (ImePhotoCapturePage runs captureInto on appear and auto-terminates the
 * ability when the pick finishes) — there is no instruction page between
 * the tap and the viewfinder. `onNewWant` re-arms a reused instance
 * (standard launchMode singleton) so a second tap / 重拍 actually
 * re-launches the picker instead of replaying the first capture.
 */
export default class ImePhotoCaptureAbility extends UIAbility {
  // HM-V4: the capture page runs *inside* this ability, and its host context
  // is a UIAbilityContext, NEVER the UIAbility instance itself. The old
  // `context instanceof ImePhotoCaptureAbility` lookup was therefore always
  // false and every tap died with 「相机桥不可用：无法定位拍照 Ability」.
  // Keep the live instance here and resolve it from the page instead.
  private static active: ImePhotoCaptureAbility | undefined = undefined;
  private state: CaptureState = new CaptureState();
  private picked: boolean = false;
  private generation: number = 0;

  onCreate(_want: Want, _launchParam: AbilityConstant.LaunchParam): void {
    ImePhotoCaptureAbility.active = this;
  }

  onDestroy(): void {
    if (ImePhotoCaptureAbility.active === this) ImePhotoCaptureAbility.active = undefined;
  }

  onWindowStageCreate(stage: window.WindowStage): void {
    ImePhotoCaptureAbility.active = this;
    stage.loadContent('pages/ImePhotoCapturePage', new LocalStorage(this.state));
    // Lightweight transparent surface: the system camera covers it anyway.
    try {
      const mainWindow: window.Window = stage.getMainWindowSync();
      mainWindow.setWindowBackgroundColor('#00000000');
    } catch (_) {}
  }

  /** Context used by the page for the shared data-group directory. */
  hostContext(): common.UIAbilityContext {
    return this.context;
  }

  /** Terminate after the capture so focus returns to the IME text field. */
  finish(): void {
    try { this.context.terminateSelf(); } catch (_) {}
  }

  onNewWant(_want: Want, _launchParams: AbilityConstant.LaunchParam): void {
    // Reused instance (a previous capture kept the ability alive): bump the
    // generation so the page launches a fresh pick instead of treating the
    // already-done state as its own result.
    this.picked = false;
    this.generation++;
  }

  /** Current capture generation; the page watches it to re-arm. */
  captureGeneration(): number {
    return this.generation;
  }

  /** Run the system camera once into [savePath]; returns the local path. */
  async captureInto(savePath: string): Promise<string> {
    if (this.picked) return this.state.photoPath;
    this.picked = true;
    this.state.photoPath = '';
    this.state.photoStatus = '正在打开系统相机…';
    this.state.photoDone = false;
    // cameraPicker writes through saveUri; the file must already exist.
    const dir: string = savePath.substring(0, savePath.lastIndexOf('/'));
    try {
      try { fileIo.mkdirSync(dir, true); } catch (_) {}
      try {
        fileIo.closeSync(fileIo.openSync(savePath,
          fileIo.OpenMode.CREATE | fileIo.OpenMode.READ_WRITE | fileIo.OpenMode.TRUNC).fd);
      } catch (_) {}
      const context: common.UIAbilityContext = this.context;
      // HM-Q8: cameraPicker.pick needs CAMERA granted to this ability. The
      // permission is declared in module.json5 for ImePhotoCaptureAbility,
      // but a fresh install has not granted it yet — request it here (the
      // system dialog appears over this ability's window) instead of
      // letting pick() fail with a bare BusinessError that reads as
      // 「点击没反应」. Denial / errors surface on the page, never silently.
      const granted: boolean = await this.ensureCameraPermission(context);
      if (!granted) {
        this.state.photoStatus = '相机权限未授予：请允许相机权限后重试';
        this.state.photoDone = true;
        try { fileIo.unlinkSync(dir + '/ime-photo.pending'); } catch (_) {}
        return '';
      }
      const result: cameraPicker.PickerResult = await cameraPicker.pick(
        context, photoMediaTypes(), photoPickerProfile(fileUri.getUriFromPath(savePath)));
      if (result.resultCode !== 0) {
        this.state.photoStatus = '拍照已取消或失败（code ' + result.resultCode + '）';
        this.state.photoDone = true;
        try { fileIo.unlinkSync(dir + '/ime-photo.pending'); } catch (_) {}
        return '';
      }
      const uri: string = result.resultUri || '';
      // A sandbox saveUri echoes back as the file URI; strip it back to a
      // path. A media-library URI is unreadable from the IME sandbox, so
      // prefer the local path we prepared.
      this.state.photoPath = uri.startsWith('file://') ? uri.substring('file://'.length) : savePath;
      this.state.photoStatus = '已拍照，返回输入法查看识别结果';
      this.state.photoDone = true;
      // Clear the IME session's capture marker: its watcher (and the
      // panel re-appearing on focus) keys off this deletion to ingest
      // the new JPEG, even if this ability instance is reused next time.
      try { fileIo.unlinkSync(dir + '/ime-photo.pending'); } catch (_) {}
      return this.state.photoPath;
    } catch (error) {
      const detail: string = error instanceof Error ? error.message : String(error);
      const code: number = (error as BusinessErrorLike).code || 0;
      this.state.photoStatus = '相机不可用' + (code > 0 ? '（错误码 ' + code + '）' : '') + '：' + detail;
      this.state.photoDone = true;
      try { fileIo.unlinkSync(dir + '/ime-photo.pending'); } catch (_) {}
      return '';
    }
  }

  /** Request CAMERA for this ability when not yet granted (HM-Q8). */
  private async ensureCameraPermission(context: common.UIAbilityContext): Promise<boolean> {
    try {
      const manager: abilityAccessCtrl.AtManager = abilityAccessCtrl.createAtManager();
      const token: number = context.applicationInfo.accessTokenId;
      if (manager.checkAccessTokenSync(token, 'ohos.permission.CAMERA') ===
        abilityAccessCtrl.GrantStatus.PERMISSION_GRANTED) return true;
      const response = await manager.requestPermissionsFromUser(context, ['ohos.permission.CAMERA']);
      return response.authResults.length > 0 &&
        response.authResults[0] === abilityAccessCtrl.GrantStatus.PERMISSION_GRANTED;
    } catch (_) {
      return false;
    }
  }

  /** The capture page reaches the live ability instance (singleton). */
  static of(_context?: common.Context): ImePhotoCaptureAbility | undefined {
    return ImePhotoCaptureAbility.active;
  }
}
