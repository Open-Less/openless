//! Windows WASAPI COM/lifecycle tests plus cross-platform unit tests for the
//! pure WASAPI capture-packet, COM-init classification, release-guard, and
//! default-device notification logic.
//!
//! Each Windows enumeration scenario runs in a fresh process so another test
//! cannot initialize COM/CPAL first and conceal a stale process-global state.

// Re-export CPAL items at the test crate root so the shared pure WASAPI logic
// module and CPAL's equilibrium filler compile unmodified on macOS/Linux/Windows.
#[allow(unused_imports)]
use cpal::{
    Data, Error, ErrorKind, InputCallbackInfo, InputStreamTimestamp, Sample, SampleFormat,
    StreamInstant, I24, U24,
};

#[allow(dead_code)]
#[path = "../src/host/equilibrium.rs"]
mod equilibrium_impl;

#[allow(dead_code)]
mod host {
    pub(crate) use super::equilibrium_impl as equilibrium;
}

#[allow(dead_code)]
#[path = "../src/host/wasapi/logic.rs"]
mod wasapi_logic;

mod wasapi_pure_logic_tests {
    use super::wasapi_logic::{
        classify_coinit_hresult, is_capture_discontinuity, process_capture_packets,
        resolve_default_device_notification, BufferRelease, CaptureScratch, ComInitOutcome,
        RawCapturePacket, CAPTURE_FLAG_DATA_DISCONTINUITY, CAPTURE_FLAG_SILENT,
        HRESULT_RPC_E_CHANGED_MODE, HRESULT_S_FALSE, HRESULT_S_OK, NOTIFY_AVAILABILITY_CHANGED,
        NOTIFY_DEFAULT_CHANGED,
    };
    use cpal::{
        Data, Error, ErrorKind, InputCallbackInfo, InputStreamTimestamp, Sample, SampleFormat,
        SizedSample, StreamInstant, I24, U24,
    };
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::ptr;

    fn dummy_timestamp(qpc: u64) -> Result<InputStreamTimestamp, Error> {
        let capture = StreamInstant::from_nanos(qpc.saturating_mul(100));
        Ok(InputStreamTimestamp {
            capture,
            callback: capture,
        })
    }

    #[test]
    fn com_init_hresult_classification_covers_success_changed_mode_and_failure() {
        assert_eq!(
            classify_coinit_hresult(HRESULT_S_OK),
            Ok(ComInitOutcome::OwnedApartment)
        );
        assert_eq!(
            classify_coinit_hresult(HRESULT_S_FALSE),
            Ok(ComInitOutcome::OwnedApartment)
        );
        assert_eq!(
            classify_coinit_hresult(HRESULT_RPC_E_CHANGED_MODE),
            Ok(ComInitOutcome::ReuseExistingApartment)
        );
        for err_hr in [
            0x8007_000E_u32 as i32, // E_OUTOFMEMORY
            0x8007_0057_u32 as i32, // E_INVALIDARG
            0x8000_FFFF_u32 as i32, // E_UNEXPECTED
            0x8004_01F0_u32 as i32, // CO_E_NOTINITIALIZED
        ] {
            assert_eq!(classify_coinit_hresult(err_hr), Err(err_hr));
        }
    }

    #[test]
    fn default_device_notification_resolution_matches_wasapi_contract() {
        assert_eq!(
            resolve_default_device_notification(0, || {
                panic!("zero flags must not query current default endpoint")
            }),
            None
        );
        assert_eq!(
            resolve_default_device_notification(NOTIFY_DEFAULT_CHANGED, || true),
            Some(ErrorKind::StreamInvalidated)
        );
        assert_eq!(
            resolve_default_device_notification(NOTIFY_DEFAULT_CHANGED, || false),
            Some(ErrorKind::DeviceNotAvailable)
        );
        assert_eq!(
            resolve_default_device_notification(NOTIFY_AVAILABILITY_CHANGED, || true),
            None
        );
        assert_eq!(
            resolve_default_device_notification(NOTIFY_AVAILABILITY_CHANGED, || false),
            Some(ErrorKind::DeviceNotAvailable)
        );
        assert_eq!(
            resolve_default_device_notification(
                NOTIFY_DEFAULT_CHANGED | NOTIFY_AVAILABILITY_CHANGED,
                || true,
            ),
            Some(ErrorKind::StreamInvalidated)
        );
        assert_eq!(
            resolve_default_device_notification(
                NOTIFY_DEFAULT_CHANGED | NOTIFY_AVAILABILITY_CHANGED,
                || false,
            ),
            Some(ErrorKind::DeviceNotAvailable)
        );
    }

