//! Pengujian panduan konfigurasi melalui binary CLI.

use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

/// Pastikan setiap mode dapat dibuat dan konfigurasi lama tetap utuh.
#[test]
fn wizard_creates_all_modes_and_preserves_existing_config() {
    let root = std::env::temp_dir().join(format!("monrusy-init-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    for (mode, input) in [
        ("standalone", "\n\n42\ny\ndemo\n"),
        ("connect", "2\n\nhttps://gateway.example.org\n\n"),
        ("gateway", "3\n\n\n\n"),
    ] {
        let path = root.join(mode);
        let init = || {
            let mut child = Command::new(env!("CARGO_BIN_EXE_monrusy"))
                .arg("init")
                .arg(&path)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(input.as_bytes())
                .unwrap();
            child.wait_with_output().unwrap()
        };
        let output = init();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(&format!("mode = \"{mode}\"")));
        let cfg: toml::Table = toml::from_str(&text).unwrap();
        if mode == "gateway" {
            assert!(!cfg.contains_key("docker"));
        } else {
            assert_eq!(cfg["docker"]["enabled"].as_bool(), Some(false));
        }
        assert!(!init().status.success());
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        fs::remove_file(path).unwrap();
    }
    fs::remove_dir(root).unwrap();
}
