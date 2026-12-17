//! Pengambilan metrik lokal dan komunikasi keluar dengan gateway.

use anyhow::{Result, ensure};
use monrusy_common::{Metrics, valid_id};
use reqwest::{Client, Url};
use std::{
    env,
    time::{Duration, Instant},
};
use sysinfo::{Disks, Networks, System};

/// Identitas agen, tujuan pengiriman, interval, dan izin layanan.
#[derive(serde::Deserialize)]
pub struct Config {
    #[serde(default)]
    services: monrusy_services::Services,
    #[serde(default)]
    monitoring: Monitoring,
    id: String,
    server: String,
}

/// Bentuk URL pengiriman metrik. HTTP hanya diizinkan untuk loopback.
pub fn destination(server: &str) -> Result<Url> {
    let url = Url::parse(server)?.join("/api/v1/metrics")?;
    ensure!(
        url.scheme() == "https"
            || (url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "[::1]"))),
        "HTTPS required outside loopback"
    );
    Ok(url)
}

/// Kirim sampel dan ambil tugas secara paralel agar tugas lambat tidak menunda heartbeat.
pub async fn connect(cfg: Config) -> Result<()> {
    ensure!(
        (1..=3600).contains(&cfg.monitoring.interval_seconds),
        "invalid interval"
    );
    ensure!(valid_id(&cfg.id), "invalid agent id");
    let url = destination(&cfg.server)?;
    let token = key()?;
    let client = Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let mut samples = collect(cfg.id.clone(), cfg.monitoring.interval_seconds);
    let mut poll = url.clone();
    poll.set_path(&format!("/api/v1/tasks/{}", cfg.id));
    let auth = token.clone();
    let http = client.clone();
    tokio::spawn(async move {
        loop {
            if let Err(e) = poll_once(&http, &poll, &auth, &cfg.id, &cfg.services).await {
                eprintln!("Task: {e}");
            }
            tokio::time::sleep(Duration::from_secs(4)).await;
        }
    });
    while let Some(sample) = samples.recv().await {
        match client
            .post(url.clone())
            .bearer_auth(&token)
            .json(&sample)
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => {}
            Ok(r) => eprintln!("Heartbeat rejected: {}", r.status()),
            Err(e) => eprintln!("Heartbeat failed: {e}"),
        }
    }
    anyhow::bail!("collector stopped")
}

/// Pastikan koneksi jarak jauh memakai HTTPS.
#[test]
fn transport() {
    assert!(destination("http://remote").is_err());
    assert!(destination("http://127.0.0.1:8080").is_ok());
    assert!(destination("https://remote").is_ok());
}

/// Jadwal pengambilan sampel dan retensi data.
#[derive(serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Monitoring {
    /// Jarak antarsampel dalam detik.
    pub interval_seconds: u64,
    /// Umur maksimum sampel di SQLite dalam hari.
    pub retention_days: i64,
}
impl Default for Monitoring {
    /// Ambil sampel tiap 15 detik dan simpan selama tujuh hari.
    fn default() -> Self {
        Self {
            interval_seconds: 15,
            retention_days: 7,
        }
    }
}

/// Kirim metrik ke kanal terbatas hingga penerima ditutup. Gunakan interval positif dalam detik.
pub fn collect(id: String, interval: u64) -> tokio::sync::mpsc::Receiver<Metrics> {
    let (tx, rx) = tokio::sync::mpsc::channel(2);
    tokio::spawn(async move {
        let mut sys = System::new();
        sys.refresh_cpu_usage();
        let mut net = Networks::new_with_refreshed_list();
        let mut last = Instant::now();
        // Lewati interval yang terlewat agar sampel tidak dikirim sekaligus.
        let mut timer = tokio::time::interval(Duration::from_secs(interval));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        timer.tick().await;
        loop {
            timer.tick().await;
            sys.refresh_cpu_usage();
            sys.refresh_memory();
            net.refresh(true);
            let bytes = net
                .values()
                .map(|n| n.received() + n.transmitted())
                .sum::<u64>();
            // Gunakan waktu aktual antarbacaan saat interval bergeser.
            let rate = bytes as f64 / last.elapsed().as_secs_f64();
            last = Instant::now();
            let disk = Disks::new_with_refreshed_list()
                .iter()
                .filter(|d| d.total_space() > 0)
                .map(|d| 100.0 * (1.0 - d.available_space() as f64 / d.total_space() as f64))
                .reduce(f64::max);
            let sample = Metrics {
                id: id.clone(),
                os: env::consts::OS.into(),
                cpu: sys.global_cpu_usage() as f64,
                ram: 100.0 * sys.used_memory() as f64 / sys.total_memory().max(1) as f64,
                disk,
                bytes_sec: rate as u64,
                uptime: System::uptime(),
            };

            if tx.send(sample).await.is_err() {
                break;
            }
        }
    });
    rx
}
use monrusy_common::{Action, Report, Task, now};
use monrusy_services::Services;

