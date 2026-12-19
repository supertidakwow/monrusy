//! Pengujian integrasi dengan SQLite di memori dan provider tiruan.

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

/// Siapkan gateway dengan 50 identitas agen uji.
pub(super) async fn fixture() -> Shared {
    let mut cfg: Config = toml::from_str(include_str!("../../server.example.toml")).unwrap();
    cfg.agents = (0..50)
        .map(|i| (format!("node{i}"), format!("test-key-{i}")))
        .collect();
    Arc::new(App {
        cfg,
        admin: format!("Basic {}", STANDARD.encode("admin:test")),
        db: open("sqlite::memory:").await.unwrap(),
        ai: Mutex::new(()),
    })
}

/// Buat sampel dasar untuk simulasi aturan.
pub(super) fn metrics() -> Metrics {
    Metrics {
        id: "node0".into(),
        os: "linux".into(),
        cpu: 95.,
        ram: 93.,
        disk: Some(50.),
        volumes: vec![],
        containers: None,
        bytes_sec: 200,
        uptime: 100,
    }
}

/// Uji durasi, lonjakan trafik, status offline, pemulihan, dan retensi.
#[tokio::test]
async fn durations_spike_offline_recovery_and_expiry() -> Result<()> {
    let app = fixture().await;
    let mut m = metrics();
    for i in 0..=20 {
        app.record(&m, 15 * i).await?;
        assert_eq!(
            app.incidents().await?.len(),
            usize::from(i >= 12) + usize::from(i >= 20)
        );
    }
    m.bytes_sec = 1_000_000;
    app.record(&m, 315).await?;
    assert_eq!(app.incidents().await?.len(), 3);
    app.sweep(374).await?;
    assert_eq!(app.incidents().await?.len(), 3);
    app.sweep(375).await?;
    app.sweep(380).await?;
    assert_eq!(app.incidents().await?.len(), 4);
    m.cpu = 20.;
    m.ram = 30.;
    app.record(&m, 390).await?;
    assert!(app.incidents().await?.iter().all(|i| i.closed == Some(390)));
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM notifications")
        .fetch_one(&app.db)
        .await?;
    assert_eq!(count, 8);
    app.sweep(604800 + 391).await?;
    assert!(app.history("node0", 100).await?.is_empty());
    Ok(())
}

/// Uji 50 agen dan pastikan hanya permintaan eksplisit yang memanggil AI.
#[tokio::test]
async fn fleet_and_explicit_ai_only() -> Result<()> {
    let mut app = fixture().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    Arc::get_mut(&mut app).unwrap().cfg.ollama_url = format!("http://{}", listener.local_addr()?);
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    let fake=Router::new().route("/api/chat",post(move|Json(v):Json<serde_json::Value>|async move{
 counter.fetch_add(1,SeqCst);
 assert_eq!(v["options"]["num_predict"],256);
 assert_eq!(v["options"]["num_ctx"],2048);
 assert!(v["messages"].to_string().contains("Disk"));
 Json(json!({"model":"test","created_at":"2025-01-01T00:00:00Z","done":true,"message":{"role":"assistant","content":"Disk penuh"}}))
 }));
    let ollama = tokio::spawn(async move { axum::serve(listener, fake).await.unwrap() });
    let web = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let base = format!("http://{}/api/v1", web.local_addr()?);
    let api = router(app.clone());
    tokio::spawn(async move { axum::serve(web, api).await.unwrap() });
    let c = reqwest::Client::new();
    let post_metric = |i| {
        c.post(format!("{base}/metrics"))
            .bearer_auth(format!("test-key-{i}"))
    };
    let mut m = metrics();
    m.disk = Some(98.);
    assert_eq!(post_metric(1).json(&m).send().await?.status(), 401);
    m.cpu = 102.;
    assert_eq!(post_metric(0).json(&m).send().await?.status(), 400);
    m.cpu = 10.;
    let mut tasks = tokio::task::JoinSet::new();
    for i in 0..50 {
        m.id = format!("node{i}");
        let req = post_metric(i).json(&m);
        tasks.spawn(async move { assert_eq!(req.send().await.unwrap().status(), 204) });
    }
    while let Some(done) = tasks.join_next().await {
        done?
    }
    assert_eq!(post_metric(49).json(&m).send().await?.status(), 204);
    assert_eq!(app.hosts().await?.len(), 50);
    assert_eq!(app.incidents().await?.len(), 50);
    assert_eq!(c.get(format!("{base}/servers")).send().await?.status(), 401);
    assert_eq!(calls.load(SeqCst), 0);
    let analyze = |id| {
        c.post(format!("{base}/incidents/{id}/analyze"))
            .basic_auth("admin", Some("test"))
    };
    assert_eq!(analyze(1).send().await?.status(), 403);
    for _ in 0..2 {
        let res = analyze(1).header("X-Monrusy", "1").send().await?;
        assert_eq!(res.status(), 200);
        assert!(res.text().await?.contains("Disk penuh"));
    }
    assert_eq!(calls.load(SeqCst), 1);
    ollama.abort();
    let _ = ollama.await;
    assert_eq!(
        analyze(2).header("X-Monrusy", "1").send().await?.status(),
        503
    );
    assert_eq!(post_metric(49).json(&m).send().await?.status(), 204);
    Ok(())
}

