//! Pembacaan metadata dan statistik melalui socket lokal Docker Engine.

use anyhow::{Context, Result};
use bollard::{
    API_DEFAULT_VERSION, Docker,
    errors::Error,
    models::{ContainerInspectResponse, ContainerStatsResponse},
    query_parameters::{ListContainersOptionsBuilder, StatsOptionsBuilder},
};
use futures_util::{Stream, StreamExt, TryStreamExt, stream};
use monrusy_common::{ContainerSnapshot, ContainerStats, now};
use std::{collections::HashMap, time::Duration};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::sync::watch;

#[cfg(unix)]
const SOCKET: &str = "/var/run/docker.sock";
#[cfg(windows)]
const SOCKET: &str = "npipe:////./pipe/docker_engine";

/// Klien baca Docker yang terpisah dari pengumpulan metrik mesin.
#[derive(Clone)]
pub struct ContainerCollector {
    docker: Docker,
}

impl ContainerCollector {
    /// Gunakan koneksi yang sama untuk doctor dan pengumpulan metrik.
    async fn open(path: &str) -> Result<Self> {
        let docker = Docker::connect_with_local(path, 5, API_DEFAULT_VERSION)?
            .negotiate_version()
            .await?;
        Ok(Self { docker })
    }

    /// Uji hak baca proses tanpa mengubah container atau membuka stream.
    pub(super) async fn probe(socket_path: Option<&str>) -> Result<()> {
        let path = socket_path.unwrap_or(SOCKET);
        #[cfg(unix)]
        let hint = "Check the daemon, socket_path and this account's socket permissions (typically docker group or root on Linux).";
        #[cfg(windows)]
        let hint = "Check Docker Desktop, socket_path and this account's named pipe permissions.";
        let client = Self::open(path)
            .await
            .with_context(|| format!("Cannot access Docker socket {path}. {hint}"))?;
        let options = ListContainersOptionsBuilder::new()
            .all(true)
            .limit(1)
            .build();
        client
            .docker
            .list_containers(Some(options))
            .await
            .with_context(|| {
                format!(
                    "Cannot list containers on Docker socket {path}. Check Docker API permissions."
                )
            })?;
        println!("Docker socket and container list accessible · {path}");
        Ok(())
    }

    /// Kegagalan socket saat monitoring hanya menonaktifkan kolektor.
    pub async fn connect(socket_path: Option<&str>) -> Option<Self> {
        let path = socket_path.unwrap_or(SOCKET);
        match Self::open(path).await {
            Ok(client) => Some(client),
            Err(e) => {
                eprintln!("Warning: Docker monitoring disabled ({path}): {e}");
                None
            }
        }
    }

    /// Sertakan container berhenti dan batasi jumlah inspeksi serentak.
    pub async fn list(&self) -> Result<Vec<ContainerSnapshot>> {
        let options = ListContainersOptionsBuilder::new().all(true).build();
        let items = self.docker.list_containers(Some(options)).await?;
        stream::iter(items.into_iter().filter_map(|c| c.id))
            .map(|id| async move {
                match self.docker.inspect_container(&id, None).await {
                    Ok(info) => snapshot(info, now()).map(Some),
                    // Container bisa dihapus di antara list dan inspect.
                    Err(Error::DockerResponseServerError {
                        status_code: 404, ..
                    }) => Ok(None),
                    Err(e) => Err(e.into()),
                }
            })
            .buffered(8)
            .try_filter_map(|item| async move { Ok(item) })
            .try_collect()
            .await
    }

    /// Baca statistik hingga stream ditutup atau container berhenti.
    pub fn stats(&self, id: &str) -> impl Stream<Item = Result<ContainerStats>> {
        let options = StatsOptionsBuilder::new().stream(true).build();
        self.docker
            .stats(id, Some(options))
            .map(|frame| Ok(stats(frame?)))
    }
}

/// Daftar terbaru beserta kanal statistik tiap container aktif.
pub(crate) struct Inventory(watch::Receiver<Option<Vec<Entry>>>);

struct Entry {
    snapshot: ContainerSnapshot,
    stats: Option<watch::Receiver<Option<ContainerStats>>>,
}

impl Inventory {
    /// Perbarui daftar terpisah dari heartbeat dan hentikan saat penerima ditutup.
    pub(crate) fn start(path: Option<String>, interval: Duration) -> Self {
        let (tx, rx) = watch::channel(None);
        tokio::spawn(async move {
            let Some(client) = ContainerCollector::connect(path.as_deref()).await else {
                return;
            };
            tokio::select! {
                _ = tx.closed() => {},
                Err(e) = client.refresh(&tx, interval) => {
                    tx.send_replace(None);
                    eprintln!("Warning: Docker monitoring disabled: {e:#}");
                }
            }
        });
        Self(rx)
    }

