import { camera } from '@kit.CameraKit';
import { image } from '@kit.ImageKit';
import { fileIo } from '@kit.CoreFileKit';
import { BusinessError } from '@kit.BasicServicesKit';
import { display } from '@kit.ArkUI';
import { InputMethodExtensionContext } from '@kit.IMEKit';
import { ImeTheme } from '../../inputmethod/ImeTheme';
import { orientCapturedPhoto } from '../../inputmethod/ImePhotoOcr';

/** The parent checks full access and CAMERA before mounting. Only shutter() captures. */
@Component
export struct ImeCameraPreview {
  onPhoto: (path: string, discard: () => void) => void = (_path: string, discard: () => void) => { discard(); };
  onClose: () => void = () => {};
  onFallback: () => void = () => {};

  @State private statusText: string = '正在打开相机…';
  @State private previewReady: boolean = false;
  @State private capturing: boolean = false;
  @State private failed: boolean = false;

  private controller: XComponentController = new XComponentController();
  private cameraManager: camera.CameraManager | undefined = undefined;
  private cameraInput: camera.CameraInput | undefined = undefined;
  private session: camera.PhotoSession | undefined = undefined;
  private devices: camera.CameraDevice[] = [];
  @State private lens: number = 0;
  @State private zoomMin: number = 1;
  @State private zoomMax: number = 1;
  @State private zoomRatio: number = 1;
  private pinchStart: number = 1;
  private previewOutput: camera.PreviewOutput | undefined = undefined;
  private photoOutput: camera.PhotoOutput | undefined = undefined;
  private photoProfile: camera.Profile | undefined = undefined;
  private captureRotation: camera.ImageRotation = camera.ImageRotation.ROTATION_0;
  private cameraOrientation: number = 90;
  private shutterDegrees: number = 0;
  @State private compact: boolean = false;
  private streamRatio: number = 0;
  @State private previewRatio: number = 0;
  @State private frameW: number = 0;
  @State private frameH: number = 0;

  private fitPreview(degrees: number): void {
    if (this.streamRatio > 0) this.previewRatio = degrees % 180 === 0 ? this.streamRatio : 1 / this.streamRatio;
  }
  private previewWidth(): Length {
    if (this.frameW <= 0 || this.frameH <= 0 || this.previewRatio <= 0) return '100%';
    return Math.min(this.frameW, this.frameH * this.previewRatio);
  }
  private previewHeight(): Length {
    if (this.frameW <= 0 || this.frameH <= 0 || this.previewRatio <= 0) return '100%';
    return Math.min(this.frameH, this.frameW / this.previewRatio);
  }
  private generation: number = 0;
  private shutterTimer: number = -1;
  private clearShutterTimer(): void {
    if (this.shutterTimer >= 0) clearTimeout(this.shutterTimer);
    this.shutterTimer = -1;
  }
  private started: boolean = false;
  private fallbackSent: boolean = false;
  private displayListener: () => void = () => { this.refreshRotation(); };

  aboutToAppear(): void {
    try { display.on('change', this.displayListener); } catch (_) {}
    this.refreshRotation();
  }

  aboutToDisappear(): void {
    this.generation++;
    try { display.off('change', this.displayListener); } catch (_) {}
    this.releaseCamera();
  }

  private displayDegrees(): number {
    try {
      const current: display.Display | null = display.getDefaultDisplaySync();
      const rotation: number = current ? current.rotation : 0;
      return ((rotation % 4) + 4) % 4 * 90;
    } catch (_) {
      return 0;
    }
  }

  private toImageRotation(degrees: number): camera.ImageRotation {
    const normalized: number = ((degrees % 360) + 360) % 360;
    if (normalized >= 315 || normalized < 45) return camera.ImageRotation.ROTATION_0;
    if (normalized < 135) return camera.ImageRotation.ROTATION_90;
    if (normalized < 225) return camera.ImageRotation.ROTATION_180;
    return camera.ImageRotation.ROTATION_270;
  }

  private refreshRotation(): number {
    const needed: number = ((this.cameraOrientation - this.displayDegrees()) % 360 + 360) % 360;
    this.captureRotation = this.toImageRotation(needed);
    this.fitPreview(needed);
    return needed;
  }

  private isCurrent(token: number): boolean {
    return token === this.generation;
  }

  private fail(message: string): void {
    this.statusText = message;
    this.previewReady = false;
    this.capturing = false;
    this.failed = true;
    this.releaseCamera();
    if (!this.fallbackSent) {
      this.fallbackSent = true;
      this.onFallback();
    }
  }

