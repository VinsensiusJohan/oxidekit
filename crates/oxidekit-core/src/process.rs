use std::path::Path;
use std::process::{Command, Stdio};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

fn new_cmd<S: AsRef<std::ffi::OsStr>>(program: S) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

/// Menghentikan satu service atau semua service milik OxideKit (berdasarkan file .pid)
pub fn stop_services(base_dir: &Path, target: &str) -> Result<Vec<String>, String> {
    let services: Vec<&str> = match target {
        "all" => vec!["nginx", "apache", "php", "mysql"],
        "nginx" | "apache" | "php" | "mysql" => vec![target],
        other => {
            return Err(format!(
                "Target service '{}' tidak dikenal. Pilihan: nginx, apache, php, mysql, all",
                other
            ));
        }
    };

    let mut logs = Vec::new();
    for svc in services {
        if let Some(pid) = get_managed_pid(base_dir, svc) {
            stop_pid(pid)?;
            remove_pid(base_dir, svc);
            logs.push(format!(
                "Service '{}' (PID {}) berhasil dihentikan.",
                svc, pid
            ));
        } else {
            remove_pid(base_dir, svc);
            logs.push(format!(
                "Service '{}' tidak sedang berjalan di OxideKit.",
                svc
            ));
        }
    }

    Ok(logs)
}

/// Mencari file executable di dalam sebuah folder (beserta subfolder level 1 dan level 1/bin)
fn find_exe(dir: &Path, exe_name: &str) -> Option<std::path::PathBuf> {
    let direct = dir.join(exe_name);
    if direct.exists() {
        return Some(direct);
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        let candidate = p.join(exe_name);
        if candidate.exists() {
            return Some(candidate);
        }
        let nested_bin = p.join("bin").join(exe_name);
        if nested_bin.exists() {
            return Some(nested_bin);
        }
    }
    None
}

/// Mencari DLL modul Apache PHP (`php*apache2_4.dll`, case-insensitive) di dalam satu folder
/// dan menentukan nama `LoadModule` sesuai versi mayor PHP-nya.
fn find_php_apache_module_in_dir(dir: &Path) -> Option<(std::path::PathBuf, &'static str)> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = name.to_lowercase();
        if let Some(major) = lower
            .strip_prefix("php")
            .and_then(|rest| rest.strip_suffix("apache2_4.dll"))
        {
            if major.is_empty() || !major.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let module_name = match major {
                "5" => "php5_module",
                "7" => "php7_module",
                _ => "php_module",
            };
            return Some((p, module_name));
        }
    }
    None
}

/// Mencari DLL modul Apache PHP (`php*apache2_4.dll`) di `bin/php`, subfolder level 1, dan `level 1/bin`.
fn find_php_apache_module(php_bin_dir: &Path) -> Option<(std::path::PathBuf, &'static str)> {
    if let Some(found) = find_php_apache_module_in_dir(php_bin_dir) {
        return Some(found);
    }
    let entries = std::fs::read_dir(php_bin_dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        if let Some(found) = find_php_apache_module_in_dir(&p) {
            return Some(found);
        }
        let nested_bin = p.join("bin");
        if nested_bin.is_dir() {
            if let Some(found) = find_php_apache_module_in_dir(&nested_bin) {
                return Some(found);
            }
        }
    }
    None
}

/// Menghentikan proses Windows berdasarkan nama executable (misal: "nginx.exe")
pub fn stop_process_by_name(exe_name: &str) -> Result<(), String> {
    let status = new_cmd("taskkill")
        .args(["/F", "/IM", exe_name])
        .output()
        .map_err(|e| format!("Gagal menjalankan taskkill untuk {}: {}", exe_name, e))?;

    if status.status.success() {
        Ok(())
    } else {
        // Jika proses memang tidak sedang berjalan, tetap anggap aman
        let stderr = String::from_utf8_lossy(&status.stderr).to_lowercase();
        if stderr.contains("not found")
            || stderr.contains("tidak ditemukan")
            || stderr.contains("access is denied")
        {
            Ok(())
        } else {
            Err(format!(
                "Gagal menghentikan {}: {}",
                exe_name,
                stderr.trim()
            ))
        }
    }
}

