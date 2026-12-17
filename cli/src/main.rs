mod screen;
mod tui;

use anyhow::{Result, ensure};
use monrusy_server::ViewSource;
use std::{
    env,
    io::{self, IsTerminal},
    path::Path,
};

const HELP: &str = "MONRUSY  /  Monitor server

  monrusy tui [file.toml]    Dashboard interaktif · baca saja
  monrusy tui --local        Pantau mesin ini tanpa konfigurasi
  monrusy init [file.toml]   Buat konfigurasi dengan panduan
  monrusy start [file.toml]  Jalankan monitoring dan bot
  monrusy status [file.toml] Lihat sampel terakhir
  monrusy doctor [file.toml] Periksa konfigurasi dan kredensial
  monrusy version            Tampilkan versi

Tanpa argumen, terminal interaktif membuka TUI. File default: monrusy.toml.";

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let interactive = io::stdout().is_terminal() && io::stdin().is_terminal();
    match args.first().map(String::as_str) {
        None if !interactive => println!("{HELP}"),
        Some("help" | "-h" | "--help") => {
            use crossterm::style::{Color, Stylize};
            if io::stdout().is_terminal()
                && env::var_os("NO_COLOR").is_none()
                && crossterm::terminal::size().is_ok_and(|(w, _)| w >= 48)
            {
                for (row, shade) in screen::LOGO.iter().zip(screen::GRADIENT) {
                    println!("{}", row.with(Color::AnsiValue(shade)));
                }
                println!();
            }
            println!("{HELP}");
        }
        None | Some("tui") => {
            ensure!(
                interactive,
                "TUI memerlukan terminal interaktif. Gunakan monrusy status untuk output teks."
            );
            ensure!(args.len() <= 2, "monrusy tui [file.toml | --local]");
            let source = match args.get(1).map(String::as_str) {
                Some("--local") => ViewSource::Local("lokal".into()),
                None if !Path::new("monrusy.toml").try_exists()? => {
                    ViewSource::Local("lokal".into())
                }
                path => monrusy_server::view_source(path.unwrap_or("monrusy.toml"))?,
            };
            tui::run(source).await?;
        }
        Some("init" | "start" | "status" | "doctor" | "version" | "--version") => {
            monrusy_server::cli().await?
        }
        Some(other) => anyhow::bail!("Perintah tidak dikenal: {other}\n\n{HELP}"),
    }
    Ok(())
}
