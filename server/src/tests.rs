use super::*;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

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
        Json(json!({"id":"1","object":"chat.completion","created":1,"model":v["model"],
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
    assert_eq!(calls.load(SeqCst), 2);
    Ok(())
}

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
