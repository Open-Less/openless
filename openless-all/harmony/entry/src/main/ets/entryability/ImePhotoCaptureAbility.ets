import { AbilityConstant, UIAbility, Want } from '@kit.AbilityKit';
import { window } from '@kit.ArkUI';
import { cameraPicker } from '@kit.CameraKit';
import { fileIo, fileUri } from '@kit.CoreFileKit';
import { BusinessError } from '@kit.BasicServicesKit';
import { imeGroupDir } from '../common/ImeSharing';
import { orientCapturedPhoto, photoMediaTypes, photoPickerProfile } from '../inputmethod/ImePhotoOcr';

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
 * ability is both content-ready and in the foreground.
 *
 * Why a helper UIAbility at all (task-16 check): cameraPicker.pick must be
 * called within a UIAbility (CameraKit docs), and the IME runs as an
 * InputMethodExtensionAbility with no UIAbility, so the extension cannot
 * present the system viewfinder directly. The only extension-side lever is
 * startAbility to this singleton; keeping it alive (background-retreat, not
 * terminate) is what lets focus fall back to the host editor afterwards. */
export default class ImePhotoCaptureAbility extends UIAbility {
  private storage: LocalStorage = new LocalStorage();
  private mainWindow: window.Window | undefined = undefined;
  private origWidth: number = 0;
  private origHeight: number = 0;
  private ready: boolean = false;
  private foreground: boolean = false;
  private picking: boolean = false;
  private requested: boolean = true;
  private wantDir: string = '';
  private wantPhoto: string = '';
  private wantMarker: string = '';
  private wantStatus: string = '';

