# Core SQLite Store — Caller & Recovery Runbook

Structured local documents share `openless.sqlite3` under the profile's data directory (`Scope::DataDir`), while standalone file constructors use `<file>.sqlite3` (`Scope::File`). Implementation, schema migrations (`0001_init.sql`, `0002_source.sql`), and PRAGMA/durability assertions live in [`openless-core/src/store/`](../../openless-all/app/crates/openless-core/src/store/mod.rs) and [`store/tests.rs`](../../openless-all/app/crates/openless-core/src/store/tests.rs) (temporarily under `openless-all/app/crates/` pending workspace relocation).

## Non-Code Caller & Operator Contracts

1. **Never mix scopes for one logical document**: Production hosts must use `BackendRepositories::open_persistent` / `PreferencesStore::at_data_dir_with_profile` rather than opening standalone `preferences.json.sqlite3` alongside `openless.sqlite3`.
2. **Divergent split-preferences recovery**: If both `openless.sqlite3` and a legacy `preferences.json.sqlite3` contain different preference payloads, opening **fails closed** (including cloud sync publication) — no wall-clock ordering is used to guess a winner.
   - Inspect both databases, close all open repositories (exclusive `.store-lifecycle.lock`), and finish any pending encrypted restore recovery.
   - Explicitly call `openless_core::store::resolve_split_preferences(data_dir, SplitPreferencesChoice::Shared | SplitPreferencesChoice::Standalone)`.
   - The standalone database and WAL sidecars are archived as `preferences.json.sqlite3.consolidated.bak*`; an unselected shared payload is retained in `store_meta` under `split_preferences_previous_shared`.
3. **Read-only legacy JSON escape hatch**: Set `OPENLESS_STORE_BACKEND=json` **before process start** to bypass on-disk SQLite completely and read original JSON or `.migrated.bak` files strictly read-only (writes, resets, and SQLite rollbacks are refused).
4. **Offline rollback**: Only run `store::revert_data_dir` while every host for that directory is stopped.
5. **Intentional filesystem exclusions**: `encrypted-sync/`, downloaded local ASR models, audio recordings, `history-materials/`, style-pack binary assets, Rime/IME assets, and process-leased dictation references stay on the filesystem outside SQLite.

> Note: Power-loss durability still depends on OS/storage honoring `fsync`; `store/tests.rs` and `store/safety_tests.rs` verify SQLite PRAGMAs, WAL durability, corruption quarantine, and concurrent import contracts.
