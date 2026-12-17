-- Izinkan pembaca dashboard tetap aktif saat penulisan.
PRAGMA journal_mode=WAL;
-- Simpan sampel terakhir dan pelacak aturan per mesin.
CREATE TABLE IF NOT EXISTS hosts(id TEXT PRIMARY KEY,last INTEGER, data TEXT,tracker TEXT);
CREATE TABLE IF NOT EXISTS samples(host TEXT,at INTEGER,data TEXT);
CREATE INDEX IF NOT EXISTS history ON samples(host,at);
CREATE INDEX IF NOT EXISTS expiry ON samples(at);
CREATE TABLE IF NOT EXISTS incidents(id INTEGER PRIMARY KEY,host TEXT,kind TEXT,opened INTEGER,closed INTEGER,snapshot TEXT,analysis TEXT);
-- Batasi satu insiden aktif per mesin dan jenis gangguan.
CREATE UNIQUE INDEX IF NOT EXISTS active ON incidents(host,kind) WHERE closed IS NULL;
CREATE TABLE IF NOT EXISTS notifications(message TEXT,at INTEGER);
-- Pisahkan cache insiden berdasarkan provider, endpoint, dan model.
CREATE TABLE IF NOT EXISTS analyses(
    incident INTEGER NOT NULL REFERENCES incidents(id),
    provider TEXT NOT NULL,
    endpoint TEXT NOT NULL,
    model TEXT NOT NULL,
    answer TEXT NOT NULL,
    PRIMARY KEY(incident,provider,endpoint,model)
);
CREATE TABLE IF NOT EXISTS settings(host TEXT PRIMARY KEY,cpu REAL,ram REAL,disk REAL,muted INTEGER DEFAULT 0);
-- Gunakan ID acak untuk konfirmasi dan pengambilan tugas.
CREATE TABLE IF NOT EXISTS tasks(id TEXT PRIMARY KEY DEFAULT(lower(hex(randomblob(16)))),host TEXT,admin INTEGER,action TEXT,expires INTEGER,state TEXT);
CREATE TABLE IF NOT EXISTS audit(at INTEGER,admin INTEGER,host TEXT,event TEXT);
-- Simpan mesin pilihan setiap admin Telegram.
CREATE TABLE IF NOT EXISTS selections(admin INTEGER PRIMARY KEY,host TEXT);
-- Nilai token NULL berarti provider tidak melaporkan pemakaian.
CREATE TABLE IF NOT EXISTS usage(at INTEGER,tokens INTEGER);
CREATE TABLE IF NOT EXISTS answers(request TEXT PRIMARY KEY,answer TEXT,at INTEGER);
