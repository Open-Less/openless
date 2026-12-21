//! Pure-Rust WASAPI packet, COM-init classification, release-guard, and notification
//! state logic. Kept free of `windows` crate types so the exact production logic is
//! unit-tested on non-Windows hosts (macOS/Linux) as well as compiled into WASAPI on Windows.

use std::mem::{align_of, size_of};

use crate::{Data, Error, ErrorKind, InputCallbackInfo, InputStreamTimestamp, SampleFormat};

/// Raw Win32 HRESULT constants verified against `windows::Win32::Foundation` on Windows.
pub(crate) const HRESULT_S_OK: i32 = 0x0000_0000_u32 as i32;
pub(crate) const HRESULT_S_FALSE: i32 = 0x0000_0001_u32 as i32;
pub(crate) const HRESULT_RPC_E_CHANGED_MODE: i32 = 0x8001_0106_u32 as i32;

/// Raw `_AUDCLNT_BUFFERFLAGS` bit values verified against `windows::Win32::Media::Audio` on Windows.
pub(crate) const CAPTURE_FLAG_DATA_DISCONTINUITY: u32 = 0x1;
pub(crate) const CAPTURE_FLAG_SILENT: u32 = 0x2;

/// Atomic notification bits set by `IMMNotificationClient` callbacks and drained by the worker.
pub(crate) const NOTIFY_DEFAULT_CHANGED: u8 = 0x1;
pub(crate) const NOTIFY_AVAILABILITY_CHANGED: u8 = 0x2;

// Ensure `CaptureScratch`'s `u64` backing meets the alignment of every CPAL sample type.
const _: () = assert!(align_of::<u64>() >= align_of::<f64>());
const _: () = assert!(align_of::<u64>() >= align_of::<i64>());
const _: () = assert!(align_of::<u64>() >= align_of::<crate::I24>());
const _: () = assert!(align_of::<u64>() >= align_of::<crate::U24>());

/// Classification of a `CoInitializeEx` return code.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ComInitOutcome {
    /// `S_OK` or `S_FALSE`: the caller acquired a COM initialization count on this thread
    /// and must call `CoUninitialize` when the thread-local guard drops.
    OwnedApartment,
    /// `RPC_E_CHANGED_MODE`: another library already initialized this thread with a different
    /// COM concurrency model (e.g. MTA). Reuse that apartment and never call `CoUninitialize`.
    ReuseExistingApartment,
}

/// Classifies the raw HRESULT returned by `CoInitializeEx`.
///
/// Per Microsoft's `CoInitializeEx` documentation:
/// - `S_OK` / `S_FALSE` (`hr >= 0`): succeeded; must be balanced by `CoUninitialize`.
/// - `RPC_E_CHANGED_MODE`: thread already has an active COM apartment; reuse without uninit.
/// - Any other failure (`hr < 0`): initialization failed; must not call `CoUninitialize`.
pub(crate) fn classify_coinit_hresult(hr: i32) -> Result<ComInitOutcome, i32> {
    if hr >= 0 {
        Ok(ComInitOutcome::OwnedApartment)
    } else if hr == HRESULT_RPC_E_CHANGED_MODE {
        Ok(ComInitOutcome::ReuseExistingApartment)
    } else {
        Err(hr)
    }
}

/// Resolves drained `IMMNotificationClient` notification flags on the audio worker thread.
///
/// Running `check_has_default` on the worker thread instead of inside Windows's
/// `IMMNotificationClient` callbacks avoids calling `IMMDeviceEnumerator` or performing a
/// final MMDevice `Release()` inside notification callbacks (which Microsoft forbids).
pub(crate) fn resolve_default_device_notification(
    flags: u8,
    check_has_default: impl FnOnce() -> bool,
) -> Option<ErrorKind> {
    if flags == 0 {
        return None;
    }
    let has_default = check_has_default();
    if (flags & NOTIFY_DEFAULT_CHANGED) != 0 {
        Some(if has_default {
            ErrorKind::StreamInvalidated
        } else {
            ErrorKind::DeviceNotAvailable
        })
    } else if (flags & NOTIFY_AVAILABILITY_CHANGED) != 0 && !has_default {
        Some(ErrorKind::DeviceNotAvailable)
    } else {
        None
    }
}

