//! Titik masuk agen untuk instalasi lama.

/// Baca berkas konfigurasi dari argumen pertama atau gunakan `agent.toml`.
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cfg = toml::from_str(&std::fs::read_to_string(
        std::env::args().nth(1).unwrap_or("agent.toml".into()),
    )?)?;
    monrusy_agent::connect(cfg).await
}
