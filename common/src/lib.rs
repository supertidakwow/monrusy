use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Metrics {
    pub id: String,
    pub os: String,
    pub cpu: f64,
    pub ram: f64,
    pub disk: Option<f64>,
    pub bytes_sec: u64,
    pub uptime: u64,
}

impl Metrics {
    pub fn valid(&self) -> bool {
        valid_id(&self.id)
            && valid_id(&self.os)
            && [Some(self.cpu), Some(self.ram), self.disk]
                .into_iter()
                .flatten()
                .all(|v| (0.0..=100.0).contains(&v))
    }
}
pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Task {
    pub id: String,
    pub host: String,
    pub action: Action,
    pub expires: i64,
}
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Top,
    Disk,
    Network,
    Services,
    Status(String),
    Restart(String),
}
#[derive(Serialize, Deserialize)]
pub struct Report {
    pub id: String,
    pub result: String,
}
pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
