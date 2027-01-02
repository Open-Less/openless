// Presentation only: never feed inferred boundaries back to the decoder.
const SYLLABLES = new Set<string>((
  'fiao kei lo rua tei zhei ng lue cei yiao hng biang qui ' +
  'a ai an ang ao ba bai ban bang bao bei ben beng bi bian biao bie bin bing bo bu ' +
  'ca cai can cang cao ce cen ceng cha chai chan chang chao che chen cheng chi chong chou chu chua chuai chuan chuang chui chun chuo ci cong cou cu cuan cui cun cuo ' +
  'da dai dan dang dao de dei den deng di dia dian diao die ding diu dong dou du duan dui dun duo e ei en eng er ' +
  'fa fan fang fei fen feng fo fou fu ga gai gan gang gao ge gei gen geng gong gou gu gua guai guan guang gui gun guo ' +
  'ha hai han hang hao he hei hen heng hong hou hu hua huai huan huang hui hun huo ji jia jian jiang jiao jie jin jing jiong jiu ju juan jue jun ' +
  'ka kai kan kang kao ke ken keng kong kou ku kua kuai kuan kuang kui kun kuo la lai lan lang lao le lei leng li lia lian liang liao lie lin ling liu long lou lu luan lun luo lv lve ' +
  'ma mai man mang mao me mei men meng mi mian miao mie min ming miu mo mou mu na nai nan nang nao ne nei nen neng ni nian niang niao nie nin ning niu nong nou nu nuan nuo nv nve ' +
  'o ou pa pai pan pang pao pei pen peng pi pian piao pie pin ping po pou pu qi qia qian qiang qiao qie qin qing qiong qiu qu quan que qun ' +
  'ran rang rao re ren reng ri rong rou ru ruan rui run ruo sa sai san sang sao se sen seng sha shai shan shang shao she shei shen sheng shi shou shu shua shuai shuan shuang shui shun shuo si song sou su suan sui sun suo ' +
  'ta tai tan tang tao te teng ti tian tiao tie ting tong tou tu tuan tui tun tuo wa wai wan wang wei wen weng wo wu xi xia xian xiang xiao xie xin xing xiong xiu xu xuan xue xun ' +
  'ya yan yang yao ye yi yin ying yo yong you yu yuan yue yun za zai zan zang zao ze zei zen zeng zha zhai zhan zhang zhao zhe zhen zheng zhi zhong zhou zhu zhua zhuai zhuan zhuang zhui zhun zhuo zi zong zou zu zuan zui zun zuo'
).split(' '));

