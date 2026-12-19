//! Komponen tampilan Ratatui dengan latar bawaan terminal.

mod containers;
#[cfg(feature = "security")]
mod security;

use crate::tui::Ui;
use monrusy_common::now;
use ratatui::{
    Frame,
    prelude::*,
    widgets::{Paragraph, Sparkline},
};

const INK: Color = Color::Reset;
const EDGE: Color = Color::Indexed(245);
const GOLD: Color = Color::Indexed(221);
const PEACH: Color = Color::Indexed(215);
const CYAN: Color = Color::Indexed(80);
const SAGE: Color = Color::Indexed(114);
const PINK: Color = Color::Indexed(203);

/// Ringkas durasi ke satuan yang sesuai dan abaikan selisih waktu negatif.
pub(crate) fn age(s: i64) -> String {
    match s.max(0) {
        s @ 0..60 => format!("{s}s"),
        s @ 60..3600 => format!("{}m", s / 60),
        s @ 3600..86400 => format!("{}h {}m", s / 3600, s % 3600 / 60),
        s => format!("{}d {}h", s / 86400, s % 86400 / 3600),
    }
}

/// Ubah byte per detik ke satuan biner yang mudah dibaca.
pub(crate) fn rate(v: u64) -> String {
    let mut value = v as f64;
    for unit in ["B", "KiB", "MiB", "GiB"] {
        if value < 1024. || unit == "GiB" {
            return format!("{value:.1} {unit}/s");
        }
        value /= 1024.;
    }
    unreachable!()
}

/// Tulis satu baris jika masih berada di dalam area.
fn line(f: &mut Frame, r: Rect, y: u16, text: impl Into<String>, color: Color) {
    if y < r.height {
        f.render_widget(
            Paragraph::new(text.into()).fg(color),
            Rect::new(r.x, r.y + y, r.width, 1),
        );
    }
}

/// Logo piksel untuk bantuan CLI dan dasbor.
pub const LOGO: [&str; 3] = [
    "█▄ ▄█ ▄▀▀▄ █▄ █ █▀▀▄ █  █ ▄▀▀▀ ▀▄ ▄▀",
    "█ ▀ █ █  █ █ ▀█ █▀▄  █  █ ▀▀▀▄   █  ",
    "▀   ▀  ▀▀  ▀  ▀ ▀  ▀  ▀▀  ▀▀▀    ▀  ",
];
/// Gradasi dari kuning ke jingga.
pub const GRADIENT: [u8; 3] = [222, 215, 209];

/// Batasi teks ke satu baris agar nama panjang tidak menimpa kolom lain.
fn row(f: &mut Frame, r: Rect, y: u16, spans: Vec<Span<'_>>) {
    if y < r.height {
        f.render_widget(Line::from(spans), Rect::new(r.x, r.y + y, r.width, 1));
    }
}

/// Tonjolkan angka dan pintasan tanpa mengubah latar terminal.
fn accent(text: impl Into<String>, color: Color) -> Span<'static> {
    Span::styled(text.into(), Style::new().fg(color).bold())
}

/// Letakkan informasi tambahan di ujung kanan baris.
fn right(f: &mut Frame, r: Rect, y: u16, text: String, color: Color) {
    let label = Line::from(Span::styled(text, Style::new().fg(color)));
    f.render_widget(label.right_aligned(), Rect::new(r.x, r.y + y, r.width, 1));
}

/// Tampilkan mesin, mode, dan usia sampel terakhir.
fn header(f: &mut Frame, r: Rect, ui: &Ui) {
    let d = &ui.data;
    let wide = r.width >= 76;
    let info = if wide {
        for (y, (s, c)) in LOGO.iter().zip(GRADIENT).enumerate() {
            line(f, r, y as u16, *s, Color::Indexed(c));
        }
        Rect::new(r.x + 40, r.y, r.width - 40, 3)
    } else {
        r
    };
    let (state, color) = if ui.error {
        ("SQLite error", PINK)
    } else if d.samples.is_empty() {
        ("Waiting", GOLD)
    } else if d.online {
        ("Online", SAGE)
    } else {
        ("Stale data", PINK)
    };
    let pos = d.hosts.iter().position(|s| s == &d.selected).unwrap_or(0) + 1;
    let index = if d.hosts.len() > 1 {
        format!("  {pos}/{}", d.hosts.len())
    } else {
        String::new()
    };
    let name = if d.selected.is_empty() {
        "Server"
    } else {
        &d.selected
    };
    let title = if wide {
        ui.mode.to_owned()
    } else {
        format!("MONRUSY  /  {}", ui.mode)
    };
    row(f, info, 0, vec![accent(title, GOLD), Span::raw(index)]);
    right(f, info, 0, format!("■ {state}"), color);
    row(f, info, 1, vec![accent(name, INK)]);
    if let Some(s) = d.samples.last() {
        let elapsed = now() - s.at;
        let age_label = if elapsed <= 1 {
            "just now".to_string()
        } else {
            format!("{} ago", age(elapsed))
        };
        let os = format!("{} · up {}", s.metrics.os, age(s.metrics.uptime as i64));
        let space = info
            .width
            .saturating_sub(Line::raw(&age_label).width() as u16 + 1);
        line(f, Rect::new(info.x, info.y, space, 3), 2, os, INK);
        right(f, info, 2, age_label, EDGE);
    }
}