/// Periksa autentikasi, penyamaran ID mesin, cache model, dan pencatatan token.
#[tokio::test]
async fn cloud_key_privacy_and_model_cache() -> Result<()> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let mut app = fixture().await;
    let cfg = &mut Arc::get_mut(&mut app).unwrap().cfg;
    cfg.provider = ai::Provider::Compatible;
    cfg.model = "test-a".into();
    cfg.api_base_url = Some(format!("http://{}/v1/", listener.local_addr()?));
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    let fake=Router::new().route("/v1/chat/completions",post(move|h:HeaderMap,Json(v):Json<serde_json::Value>|async move{
        counter.fetch_add(1,SeqCst);
        assert_eq!(h["authorization"],"Bearer fake-test-key");
        assert_eq!(v["max_tokens"],256);
        let body=v.to_string();
        assert!(!body.contains("/private-mount"));
        assert!(!body.contains("node0") && !body.contains("fake-test-key"));
        assert!(body.contains("Disk"));
        Json(json!({"id":"1","object":"chat.completion","usage":{"prompt_tokens":10,"total_tokens":15},"created":1,"model":v["model"],
        "choices":[{"index":0,"message":{"role":"assistant","content":v["model"]},"finish_reason":"stop"}]}))
    }));
    tokio::spawn(async move { axum::serve(listener, fake).await.unwrap() });
    let mut sample = metrics();
    sample.disk = Some(99.);
    sample.volumes.push(monrusy_common::Volume {
        forecast: None,
        mount: "/private-mount".into(),
        total: 100,
        free: 1,
    });
    app.record(&sample, now()).await?;
    assert!(app.analyze(1).await.is_err());
    assert_eq!(calls.load(SeqCst), 0);
    Arc::get_mut(&mut app).unwrap().cfg.api_key = Some("fake-test-key".into());
    assert_eq!(app.analyze(1).await?, "test-a");
    assert_eq!(app.analyze(1).await?, "test-a");
    Arc::get_mut(&mut app).unwrap().cfg.model = "test-b".into();
    assert_eq!(app.analyze(1).await?, "test-b");
    assert_eq!(app.ask("node0", "Disk?").await?, "test-b");
    assert_eq!(app.ask("node0", "Disk?").await?, "test-b");
    assert_eq!(calls.load(SeqCst), 3);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT SUM(tokens) FROM usage")
            .fetch_one(&app.db)
            .await?,
        45
    );
    Ok(())
}

/// Pastikan URL kustom aman dan endpoint bawaan tetap digunakan.
#[test]
fn cloud_destinations() -> Result<()> {
    let mut cfg: Config = toml::from_str(include_str!("../../server.example.toml"))?;
    cfg.api_key = Some("test".into());
    cfg.api_base_url = Some("http://example.org".into());
    cfg.provider = ai::Provider::Compatible;
    assert!(cfg.check_ai().is_err());
    cfg.api_base_url = Some("https://example.org/v1".into());
    cfg.check_ai()?;
    for (name, key) in [
        ("openai", "OPENAI_API_KEY"),
        ("openrouter", "OPENROUTER_API_KEY"),
    ] {
        cfg.provider = serde_json::from_value(json!(name))?;
        assert_ne!(cfg.endpoint()?, "https://example.org/v1");
        assert_eq!(cfg.provider.key_name(), Some(key));
        cfg.check_ai()?;
    }
    Ok(())
}

