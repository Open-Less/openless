//! Bounded, local-only request types and handwriting geometry. No editor or OS access.
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    Zh,
    En,
    Ja,
    Ko,
}
impl Language {
    pub fn name(self) -> &'static str {
        match self {
            Self::Zh => "Chinese",
            Self::En => "English",
            Self::Ja => "Japanese",
            Self::Ko => "Korean",
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TranslationRequest {
    pub text: String,
    pub source: Language,
    pub target: Language,
    pub cloud: bool,
}
impl TranslationRequest {
    pub fn valid(&self) -> bool {
        self.source != self.target
            && !self.text.trim().is_empty()
            && self.text.chars().count() <= 1024
            && !self
                .text
                .chars()
                .any(|c| c.is_control() && c != '\n' && c != '\t')
    }
}
/// Finite offline phrase fallback, NOT a general machine translation model. Unknown phrases
/// return None, never a successful echo. Configured LLM is an explicit separate opt-in.
pub fn local_translate(r: &TranslationRequest) -> Option<String> {
    if !r.valid() {
        return None;
    }
    let rows = &[
        ["你好", "hello", "こんにちは", "안녕하세요"],
        ["谢谢", "thank you", "ありがとう", "감사합니다"],
        ["再见", "goodbye", "さようなら", "안녕히 가세요"],
        [
            "早上好",
            "good morning",
            "おはようございます",
            "좋은 아침입니다",
        ],
        ["晚安", "good night", "おやすみなさい", "안녕히 주무세요"],
        ["对不起", "sorry", "ごめんなさい", "미안합니다"],
        ["是", "yes", "はい", "네"],
        ["不是", "no", "いいえ", "아니요"],
        ["我爱你", "i love you", "愛しています", "사랑해요"],
        [
            "请稍等",
            "please wait",
            "少々お待ちください",
            "잠시 기다려 주세요",
        ],
        ["多少钱", "how much", "いくらですか", "얼마예요"],
        [
            "我不明白",
            "i don't understand",
            "わかりません",
            "이해하지 못했습니다",
        ],
    ];
    let index = |l| match l {
        Language::Zh => 0,
        Language::En => 1,
        Language::Ja => 2,
        Language::Ko => 3,
    };
    let text = r
        .text
        .trim()
        .trim_end_matches(['。', '！', '!', '.', '?', '？'])
        .to_lowercase();
    rows.iter()
        .find(|row| row[index(r.source)].to_lowercase() == text)
        .map(|row| row[index(r.target)].into())
}
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}
pub type Stroke = Vec<Point>;
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ink {
    pub strokes: Vec<Stroke>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InkCandidate {
    pub text: String,
    pub confidence: f32,
}
/// Standard pluggable model protocol: protocol=1, normalized unit-square character, 16
/// equally spaced arc-length samples/stroke, original pen order, bounded eight candidates.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecognitionRequest {
    pub protocol: u8,
    pub ink: Ink,
    pub limit: u8,
}
pub trait HandwritingEngine: Send + Sync {
    fn recognize(&self, request: &RecognitionRequest) -> Vec<InkCandidate>;
}
pub struct GeometryEngine;
pub fn normalize(ink: &Ink) -> Option<RecognitionRequest> {
    if ink.strokes.is_empty()
        || ink.strokes.len() > 32
        || ink.strokes.iter().any(|s| s.is_empty() || s.len() > 256)
        || ink.strokes.iter().map(Vec::len).sum::<usize>() > 4096
    {
        return None;
    }
    let mut min = Point {
        x: f32::MAX,
        y: f32::MAX,
    };
    let mut max = Point {
        x: f32::MIN,
        y: f32::MIN,
    };
    for p in ink.strokes.iter().flatten() {
        if !p.x.is_finite()
            || !p.y.is_finite()
            || !(0.0..=1.0).contains(&p.x)
            || !(0.0..=1.0).contains(&p.y)
        {
            return None;
        }
        min.x = min.x.min(p.x);
        min.y = min.y.min(p.y);
        max.x = max.x.max(p.x);
        max.y = max.y.max(p.y);
    }
    let scale = (max.x - min.x).max(max.y - min.y);
    if scale < 0.015 {
        return Some(RecognitionRequest {
            protocol: 1,
            ink: Ink {
                strokes: ink
                    .strokes
                    .iter()
                    .map(|_| vec![Point { x: 0.5, y: 0.5 }; 16])
                    .collect(),
            },
            limit: 8,
        });
    }
    let offset = Point {
        x: (1.0 - (max.x - min.x) / scale) / 2.0,
        y: (1.0 - (max.y - min.y) / scale) / 2.0,
    };
    let mut strokes = vec![];
    for stroke in &ink.strokes {
        let mut lengths = vec![0.0f32];
        for pair in stroke.windows(2) {
            lengths.push(
                lengths.last().unwrap() + (pair[1].x - pair[0].x).hypot(pair[1].y - pair[0].y),
            );
        }
        let total = *lengths.last().unwrap();
        let mut resampled = vec![];
        let mut edge = 1;
        for i in 0..16 {
            let distance = total * i as f32 / 15.0;
            while edge < stroke.len() && lengths[edge] < distance {
                edge += 1;
            }
            let p = if total < 1e-6 {
                stroke[0]
            } else if edge >= stroke.len() {
                *stroke.last().unwrap()
            } else {
                let a = stroke[edge - 1];
                let b = stroke[edge];
                let d = lengths[edge] - lengths[edge - 1];
                let t = if d < 1e-6 {
                    0.0
                } else {
                    (distance - lengths[edge - 1]) / d
                };
                Point {
                    x: a.x + (b.x - a.x) * t,
                    y: a.y + (b.y - a.y) * t,
                }
            };
            resampled.push(Point {
                x: (p.x - min.x) / scale + offset.x,
                y: (p.y - min.y) / scale + offset.y,
            });
        }
        strokes.push(resampled);
    }
    Some(RecognitionRequest {
        protocol: 1,
        ink: Ink { strokes },
        limit: 8,
    })
}
fn template(rows: &[&[(f32, f32)]]) -> Ink {
    Ink {
        strokes: rows
            .iter()
            .map(|s| s.iter().map(|(x, y)| Point { x: *x, y: *y }).collect())
            .collect(),
    }
}
impl HandwritingEngine for GeometryEngine {
    fn recognize(&self, r: &RecognitionRequest) -> Vec<InkCandidate> {
        let points: Vec<_> = r.ink.strokes.iter().flatten().collect();
        if points.is_empty()
            || points
                .iter()
                .all(|p| (p.x - points[0].x).abs() + (p.y - points[0].y).abs() < 0.01)
        {
            return vec![];
        }
        if r.protocol != 1 || r.limit == 0 || r.limit > 8 {
            return vec![];
        }
        type Shape = &'static [&'static [(f32, f32)]];
        let shapes: &[(&str, Shape)] = &[
            ("一", &[&[(0.1, 0.5), (0.9, 0.5)]]),
            ("丨", &[&[(0.5, 0.1), (0.5, 0.9)]]),
            (
                "二",
                &[&[(0.2, 0.3), (0.8, 0.3)], &[(0.1, 0.7), (0.9, 0.7)]],
            ),
            (
                "三",
                &[
                    &[(0.2, 0.2), (0.8, 0.2)],
                    &[(0.25, 0.5), (0.75, 0.5)],
                    &[(0.1, 0.8), (0.9, 0.8)],
                ],
            ),
            (
                "十",
                &[&[(0.1, 0.4), (0.9, 0.4)], &[(0.5, 0.1), (0.5, 0.9)]],
            ),
            (
                "人",
                &[
                    &[(0.55, 0.1), (0.4, 0.6), (0.1, 0.9)],
                    &[(0.5, 0.4), (0.7, 0.7), (0.9, 0.9)],
                ],
            ),
            (
                "八",
                &[
                    &[(0.35, 0.2), (0.25, 0.7), (0.1, 0.9)],
                    &[(0.65, 0.2), (0.75, 0.7), (0.9, 0.9)],
                ],
            ),
            (
                "大",
                &[
                    &[(0.1, 0.35), (0.9, 0.35)],
                    &[(0.55, 0.1), (0.45, 0.6), (0.1, 0.9)],
                    &[(0.5, 0.5), (0.7, 0.75), (0.9, 0.9)],
                ],
            ),
            (
                "木",
                &[
                    &[(0.1, 0.35), (0.9, 0.35)],
                    &[(0.5, 0.1), (0.5, 0.9)],
                    &[(0.5, 0.4), (0.1, 0.85)],
                    &[(0.5, 0.4), (0.9, 0.85)],
                ],
            ),
            (
                "口",
                &[
                    &[(0.2, 0.2), (0.2, 0.8)],
                    &[(0.2, 0.2), (0.8, 0.2), (0.8, 0.8)],
                    &[(0.2, 0.8), (0.8, 0.8)],
                ],
            ),
            (
                "日",
                &[
                    &[(0.2, 0.1), (0.2, 0.9)],
                    &[(0.2, 0.1), (0.8, 0.1), (0.8, 0.9)],
                    &[(0.2, 0.5), (0.8, 0.5)],
                    &[(0.2, 0.9), (0.8, 0.9)],
                ],
            ),
            (
                "工",
                &[
                    &[(0.2, 0.1), (0.8, 0.1)],
                    &[(0.5, 0.1), (0.5, 0.9)],
                    &[(0.1, 0.9), (0.9, 0.9)],
                ],
            ),
            (
                "土",
                &[
                    &[(0.2, 0.4), (0.8, 0.4)],
                    &[(0.5, 0.1), (0.5, 0.8)],
                    &[(0.1, 0.8), (0.9, 0.8)],
                ],
            ),
            (
                "川",
                &[
                    &[(0.2, 0.1), (0.2, 0.7), (0.1, 0.9)],
                    &[(0.5, 0.1), (0.5, 0.85)],
                    &[(0.8, 0.1), (0.8, 0.9)],
                ],
            ),
        ];
        // Finite, pen-order-sensitive local doodles, not a general image classifier.
        let doodles: &[(&str, Shape)] = &[
            (
                "❤️",
                &[&[
                    (0.5, 0.25),
                    (0.3, 0.05),
                    (0.1, 0.1),
                    (0.0, 0.3),
                    (0.15, 0.55),
                    (0.5, 0.95),
                    (0.85, 0.55),
                    (1.0, 0.3),
                    (0.9, 0.1),
                    (0.7, 0.05),
                    (0.5, 0.25),
                ]],
            ),
            (
                "⭐",
                &[&[
                    (0.5, 0.0),
                    (0.8, 1.0),
                    (0.0, 0.38),
                    (1.0, 0.38),
                    (0.2, 1.0),
                    (0.5, 0.0),
                ]],
            ),
            (
                "🙂",
                &[
                    &[
                        (0.5, 0.0),
                        (0.85, 0.15),
                        (1.0, 0.5),
                        (0.85, 0.85),
                        (0.5, 1.0),
                        (0.15, 0.85),
                        (0.0, 0.5),
                        (0.15, 0.15),
                        (0.5, 0.0),
                    ],
                    &[(0.3, 0.3), (0.3, 0.4)],
                    &[(0.7, 0.3), (0.7, 0.4)],
                    &[(0.25, 0.6), (0.4, 0.75), (0.6, 0.75), (0.75, 0.6)],
                ],
            ),
        ];
        let mut result = vec![];
        for (text, shape) in shapes.iter().chain(doodles) {
            if shape.len() != r.ink.strokes.len() {
                continue;
            }
            let Some(t) = normalize(&template(shape)) else {
                continue;
            };
            let cost = r
                .ink
                .strokes
                .iter()
                .zip(&t.ink.strokes)
                .flat_map(|(a, b)| a.iter().zip(b))
                .map(|(a, b)| (a.x - b.x).hypot(a.y - b.y))
                .sum::<f32>()
                / (shape.len() * 16) as f32;
            let doodle = doodles.iter().any(|(emoji, _)| emoji == text);
            if cost < if doodle { 0.12 } else { 0.32 } {
                result.push(InkCandidate {
                    text: (*text).into(),
                    // Every accepted Han geometry outranks supplementary doodles.
                    confidence: (1.0 - cost * 2.0).clamp(0.0, if doodle { 0.35 } else { 1.0 }),
                });
            }
        }
        result.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
        result.truncate(r.limit as usize);
        result
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn language_and_local_translation() {
        for (s, t, text, want) in [
            (Language::Zh, Language::En, "你好", "hello"),
            (Language::En, Language::Ja, "hello!", "こんにちは"),
            (Language::Ko, Language::Zh, "감사합니다", "谢谢"),
        ] {
            assert_eq!(
                local_translate(&TranslationRequest {
                    text: text.into(),
                    source: s,
                    target: t,
                    cloud: false
                })
                .as_deref(),
                Some(want)
            );
        }
        assert!(local_translate(&TranslationRequest {
            text: "unknown phrase".into(),
            source: Language::En,
            target: Language::Zh,
            cloud: false
        })
        .is_none());
    }
    #[test]
    fn doodles_are_unicode_supplements_not_han_overrides() {
        let star = template(&[&[
            (0.5, 0.0),
            (0.8, 1.0),
            (0.0, 0.38),
            (1.0, 0.38),
            (0.2, 1.0),
            (0.5, 0.0),
        ]]);
        let found = GeometryEngine.recognize(&normalize(&star).unwrap());
        assert!(found.iter().any(|c| c.text == "⭐" && c.confidence <= 0.35));
        let heart = template(&[&[
            (0.5, 0.25),
            (0.3, 0.05),
            (0.1, 0.1),
            (0.0, 0.3),
            (0.15, 0.55),
            (0.5, 0.95),
            (0.85, 0.55),
            (1.0, 0.3),
            (0.9, 0.1),
            (0.7, 0.05),
            (0.5, 0.25),
        ]]);
        assert!(GeometryEngine
            .recognize(&normalize(&heart).unwrap())
            .iter()
            .any(|c| c.text == "❤️"));
        let line = template(&[&[(0.0, 0.5), (1.0, 0.5)]]);
        assert_eq!(
            GeometryEngine.recognize(&normalize(&line).unwrap())[0].text,
            "一"
        );
    }
    #[test]
    fn geometry_and_bounds() {
        let ink = template(&[&[(0.1, 0.5), (0.9, 0.5)]]);
        let r = normalize(&ink).unwrap();
        assert_eq!(r.ink.strokes[0].len(), 16);
        assert_eq!(GeometryEngine.recognize(&r)[0].text, "一");
        let ink = template(&[&[(0.2, 0.3), (0.8, 0.3)], &[(0.1, 0.7), (0.9, 0.7)]]);
        assert_eq!(
            GeometryEngine.recognize(&normalize(&ink).unwrap())[0].text,
            "二"
        );
        assert!(GeometryEngine
            .recognize(&normalize(&template(&[&[(0.5, 0.5)]])).unwrap())
            .is_empty());
        assert!(normalize(&template(&[&[(f32::NAN, 0.5)]])).is_none());
        assert!(normalize(&Ink {
            strokes: vec![vec![Point { x: 0.0, y: 0.0 }]; 33]
        })
        .is_none());
    }
}
