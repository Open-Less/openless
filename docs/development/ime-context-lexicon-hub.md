# Unified Context Lexicon Hub (v1)

`openless-core::ime_context_lexicon::LexiconHub` is a platform-independent, actor-local lexicon. It reads the existing enabled `DictionaryEntry` format (L1) and consumes a read-only view of existing `LearningStore` / Rank32 sidecar data (L2). It owns independent, in-memory snapshots for contacts (L3) and calendar (L4). No contact or calendar store is opened by Core, and external-only candidates do not generate learning or rejection entries. A phrase has one winning source and an ordered `sources` list; priority is dictionary > learned > contacts > calendar.

## Android / HarmonyOS protocol

Check the `context_lexicon_v1` feature via `capabilities`. All commands use the existing version-1 `Envelope` and the actor's **shared monotonically increasing request IDs**. Send through `dispatch`, or call `ime_live_host` with the operation named exactly like the command. Named operations take the **same full envelope**, not a second payload shape. Updates replace the corresponding snapshot atomically; an invalid payload does not partially modify it.

| `command.command` | Fields |
| --- | --- |
| `update_context_dictionary` | `entries`: existing `DictionaryEntry[]`; optional `readings`: phrase → array of pronunciations |
| `update_contacts_context` | `entries`: `{name: Term, nickname?: Term, note?: Term}[]` |
| `update_calendar_context` | `entries`: `{starts_at_unix_secs: number, title: Term, location?: Term}[]` |
| `clear_external_context` | `layer`: `contacts`, `calendar`, or `all` (default) |
| `export_voice_hotwords` | `budget`: `{max_words: number, max_bytes: number}` |

`Term` is `{text: string, readings?: string[]}`. Example:

```json
{"version":1,"request":"42","command":{"command":"update_contacts_context","entries":[{"name":{"text":"欧阳","readings":["ou'yang"]}}]}}
```

Supply only permission-filtered strings, never contact IDs, phone numbers, addresses, attendees, or event descriptions. Omit a nickname, note, or location unless it is appropriate as a standalone term. For Hanzi keyboard recall, the adapter supplies lowercase pinyin with apostrophes between syllables; Core indexes `ouyang` and `oy` without guessing a pronunciation. Multiple readings are allowed (max four). Unannotated alphabetic ASCII terms have a literal index; unannotated dictionary terms can also promote an exact native decoder match. The per-update entry ceiling is 2,048. External snapshots are not persisted; on permission loss discard any outstanding platform refresh, send `clear_external_context` on the actor, and discard results previously cached by the consumer. Refresh calendar snapshots as the window moves to pick up newly relevant events. Core uses its own UTC time for the inclusive ±7-day filter, weakens terms hourly with distance, and drops expired terms/index keys on the next actor dispatch.

The shipped `plan_pro` → `publish_primary`/`publish_pro` pipeline adds up to eight lexicon terms for full-pinyin and initials, deduplicates them against native rows, and scores them in the deterministic reranker. It preserves raw fallback and frozen primary candidate mappings. `lexicon_matches` reports the provenance of exposed rows for its candidate revision. Replacements/revocation invalidate old lexicon exposures, outstanding presses and undo state rather than rebinding an old candidate ID. The existing verified-editor and scene gates prevent private recall in password, unknown, OTP and payment scenes; turning personalization off also disables L2–L4. Adapters must send focus and scene transitions before requesting candidates.

## Context-aware polish and rejection feedback

`update_context_correction_rules` accepts `rules: CorrectionRule[]` without changing the existing desktop schema. Enabled, non-identity rules lower the ranking of their pattern in both generic and Pro reranking; disabled/invalid rules are ignored. The same patterns become polish avoidance terms. Explicit candidate rejection and an acknowledged raw-selection rejection also contribute avoidance terms. Their text is held only in a bounded, zeroized, actor-local sidecar view (not learning snapshots); forgetting a pair or clearing learning removes its hint as well. Merely displaying a candidate does not record rejection.

`export_polish_lexicon_context` accepts `cursor_context_enabled` (pass the existing `cursorContextEnabled` setting) and `sensitive` (host OTP/payment/sensitive classification). It emits `polish_lexicon_context` with `{preferred, avoided}` and no editor snapshot. Fetch against the current verified editor; discard on focus, consent, scene or permission changes. Password/unknown/restricted scenes, disabled personalization, disabled cursor context, or `sensitive: true` return empty context. Existing scene restrictions still apply even if `sensitive` is false.

The shared 8,192-byte phrase budget reserves at most 64 avoidance terms first, then at most 128 preferred terms in L1 > L2 > L3 > L4 order. Terms are deduplicated and avoidance wins conflicts. Metadata, dictionary notes and contact-note-only terms are not exported. Controls, email/URL-like strings, password/OTP markers and runs of four or more ASCII digits are excluded as defense in depth; this is not a substitute for adapter permission filtering and sensitive-scene classification. Calendar entries remain limited to the existing seven-day window.

Rust consumers use `LexiconHub::export_polish_context` and `prompt_compose::compose_polish_prompts_with_lexicon`. The latter preserves the legacy prompt compiler, rechecks privacy/sensitivity/cursor gates, and appends JSON-escaped vocabulary as explicitly untrusted **user data**, never system instructions. Legacy `compose_polish_prompts`, `DictionaryEntry`, `CorrectionRule`, and desktop configuration remain unchanged. This Core API does not independently enable a desktop/platform caller: adapters must pass the exported context into the new composition entry point and obtain provider consent before transmission.

### Validation

From `openless-all/app`, run `cargo test -p openless-core --lib` and `cargo clippy -p openless-core --lib --tests -- -D warnings`. The polish regression suite covers layer ordering, shared budgets, deduplication, metadata/secret filtering, cursor and privacy gates, prompt-channel isolation, manual-rule ranking, and sidecar forgetting. Local verification for this change: **2,319 passed, 11 ignored, 0 failed**, with strict Clippy passing. No AOCI or target-directory override is required.

## Voice consumers

`export_voice_hotwords` uses the current verified editor (enter + refresh with an empty composition is sufficient). It returns a `voice_hotwords` event with the same `text`, `source`, `sources`, `strength` fields and no keyboard snapshot. A restricted scene returns an empty list; stale native editor state is rejected. The requested budgets are capped at 128 phrases and 8,192 UTF-8 phrase bytes, excluding transport syntax. An oversized phrase is skipped without evicting an already selected phrase. L2 voice requires repeated selection evidence; the sidecar uses a 30-day history, with age weighting and rejection filtering. A standalone Rust caller can use `LexiconHub::export_voice_hotwords` with its own explicit `PrivacyPolicy` and L2 view.

Use `LexiconHit::text` for `compile_dictation_prompt`'s glossary and for string-only ASR adapters; `DictionaryHotword::from(hit)` is available for typed ASR adapters. Export does not start ASR, send data to a provider, or grant consent to do so. Fetch at the point of use and discard on field/permission changes; the adapter remains responsible for provider consent and for respecting any lower provider-specific limit.
