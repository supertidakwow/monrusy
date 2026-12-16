use super::*;
use sqlx::{SqliteConnection, sqlite::SqlitePoolOptions};

#[derive(Deserialize)]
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
        sqlx::query("INSERT INTO notifications(message,at) VALUES(?,?)")
            .bind(msg)
            .bind(t)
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
        let r = &self.cfg.rules;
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
        let stale: Vec<(String, String)> =
            sqlx::query_as("SELECT id,data FROM hosts WHERE last<=?")
                .bind(t - self.cfg.rules.offline_seconds)
                .fetch_all(&mut *tx)
                .await?;
        for (id, data) in stale {
            transition(&mut tx, &id, "Offline", true, t, &data).await?;
        }
        for query in [
            "DELETE FROM samples WHERE at<?",
            "DELETE FROM notifications WHERE at<?",
        ] {
            sqlx::query(query)
                .bind(t - 604800)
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
