//! Dashboard gateway yang dirender di server dengan Askama.

use super::*;
use askama::Template;
use axum::extract::Query;

/// Data ringkasan, grafik, dan insiden untuk template HTML.
#[derive(Template)]
#[template(path = "index.html")]
struct Dashboard {
    ai_label: String,
    hosts: Vec<Host>,
    online: usize,
    incidents: Vec<Incident>,
    active: usize,
    selected: String,
    lines: [String; 3],
}

/// Pilih mesin dari parameter kueri dan ubah riwayat persentase menjadi koordinat SVG.
pub async fn page(
    State(app): State<Shared>,
    Query(q): Query<HashMap<String, String>>,
) -> Result<Html<String>, Code> {
    let hosts = app.hosts().await.map_err(internal)?;
    let selected = q
        .get("host")
        .filter(|s| valid_id(s))
        .cloned()
        .or_else(|| hosts.first().map(|h| h.latest.metrics.id.clone()))
        .unwrap_or_default();
    let history = app.history(&selected, 120).await.map_err(internal)?;
    let mut lines = [String::new(), String::new(), String::new()];
    for (i, s) in history.iter().enumerate() {
        let m = &s.metrics;
        for (j, v) in [Some(m.cpu), Some(m.ram), m.disk].into_iter().enumerate() {
            if let Some(y) = v {
                // Balik sumbu Y karena koordinat SVG bertambah ke bawah.
                lines[j].push_str(&format!("{},{:.1} ", i * 5, 100. - y));
            }
        }
    }
    let incidents = app.incidents().await.map_err(internal)?;
    let online = hosts.iter().filter(|h| h.online).count();
    let active = incidents.iter().filter(|i| i.closed.is_none()).count();
    Dashboard {
        ai_label: format!("{} · {}", app.cfg.provider_label(), app.cfg.model),
        hosts,
        online,
        incidents,
        active,
        selected,
        lines,
    }
    .render()
    .map(Html)
    .map_err(|_| Code::INTERNAL_SERVER_ERROR)
}
