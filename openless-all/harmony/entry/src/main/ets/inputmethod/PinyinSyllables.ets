/**
 * Complete-syllable table and leading-boundary rules for the expanded
 * candidate rail. Ported from Android `ImePinyinPrior` / `ImePinyinRecall`
 * (ImeLetterEvidence.kt / ImePinyinRecall.kt): the rail only ever offers
 * leading boundaries of the current spelling, so picking one can never drop
 * intervening input.
 */
const SYLLABLES: string[] = (
  'a ai an ang ao e ei en eng er o ou ' +
  'ba bai ban bang bao bei ben beng bi bian biao bie bin bing bo bu ' +
  'pa pai pan pang pao pei pen peng pi pian piao pie pin ping po pou pu ' +
  'ma mai man mang mao me mei men meng mi mian miao mie min ming miu mo mou mu ' +
  'fa fan fang fei fen feng fo fou fu ' +
  'da dai dan dang dao de dei den deng di dia dian diao die ding diu dong dou du duan dui dun duo ' +
  'ta tai tan tang tao te teng ti tian tiao tie ting tong tou tu tuan tui tun tuo ' +
  'na nai nan nang nao ne nei nen neng ni nian niang niao nie nin ning niu nong nou nu nuan nuo nv nve ' +
  'la lai lan lang lao le lei leng li lia lian liang liao lie lin ling liu long lou lu luan lun luo lv lve ' +
  'ga gai gan gang gao ge gei gen geng gong gou gu gua guai guan guang gui gun guo ' +
  'ka kai kan kang kao ke ken keng kong kou ku kua kuai kuan kuang kui kun kuo ' +
  'ha hai han hang hao he hei hen heng hong hou hu hua huai huan huang hui hun huo ' +
  'ji jia jian jiang jiao jie jin jing jiong jiu ju juan jue jun ' +
  'qi qia qian qiang qiao qie qin qing qiong qiu qu quan que qun ' +
  'xi xia xian xiang xiao xie xin xing xiong xiu xu xuan xue xun ' +
  'zha zhai zhan zhang zhao zhe zhei zhen zheng zhi zhong zhou zhu zhua zhuai zhuan zhuang zhui zhun zhuo ' +
  'cha chai chan chang chao che chen cheng chi chong chou chu chua chuai chuan chuang chui chun chuo ' +
  'sha shai shan shang shao she shei shen sheng shi shou shu shua shuai shuan shuang shui shun shuo ' +
  'ran rang rao re ren reng ri rong rou ru ruan rui run ruo ' +
  'za zai zan zang zao ze zei zen zeng zi zong zou zu zuan zui zun zuo ' +
  'ca cai can cang cao ce cen ceng ci cong cou cu cuan cui cun cuo ' +
  'sa sai san sang sao se sen seng si song sou su suan sui sun suo ' +
  'ya yan yang yao ye yi yin ying yo yong you yu yuan yue yun wa wai wan wang wei wen weng wo wu'
).split(' ');

const SYLLABLE_SET: Set<string> = new Set<string>(SYLLABLES);

/** All complete syllables (HM-R1: local T9 fallback expansion). */
export function pinyinSyllables(): string[] {
  return SYLLABLES;
}

/** True when [part] is a complete Mandarin syllable (Android complete()). */
export function pinyinComplete(part: string): boolean {
  return SYLLABLE_SET.has(part);
}

function isPinyinHan(ch: string): boolean {
  const code = ch.charCodeAt(0);
  return code >= 0x3400 && code <= 0x9FFF;
}

/**
 * Selectable leading boundaries of [draft] (Android `boundaries`): prefixes
 * of the first letter run, longest first, keeping only complete syllables
 * (plus the zh/ch/sh initials, which are never complete on their own).
 */
export function pinyinBoundaries(draft: string): string[] {
  if (!draft) return [];
  let start = 0;
  while (start < draft.length && isPinyinHan(draft[start])) start++;
  const rest = draft.slice(start);
  const cut = rest.indexOf("'");
  const run = cut >= 0 ? rest.slice(0, cut) : rest;
  if (!run || !/^[a-z]+$/.test(run)) return [];
  const out: string[] = [];
  const max = Math.min(6, run.length);
  for (let len = max; len >= 1; len--) {
    const prefix = run.slice(0, len);
    if (len === 1 || pinyinComplete(prefix) || prefix === 'zh' || prefix === 'ch' || prefix === 'sh') {
      out.push(prefix);
    }
  }
  return out;
}

/**
 * Next-letter set after [raw] (port of Android `ImePinyinPrior.after` in
 * ImeLetterEvidence.kt): take the segment after the last apostrophe, keep
 * only prefixes reachable by complete syllables, and return the distinct
 * following characters. Read-only; no history or user strings retained.
 * Empty when the tail is not a reachable syllable prefix.
 */
const PINYIN_NEXT: Map<string, Set<string>> = (() => {
  const map: Map<string, Set<string>> = new Map<string, Set<string>>();
  for (const word of SYLLABLES) {
    for (let i = 0; i < word.length; i++) {
      const prefix: string = word.slice(0, i);
      let set: Set<string> | undefined = map.get(prefix);
      if (!set) { set = new Set<string>(); map.set(prefix, set); }
      set.add(word[i]);
    }
  }
  return map;
})();

export function pinyinAfter(raw: string): Set<string> {
  const cut: number = raw.lastIndexOf("'");
  const part: string = cut >= 0 ? raw.slice(cut + 1) : raw;
  if (part.length < 1 || part.length > 64 || !/^[a-z]+$/.test(part)) return new Set<string>();
  const reachable: boolean[] = new Array<boolean>(part.length + 1).fill(false);
  reachable[0] = true;
  for (let i = 0; i < part.length; i++) {
    if (!reachable[i]) continue;
    if (part.length - i <= 6) {
      const tail: Set<string> | undefined = PINYIN_NEXT.get(part.slice(i));
      if (tail) return tail;
    }
    const maxJ: number = Math.min(i + 6, part.length);
    for (let j = i + 1; j <= maxJ; j++) {
      if (pinyinComplete(part.slice(i, j))) reachable[j] = true;
    }
  }
  return new Set<string>();
}

/**
 * Remainder of [draft] after consuming the locked [path] segments
 * (Android `remainder`). Returns null when any step is not a boundary.
 */
export function pinyinRemainder(draft: string, path: string): string | null {
  let rest = draft;
  let start = 0;
  while (start < rest.length && isPinyinHan(rest[start])) start++;
  rest = rest.slice(start);
  const parts = path.split("'");
  for (const part of parts) {
    if (pinyinBoundaries(rest).indexOf(part) < 0) return null;
    rest = rest.slice(part.length);
    if (rest.startsWith("'")) rest = rest.slice(1);
  }
  return rest;
}
