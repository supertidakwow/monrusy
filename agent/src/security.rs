//! Pembacaan laporan terjadwal terpisah dari pengiriman metrik.
use anyhow::Result;

#[cfg(feature = "security")]
pub use monrusy_security::Config;

/// Tolak aktivasi yang tidak didukung binary.
#[cfg(not(feature = "security"))]
#[derive(Default, serde::Deserialize)]
pub struct Config {
    #[serde(default)]
    enabled: bool,
}

/// Periksa konfigurasi saat mulai dan isi laporan saat doctor.
pub fn check(config: &Config, gateway: bool, doctor: bool) -> Result<()> {
    #[cfg(not(feature = "security"))]
    {
        let _ = (gateway, doctor);
        anyhow::ensure!(!config.enabled, "Rebuild Monrusy with --features security");
    }
    #[cfg(feature = "security")]
    {
        config.validate(gateway)?;
        if doctor && config.enabled && !gateway {
            println!(
                "Security reports readable · {} findings",
                config.read()?.len()
            );
        }
    }
    Ok(())
}

/// Kirim hanya ringkasan ke gateway. Jangan sertakan laporan mentah.
#[cfg(feature = "security")]
pub(super) fn start(
    config: Config,
    host: &str,
    client: reqwest::Client,
    mut url: reqwest::Url,
    token: String,
) {
    url.set_path(&format!("/api/v1/security/{host}"));
    tokio::spawn(async move {
        loop {
            let source = config.clone();
            match tokio::task::spawn_blocking(move || source.collect()).await {
                Ok(batch) => {
                    let result = client
                        .post(url.clone())
                        .bearer_auth(&token)
                        .json(&batch)
                        .send()
                        .await
                        .and_then(reqwest::Response::error_for_status);
                    if let Err(error) = result {
                        eprintln!("Security upload failed: {error}");
                    }
                }
                Err(error) => eprintln!("Security worker failed: {error}"),
            }
            tokio::time::sleep(config.interval()).await;
        }
    });
}
