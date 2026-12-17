//! Komponen tampilan Ratatui dengan latar bawaan terminal.

use crate::tui::Ui;
use monrusy_common::now;
use ratatui::{
    Frame,
    prelude::*,
    widgets::{Paragraph, Sparkline},
};

const INK: Color = Color::Reset;
const EDGE: Color = Color::Indexed(244);
const GOLD: Color = Color::Indexed(222);
const PEACH: Color = Color::Indexed(208);
const SAGE: Color = Color::Indexed(114);
const PINK: Color = Color::Indexed(203);

/// Ringkas durasi ke satuan yang sesuai dan abaikan selisih waktu negatif.
fn age(s: i64) -> String {
    match s.max(0) {
        s @ 0..60 => format!("{s} dtk"),
        s @ 60..3600 => format!("{} mnt", s / 60),
        s @ 3600..86400 => format!("{}j {}m", s / 3600, s % 3600 / 60),
        s => format!("{} hari {}j", s / 86400, s % 86400 / 3600),
    }
}

/// Ubah byte per detik ke satuan biner yang mudah dibaca.
fn rate(v: u64) -> String {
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
        ("SQLite gagal", PINK)
    } else if d.samples.is_empty() {
        ("Menunggu", GOLD)
    } else if d.online {
        ("Online", SAGE)
    } else {
        ("Data lama", PINK)
    };
    let pos = d.hosts.iter().position(|s| s == &d.selected).unwrap_or(0) + 1;
    let index = if d.hosts.len() > 1 {
        format!("  {pos}/{}", d.hosts.len())
    } else {
        String::new()
    };
    row(
        f,
        info,
        0,
        vec![
            accent(
                if wide {
                    concat!("v", env!("CARGO_PKG_VERSION"))
                } else {
                    "MONRUSY"
                },
                PEACH,
            ),
            Span::raw(format!("  /  {}{index}", ui.mode)),
        ],
    );
    row(
        f,
        info,
        1,
        vec![
            accent(format!("● {state}  "), color),
            accent(&d.selected, INK),
        ],
    );
    if let Some(s) = d.samples.last() {
        line(
            f,
            info,
            2,
            format!(
                "{} · aktif {} · {}",
                s.metrics.os,
                age(s.metrics.uptime as i64),
                if now() - s.at <= 1 {
                    "baru saja".to_owned()
                } else {
                    format!("{} lalu", age(now() - s.at))
                }
            ),
            INK,
        );
    }
}

