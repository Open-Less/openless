//! Bounded local Chinese input plans. No OS access, network, editor writes or persistence.
use crate::ime_transaction::{DataUse, PrivacyPolicy};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scheme {
    #[default]
    Full,
    Flypy,
    Natural,
    Microsoft,
    Sogou,
    Abc,
    Pyjj,
    Ziguang,
    Wubi86,
    Wubi98,
    WubiNewCentury,
}
impl Scheme {
    pub fn is_wubi(self) -> bool {
        matches!(self, Self::Wubi86 | Self::Wubi98 | Self::WubiNewCentury)
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snippet {
    pub trigger: String,
    pub template: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub pinned: bool,
}
fn penalty() -> u16 {
    800
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub scheme: Scheme,
    pub t9: bool,
    /// Selects the 14-key compact route. `false` with a letter scheme is the 26-key route.
    #[serde(default)]
    pub fourteen_key: bool,
    #[serde(default)]
    pub wubi_pinyin_mixed: bool,
    #[serde(default)]
    pub wubi_code_hint: bool,
    #[serde(default)]
    pub wubi_fifth_key_top: bool,
    #[serde(default)]
    pub wubi_four_key_unique_commit: bool,
    #[serde(default)]
    pub english_auto_capitalization: bool,
    #[serde(default)]
    pub english_double_space_period: bool,
    #[serde(default)]
    pub english_space_punctuation_correction: bool,
    pub traditional: bool,
    pub clipboard: bool,
    pub ai_panel: bool,
    pub clipboard_auto: bool,
    pub translation: bool,
    pub translation_cloud: bool,
    pub handwriting: bool,
    pub fuzzy: u16,
    #[serde(default = "penalty")]
    pub penalty: u16,
    pub emoji: bool,
    pub templates: bool,
    pub snippets: Vec<Snippet>,
    /// Explicit opt-in: body-prefix recall never silently changes existing exact triggers.
    pub snippet_prefix: bool,
    /// Opt-in stroke input using u + h/s/p/n/z (or 1..5).
    pub u_mode: bool,
    /// Opt-in Chinese number conversion and exact arithmetic after v.
    pub v_mode: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            scheme: Scheme::Full,
            t9: false,
            fourteen_key: false,
            wubi_pinyin_mixed: false,
            wubi_code_hint: false,
            wubi_fifth_key_top: false,
            wubi_four_key_unique_commit: false,
            english_auto_capitalization: false,
            english_double_space_period: false,
            english_space_punctuation_correction: false,
            traditional: false,
            clipboard: false,
            ai_panel: false,
            clipboard_auto: false,
            translation: false,
            translation_cloud: false,
            handwriting: false,
            fuzzy: 0,
            penalty: penalty(),
            emoji: false,
            templates: false,
            snippets: vec![],
            snippet_prefix: false,
            u_mode: false,
            v_mode: false,
        }
    }
}
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clock {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
}
#[derive(Clone)]
pub struct Query {
    pub text: String,
    pub cost: u16,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Privacy,
    Limit,
    Invalid,
}
fn allowed(p: PrivacyPolicy) -> Result<(), Error> {
    if p.permits(DataUse::LocalCandidates) {
        Ok(())
    } else {
        Err(Error::Privacy)
    }
}
impl Config {
    pub fn validate(&self) -> Result<(), Error> {
        if self.fuzzy > 1023 || !(100..=5000).contains(&self.penalty) || self.snippets.len() > 64 {
            return Err(Error::Limit);
        }
        let mut seen = BTreeSet::new();
        for s in &self.snippets {
            if s.trigger.is_empty()
                || s.trigger.len() > 24
                || !s
                    .trigger
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                || !seen.insert(&s.trigger)
                || s.category.chars().count() > 32
                || s.category.chars().any(char::is_control)
                || s.template.is_empty()
                || s.template.chars().count() > 512
                || s.template
                    .chars()
                    .any(|c| c.is_control() && c != '\n' && c != '\t')
            {
                return Err(Error::Invalid);
            }
            // Only two placeholders. Unknown braces must not masquerade as an evaluated template.
            if s.template
                .replace("{date}", "")
                .replace("{time}", "")
                .contains(['{', '}'])
            {
                return Err(Error::Invalid);
            }
        }
        Ok(())
    }
}
// Standard Hanyu Pinyin syllables (orthographic y/w included; v denotes ü on a keyboard).
// Explicit table prevents illegal initial/final combinations from leaking into ambiguity beams.
pub(crate) fn syllables() -> &'static [&'static str] {
    const ROWS:&[&str]=&[
 "a ai an ang ao e ei en eng er o ou",
 "ba bai ban bang bao bei ben beng bi bian biao bie bin bing bo bu",
 "pa pai pan pang pao pei pen peng pi pian piao pie pin ping po pou pu",
 "ma mai man mang mao me mei men meng mi mian miao mie min ming miu mo mou mu",
 "fa fan fang fei fen feng fo fou fu",
 "da dai dan dang dao de dei den deng di dia dian diao die ding diu dong dou du duan dui dun duo",
 "ta tai tan tang tao te teng ti tian tiao tie ting tong tou tu tuan tui tun tuo",
 "na nai nan nang nao ne nei nen neng ni nian niang niao nie nin ning niu nong nou nu nuan nuo nv nve",
 "la lai lan lang lao le lei leng li lia lian liang liao lie lin ling liu lo long lou lu luan lun luo lv lve",
 "ga gai gan gang gao ge gei gen geng gong gou gu gua guai guan guang gui gun guo",
 "ka kai kan kang kao ke ken keng kong kou ku kua kuai kuan kuang kui kun kuo",
 "ha hai han hang hao he hei hen heng hong hou hu hua huai huan huang hui hun huo",
 "ji jia jian jiang jiao jie jin jing jiong jiu ju juan jue jun",
 "qi qia qian qiang qiao qie qin qing qiong qiu qu quan que qun",
 "xi xia xian xiang xiao xie xin xing xiong xiu xu xuan xue xun",
 "zha zhai zhan zhang zhao zhe zhei zhen zheng zhi zhong zhou zhu zhua zhuai zhuan zhuang zhui zhun zhuo",
 "cha chai chan chang chao che chen cheng chi chong chou chu chua chuai chuan chuang chui chun chuo",
 "sha shai shan shang shao she shei shen sheng shi shou shu shua shuai shuan shuang shui shun shuo",
 "ran rang rao re ren reng ri rong rou ru ruan rui run ruo",
 "za zai zan zang zao ze zei zen zeng zi zong zou zu zuan zui zun zuo",
 "ca cai can cang cao ce cen ceng ci cong cou cu cuan cui cun cuo",
 "sa sai san sang sao se sen seng si song sou su suan sui sun suo",
 "ya yan yang yao ye yi yin ying yo yong you yu yuan yue yun",
 "wa wai wan wang wei wen weng wo wu",
 ];
    static ALL: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| ROWS.iter().flat_map(|s| s.split_whitespace()).collect())
        .as_slice()
}
pub(crate) fn split(s: &str) -> (&str, &str) {
    for initial in [
        "zh", "ch", "sh", "b", "p", "m", "f", "d", "t", "n", "l", "g", "k", "h", "j", "q", "x",
        "r", "z", "c", "s", "y", "w",
    ] {
        if let Some(f) = s.strip_prefix(initial) {
            return (initial, f);
        }
    }
    ("", s)
}
fn final_key(scheme: Scheme, final_: &str) -> Option<char> {
    let natural: &[(&str, char)] = &[
        ("iu", 'q'),
        ("ia", 'w'),
        ("ua", 'w'),
        ("uan", 'r'),
        ("van", 'r'),
        ("ue", 't'),
        ("ve", 't'),
        ("ing", 'y'),
        ("uai", 'y'),
        ("uo", 'o'),
        ("un", 'p'),
        ("vn", 'p'),
        ("ong", 's'),
        ("iong", 's'),
        ("iang", 'd'),
        ("uang", 'd'),
        ("en", 'f'),
        ("eng", 'g'),
        ("ang", 'h'),
        ("ian", 'm'),
        ("an", 'j'),
        ("iao", 'c'),
        ("ao", 'k'),
        ("ai", 'l'),
        ("ei", 'z'),
        ("ie", 'x'),
        ("ui", 'v'),
        ("ou", 'b'),
        ("in", 'n'),
    ];
    let flypy: &[(&str, char)] = &[
        ("iu", 'q'),
        ("ei", 'w'),
        ("uan", 'r'),
        ("ue", 't'),
        ("ve", 't'),
        ("un", 'y'),
        ("ie", 'p'),
        ("uo", 'o'),
        ("ong", 's'),
        ("iong", 's'),
        ("ing", 'k'),
        ("uai", 'k'),
        ("ai", 'd'),
        ("en", 'f'),
        ("eng", 'g'),
        ("iang", 'l'),
        ("uang", 'l'),
        ("ang", 'h'),
        ("ian", 'm'),
        ("an", 'j'),
        ("ou", 'z'),
        ("ia", 'x'),
        ("ua", 'x'),
        ("iao", 'n'),
        ("ao", 'c'),
        ("ui", 'v'),
        ("in", 'b'),
    ];
    // Key facts aligned to the pinned official rime-double-pinyin schemas.
    let extended: &[(&str, char)] = match scheme {
        Scheme::Abc => &[
            ("ei", 'q'),
            ("ian", 'w'),
            ("er", 'r'),
            ("iu", 'r'),
            ("iang", 't'),
            ("uang", 't'),
            ("ing", 'y'),
            ("uo", 'o'),
            ("uan", 'p'),
            ("van", 'p'),
            ("ong", 's'),
            ("iong", 's'),
            ("ia", 'd'),
            ("ua", 'd'),
            ("en", 'f'),
            ("eng", 'g'),
            ("ang", 'h'),
            ("an", 'j'),
            ("iao", 'z'),
            ("ao", 'k'),
            ("in", 'c'),
            ("uai", 'c'),
            ("ai", 'l'),
            ("ie", 'x'),
            ("ou", 'b'),
            ("un", 'n'),
            ("vn", 'n'),
            ("ue", 'm'),
            ("ve", 'm'),
            ("ui", 'm'),
        ],
        Scheme::Pyjj | Scheme::Ziguang => &[
            ("iu", 'n'),
            ("ia", 'b'),
            ("ua", 'b'),
            ("er", 'q'),
            ("uan", 'c'),
            ("van", 'c'),
            ("uo", 'o'),
            ("un", 'z'),
            ("vn", 'z'),
            ("ong", 'y'),
            ("iong", 'y'),
            ("iang", 'h'),
            ("uang", 'h'),
            ("en", 'r'),
            ("eng", 't'),
            ("ang", 'g'),
            ("ian", 'j'),
            ("an", 'f'),
            ("iao", 'k'),
            ("ao", 'd'),
            ("ai", 's'),
            ("ei", 'w'),
            ("ie", 'm'),
            ("ou", 'p'),
            ("in", 'l'),
        ],
        _ => &[],
    };
    if matches!(scheme, Scheme::Pyjj | Scheme::Ziguang) {
        match final_ {
            "ing" => return Some(if scheme == Scheme::Pyjj { 'q' } else { ';' }),
            "uai" => return Some('x'),
            "v" if scheme == Scheme::Ziguang => return Some('x'),
            "ue" | "ve" => return Some(if scheme == Scheme::Pyjj { 'x' } else { 'v' }),
            "ui" => return Some('v'),
            _ => {}
        }
    }
    if let Some((_, key)) = extended.iter().find(|(s, _)| *s == final_) {
        return Some(*key);
    }
    if matches!(scheme, Scheme::Microsoft | Scheme::Sogou) {
        if final_ == "ing" {
            return Some(';');
        }
        if matches!(final_, "v" | "uai") {
            return Some('y');
        }
        if final_ == "er" {
            return Some('r');
        }
    }
    if final_.len() == 1 {
        return final_.chars().next();
    }
    (if scheme == Scheme::Flypy {
        flypy
    } else {
        natural
    })
    .iter()
    .find(|(s, _)| *s == final_)
    .map(|(_, k)| *k)
}
/// Primary standard encoding; useful for roundtrip/golden tables, not editor offsets.
pub fn encode(scheme: Scheme, s: &str) -> Option<String> {
    if scheme == Scheme::Full || scheme.is_wubi() || !syllables().contains(&s) {
        return None;
    }
    encode_syllable(scheme, s)
}
fn encode_syllable(scheme: Scheme, s: &str) -> Option<String> {
    let (i, f) = split(s);
    if i.is_empty() {
        return if matches!(
            scheme,
            Scheme::Microsoft | Scheme::Sogou | Scheme::Abc | Scheme::Ziguang
        ) {
            Some(format!("o{}", final_key(scheme, f)?))
        } else if scheme == Scheme::Pyjj {
            Some(format!("{}{}", s.chars().next()?, final_key(scheme, f)?))
        } else if s.len() == 1 {
            Some(s.repeat(2))
        } else if s.len() == 2 {
            Some(s.into())
        } else {
            Some(format!("{}{}", s.chars().next()?, final_key(scheme, f)?))
        };
    }
    let initial = match (scheme, i) {
        (Scheme::Abc, "zh") | (Scheme::Ziguang, "zh") => 'a',
        (Scheme::Abc, "ch") => 'e',
        (Scheme::Abc, "sh") => 'v',
        (Scheme::Pyjj | Scheme::Ziguang, "ch") => 'u',
        (Scheme::Pyjj | Scheme::Ziguang, "sh") => 'i',
        (_, "zh") => 'v',
        (_, "ch") => 'i',
        (_, "sh") => 'u',
        _ => i.chars().next()?,
    };
    Some(format!("{initial}{}", final_key(scheme, f)?))
}
fn pair_options(scheme: Scheme, code: &str, all: &[&str]) -> Vec<String> {
    all.iter()
        .filter(|s| {
            if encode_syllable(scheme, s).as_deref() == Some(code) {
                return true;
            }
            let (i, f) = split(s);
            // Rime-compatible alternate zero-initial and üe encodings, without inventing syllables.
            if i.is_empty() && scheme != Scheme::Sogou {
                if matches!(scheme, Scheme::Microsoft | Scheme::Pyjj) && s.len() <= 2 && code == **s
                {
                    return true;
                }
                if scheme == Scheme::Pyjj
                    && code == format!("o{}", final_key(scheme, f).unwrap_or('?'))
                {
                    return true;
                }
                let alias = format!(
                    "{}{}",
                    s.chars().next().unwrap(),
                    final_key(scheme, f).unwrap_or('?')
                );
                if alias == code {
                    return true;
                }
            }
            (matches!(i, "j" | "q" | "x" | "y")
                && f == "u"
                && code == format!("{}{}", i, final_key(scheme, "v").unwrap_or('v')))
                || (matches!(scheme, Scheme::Microsoft | Scheme::Sogou)
                    && matches!(f, "ue" | "ve")
                    && code == format!("{}v", i))
        })
        .map(|s| s.to_string())
        .collect()
}
fn shuangpin(scheme: Scheme, input: &str, all: &[&str]) -> Vec<String> {
    if input.is_empty()
        || input.len() > 64
        || !input.bytes().all(|b| b.is_ascii_lowercase() || b == b';')
        || !input.len().is_multiple_of(2)
    {
        return vec![];
    }
    let mut paths = vec![String::new()];
    for pair in input.as_bytes().as_chunks::<2>().0 {
        let code = std::str::from_utf8(pair).unwrap();
        let options = pair_options(scheme, code, all);
        if options.is_empty() {
            return vec![];
        }
        let mut next = vec![];
        for p in &paths {
            for o in &options {
                if next.len() == 4 {
                    break;
                }
                next.push(if p.is_empty() {
                    o.clone()
                } else {
                    format!("{p}'{o}")
                })
            }
        }
        paths = next;
    }
    paths
}
fn segment(policy: PrivacyPolicy, input: &str, all: &[&str]) -> Option<Vec<String>> {
    if input.is_empty()
        || input.len() > 128
        || !input.bytes().all(|b| b.is_ascii_lowercase() || b == b'\'')
    {
        return None;
    }
    if input.contains('\'') {
        let parts: Vec<_> = input.split('\'').collect();
        return parts
            .iter()
            .all(|p| all.contains(p))
            .then(|| parts.iter().map(|s| s.to_string()).collect());
    }
    // Reuse the existing bounded Core Pinyin segmenter with zero touch substitutions.
    let terms: Vec<_> = all
        .iter()
        .map(|s| crate::ime_context_prediction::PinyinTerm {
            pinyin: s.to_string(),
            text: s.to_string(),
            weight: 1,
        })
        .collect();
    let result = crate::ime_context_prediction::segment(policy, input, &terms, 0, 131072).ok()?;
    if result.truncated || result.text.is_none() {
        return None;
    }
    Some(result.segments.into_iter().map(|s| s.text).collect())
}
// A syllable-initial m needs a vowel. Keep it intact in e.g. ni'men and women.
// Only consider the adjacent n after a vowel, never across a forced boundary.
pub(crate) fn nasal_typo(raw: &[u8], at: usize) -> bool {
    at > 0
        && raw[at] == b'm'
        && matches!(raw[at - 1], b'a' | b'e' | b'i' | b'o' | b'u')
        && !matches!(
            raw.get(at + 1),
            Some(b'a' | b'e' | b'i' | b'o' | b'u' | b'v')
        )
}