/// Sesuaikan navigasi dan pintasan dengan sumber data dan tab aktif.
pub fn draw(f: &mut Frame, ui: &Ui) {
    let a = f.area();
    if a.width < 48 || a.height < 18 {
        line(f, a, 0, "MONRUSY  /  requires 48 × 18", GOLD);
        line(f, a, 1, "Resize the terminal · q quit", INK);
        return;
    }
    let w = (a.width - 4).min(176);
    let h = (a.height - if a.height >= 24 { 2 } else { 0 }).min(36);
    let r = Rect::new((a.width - w) / 2, (a.height - h) / 2, w, h);
    header(f, r, ui);
    let split = w >= 76 && !ui.solo && !ui.help;
    let left = ui.monitor_width(w);
    let mut commands = vec![];
    for (key, text) in [
        ("F2", if w < 76 { "panel" } else { "focus" }),
        ("F3", if ui.solo { "split" } else { "expand" }),
        ("F4", "hide"),
        ("Ctrl+←→", "resize"),
        (
            if ui.chatting { "Esc" } else { "/" },
            if ui.chatting && ui.chat.input.starts_with('/') {
                "close menu"
            } else if ui.chatting {
                "monitor"
            } else {
                "menu"
            },
        ),
    ] {
        if key == "Ctrl+←→" && (!split || w <= 76) {
            continue;
        }
        if w < 76 && (key == "F3" || key == "F4") {
            continue;
        }
        commands.push(accent(format!("[{key}]"), PEACH));
        commands.push(Span::raw(format!(" {text}  ")));
    }
    let toolbar = if h >= 25 { 4 } else { 3 };
    row(f, r, toolbar, commands);
    if w >= 87 {
        right(
            f,
            r,
            toolbar,
            format!("v{}", env!("CARGO_PKG_VERSION")),
            EDGE,
        );
    }
    let pane = Rect::new(r.x, r.y + toolbar + 2, w, h - toolbar - 2);
    if split {
        for y in 0..pane.height {
            line(
                f,
                Rect::new(r.x + left + 1, pane.y, 1, pane.height),
                y,
                "│",
                EDGE,
            );
        }
    }
    if split || ui.chatting {
        let dx = if split { left + 3 } else { 0 };
        conversation(f, Rect::new(pane.x + dx, pane.y, w - dx, pane.height), ui);
    }
    if split || !ui.chatting {
        monitor(f, Rect::new(pane.x, pane.y, left, pane.height), ui);
    }
}

/// Tampilkan hasil yang sesuai dan jaga pilihan tetap terlihat di panel pendek.
fn completions(f: &mut Frame, r: Rect, chat: &crate::chat::Chat) {
    let options = crate::commands::matches(&chat.input, &chat.skills);
    let title = if chat.input.to_lowercase().starts_with("/findskill ") {
        "Installed skills".to_owned()
    } else if chat.skills.len() == 1 {
        "Commands · 1 skill".into()
    } else {
        format!("Commands · {} skills", chat.skills.len())
    };
    row(f, r, 0, vec![accent(title, GOLD)]);
    let count = options.len();
    if count == 0 {
        if chat.skills.is_empty() && chat.input.starts_with("/findskill ") {
            line(f, r, 2, "No installed skills found.", INK);
            line(f, r, 4, "Check .agents/skills", GOLD);
        } else {
            line(f, r, 2, "No matches.", INK);
        }
        line(f, r, 3, "Esc to go back", EDGE);
        return;
    }
    right(f, r, 0, format!("{}/{}", chat.selected + 1, count), EDGE);
    let visible = r.height as usize - 2;
    let start = (chat.selected + 1).saturating_sub(visible);
    for (i, c) in options.iter().enumerate().skip(start).take(visible) {
        let active = i == chat.selected;
        row(
            f,
            r,
            (i - start + 1) as u16,
            vec![
                accent(
                    if active {
                        "› "
                    } else if c.path.is_some() {
                        "✦ "
                    } else {
                        "  "
                    },
                    CYAN,
                ),
                accent(
                    format!("{:<10} ", c.name),
                    if active {
                        CYAN
                    } else if c.path.is_some() {
                        SAGE
                    } else {
                        PEACH
                    },
                ),
                Span::raw(c.description),
            ],
        );
    }
    line(f, r, r.height - 1, "↑↓ move  Tab fill  Esc close", EDGE);
}

