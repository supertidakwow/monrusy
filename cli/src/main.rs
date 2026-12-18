//! Antarmuka perintah Monrusy dan pemilihan sumber data terminal.

/// Percakapan AI sesuai permintaan.
mod chat;
/// Perintah dan skill lokal terminal.
mod commands;
/// Pembaca log lokal dan pengaturan tampilan.
mod logs;
/// Tata letak dan warna dashboard.
mod screen;
/// Penemuan skill lokal.
mod skills;
/// Siklus pembaruan data dan input pengguna.
mod tui;

use anyhow::{Result, ensure};
use monrusy_server::ViewSource;
use std::{
    env,
    io::{self, IsTerminal},
    path::Path,
};

/// Panduan teks untuk terminal dan keluaran yang dialihkan.
const HELP: &str = "MONRUSY  /  Server monitor

  monrusy tui [file.toml]      Open the read-only dashboard
  monrusy tui --local [file]   Monitor this machine directly
  monrusy init [file.toml]     Create a configuration file
  monrusy start [file.toml]    Start monitoring and the bot
  monrusy status [file.toml]   Show the latest sample
  monrusy doctor [file.toml]   Check config, credentials and Docker access
  monrusy version              Show the version

Run monrusy to choose a role on first launch or open your existing dashboard.
The default configuration file is monrusy.toml.";

/// Buka TUI pada terminal interaktif atau teruskan perintah ke runtime.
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
                "The TUI needs an interactive terminal. Use monrusy status for plain text."
            );
            let local = args.get(1).is_some_and(|s| s == "--local");
            ensure!(
                args.len() <= if local { 3 } else { 2 },
                "monrusy tui [--local] [file.toml]"
            );
            let path = args
                .get(if local { 2 } else { 1 })
                .map(String::as_str)
                .unwrap_or("monrusy.toml");
            if local && args.len() == 3 {
                ensure!(Path::new(path).is_file(), "AI configuration file not found");
            }
            let source = match args.get(1).map(String::as_str) {
                Some("--local") => ViewSource::Local("local".into()),
                None if !Path::new("monrusy.toml").try_exists()? => {
                    return monrusy_server::init("monrusy.toml");
                }
                path => monrusy_server::view_source(path.unwrap_or("monrusy.toml"))?,
            };
            tui::run(source, path).await?;
        }
        Some("init" | "start" | "status" | "doctor" | "version" | "--version") => {
            monrusy_server::cli().await?
        }
        Some(other) => anyhow::bail!("Unknown command: {other}\n\n{HELP}"),
    }
    Ok(())
}
