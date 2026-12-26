//! CoreAudio confirms mute changes asynchronously on the original device.

use super::{MuteState, MuteTracker};
use block2::RcBlock;
use core_foundation::base::TCFType;
use core_foundation::string::{CFString, CFStringRef};
use coreaudio_sys::{AudioBuffer, AudioBufferList};
use dispatch2::{DispatchQueue, DispatchQueueAttr, DispatchRetained};
use objc2_core_audio::{
    kAudioDevicePropertyDeviceIsAlive, kAudioDevicePropertyDeviceUID, kAudioDevicePropertyMute,
    kAudioDevicePropertyStreamConfiguration, kAudioHardwareBadPropertySizeError,
    kAudioHardwarePropertyDefaultOutputDevice, kAudioObjectPropertyElementMain,
    kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyScopeOutput, kAudioObjectSystemObject,
    kAudioObjectUnknown, AudioObjectAddPropertyListenerBlock, AudioObjectGetPropertyData,
    AudioObjectGetPropertyDataSize, AudioObjectHasProperty, AudioObjectID,
    AudioObjectIsPropertySettable, AudioObjectPropertyAddress, AudioObjectPropertyElement,
    AudioObjectPropertyScope, AudioObjectPropertySelector, AudioObjectRemovePropertyListenerBlock,
    AudioObjectSetPropertyData,
};
use std::ffi::c_void;
use std::mem::{align_of, offset_of, size_of};
use std::ptr::{self, NonNull};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver},
    Arc,
};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_millis(250);
const MAIN: AudioObjectPropertyElement = kAudioObjectPropertyElementMain;
const _: () = assert!(align_of::<usize>() >= align_of::<AudioBufferList>());
type ListenerBlock = RcBlock<dyn Fn(u32, NonNull<AudioObjectPropertyAddress>)>;

struct Control {
    element: AudioObjectPropertyElement,
    tracker: Arc<MuteTracker>,
    _listener: Listener,
    restore_sent: bool,
}

pub(crate) struct Mute {
    device: AudioObjectID,
    uid: String,
    lost: Arc<AtomicBool>,
    _alive_listener: Listener,
    controls: Vec<Control>,
    changed: Receiver<()>,
}

impl Mute {
    fn same_device(&self) -> bool {
        !self.lost.load(Ordering::Acquire)
            && is_device_alive(self.device)
            && device_uid(self.device).as_ref() == Some(&self.uid)
    }

