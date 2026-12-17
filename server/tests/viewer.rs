//! Pengujian akses database oleh dashboard terminal.

use anyhow::Result;
use monrusy_server::{ViewSource, view_source};
use std::fs;

/// Pastikan pembaca tidak membuat database dan hanya menampilkan mesin lokal.
#[tokio::test]
async fn standalone_viewer_reads_existing_database_only() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("monrusy-view-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let path = dir.join("monitor.toml");
    let file = dir.join("monitor.db");
    let db_url = format!("sqlite://{}?mode=rwc", file.display());
    fs::write(
        &path,
        format!(
            "id='web01'\ndatabase={}\n",
            toml::Value::String(db_url.clone())
        ),
    )?;
    let ViewSource::Archive(reader) = view_source(path.to_str().unwrap())? else {
        panic!()
    };
    assert!(reader.snapshot("").await.is_err());
    assert!(!file.exists());
    let db = sqlx::SqlitePool::connect(&db_url).await?;
    sqlx::raw_sql(include_str!("../src/schema.sql"))
        .execute(&db)
        .await?;
    sqlx::query(
        "INSERT INTO incidents(host,kind,opened) VALUES('other','RAM',1),('web01','CPU',2)",
    )
    .execute(&db)
    .await?;
    let data = reader.snapshot("other").await?;
    assert_eq!(data.selected, "web01");
    assert_eq!(data.active, 1);
    assert_eq!(data.incidents[0].kind, "CPU");
    assert!(!data.online);
    reader.close().await;
    db.close().await;
    fs::remove_file(file)?;
    fs::remove_file(path)?;
    fs::remove_dir(dir)?;
    Ok(())
}
