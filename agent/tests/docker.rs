//! Uji jalur baca Docker tanpa membuat atau mengubah container.
#![cfg(feature = "docker")]

use anyhow::Result;
use futures_util::StreamExt;
use monrusy_agent::docker::ContainerCollector;
#[cfg(unix)]
use monrusy_common::Metrics;

/// Uji socket lokal bila Docker tersedia di mesin pengembang.
#[tokio::test]
#[ignore = "requires access to the local Docker daemon"]
async fn local_engine() -> Result<()> {
    let collector = ContainerCollector::connect(None)
        .await
        .expect("Docker unavailable");
    let containers = collector.list().await?;
    eprintln!("Docker containers: {}", containers.len());
    if let Some(c) = containers.iter().find(|c| c.status == "running") {
        let mut stream = Box::pin(collector.stats(&c.id));
        tokio::time::timeout(std::time::Duration::from_secs(10), stream.next())
            .await?
            .expect("missing stats")?;
    }
    Ok(())
}

/// Socket hilang hanya menonaktifkan pemantauan Docker.
#[cfg(unix)]
#[tokio::test]
async fn missing_socket() -> Result<()> {
    let dir = tempfile::tempdir()?;
    assert!(
        ContainerCollector::connect(dir.path().join("missing.sock").to_str())
            .await
            .is_none()
    );
    Ok(())
}

/// Simulasikan API Engine, termasuk container yang hilang saat inspeksi.
#[cfg(unix)]
#[tokio::test]
async fn socket_and_heartbeat() -> Result<()> {
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::UnixListener,
    };
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("docker.sock");
    let socket = UnixListener::bind(&path)?;
    let server = tokio::spawn(async move {
        for _ in 0..8 {
            let (mut conn, _) = socket.accept().await?;
            let mut req = String::new();
            let mut reader = BufReader::new(&mut conn);
            reader.read_line(&mut req).await?;
            while !req.ends_with("\r\n\r\n") {
                assert!(reader.read_line(&mut req).await? > 0);
            }
            let route = req.split_whitespace().nth(1).unwrap();
            let (status, body) = if route.ends_with("/version") {
                ("200 OK", r#"{"ApiVersion":"1.45"}"#)
            } else if route.contains("/containers/json?") {
                assert!(route.contains("all=true"));
                ("200 OK", r#"[{"Id":"abc"},{"Id":"def"},{"Id":"gone"}]"#)
            } else if route.contains("/abc/json") {
                (
                    "200 OK",
                    r#"{"Id":"abc","Name":"/api.web","RestartCount":2,"State":{"Status":"running","StartedAt":"2024-01-01T00:00:00.123456789Z","ExitCode":0}}"#,
                )
            } else if route.contains("/def/json") {
                (
                    "200 OK",
                    r#"{"Id":"def","Name":"/worker","State":{"Status":"exited","ExitCode":137}}"#,
                )
            } else if route.contains("/gone/json") {
                ("404 Not Found", r#"{"message":"removed"}"#)
            } else if route.contains("/abc/stats?") {
                assert!(route.contains("stream=true"));
                (
                    "200 OK",
                    r#"{"cpu_stats":{}}
{"cpu_stats":{"cpu_usage":{"total_usage":160},"system_cpu_usage":1100,"online_cpus":4},"precpu_stats":{"cpu_usage":{"total_usage":100},"system_cpu_usage":1000},"memory_stats":{"usage":1024,"stats":{"inactive_file":24},"limit":2048},"networks":{"eth0":{"rx_bytes":20,"tx_bytes":10},"eth1":{"rx_bytes":3,"tx_bytes":4}}}
"#,
                )
            } else {
                panic!("unexpected route {route}")
            };
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            conn.write_all(response.as_bytes()).await?;
        }
        Ok::<(), std::io::Error>(())
    });
    monrusy_agent::DockerConfig {
        enabled: true,
        socket_path: Some(path.to_string_lossy().into_owned()),
        ..Default::default()
    }
    .diagnose()
    .await?;
    let client = ContainerCollector::connect(path.to_str()).await.unwrap();
    let mut items = client.list().await?;
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].name, "api.web");
    assert_eq!(items[0].restart_count, Some(2));
    assert!(items[0].uptime.is_some());
    assert_eq!(items[0].exit_code, None);
    assert_eq!(items[1].exit_code, Some(137));
    assert_eq!(items[1].uptime, None);
    let mut stream = Box::pin(client.stats("abc"));
    assert_eq!(stream.next().await.unwrap()?.cpu, None);
    let stats = stream.next().await.unwrap()?;
    assert_eq!(stats.cpu, Some(240.));
    assert_eq!(
        (stats.memory_bytes, stats.memory_limit),
        (Some(1000), Some(2048))
    );
    assert_eq!((stats.rx_bytes, stats.tx_bytes), (Some(23), Some(14)));
    items[0].stats = Some(stats);
    let mut host: Metrics = serde_json::from_str(
        r#"{"id":"node01","os":"linux","cpu":20,"ram":40,"bytes_sec":30,"uptime":100}"#,
    )?;
    assert!(serde_json::to_value(&host)?.get("containers").is_none());
    host.containers = Some(items);
    let decoded: Metrics = serde_json::from_slice(&serde_json::to_vec(&host)?)?;
    assert!(decoded.valid());
    assert_eq!(decoded.containers.unwrap().len(), 2);
    server.await??;
    Ok(())
}

