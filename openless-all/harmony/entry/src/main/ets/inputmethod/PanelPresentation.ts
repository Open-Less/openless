// Presentation only: never feed inferred boundaries back to the decoder.
const SYLLABLES = new Set<string>((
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
  return raw.split(/['’\s]+/).map((part: string) => segmentPinyin(part)).join("'");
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
  /** rawToDisplay[rawCaret] = displayCaret, for rawCaret 0..raw.length. */
  rawToDisplay: number[];
  /** displayToRaw[displayCaret] = rawCaret, for displayCaret 0..display.length. */
  displayToRaw: number[];
}

export function pinyinDisplayMap(raw: string): PinyinDisplayMap {
  const display = displayPinyin(raw);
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
    if (rc === ' ' || rc === '\t' || rc === '\n' || rc === '\r') {
      // Whitespace run in the raw preedit: collapse to one synthetic "'".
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
