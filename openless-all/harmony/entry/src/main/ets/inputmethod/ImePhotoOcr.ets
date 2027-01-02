import { camera, cameraPicker } from '@kit.CameraKit';
import { textRecognition } from '@kit.CoreVisionKit';
import { image } from '@kit.ImageKit';
import { fileIo } from '@kit.CoreFileKit';
import { util } from '@kit.ArkTS';

/**
 * Harmony photo-input OCR pipeline (Android ImeCameraOcr parity):
 *
 *  IME extension (no UIAbility, cannot launch system UI)
 *  (task-16: cameraPicker.pick requires a UIAbility host, so no
 *  extension-direct viewfinder path exists; the startAbility hop is mandatory.)
 *    --startAbility(want.parameters: photoDir/photoPath/markerPath)-->
 *    ImePhotoCaptureAbility (main-app process)
 *        cameraPicker.pick(..., PHOTO, saveUri=<own sandbox file>)
 *        copy captured JPEG -> shared data-group photoPath
 *    --result file in the shared data group-->
 *  IME extension reads the JPEG and runs the system CoreVisionKit text
 *  recognition service (`@kit.CoreVisionKit` textRecognition). The Rust host
 *  never implemented an `ime_ocr` command, so the old native call always
 *  failed with "HarmonyOS command not implemented: ime_ocr".
 *
 * Every failure degrades to a readable message in the panel; nothing here
 * throws into the input view and no text is ever inserted without the user
 * tapping 直接上屏 / 润色后上屏.
 */

/** One recognised text block; bounds only decide reading order. */
export interface ImeOcrBlock {
  orderOnly?: boolean;
  text: string;
  left: number;
  top: number;
  right: number;
  bottom: number;
}

/** OCR result plus the target size its pixel bounds are expressed in. */
export interface ImePhotoOcrResult {
  blocks: ImeOcrBlock[];
  /** Same rows with 0..1 bounds normalized against width/height. */
  regions: ImeOcrBlock[];
  width: number;
  height: number;
}

/** Clamp a value into [0, 1]; NaN/Infinity degrade to 0 (invisible row). */
function clampUnit(value: number): number {
  if (!Number.isFinite(value)) return 0;
  return Math.min(1, Math.max(0, value));
}

/** Scale pixel bounds into 0..1 fractions of the OCR target rectangle. */
export function normalizeOcrBlocks(blocks: ImeOcrBlock[], width: number, height: number): ImeOcrBlock[] {
  const validSize: boolean = Number.isFinite(width) && width > 0 && Number.isFinite(height) && height > 0;
  return blocks.map((block: ImeOcrBlock): ImeOcrBlock => {
    if (!validSize || block.orderOnly || !Number.isFinite(block.left) || !Number.isFinite(block.top) ||
      !Number.isFinite(block.right) || !Number.isFinite(block.bottom)) {
      return { text: block.text, left: 0, top: 0, right: 0, bottom: 0 };
    }
    return {
      text: block.text,
      left: clampUnit(block.left / width), top: clampUnit(block.top / height),
      right: clampUnit(block.right / width), bottom: clampUnit(block.bottom / height)
    };
  });
}

export interface ImeOcrReadiness {
  ready: boolean;
  message: string;
}

const MAX_EDGE: number = 1600;
// ImageKit may expose the numeric tag or its libexif display name.
function photoOrientation(value: string): number {
  const names: string[] = ['', 'top-left', 'top-right', 'bottom-right', 'bottom-left',
    'left-top', 'right-top', 'right-bottom', 'left-bottom'];
  const code = Number(value);
  if (Number.isInteger(code) && code >= 1 && code <= 8) return code;
  return Math.max(1, names.indexOf(value.trim().toLowerCase()));
}

