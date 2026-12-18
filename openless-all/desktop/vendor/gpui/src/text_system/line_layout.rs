use crate::{
    FontId, GlyphId, Pixels, PlatformTextSystem, Point, SharedString, Size, TextWrap, point, px,
};
use collections::FxHashMap;
use parking_lot::{Mutex, RwLock, RwLockUpgradableReadGuard};
use smallvec::SmallVec;
use std::{
    borrow::Borrow,
    hash::{Hash, Hasher},
    ops::Range,
    sync::Arc,
};

use super::LineWrapper;

/// A laid out and styled line of text
#[derive(Default, Debug)]
pub struct LineLayout {
    /// The font size for this line
    pub font_size: Pixels,
    /// The width of the line
    pub width: Pixels,
    /// The ascent of the line
    pub ascent: Pixels,
    /// The descent of the line
    pub descent: Pixels,
    /// The shaped runs that make up this line
    pub runs: Vec<ShapedRun>,
    /// The length of the line in utf-8 bytes
    pub len: usize,
}

/// A run of text that has been shaped .
#[derive(Debug, Clone)]
pub struct ShapedRun {
    /// The font id for this run
    pub font_id: FontId,
    /// The glyphs that make up this run
    pub glyphs: Vec<ShapedGlyph>,
}

/// A single glyph, ready to paint.
#[derive(Clone, Debug)]
pub struct ShapedGlyph {
    /// The ID for this glyph, as determined by the text system.
    pub id: GlyphId,

    /// The position of this glyph in its containing line.
    pub position: Point<Pixels>,

    /// The index of this glyph in the original text.
    pub index: usize,

    /// Whether this glyph is an emoji
    pub is_emoji: bool,
}

impl LineLayout {
    /// The index for the character at the given x coordinate
    pub fn index_for_x(&self, x: Pixels) -> Option<usize> {
        if x >= self.width {
            None
        } else {
            for run in self.runs.iter().rev() {
                for glyph in run.glyphs.iter().rev() {
                    if glyph.position.x <= x {
                        return Some(glyph.index);
                    }
                }
            }
            Some(0)
        }
    }

    /// closest_index_for_x returns the character boundary closest to the given x coordinate
    /// (e.g. to handle aligning up/down arrow keys)
    pub fn closest_index_for_x(&self, x: Pixels) -> usize {
        let mut prev_index = 0;
        let mut prev_x = px(0.);

        for run in self.runs.iter() {
            for glyph in run.glyphs.iter() {
                if glyph.position.x >= x {
                    if glyph.position.x - x < x - prev_x {
                        return glyph.index;
                    } else {
                        return prev_index;
                    }
                }
                prev_index = glyph.index;
                prev_x = glyph.position.x;
            }
        }

        if self.len == 1 {
            if x > self.width / 2. {
                return 1;
            } else {
                return 0;
            }
        }

        self.len
    }

    /// The x position of the character at the given index
    pub fn x_for_index(&self, index: usize) -> Pixels {
        for run in &self.runs {
            for glyph in &run.glyphs {
                if glyph.index >= index {
                    return glyph.position.x;
                }
            }
        }
        self.width
    }

    /// The corresponding Font at the given index
    pub fn font_id_for_index(&self, index: usize) -> Option<FontId> {
        for run in &self.runs {
            for glyph in &run.glyphs {
                if glyph.index >= index {
                    return Some(run.font_id);
                }
            }
        }
        None
    }

    fn glyph_x(&self, boundary: WrapBoundary) -> Pixels {
        self.runs
            .get(boundary.run_ix)
            .and_then(|run| run.glyphs.get(boundary.glyph_ix))
            .map_or(self.width, |glyph| glyph.position.x)
    }

