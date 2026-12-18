//! Bot Telegram untuk pemantauan dan kontrol layanan oleh admin.

use super::*;
use crate::management::{Command, Origin, Response as Managed, Target};
use serde_json::Value;

/// Klien Telegram untuk satu tujuan percakapan.
struct Bot {
    app: Shared,
    client: reqwest::Client,
    base: String,
    chat: i64,
}

/// Validasi konfigurasi lalu pisahkan polling perintah dari pengiriman notifikasi.
pub fn start(app: Shared, doctor: bool) -> Result<()> {
    let tg = app.cfg.telegram.as_ref();
    if tg.is_some_and(|t| !t.enabled) {
        return Ok(());
    }
    let name = tg
        .and_then(|t| t.token_env.as_deref())
        .unwrap_or("TELEGRAM_BOT_TOKEN");
    let Ok(token) = env::var(name) else {
        ensure!(tg.is_none(), "atur {name}");
        return Ok(());
    };
    ensure!(!token.trim().is_empty(), "empty Telegram token");
    let chat = tg
        .and_then(|t| t.chat_id)
        .or_else(|| env::var("TELEGRAM_CHAT_ID").ok()?.parse().ok())
        .or_else(|| tg?.admin_ids.first().copied())
        .ok_or_else(|| anyhow::anyhow!("Telegram chat ID diperlukan"))?;
    ensure!(
        chat != 0 && (chat > 0 || tg.is_some_and(|t| !t.admin_ids.is_empty())),
        "Group chat needs admin_ids"
    );
    if doctor {
        return Ok(());
    }
    let bot = Arc::new(Bot {
        app,
        client: reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(35))
            .build()?,
        base: format!("https://api.telegram.org/bot{token}"),
        chat,
    });
    let alerts = bot.clone();
    tokio::spawn(async move {
        loop {
            match alerts.notify().await {
                Ok(true) => tokio::time::sleep(Duration::from_millis(1100)).await,
                result => {
                    if result.is_err() {
                        eprintln!("Telegram notification failed, retrying")
                    }
                    tokio::time::sleep(Duration::from_secs(5)).await
                }
            }
        }
    });
    tokio::spawn(async move {
        let mut offset = 0;
        loop {
            if bot.poll(&mut offset).await.is_err() {
                eprintln!("Telegram polling failed");
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        }
    });
    Ok(())
}
impl Bot {
    /// Kirim permintaan Bot API dan periksa status HTTP serta hasil Telegram.
    async fn api(&self, method: &str, body: Value) -> Result<Value> {
        let result: Value = self
            .client
            .post(format!("{}/{method}", self.base))
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        ensure!(result["ok"] == true, "telegram rejected request");
        Ok(result)
    }
    /// Pecah teks panjang pada batas karakter agar setiap pesan muat.
    async fn send(&self, msg: &str) -> Result<()> {
        self.send_to(self.chat, msg, false).await
    }
    /// Kirim log hanya ke chat privat admin yang meminta.
    async fn send_to(&self, chat: i64, msg: &str, private: bool) -> Result<()> {
        let chars: Vec<_> = msg.chars().collect();
        for part in chars.chunks(3500) {
            let mut body = json!({"chat_id":chat,"text":part.iter().collect::<String>()});
            if private {
                body["link_preview_options"] = json!({"is_disabled":true});
                body["protect_content"] = json!(true);
            }
            self.api("sendMessage", body).await?;
        }
        Ok(())
    }
    /// Kirim pesan tertua dan hapus dari antrean setelah berhasil.
    async fn notify(&self) -> Result<bool> {
        let next: Option<(i64, String)> =
            sqlx::query_as("SELECT rowid,message FROM notifications ORDER BY rowid LIMIT 1")
                .fetch_optional(&self.app.db)
                .await?;
        let Some((id, msg)) = next else {
            let channel = self.channel();
            let Some(reply) = self.app.reply(&channel).await? else {
                return Ok(false);
            };
            if self.allowed(reply.admin) {
                let dest = if reply.private {
                    reply.admin
                } else {
                    self.chat
                };
                self.send_to(dest, &reply.text, reply.private).await?;
            }
            self.app.acknowledge(&channel, &reply.task).await?;
            return Ok(true);
        };
        self.send(&msg).await?;
        sqlx::query("DELETE FROM notifications WHERE rowid=?")
            .bind(id)
            .execute(&self.app.db)
            .await?;
        Ok(true)
    }
    /// Tanpa daftar admin, hanya pemilik chat privat yang dapat memberi perintah.
    fn allowed(&self, admin: i64) -> bool {
        if admin <= 0 {
            return false;
        }
        let admins = self
            .app
            .cfg
            .telegram
            .as_ref()
            .map(|t| t.admin_ids.as_slice())
            .unwrap_or_default();
        if admins.is_empty() {
            admin == self.chat && self.chat > 0
        } else {
            admins.contains(&admin)
        }
    }

