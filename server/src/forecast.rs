//! Proyeksi kapasitas per mount tanpa model AI.

use monrusy_common::{Forecast, Volume};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

const HOUR: i64 = 3600;
const DAY: u64 = 86400;

/// Simpan satu riwayat per volume pada satu mesin.
#[derive(Default, Serialize, Deserialize)]
pub struct DiskTrends(HashMap<String, Trend>);

/// Titik per jam berisi waktu penerimaan dan byte bebas.
#[derive(Default, Serialize, Deserialize)]
struct Trend {
    total: u64,
    points: Vec<(i64, u64)>,
    warned: bool,
}

impl DiskTrends {
    /// Perbarui proyeksi dan kembalikan hanya peringatan baru.
    pub fn observe(&mut self, volumes: &mut [Volume], at: i64, days: u16) -> Vec<String> {
        let mut next = HashMap::new();
        let mut alerts = Vec::new();
        for v in volumes {
            let mut trend = self.0.remove(&v.mount).unwrap_or_default();
            if trend.total != v.total
                || trend
                    .points
                    .last()
                    .is_some_and(|&(t, _)| at < t || at - t > 2 * HOUR)
            {
                trend = Trend {
                    total: v.total,
                    ..Default::default()
                };
            }
            let hourly = trend.points.last().is_none_or(|&(t, _)| at - t >= HOUR);
            if hourly {
                trend.points.retain(|&(t, _)| at - t <= 48 * HOUR);
                trend.points.push((at, v.free));
            }
            let result = trend.predict(v.free, days);
            if result.warning && !trend.warned {
                alerts.push(format!(
                    "{} akan penuh dalam ~{} · {} tersisa",
                    v.mount,
                    result.remaining(true),
                    Volume::size(v.free)
                ));
                trend.warned = true;
            }
            // Aktifkan ulang setelah estimasi melewati batas dengan margin 25%.
            let horizon = u64::from(days) * DAY;
            if hourly
                && (result.seconds.is_none()
                    || result.seconds.is_some_and(|s| s > horizon + horizon / 4))
            {
                trend.warned = false;
            }
            v.forecast = Some(result);
            next.insert(v.mount.clone(), trend);
        }
        self.0 = next;
        alerts
    }
}

impl Trend {
    /// Regresi linier terhadap waktu aktual, dengan ruang bebas terbaru sebagai titik awal.
    fn predict(&self, free: u64, days: u16) -> Forecast {
        let mut result = Forecast {
            learning: self.points.len() < 7,
            ..Default::default()
        };
        if result.learning || free == 0 {
            return result;
        }
        let (start, base) = self.points[0];
        let n = self.points.len() as f64;
        let (mut sx, mut sy, mut xx, mut yy, mut xy) = (0., 0., 0., 0., 0.);
        for &(t, available) in &self.points {
            let x = (t - start) as f64;
            let y = base as f64 - available as f64;
            sx += x;
            sy += y;
            xx += x * x;
            yy += y * y;
            xy += x * y;
        }
        let cov = xy - sx * sy / n;
        let var = xx - sx * sx / n;
        // Abaikan tren lemah, satu lonjakan, atau pertumbuhan yang sudah berhenti.
        let mid = self.points[self.points.len() / 2].1;
        let recent = self.points[self.points.len() - 4].1;
        if free >= recent
            || cov <= 0.
            || cov * cov < 0.8 * var * (yy - sy * sy / n)
            || mid >= base
            || free >= mid
        {
            return result;
        }
        let rate = cov / var;
        let seconds = (free as f64 / rate).ceil() as u64;
        result.seconds = Some(seconds);
        result.bytes_per_day = (rate * DAY as f64).round() as u64;
        result.warning = seconds <= u64::from(days) * DAY;
        result
    }
}