/// Uji nama provider kustom dan pembatasan variabel kunci.
#[test]
fn custom_provider_settings() -> Result<()> {
    let mut cfg: Config = toml::from_str(
        r#"
        database = "sqlite::memory:"
        provider = "custom"
        provider_name = "Gateway Saya"
        api_base_url = "https://example.org/api/v1/"
        api_key_env = "GATEWAY_API_KEY"
        model = "nama-model"
        [agents]
    "#,
    )?;
    assert_eq!(cfg.key_name(), Some("GATEWAY_API_KEY"));
    assert_eq!(cfg.provider_label(), "Custom · Gateway Saya");
    assert_eq!(cfg.endpoint()?, "https://example.org/api/v1");
    cfg.api_key = Some("test".into());
    cfg.check_ai()?;
    cfg.api_key_env = Some("MONRUSY_ADMIN".into());
    assert!(cfg.check_ai().is_err());
    cfg.provider = ai::Provider::OpenAI;
    assert_eq!(cfg.key_name(), Some("OPENAI_API_KEY"));
    Ok(())
}

/// Uji pemilik konfirmasi, masa berlaku, pembatalan, dan perebutan tugas.
#[tokio::test]
async fn restart_confirmation_is_single_use_and_bound_to_machine_and_admin() -> Result<()> {
    let app = fixture().await;
    let origin = |admin| management::Origin {
        channel: "test",
        admin,
    };
    let job = Action::Restart("example".into());
    let id = app.queue(origin(42), "node1", job.clone()).await?;
    assert!(app.take("node1").await?.is_none());
    assert!(app.confirm(origin(7), &id, true).await?.is_none());
    assert_eq!(
        app.confirm(origin(42), &id, true).await?.as_deref(),
        Some("node1")
    );
    assert!(app.confirm(origin(42), &id, true).await?.is_none());
    assert!(app.take("node0").await?.is_none());
    let (a, b) = tokio::join!(app.take("node1"), app.take("node1"));
    assert_eq!(a?.is_some() as u8 + b?.is_some() as u8, 1);
    let report = || Report {
        id: id.clone(),
        result: "test result".into(),
    };
    assert!(!app.finish("node2", report()).await?);
    assert!(app.finish("node1", report()).await?);
    assert!(!app.finish("node1", report()).await?);
    let id = app.queue(origin(42), "node1", job.clone()).await?;
    assert!(app.confirm(origin(42), &id, false).await?.is_some());
    assert!(app.confirm(origin(42), &id, true).await?.is_none());
    let id = app.queue(origin(42), "node1", job).await?;
    sqlx::query("UPDATE tasks SET expires=0")
        .execute(&app.db)
        .await?;
    assert!(app.confirm(origin(42), &id, true).await?.is_none());
    assert!(app.take("node1").await?.is_none());
    Ok(())
}

/// Pastikan jeda notifikasi tidak menghentikan pencatatan insiden lokal.
#[tokio::test]
async fn local_mute_and_overrides_keep_monitoring() -> Result<()> {
    let mut app = fixture().await;
    let cfg = &mut Arc::get_mut(&mut app).unwrap().cfg;
    cfg.id = Some("node0".into());
    cfg.ai_enabled = false;
    let sample = metrics();
    let t = now();
    app.settings(42, "node0", &["/rules", "disk", "40"]).await?;
    app.settings(42, "node0", &["/mute", "30m"]).await?;
    app.record(&sample, t).await?;
    app.sweep(t + 70).await?;
    let incidents = app.incidents().await?;
    assert_eq!(incidents.len(), 1);
    assert_eq!(incidents[0].kind, "Disk");
    assert_eq!(app.history("node0", 1).await?.len(), 1);
    assert_eq!(app.ask("node0", "status").await?, "AI dinonaktifkan");
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM notifications")
            .fetch_one(&app.db)
            .await?,
        0
    );
    app.settings(42, "node0", &["/unmute"]).await?;
    app.settings(42, "node0", &["/rules", "disk", "90"]).await?;
    app.record(&sample, t + 80).await?;
    assert!(app.incidents().await?[0].closed.is_some());
    assert!(
        sqlx::query_scalar::<_, String>("SELECT message FROM notifications")
            .fetch_one(&app.db)
            .await?
            .contains("PULIH")
    );
    Ok(())
}