    fn compute_greedy_wrap_boundaries(
        &self,
        text: &str,
        wrap_width: Pixels,
        max_lines: Option<usize>,
    ) -> (SmallVec<[WrapBoundary; 1]>, usize) {
        let mut boundaries = SmallVec::new();
        let mut forced_breaks = 0usize;
        let mut first_non_whitespace_ix = None;
        let mut last_candidate_ix = None;
        let mut last_candidate_x = px(0.);
        let mut last_boundary = WrapBoundary {
            run_ix: 0,
            glyph_ix: 0,
        };
        let mut last_boundary_x = px(0.);
        let mut prev_ch = '\0';
        let mut prev_byte_end = 0usize;
        let has_zwsp = text.contains('\u{200B}');
        let mut glyphs = self
            .runs
            .iter()
            .enumerate()
            .flat_map(move |(run_ix, run)| {
                run.glyphs.iter().enumerate().map(move |(glyph_ix, glyph)| {
                    let character = text[glyph.index..].chars().next().unwrap();
                    (
                        WrapBoundary { run_ix, glyph_ix },
                        glyph.index,
                        character,
                        glyph.position.x,
                    )
                })
            })
            .peekable();

        while let Some((boundary, byte_ix, ch, x)) = glyphs.next() {
            if ch == '\n' {
                prev_ch = ch;
                prev_byte_end = (byte_ix + ch.len_utf8()).min(text.len());
                continue;
            }

            let gap = text.get(prev_byte_end..byte_ix).unwrap_or("");
            let gap_has_joiner = gap.chars().any(LineWrapper::is_non_breaking_joiner);
            let gap_has_zwsp = gap.contains('\u{200B}');

            if first_non_whitespace_ix.is_some() && !gap_has_joiner {
                let candidate = if gap_has_zwsp {
                    !LineWrapper::is_line_start_forbidden(ch)
                        && !LineWrapper::is_non_breaking_joiner(ch)
                        && ch != ' '
                } else {
                    LineWrapper::can_break_before(prev_ch, ch, has_zwsp)
                };
                if candidate {
                    last_candidate_ix = Some(boundary);
                    last_candidate_x = x;
                }
            }

            if ch != ' ' && ch != '\u{200B}' && first_non_whitespace_ix.is_none() {
                first_non_whitespace_ix = Some(boundary);
            }

            let next_x = glyphs.peek().map_or(self.width, |(_, _, _, x)| *x);
            let width = next_x - last_boundary_x;

            if width > wrap_width && boundary > last_boundary {
                // When used line_clamp, we should limit the number of lines.
                if let Some(max_lines) = max_lines
                    && boundaries.len() >= max_lines.saturating_sub(1)
                {
                    break;
                }

                if let Some(last_candidate_ix) = last_candidate_ix.take() {
                    last_boundary = last_candidate_ix;
                    last_boundary_x = last_candidate_x;
                } else {
                    last_boundary = boundary;
                    last_boundary_x = x;
                    forced_breaks += 1;
                }
                boundaries.push(last_boundary);
            }
            prev_ch = ch;
            prev_byte_end = (byte_ix + ch.len_utf8()).min(text.len());
        }

        (boundaries, forced_breaks)
    }

    fn collect_break_candidates(&self, text: &str) -> Vec<(WrapBoundary, Pixels)> {
        let mut candidates = Vec::new();
        let mut first_non_whitespace_seen = false;
        let mut prev_ch = '\0';
        let mut prev_byte_end = 0usize;
        let has_zwsp = text.contains('\u{200B}');
        for (run_ix, run) in self.runs.iter().enumerate() {
            for (glyph_ix, glyph) in run.glyphs.iter().enumerate() {
                let Some(ch) = text.get(glyph.index..).and_then(|s| s.chars().next()) else {
                    continue;
                };
                if ch == '\n' {
                    prev_ch = ch;
                    prev_byte_end = (glyph.index + ch.len_utf8()).min(text.len());
                    continue;
                }
                let gap = text.get(prev_byte_end..glyph.index).unwrap_or("");
                let gap_has_joiner = gap.chars().any(LineWrapper::is_non_breaking_joiner);
                let gap_has_zwsp = gap.contains('\u{200B}');
                if first_non_whitespace_seen && !gap_has_joiner {
                    let ok = if gap_has_zwsp {
                        !LineWrapper::is_line_start_forbidden(ch)
                            && !LineWrapper::is_non_breaking_joiner(ch)
                            && ch != ' '
                    } else {
                        LineWrapper::can_break_before(prev_ch, ch, has_zwsp)
                    };
                    if ok {
                        candidates.push((WrapBoundary { run_ix, glyph_ix }, glyph.position.x));
                    }
                }
                if ch != ' ' && ch != '\u{200B}' {
                    first_non_whitespace_seen = true;
                }
                prev_ch = ch;
                prev_byte_end = (glyph.index + ch.len_utf8()).min(text.len());
            }
        }
        candidates
    }

