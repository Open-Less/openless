//! Photo input / image OCR backend seam for the native IME.
//!
//! Scope: this module only owns the *contract* between the input method and a
//! local OCR engine (PaddleOCR-style det → cls → rec pipeline) plus the text
//! post-processing the IME needs before committing a candidate to the field.
//! It deliberately performs no I/O and pulls in no inference runtime: the host
//! binds ONNX Runtime (or any other backend) and implements [`OcrEngine`].
//!
//! Privacy: image bytes are user content. Callers must check
//! [`crate::ime_transaction::PrivacyPolicy`] before handing them to an engine,
//! exactly like the handwriting path. Nothing here is telemetry.

use std::{
    fmt,
    path::{Path, PathBuf},
};

/// Largest accepted image edge and payload. Photos from a phone camera land far
/// below both; the limits only stop a malformed request from reserving memory.
pub const MAX_IMAGE_EDGE: u32 = 16384;
pub const MAX_IMAGE_BYTES: usize = 64 * 1024 * 1024;

/// Pixel layout of [`OcrImageInput::bytes`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OcrImageFormat {
    /// Tightly packed 8-bit RGB, `width * height * 3` bytes, no row padding.
    Rgb8,
    /// Tightly packed 8-bit RGBA, `width * height * 4` bytes, no row padding.
    Rgba8,
    /// Encoded PNG stream; `width`/`height` are the decoded dimensions.
    Png,
    /// Encoded JPEG stream; `width`/`height` are the decoded dimensions.
    Jpeg,
}

impl OcrImageFormat {
    /// Bytes per pixel for raw layouts, `None` for encoded containers.
    pub const fn channels(self) -> Option<usize> {
        match self {
            Self::Rgb8 => Some(3),
            Self::Rgba8 => Some(4),
            Self::Png | Self::Jpeg => None,
        }
    }

    pub const fn is_encoded(self) -> bool {
        self.channels().is_none()
    }
}

/// One decoded frame handed to an engine. Borrowed so the host keeps ownership
/// of the camera buffer and no copy is made on the input path.
#[derive(Clone, Copy, Debug)]
pub struct OcrImageInput<'a> {
    pub format: OcrImageFormat,
    /// Decoded width in pixels, already rotated upright by the host.
    pub width: u32,
    /// Decoded height in pixels, already rotated upright by the host.
    pub height: u32,
    pub bytes: &'a [u8],
}

impl<'a> OcrImageInput<'a> {
    /// Validates geometry and payload length. Rows must be densely packed.
    pub fn new(
        format: OcrImageFormat,
        width: u32,
        height: u32,
        bytes: &'a [u8],
    ) -> Result<Self, OcrError> {
        if width == 0 || height == 0 {
            return Err(OcrError::InvalidImage("empty image dimensions"));
        }
        if width > MAX_IMAGE_EDGE || height > MAX_IMAGE_EDGE {
            return Err(OcrError::InvalidImage("image edge above limit"));
        }
        if bytes.is_empty() {
            return Err(OcrError::InvalidImage("empty image payload"));
        }
        if bytes.len() > MAX_IMAGE_BYTES {
            return Err(OcrError::InvalidImage("image payload above limit"));
        }
        if let Some(channels) = format.channels() {
            let expected = (width as usize)
                .checked_mul(height as usize)
                .and_then(|pixels| pixels.checked_mul(channels));
            if expected != Some(bytes.len()) {
                return Err(OcrError::InvalidImage("raw payload length mismatch"));
            }
        }
        Ok(Self {
            format,
            width,
            height,
            bytes,
        })
    }
}

/// Axis-aligned box in normalized image coordinates (`0.0..=1.0`, origin at
/// the top-left). Normalized so the host can draw the box at any zoom level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NormalizedRect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl NormalizedRect {
    /// `None` when a coordinate is outside `0.0..=1.0` or the box is degenerate.
    pub fn new(left: f32, top: f32, right: f32, bottom: f32) -> Option<Self> {
        let finite = |v: f32| v.is_finite() && (0.0..=1.0).contains(&v);
        if !(finite(left) && finite(top) && finite(right) && finite(bottom))
            || left >= right
            || top >= bottom
        {
            return None;
        }
        Some(Self {
            left,
            top,
            right,
            bottom,
        })
    }

    /// Converts a pixel box returned by a detector into normalized space.
    pub fn from_pixels(
        left: f32,
        top: f32,
        right: f32,
        bottom: f32,
        width: u32,
        height: u32,
    ) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        Self::new(
            left / width as f32,
            top / height as f32,
            right / width as f32,
            bottom / height as f32,
        )
    }

    pub fn width(&self) -> f32 {
        self.right - self.left
    }

    pub fn height(&self) -> f32 {
        self.bottom - self.top
    }

    pub fn center_y(&self) -> f32 {
        (self.top + self.bottom) * 0.5
    }
}

