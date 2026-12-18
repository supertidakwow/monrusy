//! Ringkas laporan keamanan lokal tanpa menjalankan pemindai atau model.

use anyhow::{Context, Result, ensure};
use monrusy_common::valid_id;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// Urutan prioritas mengikuti tingkat dampak laporan.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, Eq, PartialEq, Ord, PartialOrd)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    #[default]
    Unknown,
    Low,
    Medium,
    High,
    Critical,
}

/// Satu temuan tanpa path, deskripsi bebas, atau isi kode.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub source: String,
    pub id: String,
    pub package: String,
    pub installed: String,
    pub fixed: String,
    pub severity: Severity,
    pub kev: bool,
}

impl Finding {
    /// Versi paket boleh berubah selama advisory masih aktif.
    pub fn key(&self) -> (&str, &str, &str) {
        (&self.source, &self.id, &self.package)
    }

    /// Batasi ukuran dan karakter sebelum menampilkan data dari agen.
    fn valid(&self) -> bool {
        valid_id(&self.source)
            && valid_id(&self.id)
            && !self.package.is_empty()
            && !self.installed.is_empty()
            && [&self.package, &self.installed, &self.fixed]
                .iter()
                .all(|s| s.len() <= 128 && s.bytes().all(|b| b.is_ascii_graphic() || b == b' '))
    }
}

/// None menandai laporan tidak lengkap. Jangan tutup temuan sebelumnya.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Batch {
    pub items: Option<Vec<Finding>>,
    pub sources: Vec<String>,
    pub interval_hours: u64,
}

impl Batch {
    /// Batasi payload dan cegah sumber palsu di luar daftar laporan.
    pub fn valid(&self) -> bool {
        (1..=168).contains(&self.interval_hours)
            && (1..=16).contains(&self.sources.len())
            && self.sources.iter().all(|s| valid_id(s))
            && self.sources.windows(2).all(|p| p[0] < p[1])
            && self.items.as_ref().is_none_or(|rows| {
                let mut keys = HashSet::new();
                rows.len() <= 1000
                    && rows.iter().all(|r| {
                        r.valid()
                            && self.sources.contains(&r.source)
                            && keys.insert((r.key(), &r.installed))
                    })
            })
    }
}

/// Konfigurasi laporan pada agen dan kebijakan notifikasi di penerima.
#[derive(Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub enabled: bool,
    pub interval_hours: u64,
    pub max_age_hours: u64,
    pub minimum_severity: Severity,
    pub notify_exploited: bool,
    pub notify_resolved: bool,
    pub reports: BTreeMap<String, PathBuf>,
    pub kev_path: Option<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_hours: 6,
            max_age_hours: 48,
            minimum_severity: Severity::High,
            notify_exploited: true,
            notify_resolved: true,
            reports: BTreeMap::new(),
            kev_path: None,
        }
    }
}

