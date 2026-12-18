//! Baca beberapa file teks lokal tanpa mengirim isinya ke gateway atau AI.

use anyhow::{Result, ensure};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, VecDeque},
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

/// Opsi tampilan yang berlaku juga saat memakai --local.
#[derive(Default, Deserialize)]
struct Options {
    #[serde(default)]
    logs: BTreeMap<String, PathBuf>,
    #[serde(default)]
    rules: Limits,
    #[serde(default)]
    monitoring: Interval,
    #[serde(default)]
    docker: monrusy_agent::DockerConfig,
    #[cfg(feature = "security")]
    #[serde(default)]
    security: monrusy_agent::security::Config,
}
/// Parameter yang juga dipakai layanan saat mengevaluasi anomali.
#[derive(Default, Deserialize)]
struct Limits {
    sigma: Option<f64>,
    disk_forecast_days: Option<u16>,
    offline_seconds: Option<i64>,
}
/// Interval kolektor standalone untuk mengenali jeda sampel.
#[derive(Default, Deserialize)]
struct Interval {
    interval_seconds: Option<i64>,
}

/// Pengaturan monitoring dan sumber log untuk sesi terminal.
pub struct Settings {
    pub logs: Logs,
    pub sigma: f64,
    pub gap: i64,
    pub days: u16,
    pub docker: monrusy_agent::DockerConfig,
    #[cfg(feature = "security")]
    pub security: monrusy_agent::security::Config,
}

/// Baca pengaturan TUI dan selesaikan jalur relatif dari lokasi TOML.
pub fn load(path: &Path, standalone: bool) -> Result<Settings> {
    let opts: Options = if path.try_exists()? {
        toml::from_str(&fs::read_to_string(path)?)?
    } else {
        Options::default()
    };
    let sigma = opts.rules.sigma.unwrap_or(3.);
    let mut gap = opts.rules.offline_seconds.unwrap_or(60);
    ensure!(
        sigma.is_finite() && sigma > 0. && gap > 0,
        "Invalid anomaly settings"
    );
    if standalone {
        gap = gap.max(
            opts.monitoring
                .interval_seconds
                .unwrap_or(15)
                .saturating_mul(3),
        );
    }
    let mut logs = Logs::default();
    ensure!(opts.logs.len() <= 32, "Configure at most 32 log files");
    for (name, file) in opts.logs {
        ensure!(
            !name.is_empty()
                && name.len() <= 24
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
                && !file.as_os_str().is_empty(),
            "Invalid log name or file path"
        );
        logs.sources.push(Source {
            name,
            path: path.parent().unwrap_or(Path::new(".")).join(file),
            ..Default::default()
        });
    }
    let days = opts.rules.disk_forecast_days.unwrap_or(7);
    ensure!(days <= 365, "Invalid disk forecast window");
    Ok(Settings {
        logs,
        sigma,
        gap,
        days,
        docker: opts.docker,
        #[cfg(feature = "security")]
        security: opts.security,
    })
}

