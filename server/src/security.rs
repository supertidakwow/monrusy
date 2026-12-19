//! Riwayat keamanan, deduplikasi dan notifikasi lintas kanal.
use super::*;
use monrusy_security::Batch;
pub use monrusy_security::{Finding, Severity};

/// Laporan terakhir yang lengkap beserta status percobaan terbaru.
#[derive(Default)]
pub struct View {
    pub items: Vec<Finding>,
    pub checked: i64,
    pub complete: bool,
    pub interval_hours: i64,
}

impl View {
    /// Pertahankan hasil terakhir saat satu sumber gagal dibaca.
    pub fn update(&mut self, batch: Batch) {
        self.checked = now();
        self.interval_hours = batch.interval_hours as i64;
        self.complete = batch.items.is_some();
        if let Some(mut rows) = batch.items {
            rows.sort_by(|a, b| {
                (b.kev, b.severity)
                    .cmp(&(a.kev, a.severity))
                    .then(a.id.cmp(&b.id))
            });
            self.items = rows;
        }
    }

    /// Jangan simpulkan aman jika pemeriksaan terlewat.
    pub fn status(&self) -> &'static str {
        if self.checked == 0 {
            "Waiting"
        } else if !self.complete {
            "Incomplete"
        } else if now() - self.checked > self.interval_hours * 3600 + 300 {
            "Stale"
        } else {
            "Updated"
        }
    }

    pub(super) fn summary(&self) -> String {
        let critical = self
            .items
            .iter()
            .filter(|i| i.severity == Severity::Critical)
            .count();
        let kev = self.items.iter().filter(|i| i.kev).count();
        format!(
            "{} · {} findings · {critical} critical · {kev} KEV",
            self.status(),
            self.items.len()
        )
    }
}

/// Terima laporan hanya dari token untuk mesin yang sama.
pub(super) async fn ingest(
    State(app): State<Shared>,
    Path(host): Path<String>,
    h: HeaderMap,
    Json(batch): Json<Batch>,
) -> Result<Code, Code> {
    let token = app.cfg.agents.get(&host).ok_or(Code::UNAUTHORIZED)?;
    if !authorized(&h, &format!("Bearer {token}")) {
        return Err(Code::UNAUTHORIZED);
    }
    if !app.cfg.security.enabled {
        return Err(Code::FORBIDDEN);
    }
    if !batch.valid() {
        return Err(Code::BAD_REQUEST);
    }
    app.save_security(&host, batch).await.map_err(internal)?;
    Ok(Code::NO_CONTENT)
}

/// Satu pekerja untuk semua laporan lokal.
pub(super) fn start(app: Shared, host: String) {
    tokio::spawn(async move {
        loop {
            let cfg = app.cfg.security.clone();
            let run = async {
                let batch = tokio::task::spawn_blocking(move || cfg.collect()).await?;
                app.save_security(&host, batch).await
            };
            if let Err(e) = run.await {
                eprintln!("Security: {e}")
            }
            tokio::time::sleep(app.cfg.security.interval()).await;
        }
    });
}

/// Baca satu baris per mesin, hanya ketika diminta.
pub(super) async fn read(db: &mut sqlx::SqliteConnection, host: &str) -> Result<View> {
    let state: Option<(i64, bool, i64, String)> = sqlx::query_as(
        "SELECT checked,complete,interval_hours,findings FROM security_state WHERE host=?",
    )
    .bind(host)
    .fetch_optional(db)
    .await?;
    let Some((checked, complete, interval_hours, data)) = state else {
        return Ok(View::default());
    };
    Ok(View {
        checked,
        complete,
        interval_hours,
        items: serde_json::from_str(&data)?,
    })
}

impl Archive {
    /// TUI tidak memicu pemindaian.
    pub async fn security(&self, host: &str) -> Result<Option<View>> {
        if !self.app.cfg.security.enabled {
            return Ok(None);
        }
        let mut db = self.app.db.acquire().await?;
        Ok(Some(read(&mut db, host).await?))
    }
}