// Both the Image URI and CoreVision must see the same upright raster. Do this
// before exposing the path, not after ArkUI has cached the original JPEG.
export async function orientCapturedPhoto(path: string, shutterDegrees: number = 0, sensorAspect: number = 0): Promise<void> {
  const input = fileIo.openSync(path, fileIo.OpenMode.READ_ONLY);
  let source: image.ImageSource | undefined = undefined;
  let map: image.PixelMap | undefined = undefined;
  let packer: image.ImagePacker | undefined = undefined;
  const temp = path + '.upright';
  try {
    source = image.createImageSource(input.fd);
    const tag = await source.getImageProperty(image.PropertyKey.ORIENTATION).catch((): string => '');
    let orientation = photoOrientation(tag);
    const quarterTurn = shutterDegrees === 90 || shutterDegrees === 270;
    if (orientation === 1 && ((!quarterTurn && shutterDegrees !== 180) || sensorAspect <= 0)) return;
    const size = (await source.getImageInfo()).size;
    // The inline camera requests sensor-order pixels. A driver may nevertheless
    // turn the raster and leave a redundant quarter-turn EXIF tag. Never apply
    // it again. Picker images have no sensor profile and use EXIF alone.
    if (quarterTurn && sensorAspect > 0 && sensorAspect !== 1 && size.width !== size.height &&
      (size.width > size.height) !== (sensorAspect > 1) && (orientation === 1 || orientation === 6 || orientation === 8)) return;
    if (orientation === 1) {
      if (sensorAspect === 1 || size.width === size.height) return;
      orientation = shutterDegrees === 180 ? 3 : shutterDegrees === 90 ? 6 : 8;
    }
    const scale = Math.min(1, MAX_EDGE / Math.max(size.width, size.height));
    map = await source.createPixelMap({
      editable: true, desiredPixelFormat: image.PixelMapFormat.RGBA_8888,
      desiredSize: { width: Math.max(1, Math.round(size.width * scale)),
        height: Math.max(1, Math.round(size.height * scale)) }
    });
    const degrees: number[] = [0, 0, 0, 180, 180, 90, 90, 270, 270];
    if (degrees[orientation]) await map.rotate(degrees[orientation]);
    if (orientation === 2 || orientation === 4 || orientation === 5 || orientation === 7) {
      await map.flip(true, false);
    }
    packer = image.createImagePacker();
    const data = await packer.packToData(map, { format: 'image/jpeg', quality: 95 });
    const output = fileIo.openSync(temp, fileIo.OpenMode.CREATE | fileIo.OpenMode.WRITE_ONLY | fileIo.OpenMode.TRUNC);
    try {
      if (fileIo.writeSync(output.fd, data) !== data.byteLength) throw new Error('照片写入不完整');
    } finally { fileIo.closeSync(output.fd); }
    fileIo.renameSync(temp, path);
  } finally {
    if (packer) await packer.release().catch(() => {});
    if (map) await map.release().catch(() => {});
    if (source) await source.release().catch(() => {});
    fileIo.closeSync(input.fd);
    try { fileIo.unlinkSync(temp); } catch (_) {}
  }
}

let ocrInitPromise: Promise<void> | undefined = undefined;

/** Visual reading order: line by line, left to right inside a line. */
export function orderedOcrBlocks(blocks: ImeOcrBlock[]): ImeOcrBlock[] {
  const visible: ImeOcrBlock[] = blocks.filter((block: ImeOcrBlock) => block.text.trim().length > 0);
  if (visible.length < 2) return visible;
  // Keep unlocated text in its source slot without using its synthetic bounds.
  const located = visible.filter((block: ImeOcrBlock): boolean => !block.orderOnly);
  if (located.length < 2) return visible;
  // Sort once by vertical centre. A page-wide font size can merge disjoint
  // small lines; require shared vertical space within the current row instead.
  located.sort((a: ImeOcrBlock, b: ImeOcrBlock) =>
    (a.top + a.bottom) - (b.top + b.bottom) || a.left - b.left);
  const out: ImeOcrBlock[] = [];
  let start = 0;
  while (start < located.length) {
    let top = located[start].top;
    let bottom = located[start].bottom;
    let shortest = bottom - top;
    let end = start + 1;
    while (end < located.length) {
      const next = located[end];
      top = Math.max(top, next.top);
      bottom = Math.min(bottom, next.bottom);
      shortest = Math.min(shortest, next.bottom - next.top);
      if (bottom <= top || bottom - top < shortest * 0.5) break;
      end++;
    }
    const row = located.slice(start, end).sort((a: ImeOcrBlock, b: ImeOcrBlock) => a.left - b.left);
    for (const block of row) out.push(block);
    start = end;
  }
  if (located.length === visible.length) return out;
  let next = 0;
  return visible.map((block: ImeOcrBlock): ImeOcrBlock => block.orderOnly ? block : out[next++]);
}