    /// Ikat konfirmasi dan hasil ke percakapan asal.
    fn channel(&self) -> String {
        format!("telegram:{}", self.chat)
    }

    /// Periksa chat dan pengirim untuk pesan maupun tombol sebelum menjalankan perintah.
    async fn poll(&self, offset: &mut i64) -> Result<()> {
        let updates = self
            .api(
                "getUpdates",
                json!({"offset":offset,"timeout":25,"allowed_updates":["message","callback_query"]}),
            )
            .await?;
        for u in updates["result"]
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("invalid updates"))?
        {
            *offset = u["update_id"].as_i64().unwrap_or_default() + 1;
            let callback = &u["callback_query"];
            let (msg, user, text) = if callback.is_object() {
                (&callback["message"], &callback["from"], &callback["data"])
            } else {
                (&u["message"], &u["message"]["from"], &u["message"]["text"])
            };
            let Some(admin) = user["id"].as_i64() else {
                continue;
            };
            if !self.allowed(admin) || msg["chat"]["id"] != self.chat || user["is_bot"] == true {
                continue;
            }
            if callback.is_object() {
                let _ = self
                    .api(
                        "answerCallbackQuery",
                        json!({"callback_query_id":callback["id"]}),
                    )
                    .await;
            }
            if let Some(text) = text.as_str() {
                let response = self.handle(admin, text).await.unwrap_or_else(|_| {
                    "Permintaan gagal. Periksa perintah, pengaturan, atau provider.".into()
                });
                if !response.is_empty() {
                    self.send(&response).await?;
                }
            }
        }
        Ok(())
    }
    /// Kirim tombol dengan data callback sesuai tindakan.
    async fn menu(&self, title: &str, rows: &[&[(&str, &str)]]) -> Result<String> {
        let keys: Vec<Vec<Value>> = rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|(label, data)| json!({"text":label,"callback_data":data}))
                    .collect()
            })
            .collect();
        self.api(
            "sendMessage",
            json!({"chat_id":self.chat,"text":title,"reply_markup":{"inline_keyboard":keys}}),
        )
        .await?;
        Ok(String::new())
    }
    /// Tampilkan mesin terdaftar dalam kelompok berisi maksimal 25 mesin.
    async fn server_menu(&self) -> Result<String> {
        let hosts = self.app.hosts().await?;
        let mut ids = self.app.cfg.agents.keys().collect::<Vec<_>>();
        ids.sort();
        for chunk in ids.chunks(25) {
            let mut keyboard = vec![];
            let mut title = "Pilih server atau gunakan /select ID".to_owned();
            for &id in chunk {
                let state = match hosts.iter().find(|h| h.latest.metrics.id == *id) {
                    Some(h) if h.online => "Online",
                    Some(_) => "Offline",
                    None => "Menunggu",
                };
                let data = format!("/select {id}");
                if data.len() <= 64 {
                    keyboard.push(vec![
                        json!({"text":format!("{id} · {state}"),"callback_data":data}),
                    ]);
                } else {
                    title.push_str(&format!("\n{id} · {state}"));
                }
            }
            self.api("sendMessage",json!({"chat_id":self.chat,"text":title,"reply_markup":{"inline_keyboard":keyboard}})).await?;
        }
        Ok(String::new())
    }

    /// Pilih mesin aktif per admin lalu arahkan perintah ke data, AI, atau antrean tugas.
    async fn handle(&self, admin: i64, text: &str) -> Result<String> {
        let args: Vec<_> = text.split_whitespace().collect();
        let channel = self.channel();
        let origin = Origin {
            channel: &channel,
            admin,
        };
        let app = &self.app;
        let db = &app.db;
        match args.as_slice() {
            ["/servers"] if app.cfg.id.is_some() => return self.command(text).await,
            ["/servers"] => return self.server_menu().await,
            ["/alerts"] | ["/analyze", _] => return self.command(text).await,
            ["/select", host] if app.cfg.agents.contains_key(*host) => {
                sqlx::query("INSERT OR REPLACE INTO selections VALUES(?,?)")
                    .bind(admin)
                    .bind(host)
                    .execute(db)
                    .await?;
                return self
                    .menu(
                        &format!("Server aktif · {host}"),
                        &[&[("Menu", "/start"), ("Status", "/status")]],
                    )
                    .await;
            }
            ["/confirm" | "/cancel", id] => {
                let yes = args[0] == "/confirm";
                let Some(host) = app.confirm(origin, id, yes).await? else {
                    return Ok("Konfirmasi tidak berlaku.".into());
                };
                return Ok(format!(
                    "{host} · {}",
                    if yes {
                        "restart dijadwalkan"
                    } else {
                        "dibatalkan"
                    }
                ));
            }
            ["/usage"] => {
                let (count, tokens, unknown): (i64, i64, i64) = sqlx::query_as(
                    "SELECT COUNT(*),COALESCE(SUM(tokens),0),COUNT(*)-COUNT(tokens) FROM usage",
                )
                .fetch_one(db)
                .await?;
                return Ok(format!(
                    "{count} respons AI · {tokens} token dilaporkan · {unknown} tanpa data token"
                ));
            }
            ["/status", host]
                if app.cfg.id.as_deref() == Some(*host) || app.cfg.agents.contains_key(*host) =>
            {
                return self.command(text).await;
            }
            _ => {}
        }
        let host = if let Some(id) = &app.cfg.id {
            id.clone()
        } else {
            // Pilihan mesin disimpan terpisah untuk setiap admin.
            let selected: Option<String> =
                sqlx::query_scalar("SELECT host FROM selections WHERE admin=?")
                    .bind(admin)
                    .fetch_optional(db)
                    .await?;
            match selected.filter(|id| app.cfg.agents.contains_key(id)) {
                Some(id) => id,
                None if app.cfg.agents.len() == 1 => app.cfg.agents.keys().next().unwrap().clone(),
                None => return self.server_menu().await,
            }
        };
        #[cfg(feature = "security")]
        if matches!(
            args.as_slice(),
            ["/security" | "/cve" | "/critical"]
                | ["/cve" | "/critical", _]
                | ["/security", "history" | "resolved"]
        ) {
            return app.security_message(&host, &args).await;
        }
        let request = match args.as_slice() {
            ["/containers"] => Some(Command::Containers),
            ["/logs", name] => Some(Command::Logs(name)),
            ["/restart", name] => Some(Command::Restart(Target::Auto, name)),
            ["/restart", "container", name] => Some(Command::Restart(Target::Container, name)),
            ["/restart", "service", name] => Some(Command::Restart(Target::Service, name)),
            _ => None,
        };
        if let Some(request) = request {
            return match app.manage(origin, &host, request).await? {
                Managed::Message(text) => Ok(text),
                Managed::Ambiguous(name) => Ok(format!(
                    "Nama dipakai dua target. Pilih /restart service {name} atau /restart container {name}."
                )),
                Managed::Queued => Ok(format!(
                    "{host} · Log akan dikirim lewat chat pribadi. Pastikan kamu sudah membuka chat dengan bot."
                )),
                Managed::Confirm { id, target } => {
                    self.menu(
                        &format!(
                            "Restart {target} di {host}? Layanan akan terputus. Berlaku 60 detik."
                        ),
                        &[&[
                            ("Konfirmasi", &format!("/confirm {id}")),
                            ("Batal", &format!("/cancel {id}")),
                        ]],
                    )
                    .await
                }
            };
        }
        let status = self.command(&format!("/status {host}")).await?;
        let action = match args.as_slice() {
            ["/start" | "/menu"] => {
                return self
                    .menu(
                        &format!("Monrusy · {host}\n{status}"),
                        &[
                            &[("Resources", "/resources"), ("Services", "/services")],
                            &[("Containers", "/containers")],
                            &[("Alerts", "/alerts"), ("History", "/history")],
                            &[("AI", "/ai"), ("Settings", "/settings")],
                            &[("Refresh", "/start"), ("Servers", "/servers")],
                        ],
                    )
                    .await;
            }
            ["/resources"] => {
                return self
                    .menu(
                        &status,
                        &[
                            &[("CPU", "/cpu"), ("RAM", "/ram"), ("Top", "/top")],
                            &[
                                ("Disk", "/disk"),
                                ("Network", "/network"),
                                ("Uptime", "/uptime"),
                            ],
                        ],
                    )
                    .await;
            }
            ["/ai"] => {
                return self
                    .menu(
                        "Analisis sesuai permintaan. Gunakan /ask pertanyaan atau /analyze ID",
                        &[&[("Diagnosis AI", "/diagnose"), ("Usage", "/usage")]],
                    )
                    .await;
            }
            ["/settings"] => {
                return self
                    .menu(
                        &format!("{host} · /rules cpu 85 · /rules ram 90 · /rules disk 80"),
                        &[
                            &[("Rules", "/rules"), ("Audit", "/audit")],
                            &[("Mute 30m", "/mute 30m"), ("Unmute", "/unmute")],
                        ],
                    )
                    .await;
            }
            ["/status"] => return Ok(status),
            ["/cpu" | "/ram" | "/uptime"] => {
                let Some(sample) = app.history(&host, 1).await?.pop() else {
                    return Ok(status);
                };
                let m = sample.metrics;
                let line = match args[0] {
                    "/cpu" => format!("CPU {:.2}%", m.cpu),
                    "/ram" => format!("RAM {:.2}%", m.ram),
                    _ => format!("Uptime {}h {}m", m.uptime / 3600, m.uptime / 60 % 60),
                };
                return Ok(format!("{host} · {line} · {}s lalu", now() - sample.at));
            }
            ["/top"] => Action::Top,
            ["/disk"] => {
                // Gunakan sampel terukur agar proyeksi sama dengan dashboard.
                if let Some(s) = app
                    .history(&host, 1)
                    .await?
                    .pop()
                    .filter(|s| !s.metrics.volumes.is_empty())
                {
                    let rows = s
                        .metrics
                        .volumes
                        .iter()
                        .map(|v| v.report())
                        .collect::<Vec<_>>()
                        .join("\n");
                    return Ok(format!("{host} · sampel {}s lalu\n{rows}", now() - s.at));
                }
                Action::Disk
            }
            ["/network"] => Action::Network,
            ["/services"] => {
                if app.cfg.id.is_some() && app.cfg.services.enabled {
                    let rows=app.cfg.services.allowed.iter().filter(|s|s.len()<=47).take(24).map(|name|vec![
                        json!({"text":name,"callback_data":format!("/service {name}")}),
                        json!({"text":"Restart","callback_data":format!("/restart service {name}")})
                    ]).collect::<Vec<_>>();
                    if !rows.is_empty() {
                        self.api("sendMessage",json!({"chat_id":self.chat,"text":format!("Layanan · {host}"),"reply_markup":{"inline_keyboard":rows}})).await?;
                    }
                }
                Action::Services
            }
            ["/service", name] if monrusy_services::valid(name) => Action::Status(name.to_string()),
            ["/rules"] | ["/rules", _, _] | ["/mute", _] | ["/unmute"] => {
                return app.settings(admin, &host, &args).await;
            }
            ["/history"] => {
                let data = app.history(&host, 120).await?;
                if data.is_empty() {
                    return Ok(status);
                }
                let n = data.len() as f64;
                let cpu = data.iter().map(|s| s.metrics.cpu).sum::<f64>() / n;
                let ram = data.iter().map(|s| s.metrics.ram).sum::<f64>() / n;
                let peak = data.iter().map(|s| s.metrics.cpu).fold(0., f64::max);
                return Ok(format!(
                    "{host} · {n} sampel · rata-rata CPU {cpu:.1}% RAM {ram:.1}% · puncak CPU {peak:.1}%"
                ));
            }
            ["/incidents"] => {
                let lines = app
                    .incidents()
                    .await?
                    .into_iter()
                    .filter(|i| i.host == host)
                    .take(20)
                    .map(|i| {
                        format!(
                            "#{} {} · {}",
                            i.id,
                            i.kind,
                            if i.closed.is_none() { "aktif" } else { "pulih" }
                        )
                    })
                    .collect::<Vec<_>>();
                return Ok(format!(
                    "{host} · {} insiden terbaru\n{}",
                    lines.len(),
                    lines.join("\n")
                ));
            }
            ["/audit"] => {
                let lines:Vec<String>=sqlx::query_scalar("SELECT at||' · '||admin||' · '||event FROM audit WHERE host=? ORDER BY rowid DESC LIMIT 20").bind(&host).fetch_all(db).await?;
                return Ok(format!("Audit {host}\n{}", lines.join("\n")));
            }
            ["/diagnose"] => return app.ask(&host, "Diagnosis kondisi saat ini").await,
            ["/ask", q @ ..] if !q.is_empty() => return app.ask(&host, &q.join(" ")).await,
            _ => {
                let help = concat!(
                    "/start /servers /select ID /status /alerts /history /incidents ",
                    "/settings /services /service NAMA /restart NAMA /analyze ID /ask pertanyaan ",
                    "/containers /logs NAMA /restart container NAMA /restart service NAMA"
                );
                #[cfg(feature = "security")]
                if app.cfg.security.enabled {
                    return Ok(format!(
                        "{help} /security /cve /critical /security history /security resolved"
                    ));
                }
                return Ok(help.into());
            }
        };
        let service_list = matches!(&action, Action::Services);
        app.queue(origin, &host, action).await?;
        if service_list {
            return Ok(format!("{host} · /service NAMA · /restart NAMA"));
        }
        Ok(format!("{host} · permintaan diterima"))
    }
    /// Susun hasil perintah status, daftar mesin, insiden aktif, dan analisis.
    async fn command(&self, text: &str) -> Result<String> {
        let args: Vec<_> = text.split_whitespace().collect();
        let lines: Vec<String> = match args.as_slice() {
            ["/servers"] => self
                .app
                .hosts()
                .await?
                .iter()
                .map(|h| {
                    format!(
                        "{} · {}",
                        h.latest.metrics.id,
                        if h.online { "online" } else { "offline" }
                    )
                })
                .collect(),
            ["/status", name] => self
                .app
                .hosts()
                .await?
                .iter()
                .filter(|h| h.latest.metrics.id == *name)
                .map(|h| {
                    let m = &h.latest.metrics;
                    format!(
                        "{} {} · CPU {:.1}% · RAM {:.1}% · Disk {} · {} B/s · uptime {}s",
                        name,
                        if h.online { "online" } else { "offline" },
                        m.cpu,
                        m.ram,
                        m.disk.map(|d| format!("{d:.1}%")).unwrap_or("-".into()),
                        m.bytes_sec,
                        m.uptime
                    )
                })
                .collect(),
            ["/alerts"] => self
                .app
                .incidents()
                .await?
                .iter()
                .filter(|i| i.closed.is_none())
                .map(|i| format!("#{} {} {}", i.id, i.host, i.kind))
                .collect(),
            ["/analyze", id] => return self.app.analyze(id.parse()?).await,
            _ => return Ok("/servers · /status <server> · /alerts · /analyze <id>".into()),
        };
        Ok(if lines.is_empty() {
            "Tidak ada data.".into()
        } else {
            lines.join("\n")
        })
    }
}

