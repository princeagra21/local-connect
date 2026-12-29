CREATE TABLE local_identity (
 singleton INTEGER PRIMARY KEY CHECK(singleton=1), public_id TEXT NOT NULL, public_key BLOB NOT NULL,
 protected_key BLOB NOT NULL, created_at INTEGER NOT NULL DEFAULT(unixepoch())
);
CREATE TABLE peers (
 key BLOB PRIMARY KEY CHECK(length(key)=32), public_id TEXT NOT NULL, name TEXT NOT NULL,
 last_verified INTEGER, endpoint TEXT, certificate BLOB
);
CREATE TABLE outgoing_devices (
 peer BLOB PRIMARY KEY REFERENCES peers(key), label TEXT NOT NULL, grant_id BLOB NOT NULL UNIQUE,
 paired_at INTEGER NOT NULL DEFAULT(unixepoch()), pending INTEGER NOT NULL
);
CREATE TABLE incoming_grants (
 grant_id BLOB PRIMARY KEY, peer BLOB NOT NULL REFERENCES peers(key),
 approved INTEGER NOT NULL DEFAULT(unixepoch()), revoked INTEGER, last_used INTEGER,
 scopes TEXT NOT NULL DEFAULT 'screen,input,clipboard', revision INTEGER NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX live_grant ON incoming_grants(peer) WHERE revoked IS NULL;
CREATE TABLE removals (
 grant_id BLOB PRIMARY KEY, peer BLOB NOT NULL REFERENCES peers(key),
 created_at INTEGER NOT NULL DEFAULT(unixepoch()),retry_at INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE preferences (
 singleton INTEGER PRIMARY KEY CHECK(singleton=1), paused INTEGER NOT NULL DEFAULT 0,
 explained INTEGER NOT NULL DEFAULT 0
);
INSERT INTO preferences(singleton) VALUES(1);
CREATE TABLE history (
 session BLOB PRIMARY KEY, peer BLOB NOT NULL REFERENCES peers(key), host INTEGER NOT NULL,
 started INTEGER NOT NULL DEFAULT(unixepoch()), ended INTEGER, reason TEXT, bytes INTEGER DEFAULT 0
);
PRAGMA user_version=1;
