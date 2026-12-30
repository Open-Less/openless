//! A small productive grammar for property names followed by a block letter.
//! This is an alternative to promoting every one-letter island in running text.
//! Readings come exclusively from the installed dictionary. The character class
//! is authored here: colors, directions, natural features and auspicious names.
use super::*;

const NAME: &str = "金银铜玉锦紫红蓝绿翠碧青白黄黑彩云天海河江湖泉溪山林松梅竹兰桂莲荷菊桐枫桃柳花春夏秋冬风雪月星日晨阳明光辉华泰祥瑞吉福寿安康宁和丰盛昌隆富贵荣兴旺发达满冠景丽雅悦怡嘉美新龙凤珠宝东南西北中大长永平清秀芳文博德仁信礼智勇恒远万世家园国城建利民乐顺通广元宏高翔鹏鸿佳庭";
const BUILDING: &str = "阁楼苑园庭馆栋座厦城湾里村居院轩府庄台坊区街巷路";

#[derive(Default)]
pub(super) struct AddressIndex(BTreeMap<String, Vec<char>>);
impl AddressIndex {
    pub(super) fn add(&mut self, term: &Term) {
        let c = term.text.chars().next().unwrap();
        if NAME.contains(c) || BUILDING.contains(c) {
            let chars = self.0.entry(term.key.clone()).or_default();
            if !chars.contains(&c) {
                chars.push(c);
            }
        }
    }

    pub(super) fn decode(&self, input: &str) -> Vec<Decoded> {
        if !(5..=32).contains(&input.len()) {
            return vec![];
        }
        let (stem, unit) = [("zuo", "座"), ("dong", "栋"), ("lou", "楼"), ("qu", "区")]
            .into_iter()
            .find_map(|(py, unit)| input.strip_suffix(py).map(|s| (s, unit)))
            .unwrap_or((input, ""));
        let Some((name, letter)) = stem.split_at_checked(stem.len().saturating_sub(1)) else {
            return vec![];
        };
        if letter.is_empty() || name.len() < 4 {
            return vec![];
        }
        let mut rows = vec![];
        for i in (1..name.len()).rev().take(6) {
            let Some(suffix) = self
                .0
                .get(&name[i..])
                .and_then(|cs| cs.iter().find(|&&c| BUILDING.contains(c)))
            else {
                continue;
            };
            // At most three name syllables. Prefer longer readings before shorter splits.
            let mut beam = vec![(0, String::new(), 0)];
            for _ in 0..3 {
                let mut next = Vec::new();
                for (at, prefix, score) in beam {
                    for end in (at + 1..=i.min(at + 6)).rev() {
                        let Some(chars) = self.0.get(&name[at..end]) else {
                            continue;
                        };
                        for (rank, c) in chars
                            .iter()
                            .filter(|&&c| NAME.contains(c))
                            .take(6)
                            .enumerate()
                        {
                            let weight = score - 6 - rank as i64;
                            if end == i {
                                rows.push(Decoded {
                                    text: format!(
                                        "{prefix}{c}{suffix}{}{unit}",
                                        letter.to_ascii_uppercase()
                                    ),
                                    score: weight - 16,
                                    completion: 0,
                                    mixed: true,
                                    pinyin_competitor: unit.is_empty(),
                                });
                            } else if next.len() < 24 {
                                next.push((end, format!("{prefix}{c}"), weight));
                            }
                        }
                    }
                }
                beam = next;
            }
        }
        rows.sort_by_key(|r| std::cmp::Reverse(r.score));
        rows.truncate(12);
        rows
    }
}