  private close(): void {
    this.generation++;
    this.releaseCamera();
    this.onClose();
  }

  private cacheDir(): string {
    const host: InputMethodExtensionContext = this.getUIContext().getHostContext() as InputMethodExtensionContext;
    return host.cacheDir;
  }

  private pickPreviewProfile(profiles: camera.Profile[], targetWidth: number, targetHeight: number): camera.Profile | undefined {
    const valid = profiles.filter((p: camera.Profile) => Number.isFinite(p.size.width) &&
      Number.isFinite(p.size.height) && p.size.width > 0 && p.size.height > 0);
    const preferred = valid.filter((p: camera.Profile) =>
      p.format === camera.CameraFormat.CAMERA_FORMAT_YUV_420_SP);
    const candidates = preferred.length > 0 ? preferred : valid;
    // Both profiles use sensor coordinates. Rotation only affects the fitted surface.
    const photo = this.photoProfile;
    const targetRatio = photo ? photo.size.width / photo.size.height : targetWidth / Math.max(1, targetHeight);
    const targetArea = Math.max(1, Math.min(targetWidth, targetHeight * targetRatio) *
      Math.min(targetHeight, targetWidth / targetRatio));
    let best: camera.Profile | undefined = undefined;
    let bestScore = Number.MAX_VALUE;
    let bestCost = Number.MAX_VALUE;
    for (const profile of candidates) {
      const ratio = profile.size.width / profile.size.height;
      const score = Math.abs(Math.log(ratio / targetRatio));
      const cost = Math.abs(Math.log(profile.size.width * profile.size.height / targetArea));
      if (score < bestScore || (score === bestScore && cost < bestCost)) {
        best = profile;
        bestScore = score;
        bestCost = cost;
      }
    }
    return best;
  }

  private pickPhotoProfile(profiles: camera.Profile[]): camera.Profile | undefined {
    if (profiles.length === 0) return undefined;
    const targetArea: number = 1920 * 1080;
    let best: camera.Profile | undefined = undefined;
    let bestScore: number = Number.MAX_VALUE;
    for (const profile of profiles) {
      if (profile.size.width <= 0 || profile.size.height <= 0) continue;
      const area: number = profile.size.width * profile.size.height;
      const score: number = Math.abs(Math.log(area / targetArea));
      if (score < bestScore) { bestScore = score; best = profile; }
    }
    return best;
  }

  private refreshZoom(): void {
    this.zoomMin = 1;
    this.zoomMax = 1;
    this.zoomRatio = 1;
    if (!this.session) return;
    try {
      const range = this.session.getZoomRatioRange();
      const ratio = this.session.getZoomRatio();
      if (range.length < 2 || !Number.isFinite(range[0]) || !Number.isFinite(range[1]) ||
        range[0] <= 0 || range[1] <= range[0] || !Number.isFinite(ratio) ||
        ratio < range[0] || ratio > range[1]) return;
      this.zoomMin = range[0];
      this.zoomMax = range[1];
      this.zoomRatio = ratio;
    } catch (_) {}
  }

  private zoomTo(value: number): void {
    if (!this.session || !this.previewReady || this.capturing || this.zoomMax <= this.zoomMin ||
      !Number.isFinite(value)) return;
    try {
      this.session.setZoomRatio(Math.min(this.zoomMax, Math.max(this.zoomMin, value)));
      const actual = this.session.getZoomRatio();
      if (!Number.isFinite(actual) || actual < this.zoomMin || actual > this.zoomMax) {
        throw new Error('无效倍率');
      }
      this.zoomRatio = actual;
    } catch (_) {
      this.zoomMax = this.zoomMin;
      this.statusText = '当前镜头无法变焦，仍可拍照';
    }
  }

  private async switchLens(): Promise<void> {
    if (!this.previewReady || this.capturing || this.devices.length < 2) return;
    const token = ++this.generation;
    this.statusText = '正在切换镜头…';
    await this.releaseCamera();
    if (!this.isCurrent(token)) return;
    this.lens = (this.lens + 1) % this.devices.length;
    await this.startPreview(this.controller.getXComponentSurfaceId());
  }

