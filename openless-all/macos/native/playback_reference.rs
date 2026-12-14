//! Playback-only capture, separate from the primary microphone backend.
use super::{CaptureDiagnostics, RecorderError};
use openless_core::ReferenceAudioBuffer;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Instant;

#[path = "playback_reference_macos.rs"]
mod macos;

pub(super) use macos::{start, PlaybackReference};
