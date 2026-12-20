//! Bounded normalized QWERTY Bayesian geometry and glide templates. Android/HarmonyOS only.
//! Coordinates/prior evidence are trusted backend inputs, never telemetry or UI authorization.
use crate::ime_transaction::{DataUse, PrivacyPolicy};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LetterPrior {
    pub key: String,
    pub probability: f64,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WordPrior {
    pub word: String,
    pub probability: f64,
}
#[derive(Serialize, Deserialize)]
pub struct SpatialCandidate {
    pub key: String,
    pub log_score: f64,
    pub posterior: f64,
}
#[derive(Serialize, Deserialize)]
pub struct GlideCandidate {
    pub word: String,
    pub log_score: f64,
}
#[derive(Serialize, Deserialize)]
pub struct GlideResult {
    pub candidates: Vec<GlideCandidate>,
    pub samples: usize,
    pub corners: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    PrivacyDenied,
    InvalidPoint,
    InvalidPrior,
    InvalidKey,
    Limit,
    DegenerateTrace,
}
#[derive(Default)]
pub struct TouchCalibration {
    count: u16,
    dx: f64,
    dy: f64,
    vx: f64,
    vy: f64,
}
#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct CalibrationStats {
    pub count: u16,
    pub dx: f64,
    pub dy: f64,
}
impl TouchCalibration {
    pub fn observe(&mut self, policy: PrivacyPolicy, key: &str, point: Point) -> Result<(), Error> {
        personal(policy)?;
        valid_point(point)?;
        let center = center(letter(key)?)?;
        if self.count >= 256 {
            return Err(Error::Limit);
        }
        // Explicit intended-key observation only; robust clamp prevents one bad sample from
        // expanding a hot region across multiple keys. No raw points retained.
        let x = (point.x - center.x).clamp(-0.08, 0.08);
        let y = (point.y - center.y).clamp(-0.08, 0.08);
        self.count += 1;
        let n = f64::from(self.count);
        let ex = x - self.dx;
        let ey = y - self.dy;
        self.dx += ex / n;
        self.dy += ey / n;
        self.vx += ex * (x - self.dx);
        self.vy += ey * (y - self.dy);
        Ok(())
    }
    pub fn stats(&self, policy: PrivacyPolicy) -> Result<CalibrationStats, Error> {
        personal(policy)?;
        Ok(CalibrationStats {
            count: self.count,
            dx: self.dx,
            dy: self.dy,
        })
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    fn model(&self, policy: PrivacyPolicy) -> (f64, f64, f64, f64) {
        if !policy.permits(DataUse::Learning) {
            return (0.0, 0.0, 0.055, 0.09);
        }
        let variance = |v: f64| {
            if self.count >= 4 {
                v / f64::from(self.count - 1)
            } else {
                0.0
            }
        };
        (
            self.dx,
            self.dy,
            (0.055f64.powi(2) + variance(self.vx))
                .sqrt()
                .clamp(0.035, 0.12),
            (0.09f64.powi(2) + variance(self.vy))
                .sqrt()
                .clamp(0.05, 0.16),
        )
    }
}
fn personal(p: PrivacyPolicy) -> Result<(), Error> {
    if p.permits(DataUse::Learning) {
        Ok(())
    } else {
        Err(Error::PrivacyDenied)
    }
}
fn local(p: PrivacyPolicy) -> Result<(), Error> {
    if p.permits(DataUse::LocalCandidates) {
        Ok(())
    } else {
        Err(Error::PrivacyDenied)
    }
}
fn valid_point(p: Point) -> Result<(), Error> {
    if p.x.is_finite()
        && p.y.is_finite()
        && (0.0..=1.0).contains(&p.x)
        && (0.0..=1.0).contains(&p.y)
    {
        Ok(())
    } else {
        Err(Error::InvalidPoint)
    }
}
fn prior(p: f64) -> Result<(), Error> {
    if p.is_finite() && (0.000001..=1.0).contains(&p) {
        Ok(())
    } else {
        Err(Error::InvalidPrior)
    }
}
fn letter(s: &str) -> Result<u8, Error> {
    if s.len() == 1 && s.as_bytes()[0].is_ascii_lowercase() {
        Ok(s.as_bytes()[0])
    } else {
        Err(Error::InvalidKey)
    }
}
pub fn center(key: u8) -> Result<Point, Error> {
    for (row, x, y) in [
        (b"qwertyuiop".as_slice(), 0.05, 0.17),
        (b"asdfghjkl".as_slice(), 0.10, 0.50),
        (b"zxcvbnm".as_slice(), 0.20, 0.83),
    ] {
        if let Some(i) = row.iter().position(|c| *c == key) {
            return Ok(Point {
                x: x + i as f64 * 0.1,
                y,
            });
        }
    }
    Err(Error::InvalidKey)
}
/// log Gaussian likelihood + log legal-next-letter/LM prior, normalized with log-sum-exp.
/// A zero-probability/illegal next letter is omitted from priors, never guessed as legal here.
pub fn decode_touch(
    policy: PrivacyPolicy,
    calibration: &TouchCalibration,
    point: Point,
    priors: &[LetterPrior],
    limit: usize,
) -> Result<Vec<SpatialCandidate>, Error> {
    local(policy)?;
    valid_point(point)?;
    if priors.is_empty() || priors.len() > 26 || !(1..=16).contains(&limit) {
        return Err(Error::Limit);
    }
    let (dx, dy, sx, sy) = calibration.model(policy);
    let mut seen = std::collections::HashSet::new();
    let mut result = Vec::new();
    for p in priors {
        let key = letter(&p.key)?;
        prior(p.probability)?;
        if !seen.insert(key) {
            return Err(Error::InvalidPrior);
        }
        let c = center(key)?;
        let score = -0.5
            * (((point.x - c.x - dx) / sx).powi(2) + ((point.y - c.y - dy) / sy).powi(2))
            - sx.ln()
            - sy.ln()
            + p.probability.ln();
        result.push(SpatialCandidate {
            key: p.key.clone(),
            log_score: score,
            posterior: 0.0,
        });
    }
    result.sort_by(|a, b| b.log_score.total_cmp(&a.log_score).then(a.key.cmp(&b.key)));
    let max = result[0].log_score;
    let sum: f64 = result.iter().map(|c| (c.log_score - max).exp()).sum();
    for c in &mut result {
        c.posterior = (c.log_score - max).exp() / sum;
    }
    result.truncate(limit);
    Ok(result)
}
/// Derive legal next-letter priors from a finite backend pinyin dictionary. No model loading.
pub fn next_letter_priors(
    policy: PrivacyPolicy,
    prefix: &str,
    dictionary: &[WordPrior],
) -> Result<Vec<LetterPrior>, Error> {
    local(policy)?;
    validate_dictionary(dictionary)?;
    if prefix.len() > 32 || !prefix.bytes().all(|c| c.is_ascii_lowercase()) {
        return Err(Error::InvalidKey);
    }
    let mut weights = [0.0; 26];
    for word in dictionary {
        if word.word.starts_with(prefix) {
            if let Some(c) = word.word.as_bytes().get(prefix.len()) {
                weights[(c - b'a') as usize] += word.probability;
            }
        }
    }
    let sum: f64 = weights.iter().sum();
    Ok(weights
        .iter()
        .enumerate()
        .filter(|(_, w)| **w > 0.0)
        .map(|(i, w)| LetterPrior {
            key: ((b'a' + i as u8) as char).to_string(),
            probability: (w / sum).max(0.000001),
        })
        .collect())
}
fn validate_dictionary(words: &[WordPrior]) -> Result<(), Error> {
    if words.is_empty() || words.len() > 100_000 {
        return Err(Error::Limit);
    }
    let mut seen = std::collections::HashSet::new();
    for w in words {
        if w.word.is_empty()
            || w.word.len() > 32
            || !w.word.bytes().all(|c| c.is_ascii_lowercase())
            || !seen.insert(&w.word)
        {
            return Err(Error::InvalidKey);
        }
        prior(w.probability)?;
    }
    Ok(())
}
fn distance(a: Point, b: Point) -> f64 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}
fn length(points: &[Point]) -> f64 {
    points.windows(2).map(|p| distance(p[0], p[1])).sum()
}
fn resample(points: &[Point]) -> Option<Vec<Point>> {
    let total = length(points);
    if total < 1e-6 {
        return None;
    }
    let mut result = Vec::with_capacity(32);
    let mut index = 1;
    let mut traversed = 0.0;
    for i in 0..32 {
        let target = total * i as f64 / 31.0;
        while index < points.len() - 1
            && traversed + distance(points[index - 1], points[index]) < target
        {
            traversed += distance(points[index - 1], points[index]);
            index += 1;
        }
        let a = points[index - 1];
        let b = points[index];
        let d = distance(a, b);
        let t = if d < 1e-12 {
            0.0
        } else {
            ((target - traversed) / d).clamp(0.0, 1.0)
        };
        result.push(Point {
            x: a.x + (b.x - a.x) * t,
            y: a.y + (b.y - a.y) * t,
        });
    }
    Some(result)
}
fn corners(points: &[Point]) -> Vec<Point> {
    let mut result = vec![points[0]];
    for p in points.windows(3) {
        let a = (p[1].x - p[0].x, p[1].y - p[0].y);
        let b = (p[2].x - p[1].x, p[2].y - p[1].y);
        let scale = (a.0 * a.0 + a.1 * a.1).sqrt() * (b.0 * b.0 + b.1 * b.1).sqrt();
        if scale > 1e-9
            && (a.0 * b.0 + a.1 * b.1) / scale < 0.5
            && distance(*result.last().unwrap(), p[1]) > 0.02
            && result.len() < 15
        {
            result.push(p[1]);
        }
    }
    result.push(*points.last().unwrap());
    result
}
// Shared-prefix word graph. Each node carries a monotone alignment row:
// staying on a key tolerates slow movement; advancing tolerates speed changes.
// Repeated letters may advance without motion, but are not discarded from
// lexical identity. Geometry is softened to tolerate adjacent-key offsets.
fn word_graph_costs(trace: &[Point], words: &[WordPrior]) -> Result<Vec<f64>, Error> {
    // Lexicographic traversal is an implicit trie. Retain only the active
    // prefix's rows: O(max_word_length * samples), not O(vocabulary * samples).
    let mut ordered: Vec<_> = words.iter().enumerate().collect();
    ordered.sort_unstable_by(|a, b| a.1.word.cmp(&b.1.word));
    let mut rows = vec![vec![f64::INFINITY; trace.len() + 1]];
    rows[0][0] = 0.0;
    let mut costs = vec![0.0; words.len()];
    let mut previous = "";
    for (index, word) in ordered {
        let shared = previous
            .bytes()
            .zip(word.word.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        rows.truncate(shared + 1);
        for letter in word.word.bytes().skip(shared) {
            let key = center(letter)?;
            let parent = rows.last().unwrap();
            let mut row = vec![f64::INFINITY; trace.len() + 1];
            for (i, point) in trace.iter().enumerate() {
                let geometry = (distance(*point, key) / 0.14).powi(2).min(36.0);
                row[i + 1] = geometry + parent[i].min(parent[i + 1] + 0.15).min(row[i] + 0.05);
            }
            rows.push(row);
        }
        costs[index] = rows.last().unwrap()[trace.len()] / trace.len() as f64;
        previous = &word.word;
    }
    Ok(costs)
}
pub fn decode_glide(
    policy: PrivacyPolicy,
    calibration: &TouchCalibration,
    points: &[Point],
    dictionary: &[WordPrior],
    limit: usize,
) -> Result<GlideResult, Error> {
    local(policy)?;
    if !(2..=256).contains(&points.len()) || !(1..=16).contains(&limit) {
        return Err(Error::Limit);
    }
    for p in points {
        valid_point(*p)?;
    }
    validate_dictionary(dictionary)?;
    let (dx, dy, sx, sy) = calibration.model(policy);
    let corrected: Vec<_> = points
        .iter()
        .map(|p| Point {
            x: p.x - dx,
            y: p.y - dy,
        })
        .collect();
    let trace = resample(&corrected).ok_or(Error::DegenerateTrace)?;
    let bends = corners(&trace);
    let mut result = Vec::new();
    let graph_costs = word_graph_costs(&trace, dictionary)?;
    for (word, graph_cost) in dictionary.iter().zip(graph_costs) {
        let mut template = Vec::new();
        let mut previous = None;
        for c in word.word.bytes() {
            if previous != Some(c) {
                template.push(center(c)?);
                previous = Some(c);
            }
        }
        let Some(sampled) = resample(&template) else {
            continue;
        };
        let cost: f64 = trace
            .iter()
            .zip(&sampled)
            .map(|(a, b)| ((a.x - b.x) / sx).powi(2) + ((a.y - b.y) / sy).powi(2))
            .sum::<f64>()
            / 32.0;
        let bend_cost: f64 = bends
            .iter()
            .map(|a| {
                template
                    .iter()
                    .map(|b| distance(*a, *b).powi(2))
                    .fold(f64::INFINITY, f64::min)
            })
            .sum::<f64>()
            / bends.len() as f64;
        let score = -0.15 * cost
            - 0.7 * graph_cost
            - 10.0 * bend_cost
            - 1.5 * (length(&corrected) - length(&template)).abs()
            + word.probability.ln();
        result.push(GlideCandidate {
            word: word.word.clone(),
            log_score: score,
        });
    }
    result.sort_by(|a, b| {
        b.log_score
            .total_cmp(&a.log_score)
            .then(a.word.cmp(&b.word))
    });
    result.truncate(limit);
    Ok(GlideResult {
        candidates: result,
        samples: trace.len(),
        corners: bends.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ime_transaction::FieldKind;
    fn normal() -> PrivacyPolicy {
        PrivacyPolicy {
            field: FieldKind::Normal,
            allow_personalization: true,
        }
    }
    #[test]
    fn graph_repeat_neighbor_and_large_dictionary() {
        let points: Vec<_> = b"helo"
            .iter()
            .map(|c| {
                let mut p = center(*c).unwrap();
                p.x += 0.015;
                p
            })
            .collect();
        let words = vec![
            WordPrior {
                word: "hello".into(),
                probability: 0.5,
            },
            WordPrior {
                word: "helo".into(),
                probability: 0.5,
            },
            WordPrior {
                word: "world".into(),
                probability: 0.5,
            },
        ];
        let result =
            decode_glide(normal(), &TouchCalibration::default(), &points, &words, 3).unwrap();
        assert!(result.candidates[..2].iter().any(|c| c.word == "hello"));
        assert!(result.candidates[..2].iter().any(|c| c.word == "helo"));
        let large: Vec<_> = (0..2000)
            .map(|i| WordPrior {
                word: format!(
                    "a{}{}{}",
                    (b'a' + (i / 676) as u8) as char,
                    (b'a' + ((i / 26) % 26) as u8) as char,
                    (b'a' + (i % 26) as u8) as char
                ),
                probability: 0.001,
            })
            .collect();
        assert!(decode_glide(normal(), &TouchCalibration::default(), &points, &large, 5).is_ok());
    }
    #[test]
    fn likelihood_prior_and_personal_shift_are_bounded() {
        let mut c = TouchCalibration::default();
        let a = center(b'a').unwrap();
        let priors = vec![
            LetterPrior {
                key: "a".into(),
                probability: 0.5,
            },
            LetterPrior {
                key: "s".into(),
                probability: 0.5,
            },
        ];
        assert_eq!(
            decode_touch(normal(), &c, a, &priors, 2).unwrap()[0].key,
            "a"
        );
        let mid = Point { x: 0.15, y: 0.5 };
        let biased = vec![
            LetterPrior {
                key: "a".into(),
                probability: 0.01,
            },
            LetterPrior {
                key: "s".into(),
                probability: 1.0,
            },
        ];
        assert_eq!(
            decode_touch(normal(), &c, mid, &biased, 2).unwrap()[0].key,
            "s"
        );
        for _ in 0..8 {
            c.observe(normal(), "a", Point { x: 0.17, y: 0.5 }).unwrap();
        }
        let shifted = decode_touch(normal(), &c, Point { x: 0.17, y: 0.5 }, &priors, 2).unwrap();
        assert_eq!(shifted[0].key, "a");
        assert!((shifted.iter().map(|r| r.posterior).sum::<f64>() - 1.0).abs() < 1e-12);
        assert!(c.stats(normal()).unwrap().dx <= 0.08);
        c.clear();
        assert_eq!(c.stats(normal()).unwrap().count, 0);
    }
    #[test]
    fn private_and_malformed_inputs_never_decode_or_calibrate() {
        let mut c = TouchCalibration::default();
        for field in [FieldKind::Password, FieldKind::Unknown] {
            let p = PrivacyPolicy {
                field,
                allow_personalization: true,
            };
            assert_eq!(
                c.observe(
                    p,
                    "a",
                    Point {
                        x: f64::NAN,
                        y: 0.0
                    }
                ),
                Err(Error::PrivacyDenied)
            );
            assert!(matches!(
                decode_touch(p, &c, Point { x: 0.1, y: 0.5 }, &[], 1),
                Err(Error::PrivacyDenied)
            ));
            assert!(c.stats(p).is_err());
        }
        assert!(matches!(
            decode_touch(
                normal(),
                &c,
                Point {
                    x: f64::NAN,
                    y: 0.0
                },
                &[],
                1
            ),
            Err(Error::InvalidPoint)
        ));
        assert!(c
            .observe(normal(), "Docker", Point { x: 0.1, y: 0.5 })
            .is_err());
        for _ in 0..256 {
            c.observe(normal(), "a", center(b'a').unwrap()).unwrap();
        }
        assert_eq!(
            c.observe(normal(), "a", center(b'a').unwrap()),
            Err(Error::Limit)
        );
    }
    #[test]
    fn glide_resampling_templates_and_legal_next_letter_priors() {
        let c = TouchCalibration::default();
        let words = vec![
            WordPrior {
                word: "hello".into(),
                probability: 0.7,
            },
            WordPrior {
                word: "help".into(),
                probability: 0.3,
            },
        ];
        let trace: Vec<_> = b"helo".iter().map(|c| center(*c).unwrap()).collect();
        let out = decode_glide(normal(), &c, &trace, &words, 2).unwrap();
        assert_eq!(out.candidates[0].word, "hello");
        assert_eq!(out.samples, 32);
        assert!(out.corners <= 16);
        let priors = next_letter_priors(normal(), "hel", &words).unwrap();
        assert_eq!(priors.len(), 2);
        assert!(matches!(
            decode_glide(normal(), &c, &[trace[0]; 4], &words, 2),
            Err(Error::DegenerateTrace)
        ));
        assert!(decode_glide(normal(), &c, &vec![trace[0]; 257], &words, 2).is_err());
        let p = PrivacyPolicy {
            field: FieldKind::Normal,
            allow_personalization: false,
        };
        assert!(c.stats(p).is_err());
        assert!(decode_glide(p, &c, &trace, &words, 2).is_ok());
    }
    #[test]
    fn deterministic_1000_geometry_baseline() {
        let c = TouchCalibration::default();
        for n in 0..1000 {
            let key = b'a' + (n % 26) as u8;
            let point = center(key).unwrap();
            let priors: Vec<_> = (b'a'..=b'z')
                .map(|k| LetterPrior {
                    key: (k as char).to_string(),
                    probability: 1.0 / 26.0,
                })
                .collect();
            assert_eq!(
                decode_touch(normal(), &c, point, &priors, 6).unwrap()[0].key,
                (key as char).to_string()
            );
        }
    }
}