/// One recognized text line: already horizontal, single line, no separators.
#[derive(Clone, Debug, PartialEq)]
pub struct OcrTextBlock {
    pub text: String,
    /// Recognition confidence in `0.0..=1.0`.
    pub confidence: f32,
    pub rect: NormalizedRect,
}

impl OcrTextBlock {
    /// `None` for empty text, control characters (blocks are single lines) or a
    /// confidence outside `0.0..=1.0`.
    pub fn new(text: impl Into<String>, confidence: f32, rect: NormalizedRect) -> Option<Self> {
        let text = text.into();
        if text.trim().is_empty()
            || !confidence.is_finite()
            || !(0.0..=1.0).contains(&confidence)
            || text.chars().any(char::is_control)
        {
            return None;
        }
        Some(Self {
            text,
            confidence,
            rect,
        })
    }

    fn height(&self) -> f32 {
        self.rect.height()
    }

    fn center_y(&self) -> f32 {
        self.rect.center_y()
    }
}

/// Engine output. `blocks` are stored in reading order and `text` is the exact
/// string the IME may commit (`\n` between lines).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OcrResult {
    pub blocks: Vec<OcrTextBlock>,
    pub text: String,
}

impl OcrResult {
    /// Sorts the blocks top-to-bottom then left-to-right and rebuilds `text`.
    pub fn new(mut blocks: Vec<OcrTextBlock>) -> Self {
        blocks = reading_order(&blocks);
        let text = join_lines(&blocks);
        Self { blocks, text }
    }

    /// Drops low-confidence lines and keeps the rest in reading order.
    pub fn with_min_confidence(mut self, min: f32) -> Self {
        self.blocks.retain(|block| block.confidence >= min);
        self.text = join_lines(&self.blocks);
        self
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}

/// Groups blocks into visual lines. A block joins the current line when its
/// vertical center sits within half the smaller line height; the tolerance
/// absorbs the jitter of a detector's tight boxes on skewed photos.
fn group_lines(blocks: &[OcrTextBlock]) -> Vec<Vec<&OcrTextBlock>> {
    let mut sorted: Vec<&OcrTextBlock> = blocks.iter().collect();
    sorted.sort_by(|a, b| {
        a.rect
            .top
            .total_cmp(&b.rect.top)
            .then(a.rect.left.total_cmp(&b.rect.left))
    });
    let mut lines: Vec<Vec<&OcrTextBlock>> = Vec::new();
    for block in sorted {
        if let Some(line) = lines.last_mut() {
            let center = line.iter().map(|b| b.center_y()).sum::<f32>() / line.len() as f32;
            let tolerance = 0.5
                * line
                    .iter()
                    .map(|b| b.height())
                    .fold(block.height(), f32::min)
                    .min(block.height());
            if (block.center_y() - center).abs() <= tolerance {
                line.push(block);
                continue;
            }
        }
        lines.push(vec![block]);
    }
    for line in &mut lines {
        line.sort_by(|a, b| a.rect.left.total_cmp(&b.rect.left));
    }
    lines
}

/// Flat reading order: lines top-to-bottom, blocks left-to-right inside a line.
pub fn reading_order(blocks: &[OcrTextBlock]) -> Vec<OcrTextBlock> {
    group_lines(blocks)
        .into_iter()
        .flatten()
        .cloned()
        .collect()
}

/// Joins blocks in reading order into the string the IME commits. Latin runs
/// separated by a wide gap get one space so two boxes never fuse into one word;
/// CJK runs are concatenated as-is.
pub fn join_lines(blocks: &[OcrTextBlock]) -> String {
    let mut out = String::new();
    for (index, line) in group_lines(blocks).into_iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let mut previous: Option<&str> = None;
        for block in line {
            let text = block.text.trim();
            if text.is_empty() {
                continue;
            }
            if let Some(prev) = previous {
                if needs_space(prev, text) {
                    out.push(' ');
                }
            }
            out.push_str(text);
            previous = Some(text);
        }
    }
    out
}