    /// Compute wrap boundaries for this shaped line according to `text_wrap`.
    pub fn compute_wrap_boundaries(
        &self,
        text: &str,
        wrap_width: Pixels,
        max_lines: Option<usize>,
        text_wrap: TextWrap,
    ) -> SmallVec<[WrapBoundary; 1]> {
        let (mut boundaries, greedy_forced) =
            self.compute_greedy_wrap_boundaries(text, wrap_width, max_lines);

        if max_lines.is_some_and(|limit| limit != usize::MAX) || boundaries.is_empty() {
            return boundaries;
        }

        match text_wrap {
            TextWrap::Normal => boundaries,
            TextWrap::Balance => {
                let target_lines = boundaries.len() + 1;
                if target_lines > 6 {
                    return boundaries;
                }
                let mut lo = (self.width / target_lines as f32) * 0.8;
                let mut hi = wrap_width;
                let mut best = boundaries;
                for _ in 0..7 {
                    let mid = (lo + hi) * 0.5;
                    let (trial, trial_forced) =
                        self.compute_greedy_wrap_boundaries(text, mid, None);
                    if trial.len() + 1 <= target_lines && trial_forced <= greedy_forced {
                        best = trial;
                        hi = mid;
                    } else {
                        lo = mid;
                    }
                }
                best
            }
            TextWrap::Pretty => {
                let last_b = *boundaries.last().unwrap();
                let last_x = self.glyph_x(last_b);
                let last_w = self.width - last_x;
                if last_w >= wrap_width * 0.28 {
                    return boundaries;
                }
                // Only adjust when the trailing line looks like an orphan (one short token/tail).
                let last_byte = self
                    .runs
                    .get(last_b.run_ix)
                    .and_then(|r| r.glyphs.get(last_b.glyph_ix))
                    .map_or(text.len(), |g| g.index);
                let tail = text.get(last_byte..).unwrap_or("").trim();
                let tail_spaces = tail.chars().filter(|c| *c == ' ').count();
                if tail_spaces > 1 {
                    return boundaries;
                }
                let prev_b = if boundaries.len() >= 2 {
                    boundaries[boundaries.len() - 2]
                } else {
                    WrapBoundary {
                        run_ix: 0,
                        glyph_ix: 0,
                    }
                };
                let prev_x = if boundaries.len() >= 2 {
                    self.glyph_x(prev_b)
                } else {
                    px(0.)
                };
                let candidates = self.collect_break_candidates(text);
                if let Some(&(cand_b, _)) = candidates.iter().rev().find(|&&(cand_b, cand_x)| {
                    cand_b > prev_b
                        && cand_b < last_b
                        && self.width - cand_x <= wrap_width
                        && cand_x - prev_x >= wrap_width * 0.45
                }) {
                    *boundaries.last_mut().unwrap() = cand_b;
                }
                boundaries
            }
        }
    }
}

/// A line of text that has been wrapped to fit a given width
#[derive(Default, Debug)]
pub struct WrappedLineLayout {
    /// The line layout, pre-wrapping.
    pub unwrapped_layout: Arc<LineLayout>,

    /// The boundaries at which the line was wrapped
    pub wrap_boundaries: SmallVec<[WrapBoundary; 1]>,

    /// The width of the line, if it was wrapped
    pub wrap_width: Option<Pixels>,
}

