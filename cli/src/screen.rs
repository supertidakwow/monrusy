use crate::tui::Ui;
use monrusy_common::now;
use ratatui::{
    Frame,
    prelude::*,
    widgets::{Paragraph, Sparkline},
};

// Use terminal defaults.
const INK: Color = Color::Reset;
const EDGE: Color = Color::Indexed(244);
const GOLD: Color = Color::Yellow;
const PEACH: Color = Color::Indexed(208);
const SAGE: Color = Color::Green;
const PINK: Color = Color::Red;

fn age(s: i64) -> String {
    match s.max(0) {
        s @ 0..60 => format!("{s} dtk"),
        s @ 60..3600 => format!("{} mnt", s / 60),
        s @ 3600..86400 => format!("{}j {}m", s / 3600, s % 3600 / 60),
        s => format!("{} hari {}j", s / 86400, s % 86400 / 3600),
    }
}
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
fn line(f: &mut Frame, r: Rect, y: u16, text: impl Into<String>, color: Color) {
    if y < r.height {
        f.render_widget(
            Paragraph::new(text.into()).fg(color),
            Rect::new(r.x, r.y + y, r.width, 1),
        );
    }
}
pub const LOGO: [&str; 5] = [
    "#   #   ###   #   #  ####   #   #   ####  #   #",
    "## ##  #   #  ##  #  #   #  #   #  #       # # ",
    "# # #  #   #  # # #  ####   #   #   ###     #  ",
    "#   #  #   #  #  ##  #  #   #   #      #    #  ",
    "#   #   ###   #   #  #   #   ###   ####     #  ",
];
pub const GRADIENT: [u8; 5] = [215, 214, 209, 208, 202];