/// Pisahkan baseline per mesin, abaikan disk kosong dan kirim notifikasi saat status berubah.
#[tokio::test]
async fn anomalies_isolated_and_recover() -> Result<()> {
    let app = fixture().await;
    let mut m = metrics();
    m.cpu = 15.;
    m.ram = 30.;
    for t in 0..10 {
        app.record(&m, t).await?;
    }
    assert!(app.incidents().await?.is_empty());
    m.cpu = 55.;
    m.ram = 54.;
    m.disk = Some(60.);
    m.id = "node1".into();
    app.record(&m, 10).await?;
    assert!(app.incidents().await?.is_empty());
    m.id = "node0".into();
    app.record(&m, 10).await?;
    let alerts = app.incidents().await?;
    assert_eq!(alerts.len(), 3);
    for kind in ["CPU spike", "RAM spike", "Disk spike"] {
        assert!(
            alerts
                .iter()
                .any(|i| i.host == "node0" && i.kind == kind && i.closed.is_none())
        );
    }
    m.disk = None;
    app.record(&m, 11).await?;
    assert_eq!(app.incidents().await?.len(), 3);
    m.cpu = 15.;
    m.ram = 30.;
    app.record(&m, 12).await?;
    assert!(
        app.incidents()
            .await?
            .iter()
            .any(|i| i.kind == "Disk spike" && i.closed.is_none())
    );
    m.disk = Some(50.);
    app.record(&m, 13).await?;
    assert!(app.incidents().await?.iter().all(|i| i.closed.is_some()));
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM notifications")
        .fetch_one(&app.db)
        .await?;
    assert_eq!(count, 6);
    m.cpu = 70.;
    app.record(&m, 100).await?;
    assert_eq!(app.incidents().await?.len(), 3);
    Ok(())
}

/// Tracker versi lama tetap membawa riwayat jaringan setelah pembaruan.
#[tokio::test]
async fn preserves_legacy_network_history() -> Result<()> {
    let app = fixture().await;
    let mut m = metrics();
    app.record(&m, 1).await?;
    sqlx::query("UPDATE hosts SET tracker=?")
        .bind(json!({"cpu":1,"ram":1,"rates":vec![100.;10]}).to_string())
        .execute(&app.db)
        .await?;
    m.bytes_sec = 100000;
    app.record(&m, 2).await?;
    assert_eq!(app.incidents().await?[0].kind, "Network");
    Ok(())
}

/// Pastikan data lama dan beberapa volume dapat dibaca bersama.
#[tokio::test]
async fn volume_history() -> Result<()> {
    let app = fixture().await;
    let mut m = metrics();
    app.record(&m, 1).await?;
    m.volumes = [("/", 50), ("/data", 5)]
        .into_iter()
        .map(|(mount, free)| monrusy_common::Volume {
            forecast: None,
            mount: mount.into(),
            total: 100,
            free,
        })
        .collect();
    assert!(!m.valid());
    m.disk = Some(95.);
    assert!(m.valid());
    app.record(&m, 2).await?;
    let samples = app.history("node0", 2).await?;
    assert!(samples[0].metrics.volumes.is_empty());
    assert_eq!(samples[1].metrics.volumes[1].mount, "/data");
    assert_eq!(app.incidents().await?[0].kind, "Disk");
    m.volumes[0].free = 101;
    assert!(!m.valid());
    Ok(())
}

/// Kirim satu peringatan sebelum ambang 85% dan pisahkan tren tiap volume.
#[tokio::test]
async fn early_disk_warning() -> Result<()> {
    let app = fixture().await;
    let mut m = metrics();
    m.cpu = 5.;
    m.ram = 10.;
    for hour in 0..=9 {
        m.volumes = [("/data", 126 - hour), ("/home", 100)]
            .into_iter()
            .map(|(mount, free)| monrusy_common::Volume {
                mount: mount.into(),
                total: 200 << 30,
                free: free << 30,
                forecast: None,
            })
            .collect();
        m.disk = Some(50.);
        assert!(m.valid());
        app.record(&m, hour as i64 * 3600).await?;
    }
    let samples = app.history("node0", 10).await?;
    let forecast = |i: usize, j: usize| samples[i].metrics.volumes[j].forecast.as_ref().unwrap();
    assert!(forecast(5, 0).learning);
    assert_eq!(forecast(6, 0).seconds, Some(5 * 86400));
    assert_eq!(forecast(6, 0).bytes_per_day, 24 << 30);
    assert!(forecast(6, 0).warning);
    assert_eq!(forecast(9, 1).seconds, None);
    assert!(app.incidents().await?.is_empty());
    let messages: Vec<String> = sqlx::query_scalar("SELECT message FROM notifications")
        .fetch_all(&app.db)
        .await?;
    assert_eq!(messages.len(), 1);
    assert!(messages[0].contains("node0 · /data akan penuh dalam ~5 hari"));
    Ok(())
}

