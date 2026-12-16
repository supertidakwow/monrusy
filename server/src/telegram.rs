use super::*;
use serde_json::Value;

struct Bot {
    app: Shared,
    client: reqwest::Client,
    base: String,
    chat: i64,
}
pub fn start(app: Shared) -> Result<()> {
    let Ok(token) = env::var("TELEGRAM_BOT_TOKEN") else {
        return Ok(());
    };
    let chat = env::var("TELEGRAM_CHAT_ID")?.parse()?;
    let bot = Arc::new(Bot {
        app,
        client: reqwest::Client::builder()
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
    async fn send(&self, msg: &str) -> Result<()> {
        let chars: Vec<_> = msg.chars().collect();
        for part in chars.chunks(3500) {
            self.api(
                "sendMessage",
                json!({"chat_id":self.chat,"text":part.iter().collect::<String>()}),
            )
            .await?;
        }
        Ok(())
    }
    async fn notify(&self) -> Result<bool> {
        let next: Option<(i64, String)> =
            sqlx::query_as("SELECT rowid,message FROM notifications ORDER BY rowid LIMIT 1")
                .fetch_optional(&self.app.db)
                .await?;
        let Some((id, msg)) = next else {
            return Ok(false);
        };
        self.send(&msg).await?;
        sqlx::query("DELETE FROM notifications WHERE rowid=?")
            .bind(id)
            .execute(&self.app.db)
            .await?;
        Ok(true)
    }
    async fn poll(&self, offset: &mut i64) -> Result<()> {
        let updates = self
            .api(
                "getUpdates",
                json!({"offset":offset,"timeout":25,"allowed_updates":["message"]}),
            )
            .await?;
        for u in updates["result"].as_array().unwrap_or(&vec![]) {
            *offset = u["update_id"].as_i64().unwrap_or_default() + 1;
            let msg = &u["message"];
            if msg["chat"]["id"] != self.chat {
                continue;
            }
            if let Some(text) = msg["text"].as_str() {
                let response = self
                    .command(text)
                    .await
                    .unwrap_or_else(|_| "Analisis atau data tidak tersedia.".into());
                self.send(&response).await?;
            }
        }
        Ok(())
    }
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
                {"update_id":1,"message":{"chat":{"id":7},"text":"/analyze 1"}},
                {"update_id":2,"message":{"chat":{"id":42},"text":"/alerts"}}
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