/// Susun percakapan dari bawah agar jawaban terbaru langsung terbaca.
fn conversation(f: &mut Frame, r: Rect, ui: &Ui) {
    let chat = &ui.chat;
    let color = if ui.chatting { CYAN } else { INK };
    row(f, r, 0, vec![accent("✦ AI chat", color)]);
    right(
        f,
        r,
        0,
        if chat.pending.is_some() {
            "Thinking…"
        } else if chat.client.as_ref().is_some_and(|c| c.tools_enabled()) {
            "Read-only tools"
        } else if chat.client.is_some() {
            "Ready"
        } else {
            "Off"
        }
        .into(),
        if chat.client.is_some() { SAGE } else { GOLD },
    );
    line(f, r, 1, "─".repeat(r.width as usize), EDGE);
    if ui.chatting {
        line(f, r, 1, "▀▀▀▀▀▀▀▀▀", CYAN);
    }
    let area = Rect::new(r.x, r.y + 2, r.width, r.height - 6);
    let empty = chat.history.is_empty() && chat.pending.is_none() && chat.local.is_none();
    let menu = chat.input.starts_with('/');
    if menu {
        completions(f, area, chat);
    } else {
        let mut lines = vec![];

        if empty {
            if area.height >= 12 || (area.height >= 11 && chat.client.is_none()) {
                // Spasi kanan menggeser antena dan kaki ke kiri.
                for (art, color) in [
                    ("▄█▄     ", 222),
                    ("▄█▀▀▀▀▀█▄  ", 221),
                    ("▐█  █ █  █▌ ", 215),
                    ("▀█▄▄▄▄▄█▀  ", 209),
                    ("▀▀   ▀▀   ", 203),
                ] {
                    lines.push(Line::from(accent(art, Color::Indexed(color))).centered());
                }
                lines.push(Line::raw(""));
            }
            lines.push(Line::from(accent("Ask Monrusy", INK)).centered());
            if let Some(client) = &chat.client {
                lines.push(
                    Line::from(Span::styled(client.label(), Style::new().fg(CYAN))).centered(),
                );
                lines.push(Line::raw(""));
                for q in crate::chat::EXAMPLES {
                    let color = if chat.input == q { CYAN } else { PEACH };
                    lines.push(
                        Line::from(vec![accent("› ", color), Span::raw(format!("{q:<25}"))])
                            .centered(),
                    );
                }
                if area.height >= 14 && area.width >= 40 {
                    lines.push(Line::raw(""));
                    lines.push(
                        Line::raw(if client.tools_enabled() {
                            "Enter may share monitoring details."
                        } else {
                            "Enter sends your message and metrics."
                        })
                        .centered(),
                    );
                }
            } else {
                lines.push(Line::raw(""));
            }
        }
        for (question, answer) in &chat.history {
            lines.push(Line::from(accent("You", GOLD)));
            lines.push(Line::raw(question.as_str()));
            lines.push(Line::from(accent("Monrusy", SAGE)));
            lines.extend(answer.lines().map(Line::raw));
            lines.push(Line::raw(""));
        }
        if let Some((question, _)) = &chat.pending {
            lines.push(Line::from(accent("You", GOLD)));
            lines.push(Line::raw(question.as_str()));
        }
        if let Some((name, output)) = &chat.local {
            lines.push(Line::from(accent(name.as_str(), CYAN)));
            lines.extend(output.lines().map(Line::raw));
        } else if !chat.notice.is_empty() {
            lines.push(Line::from(Span::styled(&chat.notice, Style::new().fg(GOLD))).centered());
        }
        let text = Paragraph::new(lines).wrap(ratatui::widgets::Wrap { trim: true });
        let height = text.line_count(area.width).min(u16::MAX as usize) as u16;
        let offset = height
            .saturating_sub(area.height)
            .saturating_sub(chat.scroll);
        let pad = if empty {
            area.height.saturating_sub(height) / 2
        } else {
            0
        };
        f.render_widget(
            text.scroll((offset, 0)),
            Rect::new(area.x, area.y + pad, area.width, area.height - pad),
        );
    }
    let border = if ui.chatting { CYAN } else { EDGE };
    line(
        f,
        r,
        r.height - 4,
        format!("┌{}┐", "─".repeat(r.width as usize - 2)),
        border,
    );
    line(
        f,
        r,
        r.height - 2,
        format!("└{}┘", "─".repeat(r.width as usize - 2)),
        border,
    );
    line(f, r, r.height - 3, "│", border);
    right(f, r, r.height - 3, "│".into(), border);
    let draft = Line::raw(chat.input.as_str());
    let skip = draft.width().saturating_sub(r.width as usize - 7);
    let prompt = if chat.client.is_none() && chat.input.is_empty() {
        "Type / for commands"
    } else if chat.input.is_empty() {
        if ui.chatting {
            "Ask a question or type /"
        } else {
            "F2 chat · / commands"
        }
    } else {
        chat.input.as_str()
    };
    row(
        f,
        r,
        r.height - 3,
        vec![accent("│ ", border), accent("❯ ", PEACH)],
    );
    let input = Rect::new(r.x + 4, r.bottom() - 3, r.width - 6, 1);
    f.render_widget(
        Paragraph::new(prompt)
            .fg(if chat.input.is_empty() { EDGE } else { INK })
            .scroll((0, skip as u16)),
        input,
    );
    if ui.chatting {
        f.set_cursor_position((input.x + (draft.width() - skip) as u16, input.y));
    }
    if menu {
        line(f, r, r.height - 1, "Enter select · offline", CYAN);
        return;
    }
    if chat.client.is_none() {
        line(f, r, r.height - 1, "/ local commands", GOLD);
        return;
    }
    let hint = if empty {
        "Tab prompts"
    } else {
        "PgUp/Dn scroll"
    };
    row(
        f,
        r,
        r.height - 1,
        vec![accent("Enter", PEACH), Span::raw(format!(" send   {hint}"))],
    );
    if r.width >= 38 {
        right(f, r, r.height - 1, "/ menu".into(), GOLD);
    }
}

