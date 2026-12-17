use super::*;
use sqlx::{SqliteConnection, sqlite::SqlitePoolOptions};

#[derive(Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rules {
    pub cpu: f64,
    pub ram: f64,
    pub disk: f64,
    pub cpu_seconds: i64,
    pub ram_seconds: i64,
    pub offline_seconds: i64,
    pub sigma: f64,
}
impl Default for Rules {
    fn default() -> Self {
        Self {
            cpu: 90.,
            ram: 90.,
            disk: 85.,
            cpu_seconds: 300,
            ram_seconds: 180,
            offline_seconds: 60,
            sigma: 3.,
        }
    }
}
#[derive(Serialize, Deserialize, Default)]
struct Tracker {
    cpu: Option<i64>,
    ram: Option<i64>,
    rates: Vec<f64>,
}
fn sustained(start: &mut Option<i64>, high: bool, t: i64, delay: i64) -> bool {
    if !high {
        *start = None;
        return false;
    }
    t - *start.get_or_insert(t) >= delay
}
impl Tracker {
    fn spike(&mut self, v: f64, sigma: f64) -> bool {
        let n = self.rates.len() as f64;
        let high = if n >= 10. {
            let mean = self.rates.iter().sum::<f64>() / n;
            let variance = self.rates.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n;
            v > mean + sigma * variance.sqrt().max(1024.)
        } else {
            false
        };
        self.rates.push(v);
        if self.rates.len() > 60 {
            self.rates.remove(0);
        }
        high
    }
}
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
#[derive(Serialize)]
pub struct Sample {
    pub at: i64,
    pub metrics: Metrics,
}
#[derive(Serialize)]
pub struct Host {
    pub online: bool,
    pub latest: Sample,
}
#[derive(Serialize)]
pub struct Incident {
    pub id: i64,
    pub host: String,
    pub kind: String,
    pub opened: i64,
    pub closed: Option<i64>,
}

async fn transition(
    c: &mut SqliteConnection,
    id: &str,
    kind: &str,
    active: bool,
    t: i64,
    data: &str,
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
    if changed.rows_affected() > 0 {
        let status = if active { "ALERT" } else { "PULIH" };
        let msg = if active {
            format!("{status} #{} · {id} · {kind}", changed.last_insert_rowid())
        } else {
            format!("{status} · {id} · {kind}")
        };
        eprintln!("{msg}");
        sqlx::query("INSERT INTO notifications(message,at) SELECT ?,? WHERE NOT EXISTS (SELECT 1 FROM settings WHERE host=? AND muted>?)")
            .bind(msg)
            .bind(t).bind(id).bind(t)
            .execute(c)
            .await?;
    }
    Ok(())
}

impl App {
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
        let mut state: Tracker = match old {
            Some((last, json)) if t - last < r.offline_seconds => serde_json::from_str(&json)?,
            _ => Tracker::default(),
        };
        let data = serde_json::to_string(m)?;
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
            ("Network", state.spike(m.bytes_sec as f64, r.sigma)),
        ];
        for (kind, on) in flags {
            // A gap resets the timer, but cannot prove recovery of an existing incident.
            if !on && ((kind == "CPU" && m.cpu > r.cpu) || (kind == "RAM" && m.ram > r.ram)) {
                continue;
            }
            transition(&mut tx, &m.id, kind, on, t, &data).await?;
        }
        if let Some(disk) = m.disk {
            transition(&mut tx, &m.id, "Disk", disk > r.disk, t, &data).await?;
        }
        sqlx::query("INSERT OR REPLACE INTO hosts VALUES(?,?,?,?)")
            .bind(&m.id)
            .bind(t)
            .bind(&data)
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
        let expired:Vec<String>=sqlx::query_scalar("UPDATE tasks SET state='expired' WHERE (state='ready' AND expires<=?) OR (state='claimed' AND expires+40<=?) RETURNING host").bind(t).bind(t).fetch_all(&mut *tx).await?;
        for h in expired {
            sqlx::query("INSERT INTO notifications VALUES(?,?)")
                .bind(format!("{h} · waktu tugas habis, hasil belum diketahui"))
                .bind(t)
                .execute(&mut *tx)
                .await?;
        }
        for query in [
            "DELETE FROM tasks WHERE expires<?",
            "DELETE FROM answers WHERE at<?",
            "DELETE FROM samples WHERE at<?",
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
    pub async fn history(&self, id: &str, limit: i64) -> Result<Vec<Sample>> {
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT at,data FROM samples WHERE host=? ORDER BY at DESC,rowid DESC LIMIT ?",
        )
        .bind(id)
        .bind(limit)
        .fetch_all(&self.db)
        .await?;
        rows.into_iter()
            .rev()
            .map(|(at, s)| {
                Ok(Sample {
                    at,
                    metrics: serde_json::from_str(&s)?,
                })
            })
            .collect()
    }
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
