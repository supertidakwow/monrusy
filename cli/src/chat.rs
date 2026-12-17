//! Chat terminal dengan satu permintaan aktif dan riwayat per sesi.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use monrusy_server::{Sample, TerminalAi};

/// Contoh pertanyaan yang bisa disalin ke draf.
pub const EXAMPLES: [&str; 3] = [
    "What should I check first?",
    "Is memory running low?",
    "How full is the disk?",
];

/// Draf, jawaban, dan permintaan untuk mesin yang sedang dipilih.
#[derive(Default)]
pub struct Chat {
    /// Indeks pilihan dari hasil pencarian saat ini.
    pub selected: usize,
    /// Hasil terakhir perintah lokal, terpisah dari riwayat model.
    pub local: Option<(String, String)>,
    /// Daftar metadata di komputer yang menjalankan terminal.
    pub skills: Vec<crate::skills::Skill>,
    pub client: Option<TerminalAi>,
    pub input: String,
    pub history: Vec<(String, String)>,
    pub notice: String,
    pub scroll: u16,
    pub pending: Option<(String, tokio::task::JoinHandle<anyhow::Result<String>>)>,
}
impl Chat {
    /// Batalkan pekerjaan lokal ketika mesin berubah.
    pub fn reset(&mut self) {
        if let Some((_, task)) = self.pending.take() {
            task.abort();
        }
        self.input.clear();
        self.history.clear();
        self.selected = 0;
        self.local = None;
        self.scroll = 0;
        if self.client.is_some() {
            self.notice.clear();
        }
    }

    /// Tangani pilihan menu sebelum input biasa atau pengiriman pesan AI.
    fn slash(&mut self, key: KeyCode, sample: Option<&Sample>) -> bool {
        if !self.input.starts_with('/') {
            return false;
        }
        let options = crate::commands::matches(&self.input, &self.skills);
        let n = options.len();
        match key {
            KeyCode::Up | KeyCode::Down if n > 0 => {
                self.selected = (self.selected + if key == KeyCode::Up { n - 1 } else { 1 }) % n;
            }
            KeyCode::Esc => {
                self.input.clear();
                self.selected = 0;
            }
            KeyCode::Tab | KeyCode::Enter => {
                let Some(choice) = options.get(self.selected) else {
                    return true;
                };
                self.selected = 0;
                let name = choice.name;
                if name == "/findskill" {
                    self.input = "/findskill ".into();
                } else if key == KeyCode::Tab {
                    self.input = name.into();
                } else if name == "/help" {
                    self.input = "/".into();
                } else if name == "/clear" {
                    self.reset();
                } else {
                    self.input.clear();
                    self.scroll = 0;
                    let output = if let Some(path) = choice.path {
                        format!("{}\n\n{}", choice.description, path)
                    } else if name == "/model" {
                        self.client
                            .as_ref()
                            .map_or_else(|| "AI is off".into(), TerminalAi::label)
                    } else {
                        crate::commands::report(name, sample)
                    };
                    self.local = Some((name.to_owned(), output));
                }
            }
            _ => return false,
        }
        true
    }

    /// Pisahkan karakter yang diketik dari pintasan monitor.
    pub fn key(&mut self, key: KeyEvent, sample: Option<&Sample>) {
        if self.slash(key.code, sample) {
            return;
        }
        if matches!(key.code, KeyCode::Backspace | KeyCode::Char(_)) {
            self.selected = 0;
        }
        match key.code {
            KeyCode::Tab
                if self.history.is_empty() && self.pending.is_none() && self.client.is_some() =>
            {
                if self.input.is_empty() {
                    self.input = EXAMPLES[0].into();
                } else if let Some(i) = EXAMPLES.iter().position(|q| *q == self.input) {
                    self.input = EXAMPLES[(i + 1) % EXAMPLES.len()].into();
                }
            }
            KeyCode::PageUp => self.scroll = self.scroll.saturating_add(5),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_sub(5),
            KeyCode::End => self.scroll = 0,
            KeyCode::Backspace => {
                self.input.pop();
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.input.clear()
            }
            KeyCode::Char(c)
                if !c.is_control()
                    && !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                    && self.input.chars().count() < 500 =>
            {
                self.input.push(c)
            }
            KeyCode::Enter if self.pending.is_none() && !self.input.trim().is_empty() => {
                self.scroll = 0;

                let Some(client) = self.client.clone() else {
                    return;
                };
                let Some(s) = sample else {
                    self.notice = "Waiting for metrics. Try again shortly.".into();
                    return;
                };
                let sample = Sample {
                    at: s.at,
                    metrics: s.metrics.clone(),
                };
                self.local = None;
                let question = std::mem::take(&mut self.input);
                let prompt = question.clone();
                let context = self.history[self.history.len().saturating_sub(3)..].to_vec();
                self.notice.clear();
                self.pending = Some((
                    question,
                    tokio::spawn(async move { client.ask(&sample, &prompt, &context).await }),
                ));
            }
            _ => {}
        }
    }

    /// Ambil hasil tanpa menahan pembaruan monitor.
    pub async fn poll(&mut self) {
        if !self.pending.as_ref().is_some_and(|(_, t)| t.is_finished()) {
            return;
        }
        let (question, task) = self.pending.take().unwrap();
        match task.await {
            Ok(Ok(answer)) => {
                let clean = answer
                    .chars()
                    .filter(|c| *c == '\n' || !c.is_control())
                    .take(8000)
                    .collect();
                self.history.push((question, clean));
                if self.history.len() > 20 {
                    self.history.remove(0);
                }
            }
            _ => {
                self.notice = "No response. Check your connection, model and API key.".into();
                if self.input.is_empty() {
                    self.input = question;
                }
            }
        }
    }
}