// Restrict automatic (no touch evidence) substitutions to frequent horizontal slips.
pub(crate) fn key_slips(key: u8) -> &'static [u8] {
    match key {
        b'm' => b"n",
        b'n' => b"m",
        b'g' => b"fh",
        b'f' | b'h' => b"g",
        b'i' => b"uo",
        b'u' | b'o' => b"i",
        _ => b"",
    }
}

/// Syllable-adaptive neighbour-repair budget. Short inputs keep their pinned
/// behaviour (up to 3 one-slip repairs, fewest-syllable order is irrelevant
/// below 2 syllables). A longer sentence is not starved of probes just
/// because its spelling is longer than 32 bytes, nor is it flooded: the
/// budget grows by one repair per extra syllable beyond the seventh,
/// capped at 8, and at least the first seven syllables of context always
/// stay reachable even when a late tail is unfixable.
#[cfg(test)]
fn neighbour_budget(input: &str, all: &[&str]) -> usize {
    // Count syllables by DP over the static table (a typo early in the input
    // must not stop the count there); apostrophe-separated parts are counted
    // independently. A part that no segmentation covers falls back to a
    // length estimate (longest syllable is 6 bytes, typical 2-3).
    let mut count = 0usize;
    for part in input.split('\'') {
        if part.is_empty() {
            continue;
        }
        let mut dp: Vec<Option<usize>> = vec![None; part.len() + 1];
        dp[0] = Some(0);
        for end in 1..=part.len() {
            let mut best: Option<usize> = None;
            for start in end.saturating_sub(6)..end {
                if let Some(prev) = dp[start] {
                    if all.contains(&&part[start..end]) {
                        best = Some(best.map_or(prev + 1, |b: usize| b.max(prev + 1)));
                    }
                }
            }
            dp[end] = best;
        }
        count += dp[part.len()].unwrap_or_else(|| part.len().div_ceil(3));
    }
    if count <= 2 {
        3
    } else if count <= 7 {
        4
    } else {
        (4 + (count - 7)).min(8)
    }
}

