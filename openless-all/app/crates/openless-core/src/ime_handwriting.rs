//! V3 uses the existing normalized ink protocol. The host supplies its local ONNX runtime.
use crate::{
    config::HandwritingSettings,
    ime_fifteen::{normalize, HandwritingEngine, Ink, InkCandidate, RecognitionRequest},
};
use std::{
    collections::BTreeMap,
    io::{self, Read},
    path::Path,
};

pub struct Readings(BTreeMap<char, (String, u32)>);
impl Readings {
    /// UTF-8: character, comma-separated toneless pinyin, optional frequency (1 = rare).
    pub fn parse(tsv: &str) -> io::Result<Self> {
        let mut rows = BTreeMap::new();
        for line in tsv.lines() {
            let mut fields = line.split('\t');
            let mut chars = fields.next().unwrap_or_default().chars();
            let c = chars.next().ok_or(io::ErrorKind::InvalidData)?;
            let codes = fields.next().ok_or(io::ErrorKind::InvalidData)?;
            let weight = fields
                .next()
                .unwrap_or("1")
                .parse::<u32>()
                .map_err(|_| io::ErrorKind::InvalidData)?;
            if chars.next().is_some()
                || c.is_control()
                || fields.next().is_some()
                || weight == 0
                || codes.len() > 128
                || codes.split(',').any(|s| {
                    !(1..=8).contains(&s.len()) || !s.bytes().all(|b| b.is_ascii_lowercase())
                })
                || rows.insert(c, (codes.into(), weight)).is_some()
            {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        if rows.is_empty() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self(rows))
    }
    pub fn get(&self, c: char) -> Option<(&str, u32)> {
        self.0.get(&c).map(|(s, w)| (s.as_str(), *w))
    }
    pub fn iter(&self) -> impl Iterator<Item = (char, (&str, u32))> + '_ {
        self.0
            .iter()
            .map(|(&c, (codes, weight))| (c, (codes.as_str(), *weight)))
    }
}

