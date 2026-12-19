import { AbilityConstant, abilityAccessCtrl, common, UIAbility, Want } from '@kit.AbilityKit';
import { window } from '@kit.ArkUI';
import { cameraPicker } from '@kit.CameraKit';
import { fileIo, fileUri } from '@kit.CoreFileKit';
import { imeGroupDir } from '../common/ImeSharing';
import { photoMediaTypes, photoPickerProfile } from '../inputmethod/ImePhotoOcr';

/** The singleton owns the picker, not the page: onNewWant need not remount
 * the page, and remounting the page must not dismiss an active picker. */
export default class ImePhotoCaptureAbility extends UIAbility {
  private storage: LocalStorage = new LocalStorage();
  private ready: boolean = false;
  private picking: boolean = false;
  private requested: boolean = true;

  onWindowStageCreate(stage: window.WindowStage): void {
    stage.loadContent('pages/ImePhotoCapturePage', this.storage).then(() => {
      try { stage.getMainWindowSync().setWindowBackgroundColor('#00000000'); } catch (_) {}
      this.ready = true;
      this.startPicker();
    }).catch(() => { this.finish(); });
  }

  onWindowStageDestroy(): void { this.ready = false; }

  onNewWant(_want: Want, _params: AbilityConstant.LaunchParam): void {
    if (this.picking) return;
    this.requested = true;
    this.startPicker();
  }

  private startPicker(): void {
    if (!this.ready || !this.requested || this.picking) return;
    this.requested = false;
    this.picking = true;
    this.storage.setOrCreate('photoError', '');
    this.capture().then(() => this.finish()).catch((error: Error) => {
      this.storage.setOrCreate('photoError', '相机不可用：' + (error.message || String(error)));
    }).finally(() => { this.picking = false; });
  }

  private finish(): void {
    this.context.terminateSelf().catch(() => { this.storage.setOrCreate('photoError', '请返回输入法'); });
  }

  private async capture(): Promise<void> {
    const dir = await imeGroupDir(this.context);
    const base = dir.endsWith('/') ? dir : dir + '/';
    const path = base + 'ime-photo.jpg';
    let complete = false;
    try {
      // The picker requires an existing file. Never release the marker over
      // an old photo or a partial write after cancellation/permission denial.
      fileIo.closeSync(fileIo.openSync(path,
        fileIo.OpenMode.CREATE | fileIo.OpenMode.READ_WRITE | fileIo.OpenMode.TRUNC).fd);
      if (!await this.ensureCameraPermission(this.context)) throw new Error('请允许相机权限后重试');
      const result = await cameraPicker.pick(this.context, photoMediaTypes(),
        photoPickerProfile(fileUri.getUriFromPath(path)));
      if (result.resultCode !== 0) return;
      if (fileIo.statSync(path).size <= 0) throw new Error('照片未写入，请重拍');
      complete = true;
    } finally {
      if (!complete) {
        try { fileIo.unlinkSync(path); } catch (_) {}
      }
      try { fileIo.unlinkSync(base + 'ime-photo.pending'); } catch (_) {}
    }
  }

  private async ensureCameraPermission(context: common.UIAbilityContext): Promise<boolean> {
    const manager = abilityAccessCtrl.createAtManager();
    if (manager.checkAccessTokenSync(context.applicationInfo.accessTokenId, 'ohos.permission.CAMERA') ===
      abilityAccessCtrl.GrantStatus.PERMISSION_GRANTED) return true;
    const response = await manager.requestPermissionsFromUser(context, ['ohos.permission.CAMERA']);
    return response.authResults.length > 0 && response.authResults[0] === abilityAccessCtrl.GrantStatus.PERMISSION_GRANTED;
  }
}
