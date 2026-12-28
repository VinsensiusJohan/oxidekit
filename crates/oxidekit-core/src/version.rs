use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhpThreadSafety {
    ThreadSafe,
    NonThreadSafe,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct ServiceVersion {
    pub name: String,
    pub path: PathBuf,
}

pub fn scan_versions<P: AsRef<Path>>(bin_dir: P, engine: &str) -> Vec<ServiceVersion> {
    let engine_dir = bin_dir.as_ref().join(engine);
    let Ok(entries) = fs::read_dir(engine_dir) else {
        return Vec::new();
    };

    let mut versions: Vec<ServiceVersion> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                let name = entry.file_name().to_string_lossy().to_string();
                Some(ServiceVersion { name, path })
            } else {
                None
            }
        })
        .collect();

    versions.sort_by(|a, b| a.name.cmp(&b.name));
    versions
}

pub fn detect_php_thread_safety<P: AsRef<Path>>(php_dir: P) -> PhpThreadSafety {
    let dir = php_dir.as_ref();
    let Ok(entries) = fs::read_dir(dir) else {
        return PhpThreadSafety::Unknown;
    };

    let mut has_apache_dll = false;
    let mut has_php_cgi = false;

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if name.starts_with("php") && name.contains("apache") && name.ends_with(".dll") {
            has_apache_dll = true;
        } else if name == "php-cgi.exe" {
            has_php_cgi = true;
        }
    }

    if has_apache_dll {
        PhpThreadSafety::ThreadSafe
    } else if has_php_cgi {
        PhpThreadSafety::NonThreadSafe
    } else {
        PhpThreadSafety::Unknown
    }
}