/// A boundary at which a line was wrapped
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct WrapBoundary {
    /// The index in the run just before the line was wrapped
    pub run_ix: usize,
    /// The index of the glyph just before the line was wrapped
    pub glyph_ix: usize,
}

impl WrappedLineLayout {
    /// The length of the underlying text, in utf8 bytes.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.unwrapped_layout.len
    }

    /// The width of this line, in pixels, whether or not it was wrapped.
    pub fn width(&self) -> Pixels {
        self.wrap_width
            .unwrap_or(Pixels::MAX)
            .min(self.unwrapped_layout.width)
    }

    /// The size of the whole wrapped text, for the given line_height.
    /// can span multiple lines if there are multiple wrap boundaries.
    pub fn size(&self, line_height: Pixels) -> Size<Pixels> {
        Size {
            width: self.width(),
            height: line_height * (self.wrap_boundaries.len() + 1),
        }
    }

    /// The ascent of a line in this layout
    pub fn ascent(&self) -> Pixels {
        self.unwrapped_layout.ascent
    }

    /// The descent of a line in this layout
    pub fn descent(&self) -> Pixels {
        self.unwrapped_layout.descent
    }

    /// The wrap boundaries in this layout
    pub fn wrap_boundaries(&self) -> &[WrapBoundary] {
        &self.wrap_boundaries
    }

    /// The font size of this layout
    pub fn font_size(&self) -> Pixels {
        self.unwrapped_layout.font_size
    }

    /// The runs in this layout, sans wrapping
    pub fn runs(&self) -> &[ShapedRun] {
        &self.unwrapped_layout.runs
    }

    /// The index corresponding to a given position in this layout for the given line height.
    ///
    /// See also [`Self::closest_index_for_position`].
    pub fn index_for_position(
        &self,
        position: Point<Pixels>,
        line_height: Pixels,
    ) -> Result<usize, usize> {
        self._index_for_position(position, line_height, false)
    }

    /// The closest index to a given position in this layout for the given line height.
    ///
    /// Closest means the character boundary closest to the given position.
    ///
    /// See also [`LineLayout::closest_index_for_x`].
    pub fn closest_index_for_position(
        &self,
        position: Point<Pixels>,
        line_height: Pixels,
    ) -> Result<usize, usize> {
        self._index_for_position(position, line_height, true)
    }

    fn _index_for_position(
        &self,
        mut position: Point<Pixels>,
        line_height: Pixels,
        closest: bool,
    ) -> Result<usize, usize> {
        let wrapped_line_ix = (position.y / line_height) as usize;

        let wrapped_line_start_index;
        let wrapped_line_start_x;
        if wrapped_line_ix > 0 {
            let Some(line_start_boundary) = self.wrap_boundaries.get(wrapped_line_ix - 1) else {
                return Err(0);
            };
            let run = &self.unwrapped_layout.runs[line_start_boundary.run_ix];
            let glyph = &run.glyphs[line_start_boundary.glyph_ix];
            wrapped_line_start_index = glyph.index;
            wrapped_line_start_x = glyph.position.x;
        } else {
            wrapped_line_start_index = 0;
            wrapped_line_start_x = Pixels::ZERO;
        };

        let wrapped_line_end_index;
        let wrapped_line_end_x;
        if wrapped_line_ix < self.wrap_boundaries.len() {
            let next_wrap_boundary_ix = wrapped_line_ix;
            let next_wrap_boundary = self.wrap_boundaries[next_wrap_boundary_ix];
            let run = &self.unwrapped_layout.runs[next_wrap_boundary.run_ix];
            let glyph = &run.glyphs[next_wrap_boundary.glyph_ix];
            wrapped_line_end_index = glyph.index;
            wrapped_line_end_x = glyph.position.x;
        } else {
            wrapped_line_end_index = self.unwrapped_layout.len;
            wrapped_line_end_x = self.unwrapped_layout.width;
        };

        let mut position_in_unwrapped_line = position;
        position_in_unwrapped_line.x += wrapped_line_start_x;
        if position_in_unwrapped_line.x < wrapped_line_start_x {
            Err(wrapped_line_start_index)
        } else if position_in_unwrapped_line.x >= wrapped_line_end_x {
            Err(wrapped_line_end_index)
        } else {
            if closest {
                Ok(self
                    .unwrapped_layout
                    .closest_index_for_x(position_in_unwrapped_line.x))
            } else {
                Ok(self
                    .unwrapped_layout
                    .index_for_x(position_in_unwrapped_line.x)
                    .unwrap())
            }
        }
    }

    /// Returns the pixel position for the given byte index.
    pub fn position_for_index(&self, index: usize, line_height: Pixels) -> Option<Point<Pixels>> {
        let mut line_start_ix = 0;
        let mut line_end_indices = self
            .wrap_boundaries
            .iter()
            .map(|wrap_boundary| {
                let run = &self.unwrapped_layout.runs[wrap_boundary.run_ix];
                let glyph = &run.glyphs[wrap_boundary.glyph_ix];
                glyph.index
            })
            .chain([self.len()])
            .enumerate();
        for (ix, line_end_ix) in line_end_indices {
            let line_y = ix as f32 * line_height;
            if index < line_start_ix {
                break;
            } else if index > line_end_ix {
                line_start_ix = line_end_ix;
                continue;
            } else {
                let line_start_x = self.unwrapped_layout.x_for_index(line_start_ix);
                let x = self.unwrapped_layout.x_for_index(index) - line_start_x;
                return Some(point(x, line_y));
            }
        }

        None
    }
}

