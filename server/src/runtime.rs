use super::*;
use std::io::{self, Write};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Telegram {
    pub enabled: bool,
    pub token_env: Option<String>,
    #[serde(default)]
    pub admin_ids: Vec<i64>,
    pub chat_id: Option<i64>,
}
enum Mode {
    Node(monrusy_agent::Config),
    Monitor(Box<Config>),
}
fn parse(text: &str) -> Result<Mode> {
    let mut t: toml::Table = toml::from_str(text)?;
    let mode = t
        .remove("mode")
        .map(|v| v.try_into::<String>())
        .transpose()?
        .unwrap_or_else(|| {
            if t.contains_key("server") {
                "connect"
            } else if t.contains_key("agents") {
                "gateway"
            } else {
                "standalone"
            }
            .into()
        });
    match mode.as_str() {
        "connect" => return Ok(Mode::Node(t.try_into()?)),
        "gateway" => {
            ensure!(!t.contains_key("id"), "gateway does not use id");
        }
        "standalone" => {
            ensure!(
                t.contains_key("id") && !t.contains_key("server"),
                "standalone needs id, no server"
            );
        }
        _ => anyhow::bail!("mode: standalone, connect, gateway"),
    }
    let mut enabled = t.contains_key("model");
    if let Some(ai) = t.remove("ai") {
        let mut ai = ai.try_into::<toml::Table>()?;
        enabled = ai
            .remove("enabled")
            .map(|v| v.try_into::<bool>())
            .transpose()?
            .unwrap_or(false);
        for (k, v) in ai {
            ensure!(
                matches!(
                    k.as_str(),
                    "provider"
                        | "model"
                        | "provider_name"
                        | "api_base_url"
                        | "ollama_url"
                        | "api_key_env"
                ) && !t.contains_key(&k),
                "invalid or duplicate ai option"
            );
            t.insert(k, v);
        }
    }
    t.insert("ai_enabled".into(), enabled.into());
    t.entry("model").or_insert("qwen2.5:3b".into());
    t.entry("database")
        .or_insert("sqlite://monrusy-local.db?mode=rwc".into());
    Ok(Mode::Monitor(Box::new(t.try_into()?)))
}
pub async fn start(path: &str) -> Result<()> {
    match parse(&std::fs::read_to_string(path)?)? {
        Mode::Node(node) => monrusy_agent::connect(node).await,
        Mode::Monitor(cfg) => launch(*cfg, false).await,
    }
}
fn ask(question: &str) -> Result<String> {
    print!("{question} ");
    io::stdout().flush()?;
    let mut value = String::new();
    io::stdin().read_line(&mut value)?;
    Ok(value.trim().to_owned())
}
fn init(path: &str) -> Result<()> {
    let mode = match ask("1 Standalone [default] / 2 Connect / 3 Gateway")?.as_str() {
        "" | "1" => "standalone",
        "2" => "connect",
        "3" => "gateway",
        _ => anyhow::bail!("pilih 1–3"),
    };
    let mut t: toml::Table = toml::from_str(match mode {
        "connect" => include_str!("../../agent.example.toml"),
        "gateway" => include_str!("../../server.example.toml"),
        _ => include_str!("../../monrusy.example.toml"),
    })?;
    t.insert("mode".into(), mode.into());
    let mut id = ask("ID mesin pertama [node01]")?;
    if id.is_empty() {
        id = "node01".into()
    }
    ensure!(valid_id(&id), "ID tidak valid");
    if mode == "gateway" {
        t["agents"] = toml::Value::Table(toml::Table::from_iter([(id, "NODE01_TOKEN".into())]));
        println!("Set MONRUSY_ADMIN dan NODE01_TOKEN");
    } else {
        t.insert("id".into(), id.into());
    }
    if mode == "connect" {
        let url = ask("Origin HTTPS gateway")?;
        monrusy_agent::destination(&url)?;
        t.insert("server".into(), url.into());
        println!("Set MONRUSY_TOKEN");
    } else {
        let admin = ask("Telegram user ID untuk chat privat [kosong = nonaktif]")?;
        let mut tg = toml::Table::new();
        tg.insert("enabled".into(), (!admin.is_empty()).into());
        if !admin.is_empty() {
            let id = admin.parse::<i64>()?;
            ensure!(id > 0, "ID invalid");
            tg.insert("admin_ids".into(), toml::Value::Array(vec![id.into()]));
            println!("Set TELEGRAM_BOT_TOKEN");
        }
        t.insert("telegram".into(), tg.into());
        let enabled = ask("Aktifkan AI sesuai permintaan? [y/N]")? == "y";
        if mode == "gateway" {
            let mut ai = toml::Table::new();
            for key in ["model", "provider", "ollama_url"] {
                ai.insert(key.into(), t.remove(key).unwrap());
            }
            t.insert("ai".into(), ai.into());
        }
        t["ai"]
            .as_table_mut()
            .unwrap()
            .insert("enabled".into(), enabled.into());
    }
    if mode != "gateway" {
        let names = ask("Layanan yang diizinkan, pisahkan dengan koma [kosong = nonaktif]")?;
        let mut services = toml::Table::new();
        let mut allowed = Vec::new();
        for n in names.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            ensure!(monrusy_services::valid(n), "invalid service");
            allowed.push(n.into());
        }
        services.insert("enabled".into(), (!allowed.is_empty()).into());
        services.insert("allowed".into(), toml::Value::Array(allowed));
        t.insert("services".into(), services.into());
    }
    let data = toml::to_string_pretty(&t)?;
    parse(&data)?;
    std::fs::File::create_new(path)?.write_all(data.as_bytes())?;
    println!("Tersimpan di {path}");
    Ok(())
}
pub async fn cli() -> Result<()> {
    let args: Vec<_> = env::args().collect();
    let path = args.get(2).map(String::as_str).unwrap_or("monrusy.toml");
    match args.get(1).map(String::as_str) {
        Some("version" | "--version") => println!("Monrusy 0.2.0"),
        Some("init") => init(path)?,
        Some("start") => start(path).await?,
        Some(op @ ("doctor" | "status")) => match parse(&std::fs::read_to_string(path)?)? {
            Mode::Node(node) if op == "status" => monrusy_agent::status(&node).await?,
            Mode::Node(node) => monrusy_agent::diagnose(&node)?,
            Mode::Monitor(cfg) if op == "doctor" => launch(*cfg, true).await?,
            Mode::Monitor(cfg) => {
                let db = store::open(&cfg.database).await?;
                let rows: Vec<(String, i64)> = sqlx::query_as("SELECT id,last FROM hosts")
                    .fetch_all(&db)
                    .await?;
                if rows.is_empty() {
                    println!("Belum ada sampel")
                }
                for (id, t) in rows {
                    println!("{id} · sampel terakhir {} detik lalu", now() - t)
                }
            }
        },
        _ => println!("monrusy init|start|status|doctor|version [config.toml]"),
    }
    Ok(())
}