    /// Salin sampel terakhir tanpa menunggu statistik pertama.
    pub(crate) fn latest(&self) -> Option<Vec<ContainerSnapshot>> {
        let entries = self.0.borrow();
        Some(
            entries
                .as_ref()?
                .iter()
                .map(|entry| {
                    let mut item = entry.snapshot.clone();
                    item.stats = entry.stats.as_ref().and_then(|rx| rx.borrow().clone());
                    item
                })
                .collect(),
        )
    }
}

impl ContainerCollector {
    /// Gunakan kembali stream selama proses container belum berganti.
    async fn refresh(
        &self,
        tx: &watch::Sender<Option<Vec<Entry>>>,
        interval: Duration,
    ) -> Result<()> {
        let mut timer = tokio::time::interval(interval);
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            timer.tick().await;
            let items = tokio::time::timeout(interval.max(Duration::from_secs(10)), self.list())
                .await
                .context("listing containers timed out")??;
            tx.send_modify(|entries| {
                let mut previous: HashMap<_, _> = entries
                    .take()
                    .into_iter()
                    .flatten()
                    .map(|entry| (entry.snapshot.id.clone(), entry))
                    .collect();
                let mut next = Vec::with_capacity(items.len());
                for snapshot in items {
                    let stats = if snapshot.status == "running" {
                        let live = previous
                            .remove(&snapshot.id)
                            .filter(|old| {
                                old.snapshot.restart_count == snapshot.restart_count
                                    && old.snapshot.uptime <= snapshot.uptime
                            })
                            .and_then(|old| old.stats)
                            .filter(|rx| rx.has_changed().is_ok());
                        Some(live.unwrap_or_else(|| self.subscribe(snapshot.id.clone())))
                    } else {
                        None
                    };
                    next.push(Entry { snapshot, stats });
                }
                *entries = Some(next);
            });
        }
    }

    /// Pertahankan satu stream per ID dan lepaskan saat container menghilang.
    fn subscribe(&self, id: String) -> watch::Receiver<Option<ContainerStats>> {
        let (tx, rx) = watch::channel(None);
        let client = self.clone();
        tokio::spawn(async move {
            let mut frames = Box::pin(client.stats(&id));
            loop {
                tokio::select! {
                    _ = tx.closed() => break,
                    frame = tokio::time::timeout(Duration::from_secs(10), frames.next()) => match frame {
                        Ok(Some(Ok(sample))) => { tx.send_replace(Some(sample)); }
                        Ok(None) => {
                            tx.send_replace(None);
                            break;
                        }
                        Ok(Some(Err(e))) => {
                            eprintln!("Warning: Docker stats for {id}: {e}");
                            tx.send_replace(None);
                            break;
                        }
                        Err(_) => {
                            eprintln!("Warning: Docker stats for {id} timed out");
                            tx.send_replace(None);
                            break;
                        }
                    }
                }
            }
        });
        rx
    }
}

/// Ambil hanya metadata yang diperlukan, tanpa environment dan argumen proses.
fn snapshot(info: ContainerInspectResponse, at: i64) -> Result<ContainerSnapshot> {
    let state = info.state.context("Docker omitted container state")?;
    let status = state
        .status
        .context("Docker omitted container status")?
        .to_string();
    let active = matches!(status.as_str(), "running" | "paused");
    let uptime = state
        .started_at
        .as_deref()
        .filter(|_| active)
        .and_then(|s| OffsetDateTime::parse(s, &Rfc3339).ok())
        .map(|date| date.unix_timestamp())
        .filter(|&start| start > 0 && start <= at)
        .map(|start| (at - start) as u64);
    let exit_code = match status.as_str() {
        "exited" | "dead" | "stopped" | "restarting" => state.exit_code,
        _ => None,
    };
    Ok(ContainerSnapshot {
        id: info.id.context("Docker omitted container ID")?,
        name: info
            .name
            .context("Docker omitted container name")?
            .trim_start_matches('/')
            .into(),
        status,
        uptime,
        exit_code,
        restart_count: info.restart_count.and_then(|n| n.try_into().ok()),
        stats: None,
    })
}