/// Posisi terakhir dan potongan baris yang belum lengkap.
#[derive(Default, Clone)]
struct Source {
    name: String,
    path: PathBuf,
    offset: u64,
    checkpoint: Vec<u8>,
    partial: Vec<u8>,
    error: Option<std::io::ErrorKind>,
}
impl Source {
    /// Periksa ulang akhir data lama untuk mendeteksi rotasi atau pemotongan file.
    fn read(&mut self) -> std::io::Result<Vec<String>> {
        const LIMIT: u64 = 32768;
        let meta = self.path.metadata()?;
        if !meta.is_file() {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        let mut file = File::open(&self.path)?;
        let len = file.metadata()?.len();
        let mut start = self.offset;
        let mut previous = vec![0; self.checkpoint.len()];
        if start > 0 && len >= start {
            file.seek(SeekFrom::Start(start - previous.len() as u64))?;
            file.read_exact(&mut previous)?;
        }
        if len < start || previous != self.checkpoint {
            start = 0;
            self.partial.clear();
        }
        if len == start {
            if len == 0 {
                self.offset = 0;
                self.checkpoint.clear();
            }
            return Ok(vec![]);
        }
        let skip = len - start > LIMIT;
        if skip {
            start = len - LIMIT;
            self.partial.clear();
        }
        file.seek(SeekFrom::Start(start))?;
        let mut buf = Vec::new();
        file.by_ref().take(len - start).read_to_end(&mut buf)?;
        self.offset = start + buf.len() as u64;
        if start == 0 || skip {
            self.checkpoint.clear();
        }
        self.checkpoint.extend_from_slice(&buf);
        self.checkpoint
            .drain(..self.checkpoint.len().saturating_sub(64));
        let mut rows = vec![];
        if skip {
            rows.push("[Showing the latest 32 KiB]".into());
        }
        let mut dropping = skip;
        for byte in buf {
            if byte == b'\n' {
                if !dropping {
                    let text = String::from_utf8_lossy(&self.partial)
                        .chars()
                        .filter(|c| !c.is_control())
                        .collect::<String>();
                    if !text.is_empty() {
                        rows.push(text);
                    }
                }
                self.partial.clear();
                dropping = false;
            } else if !dropping && self.partial.len() < 4096 {
                self.partial.push(byte);
            }
        }
        Ok(rows)
    }
}

/// Historis terbatas per sumber agar file sibuk tidak menyingkirkan sumber lain.
#[derive(Default, Clone)]
pub struct Logs {
    sources: Vec<Source>,
    rows: VecDeque<(String, std::sync::Arc<str>)>,
    pub filter: usize,
}
impl Logs {
    /// Ambil baris baru dan tampilkan kesalahan file satu kali.
    pub fn refresh(&mut self) {
        let mut incoming = Vec::new();
        for source in &mut self.sources {
            let lines = match source.read() {
                Ok(lines) => {
                    source.error = None;
                    lines
                }
                Err(e) if source.error == Some(e.kind()) => continue,
                Err(e) => {
                    source.error = Some(e.kind());
                    vec![format!("[{}]", e.kind())]
                }
            };
            if lines.is_empty() {
                continue;
            }
            let mut remaining = 100_usize.saturating_sub(lines.len());
            self.rows.retain(|(name, _)| {
                if name != &source.name {
                    return true;
                }
                if remaining == 0 {
                    return false;
                }
                remaining -= 1;
                true
            });
            incoming.push((source.name.clone(), lines.into_iter().rev().take(100)));
        }
        // Selang-seling sumber yang diperbarui bersamaan agar semua terlihat.
        let mut newest = VecDeque::new();
        loop {
            let before = newest.len();
            for (name, lines) in &mut incoming {
                if let Some(text) = lines.next() {
                    newest.push_back((name.clone(), text.into()));
                }
            }
            if before == newest.len() {
                break;
            }
        }
        if !newest.is_empty() {
            newest.append(&mut self.rows);
            self.rows = newest;
        }
    }
    /// Buka semua sumber atau satu file yang dipilih.
    pub fn selected(&self) -> Option<&str> {
        self.filter
            .checked_sub(1)
            .map(|i| self.sources[i].name.as_str())
    }
    /// Jumlah sumber yang terdaftar.
    pub fn count(&self) -> usize {
        self.sources.len()
    }
    /// Saring berdasarkan label file tanpa membaca ulang disk.
    pub fn visible(&self) -> impl Iterator<Item = &(String, std::sync::Arc<str>)> {
        self.rows
            .iter()
            .filter(|(name, _)| self.selected().is_none_or(|s| s == name))
    }
}

/// Uji pembacaan beberapa sumber tanpa mengakses log sistem.
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Baris parsial, file hilang dan rotasi tidak mengganggu sumber lain.
    #[test]
    fn multiple_sources() -> Result<()> {
        let d = tempfile::tempdir()?;
        let path = d.path().join("config.toml");
        fs::write(&path, "[logs]\napi='api.log'\nworker='worker.log'")?;
        let api = d.path().join("api.log");
        fs::write(&api, b"ready\r\npar")?;
        let mut logs = load(&path, false)?.logs;
        logs.refresh();
        logs.refresh();
        assert_eq!(logs.rows.len(), 2);
        fs::OpenOptions::new()
            .append(true)
            .open(&api)?
            .write_all(b"tial\n")?;
        fs::write(d.path().join("worker.log"), "WARN busy\n")?;
        logs.refresh();
        logs.filter = 1;
        assert_eq!(logs.visible().next().unwrap().1.as_ref(), "partial");
        logs.filter = 2;
        assert_eq!(logs.visible().next().unwrap().1.as_ref(), "WARN busy");
        fs::rename(&api, d.path().join("old.log"))?;
        fs::write(&api, "ERROR replacement file\n")?;
        logs.refresh();
        logs.filter = 1;
        assert_eq!(
            logs.visible().next().unwrap().1.as_ref(),
            "ERROR replacement file"
        );
        fs::write(&api, "x\n".repeat(200))?;
        logs.refresh();
        assert_eq!(logs.visible().count(), 100);
        Ok(())
    }
}
