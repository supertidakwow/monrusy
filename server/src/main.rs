//! Titik masuk server untuk instalasi lama.

/// Jalankan konfigurasi yang diberikan atau gunakan `server.toml`.
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    monrusy_server::start(&std::env::args().nth(1).unwrap_or("server.toml".into())).await
}
