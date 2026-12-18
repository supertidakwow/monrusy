//! Inventaris Docker per mesin dan statistik container terpilih.

use super::*;
use monrusy_common::{ContainerSnapshot, Volume};
use std::collections::HashMap;

/// Bandingkan ID yang sama selama satu menit terakhir, termasuk restart manual.
fn recent_restarts(ui: &Ui) -> HashMap<&str, i64> {
    let mut previous: HashMap<&str, &ContainerSnapshot> = HashMap::new();
    let mut restarted = HashMap::new();
    if !ui.data.online {
        return restarted;
    }
    let cutoff = now() - 60;
    let samples = &ui.data.samples;
    let start = samples.partition_point(|s| s.at < cutoff).saturating_sub(1);
    for sample in &samples[start..] {
        for item in sample.metrics.containers.iter().flatten() {
            if let Some(old) = previous.insert(&item.id, item)
                && sample.at >= cutoff
                && item.restarted_since(old)
            {
                restarted.insert(item.id.as_str(), sample.at);
            }
        }
    }
    restarted
}

/// Bedakan proses berhenti normal, gagal, dan baru dimulai ulang.
fn status(item: &ContainerSnapshot, recent: bool) -> (String, Color) {
    match (item.status.as_str(), item.exit_code) {
        ("exited" | "dead" | "stopped", Some(code)) => {
            (format!("exit {code}"), if code == 0 { EDGE } else { PINK })
        }
        ("running", _) if recent => ("↻ running".into(), GOLD),
        ("running", _) => (item.status.clone(), SAGE),
        ("restarting" | "paused", _) => (item.status.clone(), GOLD),
        ("dead", _) => (item.status.clone(), PINK),
        _ => (item.status.clone(), EDGE),
    }
}

/// Pertahankan tanda kosong saat statistik Docker belum tersedia.
fn size(value: Option<u64>) -> String {
    value.map_or_else(|| "—".into(), Volume::size)
}

/// Tampilkan semua status tanpa menyaring container yang tidak aktif.
pub(super) fn draw(f: &mut Frame, r: Rect, ui: &Ui) {
    let Some(items) = ui.containers() else {
        line(f, r, 0, "Docker data unavailable", GOLD);
        line(f, r, 2, "Check the docker build feature, socket", INK);
        line(f, r, 3, "and [docker] enabled on this machine.", INK);
        return;
    };
    if items.is_empty() {
        line(f, r, 0, "No containers on this machine.", EDGE);
        return;
    }
    let mut list: Vec<_> = items.iter().collect();
    list.sort_unstable_by_key(|c| (&c.name, &c.id));
    let selected = ui.offset.min(list.len() - 1);
    let running = list.iter().filter(|c| c.status == "running").count();
    let restarts = recent_restarts(ui);
    row(
        f,
        r,
        0,
        vec![
            accent("DOCKER  ", GOLD),
            accent(format!("{running} running"), SAGE),
            Span::raw(format!(" · {} total", list.len())),
        ],
    );
    right(f, r, 0, format!("{}/{}", selected + 1, list.len()), EDGE);
    let wide = r.width >= 80;
    let width = r.width as usize - if wide { 64 } else { 32 };
    let extra = if wide {
        "        RX        TX    RESTARTS"
    } else {
        ""
    };
    line(
        f,
        r,
        1,
        format!(
            "  {:width$}{:11}{:>9}{:>10}{extra}",
            "NAME", "STATUS", "CPU", "RAM"
        ),
        EDGE,
    );
    let visible = usize::from(r.height.saturating_sub(6)).max(1);
    let first = selected
        .saturating_sub(visible / 2)
        .min(list.len().saturating_sub(visible));
    for (i, c) in list.iter().enumerate().skip(first).take(visible) {
        let focus = i == selected;
        let stats = c.stats.as_ref();
        let cpu = stats
            .and_then(|s| s.cpu)
            .map_or_else(|| "—".into(), |v| format!("{v:.1}%"));
        let ram = size(stats.and_then(|s| s.memory_bytes));
        let (state, color) = status(c, restarts.contains_key(c.id.as_str()));
        let mut spans = vec![
            accent(if focus { "› " } else { "  " }, PEACH),
            Span::styled(
                format!("{:<width$.limit$}", c.name, limit = width - 1),
                Style::new().fg(if focus { PEACH } else { INK }),
            ),
            accent(format!("{state:<11.11}"), color),
            Span::raw(format!("{cpu:>9}{ram:>10}")),
        ];
        if wide {
            let rx = size(stats.and_then(|s| s.rx_bytes));
            let tx = size(stats.and_then(|s| s.tx_bytes));
            spans.push(Span::raw(format!("{rx:>10}{tx:>10}{:>12}", count(c))));
        }
        row(f, r, 2 + (i - first) as u16, spans);
    }
    let c = list[selected];
    let stats = c.stats.as_ref();
    let y = r.height - 4;
    line(f, r, y, "─".repeat(r.width.into()), EDGE);
    row(
        f,
        r,
        y + 1,
        vec![
            accent(&c.name, PEACH),
            Span::styled(format!("  {:.12}", c.id), Style::new().fg(EDGE)),
        ],
    );
    let uptime = c.uptime.map_or_else(|| "—".into(), |v| age(v as i64));
    let mut details = vec![
        accent("Up ", SAGE),
        Span::raw(uptime),
        accent("  Restarts ", GOLD),
        Span::raw(count(c)),
    ];
    if c.status == "restarting"
        && let Some(code) = c.exit_code
    {
        details.push(accent(format!("  exit {code}"), PINK));
    } else if let Some(at) = restarts.get(c.id.as_str()) {
        details.push(accent(format!("  ↻ {} ago", age(now() - at)), GOLD));
    }
    row(f, r, y + 2, details);
    row(
        f,
        r,
        y + 3,
        vec![
            accent("RX ", CYAN),
            Span::raw(size(stats.and_then(|s| s.rx_bytes))),
            accent("  TX ", CYAN),
            Span::raw(size(stats.and_then(|s| s.tx_bytes))),
            accent("  Limit ", EDGE),
            Span::raw(size(stats.and_then(|s| s.memory_limit))),
        ],
    );
}

/// Jangan samakan jumlah restart yang tidak diketahui dengan nol.
fn count(c: &ContainerSnapshot) -> String {
    c.restart_count
        .map_or_else(|| "—".into(), |v| v.to_string())
}
