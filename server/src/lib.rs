//! Runtime pemantauan mandiri dan gateway HTTP Monrusy.

use anyhow::{Result, ensure};
use axum::{
    Json, Router,
    extract::{Path, Request, State},
    http::{HeaderMap, StatusCode as Code},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use monrusy_common::{Metrics, valid_id};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::SqlitePool;
use std::{
    collections::{HashMap, HashSet},
    env,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;
use tokio::sync::Mutex;
/// Analisis sesuai permintaan dan cache jawaban.
mod ai;
mod ai_tools;
/// Deteksi statistik bersama untuk layanan dan terminal.
mod anomaly;
pub use anomaly::{Detector, Reading};
/// Aturan dan penyimpanan container Docker.
mod containers;
/// Halaman web privat untuk gateway.
mod dashboard;
/// Proyeksi ruang disk untuk layanan dan terminal lokal.
mod forecast;
pub use forecast::DiskTrends;
/// Perintah lintas channel dan pengiriman hasil privat.
mod management;
/// Pembacaan konfigurasi dan pemilihan mode.
mod runtime;
#[cfg(feature = "security")]
pub mod security;
/// Penyimpanan metrik dan evaluasi aturan.
mod store;
/// Siklus tugas administratif dan hasilnya.
mod tasks;
/// Perintah bot dan pengiriman notifikasi.
mod telegram;
use monrusy_common::{Action, Report, Task};
use runtime::Telegram;
pub use runtime::{Archive, Snapshot, TerminalAi, ViewSource, cli, init, start, view_source};
use store::*;
pub use store::{Incident, Sample};

/// Pengaturan runtime setelah konfigurasi lama atau baru dinormalisasi.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    id: Option<String>,
    telegram: Option<Telegram>,
    #[serde(default)]
    monitoring: monrusy_agent::Monitoring,
    #[serde(default)]
    docker: monrusy_agent::DockerConfig,
    #[serde(default)]
    security: monrusy_agent::security::Config,
    #[serde(default)]
    services: monrusy_services::Services,
    #[serde(default = "legacy_ai")]
    ai_enabled: bool,
    #[serde(default)]
    tools: bool,
    #[serde(default)]
    logs: std::collections::BTreeMap<String, std::path::PathBuf>,
    database: String,
    model: String,
    #[serde(default = "ai::local_url")]
    ollama_url: String,
    #[serde(default)]
    provider: ai::Provider,
    api_base_url: Option<String>,
    provider_name: Option<String>,
    api_key_env: Option<String>,
    #[serde(skip)]
    api_key: Option<String>,
    #[serde(default)]
    agents: HashMap<String, String>,
    #[serde(default)]
    rules: Rules,
    #[serde(default = "port")]
    port: u16,
}

/// Nilai bawaan untuk konfigurasi server lama.
fn legacy_ai() -> bool {
    true
}

/// Port HTTP lokal bawaan gateway.
fn port() -> u16 {
    8080
}

/// Status bersama untuk database, konfigurasi, autentikasi, dan akses AI.
struct App {
    /// Koneksi SQLite bersama.
    db: SqlitePool,
    /// Konfigurasi aktif dan kredensial saat proses berjalan.
    cfg: Config,
    /// Nilai header Basic yang diharapkan gateway.
    admin: String,
    /// Kunci untuk mencegah permintaan model ganda saat cache kosong.
    ai: Mutex<()>,
}

/// Referensi aplikasi yang dibagikan antarpekerja asinkron.
type Shared = Arc<App>;
/// Waktu Unix dalam detik untuk pencatatan dan evaluasi aturan.
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

/// Bandingkan header otorisasi dengan kredensial yang diharapkan.
fn authorized(h: &HeaderMap, expected: &str) -> bool {
    h.get("authorization")
        .is_some_and(|v| bool::from(v.as_bytes().ct_eq(expected.as_bytes())))
}

/// Periksa autentikasi dashboard dan header tambahan pada permintaan POST.
async fn admin(State(app): State<Shared>, req: Request, next: Next) -> Response {
    if !authorized(req.headers(), &app.admin) {
        return (
            Code::UNAUTHORIZED,
            [("www-authenticate", "Basic realm=\"Monrusy\"")],
        )
            .into_response();
    }
    if req.method() == "POST" && !req.headers().contains_key("x-monrusy") {
        return Code::FORBIDDEN.into_response();
    }
    let mut res = next.run(req).await;
    res.headers_mut()
        .insert("cache-control", "no-store".parse().unwrap());
    res.headers_mut()
        .insert("x-frame-options", "DENY".parse().unwrap());
    res
}

/// Catat penyebab galat di server dan kirim status 500 tanpa detail internal.
fn internal(e: anyhow::Error) -> Code {
    eprintln!("{e}");
    Code::INTERNAL_SERVER_ERROR
}

/// Cocokkan token dengan ID mesin lalu simpan sampel yang valid.
async fn ingest(
    State(app): State<Shared>,
    h: HeaderMap,
    Json(m): Json<Metrics>,
) -> Result<Code, Code> {
    let token = app.cfg.agents.get(&m.id).ok_or(Code::UNAUTHORIZED)?;
    if !authorized(&h, &format!("Bearer {token}")) {
        return Err(Code::UNAUTHORIZED);
    }
    if !m.valid() {
        return Err(Code::BAD_REQUEST);
    }
    app.record(&m, now()).await.map_err(internal)?;
    Ok(Code::NO_CONTENT)
}

/// Sajikan jawaban sebagai teks HTML yang di-escape untuk HTMX atau JSON untuk API.
async fn analyze(State(app): State<Shared>, Path(id): Path<i64>, headers: HeaderMap) -> Response {
    let answer = match app.analyze(id).await {
        Ok(s) => s,
        Err(e)
            if matches!(
                e.downcast_ref::<sqlx::Error>(),
                Some(sqlx::Error::RowNotFound)
            ) =>
        {
            return Code::NOT_FOUND.into_response();
        }
        Err(_) => {
            if headers.contains_key("hx-request") {
                return Html("Analisis tidak tersedia. Periksa provider, model, dan kunci API.")
                    .into_response();
            }
            return Code::SERVICE_UNAVAILABLE.into_response();
        }
    };
    if headers.contains_key("hx-request") {
        Html(
            askama::filters::escape(&answer, askama::filters::Html)
                .unwrap()
                .to_string(),
        )
        .into_response()
    } else {
        Json(json!({"analysis":answer})).into_response()
    }
}

/// Pisahkan rute admin dari rute agen yang memeriksa token per mesin.
fn router(app: Shared) -> Router {
    let routes =
        Router::new()
            .route("/", get(dashboard::page))
            .route(
                "/htmx.js",
                get(|| async {
                    (
                        [("content-type", "text/javascript")],
                        include_str!("../htmx.min.js"),
                    )
                }),
            )
            .route(
                "/api/v1/servers",
                get(|State(a): State<Shared>| async move {
                    a.hosts().await.map(Json).map_err(internal)
                }),
            )
            .route(
                "/api/v1/servers/{id}/metrics",
                get(
                    |State(a): State<Shared>, Path(id): Path<String>| async move {
                        a.history(&id, 40320).await.map(Json).map_err(internal)
                    },
                ),
            )
            .route(
                "/api/v1/incidents",
                get(|State(a): State<Shared>| async move {
                    a.incidents().await.map(Json).map_err(internal)
                }),
            )
            .route("/api/v1/incidents/{id}/analyze", post(analyze))
            .route_layer(middleware::from_fn_with_state(app.clone(), admin))
            .route("/api/v1/agents/{host}/status", get(tasks::status))
            .route("/api/v1/tasks/{host}", post(tasks::claim))
            .route("/api/v1/tasks/{host}/result", post(tasks::result))
            .route("/api/v1/metrics", post(ingest));
    #[cfg(feature = "security")]
    let routes = routes.route("/api/v1/security/{host}", post(security::ingest));
    routes.with_state(app)
}

/// Validasi konfigurasi, buka SQLite, lalu jalankan pengumpul lokal atau gateway.
async fn launch(mut cfg: Config, doctor: bool) -> Result<()> {
    let local = cfg.id.clone();
    monrusy_agent::security::check(&cfg.security, local.is_none(), doctor)?;
    let m = &cfg.monitoring;
    ensure!(
        (1..=365).contains(&m.retention_days) && (1..=3600).contains(&m.interval_seconds),
        "invalid monitoring"
    );
    ensure!(
        cfg.services
            .allowed
            .iter()
            .all(|n| monrusy_services::valid(n)),
        "invalid service name"
    );
    cfg.api_key = cfg.key_name().and_then(|name| env::var(name).ok());
    if cfg.ai_enabled
        && let Err(e) = cfg.check_ai()
    {
        if doctor {
            return Err(e);
        }
        eprintln!("AI unavailable: {e}");
    }
    let admin = if let Some(id) = &local {
        ensure!(
            valid_id(id) && cfg.agents.is_empty(),
            "invalid standalone id or agents"
        );
        String::new()
    } else {
        let password = env::var("MONRUSY_ADMIN")?;
        ensure!(
            password.len() >= 16 && !cfg.agents.is_empty(),
            "Set a strong admin password and configure agents"
        );
        // Kata sandi admin dan setiap token agen harus berbeda.
        let mut used = HashSet::from([password.clone()]);
        for (id, name) in &mut cfg.agents {
            let secret = env::var(&*name)?;
            ensure!(
                valid_id(id) && secret.len() >= 16 && used.insert(secret.clone()),
                "invalid ID or weak/duplicate key"
            );
            *name = secret;
        }
        format!("Basic {}", STANDARD.encode(format!("admin:{password}")))
    };
    let r = &cfg.rules;
    containers::validate(&r.containers)?;
    ensure!(
        [r.cpu, r.ram, r.disk]
            .iter()
            .all(|x| (0.0..=100.).contains(x))
            && r.disk_forecast_days <= 365
            && r.sigma.is_finite()
            && r.sigma > 0.
            && r.offline_seconds > 15
            && r.cpu_seconds >= 0
            && r.ram_seconds >= 0,
        "invalid rules"
    );
    if doctor {
        if local.is_some() {
            cfg.docker.diagnose().await?;
        } else {
            println!("Gateway · check Docker socket access on each agent");
        }
    }
    if local.is_some() {
        cfg.rules.offline_seconds = cfg.rules.offline_seconds.max(3 * m.interval_seconds as i64);
    }
    let db = open(&cfg.database).await?;
    let port = cfg.port;
    let app = Arc::new(App {
        db,
        cfg,
        ai: Mutex::new(()),
        admin,
    });
    telegram::start(app.clone(), doctor)?;
    if doctor {
        println!("Configuration and SQLite checks passed");
        return Ok(());
    }
    // Hanya gateway yang membuka port HTTP.
    let listener = if local.is_none() {
        Some(tokio::net::TcpListener::bind(("127.0.0.1", port)).await?)
    } else {
        None
    };
    let monitor = app.clone();
    tokio::spawn(async move {
        loop {
            if let Err(e) = monitor.sweep(now()).await {
                eprintln!("{e}")
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });
    if let Some(id) = local {
        #[cfg(feature = "security")]
        if app.cfg.security.enabled {
            security::start(app.clone(), id.clone());
        }
        let worker = app.clone();
        let host = id.clone();
        tokio::spawn(async move {
            loop {
                if let Err(e) = worker.local_worker(&host).await {
                    eprintln!("Service: {e}")
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
        eprintln!("Standalone · {id}");
        let mut samples = monrusy_agent::collect_with_docker(
            id,
            app.cfg.monitoring.interval_seconds,
            app.cfg.docker.clone(),
        );
        while let Some(sample) = samples.recv().await {
            if let Err(e) = app.record(&sample, now()).await {
                eprintln!("Sample: {e}")
            }
        }
        anyhow::bail!("collector stopped")
    }
    axum::serve(listener.expect("gateway listener"), router(app)).await?;
    Ok(())
}

/// Pengujian alur monitoring dan integrasi antarprogram.
#[cfg(test)]
mod tests;
