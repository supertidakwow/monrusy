//! Temukan metadata SKILL.md dari direktori skill lokal.

use serde::Deserialize;
use std::{
    collections::HashSet,
    env, fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

/// Informasi yang boleh ditampilkan tanpa menjalankan instruksi skill.
#[derive(Debug)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub path: String,
}

/// Hanya dua kolom YAML yang dibutuhkan menu.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Metadata {
    name: String,
    description: String,
}

/// Batasi pembacaan ke bagian YAML dan abaikan isi instruksi.
fn metadata(path: &Path) -> Option<Metadata> {
    if !path.is_file() {
        return None;
    }
    let mut lines = BufReader::new(fs::File::open(path).ok()?.take(32768)).lines();
    if lines.next()?.ok()?.trim_start_matches('\u{feff}').trim() != "---" {
        return Some(Metadata::default());
    }
    let mut header = String::new();
    for line in lines {
        let line = line.ok()?;
        if line.trim_end() == "---" {
            return serde_yaml_ng::from_str(&header).ok();
        }
        header.push_str(&line);
        header.push('\n');
    }
    None
}

/// Buang karakter kontrol sebelum teks masuk terminal.
fn clean(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(1024)
        .collect()
}

/// Cari direktori standar pengguna dan proyek hingga akar repositori.
pub fn discover() -> Vec<Skill> {
    let mut roots = Vec::new();
    let mut add = |base: &Path| {
        for dir in [
            ".agents",
            ".codex",
            ".claude",
            ".cursor",
            ".github",
            ".gemini",
            ".gemini/antigravity",
            ".config/agents",
            ".copilot",
            ".opencode",
            ".config/opencode",
            ".monrusy",
        ] {
            roots.push(base.join(dir).join("skills"));
        }
    };
    if let Ok(cwd) = env::current_dir() {
        for base in cwd.ancestors() {
            add(base);
            if base.join(".git").exists() {
                break;
            }
        }
    }
    if let Some(home) = env::home_dir() {
        add(&home);
    }
    for var in ["CODEX_HOME", "CLAUDE_CONFIG_DIR"] {
        if let Some(dir) = env::var_os(var) {
            roots.push(PathBuf::from(dir).join("skills"));
        }
    }
    if let Some(paths) = env::var_os("MONRUSY_SKILL_PATH") {
        roots.extend(env::split_paths(&paths).filter(|p| p.is_absolute()));
    }
    scan(roots)
}

/// Ikuti tautan direktori skill, batasi kedalaman dan hindari siklus.
fn scan(roots: Vec<PathBuf>) -> Vec<Skill> {
    let mut seen = HashSet::new();
    let mut files = HashSet::new();
    let mut pending: Vec<_> = roots.into_iter().rev().map(|p| (p, 0)).collect();
    let mut skills = vec![];
    while let Some((dir, depth)) = pending.pop() {
        let Ok(real) = dir.canonicalize() else {
            continue;
        };
        if !seen.insert(real) {
            continue;
        }
        let path = dir.join("SKILL.md");
        if let Ok(file) = path.canonicalize() {
            if files.insert(file)
                && let Some(meta) = metadata(&path)
            {
                let fallback = dir.file_name().unwrap_or_default().to_string_lossy();
                let name = clean(if meta.name.trim().is_empty() {
                    &fallback
                } else {
                    &meta.name
                });
                let name = name.replace([' ', '/', '\\'], "-");
                if !name.is_empty() && name.len() <= 128 {
                    skills.push(Skill {
                        name: format!("/{name}"),
                        description: clean(&meta.description),
                        path: path
                            .to_string_lossy()
                            .chars()
                            .filter(|c| !c.is_control())
                            .collect(),
                    });
                }
            }
            continue;
        }
        if depth >= 4 || (depth > 0 && dir.is_symlink()) {
            continue;
        }
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten().take(4096) {
                let child = entry.path();
                if child.is_dir()
                    && !matches!(
                        entry.file_name().to_str(),
                        Some(".git" | "node_modules" | "target")
                    )
                {
                    pending.push((child, depth + 1));
                }
            }
        }
    }
    skills.sort_by(|a, b| (&a.name, &a.path).cmp(&(&b.name, &b.path)));
    // Nama perintah bawaan tetap tersedia meski ada skill bernama sama.
    let mut names: HashSet<_> = crate::commands::BUILTINS
        .iter()
        .map(|(name, _)| name.to_string())
        .collect();
    for s in &mut skills {
        let base = s.name.clone();
        let mut i = 1;
        while !names.insert(s.name.to_lowercase()) {
            i += 1;
            s.name = format!("{base}-{i}");
        }
    }
    skills
}

/// Uji metadata, benturan nama, dan tautan tanpa mengakses profil pengguna.
#[cfg(test)]
mod tests {
    use super::*;

    /// Pertahankan skill berbeda yang memakai nama perintah sama.
    #[test]
    fn installed_skills() -> std::io::Result<()> {
        let root = tempfile::tempdir()?;
        for folder in ["a", "b/nested", "fallback", "broken"] {
            let dir = root.path().join(folder);
            fs::create_dir_all(&dir)?;
            let text = match folder {
                "broken" => "---\nname: [\n---",
                "fallback" => "# Skill tanpa metadata",
                _ => {
                    "---\r\nname: disk\r\ndescription: >-\r\n  Baca ruang\r\n  penyimpanan\r\n---\r\nInstruksi rahasia"
                }
            };
            fs::write(dir.join("SKILL.md"), text)?;
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.path().join("a"), root.path().join("alias"))?;
        let skills = scan(vec![root.path().to_owned(), root.path().to_owned()]);
        assert_eq!(
            skills.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            ["/disk-2", "/disk-3", "/fallback"]
        );
        assert_eq!(skills[0].description, "Baca ruang penyimpanan");
        assert_eq!(
            crate::commands::matches("/findskill ruang", &skills).len(),
            2
        );
        assert_eq!(crate::commands::matches("/disk", &skills)[0].path, None);
        Ok(())
    }
}
