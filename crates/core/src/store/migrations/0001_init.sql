-- Schema v1: structured OpenLess data previously kept in one JSON file per store.
--
-- Every table keeps the canonical JSON payload as the authoritative column and
-- only derives columns for ordering, retention and lookup. Unknown fields, alias
-- spellings and numeric shapes therefore survive a round trip unchanged, which
-- is what `persistence::ensure_lossless_value` requires.

CREATE TABLE IF NOT EXISTS schema_migration (
    version       INTEGER PRIMARY KEY,
    applied_at_ms INTEGER NOT NULL,
    app_version   TEXT    NOT NULL
);

-- Idempotency ledger for the one-time import of a legacy JSON file.
-- `.migrated.bak` files are evidence, never the criterion.
CREATE TABLE IF NOT EXISTS migration_source (
    legacy_name    TEXT    PRIMARY KEY,
    sha256         TEXT    NOT NULL,
    bytes          INTEGER NOT NULL,
    rows           INTEGER NOT NULL,
    migrated_at_ms INTEGER NOT NULL
);

-- Store-wide bookkeeping (revert safety, last write watermark).
CREATE TABLE IF NOT EXISTS store_meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- Single-document payloads: preferences, vocab presets, app style routing, ...
CREATE TABLE IF NOT EXISTS store_document (
    name          TEXT    PRIMARY KEY,
    payload       TEXT    NOT NULL,
    revision      INTEGER NOT NULL DEFAULT 0,
    updated_at_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS store_document_updated ON store_document(updated_at_ms);

-- history.json replacement. `seq` is a monotonically decreasing insertion key so
-- "newest first" stays O(1) without rewriting the whole table.
CREATE TABLE IF NOT EXISTS history_session (
    id                 TEXT    PRIMARY KEY,
    seq                INTEGER NOT NULL,
    created_at         TEXT    NOT NULL,
    created_at_ms      INTEGER NOT NULL,
    source             TEXT    NOT NULL,
    error_code         TEXT,
    has_audio_recording INTEGER,
    duration_ms        INTEGER,
    payload            TEXT    NOT NULL
);
CREATE INDEX IF NOT EXISTS history_seq ON history_session(seq);
CREATE INDEX IF NOT EXISTS history_recent ON history_session(created_at_ms DESC, id DESC);
CREATE INDEX IF NOT EXISTS history_source_recent ON history_session(source, created_at_ms DESC);
CREATE INDEX IF NOT EXISTS history_recording ON history_session(error_code)
    WHERE error_code = 'recording';

-- dictionary.json replacement.
CREATE TABLE IF NOT EXISTS dictionary_entry (
    id         TEXT    PRIMARY KEY,
    seq        INTEGER NOT NULL,
    phrase     TEXT    NOT NULL,
    phrase_key TEXT    NOT NULL,
    enabled    INTEGER NOT NULL,
    hits       INTEGER NOT NULL,
    note       TEXT,
    created_at TEXT,
    payload    TEXT    NOT NULL
);
CREATE INDEX IF NOT EXISTS dictionary_seq ON dictionary_entry(seq);
CREATE INDEX IF NOT EXISTS dictionary_phrase ON dictionary_entry(phrase_key);
CREATE INDEX IF NOT EXISTS dictionary_rank ON dictionary_entry(enabled, hits DESC, seq);

-- correction-rules.json replacement.
CREATE TABLE IF NOT EXISTS correction_rule (
    id          TEXT    PRIMARY KEY,
    seq         INTEGER NOT NULL,
    pattern     TEXT    NOT NULL,
    replacement TEXT    NOT NULL,
    enabled     INTEGER NOT NULL,
    source      TEXT    NOT NULL,
    created_at  TEXT,
    payload     TEXT    NOT NULL
);
CREATE INDEX IF NOT EXISTS correction_seq ON correction_rule(seq);
CREATE INDEX IF NOT EXISTS correction_enabled ON correction_rule(enabled, seq);

-- style-packs.json replacement. Icon binaries stay in style-pack-assets/.
CREATE TABLE IF NOT EXISTS style_pack (
    id         TEXT    PRIMARY KEY,
    seq        INTEGER NOT NULL,
    name       TEXT    NOT NULL,
    kind       TEXT    NOT NULL,
    base_mode  TEXT    NOT NULL,
    enabled    INTEGER NOT NULL,
    active     INTEGER NOT NULL,
    icon_path  TEXT,
    updated_at TEXT,
    payload    TEXT    NOT NULL
);
CREATE INDEX IF NOT EXISTS style_pack_order ON style_pack(seq);

-- activity.json replacement: one row per day plus per-source and per-app counts.
CREATE TABLE IF NOT EXISTS activity_day (
    date        TEXT    PRIMARY KEY,
    count       INTEGER NOT NULL,
    chars       INTEGER NOT NULL,
    duration_ms INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS activity_source (
    date        TEXT    NOT NULL,
    source      TEXT    NOT NULL,
    count       INTEGER NOT NULL,
    chars       INTEGER NOT NULL,
    duration_ms INTEGER NOT NULL,
    PRIMARY KEY (date, source)
);
CREATE TABLE IF NOT EXISTS activity_app_count (
    apps_file TEXT    NOT NULL,
    date      TEXT    NOT NULL,
    app       TEXT    NOT NULL,
    count     INTEGER NOT NULL,
    PRIMARY KEY (apps_file, date, app)
);

-- service-usage.json replacement, deduplicated by record id.
CREATE TABLE IF NOT EXISTS usage_record (
    id                      TEXT    PRIMARY KEY,
    occurred_at_ms          INTEGER NOT NULL,
    kind                    TEXT    NOT NULL,
    purpose                 TEXT    NOT NULL,
    outcome                 TEXT    NOT NULL,
    provider                TEXT,
    service                 TEXT,
    protocol                TEXT,
    channel                 TEXT,
    model                   TEXT,
    audio_ms                INTEGER,
    input_tokens            INTEGER,
    output_tokens           INTEGER,
    cached_input_tokens     INTEGER,
    cache_write_input_tokens INTEGER,
    reasoning_tokens        INTEGER,
    synthesized_characters  INTEGER,
    payload                 TEXT    NOT NULL
);
CREATE INDEX IF NOT EXISTS usage_retention ON usage_record(occurred_at_ms DESC, id DESC);
