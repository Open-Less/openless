//! Provider-supplied word alternatives. Offsets are Unicode scalars in the exact raw ASR
//! transcript (not timestamps, bytes, UTF-16 or a fuzzy substring search). No synthetic words.
use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Word {
    pub start: usize,
    pub end: usize,
    pub original: String,
    pub alternatives: Vec<String>,
}
#[derive(Clone)]
pub struct Nbest {
    raw: String,
    words: Vec<Word>,
    selected: Vec<usize>,
    pub active: bool,
}
impl Nbest {
    pub fn new(raw: &str, words: Vec<Word>) -> Option<Self> {
        if words.is_empty() || words.len() > 32 || !super::valid(raw) {
            return None;
        }
        let chars: Vec<char> = raw.chars().collect();
        let mut boundaries = vec![0];
        let mut offset = 0;
        for g in raw.graphemes(true) {
            offset += g.chars().count();
            boundaries.push(offset);
        }
        let mut end = 0;
        for w in &words {
            if w.start < end
                || w.start >= w.end
                || w.end > chars.len()
                || !boundaries.contains(&w.start)
                || !boundaries.contains(&w.end)
                || chars[w.start..w.end].iter().collect::<String>() != w.original
                || w.original.chars().count() > 64
                || w.alternatives.is_empty()
                || w.alternatives.len() > 8
                || w.alternatives.iter().any(|s| {
                    s.is_empty()
                        || s.chars().count() > 64
                        || s.chars().any(char::is_control)
                        || !super::valid(s)
                        || s == &w.original
                })
            {
                return None;
            }
            let mut seen = std::collections::HashSet::new();
            if w.alternatives.iter().any(|s| !seen.insert(s)) {
                return None;
            }
            end = w.end;
        }
        Some(Self {
            raw: raw.into(),
            selected: vec![0; words.len()],
            words,
            active: true,
        })
    }
    pub fn words(&self) -> &[Word] {
        if self.active {
            &self.words
        } else {
            &[]
        }
    }
    pub fn raw(&self) -> &str {
        &self.raw
    }
    pub fn text(&self) -> String {
        let chars: Vec<char> = self.raw.chars().collect();
        let mut output = String::new();
        let mut start = 0;
        for (word, selected) in self.words.iter().zip(&self.selected) {
            output.extend(&chars[start..word.start]);
            output.push_str(if *selected == 0 {
                &word.original
            } else {
                &word.alternatives[*selected - 1]
            });
            start = word.end;
        }
        output.extend(&chars[start..]);
        output
    }
    pub fn choose(&mut self, word: usize, alternative: usize) -> bool {
        if !self.active
            || word >= self.words.len()
            || alternative > self.words[word].alternatives.len()
        {
            return false;
        }
        let old = self.selected[word];
        self.selected[word] = alternative;
        if !super::valid(&self.text()) {
            self.selected[word] = old;
            return false;
        }
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn word(start: usize, end: usize, original: &str, values: &[&str]) -> Word {
        Word {
            start,
            end,
            original: original.into(),
            alternatives: values.iter().map(|s| (*s).into()).collect(),
        }
    }
    #[test]
    fn exact_original_offsets_survive_length_changes_and_repeated_words() {
        let mut n = Nbest::new(
            "我爱北京北京🙂",
            vec![
                word(2, 4, "北京", &["北平市"]),
                word(4, 6, "北京", &["背景"]),
            ],
        )
        .unwrap();
        assert!(n.choose(0, 1));
        assert!(n.choose(1, 1));
        assert_eq!(n.text(), "我爱北平市背景🙂");
        assert!(n.choose(0, 0));
        assert_eq!(n.text(), "我爱北京背景🙂");
        n.active = false;
        assert!(!n.choose(1, 0));
        assert!(n.words().is_empty());
    }
    #[test]
    fn rejects_guesses_overlap_utf16_offsets_grapheme_splits_and_fake_candidates() {
        assert!(Nbest::new("😀你好", vec![word(2, 3, "你好", &["您好"])]).is_none());
        assert!(Nbest::new(
            "你好",
            vec![word(0, 2, "你好", &["您好"]), word(1, 2, "好", &["号"])]
        )
        .is_none());
        assert!(Nbest::new("a\u{301}", vec![word(0, 1, "a", &["b"])]).is_none());
        assert!(Nbest::new("你好", vec![word(0, 2, "你好", &["你好"])]).is_none());
        assert!(Nbest::new("你好", vec![word(0, 2, "您好", &["你号"])]).is_none());
        assert!(Nbest::new("你好", vec![]).is_none());
    }
}