impl Config {
    /// Gateway hanya menerima ringkasan terautentikasi.
    pub fn validate(&self, gateway: bool) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        ensure!(
            (1..=168).contains(&self.interval_hours)
                && (self.interval_hours..=8760).contains(&self.max_age_hours),
            "Invalid security interval or maximum report age"
        );
        if gateway {
            ensure!(
                self.reports.is_empty() && self.kev_path.is_none(),
                "Set security reports and kev_path on agents"
            );
        } else {
            ensure!(
                (1..=16).contains(&self.reports.len()) && self.reports.keys().all(|k| valid_id(k)),
                "Configure 1–16 named [security.reports]"
            );
        }
        Ok(())
    }

    /// Jalankan pembacaan di luar siklus heartbeat.
    pub fn interval(&self) -> Duration {
        Duration::from_secs(self.interval_hours * 3600)
    }

    /// Biarkan temuan lama tetap aktif jika salah satu sumber gagal.
    pub fn collect(&self) -> Batch {
        let items = self
            .read()
            .map_err(|e| eprintln!("Security report incomplete: {e:#}"))
            .ok();
        Batch {
            items,
            sources: self.reports.keys().cloned().collect(),
            interval_hours: self.interval_hours,
        }
    }

    /// Periksa setiap file tanpa mengirim data.
    pub fn read(&self) -> Result<Vec<Finding>> {
        self.validate(false)?;
        let mut kev = HashSet::new();
        if let Some(path) = &self.kev_path {
            let catalog: Catalog = load(path, self.max_age_hours).context("Invalid KEV catalog")?;
            ensure!(!catalog.vulnerabilities.is_empty(), "Empty KEV catalog");
            for entry in catalog.vulnerabilities {
                ensure!(
                    entry.id.starts_with("CVE-") && valid_id(&entry.id),
                    "Invalid KEV ID"
                );
                kev.insert(entry.id);
            }
        }
        let mut rows = BTreeMap::new();
        for (source, path) in &self.reports {
            let report: Report =
                load(path, self.max_age_hours).with_context(|| format!("Cannot read {source}"))?;
            let targets = report
                .targets()
                .with_context(|| format!("Incomplete report for {source}"))?;
            let mut covered = false;
            for result in targets {
                if !matches!(result.class.as_str(), "os-pkgs" | "lang-pkgs") {
                    continue;
                }
                covered = true;
                ensure!(
                    !result.target.is_empty() && !result.kind.is_empty(),
                    "Missing target or type for {source}"
                );
                for v in result.vulnerabilities {
                    let severity = match v.severity.as_str() {
                        "CRITICAL" => Severity::Critical,
                        "HIGH" => Severity::High,
                        "MEDIUM" | "MODERATE" => Severity::Medium,
                        "LOW" => Severity::Low,
                        "UNKNOWN" => Severity::Unknown,
                        _ => anyhow::bail!("Invalid severity in {source}"),
                    };
                    let item = Finding {
                        source: source.clone(),
                        kev: kev.contains(&v.id) || v.aliases.iter().any(|id| kev.contains(id)),
                        id: v.id,
                        package: v.package,
                        installed: v.installed,
                        fixed: v.fixed,
                        severity,
                    };
                    ensure!(item.valid(), "Invalid advisory fields in {source}");
                    let key = (
                        source,
                        item.id.clone(),
                        item.package.clone(),
                        item.installed.clone(),
                    );
                    rows.entry(key)
                        .and_modify(|r: &mut Finding| {
                            r.severity = r.severity.max(severity);
                            r.kev |= item.kev;
                        })
                        .or_insert(item);
                    ensure!(
                        rows.len() <= 1000,
                        "More than 1000 findings, review report separately"
                    );
                }
            }
            ensure!(covered, "No package results for {source}");
        }
        Ok(rows.into_values().collect())
    }
}

/// Baca satu file reguler maksimal 8 MiB. Abaikan kolom yang tidak dibutuhkan.
fn load<T: serde::de::DeserializeOwned>(path: &Path, hours: u64) -> Result<T> {
    const MAX: u64 = 8 * 1024 * 1024;
    let meta = path.metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= MAX,
        "Expected regular file up to 8 MiB"
    );
    ensure!(
        SystemTime::now().duration_since(meta.modified()?)? <= Duration::from_secs(hours * 3600),
        "Stale report"
    );
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    File::open(path)?.take(MAX + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX, "Report too large");
    Ok(serde_json::from_slice(&bytes)?)
}

#[derive(Deserialize)]
struct Catalog {
    vulnerabilities: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    #[serde(rename = "cveID")]
    id: String,
}

/// Kenali Trivy v2 dan OSV-Scanner tanpa menyimpan JSON mentah.
#[derive(Deserialize)]
struct Report {
    #[serde(rename = "SchemaVersion")]
    version: Option<u8>,
    #[serde(rename = "Results")]
    trivy: Option<Vec<Target>>,
    results: Option<Vec<OsvSource>>,
    errors: Option<Vec<serde::de::IgnoredAny>>,
}

impl Report {
    /// Jangan menganggap laporan tanpa cakupan sebagai bukti perbaikan.
    fn targets(self) -> Result<Vec<Target>> {
        ensure!(
            self.errors.is_none_or(|errors| errors.is_empty()),
            "Source errors"
        );
        match (self.version, self.trivy, self.results) {
            (Some(2), Some(rows), None) => Ok(rows),
            (None, None, Some(sources)) => {
                let mut rows = Vec::new();
                for src in sources {
                    let mut vulnerabilities = Vec::new();
                    for pkg in src.packages {
                        for issue in pkg.vulnerabilities {
                            vulnerabilities.push(Advisory {
                                id: issue.id,
                                aliases: issue.aliases,
                                package: pkg.package.name.clone(),
                                installed: pkg.package.version.clone(),
                                severity: issue
                                    .database_specific
                                    .and_then(|d| d.severity)
                                    .unwrap_or_else(|| "UNKNOWN".into())
                                    .to_ascii_uppercase(),
                                fixed: String::new(),
                            });
                        }
                    }
                    rows.push(Target {
                        class: "lang-pkgs".into(),
                        kind: src.source.kind,
                        target: src.source.path,
                        vulnerabilities,
                    });
                }
                Ok(rows)
            }
            _ => anyhow::bail!("Expected Trivy v2 or OSV-Scanner JSON"),
        }
    }
}