  private async startPreview(surfaceId: string): Promise<void> {
    if (this.started || this.failed) return;
    this.started = true;
    const token: number = ++this.generation;
    try {
      const host = this.getUIContext().getHostContext() as InputMethodExtensionContext;
      this.cameraManager = camera.getCameraManager(host);
      if (this.devices.length === 0) {
        this.devices = this.cameraManager.getSupportedCameras().filter((device: camera.CameraDevice) =>
          device.cameraPosition === camera.CameraPosition.CAMERA_POSITION_BACK);
      }
      // Logical cameras handle optical transitions themselves. Only cycle separately exposed rear inputs.
      while (this.devices.length > 0) {
        try {
          await this.openLens(surfaceId, this.devices[this.lens], token);
          return;
        } catch (_) {
          if (!this.isCurrent(token)) return;
          await this.releaseCamera();
          if (!this.isCurrent(token)) return;
          this.started = true;
          this.devices.splice(this.lens, 1);
          if (this.lens >= this.devices.length) this.lens = 0;
        }
      }
      this.fail('无可用后置相机');
    } catch (_) {
      if (this.isCurrent(token)) this.fail('相机不可用');
    }
  }

  private async openLens(surfaceId: string, device: camera.CameraDevice, token: number): Promise<void> {
    if (!this.cameraManager) throw new Error('相机未就绪');
    this.cameraOrientation = device.cameraOrientation >= 0 ? device.cameraOrientation : 90;
    this.refreshRotation();
    const capability: camera.CameraOutputCapability =
      this.cameraManager.getSupportedOutputCapability(device, camera.SceneMode.NORMAL_PHOTO);
    this.photoProfile = this.pickPhotoProfile(capability.photoProfiles || []);
    if (!this.photoProfile) throw new Error('无可用拍照规格');
    const rect: SurfaceRect = this.controller.getXComponentSurfaceRect();
    const surfaceWidth: number = rect.surfaceWidth > 0 ? rect.surfaceWidth : 1080;
    const surfaceHeight: number = rect.surfaceHeight > 0 ? rect.surfaceHeight : 1920;
    const isRevert: boolean = ((this.cameraOrientation + this.displayDegrees()) % 180) !== 0;
    const targetWidth: number = isRevert ? surfaceHeight : surfaceWidth;
    const targetHeight: number = isRevert ? surfaceWidth : surfaceHeight;
    const previewProfile: camera.Profile | undefined =
      this.pickPreviewProfile(capability.previewProfiles || [], targetWidth, targetHeight);
    if (!previewProfile) throw new Error('无可用预览规格');
    this.streamRatio = previewProfile.size.width / previewProfile.size.height;
    this.refreshRotation();
    this.controller.setXComponentSurfaceRotation({ lock: true });
    this.previewOutput = this.cameraManager.createPreviewOutput(previewProfile, surfaceId);
    this.photoOutput = this.cameraManager.createPhotoOutput(this.photoProfile);
    const photoOutput: camera.PhotoOutput = this.photoOutput;
    photoOutput.on('photoAvailable', (error: BusinessError, photo: camera.Photo) => {
      this.onPhotoAvailable(token, error, photo);
    });
    this.cameraInput = this.cameraManager.createCameraInput(device);
    await this.cameraInput.open();
    if (!this.isCurrent(token)) return;
    this.session = this.cameraManager.createSession(camera.SceneMode.NORMAL_PHOTO) as camera.PhotoSession;
    this.session.beginConfig();
    this.session.addInput(this.cameraInput);
    this.session.addOutput(this.previewOutput);
    this.session.addOutput(this.photoOutput);
    await this.session.commitConfig();
    if (!this.isCurrent(token)) return;
    await this.session.start();
    if (!this.isCurrent(token)) return;
    this.refreshZoom();
    this.previewReady = true;
    this.statusText = '对准文字后点拍照';
  }