/// Tolak koneksi jika daemon tidak memberi izin akses API.
#[cfg(unix)]
#[tokio::test]
async fn forbidden_socket() -> Result<()> {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::UnixListener,
    };
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("denied.sock");
    let socket = UnixListener::bind(&path)?;
    let server = tokio::spawn(async move {
        for _ in 0..2 {
            let (mut conn, _) = socket.accept().await?;
            assert!(conn.read(&mut [0; 1024]).await? > 0);
            conn.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 6\r\n\r\ndenied")
                .await?;
        }
        Ok::<(), std::io::Error>(())
    });
    assert!(ContainerCollector::connect(path.to_str()).await.is_none());
    let error = monrusy_agent::DockerConfig {
        enabled: true,
        socket_path: Some(path.to_string_lossy().into_owned()),
        ..Default::default()
    }
    .diagnose()
    .await
    .unwrap_err()
    .to_string();
    assert!(error.contains("denied.sock") && error.contains("permissions"));
    server.await??;
    Ok(())
}

/// Uji pengiriman statistik dan penghapusan container tanpa menunggu stream selesai.
#[cfg(unix)]
#[tokio::test]
async fn monitoring_cycle() -> Result<()> {
    use std::time::Duration;
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::UnixListener,
        time::timeout,
    };
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("docker.sock");
    let socket = UnixListener::bind(&path)?;
    let server = tokio::spawn(async move {
        let mut stats = None;
        for (endpoint, body) in [
            ("/version", r#"{"ApiVersion":"1.45"}"#),
            ("/containers/json", r#"[{"Id":"abc"}]"#),
            (
                "/abc/json",
                r#"{"Id":"abc","Name":"/web","State":{"Status":"running"}}"#,
            ),
            ("/abc/stats", "{\"memory_stats\":{\"usage\":4096}}\n"),
            ("/containers/json", "[]"),
        ] {
            let (mut conn, _) = socket.accept().await?;
            let mut req = String::new();
            let mut reader = BufReader::new(&mut conn);
            while !req.ends_with("\r\n\r\n") {
                assert!(reader.read_line(&mut req).await? > 0);
            }
            assert!(req.contains(endpoint), "{req}");
            // Lanjutkan stream setelah frame pertama.
            let length = if endpoint.ends_with("stats") {
                8192
            } else {
                body.len()
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {length}\r\n\r\n{body}"
            );
            conn.write_all(response.as_bytes()).await?;
            if endpoint.ends_with("stats") {
                stats = Some(conn);
            }
        }
        let mut stream = stats.unwrap();
        assert_eq!(
            tokio::io::AsyncReadExt::read(&mut stream, &mut [0]).await?,
            0
        );
        // Biarkan socket terbuka tanpa merespons permintaan berikutnya.
        Ok::<_, std::io::Error>(socket)
    });
    let cfg = toml::from_str(&format!(
        "enabled = true\nsocket_path = '{}'",
        path.display()
    ))?;
    let mut samples = monrusy_agent::collect_with_docker("node01".into(), 1, cfg);
    let first = timeout(Duration::from_secs(4), samples.recv())
        .await?
        .unwrap();
    assert!(first.valid());
    let items = first.containers.unwrap();
    assert_eq!(items[0].name, "web");
    assert_eq!(items[0].stats.as_ref().unwrap().memory_bytes, Some(4096));
    let second = timeout(Duration::from_secs(4), samples.recv())
        .await?
        .unwrap();
    assert!(second.containers.unwrap().is_empty());
    let _socket = timeout(Duration::from_secs(4), server).await???;
    Ok(())
}

/// Periksa izin lokal, identitas hasil inspect, batas log dan rute restart pada Engine tiruan.
#[cfg(unix)]
#[tokio::test]
async fn docker_management() -> Result<()> {
    use monrusy_agent::{DockerConfig, execute_configured};
    use monrusy_common::Action;
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::UnixListener,
    };
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("control.sock");
    let socket = UnixListener::bind(&path)?;
    let server = tokio::spawn(async move {
        for (endpoint, body) in [
            ("/version", r#"{"ApiVersion":"1.45"}"#),
            ("/containers/abc/json", r#"{"Id":"abc","Name":"/web"}"#),
            ("/containers/abc/logs", "line1\nline2\n"),
            ("/version", r#"{"ApiVersion":"1.45"}"#),
            ("/containers/abc/json", r#"{"Id":"abc","Name":"/renamed"}"#),
            ("/version", r#"{"ApiVersion":"1.45"}"#),
            ("/containers/abc/json", r#"{"Id":"abc","Name":"/web"}"#),
            ("/containers/abc/restart", ""),
        ] {
            let (mut conn, _) = socket.accept().await?;
            let mut reader = BufReader::new(&mut conn);
            let mut req = String::new();
            while !req.ends_with("\r\n\r\n") {
                assert!(reader.read_line(&mut req).await? > 0);
            }
            let route = req.lines().next().unwrap();
            assert!(route.contains(endpoint), "{route}");
            let content = if endpoint.ends_with("/logs") {
                assert!(route.contains("tail=50") && route.contains("follow=false"));
                "application/vnd.docker.raw-stream"
            } else {
                "application/json"
            };
            if endpoint.ends_with("restart") {
                assert!(route.starts_with("POST "));
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {content}\r\nApi-Version: 1.45\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            conn.write_all(response.as_bytes()).await?;
        }
        Ok::<(), std::io::Error>(())
    });
    let mut cfg = DockerConfig {
        enabled: true,
        socket_path: Some(path.display().to_string()),
        ..Default::default()
    };
    let services = Default::default();
    let logs = Action::ContainerLogs {
        name: "web".into(),
        id: "abc".into(),
    };
    let restart = Action::ContainerRestart {
        name: "web".into(),
        id: "abc".into(),
    };
    assert!(!cfg.allows(&logs));
    cfg.logs_allowed.push("web".into());
    assert!(
        execute_configured(&restart, &services, &cfg)
            .await
            .contains("tidak diizinkan")
    );
    assert_eq!(
        execute_configured(&logs, &services, &cfg).await,
        "line1\nline2\n"
    );
    cfg.restart_allowed.push("web".into());
    assert!(
        execute_configured(&restart, &services, &cfg)
            .await
            .contains("gagal")
    );
    assert!(
        execute_configured(&restart, &services, &cfg)
            .await
            .contains("berhasil")
    );
    server.await??;
    Ok(())
}