    #[test]
    fn buffer_release_guard_releases_once_on_success_error_and_unwind() {
        let releases = RefCell::new(Vec::new());
        BufferRelease::new(|aborted| -> Result<(), &'static str> {
            releases.borrow_mut().push(aborted);
            Ok(())
        })
        .finish()
        .unwrap();

        let failed = BufferRelease::new(|aborted| -> Result<(), &'static str> {
            releases.borrow_mut().push(aborted);
            Err("release failed")
        })
        .finish();
        assert!(failed.is_err());

        let panicked = catch_unwind(AssertUnwindSafe(|| {
            let _guard = BufferRelease::new(|aborted| -> Result<(), &'static str> {
                releases.borrow_mut().push(aborted);
                Ok(())
            });
            panic!("callback panic while packet is acquired");
        }));
        assert!(panicked.is_err());

        assert_eq!(*releases.borrow(), [false, false, true]);
    }

    fn assert_silent_typed<T: SizedSample + PartialEq + std::fmt::Debug>(
        raw_buffer: *mut u8,
        frames: u32,
        channels: u16,
    ) {
        let bytes_per_frame = channels * T::FORMAT.sample_size() as u16;
        let expected_samples = frames as usize * channels as usize;
        let mut scratch = CaptureScratch::with_byte_capacity(0);
        let packets = RefCell::new(VecDeque::from([RawCapturePacket {
            buffer: raw_buffer,
            frames_available: frames,
            flags: CAPTURE_FLAG_SILENT,
            device_position: 100,
            qpc_position: 42,
        }]));
        let mut released = Vec::new();
        let mut observed = Vec::new();
        let mut callback = |data: &Data, _info: &InputCallbackInfo| {
            assert_eq!(data.sample_format(), T::FORMAT);
            let slice = data.as_slice::<T>().expect("sample format slice mismatch");
            assert_eq!(slice.len(), expected_samples);
            observed.extend_from_slice(slice);
        };
        let result = unsafe {
            process_capture_packets(
                bytes_per_frame,
                T::FORMAT,
                &mut scratch,
                || Ok(packets.borrow().front().map_or(0, |p| p.frames_available)),
                || Ok(packets.borrow_mut().pop_front().unwrap()),
                |n| {
                    released.push(n);
                    Ok(())
                },
                dummy_timestamp,
                &mut callback,
                |err| panic!("unexpected nonfatal error: {err}"),
            )
        };
        assert!(result.is_ok(), "silent packet failed for {:?}", T::FORMAT);
        assert_eq!(released, vec![frames]);
        assert_eq!(observed.len(), expected_samples);
        assert!(
            observed.iter().all(|s| *s == T::EQUILIBRIUM),
            "silent samples for {:?} did not match equilibrium {:?}",
            T::FORMAT,
            T::EQUILIBRIUM
        );
    }

    #[test]
    fn silent_capture_packet_delivers_equilibrium_without_reading_raw_buffer() {
        // Test NULL, a deliberately non-dereferenceable address (SIGSEGV if touched),
        // and a non-zero poisoned buffer across every numeric sample format + DSD.
        let mut poisoned = [0xA5u8; 256];
        let ptrs: [*mut u8; 3] = [
            ptr::null_mut(),
            std::ptr::without_provenance_mut(0x10),
            poisoned.as_mut_ptr(),
        ];

        for raw_ptr in ptrs {
            assert_silent_typed::<f32>(raw_ptr, 8, 2);
            assert_silent_typed::<f64>(raw_ptr, 8, 2);
            assert_silent_typed::<i8>(raw_ptr, 8, 2);
            assert_silent_typed::<i16>(raw_ptr, 8, 2);
            assert_silent_typed::<I24>(raw_ptr, 8, 2);
            assert_silent_typed::<i32>(raw_ptr, 8, 2);
            assert_silent_typed::<i64>(raw_ptr, 8, 2);
            assert_silent_typed::<u8>(raw_ptr, 8, 2);
            assert_silent_typed::<u16>(raw_ptr, 8, 2);
            assert_silent_typed::<U24>(raw_ptr, 8, 2);
            assert_silent_typed::<u32>(raw_ptr, 8, 2);
            assert_silent_typed::<u64>(raw_ptr, 8, 2);

            for dsd_format in [
                SampleFormat::DsdU8,
                SampleFormat::DsdU16,
                SampleFormat::DsdU32,
            ] {
                let bytes_per_frame = 2 * dsd_format.sample_size() as u16;
                let mut scratch = CaptureScratch::with_byte_capacity(0);
                let packets = RefCell::new(VecDeque::from([RawCapturePacket {
                    buffer: raw_ptr,
                    frames_available: 4,
                    flags: CAPTURE_FLAG_SILENT,
                    device_position: 10,
                    qpc_position: 1,
                }]));
                let mut released = Vec::new();
                let mut got_bytes = Vec::new();
                let mut cb = |data: &Data, _: &InputCallbackInfo| {
                    got_bytes.extend_from_slice(data.bytes());
                };
                unsafe {
                    process_capture_packets(
                        bytes_per_frame,
                        dsd_format,
                        &mut scratch,
                        || Ok(packets.borrow().front().map_or(0, |p| p.frames_available)),
                        || Ok(packets.borrow_mut().pop_front().unwrap()),
                        |n| {
                            released.push(n);
                            Ok(())
                        },
                        dummy_timestamp,
                        &mut cb,
                        |err| panic!("unexpected error: {err}"),
                    )
                }
                .unwrap();
                assert_eq!(released, vec![4]);
                assert_eq!(got_bytes, vec![0x69u8; 4 * bytes_per_frame as usize]);
            }
        }
    }

    #[test]
    fn i24_capture_shifts_signed_samples_and_subsequent_silent_packet_clears_scratch() {
        // WASAPI stores 24-bit PCM in the upper 24 bits of each 32-bit container; low 8 bits
        // are discarded via arithmetic right shift preserving sign extension.
        let mut raw_i24_words: [i32; 4] = [
            0x007F_FF00_u32 as i32, // max positive 24-bit shifted up
            0x8000_0000_u32 as i32, // min negative 24-bit shifted up (-8388608)
            0xFFFF_FF7F_u32 as i32, // -1 in upper 24 bits with non-zero garbage low byte
            0x0012_34AB_u32 as i32, // positive sample with non-zero garbage low byte
        ];
        let expected_first: [I24; 4] = [
            I24::new(0x0000_7FFF).unwrap(),
            I24::new(-0x0080_0000).unwrap(),
            I24::new(-1).unwrap(),
            I24::new(0x0000_1234).unwrap(),
        ];

        let mut scratch = CaptureScratch::with_byte_capacity(16);
        let packets = RefCell::new(VecDeque::from([
            RawCapturePacket {
                buffer: raw_i24_words.as_mut_ptr().cast::<u8>(),
                frames_available: 2,
                flags: 0,
                device_position: 10,
                qpc_position: 100,
            },
            RawCapturePacket {
                buffer: ptr::null_mut(),
                frames_available: 2,
                flags: CAPTURE_FLAG_SILENT,
                device_position: 12,
                qpc_position: 200,
            },
        ]));
        let mut released = Vec::new();
        let mut deliveries: Vec<Vec<I24>> = Vec::new();
        let mut cb = |data: &Data, _: &InputCallbackInfo| {
            deliveries.push(data.as_slice::<I24>().unwrap().to_vec());
        };

        unsafe {
            process_capture_packets(
                8, // 2 channels * 4 bytes/sample
                SampleFormat::I24,
                &mut scratch,
                || Ok(packets.borrow().front().map_or(0, |p| p.frames_available)),
                || Ok(packets.borrow_mut().pop_front().unwrap()),
                |n| {
                    released.push(n);
                    Ok(())
                },
                dummy_timestamp,
                &mut cb,
                |err| panic!("unexpected nonfatal error: {err}"),
            )
        }
        .unwrap();

        assert_eq!(released, vec![2, 2]);
        assert_eq!(deliveries.len(), 2);
        assert_eq!(deliveries[0], expected_first);
        assert_eq!(deliveries[1], [I24::EQUILIBRIUM; 4]);
    }

    #[test]
    fn capture_buffer_empty_skips_callback_xrun_and_release_buffer() {
        let mut scratch = CaptureScratch::with_byte_capacity(64);
        let mut called_next = 0;
        let mut released = Vec::new();
        let mut callback_invoked = false;
        let mut nonfatal_errors = Vec::new();
        let mut cb = |_: &Data, _: &InputCallbackInfo| {
            callback_invoked = true;
        };

        unsafe {
            process_capture_packets(
                8,
                SampleFormat::F32,
                &mut scratch,
                || {
                    called_next += 1;
                    Ok(16)
                },
                || {
                    // Simulates AUDCLNT_S_BUFFER_EMPTY: Ok(()) with frames_available == 0,
                    // unpopulated/dangling buffer pointer and flags.
                    Ok(RawCapturePacket {
                        buffer: std::ptr::without_provenance_mut(0x10),
                        frames_available: 0,
                        flags: CAPTURE_FLAG_DATA_DISCONTINUITY,
                        device_position: 999,
                        qpc_position: 0,
                    })
                },
                |n| {
                    released.push(n);
                    Ok(())
                },
                |_| panic!("timestamp must not be computed on AUDCLNT_S_BUFFER_EMPTY"),
                &mut cb,
                |err| nonfatal_errors.push(err),
            )
        }
        .unwrap();

        assert_eq!(called_next, 1);
        assert!(!callback_invoked);
        assert!(released.is_empty());
        assert!(nonfatal_errors.is_empty());
    }

    #[test]
    fn capture_non_silent_null_pointer_releases_buffer_once_and_errors() {
        let mut scratch = CaptureScratch::with_byte_capacity(64);
        let mut released = Vec::new();
        let mut callback_invoked = false;
        let mut cb = |_: &Data, _: &InputCallbackInfo| {
            callback_invoked = true;
        };

        let result = unsafe {
            process_capture_packets(
                8,
                SampleFormat::F32,
                &mut scratch,
                || Ok(16),
                || {
                    Ok(RawCapturePacket {
                        buffer: ptr::null_mut(),
                        frames_available: 16,
                        flags: 0,
                        device_position: 10,
                        qpc_position: 50,
                    })
                },
                |n| {
                    released.push(n);
                    Ok(())
                },
                dummy_timestamp,
                &mut cb,
                |err| panic!("unexpected nonfatal error: {err}"),
            )
        };

        assert!(matches!(result, Err(err) if err.kind() == ErrorKind::BackendError));
        assert!(!callback_invoked);
        assert_eq!(released, vec![16]);
    }

    #[test]
    fn capture_timestamp_error_releases_buffer_once_and_skips_callback() {
        let mut scratch = CaptureScratch::with_byte_capacity(64);
        let mut released = Vec::new();
        let mut callback_invoked = false;
        let mut cb = |_: &Data, _: &InputCallbackInfo| {
            callback_invoked = true;
        };

        let result = unsafe {
            process_capture_packets(
                8,
                SampleFormat::F32,
                &mut scratch,
                || Ok(12),
                || {
                    Ok(RawCapturePacket {
                        buffer: ptr::null_mut(),
                        frames_available: 12,
                        flags: CAPTURE_FLAG_SILENT,
                        device_position: 10,
                        qpc_position: 50,
                    })
                },
                |n| {
                    released.push(n);
                    Ok(())
                },
                |_| Err(Error::new(ErrorKind::DeviceNotAvailable)),
                &mut cb,
                |err| panic!("unexpected nonfatal error: {err}"),
            )
        };

        assert!(matches!(result, Err(err) if err.kind() == ErrorKind::DeviceNotAvailable));
        assert!(!callback_invoked);
        assert_eq!(released, vec![12]);
    }

    #[test]
    fn capture_release_buffer_error_does_not_double_release_and_exits_loop() {
        let mut scratch = CaptureScratch::with_byte_capacity(64);
        let packets = RefCell::new(VecDeque::from([
            RawCapturePacket {
                buffer: ptr::null_mut(),
                frames_available: 8,
                flags: CAPTURE_FLAG_SILENT,
                device_position: 10,
                qpc_position: 1,
            },
            RawCapturePacket {
                buffer: ptr::null_mut(),
                frames_available: 8,
                flags: CAPTURE_FLAG_SILENT,
                device_position: 18,
                qpc_position: 2,
            },
        ]));
        let mut released = Vec::new();
        let mut callbacks = 0usize;
        let mut cb = |_: &Data, _: &InputCallbackInfo| {
            callbacks += 1;
        };

        let result = unsafe {
            process_capture_packets(
                8,
                SampleFormat::F32,
                &mut scratch,
                || Ok(packets.borrow().front().map_or(0, |p| p.frames_available)),
                || Ok(packets.borrow_mut().pop_front().unwrap()),
                |n| {
                    released.push(n);
                    Err(Error::new(ErrorKind::DeviceNotAvailable))
                },
                dummy_timestamp,
                &mut cb,
                |err| panic!("unexpected nonfatal error: {err}"),
            )
        };

        assert!(matches!(result, Err(err) if err.kind() == ErrorKind::DeviceNotAvailable));
        assert_eq!(callbacks, 1);
        assert_eq!(released, vec![8]);
        assert_eq!(packets.borrow().len(), 1);
    }

    #[test]
    fn capture_callback_panic_releases_buffer_once_on_unwind() {
        let mut scratch = CaptureScratch::with_byte_capacity(64);
        let released = RefCell::new(Vec::new());

        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let mut cb = |_: &Data, _: &InputCallbackInfo| {
                panic!("intentional capture callback panic");
            };
            let _ = unsafe {
                process_capture_packets(
                    8,
                    SampleFormat::F32,
                    &mut scratch,
                    || Ok(10),
                    || {
                        Ok(RawCapturePacket {
                            buffer: ptr::null_mut(),
                            frames_available: 10,
                            flags: CAPTURE_FLAG_SILENT,
                            device_position: 5,
                            qpc_position: 1,
                        })
                    },
                    |n| {
                        released.borrow_mut().push(n);
                        Ok(())
                    },
                    dummy_timestamp,
                    &mut cb,
                    |_| {},
                )
            };
        }));

        assert!(outcome.is_err());
        assert_eq!(*released.borrow(), vec![10]);
    }

    #[test]
    fn capture_discontinuity_ignores_first_packet_and_combines_with_silent() {
        assert!(!is_capture_discontinuity(0, CAPTURE_FLAG_DATA_DISCONTINUITY));
        assert!(is_capture_discontinuity(1, CAPTURE_FLAG_DATA_DISCONTINUITY));
        assert!(!is_capture_discontinuity(1, CAPTURE_FLAG_SILENT));

        let mut scratch = CaptureScratch::with_byte_capacity(64);
        let packets = RefCell::new(VecDeque::from([
            RawCapturePacket {
                buffer: ptr::null_mut(),
                frames_available: 4,
                flags: CAPTURE_FLAG_DATA_DISCONTINUITY | CAPTURE_FLAG_SILENT,
                device_position: 0,
                qpc_position: 1,
            },
            RawCapturePacket {
                buffer: ptr::null_mut(),
                frames_available: 4,
                flags: CAPTURE_FLAG_DATA_DISCONTINUITY | CAPTURE_FLAG_SILENT,
                device_position: 4,
                qpc_position: 2,
            },
        ]));
        let mut nonfatal = Vec::new();
        let mut released = Vec::new();
        let mut frames_delivered = 0usize;
        let mut cb = |data: &Data, _: &InputCallbackInfo| {
            let samples = data.as_slice::<f32>().unwrap();
            assert!(samples.iter().all(|&s| s == 0.0));
            frames_delivered += samples.len() / 2;
        };

        unsafe {
            process_capture_packets(
                8,
                SampleFormat::F32,
                &mut scratch,
                || Ok(packets.borrow().front().map_or(0, |p| p.frames_available)),
                || Ok(packets.borrow_mut().pop_front().unwrap()),
                |n| {
                    released.push(n);
                    Ok(())
                },
                dummy_timestamp,
                &mut cb,
                |err| nonfatal.push(err.kind()),
            )
        }
        .unwrap();

        assert_eq!(nonfatal, vec![ErrorKind::Xrun]);
        assert_eq!(released, vec![4, 4]);
        assert_eq!(frames_delivered, 8);
    }
}