pub struct HandwritingV3<E> {
    engine: E,
    pub readings: Readings,
    pub settings: HandwritingSettings,
}
fn resource(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    crate::fs_ops::open_file(path)?
        .take(max + 1)
        .read_to_end(&mut data)?;
    if data.is_empty() || data.len() as u64 > max {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(data)
}
impl<E: HandwritingEngine> HandwritingV3<E> {
    /// `open` must validate the graph and construct a ready inference session.
    pub fn load(
        dir: &Path,
        settings: HandwritingSettings,
        open: impl FnOnce(Vec<u8>) -> io::Result<E>,
    ) -> io::Result<Self> {
        let table = resource(&dir.join("pinyin_lookup.tsv"), 4 << 20)?;
        let readings =
            Readings::parse(std::str::from_utf8(&table).map_err(|_| io::ErrorKind::InvalidData)?)?;
        let engine = open(resource(&dir.join("stroke_v3.int8.onnx"), 128 << 20)?)?;
        Ok(Self {
            engine,
            readings,
            settings,
        })
    }
    pub fn annotation(&self, c: char) -> Option<&str> {
        let (codes, weight) = self.readings.get(c)?;
        (self.settings.handwriting_show_rare_pinyin && weight == 1).then_some(codes)
    }
    pub fn recognize(&self, ink: &Ink, breaks: &[usize]) -> Option<Vec<Vec<InkCandidate>>> {
        split(ink, breaks, self.settings)?
            .iter()
            .map(|r| {
                let mut candidates = self.engine.recognize(r);
                candidates
                    .retain(|c| c.text.chars().count() == 1 && (0.0..=1.0).contains(&c.confidence));
                candidates.truncate(usize::from(r.limit));
                (!candidates.is_empty()).then_some(candidates)
            })
            .collect()
    }
}

/// Overlap boundaries are pen-up stroke indices supplied by the writer (e.g. pauses).
/// Horizontal splitting uses a blank gutter of at least 10% of the unit canvas.
pub fn split(
    ink: &Ink,
    breaks: &[usize],
    settings: HandwritingSettings,
) -> Option<Vec<RecognitionRequest>> {
    let strokes = &ink.strokes;
    if strokes.is_empty()
        || strokes.len() > 256
        || strokes.iter().any(|s| s.is_empty() || s.len() > 256)
        || breaks.len() > 7
        || breaks.windows(2).any(|p| p[0] >= p[1])
        || breaks.iter().any(|&i| i == 0 || i >= strokes.len())
    {
        return None;
    }
    let mut start = 0;
    let mut right = 0.0_f32;
    let mut parts = Vec::new();
    for (i, s) in strokes.iter().enumerate() {
        let left = s.iter().map(|p| p.x).fold(1.0_f32, f32::min);
        if i > 0
            && ((settings.handwriting_overlap_multi_char && breaks.contains(&i))
                || (settings.handwriting_horizontal_multi_char && left - right >= 0.1))
        {
            if parts.len() >= 7 {
                return None;
            }
            parts.push(normalize(&Ink {
                strokes: strokes[start..i].to_vec(),
            })?);
            start = i;
            right = 0.0;
        }
        right = s.iter().map(|p| p.x).fold(right, f32::max);
    }
    parts.push(normalize(&Ink {
        strokes: strokes[start..].to_vec(),
    })?);
    Some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ime_fifteen::Point;

    #[test]
    fn multi_character_modes_are_independent() {
        let mut settings: HandwritingSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings, HandwritingSettings::default());
        let stroke = |x| vec![Point { x, y: 0.1 }, Point { x, y: 0.8 }];
        let overlap = Ink {
            strokes: vec![stroke(0.1), stroke(0.1)],
        };
        let horizontal = Ink {
            strokes: vec![stroke(0.1), stroke(0.8)],
        };
        assert_eq!(split(&horizontal, &[1], settings).unwrap().len(), 1);
        settings.handwriting_horizontal_multi_char = true;
        assert_eq!(split(&horizontal, &[], settings).unwrap().len(), 2);
        assert_eq!(split(&overlap, &[1], settings).unwrap().len(), 1);
        settings.handwriting_horizontal_multi_char = false;
        settings.handwriting_overlap_multi_char = true;
        assert_eq!(split(&overlap, &[1], settings).unwrap().len(), 2);
        assert_eq!(split(&horizontal, &[], settings).unwrap().len(), 1);
        assert!(split(&overlap, &[2], settings).is_none());
    }

    #[test]
    fn resource_reads_preserve_bounds_and_errors() {
        let dir = std::env::temp_dir().join(format!("ime-v3-bounds-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("resource");
        assert_eq!(
            resource(&path, 3).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        for bytes in [b"".as_slice(), b"four"] {
            std::fs::write(&path, bytes).unwrap();
            assert_eq!(
                resource(&path, 3).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
        std::fs::write(&path, b"abc").unwrap();
        assert_eq!(resource(&path, 3).unwrap(), b"abc");
        std::fs::write(dir.join("pinyin_lookup.tsv"), [0xff]).unwrap();
        let result = HandwritingV3::<crate::ime_fifteen::GeometryEngine>::load(
            &dir,
            Default::default(),
            |_| panic!("invalid UTF-8 must fail before opening the engine"),
        );
        assert_eq!(result.err().unwrap().kind(), io::ErrorKind::InvalidData);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn v3_session_and_optional_rare_annotation() {
        use std::fs;
        let dir = std::env::temp_dir().join(format!("ime-v3-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("pinyin_lookup.tsv"), "你\tni\t50\n龘\tda\t1\n").unwrap();
        fs::write(dir.join("stroke_v3.int8.onnx"), b"fixture").unwrap();
        let mut model = HandwritingV3::load(&dir, Default::default(), |bytes| {
            assert_eq!(bytes, b"fixture");
            Ok(crate::ime_fifteen::GeometryEngine)
        })
        .unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert_eq!(model.annotation('龘'), None);
        model.settings.handwriting_show_rare_pinyin = true;
        assert_eq!(model.annotation('龘'), Some("da"));
        assert_eq!(model.annotation('你'), None);
        assert!(Readings::parse("你\tni\n你\tni").is_err());
    }
}
