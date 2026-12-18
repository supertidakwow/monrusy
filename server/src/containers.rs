//! Aturan sumber daya dan perubahan siklus hidup container per mesin.

use super::*;
use monrusy_common::{ContainerSnapshot, ContainerStats};
use sqlx::SqliteConnection;

/// Aturan dengan nama persis, berlaku untuk semua host jika host dikosongkan.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ContainerRule {
    host: Option<String>,
    name: String,
    metric: Metric,
    threshold: f64,
}

/// CPU mengikuti persentase Docker, memori dibandingkan dengan limit container.
#[derive(Clone, Copy, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
enum Metric {
    Cpu,
    Memory,
    MemoryBytes,
}

impl Metric {
    /// Lewati metrik yang belum terukur.
    fn read(self, s: &ContainerStats) -> Option<f64> {
        match self {
            Self::Cpu => s.cpu,
            Self::Memory => {
                Some(100. * s.memory_bytes? as f64 / s.memory_limit.filter(|&v| v > 0)? as f64)
            }
            Self::MemoryBytes => Some(s.memory_bytes? as f64),
        }
    }

    /// Nama aturan tetap sama saat ambang diubah.
    fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Memory => "memory",
            Self::MemoryBytes => "memory bytes",
        }
    }
}

/// Tolak ambang tidak valid dan dua aturan yang mengatur metrik sama pada host sama.
pub(super) fn validate(rules: &[ContainerRule]) -> Result<()> {
    let mut seen = HashSet::new();
    for r in rules {
        ensure!(
            r.host.as_deref().is_none_or(valid_id)
                && monrusy_common::valid_container_name(&r.name)
                && r.threshold.is_finite()
                && r.threshold >= 0.
                && (r.metric != Metric::Memory || r.threshold <= 100.),
            "invalid container rule for {}",
            r.name
        );
        ensure!(
            seen.insert((&r.host, &r.name, r.metric)),
            "duplicate container rule for {}",
            r.name
        );
    }
    Ok(())
}

/// Simpan hanya pembacaan terakhir untuk membandingkan status setelah restart layanan.
#[derive(Default, Serialize, Deserialize)]
pub(super) struct Inventory(Option<HashMap<String, ContainerSnapshot>>);

/// Bandingkan ID yang sama agar pembuatan ulang tidak dihitung sebagai restart.
fn change(old: &ContainerSnapshot, new: &ContainerSnapshot) -> Option<&'static str> {
    let stopped = matches!(new.status.as_str(), "exited" | "dead" | "stopped");
    if stopped && old.status != new.status {
        return Some(if new.exit_code.is_some_and(|c| c != 0) {
            "exit_error"
        } else {
            "stopped"
        });
    }
    if new.restarted_since(old) {
        return Some("restarted");
    }
    if old.status == new.status || (old.status == "restarting" && new.status == "running") {
        return None;
    }
    Some(match new.status.as_str() {
        "running" if old.status == "paused" => "resumed",
        "running" => "started",
        "paused" => "paused",
        _ => "status_changed",
    })
}

/// Gunakan antrean notifikasi yang sama dengan peringatan mesin.
async fn event(
    db: &mut SqliteConnection,
    host: &str,
    t: i64,
    c: &ContainerSnapshot,
    kind: &str,
) -> Result<()> {
    sqlx::query("INSERT INTO container_events(host,container_id,name,at,kind,status,restart_count,exit_code) VALUES(?,?,?,?,?,?,?,?)")
        .bind(host).bind(&c.id).bind(&c.name).bind(t).bind(kind).bind(&c.status)
        .bind(c.restart_count.map(i64::try_from).transpose()?).bind(c.exit_code)
        .execute(&mut *db).await?;
    let detail = match kind {
        "restarted" => c.exit_code.filter(|&code| code != 0).map_or_else(
            || "restarted".into(),
            |code| format!("restarted (exit {code})"),
        ),
        "stopped" | "exit_error" => c
            .exit_code
            .map_or_else(|| "stopped".into(), |code| format!("stopped (exit {code})")),
        "removed" if matches!(c.status.as_str(), "running" | "paused" | "restarting") => {
            "removed".into()
        }
        _ => return Ok(()),
    };
    store::notify(
        db,
        host,
        t,
        format!("ALERT · {host} · Docker {} {detail}", c.name),
    )
    .await
}

