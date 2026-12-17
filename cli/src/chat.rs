//! Chat terminal dengan satu permintaan aktif dan riwayat per sesi.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use monrusy_server::{Sample, TerminalAi};

/// Draf, jawaban, dan permintaan untuk mesin yang sedang dipilih.
#[derive(Default)]
pub struct Chat {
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
        self.scroll = 0;
        if self.client.is_some() {
            self.notice.clear();
        }
    }

    /// Pisahkan karakter yang diketik dari pintasan monitor.
    pub fn key(&mut self, key: KeyEvent, sample: Option<&Sample>) {
        match key.code {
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
                if self.input.trim() == "/clear" {
                    self.reset();
                    return;
                }
                let Some(client) = self.client.clone() else {
                    return;
                };
                let Some(s) = sample else {
                    self.notice = "Tunggu sampai metrik tersedia.".into();
                    return;
                };
                let sample = Sample {
                    at: s.at,
                    metrics: s.metrics.clone(),
                };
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
                self.notice = "AI gagal menjawab. Cek koneksi, model, dan API key.".into();
                if self.input.is_empty() {
                    self.input = question;
                }
            }
        }
    }
}
