# Core SQLite store recovery runbook

Implementation and executable storage contracts live in [`openless-core/src/store/`](../../openless-all/app/crates/openless-core/src/store/). Read the source and tests for schema, migrations, PRAGMAs, and durability behavior.

## Operator rules

- Use `BackendRepositories::open_persistent` or `PreferencesStore::at_data_dir_with_profile` for profile data. Do not open a standalone preferences database beside `openless.sqlite3` for the same logical document.
- If `openless.sqlite3` and legacy `preferences.json.sqlite3` diverge, the store fails closed. Stop every repository, inspect the databases, finish pending encrypted-restore recovery, then call `openless_core::store::resolve_split_preferences` with an explicit `Shared` or `Standalone` choice. Do not choose by timestamp.
- Set `OPENLESS_STORE_BACKEND=json` before process start only for the read-only legacy JSON escape hatch. It refuses writes, resets, and SQLite rollback operations.
- Run `store::revert_data_dir` only while every host using the data directory is stopped.

Encrypted sync, downloaded ASR models, recordings, history materials, style-pack binary assets, Rime assets, and process-leased dictation references remain outside SQLite by design.