/// Ringkas pesan agar banyak temuan tidak membanjiri kanal.
fn labels(rows: &[&Finding]) -> String {
    let mut text = rows
        .iter()
        .take(5)
        .map(|r| {
            format!(
                "{} · {} · {} {:?}{}",
                r.source,
                r.package,
                r.id,
                r.severity,
                if r.kev { " KEV" } else { "" }
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    if rows.len() > 5 {
        text.push_str(&format!("\n+{} more", rows.len() - 5))
    }
    text
}

impl App {
    /// Simpan perubahan dan antrekan paling banyak satu pesan per laporan.
    async fn save_security(&self, host: &str, mut batch: Batch) -> Result<()> {
        ensure!(batch.valid(), "Invalid security report");
        let policy = &self.cfg.security;
        let mut tx = self.db.begin_with("BEGIN IMMEDIATE").await?;
        let previous = read(&mut tx, host).await?;
        let at = now();
        let mut view = View::default();
        let sources = std::mem::take(&mut batch.sources);
        view.update(batch);
        let mut changes = Vec::new();
        let mut resolved = String::new();
        if !view.complete {
            if previous.complete || previous.checked == 0 {
                changes.push("Incomplete report. Check source files.".into());
            }
            view.items = previous.items;
        } else {
            let mut old = HashMap::new();
            for item in &previous.items {
                old.entry(item.key()).or_insert(item);
            }
            let active: HashSet<_> = view.items.iter().map(|i| i.key()).collect();
            let priority = |i: &Finding| {
                i.severity >= policy.minimum_severity || (policy.notify_exploited && i.kev)
            };
            let new: Vec<_> = view
                .items
                .iter()
                .filter(|i| {
                    priority(i)
                        && old.get(&i.key()).is_none_or(|o| {
                            !priority(o)
                                || i.severity > o.severity
                                || (policy.notify_exploited && i.kev && !o.kev)
                        })
                })
                .collect();
            if !new.is_empty() {
                changes.push(format!("{} new or escalated\n{}", new.len(), labels(&new)))
            }
            let closed: Vec<_> = previous
                .items
                .iter()
                .filter(|i| sources.contains(&i.source) && !active.contains(&i.key()))
                .collect();
            if !closed.is_empty() {
                resolved = format!("{} resolved\n{}", closed.len(), labels(&closed));
                if policy.notify_resolved {
                    let important: Vec<_> =
                        closed.iter().copied().filter(|i| priority(i)).collect();
                    if !important.is_empty() {
                        changes.push(format!(
                            "{} resolved\n{}",
                            important.len(),
                            labels(&important)
                        ))
                    }
                }
            }
        }
        sqlx::query("INSERT OR REPLACE INTO security_state VALUES(?,?,?,?,?)")
            .bind(host)
            .bind(at)
            .bind(view.complete)
            .bind(view.interval_hours)
            .bind(serde_json::to_string(&view.items)?)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO security_history VALUES(?,?,?,?)")
            .bind(host)
            .bind(at)
            .bind(view.summary())
            .bind(resolved)
            .execute(&mut *tx)
            .await?;
        if !changes.is_empty() {
            notify(
                &mut tx,
                host,
                at,
                format!("{host} · Security\n{}", changes.join("\n")),
            )
            .await?
        }
        tx.commit().await?;
        Ok(())
    }

    /// Gunakan mesin pilihan admin dan ringkasan yang sudah tersimpan.
    pub(super) async fn security_message(&self, host: &str, args: &[&str]) -> Result<String> {
        if !self.cfg.security.enabled {
            return Ok("Security disabled".into());
        }
        let mut db = self.db.acquire().await?;
        let view = read(&mut db, host).await?;
        let mut text = format!("{host} · {}", view.summary());
        match args {
            ["/security", "history" | "resolved"] => {
                let query = if args[1] == "history" {
                    "SELECT at,summary FROM security_history WHERE host=? ORDER BY rowid DESC LIMIT 10"
                } else {
                    "SELECT at,resolved FROM security_history WHERE host=? AND resolved<>'' ORDER BY rowid DESC LIMIT 3"
                };
                let rows: Vec<(i64, String)> =
                    sqlx::query_as(query).bind(host).fetch_all(&mut *db).await?;
                for (at, row) in rows {
                    text.push_str(&format!("\n{}m ago · {row}", (now() - at).max(0) / 60))
                }
            }
            ["/critical" | "/cve", ..] => {
                let page = args.get(1).unwrap_or(&"1").parse::<usize>().unwrap_or(0);
                if !(1..=200).contains(&page) {
                    return Ok("Use pages 1–200".into());
                }
                let mut rows = view
                    .items
                    .iter()
                    .filter(|r| args[0] == "/cve" || r.severity == Severity::Critical)
                    .skip((page - 1) * 5);
                for r in rows.by_ref().take(5) {
                    let fix = if r.fixed.is_empty() { "—" } else { &r.fixed };
                    text.push_str(&format!(
                        "\n{} · {:?}{} · {} · {} {} → {fix}",
                        r.id,
                        r.severity,
                        if r.kev { " KEV" } else { "" },
                        r.source,
                        r.package,
                        r.installed
                    ));
                }
                if rows.next().is_some() {
                    text.push_str(&format!("\nNext: {} {}", args[0], page + 1))
                }
            }
            _ => {}
        }
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::fixture;

    fn report() -> Batch {
        Batch {
            sources: vec!["api".into()],
            interval_hours: 6,
            items: Some(vec![Finding {
                id: "CVE-2099-1234".into(),
                source: "api".into(),
                package: "demo".into(),
                installed: "1".into(),
                fixed: "3".into(),
                severity: Severity::Critical,
                kev: false,
            }]),
        }
    }

    /// Perubahan versi dan laporan gagal tidak menandai perbaikan palsu.
    #[tokio::test]
    async fn lifecycle() -> Result<()> {
        let mut app = fixture().await;
        Arc::get_mut(&mut app).unwrap().cfg.security.enabled = true;
        let host = "node0";
        let alerts = || {
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM notifications").fetch_one(&app.db)
        };
        app.save_security(host, report()).await?;
        app.save_security(host, report()).await?;
        let mut update = report();
        update.items.as_mut().unwrap()[0].installed = "2".into();
        app.save_security(host, update).await?;
        assert_eq!(alerts().await?, 1);
        app.save_security(
            host,
            Batch {
                items: None,
                ..report()
            },
        )
        .await?;
        let text = app.security_message(host, &["/critical"]).await?;
        assert!(text.contains("Incomplete") && text.contains("demo 2"));
        assert_eq!(alerts().await?, 2);
        app.save_security(
            host,
            Batch {
                items: Some(vec![]),
                ..report()
            },
        )
        .await?;
        assert_eq!(alerts().await?, 3);
        assert!(
            app.security_message(host, &["/security", "resolved"])
                .await?
                .contains("CVE-2099-1234")
        );
        assert!(
            app.security_message("node1", &["/security"])
                .await?
                .contains("Waiting")
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM usage")
                .fetch_one(&app.db)
                .await?,
            0
        );
        Ok(())
    }

    /// Hanya agen yang sesuai boleh memperbarui laporan. Hormati mute.
    #[tokio::test]
    async fn authenticated_kev() -> Result<()> {
        let mut app = fixture().await;
        Arc::get_mut(&mut app).unwrap().cfg.security.enabled = true;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("http://{}/api/v1/security/node0", listener.local_addr()?);
        let api = router(app.clone());
        tokio::spawn(async move { axum::serve(listener, api).await.unwrap() });
        let client = reqwest::Client::new();
        let send = |batch: Batch, token: &'static str| {
            let request = client
                .post(&url)
                .header("authorization", token)
                .json(&batch);
            async move { request.send().await.unwrap().status() }
        };
        let token = "Bearer test-key-0";
        assert_eq!(
            send(report(), "Bearer test-key-1").await,
            Code::UNAUTHORIZED
        );
        assert_eq!(
            send(
                Batch {
                    interval_hours: 0,
                    ..report()
                },
                token
            )
            .await,
            Code::BAD_REQUEST
        );
        let mut low = report();
        low.items.as_mut().unwrap()[0].severity = Severity::Low;
        assert_eq!(send(low, token).await, Code::NO_CONTENT);
        let mut kev = report();
        let item = &mut kev.items.as_mut().unwrap()[0];
        item.severity = Severity::Low;
        item.kev = true;
        assert_eq!(send(kev, token).await, Code::NO_CONTENT);
        app.settings(42, "node0", &["/mute", "30m"]).await?;
        app.save_security("node0", report()).await?;
        let messages = sqlx::query_scalar::<_, String>("SELECT message FROM notifications")
            .fetch_all(&app.db)
            .await?;
        assert_eq!(messages.len(), 1);
        assert!(messages[0].contains("KEV"));
        Ok(())
    }
}