/// Bandingkan nilai saat ini dengan rata-rata dan batas dinamis.
fn anomalies(f: &mut Frame, r: Rect, ui: &Ui) {
    if ui.readings.is_empty() {
        line(f, r, 0, "Waiting for samples…", EDGE);
        return;
    }
    line(
        f,
        r,
        0,
        format!("{:<9}{:>11}{:>12}{:>12}", "METRIC", "NOW", "AVG", "LIMIT"),
        GOLD,
    );
    for (i, item) in ui.readings.iter().enumerate() {
        let fmt = |v: f64| {
            if item.kind == "Network" {
                rate(v as u64)
            } else {
                percent(Some(v))
            }
        };
        let limit = item
            .limit
            .map(fmt)
            .unwrap_or_else(|| format!("{}/10", item.count));
        let mean = if item.count > 0 {
            fmt(item.mean)
        } else {
            "—".into()
        };
        line(
            f,
            r,
            i as u16 + 1,
            format!(
                "{:<9}{:>11}{:>12}{:>12}",
                format!(
                    "{}{}",
                    if item.anomalous() { "▲ " } else { "" },
                    item.kind.trim_end_matches(" spike")
                ),
                fmt(item.value),
                mean,
                limit
            ),
            if item.anomalous() { PINK } else { INK },
        );
    }
    let y = ui.readings.len() as u16 + 2;
    let caption = if ui.spikes.is_empty() {
        if ui.readings.iter().any(|v| v.limit.is_none()) {
            "Learning from the first 10 samples".into()
        } else {
            "No recent anomalies".into()
        }
    } else {
        format!("ANOMALY HISTORY · {}", ui.spikes.len())
    };
    line(f, r, y, caption, GOLD);
    for (i, (at, item)) in ui
        .spikes
        .iter()
        .rev()
        .skip(ui.offset)
        .take(r.height.saturating_sub(y + 1) as usize)
        .enumerate()
    {
        let value = if item.kind == "Network" {
            rate(item.value as u64)
        } else {
            percent(Some(item.value))
        };
        line(
            f,
            r,
            y + 1 + i as u16,
            format!("{:<12} {:>12}   {} ago", item.kind, value, age(now() - at)),
            PINK,
        );
    }
}

/// Tampilkan log lokal terbaru tanpa mencampurnya dengan data agen.
fn logs(f: &mut Frame, r: Rect, ui: &Ui) {
    if ui.logs.count() == 0 {
        line(f, r, 0, "No local log files configured", GOLD);
        line(f, r, 2, "Add a [logs] section to your TOML file.", INK);
        line(f, r, 4, "[logs]", CYAN);
        line(f, r, 5, "app = 'app.log'", INK);
        line(f, r, 6, "worker = 'worker.log'", INK);
        return;
    }
    line(
        f,
        r,
        0,
        format!(
            "LOCAL · {} · newest first",
            ui.logs.selected().unwrap_or("All files")
        ),
        GOLD,
    );
    for (i, (name, text)) in ui
        .logs
        .visible()
        .skip(ui.offset)
        .take(r.height as usize - 1)
        .enumerate()
    {
        let upper = text.to_ascii_uppercase();
        let color = if upper.contains("ERROR") || upper.contains("FATAL") {
            PINK
        } else if upper.contains("WARN") {
            GOLD
        } else {
            INK
        };
        let indent = name.len() as u16 + 2;
        row(f, r, i as u16 + 1, vec![accent(name, CYAN)]);
        f.render_widget(
            Paragraph::new(text.as_ref())
                .fg(color)
                .scroll((0, ui.log_column)),
            Rect::new(r.x + indent, r.y + i as u16 + 1, r.width - indent, 1),
        );
    }
    if ui.logs.visible().next().is_none() {
        line(f, r, 2, "Waiting for log lines…", EDGE);
    }
}