fn header(f: &mut Frame, r: Rect, ui: &Ui) {
    let data = &ui.data;
    let full = r.width >= 76 && r.height >= 6;
    let info = if full {
        for (y, (row, shade)) in LOGO.iter().zip(GRADIENT).enumerate() {
            line(f, r, y as u16, *row, Color::Indexed(shade));
        }
        Rect::new(r.x + 50, r.y, r.width - 50, 5)
    } else {
        r
    };
    let tag = if data.hosts.len() > 1 {
        let index = data
            .hosts
            .iter()
            .position(|id| id == &data.selected)
            .unwrap_or(0)
            + 1;
        format!("{}  {index}/{}", ui.mode, data.hosts.len())
    } else {
        ui.mode.to_string()
    };
    let title = if full {
        format!("MONRUSY  v{}", env!("CARGO_PKG_VERSION"))
    } else {
        format!("MONRUSY  /  {tag}")
    };
    line(f, info, 0, title, INK);
    let y = if full {
        line(f, info, 1, tag, GOLD);
        2
    } else {
        1
    };
    let name = match data.selected.as_str() {
        "" => "Server",
        "lokal" if ui.local => "Mesin ini",
        id => id,
    };
    let latest = data.samples.last();
    let (state, color) = if ui.error {
        ("SQLite gagal dibaca", PINK)
    } else if latest.is_none() {
        ("Menunggu", GOLD)
    } else if data.online {
        ("Online", SAGE)
    } else {
        ("Data lama", PINK)
    };
    let identity = Line::from(vec![
        Span::styled(format!("{state}  "), Style::new().fg(color).bold()),
        Span::raw(name),
    ]);
    f.render_widget(identity, Rect::new(info.x, info.y + y, info.width, 1));
    if let Some(s) = latest {
        line(
            f,
            info,
            y + 1,
            format!("{} · Aktif {}", s.metrics.os, age(s.metrics.uptime as i64)),
            INK,
        );
        let elapsed = now() - s.at;
        line(
            f,
            info,
            y + 2,
            if elapsed <= 1 {
                "Baru diperbarui".into()
            } else {
                format!("Data {} lalu", age(elapsed))
            },
            INK,
        );
    } else {
        line(
            f,
            info,
            y + 1,
            if ui.local {
                "Membaca metrik…"
            } else {
                "Belum ada data"
            },
            INK,
        );
    }
}
pub fn draw(f: &mut Frame, ui: &Ui) {
    let a = f.area();
    if a.width < 48 || a.height < 18 {
        line(f, a, 0, "MONRUSY  /  minimal 48 × 18", GOLD);
        line(f, a, 1, "Perbesar terminal · q keluar", INK);
        return;
    }
    let w = (a.width - 4).min(110);
    let h = a.height.min(34);
    let r = Rect::new((a.width - w) / 2, (a.height - h) / 2, w, h);
    let wide = w >= 68;
    let data = &ui.data;
    let top = if h >= 23 { 6 } else { 4 };
    header(f, Rect::new(r.x, r.y, w, top), ui);
    let labels = [
        "Ringkas",
        "Riwayat",
        if ui.local { "Proses" } else { "Insiden" },
    ];
    let mut nav = vec![];
    for (i, label) in labels.iter().enumerate() {
        let style = if i == ui.page {
            Style::new().fg(PEACH).bold().underlined()
        } else {
            Style::new()
        };
        if i > 0 {
            nav.push(Span::raw(if wide { "     " } else { "  " }));
        }
        nav.push(Span::styled(format!("[{}] {label}", i + 1), style));
    }
    f.render_widget(Line::from(nav), Rect::new(r.x, r.y + top, w, 1));
    let start = r.y + top + 2;
    let body = Rect::new(r.x, start, w, r.bottom() - start - 2);
    if ui.help {
        for (i, text) in [
            "PINTASAN",
            "1  2  3     Buka tab",
            "Tab         Tab berikutnya",
            "←  →        Pilih server",
            "↑  ↓        Gulir daftar",
            "Home        Lihat data terbaru",
            "q           Keluar",
            "Shift+Tab   Tab sebelumnya",
        ]
        .iter()
        .enumerate()
        {
            line(f, body, i as u16, *text, if i == 0 { GOLD } else { INK });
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
    let mut hint = |key: &'static str, action: &'static str| {
        keys.push(Span::styled(key, Style::new().fg(PEACH).bold()));
        keys.push(Span::raw(format!(" {action}   ")));
    };
    if ui.help {
        hint("Esc", "kembali")
    } else {
        hint("Tab", "ganti tab");
        if wide && data.hosts.len() > 1 {
            hint("← →", "server")
        }
        if wide && (ui.page == 1 || ui.page == 2 && !ui.local) {
            hint("↑ ↓", "gulir")
        }
        hint("?", "bantuan");
        hint("q", "keluar");
    }
    f.render_widget(Line::from(keys), Rect::new(r.x, r.bottom() - 1, w, 1));
}

fn summary(f: &mut Frame, r: Rect, ui: &Ui) {
    let data = &ui.data;
    let Some(latest) = data.samples.last() else {
        line(f, r, 1, "Menunggu sampel pertama…", INK);
        return;
    };
    let m = &latest.metrics;
    let gap = if r.height >= 13 { 2 } else { 1 };
    let chart = r.width >= 68;
    let sw = if chart { r.width / 3 } else { 0 };
    let bw = r.width - sw - 19;
    line(f, r, 0, "SUMBER DAYA", GOLD);
    if chart {
        line(
            f,
            Rect::new(r.right() - sw, r.y, sw, 1),
            0,
            format!("TREN · {} SAMPEL", data.samples.len().min(sw as usize)),
            INK,
        );
    }
    for (idx, (name, value, color)) in [
        ("CPU", Some(m.cpu), PEACH),
        ("RAM", Some(m.ram), GOLD),
        ("DISK", m.disk, SAGE),
    ]
    .into_iter()
    .enumerate()
    {
        let y = (idx as u16 + 1) * gap;
        line(f, r, y, name, INK);
        let n = (value.unwrap_or_default().clamp(0., 100.) * bw as f64 / 100.).round() as u16;
        let label = value
            .map(|v| format!("{v:5.1}%"))
            .unwrap_or("    — ".into());
        let bar = Line::from(vec![
            Span::styled("#".repeat(n as usize), Style::new().fg(color)),
            Span::styled(".".repeat((bw - n) as usize), Style::new().fg(EDGE)),
            Span::styled(format!("  {label}"), Style::new().bold()),
        ]);
        f.render_widget(bar, Rect::new(r.x + 6, r.y + y, bw + 8, 1));
        if chart {
            let vals: Vec<_> = data
                .samples
                .iter()
                .rev()
                .take(sw as usize)
                .rev()
                .map(|s| match idx {
                    0 => s.metrics.cpu,
                    1 => s.metrics.ram,
                    _ => s.metrics.disk.unwrap_or(0.),
                } as u64)
                .collect();
            f.render_widget(
                Sparkline::default()
                    .data(&vals)
                    .max(100)
                    .style(Style::new().fg(color)),
                Rect::new(r.right() - vals.len() as u16, r.y + y, vals.len() as u16, 1),
            );
        }
    }
    let y = gap * 4;
    line(f, r, y, format!("TRAFIK   {}", rate(m.bytes_sec)), INK);
    let n = r.height - y - 4;
    let vals: Vec<_> = data
        .samples
        .iter()
        .rev()
        .take(r.width as usize)
        .rev()
        .map(|s| s.metrics.bytes_sec)
        .collect();
    f.render_widget(
        Sparkline::default()
            .data(&vals)
            .style(Style::new().fg(PEACH)),
        Rect::new(
            r.right() - vals.len() as u16,
            r.y + y + 1,
            vals.len() as u16,
            n,
        ),
    );
    line(f, r, r.height - 2, "─".repeat(r.width as usize), EDGE);
    let note = if ui.local {
        "Riwayat lokal hanya tersimpan selama sesi.".into()
    } else if data.active > 0 {
        format!("{} insiden aktif · Tekan 3 untuk detail", data.active)
    } else {
        "Tidak ada insiden aktif".into()
    };
    line(
        f,
        r,
        r.height - 1,
        note,
        if data.active > 0 { PINK } else { INK },
    );
}
fn history(f: &mut Frame, r: Rect, ui: &Ui) {
    line(f, r, 0, "USIA       CPU      RAM     DISK     TRAFIK", GOLD);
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
        let disk = m.disk.map(|d| format!("{d:.0}%")).unwrap_or("—".into());
        line(
            f,
            r,
            i as u16 + 1,
            format!(
                "{:<9} {:>4.0}%   {:>4.0}%    {disk:>5}    {}",
                age(now() - s.at),
                m.cpu,
                m.ram,
                rate(m.bytes_sec)
            ),
            INK,
        );
    }
}
fn incidents(f: &mut Frame, r: Rect, ui: &Ui) {
    line(f, r, 0, "INSIDEN     STATUS     JENIS       DIBUKA", GOLD);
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
            format!(
                "#{:<10} {:<10} {:<11} {} lalu",
                v.id,
                state,
                v.kind,
                age(now() - v.opened)
            ),
            c,
        );
    }
}

fn processes(f: &mut Frame, r: Rect, ui: &Ui) {
    line(f, r, 0, "    PID     CPU      RAM     PROSES", GOLD);
    if ui.processes.is_empty() {
        line(f, r, 2, "Membaca proses…", INK)
    }
    for (i, p) in ui.processes.iter().enumerate() {
        line(
            f,
            r,
            i as u16 + 1,
            format!(
                "{:>7}  {:>5.1}%  {:>5} MiB   {}",
                p.pid, p.cpu, p.mib, p.name
            ),
            INK,
        );
    }
}