#[derive(Deserialize)]
struct OsvSource {
    source: Origin,
    packages: Vec<OsvPackage>,
}
#[derive(Deserialize)]
struct Origin {
    path: String,
    #[serde(rename = "type")]
    kind: String,
}
#[derive(Deserialize)]
struct OsvPackage {
    package: Package,
    #[serde(default)]
    vulnerabilities: Vec<OsvIssue>,
}
#[derive(Deserialize)]
struct Package {
    name: String,
    version: String,
}
#[derive(Deserialize)]
struct OsvIssue {
    id: String,
    #[serde(default)]
    aliases: Vec<String>,
    database_specific: Option<Details>,
}
#[derive(Deserialize)]
struct Details {
    severity: Option<String>,
}

#[derive(Deserialize)]
struct Target {
    #[serde(rename = "Class")]
    class: String,
    #[serde(rename = "Target")]
    target: String,
    #[serde(rename = "Type", default)]
    kind: String,
    #[serde(rename = "Vulnerabilities", default)]
    vulnerabilities: Vec<Advisory>,
}
#[derive(Deserialize)]
struct Advisory {
    #[serde(skip)]
    aliases: Vec<String>,
    #[serde(rename = "VulnerabilityID")]
    id: String,
    #[serde(rename = "PkgName")]
    package: String,
    #[serde(rename = "InstalledVersion")]
    installed: String,
    #[serde(rename = "FixedVersion", default)]
    fixed: String,
    #[serde(rename = "Severity")]
    severity: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    /// Abaikan metadata sensitif, gabungkan duplikat dan tandai KEV.
    #[test]
    fn local_reports() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let report = dir.path().join("os.json");
        let kev = dir.path().join("kev.json");
        fs::write(&kev, r#"{"vulnerabilities":[{"cveID":"CVE-2099-1234"}]}"#)?;
        let cfg = Config {
            enabled: true,
            kev_path: Some(kev),
            reports: BTreeMap::from([("host".to_owned(), report.clone())]),
            ..Default::default()
        };
        assert!(cfg.collect().items.is_none());
        let v = json!({"VulnerabilityID":"CVE-2099-1234","PkgName":"demo","InstalledVersion":"1","FixedVersion":"2","Severity":"LOW","Description":"sensitive"});
        let mut input = json!({"SchemaVersion":2,"Results":[{"Target":"/private","Class":"os-pkgs","Type":"example","Vulnerabilities":[v,v]}]});
        fs::write(&report, input.to_string())?;
        let batch = cfg.collect();
        assert!(batch.valid());
        let rows = batch.items.as_ref().unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].kev && rows[0].fixed == "2");
        let payload = serde_json::to_string(&batch)?;
        assert!(!payload.contains("sensitive") && !payload.contains("/private"));
        input["Results"][0]["Vulnerabilities"] = json!([]);
        fs::write(&report, input.to_string())?;
        assert!(cfg.read()?.is_empty());
        input["Results"][0]["Class"] = json!("secret");
        fs::write(&report, input.to_string())?;
        assert!(cfg.read().is_err());
        let osv = json!({"results":[{"source":{"path":"private","type":"lockfile"},"packages":[
        {"package":{"name":"demo","version":"1"},"vulnerabilities":[
            {"id":"GHSA-demo","aliases":["CVE-2099-1234"],"database_specific":{"severity":"MODERATE"}}
        ]}]}]});
        fs::write(&report, osv.to_string())?;
        let rows = cfg.read()?;
        assert!(rows[0].kev && rows[0].severity == Severity::Medium);
        fs::write(&report, "{")?;
        assert!(cfg.collect().items.is_none());
        File::create(&report)?.set_len(8 * 1024 * 1024 + 1)?;
        assert!(cfg.read().is_err());
        Ok(())
    }
}