/// Uji penyaringan chat dan pengirim serta penghapusan pesan terkirim.
#[tokio::test]
async fn chat_filter_and_delivery() -> Result<()> {
    let app = crate::tests::fixture().await;
    let mut m = crate::tests::metrics();
    m.disk = Some(99.);
    app.record(&m, now()).await?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let bot = Bot {
        app,
        chat: 42,
        base: format!("http://{}", listener.local_addr()?),
        client: reqwest::Client::new(),
    };
    let sent = Arc::new(Mutex::new(Vec::new()));
    let log = sent.clone();
    let mock = Router::new()
        .route(
            "/getUpdates",
            post(|| async {
                Json(json!({"ok":true,"result":[
                {"update_id":0,"message":{"from":{"id":42},"chat":{"id":7},"text":"/alerts"}},
                {"update_id":1,"message":{"from":{"id":7},"chat":{"id":42},"text":"/alerts"}},
                {"update_id":2,"message":{"from":{"id":42},"chat":{"id":42},"text":"/alerts"}}
                ]}))
            }),
        )
        .route(
            "/sendMessage",
            post(move |Json(body): Json<Value>| {
                let log = log.clone();
                async move {
                    log.lock().await.push(body);
                    Json(json!({"ok":true}))
                }
            }),
        );
    tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
    let mut offset = 0;
    bot.poll(&mut offset).await?;
    assert_eq!(offset, 3);
    assert!(bot.notify().await?);
    assert!(!bot.notify().await?);
    let msgs = sent.lock().await;
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[0]["text"], "#1 node0 Disk");
    assert_eq!(msgs[1]["chat_id"], 42);
    assert!(msgs[1]["text"].as_str().unwrap().contains("ALERT #1"));
    assert!(bot.command("/servers").await?.contains("node0"));
    assert!(bot.command("/status node0").await?.contains("99.0%"));
    Ok(())
}

