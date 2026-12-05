# Core SQLite storage

Branch: `feat/core-sqlite-storage`, based on `refactor/core-platform-decouple-final`.
Production data-directory constructors share `openless.sqlite3`; standalone
arbitrary-path constructors use a neighbouring scoped SQLite database. Do not
mix those constructors for one logical document.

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
- `OPENLESS_STORE_BACKEND=json` bypasses disk SQLite entirely and reads original
  JSON or `.migrated.bak` evidence strictly read-only. Writes, explicit profile
  resets and SQLite rollback are refused. Preference salvage is memory-only.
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

Local results: **2176 passed, 12 ignored**, including integration/doc tests
(excluding three additional successful subprocess fixture runs); Clippy exit 0
with warnings denied; `git diff --check` exit 0. Validation used an isolated
`CARGO_TARGET_DIR` under `/tmp`, two build jobs, and debug information/incremental
compilation disabled to avoid the shared mechanical-disk build backlog.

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