fn needs_space(left: &str, right: &str) -> bool {
    let left_char = left.chars().next_back();
    let right_char = right.chars().next();
    matches!(
        (left_char, right_char),
        (Some(a), Some(b)) if a.is_ascii_alphanumeric() && b.is_ascii_alphanumeric()
    )
}

/// Engine-facing failure. Everything is recoverable: the IME falls back to the
/// previous input session instead of blocking the keyboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OcrError {
    /// No installed model set under the probed directory. Degrade to "no photo
    /// input" instead of surfacing an error dialog.
    MissingModel { dir: PathBuf },
    /// Malformed geometry or payload; the host already sent an unusable frame.
    InvalidImage(&'static str),
    /// Models exist but the host has not bound an inference runtime yet.
    RuntimeUnavailable { model: PathBuf },
}

impl fmt::Display for OcrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingModel { dir } => {
                write!(f, "OCR model set not installed in {}", dir.display())
            }
            Self::InvalidImage(reason) => write!(f, "invalid OCR image: {reason}"),
            Self::RuntimeUnavailable { model } => {
                write!(f, "OCR runtime not bound for {}", model.display())
            }
        }
    }
}

impl std::error::Error for OcrError {}

/// Backend seam. Implementations are `Send + Sync` because the keyboard actor
/// may drive them from a worker thread.
pub trait OcrEngine {
    /// Recognizes one upright frame. Must not perform network I/O.
    fn recognize(&self, image: &OcrImageInput<'_>) -> Result<OcrResult, OcrError>;

    /// Cheap readiness probe for menu state; default derives from `recognize`
    /// through [`OcrEngine::model_state`].
    fn is_ready(&self) -> bool {
        self.model_state().is_ok()
    }

    /// Where the engine looks for its model set, if it is file-backed.
    fn model_dir(&self) -> Option<&Path> {
        None
    }

    /// `Ok(())` when a model set is present, `Err(MissingModel)` otherwise.
    fn model_state(&self) -> Result<(), OcrError> {
        Ok(())
    }
}

/// Resolved PaddleOCR model files. The ONNX graph is loaded by the host; this
/// struct only records what a probe actually found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaddleOcrModelFiles {
    pub detection: PathBuf,
    pub recognition: PathBuf,
    /// Optional orientation classifier; the adapter works without it.
    pub classification: Option<PathBuf>,
    /// `ppocr_keys_v1.txt`-style dictionary, one character per line.
    pub dictionary: PathBuf,
}

impl PaddleOcrModelFiles {
    /// Text-line count of the dictionary, useful as a sanity check against the
    /// recognition head's output width before the host allocates buffers.
    pub fn dictionary_len(&self, limit: usize) -> Result<usize, OcrError> {
        let bytes = std::fs::read(&self.dictionary)
            .map_err(|_| OcrError::MissingModel {
                dir: self.dictionary.clone(),
            })?;
        let mut count = 0usize;
        for line in bytes.split(|b| *b == b'\n') {
            if line.iter().any(|b| !b.is_ascii_whitespace()) {
                count += 1;
            }
            if count > limit {
                return Err(OcrError::InvalidImage("dictionary above limit"));
            }
        }
        Ok(count)
    }
}

const DETECTION_NAMES: &[&str] = &[
    "det.onnx",
    "det_infer.onnx",
    "ch_PP-OCRv4_det_infer.onnx",
    "ch_PP-OCRv3_det_infer.onnx",
];
const RECOGNITION_NAMES: &[&str] = &[
    "rec.onnx",
    "rec_infer.onnx",
    "ch_PP-OCRv4_rec_infer.onnx",
    "ch_PP-OCRv3_rec_infer.onnx",
];
const CLASSIFICATION_NAMES: &[&str] = &[
    "cls.onnx",
    "cls_infer.onnx",
    "ch_ppocr_mobile_v2.0_cls_infer.onnx",
];
const DICTIONARY_NAMES: &[&str] = &[
    "ppocr_keys_v1.txt",
    "dict.txt",
    "keys.txt",
    "rec_dict.txt",
];

fn find_first(dir: &Path, names: &[&str]) -> Option<PathBuf> {
    names.iter().find_map(|name| {
        let path = dir.join(name);
        path.is_file()
            .then(|| std::fs::metadata(&path).ok())
            .flatten()
            .filter(|meta| meta.len() > 0)
            .map(|_| path)
    })
}