    pub(crate) fn activate(cancelled: &impl Fn() -> bool) -> Result<Option<Self>, String> {
        if cancelled() {
            return Ok(None);
        }
        let device = default_output_device()?;
        let uid = device_uid(device).ok_or("CoreAudio output has no usable UID")?;
        let elements = if is_mute_settable(device, MAIN) {
            vec![MAIN]
        } else {
            (1..=output_channel_count(device).unwrap_or(2).min(64))
                .filter(|&element| is_mute_settable(device, element))
                .collect()
        };

        let queue =
            DispatchQueue::new("com.openless.desktop-audio.mute", DispatchQueueAttr::SERIAL);
        let (wake, changed) = mpsc::sync_channel(1);
        let lost = Arc::new(AtomicBool::new(false));
        let alive = {
            let lost = lost.clone();
            let wake = wake.clone();
            Listener::new(device, alive_address(), queue.clone(), move || {
                if !is_device_alive(device) {
                    lost.store(true, Ordering::Release);
                    let _ = wake.try_send(());
                }
            })?
        };
        let mut guard = Self {
            device,
            uid,
            lost,
            _alive_listener: alive,
            changed,
            controls: Vec::new(),
        };
        let deadline = Instant::now() + WAIT;
        for element in elements {
            if cancelled() {
                return Ok(None);
            }
            if !guard.same_device() || Instant::now() >= deadline {
                return Err("CoreAudio output changed or timed out".into());
            }
            if get_element_muted(device, element)? {
                continue;
            }

            let tracker = Arc::new(MuteTracker::new());
            let listener = {
                let tracker = tracker.clone();
                let wake = wake.clone();
                Listener::new(device, mute_address(element), queue.clone(), move || {
                    if let Ok(muted) = get_element_muted(device, element) {
                        // CoreAudio has no event-context GUID. This observer is
                        // scoped to this specific, initially unmuted control.
                        tracker.on_notify(muted, muted);
                    }
                    let _ = wake.try_send(());
                })?
            };
            if get_element_muted(device, element)? {
                continue;
            }
            if cancelled() {
                return Ok(None);
            }
            set_element_muted(device, element, true)?;
            guard.controls.push(Control {
                element,
                tracker,
                _listener: listener,
                restore_sent: false,
            });
        }
        if guard.controls.is_empty() {
            return Ok(None);
        }
        // A successful set only queues the write. Confirm the effective state
        // of every channel before the microphone starts.
        loop {
            if cancelled() {
                return Ok(None);
            }
            if !guard.same_device() {
                return Err("CoreAudio output was disconnected".into());
            }
            let mut ready = true;
            for control in &guard.controls {
                let muted = get_element_muted(device, control.element)?;
                if muted {
                    control.tracker.on_notify(true, true);
                }
                if control.tracker.state() == MuteState::Released {
                    return Err("Output mute changed during startup".into());
                }
                ready &= muted;
            }
            if ready {
                return Ok(Some(guard));
            }
            if !guard.wait(deadline) {
                return Err("CoreAudio did not confirm mute".into());
            }
        }
    }

    fn wait(&self, deadline: Instant) -> bool {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return false;
        };
        let _ = self
            .changed
            .recv_timeout(remaining.min(Duration::from_millis(12)));
        true
    }
}

impl Drop for Mute {
    fn drop(&mut self) {
        // Sweep all channels per pass. A single slow control must not consume
        // the rollback budget before the others have even received a restore.
        let deadline = Instant::now() + WAIT;
        while !self.controls.is_empty() && self.same_device() {
            let device = self.device;
            self.controls.retain_mut(|control| {
                let Ok(muted) = get_element_muted(device, control.element) else {
                    return true;
                };
                if control.tracker.state() == MuteState::Released {
                    return false;
                }
                if !muted {
                    // An unconfirmed request could still land after cancellation.
                    return !control.restore_sent && control.tracker.state() == MuteState::Pending;
                }
                if !control.restore_sent && control.tracker.should_restore(true, muted) {
                    if let Err(error) = set_element_muted(device, control.element, false) {
                        log::warn!("[audio-mute] restore output: {error}");
                        return false;
                    }
                    control.restore_sent = true;
                }
                true
            });
            if self.controls.is_empty() {
                return;
            }
            if !self.wait(deadline) {
                log::warn!("[audio-mute] CoreAudio did not confirm output restore");
                return;
            }
        }
    }
}

struct Listener {
    device: AudioObjectID,
    address: AudioObjectPropertyAddress,
    queue: DispatchRetained<DispatchQueue>,
    block: ListenerBlock,
}

// SAFETY: `Listener::new` bounds `F: Send + Sync + 'static`, so the heap-allocated
// `RcBlock` and its captures may be invoked on `queue` and released from any thread.
// `DispatchRetained<DispatchQueue>` is `Send + Sync`, and CoreAudio listener
// registration/unregistration is thread-safe.
unsafe impl Send for Listener {}

