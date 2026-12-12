# PR #1544: joint suggestions, personal knowledge, glide scoring

## Scope and licensing

This change is Rust backend infrastructure, not Android/Harmony UI rollout or a
mobile quality certification. No proprietary vocabulary, weights, candidate
outputs, or training data were used. Emoji intent labels are a small locally
authored rule set, not a CLDR import or a trained semantic model.

## Joint suggestions

`ime_joint::{joint_candidates, co_rank}` and
`MixedInput::joint_suggestions` expose opt-in casing/spacing/emoji alternatives.
The exact supplied text remains first; approved canonical names only replace
whole ASCII tokens. Han/ASCII boundaries may receive spaces. Emoji match exact
positive emotion/action intents, avoiding substring false positives such as
“不开心”. Both options default off. Exact fields, URL-like strings, email-like
strings and backtick code bypass transformations.

These are presentation suggestions, **not** existing commit identities. The host
must create fresh transaction-bound candidates before publishing a selectable
frame. The lossless mixed-input candidate API is deliberately unchanged. This
is not an English language model or arbitrary whole-sentence translation.

## Personal knowledge v1

`ime_knowledge_sync` defines a dataset epoch, kind (frequency/new word/rejection),
text, device identity, logical clock, cumulative value and deletion flag.

* Device clocks are strictly monotonic on local writes; device IDs are unique,
  authenticated and not reused after restore. Values are cumulative per
  `(kind,text,device)`, not increments to re-add on replay.
* Merge is component-wise maximum of clock/value and OR of deletion, making
  it associative, commutative and idempotent. Concurrent device counters sum
  with saturation. Rejection/new-word values represent positive evidence.
* Any tombstone suppresses that `(kind,text)` across **all** devices, regardless
  of later clock values. There is intentionally no same-epoch resurrection or
  tombstone garbage collection. Relearning needs a separately authorized new
  dataset epoch, not a timestamp override.
* `export_since` filters live records using per-device acknowledged clocks but
  always retransmits enabled kinds' tombstones. Acknowledgements must come from
  durable successful merges. `export_encrypted_since` seals this delta using
  existing E2EE XChaCha20-Poly1305/random-nonce primitives, with dataset version
  and epoch authenticated in AAD. Full export is a valid replayable delta.
* Epoch mismatch, malformed records, authentication failure and capacity
  overflow reject before mutation. At most 100,000 stored records; text/device
  byte lengths and encrypted input sizes are bounded.
* Rejection sync is independently opt-in. Disabling it neither exports nor
  imports rejection records, but does not silently delete local rejection data.
* `revoke` wipes owned text/counter buffers, drops all state and permanently
  rejects subsequent import/export on that object. Debug output redacts text.

The existing account/device authorization service must supply the authorized
key and epoch; this module does not authenticate device membership itself.
It stores no key. Production orchestration must persist tombstones/epoch and
revocation atomically, delete persisted cache and revoke/rotate device keys
through existing E2EE account machinery. Do not recreate an object at the old
epoch to bypass revocation. No raw keys, plaintext deltas or personal text belong
in transport logs. No raw keystrokes, contacts, calendar or touch calibration are
in this contract. Network scheduling and platform storage/UI wiring are outside
this backend change.

## Glide

Dictionary validation now accepts up to 100,000 distinct lowercase words (32
bytes per word). An implicit lexicographic trie shares prefix alignment work.
Monotone dynamic programming supports dwell, repeated letters without mandatory
loops and uneven speed; softened geometric costs tolerate neighbor offsets.
Only active-prefix alignment rows are retained, bounding DP workspace by word
length times the 32 resampled points, not vocabulary times points. Existing
calibration, privacy gates, length/corner terms and deterministic lexical ties
remain. Multiple ambiguous words retain separate candidate identities.

This remains bounded single-word dictionary decoding, not multiword WFST search
or a claim of measured mobile P95/real-trajectory accuracy. Very large vocabulary
CPU cost still requires device profiling. OOV and degenerate traces retain the
existing explicit behavior.

## Validation

Run from `openless-all/app` without overriding `CARGO_TARGET_DIR`:

```
cargo test -p openless-core --lib
cargo clippy -p openless-core --lib --tests -- -D warnings
```

Tests cover casing/spacing, protected literals, opt-in and negative intents,
first-slot preservation, deduplication/limits, offline replay/order convergence,
cross-device delete-wins, cumulative frequency, incremental tombstone retention,
rejection opt-in, malformed atomic rejection, nonce uniqueness, ciphertext
mutation/wrong key/epoch rejection, revocation, repeated-letter ambiguity,
neighbor offset, and a vocabulary above the previous 1,024-word ceiling.
No AOCI or publication/push is required.