/// Ambil satu tugas, periksa tujuan serta masa berlaku, lalu laporkan hasilnya.
async fn poll_once(
    client: &Client,
    poll: &Url,
    token: &str,
    id: &str,
    services: &Services,
) -> Result<()> {
    let res = client.post(poll.clone()).bearer_auth(token).send().await?;
    if res.status().as_u16() == 404 || res.status().as_u16() == 204 {
        return Ok(());
    }
    let task: Task = res.error_for_status()?.json().await?;
    ensure!(
        task.host == id && valid_id(&task.id) && (0..=60).contains(&(task.expires - now())),
        "invalid task"
    );
    if let Action::Restart(name) = &task.action
        && services.check(name).is_ok()
    {
        // Buat bukti penerimaan sebelum restart agar pengiriman ulang tidak mengeksekusi tugas dua kali.
        let dir = std::path::Path::new("monrusy-receipts");
        std::fs::create_dir_all(dir)?;
        std::fs::File::create_new(dir.join(format!("task-{}", task.id)))?;
    }
    let result = execute(&task.action, services).await;
    let result = result.chars().take(3500).collect();
    let url = Url::parse(&format!("{poll}/result"))?;
    client
        .post(url)
        .bearer_auth(token)
        .json(&Report {
            id: task.id,
            result,
        })
        .send()
        .await?
        .error_for_status()?;
    Ok(())
}

/// Ringkasan proses tanpa argumen baris perintah.
pub struct ProcessInfo {
    /// Nomor proses dari sistem operasi.
    pub pid: u32,
    /// Nama proses tanpa karakter kontrol.
    pub name: String,
    /// Persentase CPU proses, bisa melebihi 100 pada beberapa inti.
    pub cpu: f32,
    /// Memori proses dalam MiB.
    pub mib: u64,
}

/// Bandingkan dua pembacaan CPU lalu ambil delapan proses tersibuk.
pub async fn top_processes() -> Vec<ProcessInfo> {
    let mut sys = System::new();
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    tokio::time::sleep(Duration::from_millis(350)).await;
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    let mut ps: Vec<_> = sys.processes().values().collect();
    ps.sort_by(|a, b| b.cpu_usage().total_cmp(&a.cpu_usage()));
    ps.into_iter()
        .take(8)
        .map(|p| ProcessInfo {
            pid: p.pid().as_u32(),
            name: p
                .name()
                .to_string_lossy()
                .chars()
                .filter(|c| !c.is_control())
                .collect(),
            cpu: p.cpu_usage(),
            mib: p.memory() / 1048576,
        })
        .collect()
}

/// Jalankan operasi terdaftar dan kembalikan teks untuk pengguna.
pub async fn execute(action: &Action, services: &Services) -> String {
    match action {
        Action::Top => top_processes()
            .await
            .into_iter()
            .map(|p| format!("{} · {:.1}% CPU · {} MiB", p.name, p.cpu, p.mib))
            .collect::<Vec<_>>()
            .join("\n"),
        Action::Disk => Disks::new_with_refreshed_list()
            .iter()
            .filter(|d| d.total_space() > 0)
            .take(24)
            .map(|d| {
                format!(
                    "{} · tersedia {} / {} MiB",
                    d.mount_point().display(),
                    d.available_space() / 1048576,
                    d.total_space() / 1048576
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Action::Network => Networks::new_with_refreshed_list()
            .iter()
            .take(24)
            .map(|(id, n)| {
                format!(
                    "{id} · ↓ {} ↑ {} MiB",
                    n.total_received() / 1048576,
                    n.total_transmitted() / 1048576
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Action::Services => {
            if !services.enabled || services.allowed.is_empty() {
                return "Tidak ada layanan yang diizinkan".into();
            }
            let mut lines = Vec::new();
            for name in &services.allowed {
                lines.push(
                    services
                        .run(name, false)
                        .await
                        .unwrap_or_else(|_| format!("{name} · tidak tersedia")),
                )
            }
            lines.join("\n")
        }
        Action::Status(name) | Action::Restart(name) => services
            .run(name, matches!(action, Action::Restart(_)))
            .await
            .unwrap_or_else(|_| format!("{name} · gagal atau tidak diizinkan")),
    }
}

/// Utamakan file token jika jalurnya tersedia di environment.
fn key() -> Result<String> {
    let token = match env::var_os("MONRUSY_TOKEN_FILE") {
        Some(path) => std::fs::read_to_string(path)?.trim().to_owned(),
        None => env::var("MONRUSY_TOKEN")?,
    };
    ensure!(token.len() >= 16, "invalid agent key");

    Ok(token)
}

/// Periksa ID, URL, dan token tanpa menghubungi gateway.
pub fn diagnose(cfg: &Config) -> Result<()> {
    ensure!(valid_id(&cfg.id), "invalid ID");
    destination(&cfg.server)?;
    key()?;
    println!("{} · konfigurasi gateway dan kunci tersedia", cfg.id);
    Ok(())
}

/// Minta waktu heartbeat terakhir dan status agen ini dari gateway.
pub async fn status(cfg: &Config) -> Result<()> {
    ensure!(valid_id(&cfg.id), "invalid ID");
    let mut url = destination(&cfg.server)?;
    url.set_path(&format!("/api/v1/agents/{}/status", cfg.id));
    let response = Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()?
        .get(url)
        .bearer_auth(key()?)
        .send()
        .await?
        .error_for_status()?;
    /// Balasan status untuk satu agen.
    #[derive(serde::Deserialize)]
    struct State {
        last: Option<i64>,
        online: bool,
    }
    let state: State = response.json().await?;
    match state.last {
        Some(at) => println!(
            "{} · {} · {}s lalu",
            cfg.id,
            if state.online { "online" } else { "offline" },
            now() - at
        ),
        None => println!("{} · belum ada sampel", cfg.id),
    }
    Ok(())
}

impl Config {
    /// ID lokal yang ditampilkan TUI dalam mode connect.
    pub fn id(&self) -> &str {
        &self.id
    }
}