/// Tampilkan kapasitas tiap volume dari sampel mesin terpilih.
fn disks(f: &mut Frame, r: Rect, ui: &Ui) {
    use monrusy_common::Volume;
    let Some(sample) = ui.data.samples.last() else {
        line(f, r, 0, "Waiting for the first sample…", EDGE);
        return;
    };
    let m = &sample.metrics;
    let count = m.volumes.len();
    if count == 0 {
        if m.disk.is_some() {
            line(
                f,
                r,
                0,
                format!("Highest disk usage  {}", percent(m.disk)),
                GOLD,
            );
            line(f, r, 2, "No volume details in this sample.", INK);
        } else {
            line(f, r, 0, "Disk data unavailable.", EDGE);
        }
        return;
    }
    let visible = usize::from((r.height - 1) / 3);
    let start = ui.offset.min(count.saturating_sub(1));
    line(f, r, 0, "VOLUMES", GOLD);
    right(
        f,
        r,
        0,
        format!("{}–{} of {count}", start + 1, (start + visible).min(count)),
        EDGE,
    );
    for (i, v) in m.volumes.iter().skip(start).take(visible).enumerate() {
        let y = 1 + 3 * i as u16;
        let bars = (r.width / 3).min(24);
        let width = r.width - bars - 9;
        let name = Rect::new(r.x, r.y, width, r.height);
        // Pertahankan akhir path agar mount dengan awalan sama bisa dibedakan.
        let path = Line::raw(v.mount.as_str());
        if path.width() > width as usize {
            line(f, name, y, "…", EDGE);
            f.render_widget(
                path.right_aligned(),
                Rect::new(r.x + 1, r.y + y, width - 1, 1),
            );
        } else {
            line(f, name, y, &v.mount, INK);
        }
        let color = if i + start == 0 { PEACH } else { SAGE };
        right(f, r, y, percent(Some(v.usage())), color);
        let info = format!(
            "{} used {} free {} total",
            Volume::size(v.total.saturating_sub(v.free)),
            Volume::size(v.free),
            Volume::size(v.total)
        );
        let meter = Rect::new(r.x + width + 1, r.y, bars, r.height);
        row(f, meter, y, pixel_meter(v.usage(), bars, color).to_vec());
        line(f, r, y + 1, info, INK);
        let warning = v.forecast.as_ref().is_some_and(|p| p.warning);
        if ui.data.online {
            line(
                f,
                r,
                y + 2,
                v.outlook(),
                if warning || v.free == 0 { PINK } else { CYAN },
            );
        } else {
            line(f, r, y + 2, "Offline · forecast paused", EDGE);
        }
    }
}

/// Utamakan volume dengan waktu tersisa paling singkat.
fn urgent_disk(ui: &Ui) -> Option<&monrusy_common::Forecast> {
    if !ui.data.online || ui.error {
        return None;
    }
    ui.data
        .samples
        .last()?
        .metrics
        .volumes
        .iter()
        .filter_map(|v| v.forecast.as_ref())
        .filter(|p| p.warning)
        .min_by_key(|p| p.seconds)
}

