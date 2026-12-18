//! Operasi pengelolaan bersama untuk adapter channel yang sudah mengautentikasi admin.

use super::*;
use monrusy_common::valid_container_name;

/// Channel mencakup identitas percakapan, misalnya telegram:42.
#[derive(Clone, Copy)]
pub(super) struct Origin<'a> {
    pub channel: &'a str,
    pub admin: i64,
}

/// Target eksplisit menghindari benturan nama layanan dan container.
#[derive(Clone, Copy)]
pub(super) enum Target {
    Auto,
    Service,
    Container,
}

/// Perintah internal tanpa sintaks khusus platform.
pub(super) enum Command<'a> {
    Containers,
    Logs(&'a str),
    Restart(Target, &'a str),
}

/// Adapter menentukan tampilan tombol dan sintaks pemilihan target.
pub(super) enum Response {
    Ambiguous(String),
    Message(String),
    Queued,
    Confirm { id: String, target: String },
}

/// Hasil operasi hanya boleh diambil oleh adapter asal.
pub(super) struct Reply {
    pub task: String,
    pub admin: i64,
    pub private: bool,
    pub text: String,
}

impl App {
    /// Gunakan snapshot mesin terpilih untuk mengikat tugas ke ID container.
    pub(super) async fn manage(
        &self,
        origin: Origin<'_>,
        host: &str,
        command: Command<'_>,
    ) -> Result<Response> {
        use Response::Message;
        ensure!(
            self.cfg.id.as_deref() == Some(host) || self.cfg.agents.contains_key(host),
            "unknown host"
        );
        let sample = self.history(host, 1).await?.pop();
        let items = sample
            .as_ref()
            .and_then(|s| s.metrics.containers.as_deref());
        let age = sample
            .as_ref()
            .map(|s| (now() - s.at).max(0))
            .unwrap_or_default();
        let (name, target, restart) = match command {
            Command::Containers => {
                let Some(items) = items else {
                    return Ok(Message(format!("{host} · Data Docker tidak tersedia.")));
                };
                let mut text = format!("{host} · {} container · sampel {age}s lalu", items.len());
                for c in items {
                    text.push_str(&format!("\n{} · {}", c.name, c.status));
                    if let Some(n) = c.restart_count {
                        text.push_str(&format!(" · restart {n}"));
                    }
                    if let Some(code) = c.exit_code {
                        text.push_str(&format!(" · exit {code}"));
                    }
                }
                return Ok(Message(text));
            }
            Command::Logs(name) => (name, Target::Container, false),
            Command::Restart(target, name) => (name, target, true),
        };
        let container = items.and_then(|items| items.iter().find(|c| c.name == name));
        if matches!(target, Target::Auto)
            && container.is_some()
            && self.cfg.services.check(name).is_ok()
        {
            return Ok(Response::Ambiguous(name.into()));
        }
        let action = if matches!(target, Target::Service)
            || (matches!(target, Target::Auto) && container.is_none())
        {
            if !monrusy_services::valid(name)
                || (self.cfg.id.is_some() && self.cfg.services.check(name).is_err())
            {
                return Ok(Message("Layanan tidak diizinkan".into()));
            }
            Action::Restart(name.into())
        } else {
            let Some(c) = container else {
                return Ok(Message(
                    "Container tidak ditemukan pada sampel terbaru.".into(),
                ));
            };
            if !valid_container_name(name)
                || !valid_id(&c.id)
                || age >= self.cfg.rules.offline_seconds
            {
                return Ok(Message(
                    "Data container tidak valid atau sudah kedaluwarsa.".into(),
                ));
            }
            let action = if restart {
                Action::ContainerRestart {
                    name: name.into(),
                    id: c.id.clone(),
                }
            } else {
                Action::ContainerLogs {
                    name: name.into(),
                    id: c.id.clone(),
                }
            };
            if self.cfg.id.is_some() && !self.cfg.docker.allows(&action) {
                return Ok(Message("Operasi Docker tidak diizinkan.".into()));
            }
            action
        };
        let target = match action.container() {
            Some((name, id)) => format!("container {name} ({})", &id[..id.len().min(12)]),
            None => format!("layanan {name}"),
        };
        let id = self.queue(origin, host, action).await?;
        Ok(if restart {
            Response::Confirm { id, target }
        } else {
            Response::Queued
        })
    }

    /// Ambil satu balasan yang belum terkirim ke channel ini.
    pub(super) async fn reply(&self, channel: &str) -> Result<Option<Reply>> {
        let row: Option<(String, i64, String, String)> = sqlx::query_as(
            "SELECT r.task,t.admin,t.action,r.reply FROM task_routes r JOIN tasks t ON t.id=r.task
             WHERE r.channel=? AND r.reply IS NOT NULL AND r.expires>? ORDER BY r.rowid LIMIT 1",
        )
        .bind(channel)
        .bind(now())
        .fetch_optional(&self.db)
        .await?;
        let Some((task, admin, action, text)) = row else {
            return Ok(None);
        };
        let private = matches!(
            serde_json::from_str::<Action>(&action)?,
            Action::ContainerLogs { .. }
        );
        Ok(Some(Reply {
            task,
            admin,
            private,
            text,
        }))
    }

    /// Hapus isi balasan setelah channel mengonfirmasi pengiriman.
    pub(super) async fn acknowledge(&self, channel: &str, task: &str) -> Result<()> {
        sqlx::query("DELETE FROM task_routes WHERE task=? AND channel=? AND reply IS NOT NULL")
            .bind(task)
            .bind(channel)
            .execute(&self.db)
            .await?;
        Ok(())
    }
}
