#[tokio::main]
async fn main() -> anyhow::Result<()> {
    monrusy_server::cli().await
}