/// Abaikan lonjakan tunggal dan mulai ulang saat volume berubah atau data terputus.
#[test]
fn unreliable_disk_trends() {
    let mut trends = DiskTrends::default();
    let mut volumes = [monrusy_common::Volume {
        mount: r"D:\".into(),
        total: 200,
        free: 100,
        forecast: None,
    }];
    for h in 0..=8 {
        volumes[0].free = if h < 4 { 100 } else { 50 };
        assert!(trends.observe(&mut volumes, h * 3600, 7).is_empty());
    }
    assert_eq!(volumes[0].forecast.as_ref().unwrap().seconds, None);
    volumes[0].total = 300;
    for h in 9..=15 {
        volumes[0].free = 65 - h;
        assert!(trends.observe(&mut volumes, h as i64 * 3600, 0).is_empty());
        assert_eq!(volumes[0].forecast.as_ref().unwrap().learning, h < 15);
    }
    assert_eq!(
        volumes[0].forecast.as_ref().unwrap().seconds,
        Some(50 * 3600)
    );
    assert!(trends.observe(&mut volumes, 18 * 3600, 7).is_empty());
    assert!(volumes[0].forecast.as_ref().unwrap().learning);
}

/// Hormati mute untuk proyeksi tanpa menyembunyikan status di dashboard.
#[tokio::test]
async fn muted_disk_warning() -> Result<()> {
    let app = fixture().await;
    let mut m = metrics();
    let t = now();
    for h in 0..=6 {
        if h == 6 {
            app.settings(42, "node0", &["/mute", "30m"]).await?;
        }
        m.volumes = vec![monrusy_common::Volume {
            mount: "/".into(),
            total: 200,
            free: 106 - h,
            forecast: None,
        }];
        m.disk = Some(m.volumes[0].usage());
        app.record(&m, t - (6 - h as i64) * 3600).await?;
    }
    assert!(
        app.history("node0", 1).await?[0].metrics.volumes[0]
            .forecast
            .as_ref()
            .unwrap()
            .warning
    );
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM notifications")
        .fetch_one(&app.db)
        .await?;
    assert_eq!(count, 0);
    Ok(())
}

/// Bentuk sampel Docker dengan CPU dua inti dan memori 90%.
pub(super) fn web_container() -> monrusy_common::ContainerSnapshot {
    monrusy_common::ContainerSnapshot {
        id: "abc123".into(),
        name: "web".into(),
        status: "running".into(),
        restart_count: Some(0),
        uptime: Some(120),
        exit_code: None,
        stats: Some(monrusy_common::ContainerStats {
            cpu: Some(150.),
            memory_bytes: Some(900),
            memory_limit: Some(1000),
            rx_bytes: Some(123),
            tx_bytes: Some(45),
        }),
    }
}

/// Pisahkan riwayat, terapkan prioritas host, dan abaikan statistik yang hilang.
#[tokio::test]
async fn container_thresholds_and_history() -> Result<()> {
    let mut app = fixture().await;
    Arc::get_mut(&mut app).unwrap().cfg.rules = toml::from_str(
        r#"
        [[containers]]
        name="web"
        metric="cpu"
        threshold=120
        [[containers]]
        host="node1"
        name="web"
        metric="cpu"
        threshold=200
        [[containers]]
        host="node0"
        name="web"
        metric="memory"
        threshold=80
    "#,
    )?;
    containers::validate(&app.cfg.rules.containers)?;
    let mut m = metrics();
    let mut c = web_container();
    m.containers = Some(vec![c.clone()]);
    assert!(m.valid());
    app.record(&m, 10).await?;
    app.record(&m, 11).await?;
    m.id = "node1".into();
    app.record(&m, 11).await?;
    m.id = "node0".into();
    m.containers = None;
    app.record(&m, 12).await?;
    let mut missing = c.clone();
    missing.stats = None;
    m.containers = Some(vec![missing]);
    app.record(&m, 12).await?;
    let open = app.incidents().await?;
    assert_eq!(open.len(), 2);
    assert!(open.iter().all(|i| i.host == "node0" && i.closed.is_none()));
    let stats = c.stats.as_mut().unwrap();
    stats.cpu = Some(120.);
    stats.memory_bytes = Some(600);
    m.containers = Some(vec![c]);
    app.record(&m, 12).await?;
    assert!(app.incidents().await?.iter().all(|i| i.closed == Some(12)));
    let msgs: Vec<String> = sqlx::query_scalar("SELECT message FROM notifications")
        .fetch_all(&app.db)
        .await?;
    assert_eq!(msgs.len(), 4);
    assert!(msgs.iter().any(|s| s.contains("Docker CPU: web · 150.0%")));
    let history = app.history("node0", 3).await?;
    assert!(history[0].metrics.containers.is_none());
    assert!(
        history[1].metrics.containers.as_ref().unwrap()[0]
            .stats
            .is_none()
    );
    assert_eq!(
        history[2].metrics.containers.as_ref().unwrap()[0]
            .stats
            .as_ref()
            .unwrap()
            .cpu,
        Some(120.)
    );
    let rows:i64=sqlx::query_scalar("SELECT COUNT(*) FROM container_stats WHERE host='node0' AND cpu=150 AND rx_bytes=123 AND tx_bytes=45").fetch_one(&app.db).await?;
    assert_eq!(rows, 2);
    let host_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM samples WHERE json_type(data,'$.containers') IS NOT NULL",
    )
    .fetch_one(&app.db)
    .await?;
    assert_eq!(host_rows, 0);
    Ok(())
}

