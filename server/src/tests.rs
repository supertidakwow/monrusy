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
 assert_eq!(v["options"]["num_predict"],512);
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
        assert_eq!(v["max_tokens"],512);
        let body=v.to_string();
        assert!(!body.contains("node0") && !body.contains("fake-test-key"));
        assert!(body.contains("Disk"));
        Json(json!({"id":"1","object":"chat.completion","usage":{"prompt_tokens":10,"total_tokens":15},"created":1,"model":v["model"],
        "choices":[{"index":0,"message":{"role":"assistant","content":v["model"]},"finish_reason":"stop"}]}))
    }));
    tokio::spawn(async move { axum::serve(listener, fake).await.unwrap() });
    let mut sample = metrics();
    sample.disk = Some(99.);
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
    let job = Action::Restart("example".into());
    let id = app.queue(42, "node1", job.clone()).await?;
    assert!(app.take("node1").await?.is_none());
    assert!(app.confirm(7, &id, true).await?.is_none());
    assert_eq!(app.confirm(42, &id, true).await?.as_deref(), Some("node1"));
    assert!(app.confirm(42, &id, true).await?.is_none());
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
    let id = app.queue(42, "node1", job.clone()).await?;
    assert!(app.confirm(42, &id, false).await?.is_some());
    assert!(app.confirm(42, &id, true).await?.is_none());
    let id = app.queue(42, "node1", job).await?;
    sqlx::query("UPDATE tasks SET expires=0")
        .execute(&app.db)
        .await?;
    assert!(app.confirm(42, &id, true).await?.is_none());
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