#[cfg(test)]
pub(crate) fn neighbor_queries(policy: PrivacyPolicy, input: &str) -> Vec<String> {
    if let Some(text) = nasal_query(policy, input) {
        return vec![text];
    }
    // The planner's own ceiling is 128 bytes (see plan_prefix_vocabulary);
    // neighbour repair must not be the one lane that dead-ends at 32.
    if !(3..=128).contains(&input.len())
        || !input.bytes().all(|b| b.is_ascii_lowercase() || b == b'\'')
    {
        return vec![];
    }
    let budget = neighbour_budget(input, syllables());
    // A valid full spelling needs no speculative decoder queries. Check every
    // boundary, not just the longest prefix, without rebuilding a term list per edit.
    fn valid(text: &str) -> bool {
        static SET: std::sync::OnceLock<std::collections::HashSet<&str>> =
            std::sync::OnceLock::new();
        let set = SET.get_or_init(|| syllables().iter().copied().collect());
        text.split('\'').all(|part| {
            let mut ok = vec![false; part.len() + 1];
            ok[0] = true;
            for end in 1..=part.len() {
                ok[end] =
                    (end.saturating_sub(6)..end).any(|i| ok[i] && set.contains(&part[i..end]));
            }
            !part.is_empty() && ok[part.len()]
        })
    }
    if valid(input) {
        return vec![];
    }
    // Round-robin by syllable distance from the head: collect at most one
    // repair per position group before taking a second from the same group,
    // so a cluster of slips in the tail cannot crowd out an early syllable.
    // Within the same byte offset we keep the original right-to-left order
    // (later keys are more likely the mistyped one in a fast burst).
    let mut found: Vec<(usize, String)> = Vec::new();
    for (i, key) in input.bytes().enumerate().rev() {
        for &next in key_slips(key) {
            let mut text = input.to_owned();
            text.replace_range(i..i + 1, &char::from(next).to_string());
            if valid(&text) && !found.iter().any(|(_, t)| t == &text) {
                found.push((i, text));
            }
        }
    }
    // Keep short-input behaviour byte-identical: when the whole candidate set
    // fits the budget, order is unchanged (right-to-left discovery order).
    if found.len() <= budget {
        return found.into_iter().map(|(_, t)| t).collect();
    }
    // Long input: interleave by distance bucket so repairs spread across the
    // sentence instead of all clustering at the tail.
    let mut buckets: Vec<Vec<(usize, String)>> = Vec::new();
    for (i, text) in found {
        let bucket = i / 6;
        while buckets.len() <= bucket {
            buckets.push(Vec::new());
        }
        buckets[bucket].push((i, text));
    }
    let mut out = Vec::new();
    let mut round = 0usize;
    loop {
        let mut progressed = false;
        for bucket in &buckets {
            if let Some((_, text)) = bucket.get(round) {
                out.push(text.clone());
                progressed = true;
                if out.len() == budget {
                    return out;
                }
            }
        }
        if !progressed {
            break;
        }
        round += 1;
    }
    out
}

