-- One active vault per data directory. Only opaque record keys and metadata
-- are indexed. Staging, snapshots, the recovery cursor and intent are sealed.
CREATE TABLE IF NOT EXISTS sync_binding (
    slot       INTEGER PRIMARY KEY CHECK(slot = 1),
    vault      TEXT NOT NULL,
    device     TEXT NOT NULL,
    instance   TEXT NOT NULL,
    generation INTEGER NOT NULL DEFAULT 0,
    stage      TEXT
);
CREATE TABLE IF NOT EXISTS sync_anchor (
    slot    INTEGER PRIMARY KEY CHECK(slot = 1),
    payload BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS sync_records (
    scope   INTEGER NOT NULL,
    id      TEXT NOT NULL,
    working BLOB NOT NULL,
    base    BLOB,
    frozen  BLOB,
    applied BLOB,
    projected BLOB,
    PRIMARY KEY (scope, id)
);
CREATE TABLE IF NOT EXISTS sync_outbox (
    seq   INTEGER PRIMARY KEY AUTOINCREMENT,
    scope INTEGER NOT NULL,
    id    TEXT NOT NULL,
    UNIQUE (scope, id),
    FOREIGN KEY (scope, id) REFERENCES sync_records ON DELETE CASCADE
);
-- Slot 1 freezes the proposal. Slot 2 can acknowledge an upload without
-- rewriting a potentially large batch of ciphertext into the WAL.
CREATE TABLE IF NOT EXISTS sync_intent (
    slot    INTEGER PRIMARY KEY CHECK(slot IN (1,2)),
    payload BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS sync_stage (
    scope   INTEGER NOT NULL,
    id      TEXT NOT NULL,
    payload BLOB NOT NULL,
    PRIMARY KEY (scope, id)
);
CREATE TABLE IF NOT EXISTS sync_conflicts (
    scope INTEGER NOT NULL,
    id    TEXT NOT NULL,
    PRIMARY KEY (scope, id),
    FOREIGN KEY (scope, id) REFERENCES sync_records ON DELETE CASCADE
);
CREATE TABLE IF NOT EXISTS sync_settings (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    value BLOB NOT NULL
);
