import { camera, cameraPicker } from '@kit.CameraKit';
import { textRecognition } from '@kit.CoreVisionKit';
import { image } from '@kit.ImageKit';
import { fileIo } from '@kit.CoreFileKit';
import { util } from '@kit.ArkTS';

/**
 * Harmony photo-input OCR pipeline (Android ImeCameraOcr parity):
 *
 *  IME extension (no UIAbility, cannot launch system UI)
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
  text: string;
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export interface ImeOcrReadiness {
  ready: boolean;
  message: string;
}

const MAX_EDGE: number = 1600;
let ocrInitPromise: Promise<void> | undefined = undefined;

/** Visual reading order: line by line, left to right inside a line. */
export function orderedOcrBlocks(blocks: ImeOcrBlock[]): ImeOcrBlock[] {
  const visible: ImeOcrBlock[] = blocks.filter((block: ImeOcrBlock) => block.text.trim().length > 0);
  if (visible.length < 2) return visible;
  const heights: number[] = visible.map((block: ImeOcrBlock) => block.bottom - block.top)
    .filter((height: number) => height > 0).sort((a: number, b: number) => a - b);
  const lineHeight: number = heights.length > 0 ? heights[Math.floor(heights.length / 2)] : 0;
  const tolerance: number = lineHeight > 0 ? lineHeight * 0.5 : Number.MAX_VALUE;
  const lines: ImeOcrBlock[][] = [];
  const centres: number[] = [];
  for (const block of visible) {
    const height: number = block.bottom - block.top;
    const centre: number = height > 0 ? (block.top + block.bottom) / 2 : Number.NaN;
    let line: number = -1;
    for (let i: number = lines.length - 1; i >= 0; i--) {
      const known: number = centres[i];
      if (Number.isNaN(centre) || Number.isNaN(known) || Math.abs(known - centre) <= tolerance) {
        line = i;
        break;
      }
    }
    if (line < 0) {
      lines.push([block]);
      centres.push(centre);
    } else {
      lines[line].push(block);
      if (Number.isNaN(centres[line])) centres[line] = centre;
    }
  }
  const order: number[] = lines.map((_row: ImeOcrBlock[], index: number) => index)
    .sort((a: number, b: number) => {
      const ca: number = centres[a];
      const cb: number = centres[b];
      const va: number = Number.isNaN(ca) ? Number.MAX_VALUE : ca;
      const vb: number = Number.isNaN(cb) ? Number.MAX_VALUE : cb;
      return va - vb;
    });
  const out: ImeOcrBlock[] = [];
  for (const index of order) {
    const row: ImeOcrBlock[] = lines[index].slice()
      .sort((a: ImeOcrBlock, b: ImeOcrBlock) => a.left - b.left);
    for (const block of row) out.push(block);
  }
  return out;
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
    const bounds: number[] = item.bounds || item.box || [];
    const at = (position: number): number => {
      const raw: number = bounds.length > position ? bounds[position] : 0;
      return Number.isFinite(raw) ? raw : 0;
    };
    blocks.push({ text: text, left: at(0), top: at(1), right: at(2), bottom: at(3) });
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
    const lines: textRecognition.TextLine[] = block.lines || [];
    if (lines.length > 0) {
      for (const line of lines) {
        const text: string = (line.value || '').trim();
        if (!text) continue;
        const points: textRecognition.PixelPoint[] = line.cornerPoints || [];
        let left: number = width;
        let top: number = height;
        let right: number = 0;
        let bottom: number = 0;
        for (const point of points) {
          const x: number = minCoord(point.x, 0);
          const y: number = minCoord(point.y, 0);
          if (x < left) left = x;
          if (y < top) top = y;
          if (x > right) right = x;
          if (y > bottom) bottom = y;
        }
        if (points.length === 0) { left = 0; top = 0; right = width; bottom = (blocks.length + 1) * 10; }
        blocks.push({ text: text, left: left, top: top, right: right, bottom: bottom });
      }
    } else if (block.value && block.value.trim()) {
      blocks.push({ text: block.value.trim(), left: 0, top: 0, right: width, bottom: height });
    }
  }
  if (blocks.length === 0 && result.value && result.value.trim()) {
    const rows: string[] = result.value.split(/\r?\n/);
    let order: number = 0;
    for (const row of rows) {
      const text: string = row.trim();
      if (!text) continue;
      blocks.push({ text: text, left: 0, top: order * 10, right: width, bottom: order * 10 + 10 });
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

/** OCR the captured JPEG file at [path] with the system text-recognition kit. */
export async function recognizePhotoFile(path: string): Promise<ImeOcrBlock[]> {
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
    return await recognizePixelMap(source, targetWidth, targetHeight);
  } finally {
    if (source) await source.release().catch(() => {});
    if (file) {
      try { fileIo.closeSync(file.fd); } catch (_) {}
    }
  }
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
  const profile: cameraPicker.PickerProfile = new cameraPicker.PickerProfile();
  profile.cameraPosition = camera.CameraPosition.CAMERA_POSITION_BACK;
  profile.saveUri = saveUri;
  return profile;
}

/** The media type array for a still-photo capture. */
export function photoMediaTypes(): cameraPicker.PickerMediaType[] {
  return [cameraPicker.PickerMediaType.PHOTO];
}