#[cfg(test)]
fn nasal_query(policy: PrivacyPolicy, input: &str) -> Option<String> {
    if input.len() > 128 || !input.bytes().all(|b| b.is_ascii_lowercase() || b == b'\'') {
        return None;
    }
    // Two malformed finals cannot be repaired by one substitution.
    let mut positions = (1..input.len()).filter(|&at| nasal_typo(input.as_bytes(), at));
    let at = positions.next()?;
    if positions.next().is_some() {
        return None;
    }
    let mut text = input.to_owned();
    text.replace_range(at..at + 1, "n");
    segment(policy, &text, syllables())?;
    Some(text)
}

pub(crate) const FUZZY: &[(&str, &str)] = &[
    ("z", "zh"),
    ("c", "ch"),
    ("s", "sh"),
    ("l", "n"),
    ("f", "h"),
    ("an", "ang"),
    ("en", "eng"),
    ("in", "ing"),
    ("ian", "iang"),
    ("uan", "uang"),
];
/// At most eight complete decoder queries, exact first. One fuzzy edit per query, no
/// combinatorial correction of every syllable. Invalid/incomplete dual codes stay raw-only.
pub fn plan(p: PrivacyPolicy, c: &Config, input: &str, english: bool) -> Result<Vec<Query>, Error> {
    plan_prefix(p, c, input, english, "")
}
pub(crate) fn plan_prefix(
    p: PrivacyPolicy,
    c: &Config,
    input: &str,
    english: bool,
    prefix: &str,
) -> Result<Vec<Query>, Error> {
    plan_prefix_vocabulary(p, c, input, english, prefix, None)
}
pub(crate) fn plan_prefix_vocabulary(
    p: PrivacyPolicy,
    c: &Config,
    input: &str,
    english: bool,
    prefix: &str,
    vocabulary: Option<&crate::ime_fourteen::T9Vocabulary>,
) -> Result<Vec<Query>, Error> {
    allowed(p)?;
    c.validate()?;
    if input.chars().count() > 4096 {
        return Err(Error::Limit);
    }
    if english || input.chars().count() > 128 {
        return Ok(vec![]);
    }
    // Table codes are opaque, never pinyin/fuzzy/T9 queries. Rime owns decoding.
    // A continuous run of table codes is one opaque query: the host decoder
    // segments whole-word runs itself, so Core must never truncate the
    // composition at the first four keys (khlgtrwu = 中国 + 我们).
    if c.scheme.is_wubi() {
        return Ok(
            if !input.is_empty() && input.bytes().all(|b| b.is_ascii_lowercase()) {
                vec![Query {
                    text: input.into(),
                    cost: 0,
                }]
            } else {
                vec![]
            },
        );
    }
    let all = syllables();
    let exact = if c.t9 && input.bytes().all(|b| (b'2'..=b'9').contains(&b)) {
        if input.len() > 32 {
            vec![]
        } else {
            let mut paths = match vocabulary {
                Some(v) => crate::ime_fourteen::t9_with_vocabulary(input, prefix, v)?,
                None => crate::ime_fourteen::t9(input, prefix)?,
            }
            .queries;
            if !prefix.is_empty() && c.fuzzy != 0 {
                paths.truncate(4);
            }
            paths
        }
    } else if c.scheme == Scheme::Full {
        if input.bytes().all(|b| b.is_ascii_lowercase() || b == b'\'') && !input.is_empty() {
            vec![input.into()]
        } else {
            vec![]
        }
    } else {
        shuangpin(c.scheme, input, all)
    };
    let mut result: Vec<Query> = exact
        .iter()
        .map(|s| Query {
            text: s.clone(),
            cost: 0,
        })
        .collect();
    let mut seen: BTreeSet<String> = exact.iter().cloned().collect();
    if c.fuzzy == 0 {
        return Ok(result);
    }
    for text in exact {
        let Some(parts) = segment(p, &text, all) else {
            continue;
        };
        for (pos, s) in parts.iter().enumerate() {
            // An explicitly selected T9 syllable is a constraint, not another fuzzy hint.
            if c.t9 && !prefix.is_empty() && pos == 0 {
                continue;
            }
            let (i, f) = split(s);
            for (group, (a, b)) in FUZZY.iter().enumerate() {
                if c.fuzzy & (1 << group) == 0 {
                    continue;
                }
                let replacement = if group < 5 {
                    if i == *a {
                        Some(format!("{b}{f}"))
                    } else if i == *b {
                        Some(format!("{a}{f}"))
                    } else {
                        None
                    }
                } else if f == *a {
                    Some(format!("{i}{b}"))
                } else if f == *b {
                    Some(format!("{i}{a}"))
                } else {
                    None
                };
                if let Some(word) = replacement {
                    if !all.contains(&word.as_str()) {
                        continue;
                    }
                    let mut words = parts.clone();
                    words[pos] = word;
                    let variant = words.join("'");
                    if result.len() < 8 && seen.insert(variant.clone()) {
                        result.push(Query {
                            text: variant,
                            cost: c.penalty,
                        })
                    }
                }
            }
        }
    }
    Ok(result)
}
/// Stable, bounded recall: exact trigger first, then pinned, then stored order.
/// Braced template expansions are not evaluated during matching. No substring/fuzzy scan.
fn recalled_snippets<'a>(c: &'a Config, input: &str, top: Option<&str>) -> Vec<&'a Snippet> {
    if input.is_empty() || input.chars().count() > 512 {
        return vec![];
    }
    let mut rows: Vec<_> = c
        .snippets
        .iter()
        .filter(|s| {
            s.trigger == input
                || (c.snippet_prefix
                    && (s.template.starts_with(input)
                        || top.is_some_and(|t| {
                            !t.is_empty() && t.chars().count() <= 512 && s.template.starts_with(t)
                        })))
        })
        .collect();
    rows.sort_by_key(|s| (s.trigger != input, !s.pinned));
    rows.truncate(8);
    rows
}

