use anyhow::{Result, ensure};
use monrusy_common::{Metrics, valid_id};
use reqwest::{Client, Url};
use std::{
    env,
    time::{Duration, Instant},
};
use sysinfo::{Disks, Networks, System};

#[derive(serde::Deserialize)]
struct Config {
    id: String,
    server: String,
}

fn destination(server: &str) -> Result<Url> {
    let url = Url::parse(server)?.join("/api/v1/metrics")?;
    ensure!(
        url.scheme() == "https"
            || (url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "[::1]"))),
        "HTTPS required outside loopback"
    );
    Ok(url)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let cfg: Config = toml::from_str(&std::fs::read_to_string(
        env::args().nth(1).unwrap_or("agent.toml".into()),
    )?)?;
    ensure!(valid_id(&cfg.id), "invalid agent id");
    let url = destination(&cfg.server)?;
    let token = match env::var_os("MONRUSY_TOKEN_FILE") {
        Some(path) => std::fs::read_to_string(path)?.trim().to_owned(),
        None => env::var("MONRUSY_TOKEN")?,
    };
    ensure!(token.len() >= 16, "invalid agent key");
    let client = Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let mut sys = System::new();
    sys.refresh_cpu_usage();
    let mut net = Networks::new_with_refreshed_list();
    let mut last = Instant::now();
    let mut timer = tokio::time::interval(Duration::from_secs(15));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    timer.tick().await;
    loop {
        timer.tick().await;
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        net.refresh(true);
        let bytes = net
            .values()
            .map(|n| n.received() + n.transmitted())
            .sum::<u64>();
        let rate = bytes as f64 / last.elapsed().as_secs_f64();
        last = Instant::now();
        let disk = Disks::new_with_refreshed_list()
            .iter()
            .filter(|d| d.total_space() > 0)
            .map(|d| 100.0 * (1.0 - d.available_space() as f64 / d.total_space() as f64))
            .reduce(f64::max);
        let sample = Metrics {
            id: cfg.id.clone(),
            os: env::consts::OS.into(),
            cpu: sys.global_cpu_usage() as f64,
            ram: 100.0 * sys.used_memory() as f64 / sys.total_memory().max(1) as f64,
            disk,
            bytes_sec: rate as u64,
            uptime: System::uptime(),
        };
        match client
            .post(url.clone())
            .bearer_auth(&token)
            .json(&sample)
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => {}
            Ok(r) => eprintln!("Heartbeat rejected: {}", r.status()),
            Err(e) => eprintln!("Heartbeat failed: {e}"),
        }
    }
}

#[test]
fn transport() {
    assert!(destination("http://remote").is_err());
    assert!(destination("http://127.0.0.1:8080").is_ok());
    assert!(destination("https://remote").is_ok());
}