  private onPhotoAvailable(token: number, error: BusinessError, photo: camera.Photo): void {
    if (!this.isCurrent(token) || !this.capturing) {
      if (photo) photo.release().catch(() => {});
      return;
    }
    const mainImage: image.Image | undefined = !error && photo ? photo.main : undefined;
    if (!mainImage) {
      this.clearShutterTimer();
      if (photo) photo.release().catch(() => {});
      this.capturing = false;
      this.statusText = '拍照失败，请重试';
      return;
    }
    mainImage.getComponent(image.ComponentType.JPEG, (componentError: BusinessError,
      component: image.Component) => {
      try {
        if (!this.isCurrent(token) || !this.capturing) return;
        this.clearShutterTimer();
        this.capturing = false;
        if (componentError || !component || !component.byteBuffer) {
          this.statusText = '拍照失败，请重试';
          return;
        }
        const path: string = this.cacheDir() + '/ime-camera-' + Date.now() + '.jpg';
        let file: fileIo.File | undefined = undefined;
        try {
          file = fileIo.openSync(path,
            fileIo.OpenMode.CREATE | fileIo.OpenMode.READ_WRITE | fileIo.OpenMode.TRUNC);
          if (fileIo.writeSync(file.fd, component.byteBuffer) !== component.byteBuffer.byteLength) throw new Error('short write');
          fileIo.closeSync(file.fd);
          file = undefined;
          if (fileIo.statSync(path).size <= 0) throw new Error('empty photo');
        } catch (_) {
          if (file) { try { fileIo.closeSync(file.fd); } catch (ignored) {} }
          try { fileIo.unlinkSync(path); } catch (ignored) {}
          this.statusText = '照片写入失败，请重试';
          return;
        }
        this.statusText = '正在处理照片…';
        this.capturing = true;
        const discard = (): void => { try { fileIo.unlinkSync(path); } catch (_) {} };
        const profile = this.photoProfile;
        const aspect = profile ? profile.size.width / profile.size.height : 0;
        orientCapturedPhoto(path, this.shutterDegrees, aspect).then(() => {
          if (!this.isCurrent(token) || !this.capturing) { discard(); return; }
          this.capturing = false;
          this.statusText = '已拍照';
          this.onPhoto(path, discard);
        }).catch(() => {
          discard();
          if (!this.isCurrent(token)) return;
          this.capturing = false;
          this.statusText = '照片处理失败，请重试';
        });
      } finally { photo.release().catch(() => {}); }
    });
  }

  private shutter(): void {
    if (!this.previewReady || this.capturing || this.failed) return;
    const output: camera.PhotoOutput | undefined = this.photoOutput;
    if (!output) return;
    this.capturing = true;
    this.statusText = '拍照中…';
    // Display changes during JPEG delivery must not change this shot.
    this.shutterDegrees = this.refreshRotation();
    // Keep non-square JPEGs in sensor order. Only one layer should rotate pixels.
    // A square raster cannot tell us whether a quarter turn was already applied.
    const profile = this.photoProfile;
    const square = profile && profile.size.width === profile.size.height;
    const settings: camera.PhotoCaptureSetting = {
      rotation: square ? this.captureRotation : camera.ImageRotation.ROTATION_0
    };
    const token = this.generation;
    this.shutterTimer = setTimeout(() => {
      if (!this.isCurrent(token) || !this.capturing) return;
      this.generation++;
      this.fail('拍照超时，请重新打开相机');
    }, 10000);
    const rejected = (): void => {
      if (!this.isCurrent(token) || output !== this.photoOutput || !this.capturing) return;
      this.clearShutterTimer();
      this.capturing = false;
      if (!this.failed) this.statusText = '拍照失败，请重试';
    };
    try { output.capture(settings).catch(rejected); } catch (_) { rejected(); }
  }

  private retry(): void {
    this.failed = false;
    this.fallbackSent = false;
    this.started = false;
    this.previewReady = false;
    this.statusText = '正在打开相机…';
    const surfaceId: string = this.controller.getXComponentSurfaceId();
    if (surfaceId.length === 0) {
      this.fail('相机不可用：预览未就绪');
      return;
    }
    this.startPreview(surfaceId);
  }

  private async releaseCamera(): Promise<void> {
    this.clearShutterTimer();
    this.previewReady = false;
    this.capturing = false;
    const session: camera.Session | undefined = this.session;
    const preview: camera.PreviewOutput | undefined = this.previewOutput;
    const photo: camera.PhotoOutput | undefined = this.photoOutput;
    const input: camera.CameraInput | undefined = this.cameraInput;
    this.session = undefined;
    this.previewOutput = undefined;
    this.photoOutput = undefined;
    this.cameraInput = undefined;
    if (photo) { try { photo.off('photoAvailable'); } catch (_) {} }
    if (session) { try { await session.stop(); } catch (_) {} }
    if (preview) { try { await preview.release(); } catch (_) {} }
    if (photo) { try { await photo.release(); } catch (_) {} }
    if (input) { try { await input.close(); } catch (_) {} }
    if (session) { try { await session.release(); } catch (_) {} }
    this.started = false;
  }

