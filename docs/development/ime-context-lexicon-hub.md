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

## Voice consumers

`export_voice_hotwords` uses the current verified editor (enter + refresh with an empty composition is sufficient). It returns a `voice_hotwords` event with the same `text`, `source`, `sources`, `strength` fields and no keyboard snapshot. A restricted scene returns an empty list; stale native editor state is rejected. The requested budgets are capped at 128 phrases and 8,192 UTF-8 phrase bytes, excluding transport syntax. An oversized phrase is skipped without evicting an already selected phrase. L2 voice requires repeated selection evidence; the sidecar uses a 30-day history, with age weighting and rejection filtering. A standalone Rust caller can use `LexiconHub::export_voice_hotwords` with its own explicit `PrivacyPolicy` and L2 view.

Use `LexiconHit::text` for `compile_dictation_prompt`'s glossary and for string-only ASR adapters; `DictionaryHotword::from(hit)` is available for typed ASR adapters. Export does not start ASR, send data to a provider, or grant consent to do so. Fetch at the point of use and discard on field/permission changes; the adapter remains responsible for provider consent and for respecting any lower provider-specific limit.