/// Sesuaikan navigasi dan pintasan dengan sumber data dan tab aktif.
pub fn draw(f: &mut Frame, ui: &Ui) {
    let a = f.area();
    if a.width < 48 || a.height < 18 {
        line(f, a, 0, "MONRUSY  /  minimal 48 × 18", GOLD);
        line(f, a, 1, "Perbesar terminal · q keluar", INK);
        return;
    }
    let w = (a.width - 4).min(176);
    let h = (a.height - if a.height >= 24 { 2 } else { 0 }).min(36);
    let r = Rect::new((a.width - w) / 2, (a.height - h) / 2, w, h);
    header(f, r, ui);
    let split = w >= 76 && !ui.solo && !ui.help;
    let left = if split { (w * 45 / 100).max(44) } else { w };
    let mut commands = vec![];
    for (key, text) in [
        ("F2", if w < 76 { "panel" } else { "fokus" }),
        ("F3", if ui.solo { "bagi" } else { "perbesar" }),
        ("F4", "sembunyikan"),
        (
            if ui.chatting { "Esc" } else { "/" },
            if ui.chatting { "monitor" } else { "chat" },
        ),
    ] {
        if w < 76 && (key == "F3" || key == "F4") {
            continue;
        }
        commands.push(accent(key, PEACH));
        commands.push(Span::raw(format!(" {text}   ")));
    }
    let toolbar = if h >= 25 { 4 } else { 3 };
    row(f, r, toolbar, commands);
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

/// Susun percakapan dari bawah agar jawaban terbaru langsung terbaca.
fn conversation(f: &mut Frame, r: Rect, ui: &Ui) {
    let chat = &ui.chat;
    let color = if ui.chatting { PEACH } else { GOLD };
    row(f, r, 0, vec![accent("✦ Chat AI", color)]);
    right(
        f,
        r,
        0,
        if chat.pending.is_some() {
            "Menjawab…"
        } else if chat.client.is_some() {
            "Siap"
        } else {
            "Nonaktif"
        }
        .into(),
        if chat.client.is_some() { SAGE } else { GOLD },
    );
    line(
        f,
        r,
        1,
        "─".repeat(r.width as usize),
        if ui.chatting { color } else { EDGE },
    );
    let area = Rect::new(r.x, r.y + 2, r.width, r.height - 5);
    let mut lines = vec![];
    if let Some(client) = &chat.client {
        lines.push(Line::from(accent(client.label(), GOLD)));
    }
    if chat.history.is_empty() && chat.pending.is_none() {
        lines.push(Line::from(accent("Tanya tentang server ini", INK)));
        lines.push(Line::raw(
            "Pesan dan metrik terbaru dikirim saat kamu menekan Enter.",
        ));
        lines.push(Line::raw(""));
        lines.push(Line::from(vec![
            accent("› ", PEACH),
            Span::raw("Apa yang perlu dicek dulu?"),
        ]));
        if area.height >= 11 {
            lines.push(Line::from(vec![
                accent("› ", PEACH),
                Span::raw("Apakah RAM hampir penuh?"),
            ]));
        }
        lines.push(Line::raw(""));
    }
    for (question, answer) in &chat.history {
        lines.push(Line::from(accent("Kamu", GOLD)));
        lines.push(Line::raw(question.as_str()));
        lines.push(Line::from(accent("Monrusy", SAGE)));
        lines.extend(answer.lines().map(Line::raw));
        lines.push(Line::raw(""));
    }
    if let Some((question, _)) = &chat.pending {
        lines.push(Line::from(accent("Kamu", GOLD)));
        lines.push(Line::raw(question.as_str()));
    }
    if !chat.notice.is_empty() {
        lines.push(Line::from(Span::styled(
            &chat.notice,
            Style::new().fg(GOLD),
        )));
    }
    let text = Paragraph::new(lines).wrap(ratatui::widgets::Wrap { trim: true });
    let offset = text
        .line_count(area.width)
        .saturating_sub(area.height as usize);
    f.render_widget(
        text.scroll(((offset as u16).saturating_sub(chat.scroll), 0)),
        area,
    );
    line(
        f,
        r,
        r.height - 3,
        "─".repeat(r.width as usize),
        if ui.chatting { color } else { EDGE },
    );
    let draft = Line::raw(chat.input.as_str());
    let skip = draft.width().saturating_sub(r.width as usize - 4);
    let prompt = if chat.input.is_empty() {
        if ui.chatting {
            "Ketik pertanyaan…"
        } else {
            "Tekan / untuk menulis"
        }
    } else {
        chat.input.as_str()
    };
    row(f, r, r.height - 2, vec![accent("❯ ", PEACH)]);
    let input = Rect::new(r.x + 2, r.bottom() - 2, r.width - 2, 1);
    f.render_widget(
        Paragraph::new(prompt)
            .fg(if chat.input.is_empty() { EDGE } else { INK })
            .scroll((0, skip as u16)),
        input,
    );
    if ui.chatting {
        f.set_cursor_position((input.x + (draft.width() - skip) as u16, input.y));
    }
    line(
        f,
        r,
        r.height - 1,
        if r.width >= 40 {
            "Enter kirim   PgUp/Dn gulir   /clear"
        } else {
            "Enter kirim   PgUp/Dn gulir"
        },
        GOLD,
    );
}

/// Pertahankan tab monitor saat panel diperbesar atau disembunyikan.
fn monitor(f: &mut Frame, r: Rect, ui: &Ui) {
    let w = r.width;
    let h = r.height;
    let mut nav = vec![];
    for (i, label) in [
        "Ringkas",
        "Riwayat",
        if ui.local { "Proses" } else { "Insiden" },
    ]
    .iter()
    .enumerate()
    {
        let text = format!("{} {label}", i + 1);
        if i == ui.page {
            nav.push(accent(text, PEACH).underlined());
        } else {
            nav.push(Span::raw(text));
        }
        nav.push(Span::raw("   "));
    }
    row(f, r, 0, nav);
    if w < 60 && ui.page == 0 {
        right(
            f,
            r,
            0,
            format!("{}/{}", ui.data.samples.len().min(ui.window), ui.window),
            GOLD,
        );
    } else if w >= 60 {
        let caption = match ui.page {
            0 => format!(
                "{} / {} sampel",
                ui.data.samples.len().min(ui.window),
                ui.window
            ),
            1 => format!("{} sampel", ui.data.samples.len()),
            _ if ui.local => "Urut CPU ↓".into(),
            _ => format!("{} aktif", ui.data.active),
        };
        right(
            f,
            r,
            0,
            caption,
            if ui.page == 2 && ui.data.active > 0 {
                PINK
            } else {
                GOLD
            },
        );
    }
    for y in [1, h - 2] {
        line(f, r, y, "─".repeat(w as usize), EDGE);
    }
    let start = if h >= 16 { 3 } else { 2 };
    let body = Rect::new(r.x, r.y + start, w, h - start - 2);
    if ui.help {
        for (i, s) in [
            "PINTASAN",
            "1  2  3     Buka tab",
            "F2 fokus · F3 perbesar · F4 sembunyikan",
            "w           Ringkasan 15, 60, 120 sampel",
            "← →         Pilih server gateway",
            "↑ ↓         Gulir daftar",
            "/ chat · Esc monitor · /clear hapus chat",
            "Esc         Tutup bantuan",
            "q           Keluar",
        ]
        .iter()
        .enumerate()
        {
            line(f, body, i as u16, *s, if i == 0 { GOLD } else { INK });
        }
    } else if ui.error {
        line(f, body, 1, "SQLite belum bisa dibaca. Mencoba lagi…", PINK);
        line(f, body, 3, "Periksa jalur database dan izin baca.", INK);
        line(f, body, 4, "Coba monrusy tui --local", INK);
    } else {
        match ui.page {
            0 => summary(f, body, ui),
            1 => history(f, body, ui),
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
        hint("Esc", "kembali");
    } else {
        if w >= 62 {
            hint("Tab", "pindah");
        }
        if ui.page == 0 {
            hint("w", "rentang");
        } else if ui.page == 1 || !ui.local {
            hint("↑↓", "gulir");
        }
        if ui.data.hosts.len() > 1 {
            hint("←→", "server");
        }
        hint("?", "bantuan");
        hint("q", "keluar");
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
fn percent(value: Option<f64>) -> String {
    value.map_or_else(|| "—".into(), |v| format!("{v:.1}%"))
}

/// Bandingkan beban saat ini dengan riwayat mesin terpilih.
fn summary(f: &mut Frame, r: Rect, ui: &Ui) {
    let all = &ui.data.samples;
    let samples = &all[all.len().saturating_sub(ui.window)..];
    let Some(last) = samples.last() else {
        line(f, r, 1, "Menunggu sampel pertama…", INK);
        if !ui.local {
            incident_preview(f, r, 4, ui);
        }
        return;
    };
    let wide = r.width >= 75 && r.height >= 10;
    let graph = if r.height >= 18 { 4 } else { 2 };
    let network_y = if wide {
        graph + 3
    } else if r.height >= 13 {
        7
    } else {
        4
    };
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
                    let filled = (v.clamp(0., 100.) * f64::from(col.width) / 100.).round() as usize;
                    row(
                        f,
                        col,
                        graph / 2 + 1,
                        vec![
                            Span::styled("━".repeat(filled), Style::new().fg(color)),
                            Span::styled(
                                "┄".repeat(col.width as usize - filled),
                                Style::new().fg(EDGE),
                            ),
                        ],
                    );
                } else {
                    line(f, col, graph / 2 + 1, "Belum ada data", EDGE);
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
            line(f, col, graph + 1, format!("Rata {avg}"), INK);
            right(f, col, graph + 1, format!("Maks {peak}"), INK);
        } else {
            row(
                f,
                r,
                if network_y == 7 {
                    i as u16 * 2
                } else {
                    i as u16
                },
                vec![
                    accent(format!("{name:<5}"), color),
                    Span::raw(format!("{current:>6}   Rata {avg:>6}   Maks {peak:>6}")),
                ],
            );
            if network_y == 7
                && let Some(value) = vals.last().copied().flatten()
            {
                let n = (value.clamp(0., 100.) * f64::from(r.width) / 100.).round() as usize;
                row(
                    f,
                    r,
                    i as u16 * 2 + 1,
                    vec![
                        Span::styled("━".repeat(n), Style::new().fg(color)),
                        Span::styled("┄".repeat(r.width as usize - n), Style::new().fg(EDGE)),
                    ],
                );
            }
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
            accent("TRAFIK  ", PEACH),
            Span::raw(rate(last.metrics.bytes_sec)),
        ],
    );
    if wide {
        right(
            f,
            r,
            network_y,
            format!("Rata {}   Puncak {}", rate(avg as u64), rate(peak as u64)),
            INK,
        );
    } else {
        right(
            f,
            r,
            network_y,
            format!("Puncak {}", rate(peak as u64)),
            INK,
        );
    }
    let height = (r.height.saturating_sub(network_y + 4) / 2).clamp(1, 6);
    plot(
        f,
        Rect::new(r.x, r.y + network_y + 1, r.width, height),
        &traffic,
        peak,
        PEACH,
    );
    let y = network_y + height + 2;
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
            accent("INSIDEN   ", GOLD),
            accent(
                if n > 0 {
                    format!("{n} aktif")
                } else {
                    "Tidak ada insiden aktif".into()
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
            ("Pulih", t, INK)
        } else {
            ("Aktif", v.opened, PINK)
        };
        row(
            f,
            r,
            y + 1 + i as u16,
            vec![
                accent(format!("{state:<8}"), color),
                Span::raw(format!(
                    "#{:<6} {:<12} {} lalu",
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
            "{:<9}{gap}{:>6}{gap}{:>6}{gap}{:>6}{gap}TRAFIK",
            "USIA", "CPU", "RAM", "DISK"
        ),
        GOLD,
    );
    if ui.data.samples.is_empty() {
        line(f, r, 2, "Menunggu sampel pertama…", INK);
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
            "INSIDEN     STATUS     JENIS       DIBUKA            DURASI"
        } else {
            "ID      STATUS  JENIS      DIBUKA"
        },
        GOLD,
    );
    if ui.data.incidents.is_empty() {
        line(f, r, 2, "Tidak ada insiden tercatat.", SAGE);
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
            ("Pulih", INK)
        } else {
            ("Aktif", PINK)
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
                    format!("{} lalu", age(now() - v.opened)),
                    age(v.closed.unwrap_or_else(now) - v.opened)
                )
            } else {
                format!(
                    "#{:<6} {:<7} {:<10} {} lalu",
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
            "{:>7}{gap}{:>6}{gap}{:>9}{gap}PROSES",
            "PID", "CPU ↓", "RAM"
        ),
        GOLD,
    );
    if ui.processes.is_empty() {
        line(f, r, 1, "Membaca proses…", INK)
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
