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
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snippet {
    pub trigger: String,
    pub template: String,
}
fn penalty() -> u16 {
    800
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub scheme: Scheme,
    pub t9: bool,
    pub traditional: bool,
    pub clipboard: bool,
    pub translation: bool,
    pub translation_cloud: bool,
    pub handwriting: bool,
    pub fuzzy: u16,
    #[serde(default = "penalty")]
    pub penalty: u16,
    pub emoji: bool,
    pub templates: bool,
    pub snippets: Vec<Snippet>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            scheme: Scheme::Full,
            t9: false,
            traditional: false,
            clipboard: false,
            translation: false,
            translation_cloud: false,
            handwriting: false,
            fuzzy: 0,
            penalty: penalty(),
            emoji: false,
            templates: false,
            snippets: vec![],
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
fn split(s: &str) -> (&str, &str) {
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
    if scheme == Scheme::Full || !syllables().contains(&s) {
        return None;
    }
    encode_syllable(scheme, s)
}
fn encode_syllable(scheme: Scheme, s: &str) -> Option<String> {
    let (i, f) = split(s);
    if i.is_empty() {
        return if matches!(scheme, Scheme::Microsoft | Scheme::Sogou) {
            Some(format!("o{}", final_key(scheme, f)?))
        } else if s.len() == 1 {
            Some(s.repeat(2))
        } else if s.len() == 2 {
            Some(s.into())
        } else {
            Some(format!("{}{}", s.chars().next()?, final_key(scheme, f)?))
        };
    }
    let initial = match i {
        "zh" => 'v',
        "ch" => 'i',
        "sh" => 'u',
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
        || input.len() % 2 != 0
    {
        return vec![];
    }
    let mut paths = vec![String::new()];
    for pair in input.as_bytes().chunks_exact(2) {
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
const FUZZY: &[(&str, &str)] = &[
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
    allowed(p)?;
    c.validate()?;
    if input.chars().count() > 4096 {
        return Err(Error::Limit);
    }
    if english || input.chars().count() > 128 {
        return Ok(vec![]);
    }
    let all = syllables();
    let exact = if c.t9 && input.bytes().all(|b| (b'2'..=b'9').contains(&b)) {
        if input.len() > 32 {
            vec![]
        } else {
            let mut paths = crate::ime_fourteen::t9(input, prefix)?.queries;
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
        shuangpin(c.scheme, input, &all)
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
        let Some(parts) = segment(p, &text, &all) else {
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
    let snippet = c.snippets.iter().find(|s| s.trigger == input);
    let needs_clock = snippet
        .map(|s| s.template.contains("{date}") || s.template.contains("{time}"))
        .unwrap_or(c.templates && matches!(input, "rq" | "sj"));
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
    if let Some(s) = snippet {
        values.push((
            s.template.replace("{date}", &day).replace("{time}", &time),
            true,
        ))
    } else if c.templates {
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
    fn golden_schemes_zero_initials_and_collisions() {
        for (s, ni, hao, zhong, ing) in [
            (Scheme::Flypy, "ni", "hc", "vs", "k"),
            (Scheme::Natural, "ni", "hk", "vs", "y"),
            (Scheme::Microsoft, "ni", "hk", "vs", ";"),
            (Scheme::Sogou, "ni", "hk", "vs", ";"),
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
                    pair_options(s, &code, &syllables()).contains(&word.into()),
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
                    template
                }],
                ..Config::default()
            }
            .validate()
            .is_err());
        }
        let entry = Snippet {
            trigger: "a".into(),
            template: "text".into(),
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
                    template: "x".into()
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
                template: "{unknown}".into()
            }],
            ..Config::default()
        }
        .validate()
        .is_err());
    }
}
