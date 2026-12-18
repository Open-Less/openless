import { camera, cameraPicker } from '@kit.CameraKit';
import { image } from '@kit.ImageKit';
import { fileIo } from '@kit.CoreFileKit';
import { util } from '@kit.ArkTS';
import nativeHost from 'libopenless_harmony.so';

/**
 * Harmony photo-input pipeline (Android ImeCameraOcr parity):
 *
 *  IME extension (no UIAbility, cannot launch system UI)
 *    --startAbility--> ImePhotoCaptureAbility (main-app process)
 *        cameraPicker.pick(..., PHOTO, saveUri=<groupDir>/ime-photo.jpg)
 *    --result file in the shared data group-->
 *  IME extension reads the JPEG, encodes a downscaled copy as base64 and
 *  hands it to the native `ime_ocr` command (same wire contract as the
 *  Android ImeNativeOcrEngine):
 *    capability: {"op":"capability"}      -> {ok, value:{ready, message?}}
 *    recognize:  {"op":"recognize", width, height, image:<base64 jpeg>}
 *                                        -> {ok, value:{blocks:[{text,bounds}]}}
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

const OCR_COMMAND: string = 'ime_ocr';
const MAX_EDGE: number = 1600;

interface OcrWireReply {
  ok: boolean;
  error?: string;
  value?: OcrWireValue;
}

interface OcrWireValue {
  ready?: boolean;
  message?: string;
  blocks?: OcrWireBlock[];
}

interface OcrWireBlock {
  text?: string;
  bounds?: number[];
  box?: number[];
}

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

/** Parse the native value payload (object with blocks, or a bare array). */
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

/** Probe the native OCR backend; a missing command degrades, never throws. */
export async function imeOcrReadiness(): Promise<ImeOcrReadiness> {
  try {
    const wire: string = await nativeHost.invokeAsync(OCR_COMMAND, JSON.stringify({ op: 'capability' }));
    const reply: OcrWireReply = JSON.parse(wire) as OcrWireReply;
    if (!reply.ok) {
      return {
        ready: false,
        message: '本地识别内核未就绪：' + (reply.error || '未知错误') + '；请在主应用更新识别模型后点“重试检测”'
      };
    }
    const value: OcrWireValue | undefined = reply.value;
    if (value && value.ready === false) {
      return { ready: false, message: value.message || '本地 OCR 模型未就绪，请先在主应用安装模型权重' };
    }
    return { ready: true, message: '' };
  } catch (error) {
    const detail: string = error instanceof Error ? error.message : String(error);
    return { ready: false, message: '本地识别内核不可用：' + detail + '；拍照仍可打开系统相机，识别通道待后端升级' };
  }
}

export interface ImePhotoFrame {
  width: number;
  height: number;
  image: string;
}

/**
 * Read the captured JPEG at [path], downscale so the long edge fits
 * MAX_EDGE (the native engine never needs the full sensor frame), re-encode
 * as JPEG and return it base64-based for the wire. Throws Error with a
 * user-readable message on any IO/decode failure.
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
    pixelMap = await source.createPixelMap();
    const width: number = info.size.width;
    const height: number = info.size.height;
    const longest: number = Math.max(width, height);
    if (longest > MAX_EDGE && longest > 0) {
      const scale: number = MAX_EDGE / longest;
      await pixelMap.scale(width * scale, height * scale);
    }
    packer = image.createImagePacker();
    const packed: ArrayBuffer = await packer.packToData(pixelMap, { format: 'image/jpeg', quality: 88 });
    const bytes: Uint8Array = new Uint8Array(packed);
    return {
      width: Math.round(width * (longest > MAX_EDGE ? MAX_EDGE / longest : 1)),
      height: Math.round(height * (longest > MAX_EDGE ? MAX_EDGE / longest : 1)),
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

interface OcrRecognizeArgs {
  op: string;
  width: number;
  height: number;
  image: string;
}

/** Run one recognition pass over an encoded frame. */
export async function recognizePhoto(frame: ImePhotoFrame): Promise<ImeOcrBlock[]> {
  const args: OcrRecognizeArgs = {
    op: 'recognize',
    width: frame.width,
    height: frame.height,
    image: frame.image
  };
  const wire: string = await nativeHost.invokeAsync(OCR_COMMAND, JSON.stringify(args));
  const reply: OcrWireReply = JSON.parse(wire) as OcrWireReply;
  if (!reply.ok) throw new Error(reply.error || '识别失败');
  const empty: OcrWireValue = { blocks: [] };
  const value: OcrWireValue = reply.value || empty;
  return parseOcrBlocks(JSON.stringify(value));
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