pub(crate) struct LineLayoutCache {
    previous_frame: Mutex<FrameCache>,
    current_frame: RwLock<FrameCache>,
    platform_text_system: Arc<dyn PlatformTextSystem>,
}

#[derive(Default)]
struct FrameCache {
    lines: FxHashMap<Arc<CacheKey>, Arc<LineLayout>>,
    wrapped_lines: FxHashMap<Arc<CacheKey>, Arc<WrappedLineLayout>>,
    used_lines: Vec<Arc<CacheKey>>,
    used_wrapped_lines: Vec<Arc<CacheKey>>,
}

#[derive(Clone, Default)]
pub(crate) struct LineLayoutIndex {
    lines_index: usize,
    wrapped_lines_index: usize,
}

impl LineLayoutCache {
    pub fn new(platform_text_system: Arc<dyn PlatformTextSystem>) -> Self {
        Self {
            previous_frame: Mutex::default(),
            current_frame: RwLock::default(),
            platform_text_system,
        }
    }

    pub fn layout_index(&self) -> LineLayoutIndex {
        let frame = self.current_frame.read();
        LineLayoutIndex {
            lines_index: frame.used_lines.len(),
            wrapped_lines_index: frame.used_wrapped_lines.len(),
        }
    }

    pub fn reuse_layouts(&self, range: Range<LineLayoutIndex>) {
        let mut previous_frame = &mut *self.previous_frame.lock();
        let mut current_frame = &mut *self.current_frame.write();

        for key in &previous_frame.used_lines[range.start.lines_index..range.end.lines_index] {
            if let Some((key, line)) = previous_frame.lines.remove_entry(key) {
                current_frame.lines.insert(key, line);
            }
            current_frame.used_lines.push(key.clone());
        }

        for key in &previous_frame.used_wrapped_lines
            [range.start.wrapped_lines_index..range.end.wrapped_lines_index]
        {
            if let Some((key, line)) = previous_frame.wrapped_lines.remove_entry(key) {
                current_frame.wrapped_lines.insert(key, line);
            }
            current_frame.used_wrapped_lines.push(key.clone());
        }
    }

    pub fn truncate_layouts(&self, index: LineLayoutIndex) {
        let mut current_frame = &mut *self.current_frame.write();
        current_frame.used_lines.truncate(index.lines_index);
        current_frame
            .used_wrapped_lines
            .truncate(index.wrapped_lines_index);
    }

