PRAGMA foreign_keys=ON;
PRAGMA synchronous=FULL;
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
CREATE TABLE IF NOT EXISTS operation(id TEXT PRIMARY KEY,digest BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS removal(id TEXT PRIMARY KEY);
-- A reused recording ID must never splice two different captures during playback.
CREATE TABLE IF NOT EXISTS audio(
 instance INTEGER PRIMARY KEY AUTOINCREMENT,
 id TEXT UNIQUE NOT NULL,frames INTEGER NOT NULL CHECK(frames>0));
CREATE TABLE IF NOT EXISTS frame(recording TEXT REFERENCES audio(id) ON DELETE CASCADE,ordinal INTEGER,format TEXT NOT NULL,samples BLOB NOT NULL,PRIMARY KEY(recording,ordinal));
CREATE TABLE IF NOT EXISTS replica(scope INTEGER,id TEXT,working BLOB,base BLOB,frozen BLOB,stage BLOB,pending INTEGER,PRIMARY KEY(scope,id));
CREATE INDEX IF NOT EXISTS outbox ON replica(scope,pending);
CREATE TABLE IF NOT EXISTS extension(document TEXT PRIMARY KEY,data BLOB NOT NULL);
PRAGMA user_version=1;
COMMIT;
