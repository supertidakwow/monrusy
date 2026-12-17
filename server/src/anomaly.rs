//! Deteksi kenaikan di luar pola normal tiap mesin tanpa model AI.

use super::*;

/// Riwayat terpisah agar data disk yang hilang tidak dianggap nol.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Detector {
    cpu_history: Vec<f64>,
    ram_history: Vec<f64>,
    disk_history: Vec<f64>,
    rates: Vec<f64>,
}

/// Hasil perbandingan satu metrik dengan riwayat sebelumnya.
#[derive(Clone)]
pub struct Reading {
    /// Nama aturan insiden.
    pub kind: &'static str,
    /// Nilai terbaru dalam persen atau byte per detik.
    pub value: f64,
    /// Banyak sampel sebelum pembacaan ini.
    pub count: usize,
    /// Rata-rata sebelum pembacaan ini.
    pub mean: f64,
    /// Batas atas setelah periode belajar selesai.
    pub limit: Option<f64>,
}

impl Reading {
    /// Tunggu sepuluh sampel sebelum menandai lonjakan.
    pub fn anomalous(&self) -> bool {
        self.limit.is_some_and(|limit| self.value > limit)
    }
}

/// Hitung batas sebelum menambahkan nilai baru ke jendela 60 sampel.
fn measure(
    history: &mut Vec<f64>,
    kind: &'static str,
    value: f64,
    sigma: f64,
    floor: f64,
) -> Reading {
    let count = history.len();
    let n = count.max(1) as f64;
    let mean = history.iter().sum::<f64>() / n;
    let limit = (count >= 10).then(|| {
        let variance = history.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n;
        let upper = mean + sigma * variance.sqrt().max(floor);
        if kind == "Network" {
            upper
        } else {
            upper.min(100.)
        }
    });
    if count >= 60 {
        history.remove(0);
    }
    history.push(value);
    Reading {
        kind,
        value,
        count,
        mean,
        limit,
    }
}

impl Detector {
    /// Batasi sensitivitas minimum agar fluktuasi kecil tidak memicu alert.
    pub fn observe(&mut self, m: &Metrics, sigma: f64) -> Vec<Reading> {
        let mut result = vec![
            measure(&mut self.cpu_history, "CPU spike", m.cpu, sigma, 5.),
            measure(&mut self.ram_history, "RAM spike", m.ram, sigma, 2.),
            measure(&mut self.rates, "Network", m.bytes_sec as f64, sigma, 1024.),
        ];
        if let Some(value) = m.disk {
            result.push(measure(
                &mut self.disk_history,
                "Disk spike",
                value,
                sigma,
                1.,
            ));
        }
        result
    }
}