    pub fn finish_frame(&self) {
        let mut prev_frame = self.previous_frame.lock();
        let mut curr_frame = self.current_frame.write();
        std::mem::swap(&mut *prev_frame, &mut *curr_frame);
        curr_frame.lines.clear();
        curr_frame.wrapped_lines.clear();
        curr_frame.used_lines.clear();
        curr_frame.used_wrapped_lines.clear();
    }

    pub fn layout_wrapped_line<Text>(
        &self,
        text: Text,
        font_size: Pixels,
        runs: &[FontRun],
        wrap_width: Option<Pixels>,
        max_lines: Option<usize>,
        text_wrap: TextWrap,
    ) -> Arc<WrappedLineLayout>
    where
        Text: AsRef<str>,
        SharedString: From<Text>,
    {
        let key = &CacheKeyRef {
            text: text.as_ref(),
            font_size,
            runs,
            wrap_width,
            force_width: None,
            max_lines,
            text_wrap,
        } as &dyn AsCacheKeyRef;

        let current_frame = self.current_frame.upgradable_read();
        if let Some(layout) = current_frame.wrapped_lines.get(key) {
            return layout.clone();
        }

        let previous_frame_entry = self.previous_frame.lock().wrapped_lines.remove_entry(key);
        if let Some((key, layout)) = previous_frame_entry {
            let mut current_frame = RwLockUpgradableReadGuard::upgrade(current_frame);
            current_frame
                .wrapped_lines
                .insert(key.clone(), layout.clone());
            current_frame.used_wrapped_lines.push(key);
            layout
        } else {
            drop(current_frame);
            let text = SharedString::from(text);
            let unwrapped_layout = self.layout_line::<&SharedString>(&text, font_size, runs, None);
            let wrap_boundaries = if let Some(wrap_width) = wrap_width {
                unwrapped_layout.compute_wrap_boundaries(
                    text.as_ref(),
                    wrap_width,
                    max_lines,
                    text_wrap,
                )
            } else {
                SmallVec::new()
            };
            let layout = Arc::new(WrappedLineLayout {
                unwrapped_layout,
                wrap_boundaries,
                wrap_width,
            });
            let key = Arc::new(CacheKey {
                text,
                font_size,
                runs: SmallVec::from(runs),
                wrap_width,
                force_width: None,
                max_lines,
                text_wrap,
            });

            let mut current_frame = self.current_frame.write();
            current_frame
                .wrapped_lines
                .insert(key.clone(), layout.clone());
            current_frame.used_wrapped_lines.push(key);

            layout
        }
    }

    pub fn layout_line<Text>(
        &self,
        text: Text,
        font_size: Pixels,
        runs: &[FontRun],
        force_width: Option<Pixels>,
    ) -> Arc<LineLayout>
    where
        Text: AsRef<str>,
        SharedString: From<Text>,
    {
        let key = &CacheKeyRef {
            text: text.as_ref(),
            font_size,
            runs,
            wrap_width: None,
            force_width,
            max_lines: None,
            text_wrap: TextWrap::Normal,
        } as &dyn AsCacheKeyRef;

        let current_frame = self.current_frame.upgradable_read();
        if let Some(layout) = current_frame.lines.get(key) {
            return layout.clone();
        }

        let mut current_frame = RwLockUpgradableReadGuard::upgrade(current_frame);
        if let Some((key, layout)) = self.previous_frame.lock().lines.remove_entry(key) {
            current_frame.lines.insert(key.clone(), layout.clone());
            current_frame.used_lines.push(key);
            layout
        } else {
            let text = SharedString::from(text);
            let mut layout = self
                .platform_text_system
                .layout_line(&text, font_size, runs);

            if let Some(force_width) = force_width {
                let mut glyph_pos = 0;
                for run in layout.runs.iter_mut() {
                    for glyph in run.glyphs.iter_mut() {
                        if (glyph.position.x - glyph_pos * force_width).abs() > px(1.) {
                            glyph.position.x = glyph_pos * force_width;
                        }
                        glyph_pos += 1;
                    }
                }
            }

            let key = Arc::new(CacheKey {
                text,
                font_size,
                runs: SmallVec::from(runs),
                wrap_width: None,
                force_width,
                max_lines: None,
                text_wrap: TextWrap::Normal,
            });
            let layout = Arc::new(layout);
            current_frame.lines.insert(key.clone(), layout.clone());
            current_frame.used_lines.push(key);
            layout
        }
    }
}