fn prepare_nginx_conf(
    base_dir: &Path,
    config: &crate::OxideConfig,
) -> Result<std::path::PathBuf, String> {
    ensure_runtime_dirs(base_dir)?;
    let base_dir_unix = base_dir.to_string_lossy().replace('\\', "/");
    let conf_path = base_dir.join("etc").join("nginx").join("nginx.conf");
    let conf_content = format!(
        r#"worker_processes  1;

events {{
    worker_connections  1024;
}}

http {{
    include       mime.types;
    include       sites-enabled/*.conf;
    default_type  application/octet-stream;
    sendfile      on;

    error_log  "{base}/logs/nginx_error.log";
    access_log "{base}/logs/nginx_access.log";

    server {{
        listen       {http_port};
        server_name  localhost;

        root   "{base}/www";
        index  index.php index.html index.htm;

        location / {{
            try_files $uri $uri/ =404;
        }}

        location ~ \.php$ {{
            fastcgi_pass   127.0.0.1:{php_port};
            fastcgi_index  index.php;
            fastcgi_param  SCRIPT_FILENAME  $document_root$fastcgi_script_name;
            include        fastcgi_params;
        }}
    }}
}}
"#,
        base = base_dir_unix,
        http_port = config.ports.http,
        php_port = config.ports.php,
    );
    std::fs::write(&conf_path, conf_content)
        .map_err(|e| format!("Gagal menulis etc/nginx/nginx.conf: {}", e))?;
    Ok(conf_path)
}

/// Me-reload konfigurasi Nginx tanpa mematikan proses (`nginx -s reload`)
pub fn reload_nginx(base_dir: &Path) -> Result<(), String> {
    let config =
        crate::OxideConfig::load_or_create(base_dir.join("config.toml")).unwrap_or_default();
    let conf_path = prepare_nginx_conf(base_dir, &config)?;
    let bin_dir = base_dir.join("bin").join("nginx");
    let nginx_exe = find_exe(&bin_dir, "nginx.exe")
        .ok_or_else(|| format!("nginx.exe tidak ditemukan di {}", bin_dir.display()))?;
    let nginx_root = nginx_exe
        .parent()
        .ok_or_else(|| "Folder induk nginx.exe tidak valid.".to_string())?;

    let output = new_cmd(&nginx_exe)
        .current_dir(nginx_root)
        .args([
            "-p",
            &base_dir.to_string_lossy(),
            "-c",
            &conf_path.to_string_lossy(),
            "-s",
            "reload",
        ])
        .output()
        .map_err(|e| format!("Gagal menjalankan reload Nginx: {}", e))?;

    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(format!("Nginx reload gagal: {}", stderr.trim()))
    }
}

/// Memastikan seluruh folder runtime standar OxideKit tersedia.
pub fn ensure_runtime_dirs(base_dir: &Path) -> Result<(), String> {
    let dirs = [
        base_dir.join("www"),
        base_dir.join("etc").join("apache"),
        base_dir.join("etc").join("php"),
        base_dir.join("etc").join("mysql"),
        base_dir.join("etc").join("nginx").join("sites-enabled"),
        base_dir.join("run"),
        base_dir.join("logs"),
        base_dir.join("temp"),
        base_dir.join("data").join("mysql"),
    ];
    for dir in dirs {
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Gagal membuat folder '{}': {}", dir.display(), e))?;
    }
    Ok(())
}

fn contains_legacy_stack_path(s: &str) -> bool {
    let lower = s.to_lowercase();
    lower.contains("c:/laragon")
        || lower.contains("c:\\laragon")
        || lower.contains("c:/xampp")
        || lower.contains("c:\\xampp")
}

/// Memberi komentar pada directive `Include` / `IncludeOptional` di `httpd.conf`
/// yang masih mengarah ke instalasi Laragon atau XAMPP, mengaktifkan
/// `proxy_module` dan `proxy_fcgi_module` untuk handler PHP FastCGI, serta
/// menyinkronkan directive `Listen` dengan `apache_port` bila diberikan.
pub fn sanitize_apache_httpd_conf(
    conf_path: &Path,
    apache_port: Option<u16>,
) -> Result<(), String> {
    if !conf_path.is_file() {
        return Ok(());
    }
    let content = std::fs::read_to_string(conf_path)
        .map_err(|e| format!("Gagal membaca '{}': {}", conf_path.display(), e))?;

    let mut changed = false;
    let mut has_listen = false;
    let newline = if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let ends_with_newline = content.ends_with('\n');

    let mut out_lines = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim_start();
        let lower = trimmed.to_lowercase();
        let is_include = lower.starts_with("include ")
            || lower.starts_with("include\t")
            || lower.starts_with("includeoptional ")
            || lower.starts_with("includeoptional\t");
        let is_listen = lower.starts_with("listen ") || lower.starts_with("listen\t");

        if !lower.starts_with('#') && is_include && contains_legacy_stack_path(trimmed) {
            out_lines.push(format!("# [oxidekit-disabled] {}", line));
            changed = true;
        } else if !lower.starts_with('#') && is_listen && apache_port.is_some() {
            let port = apache_port.unwrap();
            if !has_listen {
                let desired = format!("Listen {}", port);
                if line.trim() != desired {
                    changed = true;
                }
                out_lines.push(desired);
                has_listen = true;
            } else {
                out_lines.push(format!("# [oxidekit-disabled] {}", line));
                changed = true;
            }
        } else if let Some(uncommented) = trimmed.strip_prefix('#').map(|s| s.trim_start()) {
            let uncommented_lower = uncommented.to_lowercase();
            let is_proxy_mod = uncommented_lower == "loadmodule proxy_module modules/mod_proxy.so"
                || uncommented_lower == "loadmodule proxy_fcgi_module modules/mod_proxy_fcgi.so";
            if is_proxy_mod {
                out_lines.push(uncommented.to_string());
                changed = true;
            } else {
                out_lines.push(line.to_string());
            }
        } else {
            out_lines.push(line.to_string());
        }
    }

    if let Some(port) = apache_port {
        if !has_listen {
            out_lines.push(format!("Listen {}", port));
            changed = true;
        }
    }

    if changed {
        let mut updated = out_lines.join(newline);
        if ends_with_newline {
            updated.push_str(newline);
        }
        std::fs::write(conf_path, updated)
            .map_err(|e| format!("Gagal menulis '{}': {}", conf_path.display(), e))?;
    }
    Ok(())
}

/// Membersihkan path hardcoded Laragon/XAMPP di konten `php.ini` dan opsional
/// menerapkan override portabel milik OxideKit.
pub fn sanitize_php_ini_content(
    content: &str,
    php_root_unix: Option<&str>,
    base_dir_unix: Option<&str>,
    mysql_port: Option<u16>,
) -> String {
    let newline = if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };

    let mut has_extension_dir = false;
    let mut has_error_log = false;
    let mut has_session_save_path = false;
    let mut has_cgi_fix_pathinfo = false;
    let mut has_mysqli_default_port = false;

    let mut out_lines = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('[') {
            out_lines.push(line.to_string());
            continue;
        }

        if let Some((raw_key, raw_val)) = trimmed.split_once('=') {
            let key = raw_key.trim().to_lowercase();
            let val = raw_val.trim();

            match key.as_str() {
                "extension_dir" if php_root_unix.is_some() => {
                    out_lines.push(format!(
                        "extension_dir = \"{}/ext\"",
                        php_root_unix.unwrap()
                    ));
                    has_extension_dir = true;
                    continue;
                }
                "error_log" if base_dir_unix.is_some() => {
                    out_lines.push(format!(
                        "error_log = \"{}/logs/php_errors.log\"",
                        base_dir_unix.unwrap()
                    ));
                    has_error_log = true;
                    continue;
                }
                "session.save_path" if base_dir_unix.is_some() => {
                    out_lines.push(format!(
                        "session.save_path = \"{}/temp\"",
                        base_dir_unix.unwrap()
                    ));
                    has_session_save_path = true;
                    continue;
                }
                "doc_root" => {
                    out_lines.push(format!("; [oxidekit-disabled] {}", line));
                    continue;
                }
                "cgi.fix_pathinfo" if base_dir_unix.is_some() => {
                    out_lines.push("cgi.fix_pathinfo = 1".to_string());
                    has_cgi_fix_pathinfo = true;
                    continue;
                }
                "mysqli.default_port" if mysql_port.is_some() => {
                    out_lines.push(format!("mysqli.default_port = {}", mysql_port.unwrap()));
                    has_mysqli_default_port = true;
                    continue;
                }
                "sendmail_path" | "include_path" | "curl.cainfo"
                    if contains_legacy_stack_path(val) =>
                {
                    out_lines.push(format!("; [oxidekit-disabled] {}", line));
                    continue;
                }
                _ => {}
            }
        }

        out_lines.push(line.to_string());
    }

    let mut appended = Vec::new();
    if let Some(php_root) = php_root_unix {
        if !has_extension_dir {
            appended.push(format!("extension_dir = \"{}/ext\"", php_root));
        }
    }
    if let Some(base_unix) = base_dir_unix {
        if !has_error_log {
            appended.push(format!("error_log = \"{}/logs/php_errors.log\"", base_unix));
        }
        if !has_session_save_path {
            appended.push(format!("session.save_path = \"{}/temp\"", base_unix));
        }
        if !has_cgi_fix_pathinfo {
            appended.push("cgi.fix_pathinfo = 1".to_string());
        }
    }
    if let Some(port) = mysql_port {
        if !has_mysqli_default_port {
            appended.push(format!("mysqli.default_port = {}", port));
        }
    }

    if !appended.is_empty() {
        out_lines.push(String::new());
        out_lines.push("; [oxidekit-overrides]".to_string());
        out_lines.extend(appended);
    }

    let mut result = out_lines.join(newline);
    result.push_str(newline);
    result
}

/// Menyalakan satu service di background secara detached
pub fn start_service_detached(base_dir: &Path, service: &str) -> Result<(), String> {
    ensure_runtime_dirs(base_dir)?;
    let config =
        crate::OxideConfig::load_or_create(base_dir.join("config.toml")).unwrap_or_default();
    let base_dir_unix = base_dir.to_string_lossy().replace('\\', "/");
    match service {
        "nginx" => {
            let bin_dir = base_dir.join("bin").join("nginx");
            let nginx_exe = find_exe(&bin_dir, "nginx.exe")
                .ok_or_else(|| format!("nginx.exe tidak ditemukan di {}", bin_dir.display()))?;
            let nginx_root = nginx_exe.parent().unwrap();
            let conf_path = prepare_nginx_conf(base_dir, &config)?;

            let child = new_cmd(&nginx_exe)
                .current_dir(nginx_root)
                .args([
                    "-p",
                    &base_dir.to_string_lossy(),
                    "-c",
                    &conf_path.to_string_lossy(),
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("Gagal menjalankan nginx.exe: {}", e))?;
            save_pid(base_dir, "nginx", child.id())?;
            Ok(())
        }
        "php" => {
            let bin_dir = base_dir.join("bin").join("php");
            let php_cgi = find_exe(&bin_dir, "php-cgi.exe")
                .ok_or_else(|| format!("php-cgi.exe tidak ditemukan di {}", bin_dir.display()))?;
            let php_root = php_cgi.parent().unwrap();
            let php_root_unix = php_root.to_string_lossy().replace('\\', "/");

            let source_ini = [
                php_root.join("php.ini"),
                php_root.join("php.ini-development"),
                php_root.join("php.ini-production"),
            ]
            .into_iter()
            .find(|p| p.is_file());

            let raw_ini = match source_ini {
                Some(path) => std::fs::read_to_string(&path)
                    .map_err(|e| format!("Gagal membaca '{}': {}", path.display(), e))?,
                None => String::new(),
            };

            let etc_php_ini = base_dir.join("etc").join("php").join("php.ini");
            let generated_ini = sanitize_php_ini_content(
                &raw_ini,
                Some(&php_root_unix),
                Some(&base_dir_unix),
                Some(config.ports.mysql),
            );
            std::fs::write(&etc_php_ini, generated_ini)
                .map_err(|e| format!("Gagal menulis etc/php/php.ini: {}", e))?;
            let etc_php_ini_unix = etc_php_ini.to_string_lossy().replace('\\', "/");

            let child = new_cmd(&php_cgi)
                .current_dir(php_root)
                .args([
                    "-c",
                    &etc_php_ini_unix,
                    "-b",
                    &format!("127.0.0.1:{}", config.ports.php),
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("Gagal menjalankan php-cgi.exe: {}", e))?;
            save_pid(base_dir, "php", child.id())?;
            Ok(())
        }
        "mysql" => {
            let bin_dir = base_dir.join("bin").join("mysql");
            let mysqld = find_exe(&bin_dir, "mysqld.exe")
                .ok_or_else(|| format!("mysqld.exe tidak ditemukan di {}", bin_dir.display()))?;
            let mysql_bin_dir = mysqld.parent().unwrap();
            let mysql_basedir = if mysql_bin_dir.file_name().and_then(|n| n.to_str()) == Some("bin")
            {
                mysql_bin_dir.parent().unwrap_or(mysql_bin_dir)
            } else {
                mysql_bin_dir
            };
            let mysql_root_unix = mysql_basedir.to_string_lossy().replace('\\', "/");

            let my_ini_path = base_dir.join("etc").join("mysql").join("my.ini");
            let my_ini_content = format!(
                "[mysqld]\nbasedir=\"{mysql_root}\"\ndatadir=\"{base}/data/mysql\"\nlog-error=\"{base}/logs/mysql_error.log\"\nport={port}\n\n[client]\nport={port}\n",
                mysql_root = mysql_root_unix,
                base = base_dir_unix,
                port = config.ports.mysql,
            );
            std::fs::write(&my_ini_path, my_ini_content)
                .map_err(|e| format!("Gagal menulis etc/mysql/my.ini: {}", e))?;
            let my_ini_unix = my_ini_path.to_string_lossy().replace('\\', "/");

            let child = new_cmd(&mysqld)
                .current_dir(mysql_basedir)
                .args([&format!("--defaults-file={}", my_ini_unix)])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("Gagal menjalankan mysqld.exe: {}", e))?;
            save_pid(base_dir, "mysql", child.id())?;
            Ok(())
        }
        "apache" => {
            let bin_dir = base_dir.join("bin").join("apache");
            let httpd_exe = find_exe(&bin_dir, "httpd.exe")
                .ok_or_else(|| format!("httpd.exe tidak ditemukan di {}", bin_dir.display()))?;
            let apache_bin_dir = httpd_exe
                .parent()
                .ok_or_else(|| "Folder induk httpd.exe tidak valid.".to_string())?;
            let apache_root = if apache_bin_dir.file_name().and_then(|n| n.to_str()) == Some("bin")
            {
                apache_bin_dir.parent().unwrap_or(apache_bin_dir)
            } else {
                apache_bin_dir
            };
            let apache_root_unix = apache_root.to_string_lossy().replace('\\', "/");

            sanitize_apache_httpd_conf(
                &apache_root.join("conf").join("httpd.conf"),
                Some(config.ports.apache),
            )?;

            let php_bin_dir = base_dir.join("bin").join("php");
            let active_php_dir = config
                .versions
                .php
                .as_deref()
                .map(|v| php_bin_dir.join(v))
                .filter(|p| p.is_dir());

            let detected_mod_php = active_php_dir
                .as_deref()
                .and_then(find_php_apache_module_in_dir)
                .or_else(|| find_php_apache_module(&php_bin_dir));

            let www_dir = base_dir.join("www");
            let apache_etc_dir = base_dir.join("etc").join("apache");
            let root_conf_path = apache_etc_dir.join("oxidekit-root.conf");
            let www_dir_unix = www_dir
                .to_string_lossy()
                .replace('\\', "/")
                .trim_end_matches('/')
                .to_string();
            let root_conf_unix = root_conf_path.to_string_lossy().replace('\\', "/");

            let php_handler_block = if let Some((dll_path, module_name)) = detected_mod_php {
                let php_dir = dll_path
                    .parent()
                    .ok_or_else(|| "Folder induk DLL Apache PHP tidak valid.".to_string())?;
                let php_dir_unix = php_dir.to_string_lossy().replace('\\', "/");
                let dll_path_unix = dll_path.to_string_lossy().replace('\\', "/");

                let etc_php_dir = base_dir.join("etc").join("php");
                let etc_php_ini = etc_php_dir.join("php.ini");
                let source_ini = [
                    php_dir.join("php.ini"),
                    php_dir.join("php.ini-development"),
                    php_dir.join("php.ini-production"),
                ]
                .into_iter()
                .find(|p| p.is_file());
                let raw_ini = match source_ini {
                    Some(path) => std::fs::read_to_string(&path)
                        .map_err(|e| format!("Gagal membaca '{}': {}", path.display(), e))?,
                    None => String::new(),
                };
                let generated_ini = sanitize_php_ini_content(
                    &raw_ini,
                    Some(&php_dir_unix),
                    Some(&base_dir_unix),
                    Some(config.ports.mysql),
                );
                std::fs::write(&etc_php_ini, generated_ini)
                    .map_err(|e| format!("Gagal menulis etc/php/php.ini: {}", e))?;
                let etc_php_dir_unix = etc_php_dir.to_string_lossy().replace('\\', "/");

                format!(
                    "LoadModule {module_name} \"{dll}\"\nPHPIniDir \"{etc_php_dir}\"\nAddHandler application/x-httpd-php .php\n",
                    module_name = module_name,
                    dll = dll_path_unix,
                    etc_php_dir = etc_php_dir_unix
                )
            } else {
                // Fallback otomatis ke mod_proxy_fcgi untuk PHP Non-Thread Safe (NTS)
                format!(
                    "ProxyFCGIBackendType GENERIC\nProxyFCGISetEnvIf \"req_novary('REQUEST_URI') =~ m#^([^?]+)#\" SCRIPT_FILENAME \"{www}$1\"\n<FilesMatch \"\\.php$\">\n    SetHandler \"proxy:fcgi://127.0.0.1:{php_port}/\"\n</FilesMatch>\n",
                    www = www_dir_unix,
                    php_port = config.ports.php
                )
            };

            let root_conf_content = format!(
                "ServerName localhost:{port}\nDocumentRoot \"{www}\"\n<Directory \"{www}\">\n    Options Indexes FollowSymLinks\n    AllowOverride All\n    Require all granted\n</Directory>\nDirectoryIndex index.php index.html index.htm\n{php_handler}",
                port = config.ports.apache,
                www = www_dir_unix,
                php_handler = php_handler_block
            );
            std::fs::write(&root_conf_path, root_conf_content)
                .map_err(|e| format!("Gagal menulis oxidekit-root.conf: {}", e))?;

            let child = new_cmd(&httpd_exe)
                .current_dir(apache_root)
                .args([
                    "-d",
                    &apache_root_unix,
                    "-c",
                    &format!("Define SRVROOT \"{}\"", apache_root_unix),
                    "-c",
                    &format!("Include \"{}\"", root_conf_unix),
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("Gagal menjalankan httpd.exe: {}", e))?;
            save_pid(base_dir, "apache", child.id())?;
            Ok(())
        }
        other => Err(format!(
            "Service tidak dikenal: '{}' (gunakan nginx, apache, php, mysql, atau all)",
            other
        )),
    }
}

/// Me-restart satu service atau semua service (`all`).
/// Saat `all`, jika port Nginx (`config.ports.http`) dan Apache (`config.ports.apache`)
/// berbeda, keduanya dijalankan bersamaan. Jika port keduanya sama, hanya web server aktif
/// sesuai `config.general.web_server` (default `"apache"`) yang dijalankan.
pub fn restart_services(base_dir: &Path, target: &str) -> Result<Vec<String>, String> {
    let config =
        crate::OxideConfig::load_or_create(base_dir.join("config.toml")).unwrap_or_default();
    let ports_conflict = config.ports.http == config.ports.apache;
    let (active_ws, inactive_ws) = match config.general.web_server.trim().to_lowercase().as_str() {
        "nginx" => ("nginx", "apache"),
        _ => ("apache", "nginx"),
    };

    let targets: Vec<&str> = match target {
        "all" => {
            if ports_conflict {
                vec![active_ws, "php", "mysql"]
            } else {
                vec!["nginx", "apache", "php", "mysql"]
            }
        }
        "nginx" | "apache" | "php" | "mysql" => vec![target],
        other => {
            return Err(format!(
                "Service tidak dikenal: '{}' (pilih: nginx, apache, php, mysql, atau all)",
                other
            ));
        }
    };

    let mut logs = Vec::new();

    // Saat "all" dan port Nginx == Apache, hentikan web server lain yang sedang berjalan.
    if target == "all" && ports_conflict {
        if let Some(pid) = get_managed_pid(base_dir, inactive_ws) {
            stop_pid(pid)?;
            remove_pid(base_dir, inactive_ws);
            logs.push(format!(
                "Service '{}' dihentikan untuk menghindari bentrok port {}.",
                inactive_ws, config.ports.http
            ));
        }
    }

    for svc in targets {
        // Hanya hentikan web server lain jika port keduanya benar-benar sama.
        if ports_conflict && (svc == "apache" || svc == "nginx") {
            let other_ws = if svc == "apache" { "nginx" } else { "apache" };
            if let Some(pid) = get_managed_pid(base_dir, other_ws) {
                stop_pid(pid)?;
                remove_pid(base_dir, other_ws);
                logs.push(format!(
                    "Service '{}' dihentikan untuk menghindari bentrok port {} dengan '{}'.",
                    other_ws, config.ports.http, svc
                ));
            }
        }

        if let Some(pid) = get_managed_pid(base_dir, svc) {
            stop_pid(pid)?;
            remove_pid(base_dir, svc);
        }
        std::thread::sleep(std::time::Duration::from_millis(1000));
        start_service_detached(base_dir, svc)?;
        logs.push(format!("Service '{}' berhasil di-restart.", svc));
    }

    Ok(logs)
}

fn pid_file_path(base_dir: &Path, service: &str) -> std::path::PathBuf {
    base_dir.join("run").join(format!("{}.pid", service))
}

fn save_pid(base_dir: &Path, service: &str, pid: u32) -> Result<(), String> {
    let path = pid_file_path(base_dir, service);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Gagal membuat folder run/: {}", e))?;
    }
    std::fs::write(&path, pid.to_string())
        .map_err(|e| format!("Gagal menyimpan PID '{}': {}", service, e))
}

fn read_pid(base_dir: &Path, service: &str) -> Option<u32> {
    let content = std::fs::read_to_string(pid_file_path(base_dir, service)).ok()?;
    content.trim().parse::<u32>().ok()
}

fn remove_pid(base_dir: &Path, service: &str) {
    let _ = std::fs::remove_file(pid_file_path(base_dir, service));
}

/// Mengecek apakah PID yang disimpan OxideKit masih benar-benar berjalan di Windows.
pub fn get_managed_pid(base_dir: &Path, service: &str) -> Option<u32> {
    let pid = read_pid(base_dir, service)?;
    let output = new_cmd("tasklist")
        .args(["/FI", &format!("PID eq {}", pid), "/NH"])
        .output()
        .ok()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if stdout.contains(&pid.to_string()) {
        Some(pid)
    } else {
        remove_pid(base_dir, service);
        None
    }
}

/// Menghentikan proses hanya berdasarkan PID tertentu (beserta child process).
pub fn stop_pid(pid: u32) -> Result<(), String> {
    let status = new_cmd("taskkill")
        .args(["/F", "/T", "/PID", &pid.to_string()])
        .output()
        .map_err(|e| format!("Gagal menjalankan taskkill untuk PID {}: {}", pid, e))?;

    if status.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&status.stderr).to_lowercase();
        if stderr.contains("not found") || stderr.contains("tidak ditemukan") {
            Ok(())
        } else {
            Err(format!("Gagal menghentikan PID {}: {}", pid, stderr.trim()))
        }
    }
}