impl Listener {
    fn new<F>(
        device: AudioObjectID,
        address: AudioObjectPropertyAddress,
        queue: DispatchRetained<DispatchQueue>,
        handler: F,
    ) -> Result<Self, String>
    where
        F: Fn() + Send + Sync + 'static,
    {
        // The HAL may coalesce changes across channels. Always read the
        // registered property on our serial queue, never count callbacks.
        let block = RcBlock::new(move |_: u32, _: NonNull<AudioObjectPropertyAddress>| handler());
        // SAFETY: `address` is valid for this call, `queue` is retained by the HAL
        // until removed, and `block` is a heap `RcBlock` whose pointer stays identical
        // across `Block_copy` so `Drop` removes this exact registration.
        let status = unsafe {
            AudioObjectAddPropertyListenerBlock(
                device,
                NonNull::from(&address),
                Some(&*queue),
                RcBlock::as_ptr(&block),
            )
        };
        if status != 0 {
            return Err(format!(
                "observe CoreAudio property (device={device}): OSStatus({status})"
            ));
        }
        Ok(Self {
            device,
            address,
            queue,
            block,
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // SAFETY: unregisters the exact `(device, address, queue, block)` tuple.
        // Both `queue` and `block` are reference-counted and own all captured state,
        // so already-queued asynchronous callbacks stay sound even if they execute
        // after removal or after the device disappears.
        let status = unsafe {
            AudioObjectRemovePropertyListenerBlock(
                self.device,
                NonNull::from(&self.address),
                Some(&*self.queue),
                RcBlock::as_ptr(&self.block),
            )
        };
        if status != 0 {
            log::debug!(
                "[audio-mute] remove CoreAudio property listener (device={}): OSStatus({status})",
                self.device
            );
        }
    }
}

fn alive_address() -> AudioObjectPropertyAddress {
    prop_addr(
        kAudioDevicePropertyDeviceIsAlive,
        kAudioObjectPropertyScopeGlobal,
        MAIN,
    )
}

fn mute_address(element: AudioObjectPropertyElement) -> AudioObjectPropertyAddress {
    prop_addr(
        kAudioDevicePropertyMute,
        kAudioObjectPropertyScopeOutput,
        element,
    )
}

fn prop_addr(
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
    element: AudioObjectPropertyElement,
) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: scope,
        mElement: element,
    }
}

fn get_property<T>(
    object_id: AudioObjectID,
    address: &AudioObjectPropertyAddress,
    mut out: T,
) -> Result<T, i32> {
    let mut size = size_of::<T>() as u32;
    // SAFETY: caller selects a CoreAudio property whose data representation is `T`.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object_id,
            NonNull::from(address),
            0,
            ptr::null(),
            NonNull::from(&mut size),
            NonNull::from(&mut out).cast::<c_void>(),
        )
    };
    if status == 0 && size as usize == size_of::<T>() {
        Ok(out)
    } else if status == 0 {
        Err(kAudioHardwareBadPropertySizeError)
    } else {
        Err(status)
    }
}

fn default_output_device() -> Result<AudioObjectID, String> {
    let addr = prop_addr(
        kAudioHardwarePropertyDefaultOutputDevice,
        kAudioObjectPropertyScopeGlobal,
        MAIN,
    );
    let device_id = get_property(
        kAudioObjectSystemObject as AudioObjectID,
        &addr,
        kAudioObjectUnknown,
    )
    .map_err(|status| format!("query default output device failed: OSStatus({status})"))?;
    if device_id == kAudioObjectUnknown {
        return Err("no default output device".to_string());
    }
    Ok(device_id)
}

fn device_uid(device_id: AudioObjectID) -> Option<String> {
    let addr = prop_addr(
        kAudioDevicePropertyDeviceUID,
        kAudioObjectPropertyScopeGlobal,
        MAIN,
    );
    let cf_uid = get_property::<CFStringRef>(device_id, &addr, ptr::null()).ok()?;
    if cf_uid.is_null() {
        return None;
    }
    // SAFETY: CoreAudio returns `kAudioDevicePropertyDeviceUID` under the Create Rule;
    // `CFString::wrap_under_create_rule` takes ownership and releases it on Drop.
    let uid = unsafe { CFString::wrap_under_create_rule(cf_uid) }.to_string();
    (!uid.is_empty()).then_some(uid)
}

fn is_device_alive(device_id: AudioObjectID) -> bool {
    get_property::<u32>(device_id, &alive_address(), 0).is_ok_and(|alive| alive != 0)
}

