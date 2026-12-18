//! SQLite menyimpan sampel, status aturan, insiden, dan antrean notifikasi.

use super::*;
use sqlx::{SqliteConnection, sqlite::SqlitePoolOptions};

/// Ambang dan durasi pemicu insiden.
#[derive(Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rules {
    /// Ambang penggunaan CPU dalam persen.
    pub cpu: f64,
    /// Ambang penggunaan RAM dalam persen.
    pub ram: f64,
    /// Ambang penggunaan volume terpadat dalam persen.
    pub disk: f64,
    /// Batas hari menuju disk penuh, nol menonaktifkan peringatan.
    pub disk_forecast_days: u16,
    /// Durasi minimum CPU tinggi dalam detik.
    pub cpu_seconds: i64,
    /// Durasi minimum RAM tinggi dalam detik.
    pub ram_seconds: i64,
    /// Batas usia heartbeat dalam detik.
    pub offline_seconds: i64,
    /// Pengali simpangan baku untuk mendeteksi lonjakan metrik.
    pub sigma: f64,
    /// Ambang Docker menurut nama container dan mesin opsional.
    pub(super) containers: Vec<containers::ContainerRule>,
}
impl Default for Rules {
    /// Gunakan ambang awal sebelum menerapkan pengaturan per mesin.
    fn default() -> Self {
        Self {
            cpu: 90.,
            ram: 90.,
            disk: 85.,
            disk_forecast_days: 7,
            cpu_seconds: 300,
            ram_seconds: 180,
            offline_seconds: 60,
            sigma: 3.,
            containers: Vec::new(),
        }
    }
}

/// Status lintas sampel untuk durasi beban dan tren trafik.
#[derive(Serialize, Deserialize, Default)]
struct Tracker {
    /// Awal periode CPU tinggi dalam detik Unix.
    cpu: Option<i64>,
    /// Awal periode RAM tinggi dalam detik Unix.
    ram: Option<i64>,
    /// Simpan tren per jam melampaui jeda heartbeat singkat.
    #[serde(default)]
    disks: DiskTrends,
    /// Pertahankan status saat socket atau heartbeat terputus.
    #[serde(default)]
    inventory: containers::Inventory,
    /// Pertahankan kunci rates dari format tracker lama.
    #[serde(flatten)]
    detector: Detector,
}

/// Ukur durasi pelanggaran beruntun dan reset saat nilainya kembali normal.
fn sustained(start: &mut Option<i64>, high: bool, t: i64, delay: i64) -> bool {
    if !high {
        *start = None;
        return false;
    }
    t - *start.get_or_insert(t) >= delay
}
/// Buka satu koneksi SQLite dan buat tabel serta indeks yang belum ada.
pub async fn open(url: &str) -> Result<SqlitePool> {
    let db = SqlitePoolOptions::new()
        .max_connections(1)
        .connect(url)
        .await?;
    sqlx::raw_sql(include_str!("schema.sql"))
        .execute(&db)
        .await?;
    Ok(db)
}

/// Hubungkan riwayat mesin dan container tanpa menggandakan daftar container.
#[derive(Serialize, Deserialize)]
struct Stored {
    #[serde(flatten)]
    metrics: Metrics,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    container_batch: Option<i64>,
}

/// Metrik beserta waktu penerimaan.
#[derive(Serialize)]
pub struct Sample {
    /// Waktu penerimaan dalam detik Unix.
    pub at: i64,
    /// Pembacaan dari agen atau pengumpul lokal.
    pub metrics: Metrics,
}

/// Kondisi mesin berdasarkan heartbeat terakhir.
#[derive(Serialize)]
pub struct Host {
    /// Status berdasarkan batas usia heartbeat.
    pub online: bool,
    /// Sampel terakhir yang diterima.
    pub latest: Sample,
}

/// Satu periode gangguan untuk mesin dan jenis aturan tertentu.
#[derive(Serialize)]
pub struct Incident {
    /// ID yang digunakan oleh perintah `/analyze`.
    pub id: i64,
    /// ID mesin yang mengalami gangguan.
    pub host: String,
    /// Nama aturan yang memicu insiden.
    pub kind: String,
    /// Waktu pembukaan dalam detik Unix.
    pub opened: i64,
    /// Waktu pemulihan dalam detik Unix atau `None` selama aktif.
    pub closed: Option<i64>,
}