/// Skeleton adapter for a local PaddleOCR ONNX model set (det / cls / rec).
///
/// It resolves the model files and reports exactly why inference cannot run
/// yet: [`OcrError::MissingModel`] when nothing is installed and
/// [`OcrError::RuntimeUnavailable`] once the host has provided the graphs but
/// not the runtime binding. No tensor code lives here on purpose — this branch
/// must not grow a heavy dependency for a feature that ships later.
#[derive(Clone, Debug)]
pub struct PaddleOcrOnnxAdapter {
    dir: PathBuf,
    files: Option<PaddleOcrModelFiles>,
}

impl PaddleOcrOnnxAdapter {
    /// Never fails. Records the probe result so callers can ask
    /// [`PaddleOcrOnnxAdapter::files`] and fall back gracefully.
    pub fn probe(dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        let files = find_first(&dir, DETECTION_NAMES)
            .zip(find_first(&dir, RECOGNITION_NAMES))
            .zip(find_first(&dir, DICTIONARY_NAMES))
            .map(|((detection, recognition), dictionary)| PaddleOcrModelFiles {
                detection,
                recognition,
                classification: find_first(&dir, CLASSIFICATION_NAMES),
                dictionary,
            });
        Self { dir, files }
    }

    /// Like [`PaddleOcrOnnxAdapter::probe`] but surfaces the missing-model case,
    /// for install/verify paths that want to show "models incomplete".
    pub fn discover(dir: impl Into<PathBuf>) -> Result<Self, OcrError> {
        let adapter = Self::probe(dir);
        if adapter.files.is_some() {
            Ok(adapter)
        } else {
            Err(OcrError::MissingModel {
                dir: adapter.dir.clone(),
            })
        }
    }

    pub fn files(&self) -> Option<&PaddleOcrModelFiles> {
        self.files.as_ref()
    }
}

impl OcrEngine for PaddleOcrOnnxAdapter {
    fn recognize(&self, image: &OcrImageInput<'_>) -> Result<OcrResult, OcrError> {
        let files = self.files.as_ref().ok_or_else(|| OcrError::MissingModel {
            dir: self.dir.clone(),
        })?;
        // Reject unusable frames before the host uploads them anywhere.
        let _ = OcrImageInput::new(image.format, image.width, image.height, image.bytes)?;
        Err(OcrError::RuntimeUnavailable {
            model: files.detection.clone(),
        })
    }

    fn model_dir(&self) -> Option<&Path> {
        Some(&self.dir)
    }