/// Pertahankan tab monitor saat panel diperbesar atau disembunyikan.
fn monitor(f: &mut Frame, r: Rect, ui: &Ui) {
    let w = r.width;
    let h = r.height;
    let mut nav = vec![];
    let mut underline = (0, 0);
    let mut x = 0;
    let active = ui.active_anomalies();
    let compact = w < if cfg!(feature = "security") { 98 } else { 88 };
    let split = w < if cfg!(feature = "security") { 80 } else { 60 };
    let narrow = w < 80;
    let labels = if compact {
        [
            "Home",
            "Hist",
            if ui.local { "Proc" } else { "Inc" },
            if narrow { "Anom" } else { "Anomalies" },
            "Logs",
            "Disks",
            "Containers",
            #[cfg(feature = "security")]
            "Security",
        ]
    } else {
        [
            "Overview",
            "History",
            if ui.local { "Processes" } else { "Incidents" },
            "Anomalies",
            "Logs",
            "Disks",
            "Containers",
            #[cfg(feature = "security")]
            "Security",
        ]
    };
    for (i, label) in labels.iter().enumerate() {
        if split && i == 4 {
            row(f, r, 0, std::mem::take(&mut nav));
            x = 0;
        }
        let anomaly = i == 3 && active > 0;
        let alert = anomaly || (i == 5 && urgent_disk(ui).is_some());
        let text = if anomaly && narrow {
            format!("4 Anom({active})")
        } else if anomaly {
            format!("4 Anomalies ({active})")
        } else {
            format!("{} {label}", i + 1)
        };
        let width = text.len() as u16;
        if i == ui.page {
            underline = (x, width);
            nav.push(accent(
                text,
                if alert {
                    PINK
                } else if ui.chatting {
                    INK
                } else {
                    PEACH
                },
            ));
        } else if alert {
            nav.push(accent(text, PINK));
        } else {
            nav.push(Span::raw(text));
        }
        let gap = if compact { " " } else { "  " };
        nav.push(Span::raw(gap));
        x += width + gap.len() as u16;
    }
    let bar = u16::from(split);
    row(f, r, bar, nav);
    let caption = match ui.page {
        0 if w < 70 => format!("{}/{}", ui.data.samples.len().min(ui.window), ui.window),
        0 => format!(
            "{} / {} samples",
            ui.data.samples.len().min(ui.window),
            ui.window
        ),
        1 => format!("{} samples", ui.data.samples.len()),
        2 if ui.local => "CPU ↓".into(),
        2 => format!("{} active", ui.data.active),
        3 | 5..=7 => String::new(),
        _ if ui.logs.count() == 1 => "1 file".into(),
        _ => format!("{} files", ui.logs.count()),
    };
    if w >= x + caption.len() as u16 || (split && w >= 60) {
        right(f, r, bar, caption, GOLD);
    }
    for y in [bar + 1, h - 2] {
        line(f, r, y, "─".repeat(w as usize), EDGE);
    }
    if !ui.chatting {
        let (offset, width) = underline;
        let y = if split && ui.page < 4 { 0 } else { bar };
        let tab = Rect::new(r.x + offset, r.y + y, width, 2);
        if split && ui.page < 4 {
            f.buffer_mut()
                .set_style(Rect::new(tab.x, tab.y, width, 1), Style::new().underlined());
        } else {
            line(f, tab, 1, "▀".repeat(width as usize), PEACH);
        }
    }
    let start = if split || h >= 16 { 3 } else { 2 };
    let body = Rect::new(r.x, r.y + start, w, h - start - 2);
    if ui.help {
        for (i, s) in [
            "SHORTCUTS",
            if cfg!(feature = "security") {
                "1–8 tabs · 7 containers · 8 security"
            } else {
                "1–7 tabs · 5 logs · 6 disks · 7 containers"
            },
            "F2 focus · F3 expand · F4 hide",
            "w           Show 15, 60 or 120 samples",
            "← → host · [ ] filter log source",
            "↑ ↓ scroll · Ctrl+← → resize panel",
            "/ menu · Esc monitor · /clear reset chat",
            "Esc         Close help",
            "q           Quit",
        ]
        .iter()
        .enumerate()
        {
            line(f, body, i as u16, *s, if i == 0 { GOLD } else { INK });
        }
    } else if ui.page == 4 {
        logs(f, body, ui);
    } else if ui.error {
        line(f, body, 1, "Can't read SQLite. Retrying…", PINK);
        line(f, body, 3, "Check the database path and permissions.", INK);
        line(f, body, 4, "Try monrusy tui --local", INK);
    } else {
        match ui.page {
            0 => summary(f, body, ui),
            1 => history(f, body, ui),
            3 => anomalies(f, body, ui),
            5 => disks(f, body, ui),
            6 => containers::draw(f, body, ui),
            #[cfg(feature = "security")]
            7 => security::draw(f, body, ui),
            _ if ui.local => processes(f, body, ui),
            _ => incidents(f, body, ui),
        }
    }
    let mut keys = vec![];
    let mut hint = |k: &str, s: &str| {
        keys.push(accent(k, PEACH));
        keys.push(Span::raw(format!(" {s}  ")));
    };
    if ui.help {
        hint("Esc", "back");
    } else {
        if w >= 62 {
            hint("Tab", "switch");
        }
        if ui.page == 4 {
            hint("[]", "file");
            hint("↔↕", "scroll");
        } else if ui.page == 0 {
            hint("w", "range");
        } else if matches!(ui.page, 6 | 7) {
            hint("↑↓", "select");
            if w >= 80 {
                hint("Home/End", "jump");
            }
        } else if matches!(ui.page, 1 | 3 | 5) || !ui.local {
            hint("↑↓", "scroll");
        }
        if ui.page != 4 && ui.data.hosts.len() > 1 {
            hint("←→", "server");
        }
        hint("?", "help");
        hint("q", "quit");
    }
    row(f, r, h - 1, keys);
}

/// Hitung rata-rata dan puncak hanya dari pembacaan yang tersedia.
fn stats(values: &[Option<f64>]) -> Option<(f64, f64)> {
    let mut count = 0;
    let mut total = 0.;
    let mut peak = 0_f64;
    for &v in values.iter().flatten() {
        count += 1;
        total += v;
        peak = peak.max(v);
    }
    (count > 0).then(|| (total / count as f64, peak))
}

/// Pertahankan lonjakan saat beberapa sampel berbagi satu kolom grafik.
fn plot(f: &mut Frame, r: Rect, values: &[Option<f64>], max: f64, color: Color) {
    let width = values.len().min(r.width as usize);
    let points: Vec<_> = (0..width)
        .map(|i| {
            let chunk = &values[i * values.len() / width..(i + 1) * values.len() / width];
            stats(chunk).map_or(0, |(_, peak)| {
                ((peak / max.max(1.) * 1000.).ceil() as u64).max(1)
            })
        })
        .collect();
    line(f, r, r.height - 1, "·".repeat(r.width as usize), EDGE);
    f.render_widget(
        Sparkline::default().data(&points).max(1000).fg(color),
        Rect::new(r.right() - width as u16, r.y, width as u16, r.height),
    );
}

/// Gunakan tanda pisah saat agen tidak mengirim persentase.
pub(crate) fn percent(value: Option<f64>) -> String {
    value.map_or_else(|| "—".into(), |v| format!("{v:.1}%"))
}

