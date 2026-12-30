//! Bounded alternatives at Han/Latin boundaries. No replay data or native
//! candidate text is used to infer spellings.

use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Scope {
    Any,
    Identifier,
    Initialism,
    NameChar,
}

impl Scope {
    pub(super) fn allows(self, prefix: &str, latin_count: u8, last_latin: bool) -> bool {
        match self {
            Self::Any => true,
            Self::Identifier => latin_count == 0 && identifier_after(prefix),
            Self::Initialism => {
                latin_count == 0 && prefix.ends_with(['为', '是', '叫', '用', '称'])
            }
            Self::NameChar => {
                latin_count == 1
                    && last_latin
                    && prefix.is_ascii()
                    && prefix.starts_with(char::is_uppercase)
                    && prefix.ends_with(char::is_lowercase)
            }
        }
    }
}

/// A compact transliteration alphabet, not an entity list. Only use readings
/// attested in the installed lexicon; earlier alternatives win ties.
#[derive(Default)]
pub(super) struct Phonetic(BTreeMap<String, Vec<char>>);

impl Phonetic {
    pub(super) fn add(&mut self, key: &str, ch: char) {
        const LETTERS: &str = "阿安昂奥艾巴贝比宾博布查茨达德登迪多杜敦尔法菲芬弗福盖格戈古哈赫华霍吉加杰金卡凯科克库拉莱里利林灵刘卢鲁伦罗洛马梅米姆莫穆纳尼诺努帕佩皮普奇乔切热日萨塞森沙什斯苏索塔泰特提托瓦韦维沃乌西希夏谢亚伊因尤约泽兹欧朗讷曼本南蒙汉冈兰哥蒂丹瑞雷辛宁费根埃卜玛丽莉娜勒";
        if LETTERS.contains(ch) {
            let choices = self.0.entry(key.to_owned()).or_default();
            if !choices.contains(&ch) {
                choices.push(ch);
                choices.sort_by_key(|&c| LETTERS.find(c).unwrap_or(usize::MAX));
                choices.truncate(2);
            }
        }
    }

    /// Locative + transliteration + original spelling. Require a dictionary
    /// word at the right boundary; bound ambiguous readings to eight paths.
    pub(super) fn locative(
        &self,
        input: &str,
        en: &BTreeMap<String, u8>,
    ) -> Option<(usize, Vec<String>)> {
        let (key, prep) = [("zai", '在'), ("cong", '从'), ("dao", '到'), ("qu", '去')]
            .into_iter()
            .find(|(k, _)| input.starts_with(k))?;
        let mut at = key.len();
        let mut names = vec![prep.to_string()];
        for n in 1..=5 {
            let end = (at + 1..=input.len().min(at + 6))
                .rev()
                .find(|&i| self.0.contains_key(&input[at..i]))?;
            names = names
                .iter()
                .flat_map(|s| {
                    self.0[&input[at..end]]
                        .iter()
                        .map(move |ch| format!("{s}{ch}"))
                })
                .take(8)
                .collect();
            at = end;
            if n >= 3 && (2..=6).contains(&(input.len() - at)) && en.contains_key(&input[at..]) {
                return Some((at, names));
            }
        }
        None
    }

    /// Recognize an initial foreign name only at a grammatical boundary.
    /// Longest reading first, no speculative recursive segmentation.
    pub(super) fn prefix(&self, input: &str) -> Option<(usize, Vec<String>)> {
        let mut at = 0;
        let mut spans = Vec::new();
        for n in 1..=8 {
            let end = (at + 1..=input.len().min(at + 6))
                .rev()
                .find(|&i| self.0.contains_key(&input[at..i]))?;
            spans.push(&self.0[&input[at..end]]);
            at = end;
            if n >= 2 {
                for (key, suffix) in [
                    ("yu", '语'),
                    ("wen", '文'),
                    ("zhou", '州'),
                    ("shi", '市'),
                    ("dao", '岛'),
                    ("zu", '族'),
                    ("de", '的'),
                ] {
                    if input[at..].starts_with(key)
                        && if suffix == '的' {
                            n >= 4 && input.len() > at + 8
                        } else {
                            (1..=3).contains(&input.len().saturating_sub(at + key.len()))
                        }
                    {
                        // One alternate per position (at most nine paths including
                        // the default). A fixed first-N cutoff starves later syllables.
                        let names = (0..=n)
                            .filter(|&i| i == 0 || spans[i - 1].len() > 1)
                            .map(|i| {
                                spans
                                    .iter()
                                    .enumerate()
                                    .map(|(j, chars)| chars[usize::from(j + 1 == i)])
                                    .chain([suffix])
                                    .collect()
                            })
                            .collect();
                        return Some((at + key.len(), names));
                    }
                }
            }
        }
        None
    }
}

/// Productive terminology commonly followed by a Latin symbol, scientific
/// name or code. These are word edges, not templates for a surrounding query.
pub(super) fn term(key: &str) -> Option<&'static str> {
    Some(match key {
        "bianliang" => "变量",
        "canshu" => "参数",
        "hanshu" => "函数",
        "leiming" => "类名",
        "jianming" => "键名",
        "yuming" => "域名",
        "ziduan" => "字段",
        "leixing" => "类型",
        "xinghao" => "型号",
        "banben" => "版本",
        "bianma" => "编码",
        "daihao" => "代号",
        "xueming" => "学名",
        "shuming" => "属名",
        "zhongming" => "种名",
        "zhongjiaci" => "种加词",
        "yazhong" => "亚种",
        "konglong" => "恐龙",
        "yilong" => "翼龙",
        "jiyin" => "基因",
        "danbaizhi" => "蛋白质",
        "kangti" => "抗体",
        "xibao" => "细胞",
        "tiaojiexing" => "调节性",
        "mianyixing" => "免疫性",
        "yangxing" => "阳性",
        "yinxing" => "阴性",
        "buluoge" => "部落格",
        "boke" => "博客",
        "pindao" => "频道",
        "zhuanji" => "专辑",
        "zhuyan" => "主演",
        "shiyan" => "饰演",
        _ => return None,
    })
}

/// A scientific identifier may itself spell valid pinyin. Only admit the
/// alternative behind a lexical cue, never behind an arbitrary Han prefix.
pub(super) fn identifier_after(text: &str) -> bool {
    [
        "类名",
        "键名",
        "域名",
        "学名",
        "属名",
        "种名",
        "种加词",
        "型号",
        "编码",
        "代号",
        "字段",
        "变量",
        "函数",
        "参数",
        "基因",
        "版本",
    ]
    .iter()
    .any(|suffix| text.ends_with(suffix))
}