  build() {
    Column() {
      Row() {
        Text('拍照输入').fontSize('17vp').fontColor(ImeTheme.label).layoutWeight(1)
        if (this.previewReady && this.devices.length > 1) {
          Button('镜头' + (this.lens + 1)).height(32).fontSize(13).enabled(!this.capturing)
            .accessibilityText('切换后置镜头').onClick(() => { this.switchLens(); })
        }
        if (this.previewReady && this.zoomMax > this.zoomMin) {
          Text(Number(this.zoomRatio.toFixed(2)) + '×').fontSize(13).fontColor(ImeTheme.label)
            .margin({ left: 10 }).accessibilityText('双指缩放，当前倍率' + Number(this.zoomRatio.toFixed(2)) + '倍')
        } else if (this.compact && !this.failed) {
          Text(this.statusText).fontSize('13vp').fontColor(ImeTheme.secondary).layoutWeight(2).maxLines(1)
        }
        Text('✕').width(40).height(40).fontSize('16vp').fontColor(ImeTheme.secondary)
          .textAlign(TextAlign.Center).accessibilityText('关闭相机').onClick(() => { this.close(); })
      }.width('100%').height(40)
      if (!this.compact) {
        Text(this.failed ? '' : this.statusText).fontSize('13vp').fontColor(ImeTheme.secondary)
          .width('100%').height(28).textAlign(TextAlign.Center).maxLines(1)
      }
      Row() {
        Stack({ alignContent: Alignment.Center }) {
          Stack({ alignContent: Alignment.Bottom }) {
            XComponent({ type: XComponentType.SURFACE, controller: this.controller })
              .width('100%').height('100%')
              .hitTestBehavior(HitTestMode.None)
              .onSizeChange((_oldSize: SizeOptions, newSize: SizeOptions) => {
                const width: number = Number(newSize.width);
                const height: number = Number(newSize.height);
                if (width > 0 && height > 0) {
                  this.controller.setXComponentSurfaceRect({
                    surfaceWidth: this.getUIContext().vp2px(width),
                    surfaceHeight: this.getUIContext().vp2px(height)
                  });
                }
              })
              .onLoad(() => {
                if (!this.failed && !this.started) {
                  this.startPreview(this.controller.getXComponentSurfaceId());
                }
              })
            if (!this.failed && !this.compact) {
              Button({ type: ButtonType.Circle }) {
                Text('拍照').fontSize('15vp').fontColor(Color.White)
              }.width(72).height(72).backgroundColor('#2563EB').margin({ bottom: 14 })
                .enabled(this.previewReady && !this.capturing).opacity(this.previewReady && !this.capturing ? 1 : 0.55)
                .accessibilityText('拍照').onClick(() => { this.shutter(); })
            }
          }.width(this.previewWidth()).height(this.previewHeight())
            .backgroundColor(Color.Black).borderRadius(18).clip(true)
          if (this.failed) {
            Column({ space: 12 }) {
              Text(this.statusText).fontSize('15vp').fontColor(ImeTheme.error).maxLines(2)
              Row({ space: 12 }) {
                Button('返回键盘').onClick(() => { this.close(); })
                Button('重试').onClick(() => { this.retry(); })
              }
            }.width('100%').height('100%').justifyContent(FlexAlign.Center)
              .backgroundColor(ImeTheme.keyboard)
          }
        }.layoutWeight(1).height('100%')
          // 取景画面按比例居中，两侧留白也允许双指起捏。
          .priorityGesture(PinchGesture({ fingers: 2, distance: 3 })
            .onActionStart(() => { this.pinchStart = this.zoomRatio; })
            .onActionUpdate((event: GestureEvent) => { this.zoomTo(this.pinchStart * event.scale); }))
          .onSizeChange((_old: SizeOptions, size: SizeOptions) => {
            this.frameW = Number(size.width);
            this.frameH = Number(size.height);
          })
        if (this.compact && !this.failed) {
          Button({ type: ButtonType.Circle }) {
            Text('拍照').fontSize('15vp').fontColor(Color.White)
          }.width(60).height(60).backgroundColor('#2563EB').margin({ left: 10 })
            .enabled(this.previewReady && !this.capturing).opacity(this.previewReady && !this.capturing ? 1 : 0.55)
            .accessibilityText('拍照').onClick(() => { this.shutter(); })
        }
      }.width('100%').layoutWeight(1).margin({ top: this.compact ? 0 : 6 })
    }.width('100%').height('100%')
      .padding({ left: 16, right: 16, top: this.compact ? 0 : 12, bottom: this.compact ? 4 : 12 })
      .onSizeChange((_old: SizeOptions, size: SizeOptions) => {
        const height = Number(size.height);
        this.compact = height > 0 && (height < 300 || Number(size.width) > height);
      })
  }
}
