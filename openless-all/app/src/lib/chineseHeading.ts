import { loadDefaultSimplifiedChineseParser, loadDefaultTraditionalChineseParser } from 'budoux';

let simplified: ReturnType<typeof loadDefaultSimplifiedChineseParser> | undefined;
let traditional: ReturnType<typeof loadDefaultTraditionalChineseParser> | undefined;

/** Preserve the source text, including existing whitespace, at every break. */
export function chineseHeadingParts(text: string, lang: string): string[] {
  if (!/^zh(?:-|$)/i.test(lang) || !/\p{Script=Han}/u.test(text)) return [text];
  const parser = /(?:^|-)(?:hant|tw|hk|mo)(?:-|$)/i.test(lang)
    ? (traditional ??= loadDefaultTraditionalChineseParser())
    : (simplified ??= loadDefaultSimplifiedChineseParser());
  const parts: string[] = [];
  for (const part of parser.parse(text)) {
    const previous = parts.at(-1);
    // A discretionary break must not put closing punctuation at line start or
    // put opening punctuation at line end, even if the model proposes it.
    if (previous && (/[\p{Ps}\p{Pi}]\s*$/u.test(previous) || /^\s*[\p{Pe}\p{Pf}、。，．？！：；,.?!:;]/u.test(part))) {
      parts[parts.length - 1] += part;
    } else {
      parts.push(part);
    }
  }
  return parts;
}
