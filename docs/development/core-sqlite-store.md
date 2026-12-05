# PR 2 — SQLite storage work in progress

Branch: `feat/core-sqlite-storage`, based on `refactor/core-platform-decouple-final`.
This is **not yet a release-ready implementation of the approved design**.
Passing the existing tests does not establish the missing guarantees below.

## Implemented

- `rusqlite 0.37` with bundled SQLite; workspace C compilation flags and OHOS
  toolchain-change cleanup for `libsqlite3-sys`.
- Data-directory database `openless.sqlite3`, WAL (DELETE fallback when SQLite
  reports a different file-backed mode), synchronous FULL, 5 s busy timeout,
  foreign keys, 400-page auto checkpoint and a 2 MiB page cache.
- `PRAGMA user_version`, schema migration audit table, forward-only v1 schema;
  newer schemas are refused. Private database permissions precede WAL creation.
- Row tables for history, dictionary, corrections, style-pack metadata, usage
  and activity; document payloads for preferences, presets, routing and profiles.
  Preferences preserve unknown keys through existing repository semantics.
- Lazy per-document import with a cross-process migration lock, SHA-256 ledger,
  read-back **inside the importing transaction**, and legacy `.migrated.bak`
  evidence. Failure rolls back both rows and ledger. Duplicate IDs are rejected
  by the read-back comparison rather than silently collapsing records.
- Repository integration with virtual JSON paths for the existing sync gate.
  Row-backed writes notify the gate and contribute to `local_modified_at`.
  E2EE journals and binary assets stay in the filesystem.
- Offline `store::revert_data_dir(data_dir, force)`: lifetime shared file leases
  prevent rollback with live connections; rollback obtains an exclusive lease.
  A sticky write marker, not wall-clock ordering, guards against silently
  discarding newer data. A VACUUM snapshot and the original database are kept;
  legacy files are restored by copying, never consuming `.migrated.bak` files.
  A durable pending marker blocks ordinary startup during rollback; re-running
  the function resumes publication after interruption. Call this only with all
  repositories closed, and subsequently run a legacy build against the JSON.
- Existing repository / sync / host tests adapted to query the database instead
  of assuming that saving creates a JSON file. Migration/revert safety tests are
  in `src/store/safety_tests.rs`.

Standalone arbitrary-path constructors currently use a neighbouring scoped
SQLite database; production data-directory constructors share `openless.sqlite3`.
Hosts must not mix the two constructors for one logical document.

## Not yet implemented / release blockers

1. **Cross-process read-modify-write isolation**: `BEGIN IMMEDIATE` protects SQL
   writes, but several repositories still read outside that transaction, some
   with process-local caches. Two writers can overwrite one another. History
   upsert/checkpoint/reference updates still replace all rows in some paths.
   Usage retention still serializes the retained set in memory to calculate its
   byte budget. Move these operations and retention decisions into one SQL
   transaction before claiming the intended P0 concurrency/performance benefit.
2. **Canonical source preservation**: typed row imports serialize normalized
   records. Backups retain the original bytes, but row payloads do not retain
   exact alias spellings, whitespace or omitted default fields as required by
   the design. Activity has derived integer tables rather than an authoritative
   raw payload. Generic document migration also needs owner-specific validation
   (in particular expression profile limits) before committing the ledger.
3. **Legacy cloud restore atomicity**: `cloud_sync.rs` now calls repositories,
   but its structured replacements are separate SQL transactions and the asset
   transaction commits first. Convert the entire structured replacement into
   one DB transaction, with appropriate asset compensation and generation
   handling, before claiming atomic legacy restore.
4. **Corrupt database escape/recovery**: integrity-check, database quarantine,
   backup-based JSON fallback, and the strictly read-only
   `OPENLESS_STORE_BACKEND=json` escape path are still missing. Startup should
   not silently fall back to empty in-memory style/activity repositories when
   the database or migration has failed.
5. **Lifecycle / migration edges**: lazy import and post-commit rename need
   process-kill fault tests and backup-hash verification on interrupted imports.
   Rollback needs subprocess fault tests for each publish/archive boundary and
   path validation hardened against tampered on-disk plans. There is no legacy
   JSON write backend in this new build; revert is intended for an older build.
6. **Portability validation**: only local Linux Rust checks/tests have run. The
   approved Android/OHOS cross-check and three desktop CI coverage are not yet
   added/run. Other host lockfiles may need updating for bundled SQLite.
7. **API cleanup**: raw payload / fault-injection diagnostic functions are public
   to support integration tests. Narrow their production exposure and consolidate
   standalone versus data-directory constructor semantics.

## Local validation of this WIP

- `cargo test -p openless-core --locked`: **2157 passed, 12 ignored**, including
  integration tests and doc tests; exit 0.
- `cargo clippy --locked -p openless-core --all-targets -- -D warnings`: exit 0.
- `git diff --check`: exit 0.
- No push or PR creation. These results do **not** close the release blockers
  listed above, and are not evidence of five-host compilation or power-loss
  durability. Existing tests use semantic round trips, not exact source payload
  byte preservation.

## Filesystem exclusions

No migration of `encrypted-sync/`, models, recordings, history-materials,
style-pack binary assets, rime/IME assets or process-leased dictation references.
The initial schema is `src/store/migrations/0001_init.sql`.
