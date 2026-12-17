//! Format data bersama untuk agen dan gateway.

use serde::{Deserialize, Serialize};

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
    /// Total byte masuk dan keluar per detik.
    pub bytes_sec: u64,
    /// Detik sejak mesin menyala.
    pub uptime: u64,
}

impl Metrics {
    /// Periksa ID, nama OS, dan rentang persentase sebelum menyimpan.
    pub fn valid(&self) -> bool {
        valid_id(&self.id)
            && valid_id(&self.os)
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
