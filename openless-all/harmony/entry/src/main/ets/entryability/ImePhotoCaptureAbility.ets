import { AbilityConstant, UIAbility, Want } from '@kit.AbilityKit';
import { window } from '@kit.ArkUI';
import { cameraPicker } from '@kit.CameraKit';
import { fileIo, fileUri } from '@kit.CoreFileKit';
import { BusinessError } from '@kit.BasicServicesKit';
import { imeGroupDir } from '../common/ImeSharing';
import { photoMediaTypes, photoPickerProfile } from '../inputmethod/ImePhotoOcr';

/** The live singleton instance, used by the capture page's retry button.
 * launchType is singleton, so at most one instance exists at a time. */
let activeCaptureAbility: ImePhotoCaptureAbility | undefined = undefined;

/** Retry the system camera picker from the in-window error page. Returns
 * false when the ability instance is gone, so the page can fall back to
 * terminating and letting the IME panel re-launch. */
export function retryImePhotoPicker(): boolean {
  if (!activeCaptureAbility) return false;
  activeCaptureAbility.retryPicker();
  return true;
}

/** Shared handshake paths handed over by the IME through want.parameters. */
interface PhotoPaths {
  dir: string;
  photo: string;
  marker: string;
  status: string;
  tmp: string;
}

/** The singleton owns the picker, not the page: onNewWant re-arms the picker
 * instead of stacking abilities, and the picker only launches after the
 * ability is both content-ready and in the foreground. */
export default class ImePhotoCaptureAbility extends UIAbility {
  private storage: LocalStorage = new LocalStorage();
  private ready: boolean = false;
  private foreground: boolean = false;
  private picking: boolean = false;
  private requested: boolean = true;
  private wantDir: string = '';
  private wantPhoto: string = '';
  private wantMarker: string = '';
  private wantStatus: string = '';

  onCreate(want: Want, _launch: AbilityConstant.LaunchParam): void {
    activeCaptureAbility = this;
    this.adoptWant(want);
    console.info('[OpenLess Photo] ability created');
  }

  onNewWant(want: Want, _launch: AbilityConstant.LaunchParam): void {
    // A picker already owns this singleton: ignore a duplicate want instead of
    // overwriting the in-flight handshake paths (it would make the running
    // capture report its result to the wrong marker/status file).
    if (this.picking) return;
    this.adoptWant(want);
    this.requested = true;
    this.startPicker();
  }

  onWindowStageCreate(stage: window.WindowStage): void {
    // 悬浮拉起：先落地透明辅助窗口，再加载页面。
    // - module.json5 的 startWindowBackground 已换成透明资源，启动瞬间
    //   不再闪一块不透明底；
    // - 窗口必须保持可获焦（默认值）：cameraPicker.pick 要求调用方是
    //   处于前台的可获焦 UIAbility 窗口，setWindowFocusable(false) 会让
    //   picker 无法挂载到本窗口、拉起即失败（表现为“未弹相机即退出”），
    //   因此这里不再取消焦点；拍照结束 terminateSelf 后焦点自然回到
    //   宿主输入框与输入法面板；
    // - 拉起 cameraPicker 前必须已是前台 UIAbility（见 cameraPicker.pick 文档），
    //   窗口真正 SHOWN 后再补一次拉起机会。
    try {
      const mainWindow: window.Window = stage.getMainWindowSync();
      mainWindow.setWindowBackgroundColor('#00000000');
    } catch (_) {}
    try {
      stage.on('windowStageEvent', (event: window.WindowStageEventType) => {
        if (event === window.WindowStageEventType.SHOWN) this.startPicker();
      });
    } catch (_) {}
    stage.loadContent('pages/ImePhotoCapturePage', this.storage).then(() => {
      this.ready = true;
      this.startPicker();
    }).catch((error: Error) => {
      const message: string = '相机页面加载失败：' + this.detail(error);
      this.fail(message);
      this.finish(message);
    });
  }

  onWindowStageDestroy(): void {
    this.ready = false;
    this.foreground = false;
    if (activeCaptureAbility === this) activeCaptureAbility = undefined;
  }

  onForeground(): void {
    this.foreground = true;
    this.startPicker();
  }

  onBackground(): void {
    this.foreground = false;
  }

