# PR #1544: capture ownership and optional hotword slot

## Audio

`AudioDspConfig::normalized` is the shared arbiter and
`noise_suppression_owner()` exposes its decision. This is configuration
arbitration, not a claim that an Android device actually supports an effect:
Android capture already fails requested unavailable effects rather than silently
feeding unprocessed audio into a pipeline configured for hardware NS.

Noise ownership, in priority order:

1. Explicit Android `NoiseSuppressor`: disable software NS and model AEC
   (AEC7 performs residual noise suppression).
2. Model AEC: disable RNNoise/PureVox/spectral NS.
3. Exactly one configured RNNoise (`nnnoiseless`), PureVox or spectral denoiser.
4. Off/zero intensity: raw noise slot.

Echo ownership: Android AEC > legacy standalone echo > configured Light/Model
AEC. `AudioProcessor::new` resolves this before constructing processors. Android
hardware AGC also disables software AGC. Platform NS and echo are independent
capabilities; no second software echo path is constructed with platform AEC.
Android AudioRecord hosts explicitly set each session effect on/off and release
it with the session; CPAL fallback does not silently activate requested effects.
Normalization is idempotent. Model-delay accounting uses normalized NS settings.
Exhaustive configuration tests cover NS/model-AEC exclusivity and processor tests
cover legacy/platform echo precedence. Physical device firmware behavior and
perceptual speech quality are not established by unit tests.

### Settings UI audit

Compared the pinned upstream [AudioSection.vue](https://github.com/MicYou-Dev/MicYou/blob/1d7df165d4720345ef344bb890a196d223307f4a/tauri-app/src/features/settings/components/sections/AudioSection.vue) and [useAudioSettings.ts](https://github.com/MicYou-Dev/MicYou/blob/1d7df165d4720345ef344bb890a196d223307f4a/tauri-app/src/features/settings/composables/useAudioSettings.ts) against the imported DSP settings and the OpenLess capture adapter.

- The settings page follows upstream's gain → AEC → noise mode and strength → comb filter → AGC → speech gate order. EQ retains its own foldout, followed by the processing-chain editor. Page order does not alter the saved chain order. The comb filter now has an explicit switch: off maps to 0%, enabling starts at upstream's 50%.
- PureVox, RNNoise and spectral subtraction (upstream `Speexdsp` selector) share one selector. The UI displays the same effective ownership as core, shows why competing controls are disabled, and sends non-conflicting settings on save. Light AEC can coexist with a software denoiser; model AEC cannot. Hosts without speaker-reference capture do not offer software AEC activation. Android keeps its device effects and opt-in spectrum monitor.
- Neither the upstream page nor the imported settings struct exposes high-pass, DC removal or a configurable limiter. OpenLess's fixed anti-alias filter is not a high-pass/DC filter; MicYou's output soft clip is fixed, so the UI describes it rather than offering a no-op control. Upstream playback buffering and plugin nodes are not OpenLess microphone DSP parameters.

## Opt-in subscription in Unified Context Lexicon Hub

No default feed, bundled hotword list, network access, or closed-source data was
added. A host opting in must fetch an openly licensed feed with user consent,
limit downloads, and pass text to `LexiconHub::update_hotword_subscription`.

Supported payload contracts:

- UTF-8 TSV: one `text` or `text<TAB>pinyin` row per line, no header; optional
  pinyin uses lowercase syllables separated by apostrophes.
- JSON: `[{"text":"开源","readings":["kai'yuan"]}]`; `readings` is optional.

Imports are atomic and bounded to 1 MiB / 2048 rows; the normal hub term and
pronunciation validation applies. TTL must be positive and at most seven days.
`hotword_subscription_cache()` is a serde JSON local cache envelope;
`restore_hotword_subscription()` validates it and discards expired snapshots.
Hosts own file IO and must cap cache-file reads before deserialization. No new
network or filesystem access occurs inside the actor-owned hub.

The optional source sorts after Dictionary, Learned, Contacts and Calendar.
Identical phrases retain higher-layer spelling/source and add subscription
provenance. Small ASR budgets therefore cannot displace L1/L2 with feed terms.
Context privacy gates apply; expired entries are filtered even on immutable
reads, and actor expiry sweeps remove both rows and indices. Clear-all also
revokes this slot. Hosts can explicitly clear/expire it. This change provides
an integration API, not a subscription UI or background HTTP scheduler.

Tests cover TSV/JSON, malformed atomic replacement, TTL cache roundtrip,
expiry/index removal, privacy, priority and clear-all.

## Local validation

- `cargo test -p openless-core --lib`: 2364 passed, 12 ignored, no failures.
- `cargo clippy -p openless-core --lib --tests -- -D warnings`: passed.
- `cargo test -p micyou-dsp --lib`: 17 passed.
- `python3 scripts/sync-micyou.py --verify`: passed at the new upstream pin.
- `git diff --check`: passed.

No AOCI run, `CARGO_TARGET_DIR` override, new model downloads, or git push.
