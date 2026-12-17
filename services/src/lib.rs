//! Kontrol layanan lokal melalui systemd atau Windows Service Manager.

use anyhow::{Result, ensure};
use serde::Deserialize;
use tokio::{
    process::Command,
    time::{Duration, timeout},
};

/// Kebijakan layanan pada mesin pelaksana.
#[derive(Default, Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Services {
    /// Izinkan kontrol layanan pada mesin ini.
    pub enabled: bool,
    /// Nama layanan yang boleh diperiksa atau dimulai ulang.
    pub allowed: Vec<String>,
}

/// Batasi nama layanan agar tidak ditafsirkan sebagai opsi atau jalur.
pub fn valid(name: &str) -> bool {
    (1..=100).contains(&name.len())
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._@-".contains(&b))
}
impl Services {
    /// Tolak operasi jika kontrol layanan mati atau nama tidak diizinkan.
    pub fn check(&self, name: &str) -> Result<()> {
        ensure!(
            self.enabled && valid(name) && self.allowed.iter().any(|s| s == name),
            "Layanan tidak diizinkan"
        );
        Ok(())
    }
    /// Periksa izin lokal lalu batasi waktu operasi hingga 35 detik.
    pub async fn run(&self, name: &str, restart: bool) -> Result<String> {
        self.check(name)?;
        timeout(Duration::from_secs(35), operate(name, restart)).await?
    }
}

/// Jalankan operasi melalui pengelola layanan sistem atau laporkan OS yang tidak didukung.
#[cfg(target_os = "linux")]
async fn operate(name: &str, restart: bool) -> Result<String> {
    systemd(std::path::Path::new("/usr/bin/systemctl"), name, restart).await
}

/// Gunakan unit layanan yang spesifik dan periksa status setelah restart.
#[cfg(target_os = "linux")]
async fn systemd(executable: &std::path::Path, name: &str, restart: bool) -> Result<String> {
    // Batasi target systemd ke unit layanan.
    let unit = if name.ends_with(".service") {
        name.to_owned()
    } else {
        format!("{name}.service")
    };
    let invoke = |verb: &'static str| {
        let mut cmd = Command::new(executable);
        cmd.env_clear()
            .kill_on_drop(true)
            .args(["--no-ask-password", verb, "--", &unit]);
        async move { cmd.output().await }
    };
    if restart {
        ensure!(invoke("restart").await?.status.success(), "Restart gagal");
    }
    let out = invoke("is-active").await?;
    let state = String::from_utf8_lossy(&out.stdout);
    ensure!(!state.trim().is_empty(), "systemd tidak tersedia");
    Ok(format!("{name} · {}", state.trim()))
}

/// Jalankan operasi melalui pengelola layanan sistem atau laporkan OS yang tidak didukung.
#[cfg(windows)]
async fn operate(name: &str, restart: bool) -> Result<String> {
    let invoke = |verb: &'static str| {
        let mut cmd = Command::new(r"C:\Windows\System32\sc.exe");
        cmd.kill_on_drop(true).args([verb, name]);
        async move {
            let out = cmd.output().await?;
            ensure!(out.status.success(), "Windows Service gagal");
            Ok::<_, anyhow::Error>(String::from_utf8_lossy(&out.stdout).into_owned())
        }
    };
    if restart {
        invoke("stop").await?;
        while !invoke("query").await?.contains("STOPPED") {
            tokio::time::sleep(Duration::from_millis(500)).await
        }
        invoke("start").await?;
        while !invoke("query").await?.contains("RUNNING") {
            tokio::time::sleep(Duration::from_millis(500)).await
        }
    }
    invoke("query").await
}

/// Jalankan operasi melalui pengelola layanan sistem atau laporkan OS yang tidak didukung.
#[cfg(not(any(windows, target_os = "linux")))]
async fn operate(_: &str, _: bool) -> Result<String> {
    anyhow::bail!("OS tidak didukung")
}

/// Pastikan hanya nama yang valid dan terdaftar dapat dijalankan.
#[test]
fn deny_by_default() {
    let s = Services {
        enabled: true,
        allowed: vec!["web".into()],
    };
    assert!(s.check("web").is_ok());
    assert!(s.check("db").is_err());
    assert!(!valid("-a") && !valid("a;b") && !valid("a/b"));
    assert!(Services::default().check("web").is_err());
}

/// Uji urutan restart dan pemeriksaan status dengan systemctl tiruan.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn isolated_restart() -> Result<()> {
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = std::env::temp_dir().join(format!("monrusy-test-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let stub = dir.join("systemctl");
    fs::write(
        &stub,
        r#"#!/bin/sh
set -eu
[ "$1" = "--no-ask-password" ] && [ "$3" = "--" ] && [ "$4" = "test.service" ] || exit 1
case "$2" in
  restart) echo active > "$0.state";;
  is-active) cat "$0.state";;
  *) exit 1;;
esac
"#,
    )?;
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o700))?;
    fs::write(dir.join("systemctl.state"), "inactive")?;
    assert_eq!(systemd(&stub, "test", false).await?, "test · inactive");
    assert_eq!(systemd(&stub, "test", true).await?, "test · active");
    fs::remove_file(stub)?;
    fs::remove_file(dir.join("systemctl.state"))?;
    fs::remove_dir(dir)?;
    Ok(())
}
