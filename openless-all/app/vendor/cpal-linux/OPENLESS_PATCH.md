# Linux-only CPAL 0.18.2 patch

Source: crates.io `cpal` 0.18.2, Apache-2.0 (see LICENSE).
This is separate from the existing Windows CPAL 0.15.3 fork. Only
`openless-linux-host` uses this path dependency; other platforms are unchanged.

Upstream 0.18.2 does not expose per-stream PipeWire properties. The small patch
in `src/host/pipewire/device.rs` adds clone-local `Device::set_passive(bool)` and
sets `node.passive=true` for playback-monitor capture. The Linux host opts its
short-lived microphone level meter into passive mode too. Real recording
streams remain active. No process-global PIPEWIRE_PROPS environment mutation
is used; concurrent recording and monitoring cannot change each other's mode.

The existing upstream default-source metadata error callbacks are retained.
No new PipeWire library version or feature is required by this patch.

Regression test:

```sh
cargo test --manifest-path openless-all/app/vendor/cpal-linux/Cargo.toml \
  --lib --no-default-features --features pipewire,pulseaudio
```

On an upstream upgrade, carry only the property field/setter, property insertion,
and passive regression test. Drop this fork when upstream supports per-stream
properties natively.
