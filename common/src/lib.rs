//! Format data bersama untuk agen dan gateway.

use serde::{Deserialize, Serialize};

/// Proyeksi lokal dari tren penggunaan disk.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Forecast {
    pub learning: bool,
    pub bytes_per_day: u64,
    pub seconds: Option<u64>,
    pub warning: bool,
}

impl Forecast {
    /// Tampilkan waktu tersisa dalam hari atau jam untuk disk yang hampir penuh.
    pub fn remaining(&self, indonesia: bool) -> String {
        let Some(s) = self.seconds else {
            return "—".into();
        };
        let (n, unit) = if s >= 86400 {
            (s.div_ceil(86400), if indonesia { "hari" } else { "d" })
        } else if s >= 3600 {
            (s.div_ceil(3600), if indonesia { "jam" } else { "h" })
        } else {
            (s.div_ceil(60), if indonesia { "menit" } else { "min" })
        };
        if indonesia {
            format!("{n} {unit}")
        } else {
            format!("{n}{unit}")
        }
    }
}

/// Kapasitas volume yang terpasang, dalam byte.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Volume {
    pub mount: String,
    pub total: u64,
    pub free: u64,
    /// Dihitung oleh penerima sampel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forecast: Option<Forecast>,
}

impl Volume {
    /// Hitung persentase ruang yang tidak tersedia.
    pub fn usage(&self) -> f64 {
        100.0 * (1.0 - self.free as f64 / self.total.max(1) as f64)
    }

    /// Ringkas kapasitas dengan satuan biner.
    pub fn size(bytes: u64) -> String {
        let mut value = bytes as f64;
        for unit in ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"] {
            if value < 1024. {
                return format!("{value:.1}{unit}");
            }
            value /= 1024.;
        }
        unreachable!()
    }

    /// Bedakan data yang belum cukup dari tren yang tidak konsisten.
    pub fn outlook(&self) -> String {
        if self.free == 0 {
            return "Disk full".into();
        }
        match &self.forecast {
            None => "No forecast".into(),
            Some(f) if f.learning => "Learning trend · need 7 hourly samples".into(),
            Some(f) if f.seconds.is_none() => "No consistent growth".into(),
            Some(f) => format!(
                "{}Full in ~{} · +{}/day",
                if f.warning { "▲ " } else { "" },
                f.remaining(false),
                Self::size(f.bytes_per_day)
            ),
        }
    }

    /// Gunakan format yang sama di Telegram dan chat lokal.
    pub fn report(&self) -> String {
        let mut text = format!(
            "{} · {:.1}% used · {} free / {}",
            self.mount,
            self.usage(),
            Self::size(self.free),
            Self::size(self.total)
        );
        if self.forecast.is_some() {
            text.push_str(&format!(" · {}", self.outlook()));
        }
        text
    }
}

/// Nama Docker tanpa awalan garis miring.
pub fn valid_container_name(name: &str) -> bool {
    name.as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphanumeric)
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

/// Kondisi container saat agen membaca Docker Engine.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ContainerSnapshot {
    /// ID lengkap membedakan container yang dibuat ulang dengan nama sama.
    pub id: String,
    pub name: String,
    pub status: String,
    /// Detik sejak proses terakhir menyala.
    pub uptime: Option<u64>,
    pub restart_count: Option<u64>,
    /// Kode terakhir bila Docker melaporkan proses sudah berhenti.
    pub exit_code: Option<i64>,
    /// Container berhenti atau belum menerima statistik.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<ContainerStats>,
}

impl ContainerSnapshot {
    /// Deteksi restart di antara dua sampel dengan ID yang sama.
    pub fn restarted_since(&self, old: &Self) -> bool {
        let increased = old
            .restart_count
            .zip(self.restart_count)
            .is_some_and(|(a, b)| b > a);
        let reset = old.uptime.zip(self.uptime).is_some_and(|(a, b)| b < a);
        (self.status == "restarting" && (old.status != "restarting" || increased))
            || (self.status == "running" && old.status != "restarting" && (increased || reset))
    }
}

/// Statistik satu interval Docker. Nilai kosong berarti tidak tersedia.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ContainerStats {
    /// Persentase CPU dapat melebihi 100 pada beberapa inti.
    pub cpu: Option<f64>,
    /// Memori aktif dalam byte.
    pub memory_bytes: Option<u64>,
    pub memory_limit: Option<u64>,
    /// Total byte masuk dan keluar dari semua antarmuka.
    pub rx_bytes: Option<u64>,
    pub tx_bytes: Option<u64>,
}