/// Uji tombol menu, daftar izin, dan konfirmasi sekali pakai.
#[tokio::test]
async fn menu_and_private_confirmation() -> Result<()> {
    let mut app = crate::tests::fixture().await;
    let cfg = &mut Arc::get_mut(&mut app).unwrap().cfg;
    cfg.id = Some("node0".into());
    cfg.services.enabled = true;
    cfg.services.allowed = vec!["demo".into()];
    app.record(&crate::tests::metrics(), now()).await?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let bot = Bot {
        app,
        chat: 42,
        base: format!("http://{}", listener.local_addr()?),
        client: reqwest::Client::new(),
    };
    let (send, mut recv) = tokio::sync::mpsc::channel(4);
    let mock = Router::new().route(
        "/sendMessage",
        post(move |Json(payload): Json<Value>| async move {
            send.send(payload).await.unwrap();
            Json(json!({"ok":true}))
        }),
    );
    tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
    bot.handle(42, "/start").await?;
    assert_eq!(
        recv.recv().await.unwrap()["reply_markup"]["inline_keyboard"][0][1]["callback_data"],
        "/services"
    );
    assert!(
        bot.handle(42, "/restart denied")
            .await?
            .contains("tidak diizinkan")
    );
    bot.handle(42, "/restart demo").await?;
    let msg = recv.recv().await.unwrap();
    let cb = msg["reply_markup"]["inline_keyboard"][0][0]["callback_data"]
        .as_str()
        .unwrap();
    assert!(bot.handle(7, cb).await?.contains("tidak berlaku"));
    assert!(bot.app.take("node0").await?.is_none());
    assert!(bot.handle(42, cb).await?.contains("dijadwalkan"));
    assert!(bot.handle(42, cb).await?.contains("tidak berlaku"));
    assert!(matches!(bot.app.take("node0").await?.unwrap().action,Action::Restart(n) if n=="demo"));
    Ok(())
}

