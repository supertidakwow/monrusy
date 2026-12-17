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
CREATE TABLE IF NOT EXISTS settings(host TEXT PRIMARY KEY,cpu REAL,ram REAL,disk REAL,muted INTEGER DEFAULT 0);
CREATE TABLE IF NOT EXISTS tasks(id TEXT PRIMARY KEY DEFAULT(lower(hex(randomblob(16)))),host TEXT,admin INTEGER,action TEXT,expires INTEGER,state TEXT);
CREATE TABLE IF NOT EXISTS audit(at INTEGER,admin INTEGER,host TEXT,event TEXT);
CREATE TABLE IF NOT EXISTS selections(admin INTEGER PRIMARY KEY,host TEXT);
CREATE TABLE IF NOT EXISTS usage(at INTEGER,tokens INTEGER);
CREATE TABLE IF NOT EXISTS answers(request TEXT PRIMARY KEY,answer TEXT,at INTEGER);