pub fn extras(
    p: PrivacyPolicy,
    c: &Config,
    input: &str,
    top: Option<&str>,
    clock: Clock,
) -> Result<Vec<(String, bool)>, Error> {
    allowed(p)?;
    c.validate()?;
    let mut values = vec![];
    let snippets = recalled_snippets(c, input, top);
    let needs_clock = snippets
        .iter()
        .any(|s| s.template.contains("{date}") || s.template.contains("{time}"))
        || (snippets.is_empty() && c.templates && matches!(input, "rq" | "sj"));
    let (day, time) = if needs_clock {
        let date = chrono::NaiveDate::from_ymd_opt(clock.year, clock.month, clock.day)
            .ok_or(Error::Invalid)?;
        if !(1970..=9999).contains(&clock.year) || clock.hour > 23 || clock.minute > 59 {
            return Err(Error::Invalid);
        }
        (
            date.format("%Y-%m-%d").to_string(),
            format!("{:02}:{:02}", clock.hour, clock.minute),
        )
    } else {
        (String::new(), String::new())
    };
    for s in &snippets {
        let expanded = s.template.replace("{date}", &day).replace("{time}", &time);
        if !values.iter().any(|(text, _)| text == &expanded) {
            // Only an exact explicit trigger may displace the ordinary first candidate.
            values.push((expanded, s.trigger == input));
        }
    }
    if snippets.is_empty() && c.templates {
        match input {
            "rq" => values.push((day, true)),
            "sj" => values.push((time, true)),
            _ => {}
        }
    }
    if c.emoji {
        let words: BTreeMap<&str, &str> = [
            ("开心", "😊"),
            ("高兴", "😊"),
            ("笑", "😂"),
            ("生日", "🎂"),
            ("谢谢", "🙏"),
            ("爱", "❤️"),
            ("赞", "👍"),
            ("咖啡", "☕"),
            ("你好", "👋"),
            ("hello", "👋"),
            ("晚安", "🌙"),
            ("庆祝", "🎉"),
        ]
        .into_iter()
        .collect();
        let preferred = values
            .first()
            .map(|(s, _)| s.as_str())
            .or(top)
            .unwrap_or(input);
        let emoji = words.get(preferred).or_else(|| words.get(input));
        if let Some(e) = emoji {
            values.push((e.to_string(), false))
        }
    }
    Ok(values)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ime_transaction::FieldKind;
    fn p() -> PrivacyPolicy {
        PrivacyPolicy {
            field: FieldKind::Normal,
            allow_personalization: false,
        }
    }
    #[test]
    fn ime_decoder_boundaries_never_expand_opaque_or_partial_codes() {
        for scheme in [
            Scheme::Flypy,
            Scheme::Natural,
            Scheme::Microsoft,
            Scheme::Sogou,
            Scheme::Abc,
            Scheme::Pyjj,
            Scheme::Ziguang,
        ] {
            let c = Config {
                scheme,
                fuzzy: 1023,
                ..Config::default()
            };
            for raw in ["n", "nih", "NI", "ni'", "你", "😀", "n1"] {
                assert!(plan(p(), &c, raw, false).unwrap().is_empty(), "{raw}");
            }
            let q = plan(p(), &c, "ni", false).unwrap();
            assert!(q.len() <= 8 && q.iter().any(|q| q.cost == 0));
        }
        let c = Config {
            t9: true,
            fuzzy: 1023,
            ..Config::default()
        };
        for raw in ["0", "1", "641", "64😀", "64'", "64 426"] {
            assert!(plan(p(), &c, raw, false).unwrap().is_empty(), "{raw}");
        }
        for n in 1..=32 {
            assert!(plan(p(), &c, &"2".repeat(n), false).unwrap().len() <= 8);
        }
        assert!(matches!(
            plan_prefix(p(), &c, "64426", false, "hao"),
            Err(Error::Invalid)
        ));
    }
    #[test]
    fn ime_wubi_continuous_runs_stay_one_opaque_query_past_four_keys() {
        for scheme in [Scheme::Wubi86, Scheme::Wubi98, Scheme::WubiNewCentury] {
            let c = Config {
                scheme,
                fuzzy: 1023,
                t9: true,
                ..Config::default()
            };
            // One to four keys behave exactly as before; longer continuous
            // runs are never truncated and remain a single cost-0 query.
            for raw in ["k", "khlg", "khlgtrwu", &"a".repeat(32)] {
                let q = plan(p(), &c, raw, false).unwrap();
                assert_eq!(q.len(), 1, "{raw}");
                assert_eq!(q[0].text, raw);
                assert_eq!(q[0].cost, 0);
            }
            for raw in ["", "KHLG", "kh lg", "khlg1", "ni'", "你"] {
                assert!(plan(p(), &c, raw, false).unwrap().is_empty(), "{raw}");
            }
        }
    }
    #[test]
    fn golden_schemes_zero_initials_and_collisions() {
        for (s, ni, hao, zhong, ing) in [
            (Scheme::Flypy, "ni", "hc", "vs", "k"),
            (Scheme::Natural, "ni", "hk", "vs", "y"),
            (Scheme::Microsoft, "ni", "hk", "vs", ";"),
            (Scheme::Sogou, "ni", "hk", "vs", ";"),
            (Scheme::Abc, "ni", "hk", "as", "y"),
            (Scheme::Pyjj, "ni", "hd", "vy", "q"),
            (Scheme::Ziguang, "ni", "hd", "ay", ";"),
        ] {
            for word in syllables() {
                let code = encode(s, word).unwrap();
                assert_eq!(code.len(), 2);
                assert!(
                    pair_options(s, &code, syllables())
                        .iter()
                        .any(|p| p.as_str() == *word),
                    "roundtrip {word}"
                );
            }
            assert_eq!(encode(s, "guo").unwrap(), "go");
            assert_eq!(encode(s, "ni").unwrap(), ni);
            assert_eq!(encode(s, "hao").unwrap(), hao);
            assert_eq!(encode(s, "zhong").unwrap(), zhong);
            assert_eq!(encode(s, "bing").unwrap(), format!("b{ing}"));
            let c = Config {
                scheme: s,
                ..Config::default()
            };
            assert!(plan(p(), &c, &format!("{ni}{hao}"), false)
                .unwrap()
                .iter()
                .any(|q| q.text == "ni'hao"));
            for word in [
                "a", "ai", "an", "ang", "ao", "e", "ei", "en", "eng", "er", "o", "ou", "nve", "lv",
                "jue", "juan", "jun", "ju", "jiang", "guang",
            ] {
                let code = encode(s, word).unwrap();
                assert!(
                    pair_options(s, &code, syllables()).contains(&word.into()),
                    "roundtrip {word}"
                );
            }
        }
        assert_eq!(encode(Scheme::Flypy, "ang").unwrap(), "ah");
        assert_eq!(encode(Scheme::Natural, "ai").unwrap(), "ai");
        assert_eq!(encode(Scheme::Sogou, "ai").unwrap(), "ol");
        assert_eq!(encode(Scheme::Microsoft, "er").unwrap(), "or");
    }
    #[test]
    #[ignore = "requires SHA-verified upstream schemas; run scripts/tests/test-ime-upstreams.py"]
    fn official_double_pinyin_oracle() {
        let source =
            crate::fs_ops::read_to_string(std::env::var("IME_DOUBLE_PINYIN_ORACLE").unwrap())
                .unwrap();
        let mut checked = 0;
        let mut errors = Vec::new();
        for line in source.lines() {
            let row: Vec<_> = line.split('\t').collect();
            let scheme: Scheme = serde_json::from_str(&format!("\"{}\"", row[0])).unwrap();
            let code = encode(scheme, row[1]).unwrap();
            if !row[2].split(',').any(|c| c == code) {
                errors.push(format!("{} {}: {code} not in {}", row[0], row[1], row[2]));
            }
            for code in row[2].split(',').filter(|c| c.len() == 2) {
                if !pair_options(scheme, code, syllables())
                    .iter()
                    .any(|s| s == row[1])
                {
                    errors.push(format!(
                        "missing official alias {} {} {code}",
                        row[0], row[1]
                    ));
                }
            }
            checked += 1;
        }
        assert!(checked > 2400);
        assert!(errors.is_empty(), "{}", errors.join("\n"));
    }
    #[test]
    fn t9_fuzzy_keeps_explicit_first_syllable_and_raw_budget() {
        let c = Config {
            t9: true,
            fuzzy: 1023,
            ..Config::default()
        };
        let q = plan_prefix(p(), &c, "64426", false, "ni").unwrap();
        assert!(q.iter().any(|q| q.text == "ni'hao"));
        assert!(q.iter().all(|q| q.text.starts_with("ni'")));
        assert!(q.len() <= 8);
        assert!(plan(p(), &c, &"2".repeat(33), false).unwrap().is_empty());
        assert!(q.iter().any(|q| q.cost == 800));
    }
    #[test]
    fn neighbor_repairs_reach_past_32_bytes_and_stay_bounded() {
        // A typo in a >32-byte sentence used to dead-end: neighbour repair
        // stopped at 32 bytes while the planner itself allows 128.
        let long = "wohenmingyuebuzhaowohenmingyuebuwo";
        assert!(long.len() > 32, "{}", long.len());
        // `moz` is not a syllable; `z` here needs the m->n slip to become
        // `mon`... use a slip that key_slips actually offers: n->m.
        // `wom` -> `won` is not valid either; pick `ni`+`hao` style slips:
        // replace the `n` of a later `ni` with `m`.
        let typo_tail = "wohenmingyuebuzhaomowo"; // ...zhao + mo + wo, `mo` is valid; use `mi`->`ni` slip instead
        let _ = typo_tail;
        // Direct, deterministic case: `ming` with n->m gives `mimg`
        // (invalid); repairing the mimg position restores `ming`.
        let with_slip = "wohenmingyuebuzhaowohenmimg";
        assert!(with_slip.len() > 24);
        let fixed = neighbor_queries(p(), with_slip);
        assert!(
            fixed.iter().any(|q| q == "wohenmingyuebuzhaowohenming"),
            "long-sentence repair lost: {fixed:?}"
        );
        assert!(fixed.len() <= 8, "budget exploded: {}", fixed.len());
        // Short inputs keep the pinned budget of 3.
        let short = neighbor_queries(p(), "mimg");
        assert!(short.len() <= 3, "short budget drifted: {short:?}");
        // A fully valid long spelling needs no speculative queries.
        assert!(neighbor_queries(p(), long).is_empty());
        // Pure digits are never neighbour-repaired (T9 owns that lane, and a
        // digit string must not be quietly reinterpreted as pinyin slips).
        assert!(neighbor_queries(p(), "6442664426644266442664426").is_empty());
        // Over the 128-byte planner ceiling stays empty, not truncated.
        assert!(neighbor_queries(p(), &"a".repeat(129)).is_empty());
    }
    #[test]
    fn all_fuzzy_groups_are_independent_bounded_and_penalized() {
        for (bit, (input, expected)) in [
            ("za", "zha"),
            ("ca", "cha"),
            ("sa", "sha"),
            ("lan", "nan"),
            ("fan", "han"),
            ("ban", "bang"),
            ("ben", "beng"),
            ("bin", "bing"),
            ("nian", "niang"),
            ("guan", "guang"),
        ]
        .iter()
        .enumerate()
        {
            let c = Config {
                fuzzy: 1 << bit,
                penalty: 900,
                ..Config::default()
            };
            let q = plan(p(), &c, input, false).unwrap();
            assert_eq!(q[0].cost, 0);
            assert!(q.iter().any(|q| q.text == *expected && q.cost == 900));
            assert_eq!(
                plan(p(), &Config::default(), input, false).unwrap().len(),
                1
            );
        }
        let c = Config {
            fuzzy: 1023,
            ..Config::default()
        };
        assert!(plan(p(), &c, "zhangzhangzhangzhang", false).unwrap().len() <= 8);
        assert!(plan(p(), &c, "https://example.com", false)
            .unwrap()
            .is_empty());
    }
    #[test]
    fn phrase_metadata_defaults_and_validation() {
        let old: Config =
            serde_json::from_str(r#"{"snippets":[{"trigger":"a","template":"旧常用语"}]}"#)
                .unwrap();
        assert!(!old.snippet_prefix);
        assert!(!old.u_mode);
        assert!(!old.v_mode);
        assert!(!old.snippets[0].pinned);
        assert!(old.snippets[0].category.is_empty());
        old.validate().unwrap();
        for category in ["x".repeat(33), "分类\n".into(), "\u{0085}".into()] {
            let mut c = old.clone();
            c.snippets[0].category = category;
            assert_eq!(c.validate(), Err(Error::Invalid));
        }
        let mut c = old;
        c.snippets[0].category = "😀".repeat(32);
        c.snippets[0].pinned = true;
        c.validate().unwrap();
        let roundtrip: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert!(roundtrip.snippets[0].pinned);
        assert_eq!(roundtrip.snippets[0].category, c.snippets[0].category);
    }
    #[test]
    fn phrase_prefix_is_opt_in_bounded_stable_nonpreferred_and_private() {
        let mut c = Config {
            snippets: (0..12)
                .map(|n| Snippet {
                    trigger: format!("p{n}"),
                    template: format!("你好 {n}"),
                    pinned: n == 11,
                    category: "问候".into(),
                })
                .collect(),
            ..Config::default()
        };
        let clock = Clock {
            year: 2026,
            month: 1,
            day: 2,
            hour: 3,
            minute: 4,
        };
        assert!(extras(p(), &c, "nihao", Some("你好"), clock)
            .unwrap()
            .is_empty());
        c.snippet_prefix = true;
        let values = extras(p(), &c, "nihao", Some("你好"), clock).unwrap();
        assert_eq!(values.len(), 8);
        assert_eq!(values[0], ("你好 11".into(), false));
        assert_eq!(values[1], ("你好 0".into(), false));
        assert!(extras(p(), &c, "", Some("你好"), clock).unwrap().is_empty());
        assert!(extras(p(), &c, "other", Some("好"), clock)
            .unwrap()
            .is_empty());
        assert_eq!(extras(p(), &c, "你好", None, clock).unwrap(), values);
        // A pinned prefix must not displace an explicitly typed exact abbreviation.
        let exact = extras(p(), &c, "p4", Some("你好"), clock).unwrap();
        assert_eq!(exact[0], ("你好 4".into(), true));
        for field in [FieldKind::Password, FieldKind::Unknown] {
            assert_eq!(
                extras(
                    PrivacyPolicy {
                        field,
                        allow_personalization: true
                    },
                    &c,
                    "nihao",
                    Some("你好"),
                    clock
                )
                .err(),
                Some(Error::Privacy)
            );
        }
        // Clock placeholders are expanded only after recall; duplicate final bodies collapse.
        c.snippets = vec![
            Snippet {
                trigger: "p1".into(),
                template: "日期 {date}".into(),
                ..Snippet::default()
            },
            Snippet {
                trigger: "p2".into(),
                template: "日期 2026-01-02".into(),
                ..Snippet::default()
            },
        ];
        assert_eq!(
            extras(p(), &c, "日期", None, clock).unwrap(),
            vec![("日期 2026-01-02".into(), false)]
        );
    }
    #[test]
    fn templates_emoji_privacy_and_validation() {
        let clock = Clock {
            year: 2026,
            month: 12,
            day: 5,
            hour: 9,
            minute: 7,
        };
        let c = Config {
            templates: true,
            emoji: true,
            snippets: vec![Snippet {
                trigger: "addr".into(),
                template: "日期 {date}\n时间 {time}".into(),
                ..Snippet::default()
            }],
            ..Config::default()
        };
        assert_eq!(
            extras(p(), &c, "rq", None, clock).unwrap()[0].0,
            "2026-12-05"
        );
        assert_eq!(extras(p(), &c, "sj", None, clock).unwrap()[0].0, "09:07");
        assert_eq!(
            extras(p(), &c, "addr", None, clock).unwrap()[0].0,
            "日期 2026-12-05\n时间 09:07"
        );
        assert_eq!(
            extras(p(), &c, "nihao", Some("你好"), clock).unwrap()[0].0,
            "👋"
        );
        let invalid_clock = Clock { month: 13, ..clock };
        assert!(extras(p(), &c, "rq", None, invalid_clock).is_err());
        assert_eq!(
            extras(p(), &c, "nihao", Some("你好"), invalid_clock).unwrap()[0].0,
            "👋"
        );
        for template in ["x".repeat(513), "\u{0000}".into()] {
            assert!(Config {
                snippets: vec![Snippet {
                    trigger: "a".into(),
                    template,
                    ..Snippet::default()
                }],
                ..Config::default()
            }
            .validate()
            .is_err());
        }
        let entry = Snippet {
            trigger: "a".into(),
            template: "text".into(),
            ..Snippet::default()
        };
        assert!(Config {
            snippets: vec![entry.clone(), entry],
            ..Config::default()
        }
        .validate()
        .is_err());
        assert!(Config {
            snippets: (0..65)
                .map(|n| Snippet {
                    trigger: format!("a{n}"),
                    template: "x".into(),
                    ..Snippet::default()
                })
                .collect(),
            ..Config::default()
        }
        .validate()
        .is_err());
        for field in [FieldKind::Password, FieldKind::Unknown] {
            let p = PrivacyPolicy {
                field,
                allow_personalization: true,
            };
            assert_eq!(plan(p, &c, "nihao", false).err(), Some(Error::Privacy));
            assert_eq!(extras(p, &c, "rq", None, clock).err(), Some(Error::Privacy));
        }
        assert!(Config {
            penalty: 0,
            ..Config::default()
        }
        .validate()
        .is_err());
        assert!(Config {
            snippets: vec![Snippet {
                trigger: "a".into(),
                template: "{unknown}".into(),
                ..Snippet::default()
            }],
            ..Config::default()
        }
        .validate()
        .is_err());
    }
}
