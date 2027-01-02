//! A single worker per visible movie. Requests target presentation time, so a
//! slow compositor skips intermediate output without accumulating frame buffers.
extern crate image;
extern crate mp4;
extern crate openh264;

use super::*;
use crate::std::{io::Cursor, sync::atomic::AtomicBool, vec};
use openh264::{
    OpenH264API,
    decoder::{Decoder, DecoderConfig, Flush},
    formats::YUVSource,
};

pub(super) struct Frame {
    pub at: u64,
    pub until: u64,
    pub duration: u64,
    pub pixels: Arc<gpui::RenderImage>,
}

fn source(clip: TutorialClip) -> &'static [u8] {
    match clip {
        TutorialClip::Shortcut => {
            crate::std::include_bytes!("../../../../../../shared/assets/desktop/guide/shortcut.mp4")
        }
        TutorialClip::Advanced => {
            crate::std::include_bytes!("../../../../../../shared/assets/desktop/guide/advanced.mp4")
        }
        TutorialClip::Materials => crate::std::include_bytes!(
            "../../../../../../shared/assets/desktop/guide/materials.mp4"
        ),
    }
}

fn decoder() -> Option<Decoder> {
    Decoder::with_api_config(
        OpenH264API::from_source(),
        DecoderConfig::new().flush_after_decode(Flush::NoFlush),
    )
    .ok()
}

struct Sample {
    bytes: Vec<u8>,
    sync: bool,
}

pub(super) struct Movie {
    stream: Vec<Sample>,
    times: Vec<u64>,
    duration: u64,
    input: usize,
    output: usize,
    decoder: Decoder,
}

impl Movie {
    pub(super) fn open(clip: TutorialClip) -> Option<Self> {
        let bytes = source(clip);
        let mut reader =
            mp4::Mp4Reader::read_header(Cursor::new(bytes), bytes.len() as u64).ok()?;
        let track = reader
            .tracks()
            .values()
            .find(|t| matches!(t.media_type(), Ok(mp4::MediaType::H264)))?;
        let id = track.track_id();
        let scale = u64::from(track.timescale());
        let duration = track.duration().as_millis() as u64;
        let n = track.sample_count();
        if scale == 0 || duration == 0 || n == 0 || (track.width(), track.height()) != (960, 624) {
            return None;
        }
        let nal_width = 1 + track
            .trak
            .mdia
            .minf
            .stbl
            .stsd
            .avc1
            .as_ref()?
            .avcc
            .length_size_minus_one as usize;
        let mut header = Vec::new();
        for config in [
            track.sequence_parameter_set().ok()?,
            track.picture_parameter_set().ok()?,
        ] {
            header.extend([0, 0, 0, 1]);
            header.extend_from_slice(config);
        }
        let mut stream = Vec::with_capacity(n as usize);
        let mut times = Vec::with_capacity(n as usize);
        for i in 1..=n {
            let s = reader.read_sample(id, i).ok()??;
            let pts = s
                .start_time
                .saturating_add_signed(i64::from(s.rendering_offset));
            times.push(pts * 1000 / scale);
            let mut bytes = if s.is_sync {
                header.clone()
            } else {
                Vec::new()
            };
            // MP4 stores length-prefixed NAL units. OpenH264 expects Annex B.
            let mut rest = s.bytes.as_ref();
            while !rest.is_empty() {
                let (size, data) = rest.split_at_checked(nal_width)?;
                let len = size.iter().fold(0usize, |n, b| (n << 8) + usize::from(*b));
                let (unit, next) = data.split_at_checked(len)?;
                bytes.extend([0, 0, 0, 1]);
                bytes.extend_from_slice(unit);
                rest = next;
            }
            stream.push(Sample {
                bytes,
                sync: s.is_sync,
            });
        }
        times.sort_unstable();
        let origin = times[0];
        for t in &mut times {
            *t -= origin
        }
        Some(Self {
            stream,
            times,
            duration,
            input: 0,
            output: 0,
            decoder: decoder()?,
        })
    }
    pub(super) fn seek(&mut self, at: u64, done: &AtomicBool) -> Option<Frame> {
        let target = self.times.partition_point(|&ts| ts <= at).saturating_sub(1);
        let key = self.stream[..=target].iter().rposition(|p| p.sync)?;
        if target < self.output || key > self.input {
            self.input = key;
            self.output = key;
            self.decoder = decoder()?;
        }
        let image = loop {
            if done.load(Ordering::Acquire) {
                return None;
            }
            if self.input == self.stream.len() {
                let delayed = self.decoder.flush_remaining().ok()?;
                let last = delayed.get(target.checked_sub(self.output)?)?;
                self.output = target + 1;
                break pixels(last)?;
            }
            let packet = &self.stream[self.input];
            self.input += 1;
            if let Some(picture) = self.decoder.decode(&packet.bytes).ok()? {
                self.output += 1;
                if self.output > target {
                    break pixels(&picture)?;
                }
            }
        };
        Some(Frame {
            at: self.times[target],
            until: self.times.get(target + 1).copied().unwrap_or(self.duration),
            duration: self.duration,
            pixels: image,
        })
    }
}

fn pixels(frame: &openh264::decoder::DecodedYUV<'_>) -> Option<Arc<gpui::RenderImage>> {
    let (width, height) = frame.dimensions();
    if (width, height) != (960, 624) {
        return None;
    }
    let mut data = vec![0; width * height * 4];
    frame.write_rgba8(&mut data);
    for px in data.as_chunks_mut::<4>().0 {
        px.swap(0, 2)
    }
    let bitmap = image::RgbaImage::from_raw(width as u32, height as u32, data)?;
    Some(Arc::new(gpui::RenderImage::new(vec![image::Frame::new(
        bitmap,
    )])))
}