export function displayPinyin(raw: string): string {
  if (!/^[a-zA-Z'’\s]+$/.test(raw) || raw.length > 128) return raw;
  // Each explicit boundary owns a caret stop, including repeated and trailing ones.
  return raw.split(/['’\s]/).map((part: string) => segmentPinyin(part)).join("'");
}

/**
 * Estimated advance (vp, glyph box incl. the 1.5vp padding on each side)
 * for one displayed pinyin character, used only before its real width has
 * been measured. The old flat 11vp overestimated narrow letters by ~1.5vp
 * each, so after 32 meaningless letters the end caret sat ~48vp past the
 * last glyph (device: text end 674px, caret 786px). Estimates are grouped
 * by glyph width at 13vp Medium so the unmeasured error stays within a
 * few vp even for a long run; measured widths replace them as they land.
 */
export function pinyinAdvance(ch: string): number {
  if (ch === "'") return 6.5;
  if (ch === 'i' || ch === 'l' || ch === 'j') return 6.5;
  if (ch === 'f' || ch === 't' || ch === 'r') return 7.5;
  if (ch === 'm' || ch === 'w') return 13.5;
  if (ch >= 'A' && ch <= 'Z') return 11;
  if (ch === ' ' || ch === '\t') return 6.5;
  return 9.5;
}

/**
 * Parse an ArkUI Area length into vp. Area width/height arrive as strings
 * such as "21.00vp" (or "42.00px" on px-denominated layouts); the old
 * Number(area.width) call therefore produced NaN and every measured width
 * was silently discarded, leaving the flat estimate in charge for the
 * whole string. Bare numbers are already vp. Returns 0 for unparsable
 * input so callers keep their previous width.
 */
export function areaWidthVp(raw: unknown, pxToVp: (px: number) => number): number {
  if (typeof raw === 'number') return Number.isFinite(raw) && raw > 0 ? raw : 0;
  if (typeof raw !== 'string') return 0;
  const match = raw.trim().match(/^(-?\d+(?:\.\d+)?)(vp|px)?$/);
  if (!match) return 0;
  const value: number = Number(match[1]);
  if (!Number.isFinite(value) || value <= 0) return 0;
  return match[2] === 'px' ? pxToVp(value) : value;
}

/**
 * Keep the self-drawn caret inside the laid-out pinyin row: never left of
 * the 2vp leading gutter, never past the row's right padding (3vp).
 * Guards the not-yet-measured window where estimates overshoot the ink.
 */
export function clampCaretX(x: number, rowWidth: number): number {
  if (!Number.isFinite(x)) return 2;
  const end: number = Number.isFinite(rowWidth) && rowWidth > 5 ? rowWidth - 3 : x;
  return Math.max(2, Math.min(end, x));
}

/**
 * Raw preedit -> display text for the pinyin bar, plus the raw caret each
 * displayed caret position belongs to. Rime's `preedit` separates syllables
 * with spaces while the decoder `encoding` carries no spaces at all, so the
 * caret must be translated through this mapping instead of being reused as
 * an index into either string. User-typed apostrophes are real encoding
 * characters and stay 1:1; only inserted separators are synthetic.
 */
export interface PinyinDisplayMap {
  display: string;
  /** Exclusive displayed end of validated units, before any tail separator. */
  lockedEnd?: number;
  /** rawToDisplay[rawCaret] = displayCaret, for rawCaret 0..raw.length. */
  rawToDisplay: number[];
  /** displayToRaw[displayCaret] = rawCaret, for displayCaret 0..display.length. */
  displayToRaw: number[];
}

// Expand only a validated manual lock, never the editable input. Synthetic
// letters and delimiters share the preceding typed boundary.
export function lockedPinyinMap(raw: string, path: string): PinyinDisplayMap {
  if (!path || !/^[a-z]+('[a-z]+)*$/.test(path) || !/^[a-z' ]+$/.test(raw)) return pinyinDisplayMap(raw);
  let display = '';
  let offset = 0;
  let lockedEnd = 0;
  const forward: number[] = [0];
  const reverse: number[] = [0];
  for (const unit of path.split("'")) {
    const rest = raw.slice(offset);
    const initial = /^(zh|ch|sh|[bpmfdtnlgkhjqxryw]|[zcs](?!h))(?=$|[' bpmfdtnlgkhjqxrzcsyw])/.exec(rest);
    const used = rest.startsWith(unit) ? unit.length : (initial && unit.startsWith(initial[0]) ? initial[0].length : 0);
    if (!used) return pinyinDisplayMap(raw);
    for (let i = 0; i < unit.length; i++) {
      display += unit[i];
      if (i < used) offset++;
      forward[offset] = display.length;
      reverse.push(offset);
    }
    lockedEnd = display.length;
    if (offset < raw.length) {
      do {
        display += "'";
        if (raw[offset] === "'" || raw[offset] === ' ') forward[++offset] = display.length;
        reverse.push(offset);
      } while (raw[offset] === "'" || raw[offset] === ' ');
    }
  }
  const tail = pinyinDisplayMap(raw.slice(offset));
  for (let i = 1; i < tail.rawToDisplay.length; i++) forward.push(display.length + tail.rawToDisplay[i]);
  for (let i = 1; i < tail.displayToRaw.length; i++) reverse.push(offset + tail.displayToRaw[i]);
  return { display: display + tail.display, rawToDisplay: forward, displayToRaw: reverse, lockedEnd };
}

export function pinyinDisplayMap(raw: string): PinyinDisplayMap {
  const display = displayPinyin(raw);
  // Identity display (over-long input, or characters displayPinyin refuses
  // to segment): the caret map is 1:1. The walk below assumes synthetic
  // separators replace whitespace, which is false here — for a 220-char
  // spaced preedit it reported the end caret at 160 of 220, stranding the
  // caret mid-string on long meaningless input.
  if (display === raw) {
    const points: number[] = [];
    const length = Array.from(raw).length;
    for (let i = 0; i <= length; i++) points.push(i);
    return { display: display, rawToDisplay: points.slice(), displayToRaw: points.slice() };
  }
  const rawPoints = Array.from(raw);
  const displayPoints = Array.from(display);
  const rawToDisplay: number[] = [];
  const displayToRaw: number[] = [];
  // displayToRaw[0]: a caret before the first displayed char is raw 0 unless
  // the display starts with synthetic separators (never happens: separators
  // only sit between syllables), so 0 is always right here.
  displayToRaw.push(0);
  let d = 0;
  for (let r = 0; r < rawPoints.length; r++) {
    const rc = rawPoints[r];
    if (/\s/.test(rc)) {
      // Use the same whitespace class as displayPinyin, including full-width spaces.
      rawToDisplay[r] = d;
      if (d < displayPoints.length && displayPoints[d] === "'") {
        d++;
        displayToRaw[d] = r + 1;
      }
      continue;
    }
    if (d < displayPoints.length) {
      if (displayPoints[d] === "'" && rc !== "'" && rc !== '’') {
        // Synthetic separator inserted by segmentation inside a run: the
        // caret before this raw char sits AFTER the separator (it has no raw
        // index of its own), so rawToDisplay[r] is recorded only once past it.
        displayToRaw[d] = r;
        d++;
        displayToRaw[d] = r;
      }
    }
    rawToDisplay[r] = d;
    if (d < displayPoints.length) {
      d++;
      if (d <= displayPoints.length) displayToRaw[d] = r + 1;
    }
  }
  rawToDisplay[rawPoints.length] = d;
  for (let i = displayToRaw.length; i <= displayPoints.length; i++) displayToRaw[i] = rawToDisplay[rawPoints.length];
  return { display: display, rawToDisplay: rawToDisplay, displayToRaw: displayToRaw };
}

function segmentPinyin(raw: string): string {
  const code = raw.toLowerCase();
  const next: number[] = [];
  const cost: number[] = [];
  cost[code.length] = 0;
  for (let i = code.length - 1; i >= 0; i--) {
    next[i] = code.length;
    cost[i] = 100 + code.length - i;
    for (let j = Math.min(i + 6, code.length); j > i; j--) {
      if (SYLLABLES.has(code.slice(i, j)) && cost[j] + 1 < cost[i]) {
        cost[i] = cost[j] + 1;
        next[i] = j;
      }
    }
  }
  const parts: string[] = [];
  for (let i = 0; i < raw.length; i = next[i]) parts.push(raw.slice(i, next[i]));
  return parts.join("'");
}

export function slideIntent(x: number, rise: number, width: number): string {
  if (rise < 32) return '';
  if (width <= 0 || x < 0 || x > width) return 'cancel';
  return x < width / 3 ? 'polish' : x < width * 2 / 3 ? 'cancel' : 'translate';
}
