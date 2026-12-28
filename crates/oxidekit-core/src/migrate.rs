use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineKind {
    Php,
    Nginx,
    Apache,
    Mysql,
}

impl EngineKind {
    pub fn folder_name(&self) -> &'static str {
        match self {
            EngineKind::Php => "php",
            EngineKind::Nginx => "nginx",
            EngineKind::Apache => "apache",
            EngineKind::Mysql => "mysql",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            EngineKind::Php => "PHP",
            EngineKind::Nginx => "Nginx",
            EngineKind::Apache => "Apache",
            EngineKind::Mysql => "MySQL / MariaDB",
        }
    }
}

#[derive(Debug, Clone)]
pub struct DetectedToolchain {
    pub engine: EngineKind,
    pub version_name: String,
    pub source_path: PathBuf,
    pub source_label: String,
    pub already_exists: bool,
}

/// Memindai toolchain (biner PHP, Nginx, Apache, MySQL/MariaDB)
/// dari instalasi Laragon (`C:\laragon`) atau XAMPP (`C:\xampp`).
pub fn scan_toolchains(
    install_root: &Path,
    source_label: &str,
    oxide_base_dir: &Path,
) -> Vec<DetectedToolchain> {
    let mut found = Vec::new();
    let bin_root = oxide_base_dir.join("bin");

    // 1. Pola Laragon: <root>\bin\<engine>\<versi>
    let laragon_bin = install_root.join("bin");
    if laragon_bin.is_dir() {
        let engines = [
            (EngineKind::Php, "php"),
            (EngineKind::Nginx, "nginx"),
            (EngineKind::Apache, "apache"),
            (EngineKind::Mysql, "mysql"),
            (EngineKind::Mysql, "mariadb"),
        ];

        for (engine, sub) in engines {
            let dir = laragon_bin.join(sub);
            if !dir.is_dir() {
                continue;
            }
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if !path.is_dir() {
                        continue;
                    }
                    let version_name = entry.file_name().to_string_lossy().to_string();
                    let dest = bin_root.join(engine.folder_name()).join(&version_name);
                    found.push(DetectedToolchain {
                        engine: engine.clone(),
                        version_name,
                        source_path: path,
                        source_label: source_label.to_string(),
                        already_exists: dest.exists(),
                    });
                }
            }
        }
    }

    // 2. Pola XAMPP: <root>\php, <root>\apache, <root>\mysql (tanpa subfolder versi)
    let xampp_engines = [
        (EngineKind::Php, "php", "php-xampp"),
        (EngineKind::Apache, "apache", "apache-xampp"),
        (EngineKind::Mysql, "mysql", "mysql-xampp"),
    ];
    for (engine, sub, default_name) in xampp_engines {
        let dir = install_root.join(sub);
        // Pastikan bukan folder kosong dan belum terdeteksi dari pola Laragon
        if dir.is_dir() && !laragon_bin.is_dir() {
            let dest = bin_root.join(engine.folder_name()).join(default_name);
            found.push(DetectedToolchain {
                engine,
                version_name: default_name.to_string(),
                source_path: dir,
                source_label: source_label.to_string(),
                already_exists: dest.exists(),
            });
        }
    }

    found.sort_by(|a, b| {
        a.engine
            .folder_name()
            .cmp(b.engine.folder_name())
            .then_with(|| {
                a.version_name
                    .to_lowercase()
                    .cmp(&b.version_name.to_lowercase())
            })
    });
    found
}

/// Mendeteksi otomatis folder instalasi default Laragon dan XAMPP di Windows
pub fn detect_default_installs() -> Vec<(String, PathBuf)> {
    let candidates = [("Laragon", r"C:\laragon"), ("XAMPP", r"C:\xampp")];
    candidates
        .iter()
        .filter_map(|(label, path_str)| {
            let p = PathBuf::from(path_str);
            if p.is_dir() {
                Some((label.to_string(), p))
            } else {
                None
            }
        })
        .collect()
}

/// Menyalin folder toolchain secara rekursif ke `oxide_base_dir\bin\<engine>\<version_name>`.
/// Untuk MySQL/MariaDB, folder `data` sengaja dilewati agar tidak menyalin database lokal / InnoDB.
pub fn copy_toolchain(item: &DetectedToolchain, oxide_base_dir: &Path) -> Result<PathBuf, String> {
    crate::process::ensure_runtime_dirs(oxide_base_dir)?;

    let dest = oxide_base_dir
        .join("bin")
        .join(item.engine.folder_name())
        .join(&item.version_name);

    let skip_data_dir = item.engine == EngineKind::Mysql;
    copy_dir_recursive(&item.source_path, &dest, skip_data_dir)
        .map_err(|e| format!("Gagal menyalin '{}': {}", item.version_name, e))?;

    match item.engine {
        EngineKind::Apache => {
            crate::process::sanitize_apache_httpd_conf(&dest.join("conf").join("httpd.conf"), None)?;
        }
        EngineKind::Php => {
            let php_ini = dest.join("php.ini");
            if php_ini.is_file() {
                if let Ok(content) = fs::read_to_string(&php_ini) {
                    let sanitized =
                        crate::process::sanitize_php_ini_content(&content, None, None, None);
                    fs::write(&php_ini, sanitized)
                        .map_err(|e| format!("Gagal sanitasi php.ini: {}", e))?;
                }
            }
        }
        _ => {}
    }

    Ok(dest)
}

fn copy_dir_recursive(src: &Path, dst: &Path, skip_mysql_data: bool) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_name = entry.file_name();
        let name_str = file_name.to_string_lossy().to_lowercase();

        // Lewati folder `data` milik MySQL/MariaDB agar aman
        if skip_mysql_data && name_str == "data" && entry.path().is_dir() {
            continue;
        }

        let src_path = entry.path();
        let dst_path = dst.join(&file_name);

        if src_path.is_dir() {
            copy_dir_recursive(&src_path, &dst_path, false)?;
        } else {
            fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}