    fn model_state(&self) -> Result<(), OcrError> {
        if self.files.is_some() {
            Ok(())
        } else {
            Err(OcrError::MissingModel {
                dir: self.dir.clone(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(text: &str, left: f32, top: f32, right: f32, bottom: f32) -> OcrTextBlock {
        OcrTextBlock::new(
            text,
            0.95,
            NormalizedRect::new(left, top, right, bottom).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn raw_input_requires_matching_payload() {
        let bytes = [0u8; 4 * 3 * 3];
        assert!(OcrImageInput::new(OcrImageFormat::Rgb8, 4, 3, &bytes).is_ok());
        assert_eq!(
            OcrImageInput::new(OcrImageFormat::Rgba8, 4, 3, &bytes).unwrap_err(),
            OcrError::InvalidImage("raw payload length mismatch")
        );
        assert_eq!(
            OcrImageInput::new(OcrImageFormat::Png, 0, 3, &bytes).unwrap_err(),
            OcrError::InvalidImage("empty image dimensions")
        );
    }

    #[test]
    fn rect_rejects_degenerate_and_out_of_range() {
        assert!(NormalizedRect::new(0.1, 0.1, 0.1, 0.4).is_none());
        assert!(NormalizedRect::new(0.1, 0.1, 0.9, 1.2).is_none());
        assert!(NormalizedRect::new(f32::NAN, 0.1, 0.5, 0.5).is_none());
        assert_eq!(
            NormalizedRect::from_pixels(0.0, 0.0, 50.0, 25.0, 100, 50),
            NormalizedRect::new(0.0, 0.0, 0.5, 0.5)
        );
    }

    #[test]
    fn block_rejects_multiline_text() {
        let rect = NormalizedRect::new(0.0, 0.0, 1.0, 0.5).unwrap();
        assert!(OcrTextBlock::new("two\nlines", 0.9, rect).is_none());
        assert!(OcrTextBlock::new("   ", 0.9, rect).is_none());
        assert!(OcrTextBlock::new("ok", 1.5, rect).is_none());
    }

    #[test]
    fn reading_order_sorts_lines_then_columns() {
        // Two visual lines, fed in deliberately scrambled order: the second
        // line's boxes are higher on screen than the first line's left box.
        let input = vec![
            block("世界", 0.60, 0.30, 0.90, 0.38),
            block("hello", 0.10, 0.50, 0.30, 0.58),
            block("你好", 0.10, 0.30, 0.40, 0.38),
            block("world", 0.40, 0.50, 0.60, 0.58),
        ];
        let result = OcrResult::new(input);
        assert_eq!(result.text, "你好世界\nhello world");
        let texts: Vec<&str> = result.blocks.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(texts, vec!["你好", "世界", "hello", "world"]);
    }

    #[test]
    fn reading_order_tolerates_skewed_boxes() {
        let input = vec![
            block("second", 0.10, 0.120, 0.40, 0.180),
            block("first", 0.10, 0.100, 0.38, 0.165),
        ];
        assert_eq!(OcrResult::new(input).text, "first second");
    }

    #[test]
    fn cjk_blocks_are_concatenated_without_spaces() {
        let input = vec![
            block("今天", 0.10, 0.10, 0.30, 0.18),
            block("天气", 0.31, 0.10, 0.50, 0.18),
        ];
        assert_eq!(join_lines(&input), "今天天气");
    }

    #[test]
    fn min_confidence_drops_lines_and_rebuilds_text() {
        let low = OcrTextBlock::new(
            "noise",
            0.10,
            NormalizedRect::new(0.1, 0.5, 0.5, 0.6).unwrap(),
        )
        .unwrap();
        let input = vec![block("keep", 0.1, 0.1, 0.5, 0.2), low];
        let result = OcrResult::new(input).with_min_confidence(0.5);
        assert_eq!(result.text, "keep");
        assert_eq!(result.blocks.len(), 1);
    }

    fn unique_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "openless-ocr-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn adapter_degrades_without_models() {
        let dir = unique_dir("missing");
        let adapter = PaddleOcrOnnxAdapter::probe(&dir);
        assert!(adapter.files().is_none());
        assert!(!adapter.is_ready());
        let bytes = [0u8; 2 * 2 * 3];
        let image = OcrImageInput::new(OcrImageFormat::Rgb8, 2, 2, &bytes).unwrap();
        assert_eq!(
            adapter.recognize(&image).unwrap_err(),
            OcrError::MissingModel { dir: dir.clone() }
        );
        assert_eq!(
            PaddleOcrOnnxAdapter::discover(&dir).unwrap_err(),
            OcrError::MissingModel { dir: dir.clone() }
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn adapter_finds_installed_model_set_but_reports_runtime() {
        let dir = unique_dir("present");
        for name in [
            "det.onnx",
            "rec.onnx",
            "ch_ppocr_mobile_v2.0_cls_infer.onnx",
            "ppocr_keys_v1.txt",
        ] {
            std::fs::write(dir.join(name), b"stub").unwrap();
        }
        let adapter = PaddleOcrOnnxAdapter::discover(&dir).unwrap();
        let files = adapter.files().unwrap();
        assert_eq!(files.detection, dir.join("det.onnx"));
        assert_eq!(files.recognition, dir.join("rec.onnx"));
        assert!(files.classification.is_some());
        assert_eq!(files.dictionary, dir.join("ppocr_keys_v1.txt"));
        assert!(adapter.is_ready());

        let bytes = [0u8; 2 * 2 * 4];
        let image = OcrImageInput::new(OcrImageFormat::Rgba8, 2, 2, &bytes).unwrap();
        assert_eq!(
            adapter.recognize(&image).unwrap_err(),
            OcrError::RuntimeUnavailable {
                model: dir.join("det.onnx")
            }
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn adapter_ignores_empty_model_files() {
        let dir = unique_dir("empty");
        std::fs::write(dir.join("det.onnx"), b"").unwrap();
        std::fs::write(dir.join("rec.onnx"), b"").unwrap();
        std::fs::write(dir.join("ppocr_keys_v1.txt"), b"").unwrap();
        assert!(PaddleOcrOnnxAdapter::discover(&dir).is_err());
        std::fs::remove_dir_all(dir).ok();
    }
}