/// Satu pembacaan metrik mesin.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Metrics {
    /// ID mesin sesuai konfigurasi.
    pub id: String,
    /// Nama sistem operasi dari target Rust.
    pub os: String,
    /// Persentase penggunaan CPU seluruh mesin.
    pub cpu: f64,
    /// Persentase RAM terpakai.
    pub ram: f64,
    /// Persentase tertinggi dari volume yang terukur.
    pub disk: Option<f64>,
    /// Sampel lama hanya menyimpan nilai tertinggi.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volumes: Vec<Volume>,
    /// None jika Docker tidak dipantau, daftar kosong jika tak ada container.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub containers: Option<Vec<ContainerSnapshot>>,
    /// Total byte masuk dan keluar per detik.
    pub bytes_sec: u64,
    /// Detik sejak mesin menyala.
    pub uptime: u64,
}

impl Metrics {
    /// Periksa ID, nama OS, dan rentang persentase sebelum menyimpan.
    pub fn valid(&self) -> bool {
        let mut ids = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        valid_id(&self.id)
            && valid_id(&self.os)
            && self.containers.iter().flatten().all(|c| {
                valid_id(&c.id)
                    && valid_id(&c.status)
                    && valid_container_name(&c.name)
                    && ids.insert(&c.id)
                    && names.insert(&c.name)
                    && c.restart_count.is_none_or(|v| i64::try_from(v).is_ok())
                    && c.stats
                        .as_ref()
                        .and_then(|s| s.cpu)
                        .is_none_or(|cpu| cpu.is_finite() && cpu >= 0.)
            })
            && self.volumes.iter().all(|v| {
                v.total > 0
                    && v.free <= v.total
                    && !v.mount.is_empty()
                    && !v.mount.chars().any(char::is_control)
            })
            && (self.volumes.is_empty()
                || self.disk.is_some_and(|d| {
                    (d - self.volumes.iter().map(Volume::usage).fold(0., f64::max)).abs() < 1e-8
                }))
            && [Some(self.cpu), Some(self.ram), self.disk]
                .into_iter()
                .flatten()
                .all(|v| (0.0..=100.0).contains(&v))
    }
}

/// Terima 1–64 karakter ASCII berupa huruf, angka, tanda hubung, atau garis bawah.
pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}

/// Tugas untuk satu mesin dengan batas waktu pengambilan.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Task {
    /// ID unik untuk mencegah eksekusi ulang.
    pub id: String,
    /// ID agen tujuan.
    pub host: String,
    /// Operasi dan nama layanan jika diperlukan.
    pub action: Action,
    /// Batas waktu Unix dalam detik.
    pub expires: i64,
}

/// Operasi yang dikenali agen. Tidak ada perintah shell bebas.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Delapan proses dengan penggunaan CPU tertinggi.
    Top,
    /// Kapasitas dan ruang kosong tiap volume.
    Disk,
    /// Total trafik per antarmuka.
    Network,
    /// Status semua layanan dalam daftar izin.
    Services,
    /// Status satu layanan.
    Status(String),
    /// Mulai ulang layanan yang telah dikonfirmasi admin.
    Restart(String),
    /// Tampilkan bagian akhir log dari container yang dipilih.
    ContainerLogs { name: String, id: String },
    /// Ikat restart ke ID yang dikonfirmasi agar pengganti tidak terkena.
    ContainerRestart { name: String, id: String },
}

impl Action {
    /// Gunakan jalur konfirmasi dan perlindungan pengiriman ulang yang sama.
    pub fn requires_confirmation(&self) -> bool {
        matches!(self, Self::Restart(_) | Self::ContainerRestart { .. })
    }

    /// Target Docker beserta daftar izin yang perlu diperiksa.
    pub fn container(&self) -> Option<(&str, &str)> {
        match self {
            Self::ContainerLogs { name, id } | Self::ContainerRestart { name, id } => {
                Some((name, id))
            }
            _ => None,
        }
    }
}

/// Hasil tugas yang dikirim kembali ke gateway.
#[derive(Serialize, Deserialize)]
pub struct Report {
    /// ID tugas asal.
    pub id: String,
    /// Teks hasil untuk notifikasi dan audit.
    pub result: String,
}

/// Waktu Unix dalam detik. Kembalikan nol jika jam mendahului epoch.
pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
