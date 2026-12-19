import { http } from '@kit.NetworkKit';
import { UpstreamVocabSource } from './BuiltinPresets';

/**
 * Downloads an upstream open-source vocabulary list on demand and parses it
 * into plain words. Nothing is bundled in the app: the catalog in
 * BuiltinPresets.ets only carries metadata (URL + format), and the words are
 * fetched when the user taps “整库添加”.
 */

// Per-pack caps guard memory/latency: a raw upstream file can be tens of MB
// and tens of thousands of lines, but the local pack only ever keeps a
// bounded, editable copy.
export const MAX_UPSTREAM_WORDS: number = 2000;
export const MAX_UPSTREAM_BYTES: number = 4 * 1024 * 1024;
const REQUEST_TIMEOUT_MS: number = 15000;

export type UpstreamFetchState = 'downloading' | 'failed';

export interface UpstreamFetchResult {
  words: string[];
  truncated: boolean;
}

export class UpstreamVocabFetcher {
  private static textOf(result: Object): string {
    if (typeof result === 'string') return result;
    if (result instanceof ArrayBuffer) {
      // UTF-8 decode without TextDecoder (not available in every ArkTS env).
      const bytes = new Uint8Array(result);
      let out = '';
      let i = 0;
      while (i < bytes.length) {
        const b0 = bytes[i];
        if (b0 < 0x80) {
          out += String.fromCharCode(b0);
          i += 1;
        } else if (b0 >= 0xc0 && b0 < 0xe0 && i + 1 < bytes.length) {
          out += String.fromCharCode(((b0 & 0x1f) << 6) | (bytes[i + 1] & 0x3f));
          i += 2;
        } else if (b0 >= 0xe0 && b0 < 0xf0 && i + 2 < bytes.length) {
          out += String.fromCharCode(((b0 & 0x0f) << 12) | ((bytes[i + 1] & 0x3f) << 6) | (bytes[i + 2] & 0x3f));
          i += 3;
        } else if (b0 >= 0xf0 && i + 3 < bytes.length) {
          const cp = ((b0 & 0x07) << 18) | ((bytes[i + 1] & 0x3f) << 12) | ((bytes[i + 2] & 0x3f) << 6) | (bytes[i + 3] & 0x3f);
          const adj = cp - 0x10000;
          out += String.fromCharCode(0xd800 + (adj >> 10), 0xdc00 + (adj & 0x3ff));
          i += 4;
        } else {
          i += 1;
        }
      }
      return out;
    }
    return '';
  }

  /** Extracts the word column from one line; '' when the line carries no word. */
  static wordOfLine(line: string, format: string): string {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith('#')) return '';
    if (format === 'rime-yaml') {
      // Rime dict body rows are "<word>\t<pinyin/weight...>" after the '...'
      // marker; the YAML header ('name:', 'sort:', ... '...') is skipped.
      if (trimmed === '...') return '';
      if (/^[\w-]+:/.test(trimmed)) return '';
      const tab = trimmed.indexOf('\t');
      const wordCol = tab >= 0 ? trimmed.slice(0, tab) : trimmed;
      return wordCol.trim();
    }
    // thuocl-txt and tsv: first column is the word, separated by tab or spaces.
    const parts = trimmed.split(/[\t ]+/);
    return parts.length > 0 ? parts[0].trim() : '';
  }

  /**
   * Parses a whole upstream text body into deduplicated words, capped at
   * MAX_UPSTREAM_WORDS. Words longer than 20 chars or containing markup are
   * dropped so a stray format change upstream cannot poison the local pack.
   */
  static parse(text: string, format: string): UpstreamFetchResult {
    const words: string[] = [];
    const seen = new Set<string>();
    let truncated = false;
    const source: string = text.length > 0 && text.charCodeAt(0) === 0xFEFF ? text.slice(1) : text;
    for (const rawLine of source.split(/\r?\n/)) {
      const word = UpstreamVocabFetcher.wordOfLine(rawLine, format);
      if (!word || word.length > 20 || seen.has(word)) continue;
      // Reject YAML/list debris and single punctuation marks.
      if (/^[#\-*>[\]{}|]/.test(word) || word === '...' || word === '---') continue;
      seen.add(word);
      if (words.length >= MAX_UPSTREAM_WORDS) { truncated = true; break; }
      words.push(word);
    }
    return { words, truncated };
  }

  static async fetch(source: UpstreamVocabSource): Promise<UpstreamFetchResult> {
    if (!/^https:\/\//i.test(source.url)) {
      throw new Error('词库来源地址无效');
    }
    const client = http.createHttp();
    try {
      const response = await client.request(source.url, {
        method: http.RequestMethod.GET,
        expectDataType: http.HttpDataType.ARRAY_BUFFER,
        maxLimit: MAX_UPSTREAM_BYTES,
        connectTimeout: REQUEST_TIMEOUT_MS,
        readTimeout: REQUEST_TIMEOUT_MS
      });
      if (response.responseCode !== 200) {
        throw new Error('下载失败（HTTP ' + response.responseCode + '）');
      }
      const body = UpstreamVocabFetcher.textOf(response.result as Object);
      if (!body) throw new Error('词库内容为空');
      const parsed = UpstreamVocabFetcher.parse(body, source.format);
      if (!parsed.words.length) throw new Error('词库中没有可用的词条');
      return parsed;
    } finally {
      client.destroy();
    }
  }
}
