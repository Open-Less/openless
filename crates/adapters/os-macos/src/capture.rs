use crate::{Accessibility, Document, editor};
use openless_dictation_contract::*;
use openless_values::{AudioFrame, BoxFuture, SessionId};
use std::{
    collections::HashMap,
    fs::File,
    io::BufWriter,
    path::PathBuf,
    sync::{Arc, Mutex},
};

unsafe extern "C" {
    fn ol_mute(restore: u32) -> u32;
    fn ol_insertion(restore: bool, paste: bool);
}
struct Output(u32);
impl Drop for Output {
    fn drop(&mut self) {
        unsafe { ol_mute(self.0) };
    }
}

#[derive(Default)]
struct Live {
    _mute: Option<Output>,
    archive: HashMap<bool, hound::WavWriter<BufWriter<File>>>,
}
pub struct Capture {
    document: Arc<Document<Accessibility>>,
    cache: PathBuf,
    live: Mutex<HashMap<SessionId, Live>>,
}
impl Capture {
    pub fn supports_noise_filter(algorithm: NoiseAlgorithm) -> bool {
        matches!(algorithm, NoiseAlgorithm::Off | NoiseAlgorithm::Spectral)
    }
    pub fn new(document: Arc<Document<Accessibility>>, cache: PathBuf) -> Self {
        Self {
            document,
            cache,
            live: Default::default(),
        }
    }
}

impl CaptureEffects for Capture {
    fn apply(&self, effect: HostEffect) -> BoxFuture<'_, Result<(), AudioError>> {
        Box::pin(async move {
            match effect {
                HostEffect::BeginCapture {
                    session,
                    mute,
                    cue,
                    insertion,
                    ..
                } => {
                    if crate::isolated() {
                        return Err(AudioError::PermissionDenied);
                    }
                    unsafe {
                        ol_insertion(
                            insertion.restore_clipboard,
                            insertion.mode == InsertionMode::Paste,
                        )
                    }
                    if cue {
                        crate::cue()
                    }
                    let lease = if mute {
                        match unsafe { ol_mute(0) } {
                            0 => return Err(AudioError::DeviceLost),
                            u32::MAX => None,
                            n => Some(Output(n)),
                        }
                    } else {
                        None
                    };
                    self.live
                        .lock()
                        .map_err(|_| AudioError::Interrupted)?
                        .insert(
                            session,
                            Live {
                                _mute: lease,
                                ..Default::default()
                            },
                        );
                    Ok(())
                }
                HostEffect::EndCapture { session, cue } => {
                    self.live
                        .lock()
                        .map_err(|_| AudioError::Interrupted)?
                        .remove(&session);
                    if cue && !crate::isolated() {
                        crate::cue()
                    }
                    Ok(())
                }
                HostEffect::AutoEnter { edit, delay_ms } => {
                    editor::auto_enter(&self.document, edit, delay_ms).await
                }
            }
        })
    }
    fn archive(
        &self,
        session: SessionId,
        processed: bool,
        frame: AudioFrame,
    ) -> Result<(), AudioError> {
        use std::os::unix::fs::OpenOptionsExt;
        let mut live = self.live.lock().map_err(|_| AudioError::Interrupted)?;
        let session_archive = &mut live
            .get_mut(&session)
            .ok_or(AudioError::Interrupted)?
            .archive;
        let writer = match session_archive.entry(processed) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                std::fs::create_dir_all(&self.cache).map_err(|_| AudioError::Interrupted)?;
                let kind = if processed { "processed" } else { "raw" };
                let file = File::options()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(self.cache.join(format!("{}-{kind}.wav", session.0)))
                    .map_err(|_| AudioError::Interrupted)?;
                let spec = hound::WavSpec {
                    channels: frame.channels.get(),
                    sample_rate: frame.sample_rate.get(),
                    bits_per_sample: 16,
                    sample_format: hound::SampleFormat::Int,
                };
                entry.insert(
                    hound::WavWriter::new(BufWriter::new(file), spec)
                        .map_err(|_| AudioError::Interrupted)?,
                )
            }
        };
        for sample in frame.samples {
            writer
                .write_sample((sample * 32768.) as i16)
                .map_err(|_| AudioError::Interrupted)?
        }
        Ok(())
    }
    fn cancel_echo(
        &self,
        _: SessionId,
        reference: &[i16],
        pcm: &mut [i16],
    ) -> Result<(), AudioError> {
        if reference.len() != pcm.len() {
            return Err(AudioError::UnsupportedFormat);
        }
        let energy = reference
            .iter()
            .map(|&r| f64::from(r).powi(2))
            .sum::<f64>()
            .max(1.);
        let correlation = reference
            .iter()
            .zip(&*pcm)
            .map(|(&r, &s)| f64::from(s) * f64::from(r))
            .sum::<f64>();
        let gain = (correlation / energy).clamp(-1., 1.);
        for (s, &r) in pcm.iter_mut().zip(reference) {
            *s = (f64::from(*s) - f64::from(r) * gain) as i16
        }
        Ok(())
    }
    fn filter(
        &self,
        _: SessionId,
        algorithm: NoiseAlgorithm,
        strength: u8,
        pcm: &mut [i16],
    ) -> Result<(), AudioError> {
        if !Self::supports_noise_filter(algorithm) {
            return Err(AudioError::UnsupportedFormat);
        }
        if algorithm == NoiseAlgorithm::Off {
            return Ok(());
        }
        for s in pcm {
            let gain = (f32::from(*s).abs() / (1. + f32::from(strength) * 4.)).min(1.);
            *s = (f32::from(*s) * gain) as i16
        }
        Ok(())
    }
}