#[test]
fn new_and_legacy_modes() -> Result<()> {
    let Mode::Monitor(cfg) = parse("id='local'")? else {
        panic!()
    };
    assert_eq!(cfg.id.as_deref(), Some("local"));
    assert!(!cfg.ai_enabled);
    assert!(matches!(
        parse(include_str!("../../agent.example.toml"))?,
        Mode::Node(_)
    ));
    let Mode::Monitor(cfg) = parse(include_str!("../../server.example.toml"))? else {
        panic!()
    };
    assert!(cfg.id.is_none() && cfg.ai_enabled);
    assert!(parse("mode='standalone'\nid='foo'\nserver='https://test'").is_err());
    Ok(())
}

/// Read-only monitoring data.
pub enum ViewSource {
    Local(String),
    Archive(Archive),
}

pub struct Archive {
    app: Box<App>,
    pub standalone: bool,
}

pub struct Snapshot {
    pub hosts: Vec<String>,
    pub selected: String,
    pub online: bool,
    pub samples: Vec<Sample>,
    pub incidents: Vec<Incident>,
    pub active: i64,
}

pub fn view_source(path: &str) -> Result<ViewSource> {
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    let cfg = match parse(&std::fs::read_to_string(path)?)? {
        Mode::Node(node) => return Ok(ViewSource::Local(node.id().to_owned())),
        Mode::Monitor(cfg) => *cfg,
    };
    let options = cfg
        .database
        .parse::<SqliteConnectOptions>()?
        .create_if_missing(false)
        .read_only(true)
        .busy_timeout(Duration::from_millis(250));
    let db = SqlitePoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(1))
        .connect_lazy_with(options);
    Ok(ViewSource::Archive(Archive {
        standalone: cfg.id.is_some(),
        app: Box::new(App {
            cfg,
            db,
            admin: String::new(),
            ai: Mutex::new(()),
        }),
    }))
}

impl Archive {
    pub async fn close(self) {
        self.app.db.close().await;
    }

    pub async fn snapshot(&self, preferred: &str) -> Result<Snapshot> {
        let cfg = &self.app.cfg;
        let mut hosts: Vec<_> = cfg.id.iter().chain(cfg.agents.keys()).cloned().collect();
        hosts.sort();
        let selected = hosts
            .iter()
            .find(|s| s.as_str() == preferred)
            .or(hosts.first())
            .ok_or_else(|| anyhow::anyhow!("Tidak ada mesin"))?
            .clone();
        let samples = self.app.history(&selected, 120).await?;
        let stale = if self.standalone {
            cfg.rules
                .offline_seconds
                .max(3 * cfg.monitoring.interval_seconds as i64)
        } else {
            cfg.rules.offline_seconds
        };
        let online = samples.last().is_some_and(|s| now() - s.at < stale);
        let rows:Vec<(i64,String,i64,Option<i64>)>=sqlx::query_as(
            "SELECT id,kind,opened,closed FROM incidents WHERE host=? ORDER BY closed IS NULL DESC,id DESC LIMIT 120")
            .bind(&selected).fetch_all(&self.app.db).await?;
        let active =
            sqlx::query_scalar("SELECT COUNT(*) FROM incidents WHERE host=? AND closed IS NULL")
                .bind(&selected)
                .fetch_one(&self.app.db)
                .await?;
        let incidents = rows
            .into_iter()
            .map(|(id, kind, opened, closed)| Incident {
                id,
                host: selected.clone(),
                kind,
                opened,
                closed,
            })
            .collect();
        Ok(Snapshot {
            hosts,
            selected,
            online,
            samples,
            incidents,
            active,
        })
    }
}
