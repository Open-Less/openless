# Offline IME hotword context

`ime_offline_asr::OfflineImeConfig::from_lexicon` snapshots the existing Unified
Context Lexicon Hub with the capture's privacy policy, learned terms and clock.
The hub owns L1 dictionary > L2 learning > L3 contacts > L4 calendar ranking,
permission filtering and the ±7-day calendar window. The snapshot uses at most
100 terms / 8192 UTF-8 bytes; case-insensitive duplicates are dropped. Control
characters and sherpa text-grammar delimiters (`:`, `#`, backslash) are rejected,
not interpolated or shell-escaped. No model files or dependencies are added.

Platform adapters must implement the updated `OfflineImeBackend::start(package,
config)` contract: map `config.hotwords()` to per-stream sherpa hotwords and
`config.hotwords_score()` (1.3) to the recognizer decoder config. Use
`OfflineImeConfig::start` to wrap the returned stream. Partial and final results
are normalized before reaching the speech transaction; original sample coverage
is preserved. Dictionary ASCII identifier casing overrides the built-in GitHub,
Python and OpenLess table. Whole identifiers only are replaced; Chinese and
punctuation remain unchanged. `always` is changed only if the dictionary supplies
a preferred casing.

Integration boundary: this repository currently has no implementation of
`OfflineImeBackend`. This change provides and tests the core session contract and
normalizing wrapper, but does not claim that any shipped platform's native sherpa
capture path already consumes it. Native host wiring and an audio-level biasing
smoke test remain necessary before claiming end-to-end device activation.
