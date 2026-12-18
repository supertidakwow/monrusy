//! Pemeriksaan Docker lewat binary CLI tanpa daemon eksternal.

use std::process::{Command, Output};

/// Jalankan doctor dengan kredensial uji dan database sementara.
fn doctor(config: &str) -> Output {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("monrusy.toml"), config).unwrap();
    Command::new(env!("CARGO_BIN_EXE_monrusy"))
        .current_dir(root.path())
        .arg("doctor")
        .env_remove("MONRUSY_TOKEN_FILE")
        .env("MONRUSY_TOKEN", "test-agent-token-123")
        .env("MONRUSY_ADMIN", "test-admin-password")
        .output()
        .unwrap()
}

/// Mesin pemantau harus melaporkan socket hilang atau fitur yang belum dikompilasi.
#[test]
fn local_docker_checks() {
    for mode in [
        "mode='standalone'\nid='demo'\ndatabase='sqlite::memory:'",
        "mode='connect'\nid='demo'\nserver='http://127.0.0.1:8080'",
    ] {
        let config = format!("{mode}\n[docker]\nenabled=true\nsocket_path='missing.sock'");
        let result = doctor(&config);
        assert!(!result.status.success());
        let error = String::from_utf8_lossy(&result.stderr);
        let hint = if cfg!(feature = "docker") {
            "missing.sock"
        } else {
            "--features docker"
        };
        assert!(error.contains(hint), "{error}");
        let skipped = doctor(&config.replace("enabled=true", "enabled=false"));
        assert!(skipped.status.success(), "{skipped:?}");
        assert!(String::from_utf8_lossy(&skipped.stdout).contains("socket check skipped"));
    }
}

/// Gateway tidak perlu hak akses Docker lokal.
#[test]
fn gateway_skips_socket() {
    let output =
        doctor("mode='gateway'\ndatabase='sqlite::memory:'\n[agents]\ndemo='MONRUSY_TOKEN'");
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("each agent"));
}