/// Guarantees each acquired audio packet is released at most once, including on timestamp
/// errors, invalid-buffer errors, or panics in user code.
///
/// On normal completion, `finish()` disarms the guard before calling the release closure so
/// a release error does not trigger a second release on drop. On early exit or unwind, `Drop`
/// runs the closure with `aborted = true` (so render streams mark aborted packets silent).
pub(crate) struct BufferRelease<E, F: FnOnce(bool) -> Result<(), E>> {
    release: Option<F>,
}

impl<E, F: FnOnce(bool) -> Result<(), E>> BufferRelease<E, F> {
    pub(crate) fn new(release: F) -> Self {
        Self {
            release: Some(release),
        }
    }

    pub(crate) fn finish(mut self) -> Result<(), E> {
        // Disarm before calling into COM: an error must not cause a second release in Drop.
        self.release.take().unwrap()(false)
    }
}

impl<E, F: FnOnce(bool) -> Result<(), E>> Drop for BufferRelease<E, F> {
    fn drop(&mut self) {
        if let Some(release) = self.release.take() {
            let _ = release(true);
        }
    }
}

/// 8-byte aligned scratch buffer for WASAPI capture `AUDCLNT_BUFFERFLAGS_SILENT` equilibrium
/// synthesis and `I24` bit shifting.
pub(crate) struct CaptureScratch {
    words: Vec<u64>,
}

impl CaptureScratch {
    pub(crate) fn with_byte_capacity(byte_capacity: usize) -> Self {
        let word_count = byte_capacity.div_ceil(size_of::<u64>());
        Self {
            words: vec![0u64; word_count],
        }
    }

    fn ensure_bytes_mut(&mut self, byte_count: usize) -> &mut [u8] {
        let words_needed = byte_count.div_ceil(size_of::<u64>());
        if self.words.len() < words_needed {
            self.words.resize(words_needed, 0);
        }
        let ptr = self.words.as_mut_ptr().cast::<u8>();
        // SAFETY: `self.words` holds at least `words_needed * 8 >= byte_count` initialized bytes,
        // and `&mut self` grants exclusive access for the returned borrow.
        unsafe { std::slice::from_raw_parts_mut(ptr, byte_count) }
    }

    fn ensure_i32_mut(&mut self, sample_count: usize) -> &mut [i32] {
        let byte_count = sample_count * size_of::<i32>();
        let words_needed = byte_count.div_ceil(size_of::<u64>());
        if self.words.len() < words_needed {
            self.words.resize(words_needed, 0);
        }
        let ptr = self.words.as_mut_ptr().cast::<i32>();
        // SAFETY: `self.words` is 8-byte aligned (>= align_of::<i32>()) and holds at least
        // `words_needed * 8 >= sample_count * 4` initialized bytes.
        unsafe { std::slice::from_raw_parts_mut(ptr, sample_count) }
    }
}

/// Raw fields returned by a single `IAudioCaptureClient::GetBuffer` call.
pub(crate) struct RawCapturePacket {
    pub(crate) buffer: *mut u8,
    pub(crate) frames_available: u32,
    pub(crate) flags: u32,
    pub(crate) device_position: u64,
    pub(crate) qpc_position: u64,
}

/// Returns whether a capture packet indicates a real stream discontinuity (`ErrorKind::Xrun`).
///
/// The discontinuity flag is undefined on the first `GetBuffer` after `Start` where
/// `device_position == 0`.
pub(crate) fn is_capture_discontinuity(device_position: u64, flags: u32) -> bool {
    device_position != 0 && (flags & CAPTURE_FLAG_DATA_DISCONTINUITY) != 0
}

