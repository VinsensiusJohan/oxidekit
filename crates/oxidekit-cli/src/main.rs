use clap::{Parser, Subcommand};
use oxidekit_core::{
    add_site, check_vcredist, detect_php_thread_safety, find_port_owner, is_port_available,
    list_log_files, list_projects, list_sites, reload_nginx, remove_site, render_file,
    restart_services, scan_versions, stop_services, tail_log_file, JobObject, OxideConfig,
    PathResolver, PhpThreadSafety,
};
use std::collections::HashMap;
use std::fs;
use std::process::Command;

#[derive(Parser)]
#[command(
    name = "oxidekit",
    version,
    about = "Portable native Windows local server stack"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Inisialisasi struktur folder dasar OxideKit
    Init,
    /// Cek status environment, port, dan konfigurasi OxideKit
    Status,
    /// Pindai versi biner yang tersedia di folder bin/
    Versions,
    /// Pilih versi aktif untuk engine (apache, nginx, php, mysql)
    Use {
        /// Nama engine: apache, nginx, php, atau mysql
        engine: String,
        /// Nama folder versi di dalam bin/<engine>/
        version: String,
    },
    /// Render file template konfigurasi (.tpl) menjadi file konfigurasi aktif
    Render {
        /// Path sumber template relatif terhadap base dir (contoh: etc/apache/httpd.conf.tpl)
        src: String,
        /// Path tujuan hasil render relatif terhadap base dir (contoh: etc/apache/httpd.conf)
        dest: String,
    },
    /// Jalankan executable server yang diikat ke Windows Job Object
    Start {
        /// Nama engine atau target: apache, nginx, atau mysql
        service: String,
    },
    /// Menampilkan daftar file log atau membaca baris terakhir dari log tertentu
    Logs {
        /// Nama file log (contoh: nginx_error.log atau mysql_error.log)
        file: Option<String>,
        /// Jumlah baris terakhir yang ditampilkan
        #[arg(short, long, default_value_t = 20)]
        lines: usize,
    },
    /// Menampilkan daftar proyek lokal di dalam document root (www/)
    Projects,
    /// Mengelola daftar site / proyek eksternal (multi-root)
    Site {
        #[command(subcommand)]
        action: SiteAction,
    },
    /// Me-reload konfigurasi Nginx tanpa mematikan server
    Reload {
        /// Service yang di-reload (saat ini mendukung: nginx)
        #[arg(default_value = "nginx")]
        service: String,
    },
    /// Me-restart satu service atau semua service (nginx, php, mysql, all)
    Restart {
        /// Target service (nginx, php, mysql, atau all)
        #[arg(default_value = "all")]
        service: String,
    },
    /// Menghentikan satu service atau semua service (nginx, php, mysql, all)
    Stop {
        /// Target service (nginx, php, mysql, atau all)
        #[arg(default_value = "all")]
        service: String,
    },
}

#[derive(Subcommand)]
enum SiteAction {
    /// Menambahkan site baru dari folder mana pun
    Add {
        /// Nama unik site (misal: hris)
        name: String,
        /// Path folder proyek (misal: "D:\kantor\hris\public")
        path: String,
        /// Domain lokal opsional (default: <name>.localhost)
        #[arg(long)]
        domain: Option<String>,
    },
    /// Menampilkan semua site yang sudah terdaftar
    List,
    /// Menghapus site berdasarkan nama
    Remove {
        /// Nama site yang ingin dihapus
        name: String,
    },
}