  onCreate(want: Want, _launch: AbilityConstant.LaunchParam): void {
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
    // 悬浮拉起：先落地透明、不可获焦的辅助窗口，再加载页面。
    // - module.json5 的 startWindowBackground 已换成透明资源，启动瞬间
    //   不再闪一块全屏不透明底；
    // - setWindowFocusable(false)：本窗口不抢焦点、不绑定输入法，宿主输入框
    //   与输入法面板的连接不被打断，失败/完成后焦点直接回到原输入法；
    // - 拉起 cameraPicker 前必须已是前台 UIAbility（见 cameraPicker.pick 文档），
    //   窗口真正 SHOWN 后再补一次拉起机会。
    try {
      const mainWindow: window.Window = stage.getMainWindowSync();
      this.mainWindow = mainWindow;
      try { const r = mainWindow.getWindowProperties().windowRect; if (r.width > 1) this.origWidth = r.width; if (r.height > 1) this.origHeight = r.height; } catch (_) {}
      mainWindow.setWindowBackgroundColor('#00000000');
      mainWindow.setWindowFocusable(false).catch(() => {});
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
  }

  onForeground(): void {
    this.foreground = true;
    // Retreat may have shrunk this singleton to 1x1 (resize fallback);
    // restore a usable size before the picker needs a real window.
    try {
      const w = this.mainWindow;
      if (w && this.origWidth > 1 && this.origHeight > 1) w.resize(this.origWidth, this.origHeight).catch(() => {});
    } catch (_) {}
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
    this.capture().then((fallback: string) => {
      this.finish(fallback);
    }, (error: Error) => {
      // 相机不可用：把原因写入共享状态（输入法面板展示）并释放标记，然后
      // 立即结束辅助窗口，把焦点还给宿主输入框与输入法面板，不再停留在
      // 辅助窗口的错误页上。
      const message: string = '相机不可用：' + this.detail(error);
      this.fail(message);
      this.finish(message);
    }).finally(() => {
      this.picking = false;
    });
  }

  private async capture(): Promise<string> {
    const paths: PhotoPaths = await this.resolvePaths();
    // Clear old shared artifacts before the picker so a failed/cancelled pick
    // never lets the IME OCR a stale photo.
    try { fileIo.unlinkSync(paths.photo); } catch (_) {}
    try { fileIo.unlinkSync(paths.status); } catch (_) {}
    let complete = false;
    try {
      this.prepareParent(paths.tmp);
      fileIo.closeSync(fileIo.openSync(paths.tmp,
        fileIo.OpenMode.CREATE | fileIo.OpenMode.READ_WRITE | fileIo.OpenMode.TRUNC).fd);
      // cameraPicker.pick requires a UIAbility context and a valid, existing,
      // writable file URI inside the caller's own app sandbox. Save there
      // first, then copy into the shared data-group path the IME extension
      // reads; this also works when the two sandboxes resolve group dirs
      // differently.
      const result: cameraPicker.PickerResult = await cameraPicker.pick(
        this.context, photoMediaTypes(), photoPickerProfile(fileUri.getUriFromPath(paths.tmp)));
      if (result.resultCode !== 0) {
        this.writeSharedStatus(paths, '拍照已取消');
        return '拍照已取消';
      }
      if (fileIo.statSync(paths.tmp).size > 0) await orientCapturedPhoto(paths.tmp);
      const captured = fileIo.statSync(paths.tmp).size;
      if (captured <= 0) throw new Error('照片未写入，请重拍');
      this.publishPhoto(paths);
      if (fileIo.statSync(paths.photo).size !== captured) throw new Error('照片回传不完整，请重拍');
      complete = true;
      try { fileIo.unlinkSync(paths.status); } catch (_) {}
      return '';
    } catch (error) {
      const message = '相机不可用：' + this.detail(error as Error);
      this.writeSharedStatus(paths, message);
      // The watcher can consume the status as soon as finally releases the marker.
      // Return the window fallback instead of publishing a second failure.
      return message;
    } finally {
      if (!complete) {
        try { fileIo.unlinkSync(paths.photo); } catch (_) {}
      }
      try { fileIo.unlinkSync(paths.tmp); } catch (_) {}
      // Always release the handshake marker once the picker returns so the
      // IME watcher leaves "capturing" and ingests the photo (or shows the
      // recorded failure) instead of hanging until timeout.
      try { fileIo.unlinkSync(paths.marker); } catch (_) {}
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

  private fail(message: string): void {
    console.warn('[OpenLess Photo] ' + message);
    // Release any pending marker and publish the reason back to the IME panel.
    // 错误提示由输入法拍照面板读取共享状态展示，不在这里切出错误页，
    // 避免错误页（不透明底）抢走焦点。
    const marker = this.wantMarker ||
      (this.wantDir ? (this.wantDir.endsWith('/') ? this.wantDir : this.wantDir + '/') + 'ime-photo.pending' : '');
    this.writeStatusForCurrent(message);
    if (marker) { try { fileIo.unlinkSync(marker); } catch (_) {} }
  }

  private finish(fallback?: string): void {
    // 拍完/失败后先把本能力退回后台，而不是终止它：terminateSelf 会销毁
    // 这个独立任务，系统返回栈随即落到本应用任务（EntryAbility 首页），
    // 表现为「输入法内拍照跳回应用」、宿主输入框丢失焦点。退后台后单例
    // 仍在，下次 onNewWant 直接复用重新拉起相机（见 onNewWant）。
    this.retreatToBackground().then((retreated: boolean) => {
      if (retreated) return;
      // 系统拒绝退后台（极少数窗口形态）时才终止，并仅在终止也失败且
      // 本次是失败路径（fallback 非空）时兜底展示错误；成功路径绝不在
      // 透明页上翻出不透明错误底把用户留在应用内。
      this.context.terminateSelf().catch(() => {
        if (!fallback) return;
        try { this.storage.setOrCreate('photoError', fallback); } catch (_) {}
      });
    });
  }

  /** Move this singleton behind the host app instead of destroying it. */
  private async retreatToBackground(): Promise<boolean> {
    try {
      await this.context.moveAbilityToBackground();
      return true;
    } catch (_) {}
    try {
      if (this.mainWindow) {
        await this.mainWindow.minimize();
        return true;
      }
    } catch (_) {}
    // Last resort before terminate: shrink to a 1px non-focusable corner
    // window so the singleton stays alive but invisible; the next capture
    // restores full size in onForeground before the picker launches.
    try {
      if (this.mainWindow) {
        await this.mainWindow.resize(1, 1);
        return true;
      }
    } catch (_) {}
    return false;
  }

  private detail(error: Object | null | undefined): string {
    if (error instanceof Error) {
      const code: number = (error as BusinessError).code || 0;
      return code > 0 ? ('错误码 ' + code + '：' + error.message) : (error.message || '未知错误');
    }
    return error ? String(error) : '未知错误';
  }
}
