//! Katalog perintah lokal dan pencarian skill tanpa panggilan model.

use crate::screen::{age, percent, rate};
use monrusy_server::Sample;

/// Perintah bawaan selalu tersedia meski belum ada skill terpasang.
pub const BUILTINS: &[(&str, &str)] = &[
    ("/findskill", "Find skills"),
    ("/status", "Server summary"),
    ("/cpu", "CPU usage"),
    ("/ram", "Memory usage"),
    ("/disk", "All volumes"),
    ("/traffic", "Network traffic"),
    ("/uptime", "System uptime"),
    ("/model", "AI provider"),
    ("/help", "List commands"),
    ("/clear", "Clear chat"),
];

/// Pilihan menu untuk perintah bawaan atau metadata skill.
pub struct Command<'a> {
    pub name: &'a str,
    pub description: &'a str,
    pub path: Option<&'a str>,
}

/// Cari skill berdasarkan nama dan deskripsi tanpa membaca ulang berkas.
pub fn matches<'a>(input: &str, skills: &'a [crate::skills::Skill]) -> Vec<Command<'a>> {
    let query = input.to_lowercase();
    // Pertahankan pintasan lama tanpa menambah entri menu.
    let query = if query.trim_end() == "/trafik" {
        "/traffic".to_owned()
    } else {
        query
    };
    let search = query.strip_prefix("/findskill ");
    let mut options = Vec::new();
    for &(name, description) in BUILTINS {
        if search.is_none() && name.starts_with(query.trim_end()) {
            options.push(Command {
                name,
                description,
                path: None,
            });
        }
    }
    let mut installed = vec![];
    for s in skills {
        let name = s.name.to_lowercase();
        let found = if let Some(words) = search {
            let haystack = format!("{} {}", name, s.description.to_lowercase());
            words.split_whitespace().all(|word| haystack.contains(word))
        } else {
            name.starts_with(query.trim_end())
        };
        if found {
            installed.push(Command {
                name: &s.name,
                description: &s.description,
                path: Some(&s.path),
            });
        }
    }
    if query == "/" {
        options.splice(1..1, installed);
    } else {
        options.extend(installed);
    }
    options.sort_by_key(|c| !c.name.eq_ignore_ascii_case(query.trim_end()));
    options
}

/// Baca sampel terakhir tanpa menyertakan hasil dalam konteks AI.
pub fn report(command: &str, sample: Option<&Sample>) -> String {
    let Some(s) = sample else {
        return "No samples for this host yet.".into();
    };
    let m = &s.metrics;
    let cpu = percent(Some(m.cpu));
    let ram = percent(Some(m.ram));
    let disk = percent(m.disk);
    let traffic = rate(m.bytes_sec);
    let uptime = age(m.uptime as i64);
    let result = match command {
        "/cpu" => format!("CPU usage {cpu}"),
        "/ram" => format!("RAM usage {ram}"),
        "/disk" if !m.volumes.is_empty() => m
            .volumes
            .iter()
            .map(|v| v.report())
            .collect::<Vec<_>>()
            .join("\n"),
        "/disk" if m.disk.is_none() => "Disk data unavailable.".into(),
        "/disk" => format!("Disk usage {disk}"),
        "/traffic" => format!("Network traffic {traffic}"),
        "/uptime" => format!("Uptime {uptime}"),
        "/status" => {
            format!("CPU {cpu} · RAM {ram} · Disk {disk}\nTraffic {traffic} · Uptime {uptime}")
        }
        _ => return "Unknown command.".into(),
    };
    format!(
        "{result}\nSample age · {}",
        age(monrusy_common::now() - s.at)
    )
}