impl Inventory {
    /// Tulis statistik, peristiwa, dan perubahan insiden dalam transaksi heartbeat.
    pub(super) async fn record(
        &mut self,
        db: &mut SqliteConnection,
        m: &Metrics,
        t: i64,
        rules: &[ContainerRule],
    ) -> Result<Option<i64>> {
        let Some(items) = &m.containers else {
            return Ok(None);
        };
        let batch: i64 = sqlx::query_scalar("SELECT random()")
            .fetch_one(&mut *db)
            .await?;
        let mut next = HashMap::new();
        for c in items {
            sqlx::query("INSERT INTO container_stats(host,at,batch,data) VALUES(?,?,?,?)")
                .bind(&m.id)
                .bind(t)
                .bind(batch)
                .bind(serde_json::to_string(c)?)
                .execute(&mut *db)
                .await?;
            if let Some(previous) = &mut self.0 {
                let kind = match previous.remove(&c.id) {
                    Some(old) => change(&old, c),
                    None if matches!(c.status.as_str(), "exited" | "dead" | "stopped")
                        && c.exit_code.is_some_and(|code| code != 0) =>
                    {
                        Some("exit_error")
                    }
                    None => Some("created"),
                };
                if let Some(kind) = kind {
                    event(db, &m.id, t, c, kind).await?;
                }
            }
            let mut state = c.clone();
            state.stats = None;
            next.insert(c.id.clone(), state);
        }
        for old in self.0.iter().flat_map(|p| p.values()) {
            event(db, &m.id, t, old, "removed").await?;
        }
        self.0 = Some(next);
        evaluate(db, &m.id, t, items, rules).await?;
        Ok(Some(batch))
    }
}

/// Aturan khusus host didahulukan atas aturan global.
async fn evaluate(
    db: &mut SqliteConnection,
    host: &str,
    t: i64,
    items: &[ContainerSnapshot],
    rules: &[ContainerRule],
) -> Result<()> {
    let mut selected = HashMap::new();
    for r in rules {
        let key = (&r.name, r.metric);
        match r.host.as_deref() {
            Some(id) if id == host => {
                selected.insert(key, r);
            }
            None => {
                selected.entry(key).or_insert(r);
            }
            _ => {}
        }
    }
    let mut active: HashSet<String> = sqlx::query_scalar(
        "SELECT kind FROM incidents WHERE host=? AND closed IS NULL AND kind GLOB 'Docker *'",
    )
    .bind(host)
    .fetch_all(&mut *db)
    .await?
    .into_iter()
    .collect();
    for ((name, metric), rule) in selected {
        let Some(c) = items.iter().find(|c| c.name == *name) else {
            continue;
        };
        let kind = format!("Docker {}: {name}", metric.label());
        if matches!(c.status.as_str(), "exited" | "dead" | "stopped") {
            continue;
        }
        let open = active.remove(&kind);
        let Some(value) = c.stats.as_ref().and_then(|s| metric.read(s)) else {
            continue;
        };
        if open != (value > rule.threshold) {
            let data = json!({"metric":metric.label(),"value":value,"threshold":rule.threshold});
            let unit = if metric == Metric::MemoryBytes {
                " B"
            } else {
                "%"
            };
            let detail = format!(" · {value:.1}{unit} (limit {}{unit})", rule.threshold);
            store::transition_with_detail(db, host, &kind, !open, t, &data.to_string(), &detail)
                .await?;
        }
    }
    // Tutup aturan yang dihapus atau container yang berhenti tanpa menyatakan pemulihan palsu.
    for kind in active {
        sqlx::query("UPDATE incidents SET closed=? WHERE host=? AND kind=? AND closed IS NULL")
            .bind(t)
            .bind(host)
            .bind(kind)
            .execute(&mut *db)
            .await?;
    }
    Ok(())
}
