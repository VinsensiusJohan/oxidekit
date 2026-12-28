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

/// Me-reload konfigurasi Nginx tanpa mematikan proses (`nginx -s reload`)
pub fn reload_nginx(base_dir: &Path) -> Result<(), String> {
    let bin_dir = base_dir.join("bin").join("nginx");
    let nginx_exe = find_exe(&bin_dir, "nginx.exe")
        .ok_or_else(|| format!("nginx.exe tidak ditemukan di {}", bin_dir.display()))?;
    let nginx_root = nginx_exe
        .parent()
        .ok_or_else(|| "Folder induk nginx.exe tidak valid.".to_string())?;
    let conf_path = base_dir.join("etc").join("nginx").join("nginx.conf");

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

/// Menyalakan satu service di background secara detached
pub fn start_service_detached(base_dir: &Path, service: &str) -> Result<(), String> {
    let config =
        crate::OxideConfig::load_or_create(base_dir.join("config.toml")).unwrap_or_default();
    match service {
        "nginx" => {
            let bin_dir = base_dir.join("bin").join("nginx");
            let nginx_exe = find_exe(&bin_dir, "nginx.exe")
                .ok_or_else(|| format!("nginx.exe tidak ditemukan di {}", bin_dir.display()))?;
            let nginx_root = nginx_exe.parent().unwrap();
            let conf_path = base_dir.join("etc").join("nginx").join("nginx.conf");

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

            let child = new_cmd(&php_cgi)
                .current_dir(php_root)
                .args(["-b", &format!("127.0.0.1:{}", config.ports.php)])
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

            let child = new_cmd(&mysqld)
                .current_dir(mysql_basedir)
                .args([&format!("--port={}", config.ports.mysql), "--port=3307"])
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

            let child = new_cmd(&httpd_exe)
                .current_dir(apache_root)
                .args([
                    "-d",
                    &apache_root_unix,
                    "-c",
                    &format!("Define SRVROOT \"{}\"", apache_root_unix),
                    "-c",
                    &format!("Listen {}", config.ports.apache),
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

/// Me-restart satu service atau semua service (`all`)
pub fn restart_services(base_dir: &Path, target: &str) -> Result<Vec<String>, String> {
    let targets: Vec<&str> = match target {
        "all" => vec!["nginx", "apache", "php", "mysql"],
        "nginx" | "apache" | "php" | "mysql" => vec![target],
        other => {
            return Err(format!(
                "Service tidak dikenal: '{}' (pilih: nginx, apache, php, mysql, atau all)",
                other
            ));
        }
    };

    let mut logs = Vec::new();

    for svc in targets {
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