#[cfg(target_os = "windows")]
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
#[cfg(target_os = "windows")]
use std::process::{Command, Stdio};
#[cfg(target_os = "windows")]
use std::sync::mpsc;
#[cfg(target_os = "windows")]
use std::thread;
#[cfg(target_os = "windows")]
use std::time::{Duration, Instant};
#[cfg(target_os = "windows")]
use windows::Win32::System::Com::{
    CoGetApartmentType, CoInitializeEx, CoUninitialize, APTTYPE, APTTYPEQUALIFIER, APTTYPE_MTA,
    COINIT_MULTITHREADED,
};

#[cfg(target_os = "windows")]
fn isolated(name: &str, scenario: impl FnOnce()) {
    const CHILD: &str = "CPAL_OPENLESS_LIFECYCLE_CHILD";
    if std::env::var(CHILD).as_deref() == Ok(name) {
        scenario();
        return;
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture", "--include-ignored"])
        .env(CHILD, name)
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(45);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success(), "{name}: child exited with {status}");
            return;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{name}: worker cleanup or COM call hung");
        }
        thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(target_os = "windows")]
fn enumerate() {
    let host = cpal::default_host();
    // Empty device lists are valid: obtaining the enumerator and collection is
    // enough to exercise their COM apartment and destruction even in CI.
    for device in host
        .devices()
        .expect("WASAPI enumeration must return normally")
    {
        let _ = device.description();
        let _ = device.id();
    }
    if let Some(device) = host.default_input_device() {
        let _ = device.description();
        let _ = device.id();
        let _ = device.default_input_config();
    }
    if let Some(device) = host.default_output_device() {
        let _ = device.description();
        let _ = device.id();
        let _ = device.default_output_config();
    }
}

