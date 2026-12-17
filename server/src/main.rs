#[tokio::main]
async fn main() -> anyhow::Result<()> {
    monrusy_server::start(&std::env::args().nth(1).unwrap_or("server.toml".into())).await
}
