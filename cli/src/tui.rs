//! Siklus TUI untuk data langsung atau arsip SQLite.

use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use monrusy_common::now;
use monrusy_server::{Sample, Snapshot, ViewSource};
use std::time::{Duration, Instant};

/// Status tampilan yang dipertahankan antarframe.
pub struct Ui {
    /// Hasil deteksi dari jendela sampel mesin terpilih.
    pub readings: Vec<monrusy_server::Reading>,
    pub spikes: Vec<(i64, monrusy_server::Reading)>,
    pub logs: crate::logs::Logs,
    pub log_column: u16,
    /// Lebar monitor pilihan pengguna dalam kolom terminal.
    pub divider: Option<u16>,
    /// Fokus keyboard berada di kolom pesan.
    pub chatting: bool,
    /// Tampilkan hanya panel yang sedang aktif.
    pub solo: bool,
    pub chat: crate::chat::Chat,
    /// Jumlah maksimum sampel untuk statistik dan grafik.
    pub window: usize,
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
    /// Mulai di tab ringkasan dengan data kosong.
    pub fn new(mode: &'static str, selected: String, local: bool) -> Self {
        Self {
            readings: vec![],
            spikes: vec![],
            logs: Default::default(),
            log_column: 0,
            divider: None,
            chatting: false,
            solo: false,
            chat: Default::default(),
            window: 120,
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
    /// Sisakan ruang untuk kolom metrik, pemisah dan masukan chat.
    pub fn monitor_width(&self, width: u16) -> u16 {
        if width < 76 || self.solo || self.help {
            return width;
        }
        self.divider.unwrap_or(width / 2).clamp(44, width - 32)
    }

    /// Geser batas panel tanpa mengganti server atau mengubah draf.
    fn resize(&mut self, width: u16, right: bool) {
        let left = self.monitor_width(width);
        if left < width {
            let next = if right {
                left + 4
            } else {
                left.saturating_sub(4)
            };
            self.divider = Some(next.clamp(44, width - 32));
        }
    }

    /// Terapkan pintasan dan kembalikan `true` saat pengguna meminta keluar.
    fn key(&mut self, k: KeyEvent) -> bool {
        use KeyCode::*;
        if k.kind == KeyEventKind::Release {
            return false;
        }
        if k.code == Char('c') && k.modifiers.contains(KeyModifiers::CONTROL) {
            return true;
        }
        if self.help {
            self.help = false;
            return k.code == Char('q');
        }
        match k.code {
            F(2) => self.chatting = !self.chatting,
            F(3) => self.solo = !self.solo,
            F(4) => {
                self.chatting = !self.chatting;
                self.solo = true;
            }
            Esc if self.chatting && !self.chat.input.starts_with('/') => {
                self.chatting = false;
                self.solo = false;
            }
            _ if self.chatting => self
                .chat
                .key(k, self.data.samples.last().filter(|_| !self.error)),
            Char('/') => {
                if self.chat.input.is_empty() {
                    self.chat.input.push('/');
                }
                self.chatting = true;
                self.solo = false;
            }
            Char('q') => return true,
            _ => return self.monitor_key(k),
        }
        false
    }

    /// Hitung ulang dari riwayat terpilih agar refresh SQLite tidak menggandakan sampel.
    fn detect(&mut self, sigma: f64, gap: i64) {
        let mut detector = monrusy_server::Detector::default();
        let mut last = None;
        self.spikes.clear();
        self.readings.clear();
        for s in &self.data.samples {
            if last.is_some_and(|t| s.at - t >= gap) {
                detector = Default::default();
            }
            last = Some(s.at);
            self.readings = detector.observe(&s.metrics, sigma);
            for reading in &self.readings {
                if reading.anomalous() {
                    self.spikes.push((s.at, reading.clone()));
                }
            }
        }
    }

    /// Hitung metrik yang melewati batas pada sampel terbaru yang masih valid.
    pub fn active_anomalies(&self) -> usize {
        if self.error || !self.data.online {
            return 0;
        }
        self.readings.iter().filter(|item| item.anomalous()).count()
    }

    /// Navigasi khusus panel monitor.
    fn monitor_key(&mut self, k: KeyEvent) -> bool {
        use KeyCode::*;
        let page = self.page;
        match k.code {
            Esc => return true,
            Char('w') if page == 0 => {
                self.window = match self.window {
                    120 => 15,
                    15 => 60,
                    _ => 120,
                };
            }
            Char('?') => self.help = true,
            Tab => self.page = (page + 1) % 5,
            BackTab => self.page = (page + 4) % 5,
            Char(c @ '1'..='5') => self.page = c as usize - '1' as usize,
            Up | Char('k') => self.offset = self.offset.saturating_sub(1),
            Left if page == 4 => self.log_column = self.log_column.saturating_sub(12),
            Right if page == 4 => self.log_column = (self.log_column + 12).min(4096),
            Char(c @ ('[' | ']')) if page == 4 => {
                let n = self.logs.count() + 1;
                self.log_column = 0;
                self.logs.filter = (self.logs.filter + if c == ']' { 1 } else { n - 1 }) % n;
                self.offset = 0;
            }
            Down | Char('j') => {
                let n = match page {
                    1 => self.data.samples.len(),
                    2 if !self.local => self.data.incidents.len(),
                    3 => self.spikes.len(),
                    4 => self.logs.visible().count(),
                    _ => 0,
                };
                self.offset = (self.offset + 1).min(n.saturating_sub(1));
            }
            Home => {
                self.offset = 0;
                self.log_column = 0;
            }
            _ => {}
        }
        if page != self.page {
            self.offset = 0
        }
        false
    }
}

/// Pulihkan terminal setelah sesi selesai atau gagal.
pub async fn run(source: ViewSource, path: &str) -> Result<()> {
    let mut terminal = ratatui::try_init()?;
    let _ = crossterm::execute!(std::io::stdout(), event::EnableBracketedPaste);
    let result = drive(&mut terminal, source, path).await;
    let _ = crossterm::execute!(std::io::stdout(), event::DisableBracketedPaste);
    ratatui::restore();
    result
}

/// Perbarui metrik tiap detik dan gambar ulang saat data atau input berubah.
async fn drive(term: &mut ratatui::DefaultTerminal, source: ViewSource, path: &str) -> Result<()> {
    let (mut ui, mut live) = match &source {
        ViewSource::Local(id) => (
            Ui::new("LOCAL", id.clone(), true),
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
    let (logs, sigma, gap) =
        crate::logs::load(std::path::Path::new(path), ui.mode == "STANDALONE")?;
    ui.logs = logs;
    let mut log_task: Option<tokio::task::JoinHandle<crate::logs::Logs>> = None;
    let mut log_refresh = Instant::now();
    ui.chat.notice = "Set enabled = true under [ai] to enable chat.".into();
    if std::path::Path::new(path).exists() {
        match monrusy_server::TerminalAi::load(path) {
            Ok(Some(client)) => {
                ui.chat.client = Some(client);
                ui.chat.notice.clear();
            }
            Err(_) => ui.chat.notice = "Check your AI settings and API key.".into(),
            Ok(None) => {}
        }
    }
    let mut refresh = Instant::now();
    let mut top: Option<tokio::task::JoinHandle<Vec<monrusy_agent::ProcessInfo>>> = None;
    let mut dirty = true;
    let mut scanning = None;
    let mut menu_open = false;
    loop {
        // Baca file di thread terpisah agar disk lambat tidak menahan keyboard.
        if log_task.as_ref().is_some_and(|t| t.is_finished()) {
            let mut logs = log_task.take().unwrap().await?;
            logs.filter = ui.logs.filter;
            ui.logs = logs;
            dirty = true;
        }
        if ui.page == 4
            && ui.logs.count() > 0
            && log_task.is_none()
            && Instant::now() >= log_refresh
        {
            let mut logs = ui.logs.clone();
            log_task = Some(tokio::task::spawn_blocking(move || {
                logs.refresh();
                logs
            }));
            log_refresh = Instant::now() + Duration::from_secs(1);
        }
        // Ambil daftar proses untuk ringkasan dan tab Proses.
        if ui.local && matches!(ui.page, 0 | 2) && (top.is_none() || Instant::now() >= refresh) {
            if top.as_ref().is_some_and(|task| task.is_finished()) {
                ui.processes = top.take().unwrap().await?;
            }
            top.get_or_insert_with(|| tokio::spawn(monrusy_agent::top_processes()));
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
            ui.detect(sigma, gap);
            refresh = Instant::now() + Duration::from_secs(1);
            dirty = true;
        }
        if dirty {
            // Baca ulang saat menu dibuka tanpa menahan siklus metrik.
            let opened = ui.chat.input.starts_with('/');
            if opened && !menu_open && scanning.is_none() {
                scanning = Some(tokio::task::spawn_blocking(crate::skills::discover));
            }
            menu_open = opened;
            if scanning.as_ref().is_some_and(|t| t.is_finished()) {
                let chosen = crate::commands::matches(&ui.chat.input, &ui.chat.skills)
                    .get(ui.chat.selected)
                    .map(|c| c.name.to_owned());
                ui.chat.skills = scanning.take().unwrap().await?;
                ui.chat.selected = crate::commands::matches(&ui.chat.input, &ui.chat.skills)
                    .iter()
                    .position(|c| Some(c.name) == chosen.as_deref())
                    .unwrap_or(0);
            }
            ui.chat.poll().await;
            term.draw(|frame| crate::screen::draw(frame, &ui))?;
        }
        let wait = refresh.saturating_duration_since(Instant::now());
        let wait = if scanning.is_some() || log_task.is_some() {
            wait.min(Duration::from_millis(50))
        } else {
            wait
        };
        if !event::poll(wait)? {
            dirty = scanning.is_some();
            continue;
        }
        dirty = true;
        let input = event::read()?;
        // Tempelan beberapa baris tetap menjadi draf sampai Enter ditekan.
        if let Event::Paste(s) = input {
            if ui.chatting {
                ui.chat.selected = 0;
                let remaining = 500_usize.saturating_sub(ui.chat.input.chars().count());
                ui.chat.input.extend(
                    s.chars()
                        .map(|c| if c.is_control() { ' ' } else { c })
                        .take(remaining),
                );
            }
            continue;
        }
        if let Event::Key(k) = input {
            if k.kind == KeyEventKind::Release {
                continue;
            }
            if k.modifiers.contains(KeyModifiers::CONTROL)
                && matches!(k.code, KeyCode::Left | KeyCode::Right)
            {
                ui.resize(
                    term.size()?.width.saturating_sub(4).min(176),
                    k.code == KeyCode::Right,
                );
            } else if !ui.help
                && !ui.chatting
                && ui.page != 4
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
                ui.chat.reset();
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

/// Pemeriksaan navigasi dan tata letak tanpa terminal fisik.
#[cfg(test)]
mod tests {
    use super::*;
    use monrusy_common::Metrics;
    use ratatui::{Terminal, backend::TestBackend};
    /// Siapkan riwayat sintetis dengan 120 sampel.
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
    /// Gambar satu frame di memori dan periksa latar setiap sel.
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
    /// Uji tampilan sempit, batas minimum, dan terminal lebar.
    #[test]
    fn dashboard_sizes() {
        let mut ui = populated();
        let full = render(&ui, 80, 24);

        assert!(full.contains("PEAK") && full.contains("AVG") && full.contains("TRAFFIC"));
        assert!(
            full.contains(crate::screen::LOGO[0])
                && full.contains("61.3%")
                && full.contains("vps-01")
        );
        for (w, h) in [(1, 1), (47, 17), (48, 18), (72, 23), (80, 24), (120, 40)] {
            for i in 0..5 {
                ui.page = i;
                render(&ui, w, h);
            }
        }
    }
    /// Pastikan rentang hanya memengaruhi ringkasan dan disk kosong tidak dihitung nol.
    #[test]
    fn window_and_missing_disk() {
        let mut ui = populated();
        ui.solo = true;
        ui.data.samples[0].metrics.cpu = 100.;
        ui.data.samples.last_mut().unwrap().metrics.disk = None;
        let initial = render(&ui, 80, 24);
        assert!(
            initial.contains("Max 100.0%")
                && initial.contains("Avg 40.0%")
                && initial.contains('—')
        );
        for count in [15, 60, 120] {
            ui.key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::NONE));
            let view = render(&ui, 80, 24);
            assert!(view.contains(&format!("{count} / {count} samples")));
            assert_eq!(view.contains("Max 100.0%"), count == 120);
            assert_eq!(ui.data.samples.len(), 120);
        }
    }
    /// Ketikan tidak memicu pintasan monitor atau permintaan saat AI mati.
    #[test]
    fn panel_focus_and_chat() {
        let mut ui = populated();
        let key = |c| KeyEvent::new(c, KeyModifiers::NONE);
        assert!(render(&ui, 80, 24).contains("AI chat"));
        ui.key(key(KeyCode::F(2)));
        for c in "q32w?".chars() {
            assert!(!ui.key(key(KeyCode::Char(c))));
        }
        assert_eq!(ui.page, 0);
        assert_eq!(ui.chat.input, "q32w?");
        ui.key(key(KeyCode::Enter));
        assert!(ui.chat.pending.is_none());
        ui.key(key(KeyCode::F(3)));
        assert!(!render(&ui, 80, 24).contains("TRAFFIC"));
        ui.key(key(KeyCode::F(4)));
        assert!(!render(&ui, 80, 24).contains("AI chat"));
        ui.key(key(KeyCode::F(3)));
        assert!(render(&ui, 80, 24).contains("q32w?"));
        ui.key(key(KeyCode::F(2)));
        assert!(render(&ui, 48, 18).contains("AI chat"));
        ui.key(key(KeyCode::Esc));
        assert!(render(&ui, 48, 18).contains("TRAFFIC"));
    }

    /// Batas panel tetap aman saat terminal menyempit dan draf tetap utuh.
    #[test]
    fn resize_keeps_context() {
        let mut ui = populated();
        ui.chatting = true;
        ui.chat.input = "check disk".into();
        ui.resize(100, true);
        assert_eq!(ui.monitor_width(100), 54);
        assert_eq!(ui.monitor_width(76), 44);
        assert_eq!(ui.monitor_width(72), 72);
        for _ in 0..10 {
            ui.resize(100, true);
        }
        assert_eq!(ui.monitor_width(100), 68);
        assert!(render(&ui, 104, 24).contains("check disk"));
        for _ in 0..10 {
            ui.resize(100, false);
        }
        assert_eq!(ui.monitor_width(100), 44);
        assert_eq!(ui.data.selected, "vps-01");
        assert!(ui.chat.pending.is_none());
    }

    /// Temukan skill lewat deskripsi dan buka detail tanpa provider.
    #[test]
    fn slash_search_and_run() {
        let mut ui = populated();
        ui.chat.skills.push(crate::skills::Skill {
            name: "/check-memory".into(),
            description: "Check memory".into(),
            path: "demo/SKILL.md".into(),
        });
        let key = |c| KeyEvent::new(c, KeyModifiers::NONE);
        ui.key(key(KeyCode::Char('/')));
        assert!(render(&ui, 96, 28).contains("/check-memory"));
        ui.key(key(KeyCode::Tab));
        assert_eq!(ui.chat.input, "/findskill ");
        for c in "MeMoRy".chars() {
            ui.key(key(KeyCode::Char(c)));
        }
        let filtered = render(&ui, 80, 24);
        assert!(filtered.contains("/check-memory") && !filtered.contains("/cpu"));
        ui.key(key(KeyCode::Enter));
        assert!(render(&ui, 80, 24).contains("demo/SKILL.md"));
        assert!(ui.chat.history.is_empty() && ui.chat.pending.is_none());
    }

    /// Gulir menu pendek, tutup dengan Esc, lalu tahan perintah tak dikenal.
    #[test]
    fn slash_navigation() {
        let mut ui = populated();
        ui.chatting = true;
        let key = |c| KeyEvent::new(c, KeyModifiers::NONE);
        ui.key(key(KeyCode::Char('/')));
        ui.key(key(KeyCode::Up));
        assert!(render(&ui, 48, 18).contains("/clear"));
        ui.key(key(KeyCode::Down));
        ui.key(key(KeyCode::Esc));
        assert!(ui.chatting && ui.chat.input.is_empty());
        ui.chat.input = "/xyz".into();
        ui.key(key(KeyCode::Enter));
        assert!(render(&ui, 80, 24).contains("No matches"));
        assert!(ui.chat.pending.is_none());
        ui.chat.input = "/disk".into();
        ui.data.samples.last_mut().unwrap().metrics.disk = None;
        ui.key(key(KeyCode::Enter));
        assert!(render(&ui, 96, 28).contains("Disk data unavailable"));
        ui.chat.input = "/clear".into();
        ui.key(key(KeyCode::Enter));
        assert!(ui.chat.local.is_none());
    }

    /// Nama tab dan indikator tetap terbaca bersama tab Logs pada panel sempit.
    #[test]
    fn anomaly_tab_badge() {
        let mut ui = populated();
        ui.local = true;
        let m = &mut ui.data.samples.last_mut().unwrap().metrics;
        m.ram = 92.;
        m.disk = Some(75.);
        ui.detect(3., 60);
        for (w, h) in [(48, 18), (80, 24), (96, 28), (128, 32)] {
            let screen = render(&ui, w, h);
            assert!(screen.contains("4 Anomalies (2)") && screen.contains("5 Logs"));
        }
        ui.data.online = false;
        assert!(!render(&ui, 80, 24).contains("Anomalies ("));
        ui.data.online = true;
        let mut next = ui.data.samples[0].metrics.clone();
        next.cpu = 10.;
        ui.data.samples.push(Sample {
            at: now(),
            metrics: next,
        });
        ui.detect(3., 60);
        ui.page = 3;
        let screen = render(&ui, 80, 24);
        assert!(!screen.contains("Anomalies (") && screen.contains("RAM spike"));
    }

    /// Periksa deteksi lokal dan akses log saat SQLite belum tersedia.
    #[test]
    fn extra_tabs() {
        let mut ui = populated();
        ui.data.samples.last_mut().unwrap().metrics.ram = 80.;
        ui.detect(3., 60);
        let key = |c| KeyEvent::new(c, KeyModifiers::NONE);
        ui.key(key(KeyCode::Char('4')));
        assert!(render(&ui, 80, 24).contains("RAM spike"));
        ui.key(key(KeyCode::Tab));
        ui.error = true;
        assert!(render(&ui, 80, 24).contains("[logs]"));
        ui.key(key(KeyCode::Tab));
        assert_eq!(ui.page, 0);
    }

    /// Uji perpindahan tab, gulir, bantuan, dan galat SQLite.
    #[test]
    fn keys_and_states() {
        let mut ui = populated();
        let key = |c| KeyEvent::new(c, KeyModifiers::NONE);
        assert!(!ui.key(key(KeyCode::Tab)));
        assert!(render(&ui, 80, 24).contains("AGE"));
        ui.key(key(KeyCode::Down));
        assert_eq!(ui.offset, 1);
        ui.key(key(KeyCode::Char('3')));
        assert_eq!(ui.offset, 0);
        assert!(render(&ui, 80, 24).contains("No incidents"));
        ui.key(key(KeyCode::Char('?')));
        assert!(render(&ui, 80, 24).contains("SHORTCUTS"));
        assert!(!ui.key(key(KeyCode::Esc)));
        ui.error = true;
        assert!(render(&ui, 80, 24).contains("SQLite"));
        assert!(ui.key(key(KeyCode::Char('q'))));
    }
}
