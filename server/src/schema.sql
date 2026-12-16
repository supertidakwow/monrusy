PRAGMA journal_mode=WAL;
CREATE TABLE IF NOT EXISTS hosts(id TEXT PRIMARY KEY,last INTEGER, data TEXT,tracker TEXT);
CREATE TABLE IF NOT EXISTS samples(host TEXT,at INTEGER,data TEXT);
CREATE INDEX IF NOT EXISTS history ON samples(host,at);
CREATE INDEX IF NOT EXISTS expiry ON samples(at);
CREATE TABLE IF NOT EXISTS incidents(id INTEGER PRIMARY KEY,host TEXT,kind TEXT,opened INTEGER,closed INTEGER,snapshot TEXT,analysis TEXT);
CREATE UNIQUE INDEX IF NOT EXISTS active ON incidents(host,kind) WHERE closed IS NULL;
CREATE TABLE IF NOT EXISTS notifications(message TEXT,at INTEGER);
CREATE TABLE IF NOT EXISTS analyses(
    incident INTEGER NOT NULL REFERENCES incidents(id),
    provider TEXT NOT NULL,
    endpoint TEXT NOT NULL,
    model TEXT NOT NULL,
    answer TEXT NOT NULL,
    PRIMARY KEY(incident,provider,endpoint,model)
);