/// Bagi lebar indikator menjadi blok terisi dan sisa kapasitas.
fn pixel_meter(value: f64, width: u16, color: Color) -> [Span<'static>; 2] {
    let used = (value.clamp(0., 100.) * f64::from(width) / 100.).round() as usize;
    [
        Span::styled("█".repeat(used), Style::new().fg(color)),
        Span::styled("░".repeat(width as usize - used), Style::new().fg(EDGE)),
    ]
}

/// Bandingkan beban saat ini dengan riwayat mesin terpilih.
fn summary(f: &mut Frame, r: Rect, ui: &Ui) {
    let all = &ui.data.samples;
    let samples = &all[all.len().saturating_sub(ui.window)..];
    let Some(last) = samples.last() else {
        line(f, r, 1, "Waiting for the first sample…", INK);
        if !ui.local {
            incident_preview(f, r, 4, ui);
        }
        return;
    };
    let wide = r.width >= 75 && r.height >= 10;
    let graph = if r.height >= 18 { 4 } else { 2 };
    let network_y = if wide { graph + 3 } else { 5 };
    for (i, (name, color)) in [("CPU", PEACH), ("RAM", GOLD), ("DISK", Color::Indexed(115))]
        .into_iter()
        .enumerate()
    {
        let vals: Vec<_> = samples
            .iter()
            .map(|s| match i {
                0 => Some(s.metrics.cpu),
                1 => Some(s.metrics.ram),
                _ => s.metrics.disk,
            })
            .collect();
        let current = percent(*vals.last().unwrap());
        let (avg, peak) = stats(&vals).map_or(("—".into(), "—".into()), |(a, p)| {
            (percent(Some(a)), percent(Some(p)))
        });
        if wide {
            let step = (r.width + 3) / 3;
            let col = Rect::new(r.x + i as u16 * step, r.y, step - 3, graph + 2);
            row(f, col, 0, vec![accent(name, color)]);
            right(f, col, 0, current, INK);
            // Tampilkan indikator kapasitas sampai tren memiliki cukup titik.
            if vals.len() < 8 {
                if let Some(v) = vals.last().copied().flatten() {
                    row(
                        f,
                        col,
                        graph / 2 + 1,
                        pixel_meter(v, col.width, color).to_vec(),
                    );
                } else {
                    line(f, col, graph / 2 + 1, "No data yet", EDGE);
                }
            } else {
                plot(
                    f,
                    Rect::new(col.x, col.y + 1, col.width, graph),
                    &vals,
                    100.,
                    color,
                );
            }
            line(f, col, graph + 1, format!("Avg {avg}"), INK);
            right(f, col, graph + 1, format!("Max {peak}"), INK);
        } else {
            let gauge = r.width - 32;
            if i == 0 {
                line(f, r, 0, "USAGE", EDGE);
                right(
                    f,
                    r,
                    0,
                    format!("{:>7}{:>11}{:>9}", "NOW", "AVG", "PEAK"),
                    EDGE,
                );
            }
            let y = i as u16 + 1;
            let value = vals.last().copied().flatten().unwrap_or_default();
            let [used, free] = pixel_meter(value, gauge, color);
            row(
                f,
                r,
                y,
                vec![
                    accent(format!("{name:<5}"), color),
                    used,
                    free,
                    accent(format!("{current:>7}"), color),
                    Span::raw(format!("{avg:>11}{peak:>9}")),
                ],
            );
        }
    }
    let traffic: Vec<_> = samples
        .iter()
        .map(|s| Some(s.metrics.bytes_sec as f64))
        .collect();
    let (avg, peak) = stats(&traffic).unwrap();
    row(
        f,
        r,
        network_y,
        vec![
            accent("TRAFFIC  ", CYAN),
            Span::raw(rate(last.metrics.bytes_sec)),
        ],
    );
    if wide {
        right(
            f,
            r,
            network_y,
            format!("Avg {}   Peak {}", rate(avg as u64), rate(peak as u64)),
            INK,
        );
    } else {
        right(f, r, network_y, format!("Peak {}", rate(peak as u64)), INK);
    }
    let height = (r.height.saturating_sub(network_y + 4) / 2).clamp(1, 6);
    plot(
        f,
        Rect::new(r.x, r.y + network_y + 1, r.width, height),
        &traffic,
        peak,
        CYAN,
    );
    let y = (network_y + height + 2).min(r.height - 2);
    // Pada layar kecil, peringatan tetap terlihat di tab Anomalies.
    if let Some(p) = urgent_disk(ui) {
        let eta = p.remaining(false);
        if network_y + height + 1 < y {
            line(
                f,
                r,
                network_y + height + 1,
                format!("▲ Disk full in ~{eta} · press 6 for Disks"),
                PINK,
            );
        } else {
            line(f, r, 0, format!("▲ Full ~{eta} [6]"), PINK);
        }
    } else if network_y + height + 1 < y && ui.active_anomalies() > 0 {
        line(
            f,
            r,
            network_y + height + 1,
            "▲ Unusual activity · press 4 for Anomalies",
            PINK,
        );
    }
    if ui.local {
        let area = Rect::new(r.x, r.y + y, r.width, r.height - y);
        processes(f, area, ui);
    } else {
        incident_preview(f, r, y, ui);
    }
}

