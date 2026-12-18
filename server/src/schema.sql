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

-- Kelompokkan pembacaan satu heartbeat meski dua sampel tiba pada detik yang sama.
CREATE TABLE IF NOT EXISTS container_stats(
    host TEXT NOT NULL,
    at INTEGER NOT NULL,
    batch INTEGER NOT NULL,
    data TEXT NOT NULL,
    container_id TEXT GENERATED ALWAYS AS (json_extract(data,'$.id')) VIRTUAL,
    name TEXT GENERATED ALWAYS AS (json_extract(data,'$.name')) VIRTUAL,
    status TEXT GENERATED ALWAYS AS (json_extract(data,'$.status')) VIRTUAL,
    uptime INTEGER GENERATED ALWAYS AS (json_extract(data,'$.uptime')) VIRTUAL,
    restart_count INTEGER GENERATED ALWAYS AS (json_extract(data,'$.restart_count')) VIRTUAL,
    exit_code INTEGER GENERATED ALWAYS AS (json_extract(data,'$.exit_code')) VIRTUAL,
    cpu REAL GENERATED ALWAYS AS (json_extract(data,'$.stats.cpu')) VIRTUAL,
    memory_bytes INTEGER GENERATED ALWAYS AS (json_extract(data,'$.stats.memory_bytes')) VIRTUAL,
    memory_limit INTEGER GENERATED ALWAYS AS (json_extract(data,'$.stats.memory_limit')) VIRTUAL,
    rx_bytes INTEGER GENERATED ALWAYS AS (json_extract(data,'$.stats.rx_bytes')) VIRTUAL,
    tx_bytes INTEGER GENERATED ALWAYS AS (json_extract(data,'$.stats.tx_bytes')) VIRTUAL,
    UNIQUE(host,batch,container_id)
);
CREATE INDEX IF NOT EXISTS container_history ON container_stats(host,name,at);
CREATE INDEX IF NOT EXISTS container_expiry ON container_stats(at);

-- Catat perubahan siklus hidup sekali per transisi.
CREATE TABLE IF NOT EXISTS container_events(
    id INTEGER PRIMARY KEY,
    host TEXT NOT NULL,
    container_id TEXT NOT NULL,
    name TEXT NOT NULL,
    at INTEGER NOT NULL,
    kind TEXT NOT NULL,
    status TEXT NOT NULL,
    restart_count INTEGER,
    exit_code INTEGER
);
CREATE INDEX IF NOT EXISTS event_history ON container_events(host,container_id,at);
CREATE INDEX IF NOT EXISTS event_expiry ON container_events(at);

-- Pisahkan balasan privat dari antrean peringatan bersama.
CREATE TABLE IF NOT EXISTS task_routes(
    task TEXT PRIMARY KEY REFERENCES tasks(id) ON DELETE CASCADE,
    channel TEXT NOT NULL,
    reply TEXT,
    expires INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS route_channel ON task_routes(channel,expires);

-- Pisahkan laporan keamanan dari sampel per detik.
CREATE TABLE IF NOT EXISTS security_state(
    host TEXT PRIMARY KEY, checked INTEGER NOT NULL, complete INTEGER NOT NULL,
    interval_hours INTEGER NOT NULL, findings TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS security_history(
    host TEXT NOT NULL, at INTEGER NOT NULL, summary TEXT NOT NULL, resolved TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS security_by_host ON security_history(host,at);
