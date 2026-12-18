//! Status laporan keamanan dan detail perbaikan dari sumber lokal.
use super::*;
use monrusy_server::security::Severity;

pub(super) fn draw(f: &mut Frame, r: Rect, ui: &Ui) {
    let Some(view) = &ui.security else {
        line(f, r, 0, "Security disabled", GOLD);
        line(f, r, 2, "Configure [security] and local reports.", INK);
        return;
    };
    let state = view.status();
    row(
        f,
        r,
        0,
        vec![
            accent("SECURITY  ", GOLD),
            accent(state, if state == "Updated" { SAGE } else { PINK }),
        ],
    );
    if view.checked > 0 {
        right(f, r, 0, format!("{} ago", age(now() - view.checked)), EDGE)
    }
    let count = |level| view.items.iter().filter(|i| i.severity == level).count();
    row(
        f,
        r,
        1,
        vec![
            accent(format!("{} critical  ", count(Severity::Critical)), PINK),
            accent(format!("{} high  ", count(Severity::High)), GOLD),
            accent(
                format!("{} KEV  ", view.items.iter().filter(|i| i.kev).count()),
                CYAN,
            ),
            Span::raw(format!("{} total", view.items.len())),
        ],
    );
    if view.items.is_empty() {
        line(
            f,
            r,
            3,
            match state {
                "Updated" => "No findings in the supplied reports.",
                "Waiting" => "Waiting for the first security report.",
                _ => "Check report age, format and permissions.",
            },
            INK,
        );
        return;
    }
    let pos = ui.offset.min(view.items.len() - 1);
    let visible = r.height.saturating_sub(6).max(1) as usize;
    let first = pos
        .saturating_sub(visible / 2)
        .min(view.items.len().saturating_sub(visible));
    for (idx, item) in view.items.iter().enumerate().skip(first).take(visible) {
        let color = match item.severity {
            Severity::Critical => PINK,
            Severity::High => GOLD,
            _ => INK,
        };
        row(
            f,
            r,
            2 + (idx - first) as u16,
            vec![
                accent(if pos == idx { "› " } else { "  " }, PEACH),
                accent(format!("{:9}", format!("{:?}", item.severity)), color),
                accent(if item.kev { "KEV " } else { "    " }, CYAN),
                Span::raw(format!("{:19.18} {}", item.id, item.package)),
            ],
        );
    }
    let item = &view.items[pos];
    let y = r.height - 4;
    line(f, r, y, "─".repeat(r.width as usize), EDGE);
    row(
        f,
        r,
        y + 1,
        vec![
            accent(&item.id, PEACH),
            Span::raw(format!("  {}", item.source)),
        ],
    );
    line(
        f,
        r,
        y + 2,
        format!("{}  {}", item.package, item.installed),
        INK,
    );
    line(
        f,
        r,
        y + 3,
        if item.fixed.is_empty() {
            "Fix not listed".into()
        } else {
            format!("Fix  {}", item.fixed)
        },
        SAGE,
    );
    right(f, r, y, format!(" {}/{}", pos + 1, view.items.len()), EDGE);
}