/// Abaikan jeda collector dan bedakan restart, exit abnormal, serta penggantian ID.
#[tokio::test]
async fn docker_lifecycle() -> Result<()> {
    let app = fixture().await;
    let mut m = metrics();
    let mut c = web_container();
    m.containers = Some(vec![c.clone()]);
    app.record(&m, 1).await?;
    m.containers = None;
    app.record(&m, 3).await?;
    c.restart_count = Some(1);
    c.uptime = Some(1);
    m.containers = Some(vec![c.clone()]);
    app.record(&m, 100).await?;
    app.record(&m, 101).await?;
    c.status = "exited".into();
    c.exit_code = Some(137);
    c.stats = None;
    m.containers = Some(vec![c]);
    app.record(&m, 102).await?;
    app.record(&m, 103).await?;
    let mut replacement = web_container();
    replacement.id = "other".into();
    m.containers = Some(vec![replacement]);
    app.record(&m, 104).await?;
    m.containers = Some(vec![]);
    app.record(&m, 105).await?;
    let kinds: Vec<String> = sqlx::query_scalar("SELECT kind FROM container_events ORDER BY id")
        .fetch_all(&app.db)
        .await?;
    assert_eq!(
        kinds,
        ["restarted", "exit_error", "created", "removed", "removed"]
    );
    let msgs: Vec<String> = sqlx::query_scalar("SELECT message FROM notifications ORDER BY rowid")
        .fetch_all(&app.db)
        .await?;
    assert_eq!(msgs.len(), 3);
    assert!(msgs[0].contains("web restarted") && msgs[1].contains("exit 137"));
    assert!(
        app.history("node0", 1).await?[0]
            .metrics
            .containers
            .as_ref()
            .unwrap()
            .is_empty()
    );
    app.sweep(10 * 86400).await?;
    for table in ["container_events", "container_stats"] {
        let count: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {table}"))
            .fetch_one(&app.db)
            .await?;
        assert_eq!(count, 0);
    }
    Ok(())
}

/// Mute menahan pesan tanpa menghapus peristiwa dan insiden.
#[tokio::test]
async fn docker_mute() -> Result<()> {
    let mut app = fixture().await;
    Arc::get_mut(&mut app).unwrap().cfg.rules =
        toml::from_str("containers=[{name='web',metric='memory_bytes',threshold=800}]")?;
    app.settings(42, "node0", &["/mute", "30m"]).await?;
    let mut m = metrics();
    let mut c = web_container();
    m.containers = Some(vec![c.clone()]);
    app.record(&m, now()).await?;
    assert_eq!(app.incidents().await?.len(), 1);
    c.status = "exited".into();
    c.exit_code = Some(0);
    c.stats = None;
    m.containers = Some(vec![c]);
    app.record(&m, now() + 1).await?;
    assert!(app.incidents().await?[0].closed.is_some());
    let kind: String = sqlx::query_scalar("SELECT kind FROM container_events")
        .fetch_one(&app.db)
        .await?;
    assert_eq!(kind, "stopped");
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM notifications")
        .fetch_one(&app.db)
        .await?;
    assert_eq!(n, 0);
    Ok(())
}

