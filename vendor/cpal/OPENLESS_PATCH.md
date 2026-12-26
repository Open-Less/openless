# OpenLess CPAL 0.18.2 Unified Patch

The pinned [source lock](../sources.lock.json) records the published
archive, upstream GitHub revision and modified files. The original Apache-2.0
license is included. Upstream examples and their development dependencies are
excluded from the product workspace.

This vendored crate unifies OpenLess's Linux PipeWire patch and Windows WASAPI
COM-ownership/memory-safety/lifecycle patch onto a single `cpal 0.18.2` standard.

The Windows `snapshot_endpoint` API resolves the default endpoint before
format selection. It returns a concrete device or a typed failure, without
enumerating every endpoint or falling back to a live virtual default. A
borrowed MTA is checked again on each call and never uninitialized by CPAL.

Windows startup tests check the mapping of `ERROR_NOT_FOUND` independently
of the native endpoint lookup. Endpoint IDs are opaque. The worker must
return the same error as a direct lookup on this machine, even when the
audio service is unavailable, without invoking either stream callback.

PulseAudio recording streams in `src/host/pulseaudio/mod.rs` set
`no_move` on the selected input. If it disappears, the server terminates the
stream so the application can report the fault and release the recording.
The Linux audio integration test removes a live source while the only
remaining source is a monitor of speaker output. Both PulseAudio and PipeWire
expose `is_playback_monitor()` using native device roles. These inputs may
serve echo cancellation, but cannot become a microphone after disconnection.

## 1. Linux PipeWire patch (`src/host/pipewire/device.rs`)

Upstream 0.18.2 does not expose per-stream PipeWire properties. The small patch
in `src/host/pipewire/device.rs` adds clone-local `Device::set_passive(bool)` and
sets `node.passive=true` for playback-monitor capture. The Linux host opts its
short-lived microphone level meter into passive mode too. Real recording
streams remain active. No process-global `PIPEWIRE_PROPS` environment mutation
is used; concurrent recording and monitoring cannot change each other's mode.

The existing upstream default-source metadata error callbacks are retained.
No new PipeWire library version or feature is required by this patch.

## 2. Windows WASAPI COM ownership, memory safety & lifecycle patch

Modified/added files:
- `src/host/com.rs`
- `src/host/wasapi/mod.rs`
- `src/host/wasapi/logic.rs`
- `src/host/wasapi/device.rs`
- `src/host/wasapi/stream.rs`
- `tests/windows_lifecycle.rs`
- `Cargo.toml` (registers `[[test]] name = "windows_lifecycle"`)

### What upstream 0.18.2 already fixed (retained, not weakened)

- `is_format_supported`: initializes `closest_match` to `NULL` instead of a
  stack pointer and frees any `CoTaskMemAlloc`'d match via RAII `WaveFormatExPtr`
  (`CoTaskMemFree`). OpenLess additionally propagates
  `AUDCLNT_E_DEVICE_INVALIDATED` / `AUDCLNT_E_SERVICE_NOT_RUNNING` as `Err`
  instead of returning `Ok(false)`.
- `boost_current_thread_priority`: upstream replaced the old 0.15.3
  `GetCurrentThreadId()` cast-to-`HANDLE` bug with `GetCurrentThread()` under
  the `realtime` feature. OpenLess preserves `audio_thread_priority` +
  `GetCurrentThread()` fallback under `realtime` (reporting
  `ErrorKind::RealtimeDenied` on fallback failure) and adds a safe best-effort
  `SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL)` when
  `realtime` is disabled.
- `Stream` `Send + Sync`, `Latch` startup ordering, `StreamTrait::now()` /
  `buffer_size()`, `I24`/`F64` support, monotonic output timestamps,
  `AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY` -> `ErrorKind::Xrun`, and
  `DefaultDeviceMonitor` default-device change monitoring.

### What OpenLess fixes on top of upstream 0.18.2

- **No cross-apartment COM singleton or MTA->STA transfer:** Removes the
  process-wide `OnceLock<Enumerator>` (`unsafe impl Send/Sync`) and removes
  `ActivateAudioInterfaceAsync` / `activate_audio_interface_sync` (which
  retrieved an `IUnknown` on a system MTA callback thread and passed it
  unmarshaled over an `mpsc` channel with an unbounded `rx.recv()` into a
  caller/worker STA, and risked UI-thread microphone consent stalls). Every
  endpoint lookup and `IMMDevice::Activate` now runs synchronously in the
  calling or worker thread's own COM apartment.
- **Fallible, non-sticky COM init & safe teardown:** `com::try_com_initialized()`
  classifies `S_OK` / `S_FALSE` (owns apartment, balanced by `CoUninitialize`
  on TLS drop), `RPC_E_CHANGED_MODE` (reuses pre-existing apartment such as
  MTA without calling `CoUninitialize`), and failure HRESULTs (never calls
  `CoUninitialize`, does not poison TLS permanently on transient errors).
  Uses `LocalKey::try_with` so access during TLS teardown returns
  `CO_E_NOTINITIALIZED` instead of panicking.
- **Apartment-bound `Device` and `Devices`:** Removes `unsafe impl Send/Sync`
  from `IAudioClientWrapper`, `Device`, and `Devices`. Neither MMDevice handles
  nor cached `IAudioClient` instances can cross threads. Default device handles
  do not cache stale `IAudioClient` instances across default-endpoint changes.