/// Pastikan log dari grup hanya dikirim ke admin peminta dan tidak masuk audit.
#[tokio::test]
async fn private_container_logs() -> Result<()> {
    let mut app = crate::tests::fixture().await;
    let cfg = &mut Arc::get_mut(&mut app).unwrap().cfg;
    cfg.id = Some("node0".into());
    cfg.telegram = Some(Telegram {
        enabled: true,
        admin_ids: vec![42],
        chat_id: Some(-900),
        token_env: None,
    });
    cfg.docker.enabled = true;
    cfg.docker.logs_allowed.push("web".into());
    let mut m = crate::tests::metrics();
    m.containers = Some(vec![crate::tests::web_container()]);
    app.record(&m, now()).await?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let bot = Bot {
        app,
        chat: -900,
        base: format!("http://{}", listener.local_addr()?),
        client: reqwest::Client::new(),
    };
    let (send, mut recv) = tokio::sync::mpsc::channel(1);
    let mock = Router::new().route(
        "/sendMessage",
        post(move |Json(payload): Json<Value>| async move {
            send.send(payload).await.unwrap();
            Json(json!({"ok":true}))
        }),
    );
    tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
    assert!(
        bot.handle(42, "/containers")
            .await?
            .contains("web · running")
    );
    assert!(
        bot.handle(42, "/restart web")
            .await?
            .contains("tidak diizinkan")
    );
    assert!(bot.handle(42, "/logs web").await?.contains("pribadi"));
    let task = bot.app.take("node0").await?.unwrap();
    assert!(matches!(task.action, Action::ContainerLogs { .. }));
    bot.app
        .finish(
            "node0",
            Report {
                id: task.id,
                result: "sensitive-line".into(),
            },
        )
        .await?;
    assert!(!bot.handle(42, "/audit").await?.contains("sensitive-line"));
    assert!(bot.notify().await?);
    let msg = recv.recv().await.unwrap();
    assert_eq!(msg["chat_id"], 42);
    assert_eq!(msg["protect_content"], true);
    assert_eq!(msg["link_preview_options"]["is_disabled"], true);
    assert!(msg["text"].as_str().unwrap().contains("sensitive-line"));
    assert!(!bot.notify().await?);
    Ok(())
}