/// Tolak aturan ganda, nama ambigu dan ambang memori yang tidak dapat dicapai.
#[test]
fn docker_rule_validation() -> Result<()> {
    for config in [
        "containers=[{name='web',metric='cpu',threshold=50},{name='web',metric='cpu',threshold=90}]",
        "containers=[{name='web',metric='memory',threshold=101}]",
        "containers=[{name='*',metric='memory_bytes',threshold=128}]",
        "containers=[{name='web',metric='cpu',threshold=-1}]",
    ] {
        let rules: Rules = toml::from_str(config)?;
        assert!(containers::validate(&rules.containers).is_err());
    }
    let mut m = metrics();
    m.containers = Some(vec![web_container(), web_container()]);
    assert!(!m.valid());
    Ok(())
}

/// Batasi konfirmasi dan pengiriman hasil ke channel serta admin peminta.
#[tokio::test]
async fn management_routes() -> Result<()> {
    use management::{Command, Origin, Response, Target};
    let app = fixture().await;
    let mut m = metrics();
    m.containers = Some(vec![web_container()]);
    app.record(&m, now()).await?;
    let origin = Origin {
        channel: "test:ops",
        admin: 42,
    };
    let other = Origin {
        channel: "test:other",
        ..origin
    };
    let Response::Confirm { id, target } = app
        .manage(origin, "node0", Command::Restart(Target::Auto, "web"))
        .await?
    else {
        panic!()
    };
    assert!(target.contains("abc123"));
    assert!(app.take("node0").await?.is_none());
    assert!(app.confirm(other, &id, true).await?.is_none());
    assert!(
        app.confirm(Origin { admin: 9, ..origin }, &id, true)
            .await?
            .is_none()
    );
    assert!(app.confirm(origin, &id, true).await?.is_some());
    assert!(app.confirm(origin, &id, true).await?.is_none());
    let task = app.take("node0").await?.unwrap();
    assert!(matches!(task.action,Action::ContainerRestart{id,..} if id=="abc123"));
    app.finish(
        "node0",
        Report {
            id: task.id,
            result: "ok".into(),
        },
    )
    .await?;
    assert!(app.reply(other.channel).await?.is_none());
    let reply = app.reply(origin.channel).await?.unwrap();
    assert!(!reply.private && reply.text.contains("ok"));
    app.acknowledge(origin.channel, &reply.task).await?;
    assert!(app.reply(origin.channel).await?.is_none());
    Ok(())
}

/// Nama yang sama wajib dibedakan, dan target Docker kedaluwarsa ditolak.
#[tokio::test]
async fn management_target_selection() -> Result<()> {
    use management::{Command, Origin, Response, Target};
    let mut app = fixture().await;
    let cfg = &mut Arc::get_mut(&mut app).unwrap().cfg;
    cfg.id = Some("node0".into());
    cfg.services.enabled = true;
    cfg.services.allowed.push("web".into());
    cfg.docker.enabled = true;
    cfg.docker.restart_allowed.push("web".into());
    let origin = Origin {
        channel: "test:ops",
        admin: 42,
    };
    let mut m = metrics();
    m.containers = Some(vec![web_container()]);
    app.record(&m, now() - 120).await?;
    let restart = |target| Command::Restart(target, "web");
    assert!(matches!(
        app.manage(origin, "node0", restart(Target::Container))
            .await?,
        Response::Message(_)
    ));
    app.record(&m, now()).await?;
    assert!(matches!(
        app.manage(origin, "node0", restart(Target::Auto)).await?,
        Response::Ambiguous(_)
    ));
    assert!(matches!(
        app.manage(origin, "node0", Command::Logs("web")).await?,
        Response::Message(_)
    ));
    for (target, label) in [
        (Target::Service, "layanan web"),
        (Target::Container, "container web"),
    ] {
        let Response::Confirm { id, target } = app.manage(origin, "node0", restart(target)).await?
        else {
            panic!()
        };
        assert!(target.starts_with(label));
        assert!(app.confirm(origin, &id, false).await?.is_some());
        assert!(app.confirm(origin, &id, true).await?.is_none());
    }
    assert!(app.take("node0").await?.is_none());
    Ok(())
}