/// Tampilkan insiden aktif sebelum insiden yang sudah pulih.
fn incident_preview(f: &mut Frame, r: Rect, y: u16, ui: &Ui) {
    let n = ui.data.active;
    row(
        f,
        r,
        y,
        vec![
            accent("INCIDENTS   ", GOLD),
            accent(
                if n > 0 {
                    format!("{n} active")
                } else {
                    "No active incidents".into()
                },
                if n > 0 { PINK } else { SAGE },
            ),
        ],
    );
    for (i, v) in ui
        .data
        .incidents
        .iter()
        .take(r.height.saturating_sub(y + 1) as usize)
        .enumerate()
    {
        let (state, at, color) = if let Some(t) = v.closed {
            ("Resolved", t, INK)
        } else {
            ("Active", v.opened, PINK)
        };
        row(
            f,
            r,
            y + 1 + i as u16,
            vec![
                accent(format!("{state:<10}"), color),
                Span::raw(format!(
                    "#{:<6} {:<12} {} ago",
                    v.id,
                    v.kind,
                    age(now() - at)
                )),
            ],
        );
    }
}

/// Urutkan sampel dari yang terbaru lalu terapkan posisi gulir.
fn history(f: &mut Frame, r: Rect, ui: &Ui) {
    let gap = if r.width >= 65 { "      " } else { " " };
    line(
        f,
        r,
        0,
        format!(
            "{:<9}{gap}{:>6}{gap}{:>6}{gap}{:>6}{gap}TRAFFIC",
            "AGE", "CPU", "RAM", "DISK"
        ),
        GOLD,
    );
    if ui.data.samples.is_empty() {
        line(f, r, 2, "Waiting for the first sample…", INK);
    }
    for (i, s) in ui
        .data
        .samples
        .iter()
        .rev()
        .skip(ui.offset)
        .take(r.height as usize - 1)
        .enumerate()
    {
        let m = &s.metrics;
        row(
            f,
            r,
            i as u16 + 1,
            vec![
                Span::raw(format!("{:<9}{gap}", age(now() - s.at))),
                Span::styled(
                    format!("{:>6}{gap}", percent(Some(m.cpu))),
                    Style::new().fg(PEACH),
                ),
                Span::styled(
                    format!("{:>6}{gap}", percent(Some(m.ram))),
                    Style::new().fg(GOLD),
                ),
                Span::raw(format!("{:>6}{gap}{}", percent(m.disk), rate(m.bytes_sec))),
            ],
        );
    }
}

/// Tampilkan status dan usia insiden mesin terpilih.
fn incidents(f: &mut Frame, r: Rect, ui: &Ui) {
    let wide = r.width >= 65;
    line(
        f,
        r,
        0,
        if wide {
            "INCIDENT    STATUS     TYPE        OPENED            DURATION"
        } else {
            "ID      STATUS    TYPE       OPENED"
        },
        GOLD,
    );
    if ui.data.incidents.is_empty() {
        line(f, r, 2, "No incidents recorded.", SAGE);
    }
    for (i, v) in ui
        .data
        .incidents
        .iter()
        .skip(ui.offset)
        .take(r.height as usize - 1)
        .enumerate()
    {
        let (state, c) = if v.closed.is_some() {
            ("Resolved", INK)
        } else {
            ("Active", PINK)
        };
        line(
            f,
            r,
            i as u16 + 1,
            if wide {
                format!(
                    "#{:<10} {:<10} {:<11} {:<17} {}",
                    v.id,
                    state,
                    v.kind,
                    format!("{} ago", age(now() - v.opened)),
                    age(v.closed.unwrap_or_else(now) - v.opened)
                )
            } else {
                format!(
                    "#{:<6} {:<9} {:<10} {} ago",
                    v.id,
                    state,
                    v.kind,
                    age(now() - v.opened)
                )
            },
            c,
        );
    }
}

/// Tampilkan PID, CPU, memori, dan nama proses lokal.
fn processes(f: &mut Frame, r: Rect, ui: &Ui) {
    let gap = if r.width >= 65 { "      " } else { "  " };
    line(
        f,
        r,
        0,
        format!(
            "{:>7}{gap}{:>6}{gap}{:>9}{gap}PROCESS",
            "PID", "CPU ↓", "RAM"
        ),
        GOLD,
    );
    if ui.processes.is_empty() {
        line(f, r, 1, "Loading processes…", INK)
    }
    for (i, p) in ui
        .processes
        .iter()
        .take(r.height.saturating_sub(1) as usize)
        .enumerate()
    {
        line(
            f,
            r,
            i as u16 + 1,
            format!(
                "{:>7}{gap}{:>5.1}%{gap}{:>5} MiB{gap}{}",
                p.pid, p.cpu, p.mib, p.name
            ),
            INK,
        );
    }
}