  private adoptWant(want: Want): void {
    const params: Record<string, Object> | undefined = want.parameters;
    if (!params) return;
    const dir = this.paramString(params, 'photoDir');
    const photo = this.paramString(params, 'photoPath');
    const marker = this.paramString(params, 'markerPath');
    const status = this.paramString(params, 'photoStatusPath');
    if (dir) this.wantDir = dir;
    if (photo) this.wantPhoto = photo;
    if (marker) this.wantMarker = marker;
    if (status) this.wantStatus = status;
  }

  private paramString(params: Record<string, Object>, key: string): string {
    const value = params[key];
    return typeof value === 'string' ? value : '';
  }

  private async resolvePaths(): Promise<PhotoPaths> {
    let dir = this.wantDir;
    if (!dir) {
      try { dir = await imeGroupDir(this.context); } catch (_) { dir = ''; }
      if (!dir) dir = this.context.filesDir;
    }
    const base = dir.length > 0 && !dir.endsWith('/') ? dir + '/' : dir;
    return {
      dir: dir,
      photo: this.wantPhoto || (base + 'ime-photo.jpg'),
      marker: this.wantMarker || (base + 'ime-photo.pending'),
      status: this.wantStatus || (base + 'ime-photo.status'),
      tmp: this.context.filesDir + '/ime-photo-capture.jpg'
    };
  }

  private startPicker(): void {
    if (!this.ready || !this.foreground || !this.requested || this.picking) return;
    this.requested = false;
    this.picking = true;
    try { this.storage.setOrCreate('photoError', ''); } catch (_) {}
    this.capture().then(() => {
      this.finish();
    }).catch((error: Error) => {
      // 相机不可用：把原因写入共享状态（输入法面板展示）并释放标记，
      // 但保留辅助窗口并显示错误页，提供「重试拍照」入口——不再静默
      // 退出，避免用户只能回输入法面板重新发起。
      const message: string = '相机不可用：' + this.detail(error);
      this.fail(message);
      this.showError(message);
    }).finally(() => {
      this.picking = false;
    });
  }

  private async capture(): Promise<void> {
    const paths: PhotoPaths = await this.resolvePaths();
    this.prepareParent(paths.tmp);
    fileIo.closeSync(fileIo.openSync(paths.tmp,
      fileIo.OpenMode.CREATE | fileIo.OpenMode.READ_WRITE | fileIo.OpenMode.TRUNC).fd);
    // Clear old shared artifacts before the picker so a failed/cancelled pick
    // never lets the IME OCR a stale photo.
    try { fileIo.unlinkSync(paths.photo); } catch (_) {}
    try { fileIo.unlinkSync(paths.status); } catch (_) {}
    let complete = false;
    let releaseMarker = false;
    try {
      // cameraPicker.pick requires a UIAbility context and a valid, existing,
      // writable file URI inside the caller's own app sandbox. Save there
      // first, then copy into the shared data-group path the IME extension
      // reads; this also works when the two sandboxes resolve group dirs
      // differently.
      const result: cameraPicker.PickerResult = await cameraPicker.pick(
        this.context, photoMediaTypes(), photoPickerProfile(fileUri.getUriFromPath(paths.tmp)));
      // PickerResult.resultCode: 0 = success, -1 = failure (SDK
      // @ohos.multimedia.cameraPicker.d.ts). With a saveUri, resultUri
      // equals saveUri only when the app holds write access; trust the
      // sandbox file itself (size checked below), never the media library.
      if (result.resultCode !== 0) {
        this.writeSharedStatus(paths, '拍照已取消');
        releaseMarker = true;
        return;
      }
      const captured = fileIo.statSync(paths.tmp).size;
      if (captured <= 0) throw new Error('照片未写入，请重拍');
      this.publishPhoto(paths);
      if (fileIo.statSync(paths.photo).size <= 0) throw new Error('照片回传共享目录失败，请重拍');
      complete = true;
      releaseMarker = true;
      try { fileIo.unlinkSync(paths.status); } catch (_) {}
    } catch (error) {
      const detail: string = this.detail(error as Error);
      this.writeSharedStatus(paths, '相机不可用：' + detail);
      releaseMarker = true;
      throw new Error(detail);
    } finally {
      if (!complete) {
        try { fileIo.unlinkSync(paths.photo); } catch (_) {}
      }
      try { fileIo.unlinkSync(paths.tmp); } catch (_) {}
      // Always release the handshake marker once the picker returns so the
      // IME watcher leaves "capturing" and ingests the photo (or shows the
      // recorded failure) instead of hanging until timeout. A retry that
      // succeeds after an earlier failure goes through this same finally;
      // the IME panel's keyboardShow handler re-runs refreshPhotoResult on
      // return (phase blocked), which re-ingests without any text insert.
      if (releaseMarker) {
        try { fileIo.unlinkSync(paths.marker); } catch (_) {}
      }
    }
  }

