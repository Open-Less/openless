# Offline SQLite recovery

Stop every host using the profile. Preserve the databases, WAL sidecars, migrated source and attachments together. Finish pending encrypted restore recovery before resolving a split store.

If `openless.sqlite3` and `preferences.json.sqlite3` disagree, inspect both payloads. With the lifecycle lock held exclusively by the recovery operation, call [resolve_split_preferences](../../crates/core/src/store/mod.rs) with the operator’s choice of `Shared` or `Standalone`. The standalone archive is `preferences.json.sqlite3.consolidated.bak*`. An unselected shared payload remains in `store_meta` as `split_preferences_previous_shared`.

For read-only diagnostics, set `OPENLESS_STORE_BACKEND=json` before starting the process. If any entry is incompatible, use a compatible client to inspect the original. A partial history view is unsafe as a restore source.

Run `store::revert_data_dir` offline only. [Recovery tests](../../crates/core/src/store/safety_tests.rs) cover interrupted imports and rollback.