/// Buka atau tutup insiden dan antrekan pesan hanya jika status berubah.
async fn transition(
    c: &mut SqliteConnection,
    id: &str,
    kind: &str,
    active: bool,
    t: i64,
    data: &str,
) -> Result<()> {
    transition_with_detail(c, id, kind, active, t, data, "").await
}

/// Pisahkan identitas insiden dari angka yang berubah pada setiap sampel.
pub(super) async fn transition_with_detail(
    c: &mut SqliteConnection,
    id: &str,
    kind: &str,
    active: bool,
    t: i64,
    data: &str,
    detail: &str,
) -> Result<()> {
    let changed = if active {
        sqlx::query("INSERT OR IGNORE INTO incidents(host,kind,opened,snapshot) VALUES(?,?,?,?)")
            .bind(id)
            .bind(kind)
            .bind(t)
            .bind(data)
            .execute(&mut *c)
            .await?
    } else {
        sqlx::query("UPDATE incidents SET closed=? WHERE host=? AND kind=? AND closed IS NULL")
            .bind(t)
            .bind(id)
            .bind(kind)
            .execute(&mut *c)
            .await?
    };
    // Hanya perubahan status yang menghasilkan notifikasi.
    if changed.rows_affected() > 0 {
        let status = if active { "ALERT" } else { "PULIH" };
        let msg = if active {
            format!("{status} #{} · {id} · {kind}", changed.last_insert_rowid())
        } else {
            format!("{status} · {id} · {kind}")
        };
        notify(c, id, t, msg + detail).await?;
    }
    Ok(())
}

/// Terapkan mute yang sama untuk insiden dan peringatan kapasitas.
pub(super) async fn notify(c: &mut SqliteConnection, id: &str, t: i64, msg: String) -> Result<()> {
    eprintln!("{msg}");
    sqlx::query("INSERT INTO notifications(message,at) SELECT ?,? WHERE NOT EXISTS (SELECT 1 FROM settings WHERE host=? AND muted>?)")
            .bind(msg)
            .bind(t).bind(id).bind(t)
            .execute(c)
            .await?;
    Ok(())
}

