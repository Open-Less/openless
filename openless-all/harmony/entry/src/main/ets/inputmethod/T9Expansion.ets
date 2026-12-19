/**
 * HM-R2 (nine-key host closure): pure-TS T9 digit expansion shared by the
 * legacy Rime path (InputSession) and the transactional live path
 * (ImeLiveController host fallback). Same digit->letter map and
 * at-most-8 suffix paths as the Rust core `t9`. Extracted verbatim from
 * InputSession.localT9Queries so both call sites cannot drift apart.
 */
import { pinyinSyllables } from './PinyinSyllables';

export function t9DigitOf(ch: string): string {
  if ('abc'.indexOf(ch) >= 0) return '2';
  if ('def'.indexOf(ch) >= 0) return '3';
  if ('ghi'.indexOf(ch) >= 0) return '4';
  if ('jkl'.indexOf(ch) >= 0) return '5';
  if ('mno'.indexOf(ch) >= 0) return '6';
  if ('pqrs'.indexOf(ch) >= 0) return '7';
  if ('tuv'.indexOf(ch) >= 0) return '8';
  return '9';
}

export function t9Queries(digits: string): string[] {
  if (!digits || digits.length > 32 || !/^[2-9]+$/.test(digits)) return [];
  const terms = pinyinSyllables();
  const codes: string[] = terms.map((s: string): string => {
    let code = '';
    for (const ch of Array.from(s)) code += t9DigitOf(ch);
    return code;
  });
  const suffix: string[][] = [];
  for (let i = 0; i <= digits.length; i++) suffix.push([]);
  suffix[digits.length] = [''];
  for (let pos = digits.length - 1; pos >= 0; pos--) {
    const remaining = digits.slice(pos);
    let rows: string[] = [];
    const partial: string[] = [];
    for (let t = 0; t < terms.length; t++) {
      const code = codes[t];
      if (remaining.startsWith(code)) {
        for (const tail of suffix[pos + code.length]) {
          rows.push(tail ? terms[t] + "'" + tail : terms[t]);
        }
      } else if (code.startsWith(remaining)) {
        partial.push(terms[t]);
      }
    }
    if (rows.length === 0) rows = partial;
    rows.sort((a: string, b: string): number => {
      const ca = a.split("'").length - 1;
      const cb = b.split("'").length - 1;
      return ca !== cb ? ca - cb : (a < b ? -1 : a > b ? 1 : 0);
    });
    const dedup: string[] = [];
    for (const r of rows) if (!dedup.includes(r)) dedup.push(r);
    suffix[pos] = dedup.slice(0, 8);
  }
  return suffix[0];
}