fn main() {
    let cli = Cli::parse();
    let resolver = PathResolver::new(".").expect("Gagal mengenali direktori kerja");
    let config_path = resolver.base_dir().join("config.toml");
    let mut config = OxideConfig::load_or_create(&config_path).expect("Gagal memuat config.toml");

    match cli.command {
        Commands::Init => {
            let dirs = [
                "bin/apache",
                "bin/nginx",
                "bin/php",
                "bin/mysql",
                "data/mysql",
                "etc/apache",
                "etc/nginx",
                "etc/php",
                "etc/mysql",
                "www",
                "logs",
            ];
            for dir in dirs {
                let target = resolver.base_dir().join(dir);
                fs::create_dir_all(&target).expect("Gagal membuat folder");
                println!("  [OK] {}", dir);
            }
            println!("Struktur folder OxideKit siap digunakan.");
        }
        Commands::Status => {
            println!("=== OxideKit Status ===");
            println!("Base Dir      : {}", resolver.native_path(""));
            println!("Web Server    : {}", config.general.web_server);
            println!(
                "Document Root : {}",
                resolver.unix_path(&config.general.document_root)
            );
            println!(
                "VC++ Runtime  : {}",
                if check_vcredist() { "OK" } else { "MISSING" }
            );

            println!("\n[Active Versions]");
            println!(
                "  Nginx   : {}",
                config.versions.nginx.as_deref().unwrap_or("(belum diatur)")
            );
            println!(
                "  Apache  : {}",
                config
                    .versions
                    .apache
                    .as_deref()
                    .unwrap_or("(belum diatur)")
            );
            println!(
                "  PHP     : {}",
                config.versions.php.as_deref().unwrap_or("(belum diatur)")
            );
            println!(
                "  MySQL   : {}",
                config.versions.mysql.as_deref().unwrap_or("(belum diatur)")
            );

            println!("\n[Port Checks]");
            let check_port = |label: &str, port: u16| {
                if is_port_available(port) {
                    println!("  {:<7} ({:<4}) : FREE", label, port);
                } else if let Some(owner) = find_port_owner(port) {
                    println!(
                        "  {:<7} ({:<4}) : IN USE (PID: {} - {})",
                        label, port, owner.pid, owner.name
                    );
                } else {
                    println!("  {:<7} ({:<4}) : IN USE", label, port);
                }
            };

            check_port("HTTP", config.ports.http);
            check_port("HTTPS", config.ports.https);
            check_port("PHP-CGI", config.ports.php);
            check_port("MySQL", config.ports.mysql);
        }
        Commands::Versions => {
            let bin_dir = resolver.base_dir().join("bin");
            for engine in ["apache", "nginx", "php", "mysql"] {
                let list = scan_versions(&bin_dir, engine);
                println!("[{}]", engine.to_uppercase());
                if list.is_empty() {
                    println!("  (kosong)");
                } else {
                    for v in list {
                        if engine == "php" {
                            let ts = match detect_php_thread_safety(&v.path) {
                                PhpThreadSafety::ThreadSafe => "TS",
                                PhpThreadSafety::NonThreadSafe => "NTS",
                                PhpThreadSafety::Unknown => "UNKNOWN",
                            };
                            println!("  - {} ({})", v.name, ts);
                        } else {
                            println!("  - {}", v.name);
                        }
                    }
                }
            }
        }
        Commands::Use { engine, version } => {
            let engine_lower = engine.to_lowercase();
            let target_dir = resolver
                .base_dir()
                .join("bin")
                .join(&engine_lower)
                .join(&version);
            if !target_dir.exists() {
                eprintln!(
                    "Error: folder versi tidak ditemukan di {}",
                    target_dir.display()
                );
                std::process::exit(1);
            }

            match engine_lower.as_str() {
                "apache" => config.versions.apache = Some(version.clone()),
                "nginx" => config.versions.nginx = Some(version.clone()),
                "php" => config.versions.php = Some(version.clone()),
                "mysql" => config.versions.mysql = Some(version.clone()),
                _ => {
                    eprintln!("Error: engine tidak dikenal '{}'. Gunakan: apache, nginx, php, atau mysql.", engine);
                    std::process::exit(1);
                }
            }

            config
                .save(&config_path)
                .expect("Gagal menyimpan config.toml");
            println!("[OK] Versi aktif {} diatur ke '{}'.", engine_lower, version);
        }
        Commands::Render { src, dest } => {
            let mut vars = HashMap::new();
            vars.insert("BASE_DIR", resolver.unix_path(""));
            vars.insert("DOC_ROOT", config.general.document_root.clone());
            vars.insert("PORT", config.ports.http.to_string());
            vars.insert("HTTP_PORT", config.ports.http.to_string());
            vars.insert("HTTPS_PORT", config.ports.https.to_string());
            vars.insert("MYSQL_PORT", config.ports.mysql.to_string());

            let src_path = resolver.base_dir().join(&src);
            let dest_path = resolver.base_dir().join(&dest);

            if let Err(e) = render_file(&src_path, &dest_path, &vars) {
                eprintln!("Error: {}", e);
                std::process::exit(1);
            }
            println!("[OK] Template '{}' berhasil dirender ke '{}'.", src, dest);
        }
        Commands::Start { service } => {
            let svc = service.to_lowercase();

            if svc == "all" {
                #[cfg(windows)]
                {
                    use std::os::windows::io::AsRawHandle;

                    let job = JobObject::new().expect("Gagal membuat Windows Job Object");
                    let mut children = Vec::new();

                    // 1. Jalankan MySQL jika versinya sudah dipilih & port tersedia
                    if let Some(mysql_ver) = &config.versions.mysql {
                        let mysqld_path = resolver
                            .base_dir()
                            .join("bin")
                            .join("mysql")
                            .join(mysql_ver)
                            .join("bin/mysqld.exe");
                        let my_ini = resolver.base_dir().join("etc/mysql/my.ini");

                        if mysqld_path.exists() && is_port_available(config.ports.mysql) {
                            let mut cmd = Command::new(&mysqld_path);
                            if my_ini.exists() {
                                cmd.arg(format!(
                                    "--defaults-file={}",
                                    resolver.unix_path("etc/mysql/my.ini")
                                ));
                            }
                            let child = cmd.spawn().expect("Gagal menjalankan mysqld.exe");
                            job.assign_process(child.as_raw_handle() as _)
                                .expect("Gagal mengikat MySQL ke Windows Job Object");
                            println!(
                                "[OK] 'mysql' ({}) berjalan di port {} (PID: {}).",
                                mysql_ver,
                                config.ports.mysql,
                                child.id()
                            );
                            children.push(child);
                        } else if !is_port_available(config.ports.mysql) {
                            eprintln!(
                                "[WARN] Port MySQL ({}) sedang dipakai, MySQL dilewati.",
                                config.ports.mysql
                            );
                        }
                    }

                    // 2. Jalankan PHP-CGI jika versinya sudah dipilih & port PHP-CGI tersedia
                    if let Some(php_ver) = &config.versions.php {
                        let php_cgi_path = resolver
                            .base_dir()
                            .join("bin")
                            .join("php")
                            .join(php_ver)
                            .join("php-cgi.exe");

                        if php_cgi_path.exists() && is_port_available(config.ports.php) {
                            let mut cmd = Command::new(&php_cgi_path);
                            cmd.arg("-b").arg(format!("127.0.0.1:{}", config.ports.php));

                            let child = cmd.spawn().expect("Gagal menjalankan php-cgi.exe");
                            job.assign_process(child.as_raw_handle() as _)
                                .expect("Gagal mengikat php-cgi ke Windows Job Object");
                            println!(
                                "[OK] 'php-cgi' ({}) berjalan di 127.0.0.1:{} (PID: {}).",
                                php_ver,
                                config.ports.php,
                                child.id()
                            );
                            children.push(child);
                        } else if !is_port_available(config.ports.php) {
                            eprintln!(
                                "[WARN] Port PHP-CGI ({}) sedang dipakai, php-cgi dilewati.",
                                config.ports.php
                            );
                        }
                    }

                    // 3. Jalankan Nginx jika versinya sudah dipilih & port HTTP tersedia
                    if let Some(nginx_ver) = &config.versions.nginx {
                        let nginx_path = resolver
                            .base_dir()
                            .join("bin")
                            .join("nginx")
                            .join(nginx_ver)
                            .join("nginx.exe");
                        let nginx_conf = resolver.base_dir().join("etc/nginx/nginx.conf");

                        if nginx_path.exists() && is_port_available(config.ports.http) {
                            let mut cmd = Command::new(&nginx_path);
                            if nginx_conf.exists() {
                                cmd.arg("-c")
                                    .arg(resolver.unix_path("etc/nginx/nginx.conf"));
                            }
                            let child = cmd.spawn().expect("Gagal menjalankan nginx.exe");
                            job.assign_process(child.as_raw_handle() as _)
                                .expect("Gagal mengikat Nginx ke Windows Job Object");
                            println!(
                                "[OK] 'nginx' ({}) berjalan di port {} (PID: {}).",
                                nginx_ver,
                                config.ports.http,
                                child.id()
                            );
                            children.push(child);
                        } else if !is_port_available(config.ports.http) {
                            eprintln!(
                                "[WARN] Port HTTP ({}) sedang dipakai, Nginx dilewati.",
                                config.ports.http
                            );
                        }
                    }

                    if children.is_empty() {
                        eprintln!("Error: tidak ada service yang bisa dijalankan.");
                        std::process::exit(1);
                    }

                    println!("[OK] Semua service aktif. Tekan Ctrl+C untuk menghentikan semuanya.");

                    // Tunggu proses terakhir (Nginx jika aktif) agar terminal tetap tertahan
                    if let Some(mut last) = children.pop() {
                        let _ = last.wait();
                    }

                    for mut c in children {
                        let _ = c.kill();
                    }
                }
                return;
            }

            let (version_opt, exe_rel, port, config_rel, config_arg) = match svc.as_str() {
                "apache" => (
                    &config.versions.apache,
                    "bin/httpd.exe",
                    config.ports.http,
                    "etc/apache/httpd.conf",
                    "-f",
                ),
                "nginx" => (
                    &config.versions.nginx,
                    "nginx.exe",
                    config.ports.http,
                    "etc/nginx/nginx.conf",
                    "-c",
                ),
                "mysql" => (
                    &config.versions.mysql,
                    "bin/mysqld.exe",
                    config.ports.mysql,
                    "etc/mysql/my.ini",
                    "--defaults-file",
                ),
                _ => {
                    eprintln!("Error: service tidak dikenal '{}'. Gunakan: apache, nginx, mysql, atau all.", service);
                    std::process::exit(1);
                }
            };

            let Some(version) = version_opt else {
                eprintln!("Error: versi aktif untuk '{}' belum dipilih. Jalankan: oxidekit use {} <versi>", svc, svc);
                std::process::exit(1);
            };

            if !is_port_available(port) {
                eprintln!("Error: port {} sedang dipakai oleh aplikasi lain.", port);
                std::process::exit(1);
            }

            let exe_path = resolver
                .base_dir()
                .join("bin")
                .join(&svc)
                .join(version)
                .join(exe_rel);
            if !exe_path.exists() {
                eprintln!(
                    "Error: executable tidak ditemukan di {}",
                    exe_path.display()
                );
                std::process::exit(1);
            }

            let mut cmd = Command::new(&exe_path);
            let cfg_path = resolver.base_dir().join(config_rel);
            if cfg_path.exists() {
                let cfg_str = resolver.unix_path(config_rel);
                if svc == "mysql" {
                    cmd.arg(format!("{}={}", config_arg, cfg_str));
                } else {
                    cmd.arg(config_arg).arg(cfg_str);
                }
            }

            #[cfg(windows)]
            {
                use std::os::windows::io::AsRawHandle;

                let job = JobObject::new().expect("Gagal membuat Windows Job Object");

                let mut php_child = None;
                if svc == "nginx" {
                    if let Some(php_ver) = &config.versions.php {
                        let php_cgi_path = resolver
                            .base_dir()
                            .join("bin")
                            .join("php")
                            .join(php_ver)
                            .join("php-cgi.exe");

                        if php_cgi_path.exists() && is_port_available(config.ports.php) {
                            let mut php_cmd = Command::new(&php_cgi_path);
                            php_cmd
                                .arg("-b")
                                .arg(format!("127.0.0.1:{}", config.ports.php));

                            let child_php = php_cmd.spawn().expect("Gagal menjalankan php-cgi.exe");

                            job.assign_process(child_php.as_raw_handle() as _)
                                .expect("Gagal mengikat php-cgi ke Windows Job Object");

                            println!(
                                "[OK] 'php-cgi' ({}) berjalan di 127.0.0.1:{} (PID: {}).",
                                php_ver,
                                config.ports.php,
                                child_php.id()
                            );
                            php_child = Some(child_php);
                        }
                    }
                }

                let mut child = cmd.spawn().expect("Gagal menjalankan proses service");

                job.assign_process(child.as_raw_handle() as _)
                    .expect("Gagal mengikat proses ke Windows Job Object");

                println!(
                    "[OK] '{}' ({}) berjalan (PID: {}). Tekan Ctrl+C untuk menghentikan.",
                    svc,
                    version,
                    child.id()
                );
                let _ = child.wait();

                if let Some(mut php) = php_child {
                    let _ = php.kill();
                }
            }
        }
        Commands::Logs { file, lines } => {
            let logs_dir = resolver.base_dir().join("logs");
            match file {
                None => {
                    let files = list_log_files(&logs_dir);
                    if files.is_empty() {
                        println!("Belum ada file .log di {}", logs_dir.display());
                    } else {
                        println!("=== Daftar Log OxideKit ===");
                        for f in files {
                            println!("  {:<24} ({} bytes)", f.name, f.size_bytes);
                        }
                        println!("\nGunakan: oxidekit logs <nama_file> --lines 20");
                    }
                }
                Some(filename) => {
                    let target = logs_dir.join(&filename);
                    if !target.exists() {
                        eprintln!("File log tidak ditemukan: {}", target.display());
                        std::process::exit(1);
                    }
                    match tail_log_file(&target, lines) {
                        Ok(rows) => {
                            println!("=== {} ({} baris terakhir) ===", filename, rows.len());
                            for row in rows {
                                println!("{}", row);
                            }
                        }
                        Err(err) => {
                            eprintln!("Gagal membaca {}: {}", filename, err);
                            std::process::exit(1);
                        }
                    }
                }
            }
        }
        Commands::Projects => {
            let doc_root = resolver.base_dir().join(&config.general.document_root);
            let projects = list_projects(&doc_root, config.ports.http);
            if projects.is_empty() {
                println!("Belum ada folder proyek di {}", doc_root.display());
            } else {
                println!("=== Daftar Proyek OxideKit ===");
                for p in projects {
                    println!("  {:<24} -> {}", p.name, p.url);
                }
            }
        }
        Commands::Site { action } => match action {
            SiteAction::Add { name, path, domain } => {
                match add_site(
                    resolver.base_dir(),
                    &name,
                    &path,
                    config.ports.http,
                    config.ports.php,
                    domain.as_deref(),
                ) {
                    Ok(site) => {
                        println!("Site '{}' berhasil ditambahkan!", site.name);
                        println!("  Root : {}", site.path);
                        println!("  URL  : {}", site.url());
                        println!("\nJalankan ulang atau reload Nginx agar perubahan aktif.");
                    }
                    Err(err) => {
                        eprintln!("Gagal menambahkan site: {}", err);
                        std::process::exit(1);
                    }
                }
            }
            SiteAction::List => {
                let sites = list_sites(resolver.base_dir());
                if sites.is_empty() {
                    println!("Belum ada site kustom yang terdaftar.");
                } else {
                    println!("=== Daftar Site OxideKit ===");
                    for s in sites {
                        println!("  {:<18} -> {}  ({})", s.name, s.url(), s.path);
                    }
                }
            }
            SiteAction::Remove { name } => match remove_site(resolver.base_dir(), &name) {
                Ok(()) => println!("Site '{}' berhasil dihapus.", name),
                Err(err) => {
                    eprintln!("Gagal menghapus site: {}", err);
                    std::process::exit(1);
                }
            },
        },
        Commands::Reload { service } => {
            if service != "nginx" {
                eprintln!(
                    "Reload tanpa downtime hanya didukung untuk 'nginx'. Gunakan 'oxidekit restart {}' untuk service lain.",
                    service
                );
                std::process::exit(1);
            }
            match reload_nginx(resolver.base_dir()) {
                Ok(()) => println!("[OK] Konfigurasi Nginx berhasil di-reload."),
                Err(err) => {
                    eprintln!("Gagal reload Nginx: {}", err);
                    std::process::exit(1);
                }
            }
        }
        Commands::Restart { service } => match restart_services(resolver.base_dir(), &service) {
            Ok(logs) => {
                for line in logs {
                    println!("[OK] {}", line);
                }
            }
            Err(err) => {
                eprintln!("Gagal restart '{}': {}", service, err);
                std::process::exit(1);
            }
        },
        Commands::Stop { service } => {
            let base_dir =
                std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
            match stop_services(&base_dir, &service) {
                Ok(logs) => {
                    for line in logs {
                        println!("[OK] {}", line);
                    }
                }
                Err(err) => {
                    eprintln!("Gagal menghentikan '{}': {}", service, err);
                    std::process::exit(1);
                }
            }
        }
    }
}
