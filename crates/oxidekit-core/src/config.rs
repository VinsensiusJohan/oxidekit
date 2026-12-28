use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum ConfigError {
    #[error("Gagal membaca file config: {0}")]
    Read(#[from] std::io::Error),
    #[error("Gagal parsing config.toml: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("Gagal serialize config.toml: {0}")]
    Serialize(#[from] toml::ser::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OxideConfig {
    pub general: GeneralConfig,
    pub ports: PortConfig,
    pub versions: VersionConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneralConfig {
    pub web_server: String,
    pub document_root: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortConfig {
    pub http: u16,
    pub https: u16,
    pub mysql: u16,
    #[serde(default = "default_apache_port")]
    pub apache: u16,
    #[serde(default = "default_php_port")]
    pub php: u16,
}

fn default_apache_port() -> u16 {
    8080
}

fn default_php_port() -> u16 {
    9000
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionConfig {
    pub apache: Option<String>,
    pub nginx: Option<String>,
    pub php: Option<String>,
    pub mysql: Option<String>,
}

impl Default for OxideConfig {
    fn default() -> Self {
        Self {
            general: GeneralConfig {
                web_server: "apache".to_string(),
                document_root: "www".to_string(),
            },
            ports: PortConfig {
                http: 8081,
                https: 443,
                apache: 8080,
                php: 9000,
                mysql: 3307,
            },
            versions: VersionConfig {
                apache: None,
                nginx: None,
                php: None,
                mysql: None,
            },
        }
    }
}

impl OxideConfig {
    pub fn load_or_create<P: AsRef<Path>>(path: P) -> Result<Self, ConfigError> {
        let p = path.as_ref();
        if p.exists() {
            let content = fs::read_to_string(p)?;
            let config: OxideConfig = toml::from_str(&content)?;
            Ok(config)
        } else {
            let config = OxideConfig::default();
            config.save(p)?;
            Ok(config)
        }
    }

    pub fn save<P: AsRef<Path>>(&self, path: P) -> Result<(), ConfigError> {
        let content = toml::to_string_pretty(self)?;
        fs::write(path, content)?;
        Ok(())
    }
}
