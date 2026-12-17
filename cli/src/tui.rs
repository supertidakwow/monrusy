use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use monrusy_common::now;
use monrusy_server::{Sample, Snapshot, ViewSource};
use std::time::{Duration, Instant};

pub struct Ui {
    pub processes: Vec<monrusy_agent::ProcessInfo>,
    pub mode: &'static str,
    pub data: Snapshot,
    pub page: usize,
    pub offset: usize,
    pub help: bool,
    pub error: bool,
    pub local: bool,
}
impl Ui {
    pub fn new(mode: &'static str, selected: String, local: bool) -> Self {
        Self {
            processes: vec![],
            mode,
            data: Snapshot {
                hosts: vec![],
                selected,
                online: false,
                samples: vec![],
                incidents: vec![],
                active: 0,
            },
            page: 0,
            offset: 0,
            help: false,
            error: false,
            local,
        }
    }
    fn key(&mut self, k: KeyEvent) -> bool {
        use KeyCode::*;
        if k.kind == KeyEventKind::Release {
            return false;
        }
        if k.code == Char('q')
            || (k.code == Char('c') && k.modifiers.contains(KeyModifiers::CONTROL))
        {
            return true;
        }
        if self.help {
            self.help = false;
            return false;
        }
        let page = self.page;
        match k.code {
            Esc => return true,
            Char('?') => self.help = true,
            Tab => self.page = (page + 1) % 3,
            BackTab => self.page = (page + 2) % 3,
            Char(c @ '1'..='3') => self.page = c as usize - '1' as usize,
            Up | Char('k') => self.offset = self.offset.saturating_sub(1),
            Down | Char('j') => {
                let n = if self.page == 1 {
                    self.data.samples.len()
                } else {
                    self.data.incidents.len()
                };
                self.offset = (self.offset + 1).min(n.saturating_sub(1));
            }
            Home => self.offset = 0,
            _ => {}
        }
        if page != self.page {
            self.offset = 0
        }
        false
    }
}

pub async fn run(source: ViewSource) -> Result<()> {
    let mut terminal = ratatui::try_init()?;
    let result = drive(&mut terminal, source).await;
    ratatui::restore();
    result
}

async fn drive(term: &mut ratatui::DefaultTerminal, source: ViewSource) -> Result<()> {
    let (mut ui, mut live) = match &source {
        ViewSource::Local(id) => (
            Ui::new("LOKAL", id.clone(), true),
            Some(monrusy_agent::collect(id.clone(), 1)),
        ),
        ViewSource::Archive(db) => (
            Ui::new(
                if db.standalone {
                    "STANDALONE"
                } else {
                    "GATEWAY"
                },
                String::new(),
                false,
            ),
            None,
        ),
    };
    let mut refresh = Instant::now();
    let mut top: Option<tokio::task::JoinHandle<Vec<monrusy_agent::ProcessInfo>>> = None;
    let mut dirty = true;
    loop {
        if ui.local && ui.page == 2 && (top.is_none() || Instant::now() >= refresh) {
            if top.as_ref().is_some_and(|task| task.is_finished()) {
                ui.processes = top.take().unwrap().await?;
            }
            top.get_or_insert_with(|| tokio::spawn(monrusy_agent::top_processes()));
        } else if ui.page != 2 {
            top = None;
        }
        if Instant::now() >= refresh {
            if let (Some(rx), ViewSource::Local(_)) = (&mut live, &source) {
                while let Ok(metrics) = rx.try_recv() {
                    let samples = &mut ui.data.samples;
                    if samples.len() == 120 {
                        samples.remove(0);
                    }
                    samples.push(Sample { at: now(), metrics });
                    ui.data.online = true;
                }
            } else if let ViewSource::Archive(db) = &source {
                match db.snapshot(&ui.data.selected).await {
                    Ok(data) => {
                        ui.data = data;
                        ui.error = false;
                    }
                    Err(_) => ui.error = true,
                }
            }
            refresh = Instant::now() + Duration::from_secs(1);
            dirty = true;
        }
        if dirty {
            term.draw(|frame| crate::screen::draw(frame, &ui))?;
            dirty = false;
        }
        if !event::poll(refresh.saturating_duration_since(Instant::now()))? {
            continue;
        }
        dirty = true;
        if let Event::Key(k) = event::read()? {
            if k.kind == KeyEventKind::Release {
                continue;
            }
            if !ui.help
                && matches!(k.code, KeyCode::Left | KeyCode::Right)
                && ui.data.hosts.len() > 1
            {
                let hosts = &ui.data.hosts;
                let pos = hosts
                    .iter()
                    .position(|id| *id == ui.data.selected)
                    .unwrap_or(0);
                let n = hosts.len();
                let target = (pos + if k.code == KeyCode::Left { n - 1 } else { 1 }) % n;
                ui.data.selected = hosts[target].clone();
                ui.data.samples.clear();
                ui.data.incidents.clear();
                ui.data.active = 0;
                ui.offset = 0;
                refresh = Instant::now();
            } else if ui.key(k) {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use monrusy_common::Metrics;
    use ratatui::{Terminal, backend::TestBackend};
    fn populated() -> Ui {
        let mut ui = Ui::new("GATEWAY", "vps-01".into(), false);
        ui.data.online = true;
        for n in 0..120 {
            ui.data.samples.push(Sample {
                at: now() - 119 + n,
                metrics: Metrics {
                    id: "vps-01".into(),
                    os: "linux".into(),
                    cpu: (n * 3 % 80) as f64,
                    ram: 61.3,
                    disk: Some(40.),
                    bytes_sec: (n % 19 * 43210) as u64,
                    uptime: 8500,
                },
            });
        }
        ui
    }
    fn render(ui: &Ui, w: u16, h: u16) -> String {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| crate::screen::draw(f, ui)).unwrap();
        assert!(
            term.backend()
                .buffer()
                .content
                .iter()
                .all(|cell| cell.bg == ratatui::style::Color::Reset)
        );
        term.backend()
            .buffer()
            .content
            .chunks(w as usize)
            .map(|row| row.iter().map(|c| c.symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }
    #[test]
    fn dashboard_sizes() {
        let mut ui = populated();
        let full = render(&ui, 80, 24);

        assert!(full.contains(crate::screen::LOGO[0]));
        assert!(full.contains("MONRUSY") && full.contains("61.3%") && full.contains("vps-01"));
        for (w, h) in [(1, 1), (47, 17), (48, 18), (72, 23), (80, 24), (120, 40)] {
            for i in 0..3 {
                ui.page = i;
                render(&ui, w, h);
            }
        }
    }
    #[test]
    fn keys_and_states() {
        let mut ui = populated();
        let key = |c| KeyEvent::new(c, KeyModifiers::NONE);
        assert!(!ui.key(key(KeyCode::Tab)));
        assert!(render(&ui, 80, 24).contains("USIA"));
        ui.key(key(KeyCode::Down));
        assert_eq!(ui.offset, 1);
        ui.key(key(KeyCode::Char('3')));
        assert_eq!(ui.offset, 0);
        assert!(render(&ui, 80, 24).contains("Tidak ada insiden"));
        ui.key(key(KeyCode::Char('?')));
        assert!(render(&ui, 80, 24).contains("PINTASAN"));
        assert!(!ui.key(key(KeyCode::Esc)));
        ui.error = true;
        assert!(render(&ui, 80, 24).contains("SQLite"));
        assert!(ui.key(key(KeyCode::Char('q'))));
    }
}
