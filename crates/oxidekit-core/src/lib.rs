pub mod config;
pub mod job;
pub mod logs;
pub mod migrate;
pub mod path_resolver;
pub mod preflight;
pub mod process;
pub mod projects;
pub mod sites;
pub mod template;
pub mod version;

pub use config::{ConfigError, OxideConfig};
pub use job::{JobError, JobObject};
pub use logs::{list_log_files, tail_log_file, LogFileInfo};
pub use migrate::{
    copy_toolchain, detect_default_installs, scan_toolchains, DetectedToolchain, EngineKind,
};
pub use path_resolver::{PathError, PathResolver};
pub use preflight::{check_vcredist, find_port_owner, is_port_available, PortOwner};
pub use process::{
    ensure_runtime_dirs, get_managed_pid, reload_nginx, restart_services,
    sanitize_apache_httpd_conf, start_service_detached, stop_services,
};
pub use projects::{list_projects, ProjectInfo};
pub use sites::{add_site, ensure_sites_dir, list_sites, remove_site, SiteEntry};
pub use template::{render_file, render_str, TemplateError};
pub use version::{detect_php_thread_safety, scan_versions, PhpThreadSafety, ServiceVersion};

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::fs;
    use std::net::TcpListener;

    #[test]
    fn test_path_resolver_no_verbatim_prefix() {
        let resolver = PathResolver::new(".").expect("gagal resolve base_dir");
        let base = resolver.base_dir().to_string_lossy();
        assert!(
            !base.starts_with(r"\\?\"),
            "base_dir masih mengandung prefix \\\\?\\"
        );

        let native = resolver.native_path("bin/php");
        assert!(native.contains('\\'));
        assert!(!native.contains('/'));

        let unix = resolver.unix_path("bin\\php");
        assert!(unix.contains('/'));
        assert!(!unix.contains('\\'));
    }

    #[test]
    fn test_config_load_or_create() {
        let temp_path = std::env::temp_dir().join("oxidekit_test_config.toml");
        let _ = fs::remove_file(&temp_path);

        let cfg = OxideConfig::load_or_create(&temp_path).expect("gagal membuat config");
        assert_eq!(cfg.ports.http, 80);
        assert_eq!(cfg.general.web_server, "apache");

        let reloaded = OxideConfig::load_or_create(&temp_path).expect("gagal membaca ulang config");
        assert_eq!(reloaded.ports.mysql, 3306);

        let _ = fs::remove_file(&temp_path);
    }

    #[test]
    fn test_template_render_str() {
        let tpl = "Listen {{PORT}}\nDocumentRoot \"{{BASE_DIR}}/{{DOC_ROOT}}\"";
        let mut vars = HashMap::new();
        vars.insert("PORT", "8080".to_string());
        vars.insert("BASE_DIR", "D:/Project/oxidekit".to_string());
        vars.insert("DOC_ROOT", "www".to_string());

        let result = render_str(tpl, &vars);
        assert_eq!(
            result,
            "Listen 8080\nDocumentRoot \"D:/Project/oxidekit/www\""
        );
    }

    #[test]
    fn test_preflight_port_detection() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("gagal bind port acak");
        let port = listener.local_addr().unwrap().port();
        assert!(
            !is_port_available(port),
            "port yang sedang dipakai seharusnya tidak tersedia"
        );
        drop(listener);
        assert!(
            is_port_available(port),
            "port yang sudah dilepas seharusnya tersedia"
        );
    }

    #[test]
    fn test_version_scan_and_php_detection() {
        let base = std::env::temp_dir().join("oxidekit_test_bin");
        let php_ts = base.join("php").join("php-8.2-ts");
        let php_nts = base.join("php").join("php-8.3-nts");
        let _ = fs::remove_dir_all(&base);

        fs::create_dir_all(&php_ts).unwrap();
        fs::create_dir_all(&php_nts).unwrap();
        fs::write(php_ts.join("php8apache2_4.dll"), "").unwrap();
        fs::write(php_nts.join("php-cgi.exe"), "").unwrap();

        let versions = scan_versions(&base, "php");
        assert_eq!(versions.len(), 2);
        assert_eq!(
            detect_php_thread_safety(&php_ts),
            PhpThreadSafety::ThreadSafe
        );
        assert_eq!(
            detect_php_thread_safety(&php_nts),
            PhpThreadSafety::NonThreadSafe
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(windows)]
    #[test]
    fn test_job_object_creation() {
        let job = JobObject::new();
        assert!(job.is_ok(), "gagal membuat Windows Job Object");
    }
}