interface OcrWireBlock {
  text?: string;
  bounds?: number[];
  box?: number[];
}

interface OcrWireValue {
  blocks?: OcrWireBlock[];
}

/** Parse a legacy wire/value payload (object with blocks, or a bare array). */
export function parseOcrBlocks(payload: string): ImeOcrBlock[] {
  if (!payload || payload.trim().length === 0) return [];
  let parsed: Object;
  try {
    parsed = JSON.parse(payload) as Object;
  } catch (_) {
    return [];
  }
  let wire: OcrWireBlock[] = [];
  if (Array.isArray(parsed)) {
    wire = parsed as OcrWireBlock[];
  } else {
    const value: OcrWireValue = parsed as OcrWireValue;
    wire = value.blocks || [];
  }
  const blocks: ImeOcrBlock[] = [];
  for (const item of wire) {
    const text: string = item.text || '';
    if (text.trim().length === 0) continue;
    const bounds: number[] = Array.isArray(item.bounds) ? item.bounds : (Array.isArray(item.box) ? item.box : []);
    const at = (position: number): number => {
      const raw: number = bounds.length > position ? bounds[position] : 0;
      return Number.isFinite(raw) ? raw : 0;
    };
    const orderOnly = bounds.length < 4 || bounds.slice(0, 4).some((v: number): boolean => !Number.isFinite(v)) ||
      bounds[2] <= bounds[0] || bounds[3] <= bounds[1];
    blocks.push({ orderOnly: orderOnly, text: text, left: at(0), top: at(1), right: at(2), bottom: at(3) });
  }
  return orderedOcrBlocks(blocks);
}

function ensureOcrReady(): Promise<void> {
  if (!ocrInitPromise) {
    ocrInitPromise = textRecognition.init().then((ready: boolean): void => {
      if (!ready) {
        ocrInitPromise = undefined;
        throw new Error('系统文字识别初始化失败');
      }
    }).catch((error: Error): void => {
      ocrInitPromise = undefined;
      throw error;
    });
  }
  return ocrInitPromise;
}

/** Probe the system text-recognition service; a missing capability degrades. */
export async function imeOcrReadiness(): Promise<ImeOcrReadiness> {
  try {
    await ensureOcrReady();
    return { ready: true, message: '' };
  } catch (error) {
    const detail: string = error instanceof Error ? error.message : String(error);
    return {
      ready: false,
      message: '系统文字识别不可用：' + detail + '；请确认设备支持文字识别后重试'
    };
  }
}

export interface ImePhotoFrame {
  width: number;
  height: number;
  image: string;
}

/**
 * Read the captured JPEG at [path], decode a downscaled RGBA_8888 PixelMap
 * (exactly what system OCR requires) and return it base64-encoded for callers
 * that still use the legacy frame wire.
 */