fn output_channel_count(device_id: AudioObjectID) -> Option<u32> {
    let addr = prop_addr(
        kAudioDevicePropertyStreamConfiguration,
        kAudioObjectPropertyScopeOutput,
        MAIN,
    );
    let mut size: u32 = 0;
    // SAFETY: querying byte size of output AudioBufferList.
    let status = unsafe {
        AudioObjectGetPropertyDataSize(
            device_id,
            NonNull::from(&addr),
            0,
            ptr::null(),
            NonNull::from(&mut size),
        )
    };
    if status != 0 || (size as usize) < size_of::<AudioBufferList>() {
        return None;
    }
    let mut storage = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
    let mut read_size = size;
    // SAFETY: `storage` is `usize`-aligned (>= align_of::<AudioBufferList>()) and >= `size` bytes.
    let status = unsafe {
        AudioObjectGetPropertyData(
            device_id,
            NonNull::from(&addr),
            0,
            ptr::null(),
            NonNull::from(&mut read_size),
            NonNull::new(storage.as_mut_ptr().cast::<c_void>())?,
        )
    };
    if status != 0 || read_size > size || (read_size as usize) < size_of::<AudioBufferList>() {
        return None;
    }
    let list_ptr = storage.as_ptr().cast::<AudioBufferList>();
    // SAFETY: `storage` holds at least the AudioBufferList header at valid alignment.
    let buffer_count = unsafe { ptr::addr_of!((*list_ptr).mNumberBuffers).read() } as usize;
    let required = offset_of!(AudioBufferList, mBuffers)
        .checked_add(buffer_count.checked_mul(size_of::<AudioBuffer>())?)?;
    if (read_size as usize) < required {
        return None;
    }
    // SAFETY: `read_size >= required` guarantees all `buffer_count` entries are initialized.
    let buffers = unsafe {
        let first = ptr::addr_of!((*list_ptr).mBuffers).cast::<AudioBuffer>();
        std::slice::from_raw_parts(first, buffer_count)
    };
    let total = buffers
        .iter()
        .fold(0u32, |acc, buf| acc.saturating_add(buf.mNumberChannels));
    (total > 0).then_some(total)
}

fn is_mute_settable(device_id: AudioObjectID, element: AudioObjectPropertyElement) -> bool {
    let addr = mute_address(element);
    // SAFETY: querying mute property existence and settability on `device_id`.
    if !unsafe { AudioObjectHasProperty(device_id, NonNull::from(&addr)) } {
        return false;
    }
    let mut settable: u8 = 0;
    let status = unsafe {
        AudioObjectIsPropertySettable(
            device_id,
            NonNull::from(&addr),
            NonNull::from(&mut settable),
        )
    };
    status == 0 && settable != 0
}

fn get_element_muted(
    device_id: AudioObjectID,
    element: AudioObjectPropertyElement,
) -> Result<bool, String> {
    let addr = mute_address(element);
    let muted = get_property::<u32>(device_id, &addr, 0).map_err(|status| {
        format!(
            "query CoreAudio mute (device={device_id} element={element}) failed: OSStatus({status})"
        )
    })?;
    Ok(muted != 0)
}

fn set_element_muted(
    device_id: AudioObjectID,
    element: AudioObjectPropertyElement,
    muted: bool,
) -> Result<(), String> {
    let addr = mute_address(element);
    let value: u32 = u32::from(muted);
    // SAFETY: CoreAudio reads a UInt32 boolean from `value`.
    let status = unsafe {
        AudioObjectSetPropertyData(
            device_id,
            NonNull::from(&addr),
            0,
            ptr::null(),
            size_of::<u32>() as u32,
            NonNull::from(&value).cast::<c_void>(),
        )
    };
    if status != 0 {
        return Err(format!(
            "set CoreAudio mute={muted} (device={device_id} element={element}) failed: OSStatus({status})"
        ));
    }
    Ok(())
}
