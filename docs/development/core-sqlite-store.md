# Core SQLite storage

Branch: `feat/core-sqlite-storage`, based on `refactor/core-platform-decouple-final`.
Production data-directory constructors share `openless.sqlite3`; standalone
arbitrary-path constructors use a neighbouring scoped SQLite database. Do not
mix those constructors for one logical document. All three desktop preferences
adapters now use `at_data_dir_with_profile`; their failure fallback is memory-only.

## Early-build split preferences compatibility

Before opening a shared DB, startup checks for `preferences.json.sqlite3` left by
an early desktop adapter. With all repositories closed, it adopts the standalone
payload, timestamp, migration ledger and sticky write protection when the shared
preferences row is absent. Byte-identical payloads can also be consolidated. The
standalone DB and WAL/sidecars are preserved as
`preferences.json.sqlite3.consolidated.bak*`, never deleted. A durable intent
resumes interrupted archival before reopening a main file without its old WAL.

Divergent populated databases **fail closed**, including sync publication; no
wall-clock ordering is used to guess which edit wins. Inspect both databases,
close all repositories, then explicitly call
`store::resolve_split_preferences(data_dir, SplitPreferencesChoice::Shared)` or
`SplitPreferencesChoice::Standalone`. The original standalone database remains
archived; an unselected shared payload is retained in `store_meta` as
`split_preferences_previous_shared`. Encrypted restore recovery must finish
before consolidation; live connections prevent consolidation via lifecycle leases.

Regression tests compile the actual app/macOS/Windows adapter modules (only OS
path/profile discovery is injected), start with fresh/legacy/split directories,
perform real legacy cloud restore, edit through the adapter and restart.

## Persistence and source fidelity

- Bundled `rusqlite 0.37`; WAL (DELETE fallback), synchronous FULL, 5-second
  `busy_timeout`, foreign keys, 400-page checkpoint and a 2 MiB page cache.
  Private database permissions are applied before WAL creation.
- Forward-only schema migrations run under `BEGIN IMMEDIATE`, including the
  version read. Newer schemas are refused, not quarantined or downgraded.
- Schema v2 adds `source_document`: the original UTF-8 JSON bytes and the typed
  baseline are stored in the same transaction as imported rows and the SHA-256
  migration ledger. SQL columns/row payloads are typed projections, **not** a
  substitute for the original source.
- Row-document payload export (`DocHandle::document_bytes`, file payload helpers
  and `debug_document_bytes`) returns the original bytes when unchanged. After
  edits, it patches the typed delta into the raw source: unknown keys, nested
  values, aliases and omitted defaults survive. Untouched values use `RawValue`,
  preserving numeric precision and escape spellings without changing the JSON
  parser/security policy used by encrypted sync. Changed documents need not
  retain their original whitespace or object-key order.
- Activity's compact count-only representation and unknown day fields are
  retained alongside derived integer tables. Generic document payloads retain
  their original text. Expression profiles undergo owner-specific version,
  size, evidence-count and evidence validation before a ledger can commit.
- Existing v1 installations recover source fidelity from hash-verified
  `.migrated.bak` evidence without overwriting newer SQL values. If that evidence
  has been removed, original spelling cannot be reconstructed from v1 typed rows.
- Lazy import uses a cross-process migration lock and transactional read-back.
  Duplicate IDs roll back rows and ledger together. Interrupted imports verify
  source/backup hashes before retiring files; backups are never consumed.
- The bounded local migration budget is **256 MiB**, independent of the cloud
  JSON transport limit. A real history record larger than 15 MiB is covered by
  exact-source migration tests. Files above the local budget stay authoritative
  in the legacy read-only compatibility path, without a ledger or file rename;
  users must archive/trim them or use an offline migration before enabling writes.
  The local read-only row reader streams JSON independently of both the import
  budget and the 15 MiB cloud transport limit. A legal file larger than 256 MiB
  is exercised through actual `HistoryStore::list()` calls in both migration
  fallback and `OPENLESS_STORE_BACKEND=json` mode; deletion/clear remain refused.

## Cross-process read/modify/write

- History retention, upsert, checkpoint, reference edits and existence-checked
  updates read and mutate under the same SQLite `BEGIN IMMEDIATE` transaction.
  Upsert/retention applies row deltas rather than replacing the entire history.
  Material cleanup happens only after successful SQL commit.
- Dictionary deduplication, hit increments and edits, correction toggles,
  preference updates, vocabulary-preset mutations, routing updates, expression
  observations and activity increments likewise read inside their write
  transaction. Relevant usage/activity/style reads refresh persisted values.
- Style edits and startup normalisation compare their expected snapshot inside
  the write transaction. A competing edit causes a retryable-by-the-caller
  failure, never silent last-writer-wins replacement of stale state.
- Usage union/conflict detection and retention run in one SQL transaction.
  Window functions enforce count and exact UTF-8 payload-byte budgets without
  serializing the retained document to calculate its size.
- Subprocess tests contend on the same database, assert the 5000 ms timeout,
  verify lock waiting and timeout exhaustion, and check that both processes'
  increments survive. Lock contention must not quarantine a healthy database.