export async function encodePhotoForOcr(path: string): Promise<ImePhotoFrame> {
  let file: fileIo.File | undefined = undefined;
  let source: image.ImageSource | undefined = undefined;
  let pixelMap: image.PixelMap | undefined = undefined;
  let packer: image.ImagePacker | undefined = undefined;
  try {
    file = fileIo.openSync(path, fileIo.OpenMode.READ_ONLY);
    const stat: fileIo.Stat = fileIo.statSync(file.fd);
    if (stat.size <= 0) throw new Error('照片文件为空，请重拍');
    source = image.createImageSource(file.fd);
    const info: image.ImageInfo = await source.getImageInfo();
    const width: number = info.size.width;
    const height: number = info.size.height;
    if (!(width > 0) || !(height > 0)) throw new Error('照片尺寸无效，请重拍');
    const longest: number = Math.max(width, height);
    const scale: number = longest > MAX_EDGE ? MAX_EDGE / longest : 1;
    const targetSize: image.Size = {
      width: Math.max(1, Math.round(width * scale)),
      height: Math.max(1, Math.round(height * scale))
    };
    const pixelMapOptions: image.DecodingOptions = {
      desiredSize: targetSize,
      desiredPixelFormat: image.PixelMapFormat.RGBA_8888
    };
    pixelMap = await source.createPixelMap(pixelMapOptions);
    packer = image.createImagePacker();
    const packed: ArrayBuffer = await packer.packToData(pixelMap, { format: 'image/jpeg', quality: 88 });
    const bytes: Uint8Array = new Uint8Array(packed);
    return {
      width: Math.round(width * scale),
      height: Math.round(height * scale),
      image: new util.Base64Helper().encodeToStringSync(bytes)
    };
  } finally {
    if (packer) await packer.release().catch(() => {});
    if (pixelMap) await pixelMap.release().catch(() => {});
    if (source) await source.release().catch(() => {});
    if (file) {
      try { fileIo.closeSync(file.fd); } catch (_) {}
    }
  }
}

function minCoord(value: number, fallback: number): number {
  return Number.isFinite(value) ? value : fallback;
}

function convertSystemResult(result: textRecognition.TextRecognitionResult,
  width: number, height: number): ImeOcrBlock[] {
  const blocks: ImeOcrBlock[] = [];
  const rawBlocks: textRecognition.TextBlock[] = result.blocks || [];
  for (const block of rawBlocks) {
    const before = blocks.length;
    const lines: textRecognition.TextLine[] = block.lines || [];
    if (lines.length > 0) {
      for (const line of lines) {
        const text: string = (line.value || '').trim();
        if (!text) continue;
        const points: textRecognition.PixelPoint[] = Array.isArray(line.cornerPoints) ? line.cornerPoints : [];
        let left: number = width;
        let top: number = height;
        let right: number = 0;
        let bottom: number = 0;
        let orderOnly = points.length < 2;
        for (const point of points) {
          if (!point || !Number.isFinite(point.x) || !Number.isFinite(point.y)) { orderOnly = true; break; }
          const x: number = minCoord(point.x, 0);
          const y: number = minCoord(point.y, 0);
          if (x < left) left = x;
          if (y < top) top = y;
          if (x > right) right = x;
          if (y > bottom) bottom = y;
        }
        if (points.length === 0) { left = 0; top = 0; right = width; bottom = (blocks.length + 1) * 10; }
        blocks.push({ orderOnly: orderOnly || right <= left || bottom <= top, text: text,
          left: left, top: top, right: right, bottom: bottom });
      }
    }
    // Some blocks have blank line placeholders but usable block text and no reliable box.
    if (blocks.length === before && block.value && block.value.trim()) {
      blocks.push({ orderOnly: true, text: block.value.trim(), left: 0, top: 0, right: width, bottom: height });
    }
  }
  if (blocks.length === 0 && result.value && result.value.trim()) {
    const rows: string[] = result.value.split(/\r?\n/);
    let order: number = 0;
    for (const row of rows) {
      const text: string = row.trim();
      if (!text) continue;
      blocks.push({ orderOnly: true, text: text, left: 0, top: order * 10, right: width, bottom: order * 10 + 10 });
      order++;
    }
  }
  return orderedOcrBlocks(blocks);
}