/// Gunakan selisih penghitung CPU dan abaikan interval awal atau reset.
fn cpu(s: &ContainerStatsResponse) -> Option<f64> {
    let current = s.cpu_stats.as_ref()?;
    let previous = s.precpu_stats.as_ref()?;
    let usage = current.cpu_usage.as_ref()?;
    let delta = usage
        .total_usage?
        .checked_sub(previous.cpu_usage.as_ref()?.total_usage?)?;
    if s.os_type.as_deref() == Some("windows") {
        // Docker Windows menghitung waktu CPU dalam satuan 100 ns.
        let ticks = (s.read? - s.preread?).whole_nanoseconds() / 100;
        let cores = s.num_procs?;
        return (ticks > 0 && cores > 0)
            .then(|| 100. * delta as f64 / ticks as f64 / f64::from(cores));
    }
    let system = current
        .system_cpu_usage?
        .checked_sub(previous.system_cpu_usage?)?;
    let cores = current
        .online_cpus
        .filter(|&n| n > 0)
        .or_else(|| usage.percpu_usage.as_ref()?.len().try_into().ok())?;
    (system > 0 && cores > 0).then(|| 100. * delta as f64 / system as f64 * f64::from(cores))
}

/// Kurangi cache Linux dan jumlahkan penghitung setiap antarmuka.
fn stats(s: ContainerStatsResponse) -> ContainerStats {
    let memory = s.memory_stats.as_ref();
    let memory_bytes = memory.and_then(|m| {
        if let Some(working) = m.privateworkingset {
            return Some(working);
        }
        let usage = m.usage?;
        let cache = m.stats.as_ref().and_then(|c| {
            c.get("total_inactive_file")
                .or_else(|| c.get("inactive_file"))
        });
        Some(usage - cache.copied().filter(|&n| n <= usage).unwrap_or(0))
    });
    let networks = s.networks.as_ref().filter(|n| !n.is_empty());
    ContainerStats {
        cpu: cpu(&s),
        memory_bytes,
        memory_limit: memory.and_then(|m| m.limit),
        rx_bytes: networks.and_then(|n| {
            n.values()
                .try_fold(0u64, |sum, v| sum.checked_add(v.rx_bytes?))
        }),
        tx_bytes: networks.and_then(|n| {
            n.values()
                .try_fold(0u64, |sum, v| sum.checked_add(v.tx_bytes?))
        }),
    }
}

/// Verifikasi ulang nama dan ID penuh sebelum membaca log atau memulai ulang.
pub(crate) async fn manage(
    path: Option<&str>,
    name: &str,
    id: &str,
    restart: bool,
) -> Result<String> {
    use bollard::query_parameters::{LogsOptionsBuilder, RestartContainerOptionsBuilder};
    let client = ContainerCollector::connect(path)
        .await
        .context("Docker unavailable")?;
    let docker = client.docker.with_timeout(Duration::from_secs(20));
    let current = docker.inspect_container(id, None).await?;
    anyhow::ensure!(
        current.id.as_deref() == Some(id)
            && current.name.as_deref().map(|n| n.trim_start_matches('/')) == Some(name),
        "container changed"
    );
    if restart {
        docker
            .restart_container(
                id,
                Some(RestartContainerOptionsBuilder::new().t(10).build()),
            )
            .await?;
        return Ok(format!("Container {name} berhasil dimulai ulang."));
    }
    let options = LogsOptionsBuilder::new()
        .stdout(true)
        .stderr(true)
        .tail("50")
        .follow(false)
        .build();
    let mut logs = Box::pin(docker.logs(id, Some(options)));
    // Simpan hanya akhir log dan batasi ukuran pesan untuk channel.
    let mut tail = std::collections::VecDeque::with_capacity(3200);
    while let Some(line) = logs.try_next().await? {
        for ch in line
            .to_string()
            .chars()
            .filter(|&ch| ch == '\n' || !ch.is_control())
        {
            if tail.len() == 3200 {
                tail.pop_front();
            }
            tail.push_back(ch);
        }
    }
    if tail.is_empty() {
        return Ok("Log kosong.".into());
    }
    Ok(tail.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Verifikasi satuan CPU dan memori untuk container Windows.
    #[test]
    fn windows_stats() {
        let frame = serde_json::from_value(serde_json::json!({
            "os_type":"windows", "num_procs":2,
            "preread":"2026-01-01T00:00:00Z", "read":"2026-01-01T00:00:01Z",
            "precpu_stats":{"cpu_usage":{"total_usage":100}},
            "cpu_stats":{"cpu_usage":{"total_usage":5000100}},
            "memory_stats":{"privateworkingset":4096}
        }))
        .unwrap();
        let sample = stats(frame);
        assert_eq!(sample.cpu, Some(25.));
        assert_eq!(sample.memory_bytes, Some(4096));
        assert_eq!(sample.rx_bytes, None);
    }

    /// Abaikan penghitung yang kembali ke nol setelah restart.
    #[test]
    fn reset_cpu() {
        let frame = serde_json::from_value(serde_json::json!({
            "precpu_stats":{"cpu_usage":{"total_usage":100},"system_cpu_usage":500},
            "cpu_stats":{"cpu_usage":{"total_usage":0},"system_cpu_usage":700,"online_cpus":2}
        }))
        .unwrap();
        assert_eq!(cpu(&frame), None);
    }
}