/// Ollama dapat meminta beberapa ringkasan, tetapi tidak bisa memilih mesin.
#[tokio::test]
async fn ollama_read_tools() -> Result<()> {
    let mut app = fixture().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let cfg = &mut Arc::get_mut(&mut app).unwrap().cfg;
    cfg.ollama_url = format!("http://{}", listener.local_addr()?);
    cfg.tools = true;
    let fake = Router::new().route(
        "/api/chat",
        post(|Json(v): Json<serde_json::Value>| async move {
            let messages = v["messages"].as_array().unwrap();
            let results: Vec<_> = messages.iter().filter(|m| m["role"] == "tool").collect();
            let message = if results.is_empty() {
                let tools = v["tools"].to_string();
                assert!(
                    tools.contains("get_containers")
                        && !tools.contains("get_processes")
                        && !tools.contains("restart")
                );
                assert!(!v.to_string().contains("node0"));
                json!({"role":"assistant","content":"","tool_calls":[
                    {"function":{"name":"get_containers","arguments":{}}},
                    {"function":{"name":"get_memory","arguments":{"host":"node1"}}},
                    {"function":{"name":"restart","arguments":{}}}
                ]})
            } else {
                assert_eq!(results.len(), 3);
                assert_eq!(results[0]["tool_name"], "get_containers");
                assert!(
                    results[0]["content"]
                        .as_str()
                        .unwrap()
                        .contains("web running")
                );
                assert!(!v.to_string().contains("private-worker"));
                assert_eq!(results[1]["content"], "Invalid arguments");
                assert_eq!(results[2]["content"], "Not allowed");
                assert!(v.get("tools").is_none());
                json!({"role":"assistant","content":"OK"})
            };
            Json(
                json!({"model":"test","created_at":"2025-01-01T00:00:00Z","done":true,
            "prompt_eval_count":10,"eval_count":5,"message":message}),
            )
        }),
    );
    let task = tokio::spawn(async move { axum::serve(listener, fake).await.unwrap() });
    let mut sample = metrics();
    sample.containers = Some(vec![web_container()]);
    app.record(&sample, now()).await?;
    sample.id = "node1".into();
    sample.containers.as_mut().unwrap()[0].name = "private-worker".into();
    app.record(&sample, now()).await?;
    assert_eq!(app.ask("node0", "Check Docker").await?, "OK");
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT SUM(tokens) FROM usage")
            .fetch_one(&app.db)
            .await?,
        30
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM tasks")
            .fetch_one(&app.db)
            .await?,
        0
    );
    task.abort();
    Ok(())
}

/// Verifikasi protokol tool OpenAI dan batas kumulatif tiga panggilan.
#[tokio::test]
async fn compatible_tool_budget() -> Result<()> {
    let mut app = fixture().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let cfg = &mut Arc::get_mut(&mut app).unwrap().cfg;
    cfg.provider = ai::Provider::Compatible;
    cfg.api_base_url = Some(format!("http://{}/v1", listener.local_addr()?));
    cfg.api_key = Some("placeholder".into());
    cfg.tools = true;
    let fake=Router::new().route("/v1/chat/completions",post(|Json(v):Json<serde_json::Value>|async move{
        let n=v["messages"].as_array().unwrap().iter().filter(|m|m["role"]=="tool").count();
        assert!(n<=3);
        if n>0 {
            let last=v["messages"].as_array().unwrap().last().unwrap();
            assert_eq!(last["tool_call_id"],format!("call-{n}"));
            assert!(last["content"][0]["text"].as_str().unwrap().contains("93.0%"));
        }
        let answer=n==3 && !v["messages"].to_string().contains("overflow");
        let msg=if answer {json!({"role":"assistant","content":"Done"})} else{
            json!({"role":"assistant","content":null,"tool_calls":[{"id":format!("call-{}",n+1),"type":"function","function":{"name":"get_memory","arguments":"{}"}}]})
        };
        Json(json!({"id":"test","model":"test","created":1,"object":"chat.completion",
        "choices":[{"index":0,"message":msg,"finish_reason":if answer{"stop"}else{"tool_calls"}}],
        "usage":{"prompt_tokens":5,"completion_tokens":5,"total_tokens":10}}))
    }));
    let task = tokio::spawn(async move { axum::serve(listener, fake).await.unwrap() });
    app.record(&metrics(), now()).await?;
    assert_eq!(app.ask("node0", "RAM?").await?, "Done");
    let error = app.ask("node0", "overflow").await.unwrap_err();
    assert!(error.to_string().contains("limit exceeded"), "{error}");
    task.abort();
    Ok(())
}