/// Prepares a CPAL [`Data`] buffer for a single acquired WASAPI capture packet.
///
/// # Safety
/// - When `(flags & CAPTURE_FLAG_SILENT) != 0`, `raw_buffer` is never read or dereferenced
///   (it may be null or invalid).
/// - When `(flags & CAPTURE_FLAG_SILENT) == 0` and `raw_buffer` is non-null, `raw_buffer` must
///   point to `frames_available * bytes_per_frame` readable bytes properly aligned for
///   `sample_format` (except `I24`, which is copied bytewise) and remain valid while the
///   returned [`Data`] is used.
/// - The returned [`Data`] must not outlive `scratch` or `raw_buffer`.
pub(crate) unsafe fn prepare_capture_packet(
    raw_buffer: *mut u8,
    frames_available: u32,
    bytes_per_frame: u16,
    flags: u32,
    sample_format: SampleFormat,
    scratch: &mut CaptureScratch,
) -> Result<Data, Error> {
    let byte_count = (frames_available as usize)
        .checked_mul(bytes_per_frame as usize)
        .ok_or_else(|| {
            Error::with_message(ErrorKind::BackendError, "WASAPI capture packet size overflow")
        })?;
    let sample_size = sample_format.sample_size();
    if byte_count == 0 || sample_size == 0 || byte_count % sample_size != 0 {
        return Err(Error::with_message(
            ErrorKind::BackendError,
            "WASAPI capture packet size is not aligned to sample format",
        ));
    }
    let sample_count = byte_count / sample_size;

    let data_ptr: *mut () = if (flags & CAPTURE_FLAG_SILENT) != 0 {
        // Per Microsoft's IAudioCaptureClient::GetBuffer docs, AUDCLNT_BUFFERFLAGS_SILENT
        // requires ignoring the raw buffer (which may be null or stale) and delivering silence
        // encoded as the format's equilibrium value.
        let dst = scratch.ensure_bytes_mut(byte_count);
        crate::host::equilibrium::fill_equilibrium(dst, sample_format);
        dst.as_mut_ptr().cast()
    } else {
        if raw_buffer.is_null() {
            return Err(Error::with_message(
                ErrorKind::BackendError,
                "WASAPI capture buffer pointer was null for non-silent packet",
            ));
        }
        if sample_format == SampleFormat::I24 {
            // WASAPI stores 24-bit PCM in the upper 24 bits of a 32-bit container.
            // Copy into scratch since the capture buffer is read-only.
            let src_bytes = std::slice::from_raw_parts(raw_buffer, byte_count);
            let dst = scratch.ensure_i32_mut(sample_count);
            #[allow(clippy::chunks_exact_to_as_chunks)]
            let src_chunks = src_bytes.chunks_exact(size_of::<i32>());
            for (dst_sample, src_chunk) in dst.iter_mut().zip(src_chunks) {
                // Arithmetic right shift preserves sign extension into the upper 8 bits.
                *dst_sample = i32::from_ne_bytes(src_chunk.try_into().unwrap()) >> 8;
            }
            dst.as_mut_ptr().cast()
        } else {
            raw_buffer.cast()
        }
    };

    Ok(Data::from_parts(data_ptr, sample_count, sample_format))
}

/// Drains all currently queued WASAPI capture packets until `GetNextPacketSize` or
/// `GetBuffer` reports zero frames (`AUDCLNT_S_BUFFER_EMPTY`), or an error occurs.
///
/// # Safety
/// Same raw-buffer validity invariants as [`prepare_capture_packet`] apply to each
/// non-silent packet returned by `get_buffer`.
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn process_capture_packets(
    bytes_per_frame: u16,
    sample_format: SampleFormat,
    scratch: &mut CaptureScratch,
    mut next_packet_size: impl FnMut() -> Result<u32, Error>,
    mut get_buffer: impl FnMut() -> Result<RawCapturePacket, Error>,
    mut release_buffer: impl FnMut(u32) -> Result<(), Error>,
    mut make_timestamp: impl FnMut(u64) -> Result<InputStreamTimestamp, Error>,
    data_callback: &mut dyn FnMut(&Data, &InputCallbackInfo),
    mut emit_nonfatal_error: impl FnMut(Error),
) -> Result<(), Error> {
    loop {
        if next_packet_size()? == 0 {
            return Ok(());
        }

        let raw = get_buffer()?;

        // AUDCLNT_S_BUFFER_EMPTY is a success HRESULT, so windows-rs returns Ok(())
        // with frames_available == 0 without writing the data pointer or timestamps.
        // Do not inspect buffer/flags/timestamps or call ReleaseBuffer.
        if raw.frames_available == 0 {
            return Ok(());
        }

        let frames = raw.frames_available;
        let packet = BufferRelease::new(|_| release_buffer(frames));

        if is_capture_discontinuity(raw.device_position, raw.flags) {
            emit_nonfatal_error(ErrorKind::Xrun.into());
        }

        let timestamp = make_timestamp(raw.qpc_position)?;
        let data = prepare_capture_packet(
            raw.buffer,
            frames,
            bytes_per_frame,
            raw.flags,
            sample_format,
            scratch,
        )?;
        let info = InputCallbackInfo::new(timestamp);
        data_callback(&data, &info);

        packet.finish()?;
    }
}