#[cfg(target_os = "windows")]
#[test]
fn enumeration_survives_first_thread_exit() {
    isolated("enumeration_survives_first_thread_exit", || {
        for _ in 0..32 {
            thread::spawn(enumerate).join().unwrap();
        }
        enumerate();
    });
}

#[cfg(target_os = "windows")]
#[test]
fn enumeration_is_independent_across_threads() {
    isolated("enumeration_is_independent_across_threads", || {
        // Initialize and destroy the first apartment before concurrent callers.
        thread::spawn(enumerate).join().unwrap();
        let workers: Vec<_> = (0..8)
            .map(|_| {
                thread::spawn(|| {
                    for _ in 0..16 {
                        enumerate();
                    }
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
    });
}

#[cfg(target_os = "windows")]
#[test]
fn enumeration_and_default_queries_reuse_preexisting_mta() {
    isolated("enumeration_and_default_queries_reuse_preexisting_mta", || {
        thread::spawn(|| {
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            assert!(hr.is_ok(), "MTA CoInitializeEx failed: {hr:?}");
            enumerate();
            let mut apartment = APTTYPE::default();
            let mut qualifier = APTTYPEQUALIFIER::default();
            unsafe { CoGetApartmentType(&mut apartment, &mut qualifier) }
                .expect("pre-existing MTA must remain initialized after CPAL calls");
            assert_eq!(apartment, APTTYPE_MTA);
            unsafe { CoUninitialize() };
            // No TLS guard can claim to own the apartment the caller just left.
            enumerate();
            unsafe { CoGetApartmentType(&mut apartment, &mut qualifier) }
                .expect("CPAL must re-establish COM after a borrowed MTA ends");
        })
        .join()
        .unwrap();
    });
}

#[cfg(target_os = "windows")]
#[test]
fn mmdevice_handles_cannot_cross_threads() {
    // If a type implements Send/Sync both impls apply and inference is ambiguous,
    // making this test fail to compile. Check the public dynamic wrappers too.
    trait AmbiguousIfSend<A> {
        fn check() {}
    }
    impl<T: ?Sized> AmbiguousIfSend<()> for T {}
    impl<T: ?Sized + Send> AmbiguousIfSend<u8> for T {}
    trait AmbiguousIfSync<A> {
        fn check() {}
    }
    impl<T: ?Sized> AmbiguousIfSync<()> for T {}
    impl<T: ?Sized + Sync> AmbiguousIfSync<u8> for T {}
    let _ = <cpal::Device as AmbiguousIfSend<_>>::check;
    let _ = <cpal::Device as AmbiguousIfSync<_>>::check;
    let _ = <cpal::Devices as AmbiguousIfSend<_>>::check;
    let _ = <cpal::Devices as AmbiguousIfSync<_>>::check;

    // Stream handles own only thread-safe control primitives (all COM interfaces stay on
    // the worker thread), preserving CPAL 0.18's Send + Sync Stream contract.
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<cpal::Stream>();
}

#[cfg(target_os = "windows")]
fn input_stream<T: cpal::SizedSample>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    panic_in_callback: bool,
) -> (cpal::Stream, mpsc::Receiver<thread::ThreadId>) {
    let (tx, rx) = mpsc::channel();
    let creator = thread::current().id();
    let stream = device
        .build_input_stream::<T, _, _>(
            config,
            move |_, _| {
                let current = thread::current().id();
                assert_ne!(current, creator, "callback should run on its owning worker");
                let mut apartment = APTTYPE::default();
                let mut qualifier = APTTYPEQUALIFIER::default();
                unsafe { CoGetApartmentType(&mut apartment, &mut qualifier) }
                    .expect("the WASAPI callback worker must have COM initialized");
                let _ = tx.send(current);
                if panic_in_callback {
                    panic!("intentional callback panic to verify stream cleanup");
                }
            },
            |error| panic!("hardware stream error: {error}"),
            None,
        )
        .expect("hardware capture must initialize successfully");
    (stream, rx)
}

#[cfg(target_os = "windows")]
fn capture_once(panic_in_callback: bool, explicit_pause: bool) {
    let device = cpal::default_host()
        .default_input_device()
        .expect("this explicitly requested hardware test requires an input device");
    let supported = device.default_input_config().unwrap();
    let config = supported.config();
    let (stream, callbacks) = match supported.sample_format() {
        cpal::SampleFormat::F32 => input_stream::<f32>(&device, config, panic_in_callback),
        cpal::SampleFormat::F64 => input_stream::<f64>(&device, config, panic_in_callback),
        cpal::SampleFormat::I32 => input_stream::<i32>(&device, config, panic_in_callback),
        cpal::SampleFormat::I24 => input_stream::<cpal::I24>(&device, config, panic_in_callback),
        cpal::SampleFormat::I16 => input_stream::<i16>(&device, config, panic_in_callback),
        cpal::SampleFormat::U16 => input_stream::<u16>(&device, config, panic_in_callback),
        other => panic!("hardware test needs a supported fixture format; got {other:?}"),
    };
    stream.play().unwrap();
    callbacks
        .recv_timeout(Duration::from_secs(5))
        .expect("capture callback did not arrive");
    if explicit_pause && !panic_in_callback {
        stream.pause().unwrap();
    }
    // Includes direct cancellation and a worker that may already have unwound.
    // Destruction must join it, stop the client and release its services/events.
    drop(stream);
}

#[cfg(target_os = "windows")]
#[test]
#[ignore = "requires a real Windows input device and microphone permission; no-device is a failure"]
fn hardware_capture_stop_cancel_and_callback_panic() {
    isolated("hardware_capture_stop_cancel_and_callback_panic", || {
        for _ in 0..4 {
            capture_once(false, true);
            capture_once(false, false);
            capture_once(true, false);
        }
    });
}

#[cfg(target_os = "windows")]
fn silent_output<T: cpal::SizedSample>(device: &cpal::Device, config: cpal::StreamConfig) {
    let (tx, rx) = mpsc::channel();
    let stream = device
        .build_output_stream::<T, _, _>(
            config,
            move |samples, _| {
                let mut apartment = APTTYPE::default();
                let mut qualifier = APTTYPEQUALIFIER::default();
                unsafe { CoGetApartmentType(&mut apartment, &mut qualifier) }
                    .expect("the WASAPI output worker must have COM initialized");
                samples.fill(T::EQUILIBRIUM);
                let _ = tx.send(());
            },
            |error| panic!("hardware output error: {error}"),
            None,
        )
        .expect("hardware output must initialize successfully");
    stream.play().unwrap();
    rx.recv_timeout(Duration::from_secs(5))
        .expect("output callback did not arrive");
    drop(stream);
}

#[cfg(target_os = "windows")]
#[test]
#[ignore = "requires a real Windows output device; no-device is a failure"]
fn hardware_output_repeated_start_stop() {
    isolated("hardware_output_repeated_start_stop", || {
        for _ in 0..8 {
            let device = cpal::default_host()
                .default_output_device()
                .expect("this explicitly requested hardware test requires an output device");
            let supported = device.default_output_config().unwrap();
            let config = supported.config();
            match supported.sample_format() {
                cpal::SampleFormat::F32 => silent_output::<f32>(&device, config),
                cpal::SampleFormat::F64 => silent_output::<f64>(&device, config),
                cpal::SampleFormat::I32 => silent_output::<i32>(&device, config),
                cpal::SampleFormat::I24 => silent_output::<cpal::I24>(&device, config),
                cpal::SampleFormat::I16 => silent_output::<i16>(&device, config),
                cpal::SampleFormat::U16 => silent_output::<u16>(&device, config),
                other => panic!("hardware test needs a supported fixture format; got {other:?}"),
            }
        }
    });
}
