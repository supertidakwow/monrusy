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