async function recognizePixelMap(source: image.ImageSource,
  targetWidth: number, targetHeight: number): Promise<ImeOcrBlock[]> {
  let pixelMap: image.PixelMap | undefined = undefined;
  try {
    const targetSize: image.Size = { width: targetWidth, height: targetHeight };
    const options: image.DecodingOptions = {
      desiredSize: targetSize,
      desiredPixelFormat: image.PixelMapFormat.RGBA_8888
    };
    const map: image.PixelMap = await source.createPixelMap(options);
    pixelMap = map;
    await ensureOcrReady();
    const result: textRecognition.TextRecognitionResult = await textRecognition.recognizeText(
      { pixelMap: map }, { isDirectionDetectionSupported: false });
    return convertSystemResult(result, targetWidth, targetHeight);
  } finally {
    if (pixelMap) await pixelMap.release().catch(() => {});
  }
}

/** OCR the captured JPEG file at [path], keeping the OCR target size so the
 *  caller can map bounds back onto the on-screen photo (task cam53). */
export async function recognizePhotoFileDetailed(path: string): Promise<ImePhotoOcrResult> {
  let file: fileIo.File | undefined = undefined;
  let source: image.ImageSource | undefined = undefined;
  try {
    file = fileIo.openSync(path, fileIo.OpenMode.READ_ONLY);
    const stat: fileIo.Stat = fileIo.statSync(file.fd);
    if (stat.size <= 0) throw new Error('照片文件为空，请重拍');
    source = image.createImageSource(file.fd);
    const info: image.ImageInfo = await source.getImageInfo();
    const width: number = info.size.width;
    const height: number = info.size.height;
    if (!(width > 0) || !(height > 0)) throw new Error('照片尺寸无效，请重拍');
    const longest: number = Math.max(width, height);
    const scale: number = longest > MAX_EDGE ? MAX_EDGE / longest : 1;
    const targetWidth: number = Math.max(1, Math.round(width * scale));
    const targetHeight: number = Math.max(1, Math.round(height * scale));
    const blocks: ImeOcrBlock[] = await recognizePixelMap(source, targetWidth, targetHeight);
    return {
      blocks: blocks,
      regions: normalizeOcrBlocks(blocks, targetWidth, targetHeight),
      width: targetWidth,
      height: targetHeight
    };
  } finally {
    if (source) await source.release().catch(() => {});
    if (file) {
      try { fileIo.closeSync(file.fd); } catch (_) {}
    }
  }
}

/** OCR the captured JPEG file at [path] with the system text-recognition kit. */
export async function recognizePhotoFile(path: string): Promise<ImeOcrBlock[]> {
  return (await recognizePhotoFileDetailed(path)).blocks;
}

/** Legacy base64-frame entry point: decode the JPEG bytes and run system OCR. */
export async function recognizePhoto(frame: ImePhotoFrame): Promise<ImeOcrBlock[]> {
  if (!frame || !frame.image) throw new Error('识别图像为空');
  const bytes: Uint8Array = new util.Base64Helper().decodeSync(frame.image);
  const copy: Uint8Array = new Uint8Array(bytes.length);
  copy.set(bytes);
  let source: image.ImageSource | undefined = undefined;
  try {
    source = image.createImageSource(copy.buffer as ArrayBuffer);
    const info: image.ImageInfo = await source.getImageInfo();
    const width: number = info.size.width > 0 ? info.size.width : frame.width;
    const height: number = info.size.height > 0 ? info.size.height : frame.height;
    if (!(width > 0) || !(height > 0)) throw new Error('识别图像尺寸无效');
    const longest: number = Math.max(width, height);
    const scale: number = longest > MAX_EDGE ? MAX_EDGE / longest : 1;
    return await recognizePixelMap(source, Math.max(1, Math.round(width * scale)),
      Math.max(1, Math.round(height * scale)));
  } finally {
    if (source) await source.release().catch(() => {});
  }
}

/** System-camera picker profile used by the capture ability (rear camera). */
export function photoPickerProfile(saveUri: string): cameraPicker.PickerProfile {
  const profile: cameraPicker.PickerProfile = {
    cameraPosition: camera.CameraPosition.CAMERA_POSITION_BACK,
    saveUri: saveUri
  };
  return profile;
}

/** The media type array for a still-photo capture. */
export function photoMediaTypes(): cameraPicker.PickerMediaType[] {
  return [cameraPicker.PickerMediaType.PHOTO];
}