- Activity day totals and device contributions share one deferred read transaction
  (or the caller's existing transaction). A subprocess commits between the two
  SELECTs in a deterministic snapshot regression test. Application retention uses
  `DISTINCT date`, preserving 731 dates regardless of applications per day.

## Legacy cloud restore

The dictionary, correction rules, style packs and preferences are prepared and
validated before publication, then replaced in **one database transaction**.
A failed mid-batch write rolls back every structured replacement. Live caches
are updated only after commit; successful-write notifications follow the SQL
commit and the enclosing sync mutation owns generation publication.

Icon assets remain filesystem objects. Their previous images are retained while
the SQL transaction runs; SQL failure compensates both existing and new assets.
Compensation failure reports `OutcomeUnknown` and preserves recovery backups.
This is not a claim that filesystem assets and SQLite form a single power-loss
atomic resource manager; encrypted-sync journals retain their existing role.

## Damaged database recovery and read-only escape

- Startup runs `PRAGMA integrity_check`. Confirmed corruption/invalid headers
  trigger recovery, while busy, permission and newer-schema failures do not.
  A zero-length database with migration evidence is treated as truncation rather
  than silently accepting an empty fresh database.
- Recovery requires an exclusive lifecycle lease: databases used by live
  repositories/processes cannot be moved. The damaged main database and all
  sidecars are isolated in a private `openless.sqlite3.corrupt-<UUID>/` directory.
- A durable, validated `.recovery-pending` move plan fences startup and resumes
  an interrupted quarantine before SQLite can create a replacement. Sidecars
  move before the main file, preventing old WAL from attaching to a rebuilt DB.
- The replacement lazily reimports available `.migrated.bak` files without
  consuming them. Invalid backup content fails closed. With no backups, it
  rebuilds the schema, retaining the damaged evidence and emitting a warning.
  **SQL-only writes newer than legacy backups may be unrecoverable**; quarantine
  is evidence preservation, not an assertion that corrupt data can be recovered.
- Rebuilt old/empty data enters a **persistently sync-blocked recovery state**.
  `store::recovery_status(data_dir)` exposes the quarantine and blocked status;
  `require_sync_ready` blocks both legacy upload and encrypted-sync captures
  before they publish data or generate deletion tombstones. Local inspection
  and editing do not clear the block, nor does restarting.
- Keep syncing paused while inspecting quarantine/backup sources or selecting an
  independently verified offline restore. Only after explicitly choosing to
  accept the rebuilt local snapshot, close every repository and call
  `store::accept_recovered_local_data_for_sync(data_dir)`. Approval is bound to
  that recovery's identity; another corruption re-arms the block. This API is
  deliberately never called automatically by a constructor, edit or restore.
- `OPENLESS_STORE_BACKEND=json` bypasses disk SQLite entirely and reads original
  JSON or `.migrated.bak` evidence strictly read-only. Writes, explicit profile
  resets (including `UsageLedger::reset`) and SQLite rollback are refused.
  Tests cover both live usage JSON and backup-only usage evidence. Usage reads
  use their dedicated `{"version":1,"records":[...]}` object parser, preserving
  usage-specific version/count/size/record validation rather than using the generic
  row-array reader. Eight combinations cover empty/nonempty objects, live/backup
  sources and DataDir/file scopes, with append/clear/reset refusal and unchanged
  on-disk evidence. Preference salvage is memory-only.
  Set this before starting the process; it is not a live backend-switch API.
- Fault tests cover damaged headers, truncation, backup-based recovery, safe
  rebuild, interrupted sidecar quarantine, hash tampering, invalid profiles,
  newer-schema refusal, mid-batch restore failure and asset compensation.

## Offline rollback

`store::revert_data_dir(data_dir, force)` requires all repositories closed and
obtains an exclusive lifecycle lease. A sticky write marker guards against
silently discarding newer data, independent of wall-clock ordering. A VACUUM
snapshot and the original database are archived; JSON is restored by copying,
never consuming `.migrated.bak`. A durable pending marker blocks ordinary startup
until publication is resumed. Subsequently run a legacy JSON build, not this
SQLite build, against the restored directory.

## Validation and rollout limits

Local acceptance commands (run from `openless-all/app`):

```sh
cargo test -p openless-core --locked
cargo clippy -p openless-core --all-targets -- -D warnings
git diff --check
```

Local results after final read-only compatibility fixes: **2193 passed, 12 ignored**,
including integration/doc tests (excluding thirteen additional successful subprocess
fixture runs); Clippy exit 0
with warnings denied; `git diff --check` exit 0. Validation used an isolated
`CARGO_TARGET_DIR` under `/tmp`, two build jobs, and debug information/incremental
compilation disabled to avoid the shared mechanical-disk build backlog.

The five independent Android/macOS/Windows/app/shared lockfiles now include the
SQLite dependency graph. Each passed `cargo metadata --locked --offline
--format-version 1 --filter-platform x86_64-unknown-linux-gnu` and
`cargo check --locked --offline -p openless-core` using its own manifest/lockfile.
The entire Android host and `openless-tauri-shared` independent projects also
passed Linux-host `cargo check --locked --offline`. These checks are not native
GUI/NDK builds.

Local checks are not evidence of Android/OHOS cross-compilation, three-desktop CI, or exhaustive
process-kill/power-loss testing at every rollback/asset publication boundary.
Those remain rollout validation work. Existing public diagnostic/fault helpers
and standalone-constructor APIs retain compatibility; further API narrowing is
separate cleanup.

## Filesystem exclusions

No migration of `encrypted-sync/`, models, recordings, history-materials,
style-pack binary assets, rime/IME assets or process-leased dictation references.
The initial schema is `src/store/migrations/0001_init.sql`; raw-source retention
is `0002_source.sql`.