/// A run of text with a single font.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct FontRun {
    pub(crate) len: usize,
    pub(crate) font_id: FontId,
}

trait AsCacheKeyRef {
    fn as_cache_key_ref(&self) -> CacheKeyRef<'_>;
}

#[derive(Clone, Debug, Eq)]
struct CacheKey {
    text: SharedString,
    font_size: Pixels,
    runs: SmallVec<[FontRun; 1]>,
    wrap_width: Option<Pixels>,
    force_width: Option<Pixels>,
    max_lines: Option<usize>,
    text_wrap: TextWrap,
}

#[derive(Copy, Clone, PartialEq, Eq, Hash)]
struct CacheKeyRef<'a> {
    text: &'a str,
    font_size: Pixels,
    runs: &'a [FontRun],
    wrap_width: Option<Pixels>,
    force_width: Option<Pixels>,
    max_lines: Option<usize>,
    text_wrap: TextWrap,
}

impl PartialEq for dyn AsCacheKeyRef + '_ {
    fn eq(&self, other: &dyn AsCacheKeyRef) -> bool {
        self.as_cache_key_ref() == other.as_cache_key_ref()
    }
}

impl Eq for dyn AsCacheKeyRef + '_ {}

impl Hash for dyn AsCacheKeyRef + '_ {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_cache_key_ref().hash(state)
    }
}

impl AsCacheKeyRef for CacheKey {
    fn as_cache_key_ref(&self) -> CacheKeyRef<'_> {
        CacheKeyRef {
            text: &self.text,
            font_size: self.font_size,
            runs: self.runs.as_slice(),
            wrap_width: self.wrap_width,
            force_width: self.force_width,
            max_lines: self.max_lines,
            text_wrap: self.text_wrap,
        }
    }
}

impl PartialEq for CacheKey {
    fn eq(&self, other: &Self) -> bool {
        self.as_cache_key_ref().eq(&other.as_cache_key_ref())
    }
}

impl Hash for CacheKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_cache_key_ref().hash(state);
    }
}

impl<'a> Borrow<dyn AsCacheKeyRef + 'a> for Arc<CacheKey> {
    fn borrow(&self) -> &(dyn AsCacheKeyRef + 'a) {
        self.as_ref() as &dyn AsCacheKeyRef
    }
}