- **Worker-owned COM & `DefaultDeviceMonitor`:** Building a stream transfers
  only an owned `StreamTarget` (`DefaultOutput`, `DefaultInput`, or
  NUL-terminated UTF-16 endpoint ID), `StreamConfig`, `SampleFormat`, and
  callbacks to `cpal_wasapi_in` / `cpal_wasapi_out`. The worker initializes
  COM, resolves the current default or specific `IMMDevice`, synchronously
  activates and initializes `IAudioClient`, acquires capture/render/clock
  services, registers `DefaultDeviceMonitor`, re-checks the default endpoint
  ID after monitor registration to close the startup route-change window, and
  drops all COM interfaces on that same thread before TLS `CoUninitialize`.
- **Compliant `IMMNotificationClient` callbacks:** `OnDefaultDeviceChanged`,
  `OnDeviceStateChanged`, and `OnDeviceRemoved` only set atomic flags and call
  `SetEvent`; they never call `IMMDeviceEnumerator` or perform a final MMDevice
  `Release()` inside Windows notification callbacks. The audio worker resolves
  current-default presence on its own thread and reports
  `ErrorKind::StreamInvalidated` (replacement default exists) or
  `ErrorKind::DeviceNotAvailable` (no default remains) without false alarms on
  unrelated endpoint removal. The callback owns its event. In the exceptional
  case where unregister fails, Windows can still invoke the borrowed callback.
  Keep one reference to the object and its handle alive until process exit.
- **Sound `Send + Sync` `Stream` without `unsafe impl`:** Wraps the command
  `mpsc::Sender` in `Mutex` (upstream's `unsafe impl Sync` over bare
  `mpsc::Sender` was unsound) and shares the kernel control event via
  `Arc<OwnedEvent>` (eliminating upstream's handle use-after-close race on
  worker exit or self-join).
- **Synchronous startup handshake + `Latch`:** `Stream::spawn` waits for native
  initialization to succeed before returning `Ok(Stream)` and releasing `Latch`.
  Startup errors and startup panics join the worker cleanly and return
  `Err(Error)` synchronously. Maps `ERROR_NOT_FOUND` to `DeviceNotAvailable`
  and `E_ACCESSDENIED` to `PermissionDenied`.
- **Deterministic teardown order:** Partial-construction locals declare
  `OwnedEvent` before `IAudioClient`, and `StreamInner` / `RunContext` field
  declaration orders stop a playing client in `StreamInner::drop`, release
  capture/render/clock services before `IAudioClient`, release `IAudioClient`
  before closing its audio event, and unregister `DefaultDeviceMonitor` before
  closing its notification event (leaving the handle open if unregister fails).
- **Capture `AUDCLNT_BUFFERFLAGS_SILENT`, `AUDCLNT_S_BUFFER_EMPTY`, & packet
  release guard:** `process_capture_packets` handles `AUDCLNT_BUFFERFLAGS_SILENT`
  before ever touching the raw pointer (safe even when `ppData` is `NULL` or
  stale, across all formats including `I24` and unsigned/DSD equilibrium
  encodings via an 8-byte aligned `CaptureScratch`). Non-silent null pointers
  return an error instead of UB, `buffer` is reset to null on every loop
  iteration, zero-frame `AUDCLNT_S_BUFFER_EMPTY` exits before inspecting
  buffer/flags/timestamps or calling `ReleaseBuffer`, and `BufferRelease`
  guarantees every acquired packet is released at most once across normal
  completion, timestamp/buffer errors, `ReleaseBuffer` failures, and callback
  panics (aborted render packets are released with
  `AUDCLNT_BUFFERFLAGS_SILENT`).
- **PROPVARIANT single cleanup & COM string safety:** `windows 0.62` implements
  `Drop` for `PROPVARIANT` via `PropVariantClear(self)`. The redundant manual
  `PropVariantClear` calls in `get_property_u32` and `get_property_string` are
  removed (guarded by `const _: () = assert!(mem::needs_drop::<PROPVARIANT>());`),
  `pwszVal` is null-checked before dereferencing, `Device::id()` /
  `endpoint_ids_equal` / `hash_endpoint_id` immediately wrap every `GetId()`
  `PWSTR` in `ComString` and null-check before reading, and
  `Device::description()` returns an `Error` instead of panicking if
  `OpenPropertyStore` fails.

## Verification

Cross-platform pure-logic WASAPI tests (runs on macOS/Linux/Windows):

```sh
cargo test --locked -p cpal --test windows_lifecycle
```

Linux PipeWire regression test (on Linux):

```sh
cargo test --manifest-path <cpal-dir>/Cargo.toml \
  --lib --no-default-features --features pipewire,pulseaudio
```

Windows COM/lifecycle tests (on Windows):

```sh
cargo test --manifest-path <cpal-dir>/Cargo.toml \
  --lib --test windows_lifecycle
```

Windows real-hardware tests (explicitly ignored by default):

```sh
cargo test --manifest-path <cpal-dir>/Cargo.toml \
  --test windows_lifecycle -- --ignored --nocapture
```

Cross-target compile check (from macOS with `x86_64-pc-windows-msvc` target):

```sh
cargo check --manifest-path <cpal-dir>/Cargo.toml \
  --target x86_64-pc-windows-msvc --lib --tests
```