  private publishPhoto(paths: PhotoPaths): void {
    this.prepareParent(paths.photo);
    try {
      fileIo.copyFileSync(paths.tmp, paths.photo);
    } catch (_) {
      // Fallback manual copy when the one-shot copy API is restricted.
      const src = fileIo.openSync(paths.tmp, fileIo.OpenMode.READ_ONLY);
      let dst: fileIo.File | undefined = undefined;
      try {
        dst = fileIo.openSync(paths.photo,
          fileIo.OpenMode.CREATE | fileIo.OpenMode.READ_WRITE | fileIo.OpenMode.TRUNC);
        const buffer = new ArrayBuffer(64 * 1024);
        while (true) {
          const read = fileIo.readSync(src.fd, buffer);
          if (read <= 0) break;
          fileIo.writeSync(dst.fd, buffer.slice(0, read));
        }
      } finally {
        try { fileIo.closeSync(src.fd); } catch (_) {}
        if (dst) { try { fileIo.closeSync(dst.fd); } catch (_) {} }
      }
    }
  }

  private prepareParent(filePath: string): void {
    const slash = filePath.lastIndexOf('/');
    if (slash <= 0) return;
    try { fileIo.mkdirSync(filePath.substring(0, slash), true); } catch (_) {}
  }

  private writeSharedStatus(paths: PhotoPaths, message: string): void {
    try {
      if (!message) {
        try { fileIo.unlinkSync(paths.status); } catch (_) {}
        return;
      }
      this.prepareParent(paths.status);
      const file = fileIo.openSync(paths.status,
        fileIo.OpenMode.CREATE | fileIo.OpenMode.READ_WRITE | fileIo.OpenMode.TRUNC);
      try { fileIo.writeSync(file.fd, message); } finally { fileIo.closeSync(file.fd); }
    } catch (_) {}
  }

  private statusPathSync(): string {
    if (this.wantStatus) return this.wantStatus;
    if (!this.wantDir) return '';
    return (this.wantDir.endsWith('/') ? this.wantDir : this.wantDir + '/') + 'ime-photo.status';
  }

  private writeStatusForCurrent(message: string): void {
    const status = this.statusPathSync();
    if (!status) return;
    this.writeSharedStatus({
      dir: this.wantDir, photo: this.wantPhoto, marker: this.wantMarker, status: status, tmp: ''
    }, message);
  }

  /** Show the in-window error page (with retry button) while keeping the
   *  ability alive; the shared status file is written separately by fail(). */
  private showError(message: string): void {
    try { this.storage.setOrCreate('photoError', message); } catch (_) {}
  }

  /** Re-arm and immediately retry the picker (called by the error page's
   *  重试拍照 button). */
  public retryPicker(): void {
    if (this.picking) return;
    this.requested = true;
    this.startPicker();
  }

  private fail(message: string): void {
    console.warn('[OpenLess Photo] ' + message);
    // Release any pending marker and publish the reason back to the IME panel.
    // 错误提示由输入法拍照面板读取共享状态展示，不在这里切出错误页，
    // 避免错误页（不透明底）抢走焦点。
    const marker = this.wantMarker ||
      (this.wantDir ? (this.wantDir.endsWith('/') ? this.wantDir : this.wantDir + '/') + 'ime-photo.pending' : '');
    if (marker) { try { fileIo.unlinkSync(marker); } catch (_) {} }
    this.writeStatusForCurrent(message);
  }

  private finish(fallback?: string): void {
    this.context.terminateSelf().catch(() => {
      // 仅在系统拒绝关闭辅助窗口时，才在页面上兜底展示错误（页面上有
      // 「返回输入法」按钮）。
      try { this.storage.setOrCreate('photoError', fallback || '请返回输入法'); } catch (_) {}
    });
  }

  private detail(error: Object | null | undefined): string {
    if (error instanceof Error) {
      const code: number = (error as BusinessError).code || 0;
      return code > 0 ? ('错误码 ' + code + '：' + error.message) : (error.message || '未知错误');
    }
    return error ? String(error) : '未知错误';
  }
}