impl AsCacheKeyRef for CacheKeyRef<'_> {
    fn as_cache_key_ref(&self) -> CacheKeyRef<'_> {
        *self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a synthetic monospace-ish `LineLayout` where CJK/fullwidth chars are `14px`
    /// and ASCII/Latin chars are `8px` (`U+200B`/`U+2060` dropped like CoreText).
    fn synth_layout(text: &str) -> LineLayout {
        let mut glyphs = Vec::new();
        let mut x = 0.0f32;
        for (byte_ix, ch) in text.char_indices() {
            if matches!(ch, '\u{200B}' | '\u{2060}') {
                continue;
            }
            let adv = if ch.is_ascii() || matches!(ch, '\u{00A0}' | '\u{202F}') {
                8.0
            } else {
                14.0
            };
            glyphs.push(ShapedGlyph {
                id: GlyphId(0),
                position: point(px(x), px(0.)),
                index: byte_ix,
                is_emoji: false,
            });
            x += adv;
        }
        LineLayout {
            font_size: px(14.),
            width: px(x),
            ascent: px(12.),
            descent: px(3.),
            runs: vec![ShapedRun {
                font_id: FontId(0),
                glyphs,
            }],
            len: text.len(),
        }
    }

    fn wrapped_lines(text: &str, width: f32, wrap: TextWrap) -> Vec<String> {
        let layout = synth_layout(text);
        let boundaries = layout.compute_wrap_boundaries(text, px(width), None, wrap);
        let mut out = Vec::new();
        let mut start = 0usize;
        for b in boundaries {
            let end = layout.runs[b.run_ix].glyphs[b.glyph_ix].index;
            out.push(text[start..end].replace('\u{200B}', ""));
            start = end;
        }
        out.push(text[start..].replace('\u{200B}', ""));
        out
    }

    #[test]
    fn kinsoku_keeps_closing_off_line_start_and_opening_off_line_end() {
        // 5 fullwidth chars = 70px; width = 70px should NOT put '。' at start of line 2.
        let lines = wrapped_lines("语音输入完成了。", 70.0, TextWrap::Normal);
        assert!(
            !lines[1].starts_with('。'),
            "closing punctuation must not start line: {lines:?}"
        );

        // Opening bracket '「' at end of line 1 must move to line 2 with its following char.
        let lines2 = wrapped_lines("请点击「开始」按钮", 56.0, TextWrap::Normal);
        assert!(
            !lines2[0].ends_with('「'),
            "opening bracket must not strand at line end: {lines2:?}"
        );
    }

    #[test]
    fn nbsp_and_nnbsp_never_break_number_unit_pairs() {
        let lines = wrapped_lines("Latency is 500\u{00A0}ms now", 120.0, TextWrap::Normal);
        assert!(
            lines.iter().any(|l| l.contains("500\u{00A0}ms")),
            "U+00A0 pair split across lines: {lines:?}"
        );
        let lines_fr = wrapped_lines("Total 1\u{202F}234 mots", 90.0, TextWrap::Normal);
        assert!(
            lines_fr.iter().any(|l| l.contains("1\u{202F}234")),
            "U+202F pair split across lines: {lines_fr:?}"
        );
    }

    #[test]
    fn zwsp_restricts_chinese_heading_breaks_to_word_boundaries() {
        // With BudouX ZWSP between phrases: 首次\u{200B}设置：\u{200B}信任\u{200B}此电脑
        // At 84px (6 CJK chars): without ZWSP it would split after '信'; with ZWSP it breaks before '信任'.
        let text = "首次\u{200B}设置：\u{200B}信任\u{200B}此电脑";
        let lines = wrapped_lines(text, 84.0, TextWrap::Balance);
        assert_eq!(lines, vec!["首次设置：", "信任此电脑"]);
    }

    #[test]
    fn balance_evens_heading_lines_and_pretty_avoids_orphan_word() {
        let greedy = wrapped_lines("Configure cloud sync keys", 170.0, TextWrap::Normal);
        let balanced = wrapped_lines("Configure cloud sync keys", 170.0, TextWrap::Balance);
        assert_eq!(greedy.len(), 2);
        assert_eq!(balanced.len(), 2);
        assert!(
            balanced[1].len() > greedy[1].len(),
            "balanced should pull a word down for even lines: greedy={greedy:?} balanced={balanced:?}"
        );

        let para = "Audio stays on this device unless you choose to sync it now.";
        let greedy_p = wrapped_lines(para, 445.0, TextWrap::Normal);
        let pretty_p = wrapped_lines(para, 445.0, TextWrap::Pretty);
        assert_eq!(greedy_p.len(), 2);
        assert_eq!(pretty_p.len(), 2);
        assert!(
            pretty_p[1].trim().len() > greedy_p[1].trim().len(),
            "pretty should avoid lone trailing word: greedy={greedy_p:?} pretty={pretty_p:?}"
        );

        // Sentinel `Some(usize::MAX)` from unclamped callers must still apply Balance/Pretty.
        let balanced_sentinel = synth_layout("Configure cloud sync keys")
            .compute_wrap_boundaries("Configure cloud sync keys", px(170.0), Some(usize::MAX), TextWrap::Balance);
        let balanced_none = synth_layout("Configure cloud sync keys")
            .compute_wrap_boundaries("Configure cloud sync keys", px(170.0), None, TextWrap::Balance);
        assert_eq!(balanced_sentinel, balanced_none);
    }
}
