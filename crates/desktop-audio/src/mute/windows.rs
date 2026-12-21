//! Keep the original endpoint and its volume notifications in one COM apartment.

#[cfg(test)]
use super::MuteState;
use super::MuteTracker;

/// Only S_OK indicates that this call actually changed the endpoint mute state.
fn changed(hresult: i32) -> bool {
    hresult == 0
}

#[cfg(target_os = "windows")]
pub(crate) use sys::Mute;

#[cfg(target_os = "windows")]
mod sys {
    use super::{changed, MuteTracker};
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Sender},
        Arc,
    };
    use std::thread::{self, JoinHandle};
    use std::time::Duration;
    use windows::core::{implement, Interface, GUID};
    use windows::Win32::Foundation::BOOL;
    use windows::Win32::Media::Audio::Endpoints::{
        IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
    };
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
        AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::{
        CoCreateGuid, CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED,
    };

    pub(crate) struct Mute {
        release: Sender<()>,
        worker: Option<JoinHandle<()>>,
    }

    impl Mute {
        pub(crate) fn activate(cancelled: &impl Fn() -> bool) -> Result<Option<Self>, String> {
            let (ready, status) = mpsc::sync_channel(1);
            let (release, wait) = mpsc::channel();
            let stopping = Arc::new(AtomicBool::new(false));
            let worker_stopping = stopping.clone();
            let worker = thread::Builder::new()
                .name("openless-output-mute".into())
                .spawn(move || {
                    let result = Apartment::enter().and_then(|_apartment| {
                        let Some(_endpoint) = EndpointMute::activate(&worker_stopping)? else {
                            let _ = ready.send(Ok(false));
                            return Ok(());
                        };
                        if ready.send(Ok(true)).is_ok() {
                            let _ = wait.recv();
                        }
                        Ok(())
                    });
                    if let Err(error) = result {
                        let _ = ready.send(Err(error));
                    }
                })
                .map_err(|error| format!("start endpoint mute worker: {error}"))?;
            // Even after cancellation the worker acknowledges first. An in-flight
            // SetMute and its cleanup must finish before the next output owner.
            let guard = Self {
                release,
                worker: Some(worker),
            };
            loop {
                if cancelled() {
                    stopping.store(true, Ordering::Release);
                }
                match status.recv_timeout(Duration::from_millis(8)) {
                    Ok(Ok(true)) => return Ok(Some(guard)),
                    Ok(Ok(false)) => return Ok(None),
                    Ok(Err(error)) => return Err(error),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        return Err("endpoint mute worker exited".into())
                    }
                }
            }
        }
    }

    impl Drop for Mute {
        fn drop(&mut self) {
            let _ = self.release.send(());
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
        }
    }

    struct Apartment;

    impl Apartment {
        fn enter() -> Result<Self, String> {
            // SAFETY: this dedicated thread has no preexisting COM apartment.
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
                .ok()
                .map_err(|error| format!("initialize COM: {error}"))?;
            Ok(Self)
        }
    }

    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: matches our successful initialization on this thread.
            unsafe { CoUninitialize() };
        }
    }

    #[implement(IAudioEndpointVolumeCallback)]
    struct VolumeChanges {
        context: GUID,
        mute_state: Arc<MuteTracker>,
    }

    impl IAudioEndpointVolumeCallback_Impl for VolumeChanges_Impl {
        fn OnNotify(
            &self,
            notification: *mut AUDIO_VOLUME_NOTIFICATION_DATA,
        ) -> windows::core::Result<()> {
            // SAFETY: WASAPI supplies this data for the duration of the callback.
            // Copy just the common header fields, without reading the channel array.
            if !notification.is_null() {
                let (context, muted) = unsafe {
                    (
                        std::ptr::addr_of!((*notification).guidEventContext).read(),
                        std::ptr::addr_of!((*notification).bMuted).read().as_bool(),
                    )
                };
                self.mute_state.on_notify(context == self.context, muted);
            }
            Ok(())
        }
    }

    struct EndpointMute {
        device: IMMDevice,
        endpoint: IAudioEndpointVolume,
        callback: IAudioEndpointVolumeCallback,
        context: GUID,
        mute_state: Arc<MuteTracker>,
        owns_mute: bool,
    }

    impl EndpointMute {
        fn activate(cancelled: &AtomicBool) -> Result<Option<Self>, String> {
            // SAFETY: the caller has initialized COM on this worker. All local
            // interfaces and callback registration are released before COM teardown.
            unsafe {
                let enumerator: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                        .map_err(|error| format!("create audio device enumerator: {error}"))?;
                let device = enumerator
                    .GetDefaultAudioEndpoint(eRender, eConsole)
                    .map_err(|error| format!("get default render endpoint: {error}"))?;
                let endpoint: IAudioEndpointVolume = device
                    .Activate(CLSCTX_ALL, None)
                    .map_err(|error| format!("activate endpoint volume: {error}"))?;
                let context = CoCreateGuid()
                    .map_err(|error| format!("create audio change context: {error}"))?;
                let mute_state = Arc::new(MuteTracker::new());
                let callback = VolumeChanges {
                    context,
                    mute_state: mute_state.clone(),
                }
                .into();
                endpoint
                    .RegisterControlChangeNotify(&callback)
                    .map_err(|error| format!("register endpoint volume notifications: {error}"))?;
                let mut mute = Self {
                    device,
                    endpoint,
                    callback,
                    context,
                    mute_state,
                    owns_mute: false,
                };
                if mute
                    .endpoint
                    .GetMute()
                    .map_err(|error| format!("read endpoint mute: {error}"))?
                    .as_bool()
                    || cancelled.load(Ordering::Acquire)
                {
                    return Ok(None);
                }

                // The generated wrapper erases S_FALSE, which means some other
                // client muted the endpoint before this call reached it.
                let hresult = (Interface::vtable(&mute.endpoint).SetMute)(
                    Interface::as_raw(&mute.endpoint),
                    BOOL(1),
                    &mute.context,
                );
                hresult
                    .ok()
                    .map_err(|error| format!("mute endpoint: {error}"))?;
                mute.owns_mute = changed(hresult.0);
                Ok(mute.owns_mute.then_some(mute))
            }
        }

        fn restore(&self) {
            if !self.owns_mute {
                return;
            }
            // SAFETY: these are the original endpoint interfaces in the same apartment.
            let active = unsafe { self.device.GetState().ok() == Some(DEVICE_STATE_ACTIVE) };
            if !active {
                return;
            }
            // SAFETY: same endpoint interface in the same apartment.
            let muted = unsafe { self.endpoint.GetMute().is_ok_and(|muted| muted.as_bool()) };
            if !self.mute_state.should_restore(self.owns_mute, muted) {
                return;
            }
            // SAFETY: same endpoint interface in the same apartment.
            if let Err(error) = unsafe { self.endpoint.SetMute(BOOL(0), &self.context) } {
                log::warn!("[audio-mute] restore endpoint: {error}");
            }
        }
    }

    impl Drop for EndpointMute {
        fn drop(&mut self) {
            self.restore();
            // SAFETY: unregister the callback before dropping either interface.
            if let Err(error) =
                unsafe { self.endpoint.UnregisterControlChangeNotify(&self.callback) }
            {
                log::warn!("[audio-mute] unregister endpoint notification: {error}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{changed, MuteState, MuteTracker};

    #[test]
    fn windows_owns_only_a_mute_that_changed_the_endpoint() {
        assert!(changed(0)); // S_OK
        assert!(!changed(1)); // S_FALSE means the endpoint already had the requested state.
        assert!(!changed(-1));
    }

    #[test]
    fn pending_ignores_pre_mute_and_reordered_events_until_our_mute() {
        let tracker = MuteTracker::new();
        assert_eq!(tracker.state(), MuteState::Pending);

        // First external unmuted event right after registering (e.g. volume adjustment).
        tracker.on_notify(false, false);
        assert_eq!(tracker.state(), MuteState::Pending);

        // Duplicate/reordered pre-mute events must not arm or release.
        tracker.on_notify(false, false);
        tracker.on_notify(false, true);
        tracker.on_notify(true, false);
        assert_eq!(tracker.state(), MuteState::Pending);

        // Only our GUID confirming muted=true transitions Pending -> Armed.
        tracker.on_notify(true, true);
        assert_eq!(tracker.state(), MuteState::Armed);
        tracker.on_notify(true, true);
        assert_eq!(tracker.state(), MuteState::Armed);
        assert!(tracker.should_restore(changed(0), true));
    }

    #[test]
    fn armed_keeps_ownership_on_muted_volume_change_and_stays_released_after_unmute() {
        let tracker = MuteTracker::new();
        tracker.on_notify(true, true);
        assert_eq!(tracker.state(), MuteState::Armed);

        // External volume adjustment while muted and own unmute do not release.
        tracker.on_notify(false, true);
        assert_eq!(tracker.state(), MuteState::Armed);
        assert!(tracker.should_restore(changed(0), true));
        tracker.on_notify(true, false);
        assert_eq!(tracker.state(), MuteState::Armed);

        // External unmute releases ownership permanently, even after re-muting.
        tracker.on_notify(false, false);
        assert_eq!(tracker.state(), MuteState::Released);
        assert!(!tracker.should_restore(changed(0), false));

        tracker.on_notify(false, true);
        assert_eq!(tracker.state(), MuteState::Released);
        assert!(!tracker.should_restore(changed(0), true));

        // Duplicate/late confirmations cannot re-arm a released session.
        tracker.on_notify(true, true);
        tracker.on_notify(true, false);
        tracker.on_notify(false, false);
        assert_eq!(tracker.state(), MuteState::Released);
        assert!(!tracker.should_restore(changed(0), true));
    }

    #[test]
    fn without_callbacks_restore_uses_live_mute_state() {
        let tracker = MuteTracker::new();
        assert_eq!(tracker.state(), MuteState::Pending);
        assert!(tracker.should_restore(changed(0), true));
        assert!(!tracker.should_restore(changed(0), false));
    }

    #[test]
    fn s_false_never_claims_ownership_even_with_notifications() {
        let owns_mute = changed(1);
        assert!(!owns_mute);
        let tracker = MuteTracker::new();
        assert!(!tracker.should_restore(owns_mute, true));

        tracker.on_notify(true, true);
        assert!(!tracker.should_restore(owns_mute, true));

        tracker.on_notify(false, false);
        assert!(!tracker.should_restore(owns_mute, true));
        assert!(!tracker.should_restore(changed(-1), true));
    }
}
