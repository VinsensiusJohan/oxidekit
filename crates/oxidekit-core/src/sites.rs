use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct SiteEntry {
    pub name: String,
    pub path: String,
    pub domain: String,
    pub port: u16,
}

impl SiteEntry {
    pub fn url(&self) -> String {
        format!("http://{}:{}/", self.domain, self.port)
    }
}

/// Membuat path folder `etc/nginx/sites-enabled` jika belum ada
pub fn ensure_sites_dir(base_dir: &Path) -> std::io::Result<PathBuf> {
    let dir = base_dir.join("etc").join("nginx").join("sites-enabled");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Menormalisasi path Windows menjadi format slash `/` untuk Nginx
fn to_nginx_path(raw: &str) -> String {
    raw.trim().trim_end_matches(['\\', '/']).replace('\\', "/")
}

/// Menyimpan satu konfigurasi server block Nginx untuk proyek tertentu
pub fn add_site(
    base_dir: &Path,
    name: &str,
    raw_path: &str,
    port: u16,
    php_port: u16,
    domain: Option<&str>,
) -> Result<SiteEntry, String> {
    let clean_name = name.trim().to_lowercase().replace(' ', "-");
    if clean_name.is_empty() {
        return Err("Nama site tidak boleh kosong.".to_string());
    }

    let path_obj = Path::new(raw_path.trim());
    if !path_obj.exists() || !path_obj.is_dir() {
        return Err(format!("Folder tidak ditemukan: {}", raw_path));
    }

    let nginx_root = to_nginx_path(raw_path);
    let site_domain = domain
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| format!("{}.localhost", clean_name));

    let sites_dir = ensure_sites_dir(base_dir).map_err(|e| e.to_string())?;
    let conf_path = sites_dir.join(format!("{}.conf", clean_name));

    let conf_content = format!(
        r#"# Generated automatically by OxideKit
# root_path: {root}
# port: {port}
# domain: {domain}

server {{
    listen       {port};
    server_name  {domain};

    root   "{root}";
    index  index.php index.html index.htm;

    location / {{
        try_files $uri $uri/ /index.php?$query_string;
    }}

    location ~ \.php$ {{
        fastcgi_pass   127.0.0.1:{php_port};
        fastcgi_index  index.php;
        fastcgi_param  SCRIPT_FILENAME  $document_root$fastcgi_script_name;
        include        fastcgi_params;
    }}
}}
"#,
        root = nginx_root,
        port = port,
        php_port = php_port,
        domain = site_domain,
    );

    fs::write(&conf_path, conf_content).map_err(|e| e.to_string())?;

    Ok(SiteEntry {
        name: clean_name,
        path: nginx_root,
        domain: site_domain,
        port,
    })
}

/// Membaca semua site yang sudah terdaftar dari folder `sites-enabled/`
pub fn list_sites(base_dir: &Path) -> Vec<SiteEntry> {
    let default_port = crate::OxideConfig::load_or_create(base_dir.join("config.toml"))
        .unwrap_or_default()
        .ports
        .http;
    let sites_dir = base_dir.join("etc").join("nginx").join("sites-enabled");
    let mut sites = Vec::new();
    let Ok(entries) = fs::read_dir(sites_dir) else {
        return sites;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("conf") {
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("unknown")
                .to_string();
            let content = fs::read_to_string(&path).unwrap_or_default();

            let mut root_path = String::new();
            let mut domain = format!("{}.localhost", name);
            let mut port = default_port;

            for line in content.lines() {
                let t = line.trim();
                if let Some(v) = t.strip_prefix("# root_path:") {
                    root_path = v.trim().to_string();
                } else if let Some(v) = t.strip_prefix("# domain:") {
                    domain = v.trim().to_string();
                } else if let Some(v) = t.strip_prefix("# port:") {
                    if let Ok(p) = v.trim().parse::<u16>() {
                        port = p;
                    }
                }
            }

            sites.push(SiteEntry {
                name,
                path: root_path,
                domain,
                port,
            });
        }
    }

    sites.sort_by(|a, b| a.name.cmp(&b.name));
    sites
}

/// Menghapus site berdasarkan nama
pub fn remove_site(base_dir: &Path, name: &str) -> Result<(), String> {
    let clean_name = name.trim().to_lowercase().replace(' ', "-");
    let conf_path = base_dir
        .join("etc")
        .join("nginx")
        .join("sites-enabled")
        .join(format!("{}.conf", clean_name));

    if !conf_path.exists() {
        return Err(format!("Site '{}' tidak ditemukan.", clean_name));
    }

    fs::remove_file(&conf_path).map_err(|e| e.to_string())
}
