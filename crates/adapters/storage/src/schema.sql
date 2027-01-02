PRAGMA foreign_keys=ON;
PRAGMA synchronous=FULL;
PRAGMA temp_store=MEMORY;
PRAGMA trusted_schema=OFF;
BEGIN IMMEDIATE;
CREATE TABLE IF NOT EXISTS profile(
 singleton INTEGER PRIMARY KEY CHECK(singleton=1), ready INTEGER NOT NULL DEFAULT 0,
 generation INTEGER NOT NULL DEFAULT 0, sequence INTEGER NOT NULL DEFAULT 0,
 binding TEXT, anchor BLOB, pulling INTEGER NOT NULL DEFAULT 0, publication BLOB,
 consent TEXT, channel_import BLOB);
INSERT OR IGNORE INTO profile(singleton) VALUES(1);
CREATE TABLE IF NOT EXISTS document(id TEXT PRIMARY KEY,payload BLOB NOT NULL,stamp INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS chronology ON document(stamp DESC,id DESC);
-- Local only. A superseded generation may still be leased by an in-flight request.
CREATE TABLE IF NOT EXISTS retired_credential(digest BLOB PRIMARY KEY NOT NULL);
CREATE TABLE IF NOT EXISTS operation(id TEXT PRIMARY KEY,digest BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS removal(id TEXT PRIMARY KEY);
-- Profile-private previews have the lifetime of their history row. Never journal them.
CREATE TABLE IF NOT EXISTS record_marker(
    record TEXT PRIMARY KEY NOT NULL REFERENCES document(id) ON DELETE CASCADE,
    protected BLOB NOT NULL, digests BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS record_material(
    record TEXT NOT NULL REFERENCES document(id) ON DELETE CASCADE,
    sequence INTEGER NOT NULL, kind INTEGER NOT NULL, image BLOB,
    PRIMARY KEY(record,sequence)
);
-- A reused recording ID must never splice two different captures during playback.
CREATE TABLE IF NOT EXISTS audio(
 instance INTEGER PRIMARY KEY AUTOINCREMENT,
 id TEXT UNIQUE NOT NULL,frames INTEGER NOT NULL CHECK(frames>0));
CREATE TABLE IF NOT EXISTS frame(recording TEXT REFERENCES audio(id) ON DELETE CASCADE,ordinal INTEGER,format TEXT NOT NULL,samples BLOB NOT NULL,PRIMARY KEY(recording,ordinal));
CREATE TABLE IF NOT EXISTS replica(scope INTEGER,id TEXT,working BLOB,base BLOB,frozen BLOB,stage BLOB,pending INTEGER,PRIMARY KEY(scope,id));
CREATE INDEX IF NOT EXISTS outbox ON replica(scope,pending);
-- Official application rankings are device-local. Aggregated rows can
-- outlive the associated transcript and must never enter the sync outbox.
CREATE TABLE IF NOT EXISTS sync_activity(singleton INTEGER PRIMARY KEY CHECK(singleton=1), last_success INTEGER NOT NULL);
-- A capture owns one immutable, transcript-free measurement. Its lifetime
-- is independent of the optional retained history and audio rows.
CREATE TABLE IF NOT EXISTS activity_sample(
    record TEXT PRIMARY KEY,stamp INTEGER NOT NULL,payload BLOB NOT NULL);
CREATE INDEX IF NOT EXISTS activity_chronology ON activity_sample(stamp);
CREATE TABLE IF NOT EXISTS imported_app_activity(
    stamp INTEGER NOT NULL, app TEXT NOT NULL, tally INTEGER NOT NULL, PRIMARY KEY(stamp, app));
-- Automatic offers are scoped to this connection and never enter the outbox.
CREATE TEMP TABLE IF NOT EXISTS offers(singleton INTEGER PRIMARY KEY,payload BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS expression_evidence(singleton INTEGER PRIMARY KEY,revision INTEGER NOT NULL,signals BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS extension(document TEXT PRIMARY KEY,data BLOB NOT NULL);
-- Absolute directory grants are device-local capabilities, never replica documents.
CREATE TABLE IF NOT EXISTS local_directory(id INTEGER PRIMARY KEY, path TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS directory_settings(
    singleton INTEGER PRIMARY KEY CHECK(singleton=1), note INTEGER REFERENCES local_directory(id));
PRAGMA user_version=1;
COMMIT;