impl App {
    /// Simpan sampel, pelacak aturan, dan perubahan insiden dalam satu transaksi.
    pub async fn record(&self, m: &Metrics, t: i64) -> Result<()> {
        let mut tx = self.db.begin().await?;
        let old: Option<(i64, String)> =
            sqlx::query_as("SELECT last,tracker FROM hosts WHERE id=?")
                .bind(&m.id)
                .fetch_optional(&mut *tx)
                .await?;
        let mut r = self.cfg.rules.clone();
        if let Some((cpu, ram, disk)) =
            sqlx::query_as::<_, (Option<f64>, Option<f64>, Option<f64>)>(
                "SELECT cpu,ram,disk FROM settings WHERE host=?",
            )
            .bind(&m.id)
            .fetch_optional(&mut *tx)
            .await?
        {
            r.cpu = cpu.unwrap_or(r.cpu);
            r.ram = ram.unwrap_or(r.ram);
            r.disk = disk.unwrap_or(r.disk);
        }
        // Mulai ulang pelacakan setelah jeda sepanjang batas offline.
        let mut state: Tracker = match old {
            Some((last, json)) => {
                let previous: Tracker = serde_json::from_str(&json)?;
                if t - last < r.offline_seconds {
                    previous
                } else {
                    Tracker {
                        disks: previous.disks,
                        inventory: previous.inventory,
                        ..Default::default()
                    }
                }
            }
            _ => Tracker::default(),
        };
        let mut sample = m.clone();
        for alert in state
            .disks
            .observe(&mut sample.volumes, t, r.disk_forecast_days)
        {
            notify(&mut tx, &m.id, t, format!("WARNING · {} · {alert}", m.id)).await?;
        }
        let batch = state.inventory.record(&mut tx, m, t, &r.containers).await?;
        // Cache mesin menyimpan sampel lengkap untuk permintaan status terbaru.
        let latest = serde_json::to_string(&sample)?;
        sample.containers = None;
        let data = serde_json::to_string(&Stored {
            metrics: sample,
            container_batch: batch,
        })?;
        let flags = [
            ("Offline", false),
            (
                "CPU",
                sustained(&mut state.cpu, m.cpu > r.cpu, t, r.cpu_seconds),
            ),
            (
                "RAM",
                sustained(&mut state.ram, m.ram > r.ram, t, r.ram_seconds),
            ),
        ];
        for (kind, on) in flags {
            // Jeda sampel tidak membuktikan bahwa beban sudah normal.
            if !on && ((kind == "CPU" && m.cpu > r.cpu) || (kind == "RAM" && m.ram > r.ram)) {
                continue;
            }
            transition(&mut tx, &m.id, kind, on, t, &data).await?;
        }
        for reading in state.detector.observe(m, r.sigma) {
            transition(&mut tx, &m.id, reading.kind, reading.anomalous(), t, &data).await?;
        }
        if let Some(disk) = m.disk {
            transition(&mut tx, &m.id, "Disk", disk > r.disk, t, &data).await?;
        }
        sqlx::query("INSERT OR REPLACE INTO hosts VALUES(?,?,?,?)")
            .bind(&m.id)
            .bind(t)
            .bind(&latest)
            .bind(serde_json::to_string(&state)?)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO samples VALUES(?,?,?)")
            .bind(&m.id)
            .bind(t)
            .bind(data)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }
    /// Deteksi agen offline, tandai tugas kedaluwarsa, dan terapkan retensi.
    pub async fn sweep(&self, t: i64) -> Result<()> {
        let mut tx = self.db.begin().await?;
        if self.cfg.id.is_none() {
            let stale: Vec<(String, String)> =
                sqlx::query_as("SELECT id,data FROM hosts WHERE last<=?")
                    .bind(t - self.cfg.rules.offline_seconds)
                    .fetch_all(&mut *tx)
                    .await?;
            for (id, data) in stale {
                transition(&mut tx, &id, "Offline", true, t, &data).await?;
            }
        }
        let expired:Vec<(String,String)>=sqlx::query_as("UPDATE tasks SET state='expired' WHERE (state='ready' AND expires<=?) OR (state='claimed' AND expires+40<=?) RETURNING id,host").bind(t).bind(t).fetch_all(&mut *tx).await?;
        for (task, h) in expired {
            let message = format!("{h} · waktu tugas habis, hasil belum diketahui");
            if tasks::route_reply(&mut tx, &task, &message, t).await? {
                continue;
            }
            sqlx::query("INSERT INTO notifications VALUES(?,?)")
                .bind(message)
                .bind(t)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("DELETE FROM task_routes WHERE expires<=?")
            .bind(t)
            .execute(&mut *tx)
            .await?;
        for query in [
            "DELETE FROM tasks WHERE expires<?",
            "DELETE FROM answers WHERE at<?",
            "DELETE FROM samples WHERE at<?",
            "DELETE FROM container_stats WHERE at<?",
            "DELETE FROM container_events WHERE at<?",
            "DELETE FROM security_history WHERE at<?",
            "DELETE FROM notifications WHERE at<?",
        ] {
            sqlx::query(query)
                .bind(t - self.cfg.monitoring.retention_days * 86400)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }
    /// Urutkan mesin berdasarkan ID dan hitung status dari usia sampel.
    pub async fn hosts(&self) -> Result<Vec<Host>> {
        let rows: Vec<(i64, String)> = sqlx::query_as("SELECT last,data FROM hosts ORDER BY id")
            .fetch_all(&self.db)
            .await?;
        rows.into_iter()
            .map(|(at, s)| {
                Ok(Host {
                    online: now() - at < self.cfg.rules.offline_seconds,
                    latest: Sample {
                        at,
                        metrics: serde_json::from_str(&s)?,
                    },
                })
            })
            .collect()
    }
    /// Ambil sampel terbaru sesuai batas lalu urutkan untuk grafik.
    pub async fn history(&self, id: &str, limit: i64) -> Result<Vec<Sample>> {
        let mut tx = self.db.begin().await?;
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT at,data FROM samples WHERE host=? ORDER BY at DESC,rowid DESC LIMIT ?",
        )
        .bind(id)
        .bind(limit)
        .fetch_all(&mut *tx)
        .await?;
        let mut samples = Vec::with_capacity(rows.len());
        let mut batches = HashMap::new();
        for (at, s) in rows.into_iter().rev() {
            let Stored {
                mut metrics,
                container_batch,
            } = serde_json::from_str(&s)?;
            if let Some(batch) = container_batch {
                batches.insert(batch, samples.len());
                metrics.containers = Some(Vec::new());
            }
            samples.push(Sample { at, metrics });
        }
        // Satu kueri tambahan untuk seluruh rentang. Arsip lama tidak memerlukan tabel baru.
        if !batches.is_empty() {
            let ids: Vec<_> = batches.keys().collect();
            let rows:Vec<(i64,String)>=sqlx::query_as(
                "SELECT batch,data FROM container_stats WHERE host=? AND batch IN (SELECT value FROM json_each(?)) ORDER BY batch,rowid"
            ).bind(id).bind(serde_json::to_string(&ids)?).fetch_all(&mut *tx).await?;
            for (batch, data) in rows {
                let sample = &mut samples[batches[&batch]];
                sample
                    .metrics
                    .containers
                    .get_or_insert_default()
                    .push(serde_json::from_str(&data)?);
            }
        }
        tx.commit().await?;
        Ok(samples)
    }
    /// Ambil hingga 500 insiden dengan insiden aktif lebih dulu.
    pub async fn incidents(&self) -> Result<Vec<Incident>> {
        let rows:Vec<(i64,String,String,i64,Option<i64>)>=sqlx::query_as("SELECT id,host,kind,opened,closed FROM incidents ORDER BY closed IS NULL DESC,id DESC LIMIT 500").fetch_all(&self.db).await?;
        Ok(rows
            .into_iter()
            .map(|(id, host, kind, opened, closed)| Incident {
                id,
                host,
                kind,
                opened,
                closed,
            })
            .collect())
    }
}

impl App {
    /// Baca atau ubah ambang dan jeda notifikasi per mesin bersama catatan audit.
    pub async fn settings(&self, admin: i64, host: &str, args: &[&str]) -> Result<String> {
        let mut tx = self.db.begin().await?;
        sqlx::query("INSERT OR IGNORE INTO settings(host) VALUES(?)")
            .bind(host)
            .execute(&mut *tx)
            .await?;
        match args {
            ["/rules"] => {}
            ["/rules", metric @ ("cpu" | "ram" | "disk"), value] => {
                let v: f64 = value.parse()?;
                ensure!((0.0..=100.).contains(&v), "threshold");
                sqlx::query(&format!("UPDATE settings SET {metric}=? WHERE host=?"))
                    .bind(v)
                    .bind(host)
                    .execute(&mut *tx)
                    .await?;
            }
            ["/mute", _] | ["/unmute"] => {
                let until = if args.len() == 1 {
                    0
                } else {
                    let mins: i64 = args[1].trim_end_matches('m').parse()?;
                    ensure!((1..=1440).contains(&mins), "1–1440 min");
                    now() + mins * 60
                };
                sqlx::query("UPDATE settings SET muted=? WHERE host=?")
                    .bind(until)
                    .bind(host)
                    .execute(&mut *tx)
                    .await?;
            }
            _ => return Ok("/rules cpu|ram|disk 0–100 · /mute 30m · /unmute".into()),
        }
        if args != ["/rules"] {
            tasks::audit(&mut tx, admin, host, &args.join(" ")).await?;
        }
        let (cpu, ram, disk, until): (Option<f64>, Option<f64>, Option<f64>, i64) =
            sqlx::query_as("SELECT cpu,ram,disk,muted FROM settings WHERE host=?")
                .bind(host)
                .fetch_one(&mut *tx)
                .await?;
        tx.commit().await?;
        let r = &self.cfg.rules;
        Ok(format!(
            "{host} · CPU {}% RAM {}% Disk {}% · mute {}s",
            cpu.unwrap_or(r.cpu),
            ram.unwrap_or(r.ram),
            disk.unwrap_or(r.disk),
            (until - now()).max(0)
        ))
    }
}
