#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use oxidekit_core::{
    add_site, copy_toolchain, detect_default_installs, get_managed_pid, list_log_files, list_sites,
    reload_nginx, remove_site, restart_services, scan_toolchains, scan_versions, stop_services,
    tail_log_file, DetectedToolchain, OxideConfig, PortOwner, SiteEntry,
};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([720.0, 460.0])
            .with_min_inner_size([600.0, 380.0])
            .with_title("OxideKit"),
        ..Default::default()
    };

    eframe::run_native(
        "OxideKit",
        options,
        Box::new(|_cc| Ok(Box::new(OxideKitApp::new()))),
    )
}

fn resolve_base_dir() -> PathBuf {
    if let Ok(exe_path) = std::env::current_exe() {
        for ancestor in exe_path.ancestors().skip(1) {
            if ancestor.join("config.toml").exists() || ancestor.join("bin").is_dir() {
                return ancestor.to_path_buf();
            }
        }
        // Fallback: gunakan folder tempat exe berada jika dijalankan mandiri
        if let Some(parent) = exe_path.parent() {
            return parent.to_path_buf();
        }
    }

    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

#[derive(PartialEq)]
enum ActiveTab {
    Dashboard,
    Sites,
    Logs,
    Versions,
    Migrate,
}

enum PendingAction {
    Restart(&'static str),
    Stop(&'static str),
    ReloadNginx,
}

struct ServiceStatus {
    nginx: Option<PortOwner>,
    php: Option<PortOwner>,
    mysql: Option<PortOwner>,
    apache: Option<PortOwner>,
}

struct OxideKitApp {
    base_dir: PathBuf,
    active_tab: ActiveTab,
    status: ServiceStatus,
    last_refresh: Instant,
    last_message: String,
    is_error: bool,
    // State untuk tab Logs
    log_files: Vec<String>,
    selected_log: String,
    log_content: String,
    log_lines: usize,
    auto_refresh_logs: bool,
    // State untuk tab Versions
    config: OxideConfig,
    nginx_versions: Vec<String>,
    php_versions: Vec<String>,
    mysql_versions: Vec<String>,
    // State untuk tab Sites
    sites: Vec<SiteEntry>,
    new_site_name: String,
    new_site_path: String,
    new_site_domain: String,
    // State untuk tab Migrate
    // State untuk tab Migrate
    migrate_sources: Vec<(String, PathBuf)>,
    migrate_custom_path: String,
    detected_toolchains: Vec<DetectedToolchain>,
    // State untuk konfirmasi keluar
    show_exit_dialog: bool,
    allow_close: bool,
}

impl OxideKitApp {
    fn new() -> Self {
        let base_dir = resolve_base_dir();
        let config_path = base_dir.join("config.toml");
        let config = OxideConfig::load_or_create(&config_path).unwrap_or_default();

        let mut app = Self {
            base_dir,
            active_tab: ActiveTab::Dashboard,
            status: ServiceStatus {
                nginx: None,
                php: None,
                mysql: None,
                apache: None,
            },
            last_refresh: Instant::now() - Duration::from_secs(10),
            last_message: "Siap digunakan.".to_string(),
            is_error: false,
            log_files: Vec::new(),
            selected_log: String::new(),
            log_content: String::new(),
            log_lines: 100,
            auto_refresh_logs: true,
            config,
            nginx_versions: Vec::new(),
            php_versions: Vec::new(),
            mysql_versions: Vec::new(),
            sites: Vec::new(),
            new_site_name: String::new(),
            new_site_path: String::new(),
            new_site_domain: String::new(),
            migrate_sources: Vec::new(),
            migrate_custom_path: r"C:\laragon".to_string(),
            detected_toolchains: Vec::new(),
            show_exit_dialog: false,
            allow_close: false,
        };
        app.refresh_status();
        app.refresh_log_files();
        app.refresh_versions();
        app.refresh_sites();
        app.refresh_migrate_sources();
        app
    }

    fn refresh_versions(&mut self) {
        let bin_dir = self.base_dir.join("bin");
        self.nginx_versions = scan_versions(&bin_dir, "nginx")
            .into_iter()
            .map(|v| v.name)
            .collect();
        self.php_versions = scan_versions(&bin_dir, "php")
            .into_iter()
            .map(|v| v.name)
            .collect();
        self.mysql_versions = scan_versions(&bin_dir, "mysql")
            .into_iter()
            .map(|v| v.name)
            .collect();

        // Auto-select jika hanya ada 1 versi dan config masih kosong
        let mut auto_updated = false;

        if self.config.versions.nginx.is_none() && self.nginx_versions.len() == 1 {
            self.config.versions.nginx = Some(self.nginx_versions[0].clone());
            auto_updated = true;
        }
        if self.config.versions.php.is_none() && self.php_versions.len() == 1 {
            self.config.versions.php = Some(self.php_versions[0].clone());
            auto_updated = true;
        }
        if self.config.versions.mysql.is_none() && self.mysql_versions.len() == 1 {
            self.config.versions.mysql = Some(self.mysql_versions[0].clone());
            auto_updated = true;
        }

        if auto_updated {
            self.save_config();
        }
    }

    fn save_config(&mut self) {
        let config_path = self.base_dir.join("config.toml");
        match self.config.save(&config_path) {
            Ok(()) => self.set_message(
                "Versi berhasil disimpan. Restart service agar versi baru aktif.".to_string(),
                false,
            ),
            Err(err) => self.set_message(format!("Gagal menyimpan config: {}", err), true),
        }
    }

    fn refresh_status(&mut self) {
        if let Ok(cfg) = OxideConfig::load_or_create(self.base_dir.join("config.toml")) {
            self.config = cfg;
        }
        self.status.nginx = get_managed_pid(&self.base_dir, "nginx").map(|pid| PortOwner {
            pid,
            name: "nginx.exe".to_string(),
        });
        self.status.apache = get_managed_pid(&self.base_dir, "apache").map(|pid| PortOwner {
            pid,
            name: "httpd.exe".to_string(),
        });
        self.status.php = get_managed_pid(&self.base_dir, "php").map(|pid| PortOwner {
            pid,
            name: "php-cgi.exe".to_string(),
        });
        self.status.mysql = get_managed_pid(&self.base_dir, "mysql").map(|pid| PortOwner {
            pid,
            name: "mysqld.exe".to_string(),
        });
        self.last_refresh = Instant::now();
    }

    fn refresh_log_files(&mut self) {
        let logs_dir = self.base_dir.join("logs");
        let files = list_log_files(&logs_dir);
        self.log_files = files.into_iter().map(|f| f.name).collect();

        if self.selected_log.is_empty() && !self.log_files.is_empty() {
            self.selected_log = self.log_files[0].clone();
        }
        self.refresh_log_content();
    }

    fn refresh_log_content(&mut self) {
        if self.selected_log.is_empty() {
            self.log_content = "(Belum ada file log yang dipilih)".to_string();
            return;
        }
        let log_path = self.base_dir.join("logs").join(&self.selected_log);
        match tail_log_file(&log_path, self.log_lines) {
            Ok(lines) => {
                self.log_content = if lines.is_empty() {
                    "(File log masih kosong)".to_string()
                } else {
                    lines.join("\n")
                };
            }
            Err(err) => {
                self.log_content = format!("Gagal membaca '{}': {}", self.selected_log, err);
            }
        }
    }

    fn clear_selected_log(&mut self) {
        if self.selected_log.is_empty() {
            return;
        }
        let log_path = self.base_dir.join("logs").join(&self.selected_log);
        match std::fs::write(&log_path, "") {
            Ok(()) => {
                self.log_content = "(File log masih kosong)".to_string();
                self.set_message(
                    format!("Isi log '{}' berhasil dikosongkan.", self.selected_log),
                    false,
                );
            }
            Err(err) => {
                self.set_message(
                    format!("Gagal mengosongkan '{}': {}", self.selected_log, err),
                    true,
                );
            }
        }
    }

    fn set_message(&mut self, msg: String, is_error: bool) {
        self.last_message = msg;
        self.is_error = is_error;
    }

    fn run_restart(&mut self, target: &str) {
        match restart_services(&self.base_dir, target) {
            Ok(logs) => self.set_message(logs.join(" | "), false),
            Err(err) => self.set_message(format!("Gagal restart '{}': {}", target, err), true),
        }
        self.refresh_status();
    }

    fn run_stop(&mut self, target: &str) {
        match stop_services(&self.base_dir, target) {
            Ok(logs) => self.set_message(logs.join(" | "), false),
            Err(err) => self.set_message(format!("Gagal stop '{}': {}", target, err), true),
        }
        self.refresh_status();
    }

    fn run_reload_nginx(&mut self) {
        match reload_nginx(&self.base_dir) {
            Ok(()) => self.set_message("Konfigurasi Nginx berhasil di-reload.".to_string(), false),
            Err(err) => self.set_message(format!("Gagal reload Nginx: {}", err), true),
        }
        self.refresh_status();
    }

    fn refresh_sites(&mut self) {
        self.sites = list_sites(&self.base_dir);
    }

    fn handle_add_site(&mut self) {
        let domain_opt = if self.new_site_domain.trim().is_empty() {
            None
        } else {
            Some(self.new_site_domain.trim())
        };

        match add_site(
            &self.base_dir,
            &self.new_site_name,
            &self.new_site_path,
            self.config.ports.http,
            self.config.ports.php,
            domain_opt,
        ) {
            Ok(entry) => {
                let msg = format!(
                    "Site '{}' ditambahkan ({}). Reload Nginx agar aktif.",
                    entry.name,
                    entry.url()
                );
                self.new_site_name.clear();
                self.new_site_path.clear();
                self.new_site_domain.clear();
                self.refresh_sites();
                self.set_message(msg, false);
            }
            Err(err) => {
                self.set_message(format!("Gagal menambah site: {}", err), true);
            }
        }
    }

    fn handle_remove_site(&mut self, name: &str) {
        match remove_site(&self.base_dir, name) {
            Ok(()) => {
                self.refresh_sites();
                self.set_message(
                    format!("Site '{}' dihapus. Reload Nginx agar aktif.", name),
                    false,
                );
            }
            Err(err) => {
                self.set_message(format!("Gagal menghapus site '{}': {}", name, err), true);
            }
        }
    }

    fn refresh_migrate_sources(&mut self) {
        self.migrate_sources = detect_default_installs();
        let mut found = Vec::new();
        for (label, path) in &self.migrate_sources {
            found.extend(scan_toolchains(path, label, &self.base_dir));
        }
        self.detected_toolchains = found;
    }

    fn scan_custom_migrate_path(&mut self) {
        let p = PathBuf::from(self.migrate_custom_path.trim());
        if !p.is_dir() {
            self.set_message(format!("Folder tidak ditemukan: {}", p.display()), true);
            return;
        }
        self.detected_toolchains = scan_toolchains(&p, "Custom", &self.base_dir);
        self.set_message(
            format!(
                "Ditemukan {} toolchain di '{}'.",
                self.detected_toolchains.len(),
                p.display()
            ),
            false,
        );
    }

    fn import_toolchain(&mut self, item: &DetectedToolchain) {
        match copy_toolchain(item, &self.base_dir) {
            Ok(dest) => {
                self.refresh_migrate_sources();
                self.refresh_versions();
                self.set_message(
                    format!(
                        "{} '{}' berhasil disalin ke {}.",
                        item.engine.display_name(),
                        item.version_name,
                        dest.display()
                    ),
                    false,
                );
            }
            Err(err) => {
                self.set_message(err, true);
            }
        }
    }

    fn open_folder(&mut self, path: &str) {
        let win_path = path.replace('/', "\\");
        match std::process::Command::new("explorer")
            .arg(&win_path)
            .spawn()
        {
            Ok(_) => self.set_message(format!("Membuka folder: {}", win_path), false),
            Err(err) => self.set_message(
                format!("Gagal membuka folder '{}': {}", win_path, err),
                true,
            ),
        }
    }
}

impl eframe::App for OxideKitApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Refresh otomatis setiap 2 detik
        if self.last_refresh.elapsed() >= Duration::from_secs(2) {
            self.refresh_status();
            if self.active_tab == ActiveTab::Logs && self.auto_refresh_logs {
                self.refresh_log_content();
            }
        }
        ctx.request_repaint_after(Duration::from_secs(2));

        let mut pending: Option<PendingAction> = None;

        // Tangkap klik tombol X pada jendela
        if ctx.input(|i| i.viewport().close_requested()) {
            let any_running = self.status.nginx.is_some()
                || self.status.php.is_some()
                || self.status.mysql.is_some()
                || self.status.apache.is_some();

            if any_running && !self.allow_close {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.show_exit_dialog = true;
            }
        }

        // 1. Status bar di bagian bawah (digambar SEBELUM CentralPanel)
        egui::TopBottomPanel::bottom("status_bar").show(ctx, |ui| {
            ui.add_space(4.0);
            let color = if self.is_error {
                egui::Color32::from_rgb(220, 80, 80)
            } else {
                egui::Color32::from_rgb(100, 190, 120)
            };
            ui.colored_label(color, &self.last_message);
            ui.add_space(2.0);
        });

        // 2. Konten utama (otomatis mengisi sisa ruang di atas status bar)
        egui::CentralPanel::default().show(ctx, |ui| {
            // Header & Navigasi Tab
            ui.horizontal(|ui| {
                ui.heading("OxideKit");
                ui.label(
                egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                        .small()
                        .color(egui::Color32::GRAY),
                );
                ui.separator();
                ui.selectable_value(&mut self.active_tab, ActiveTab::Dashboard, "Dashboard");
                ui.selectable_value(&mut self.active_tab, ActiveTab::Sites, "Sites");
                ui.selectable_value(&mut self.active_tab, ActiveTab::Logs, "Logs");
                ui.selectable_value(&mut self.active_tab, ActiveTab::Versions, "Versions");
                ui.selectable_value(&mut self.active_tab, ActiveTab::Migrate, "Migrate");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Refresh").clicked() {
                        self.refresh_status();
                        if self.active_tab == ActiveTab::Logs {
                            self.refresh_log_files();
                        }
                        if self.active_tab == ActiveTab::Versions {
                            self.refresh_versions();
                        }
                        if self.active_tab == ActiveTab::Sites {
                            self.refresh_sites();
                        }
                        if self.active_tab == ActiveTab::Migrate {
                            self.refresh_migrate_sources();
                        }
                        self.set_message("Data diperbarui.".to_string(), false);
                    }
                });
            });
            ui.label(egui::RichText::new(format!("Base Dir: {}", self.base_dir.display())).weak());
            ui.separator();

            match self.active_tab {
                ActiveTab::Dashboard => {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button("Start / Restart All").clicked() {
                            pending = Some(PendingAction::Restart("all"));
                        }
                        if ui.button("Stop All").clicked() {
                            pending = Some(PendingAction::Stop("all"));
                        }
                    });
                    ui.add_space(10.0);

                    egui::Grid::new("services_grid")
                        .num_columns(4)
                        .spacing([20.0, 12.0])
                        .striped(true)
                        .show(ui, |ui| {
                            ui.strong("Service");
                            ui.strong("Port");
                            ui.strong("Status");
                            ui.strong("Aksi");
                            ui.end_row();

                            if let Some(act) = render_service_row(
                                ui,
                                "Nginx",
                                "nginx",
                                self.config.ports.http,
                                &self.status.nginx,
                                true,
                            ) {
                                pending = Some(act);
                            }
                            if let Some(act) = render_service_row(
                                ui,
                                "Apache",
                                "apache",
                                self.config.ports.apache,
                                &self.status.apache,
                                false,
                            ) {
                                pending = Some(act);
                            }
                            if let Some(act) = render_service_row(
                                ui,
                                "PHP-CGI",
                                "php",
                                self.config.ports.php,
                                &self.status.php,
                                false,
                            ) {
                                pending = Some(act);
                            }
                            if let Some(act) = render_service_row(
                                ui,
                                "MySQL",
                                "mysql",
                                self.config.ports.mysql,
                                &self.status.mysql,
                                false,
                            ) {
                                pending = Some(act);
                            }
                        });
                        ui.add_space(14.0);
                        ui.separator();
                        ui.add_space(6.0);
                        ui.strong("Pengaturan Port");
                        ui.add_space(4.0);

                        let mut port_changed = false;
                        ui.horizontal(|ui| {
                            ui.label("Nginx:");
                            port_changed |= ui.add(egui::DragValue::new(&mut self.config.ports.http).range(1..=65535)).changed();
                            ui.add_space(10.0);
                            ui.label("Apache:");
                            port_changed |= ui.add(egui::DragValue::new(&mut self.config.ports.apache).range(1..=65535)).changed();
                            ui.add_space(10.0);
                            ui.label("PHP-CGI:");
                            port_changed |= ui.add(egui::DragValue::new(&mut self.config.ports.php).range(1..=65535)).changed();
                            ui.add_space(10.0);
                            ui.label("MySQL:");
                            port_changed |= ui.add(egui::DragValue::new(&mut self.config.ports.mysql).range(1..=65535)).changed();
                        });

                        if port_changed {
                            let _ = self.config.save(self.base_dir.join("config.toml"));
                            self.refresh_status();
                        }
                }
                ActiveTab::Logs => {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label("File:");
                        egui::ComboBox::from_id_salt("log_file_combo")
                            .selected_text(if self.selected_log.is_empty() {
                                "Pilih log..."
                            } else {
                                &self.selected_log
                            })
                            .show_ui(ui, |ui| {
                                let files = self.log_files.clone();
                                for file in files {
                                    if ui
                                        .selectable_value(
                                            &mut self.selected_log,
                                            file.clone(),
                                            &file,
                                        )
                                        .changed()
                                    {
                                        self.refresh_log_content();
                                    }
                                }
                            });

                        ui.checkbox(&mut self.auto_refresh_logs, "Auto-refresh");
                        if ui.button("Muat Ulang").clicked() {
                            self.refresh_log_files();
                        }
                        if !self.selected_log.is_empty() && ui.button("Bersihkan Log").clicked() {
                            self.clear_selected_log();
                        }
                    });
                    ui.add_space(6.0);

                    egui::ScrollArea::both()
                        .auto_shrink([false, false])
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut self.log_content)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(f32::INFINITY)
                                    .interactive(true),
                            );
                        });
                }
                ActiveTab::Versions => {
                    ui.add_space(6.0);
                    let mut changed = false;

                    egui::Grid::new("versions_grid")
                        .num_columns(2)
                        .spacing([20.0, 12.0])
                        .show(ui, |ui| {
                            // Nginx
                            ui.strong("Nginx");
                            let selected_nginx = self
                                .config
                                .versions
                                .nginx
                                .clone()
                                .unwrap_or_else(|| "(belum diatur)".to_string());
                            egui::ComboBox::from_id_salt("nginx_version_combo")
                                .selected_text(selected_nginx)
                                .show_ui(ui, |ui| {
                                    for ver in &self.nginx_versions {
                                        if ui
                                            .selectable_value(
                                                &mut self.config.versions.nginx,
                                                Some(ver.clone()),
                                                ver,
                                            )
                                            .changed()
                                        {
                                            changed = true;
                                        }
                                    }
                                });
                            ui.end_row();

                            // PHP
                            ui.strong("PHP");
                            let selected_php = self
                                .config
                                .versions
                                .php
                                .clone()
                                .unwrap_or_else(|| "(belum diatur)".to_string());
                            egui::ComboBox::from_id_salt("php_version_combo")
                                .selected_text(selected_php)
                                .show_ui(ui, |ui| {
                                    for ver in &self.php_versions {
                                        if ui
                                            .selectable_value(
                                                &mut self.config.versions.php,
                                                Some(ver.clone()),
                                                ver,
                                            )
                                            .changed()
                                        {
                                            changed = true;
                                        }
                                    }
                                });
                            ui.end_row();

                            // MySQL
                            ui.strong("MySQL");
                            let selected_mysql = self
                                .config
                                .versions
                                .mysql
                                .clone()
                                .unwrap_or_else(|| "(belum diatur)".to_string());
                            egui::ComboBox::from_id_salt("mysql_version_combo")
                                .selected_text(selected_mysql)
                                .show_ui(ui, |ui| {
                                    for ver in &self.mysql_versions {
                                        if ui
                                            .selectable_value(
                                                &mut self.config.versions.mysql,
                                                Some(ver.clone()),
                                                ver,
                                            )
                                            .changed()
                                        {
                                            changed = true;
                                        }
                                    }
                                });
                            ui.end_row();
                        });

                    ui.add_space(12.0);
                    ui.label(
                        egui::RichText::new(
                            "Catatan: setelah mengganti versi, restart service terkait di tab Dashboard.",
                        )
                        .weak(),
                    );

                    if changed {
                        self.save_config();
                    }
                }
                ActiveTab::Sites => {
                    ui.add_space(6.0);
                    ui.strong("Tambah Site Baru");
                    ui.add_space(4.0);

                    egui::Grid::new("add_site_grid")
                        .num_columns(2)
                        .spacing([12.0, 6.0])
                        .show(ui, |ui| {
                            ui.label("Nama:");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.new_site_name)
                                    .hint_text("misal: api-laundry")
                                    .desired_width(260.0),
                            );
                            ui.end_row();

                            ui.label("Folder Path:");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.new_site_path)
                                    .hint_text(r"misal: D:\Project\api-laundry\public")
                                    .desired_width(360.0),
                            );
                            ui.end_row();

                            ui.label("Domain (opsional):");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.new_site_domain)
                                    .hint_text("kosongkan = <nama>.localhost")
                                    .desired_width(260.0),
                            );
                            ui.end_row();
                        });

                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button("Tambah Site").clicked() {
                            self.handle_add_site();
                        }
                        if self.status.nginx.is_some() && ui.button("Reload Nginx").clicked() {
                            pending = Some(PendingAction::ReloadNginx);
                        }
                    });

                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(6.0);

                    ui.strong(format!("Daftar Sites ({})", self.sites.len()));
                    ui.add_space(4.0);

                    let mut to_remove: Option<String> = None;
                    let mut to_open: Option<String> = None;

                    if self.sites.is_empty() {
                        ui.label(
                            egui::RichText::new("Belum ada site terdaftar di sites-enabled.")
                                .weak(),
                        );
                    } else {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                egui::Grid::new("sites_list_grid")
                                    .num_columns(4)
                                    .spacing([16.0, 10.0])
                                    .striped(true)
                                    .show(ui, |ui| {
                                        ui.strong("Nama");
                                        ui.strong("URL");
                                        ui.strong("Path");
                                        ui.strong("Aksi");
                                        ui.end_row();

                                        for site in &self.sites {
                                            ui.label(&site.name);
                                            ui.hyperlink_to(site.url(), site.url());
                                            ui.label(
                                                egui::RichText::new(&site.path).weak().small(),
                                            );
                                            ui.horizontal(|ui| {
                                            if ui.button("Buka Folder").clicked() {
                                                to_open = Some(site.path.clone());
                                            }
                                            if ui.button("Hapus").clicked() {
                                                to_remove = Some(site.name.clone());
                                            }
                                        });
                                            ui.end_row();
                                        }
                                    });
                            });
                    }

                    if let Some(name) = to_remove {
                        self.handle_remove_site(&name);
                    }
                    if let Some(path) = to_open {
                        self.open_folder(&path);
                    }
                }
                ActiveTab::Migrate => {
                    ui.add_space(6.0);
                    ui.strong("Migrasi Toolchain (PHP, Nginx, Apache, MySQL/MariaDB)");
                    ui.add_space(4.0);

                    ui.horizontal(|ui| {
                        ui.label("Folder Instalasi:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.migrate_custom_path)
                                .hint_text(r"misal: C:\laragon atau C:\xampp")
                                .desired_width(300.0),
                        );
                        if ui.button("Scan Folder").clicked() {
                            self.scan_custom_migrate_path();
                        }
                        if ui.button("Auto-Detect").clicked() {
                            self.refresh_migrate_sources();
                            self.set_message(
                                format!(
                                    "Auto-detect menemukan {} toolchain.",
                                    self.detected_toolchains.len()
                                ),
                                false,
                            );
                        }
                    });

                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(6.0);

                    ui.strong(format!(
                        "Toolchain Terdeteksi ({})",
                        self.detected_toolchains.len()
                    ));
                    ui.add_space(4.0);

                    let mut to_import: Option<DetectedToolchain> = None;
                    let mut to_open: Option<String> = None;

                    if self.detected_toolchains.is_empty() {
                        ui.label(
                            egui::RichText::new(
                                "Belum ada toolchain ditemukan. Pastikan C:\\laragon atau C:\\xampp ada, atau gunakan Scan Folder.",
                            )
                            .weak(),
                        );
                    } else {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                egui::Grid::new("migrate_grid")
                                    .num_columns(5)
                                    .spacing([16.0, 10.0])
                                    .striped(true)
                                    .show(ui, |ui| {
                                        ui.strong("Engine");
                                        ui.strong("Versi");
                                        ui.strong("Sumber");
                                        ui.strong("Status");
                                        ui.strong("Aksi");
                                        ui.end_row();

                                        for item in &self.detected_toolchains {
                                            ui.label(item.engine.display_name());
                                            ui.label(&item.version_name);
                                            ui.label(&item.source_label);

                                            if item.already_exists {
                                                ui.colored_label(
                                                    egui::Color32::from_rgb(100, 190, 120),
                                                    "Sudah di bin/",
                                                );
                                            } else {
                                                ui.label(
                                                    egui::RichText::new("Belum disalin").weak(),
                                                );
                                            }

                                            ui.horizontal(|ui| {
                                                if ui.button("Buka Folder").clicked() {
                                                    to_open = Some(
                                                        item.source_path
                                                            .to_string_lossy()
                                                            .to_string(),
                                                    );
                                                }
                                                if !item.already_exists
                                                    && ui.button("Salin ke OxideKit").clicked()
                                                {
                                                    to_import = Some(item.clone());
                                                }
                                            });
                                            ui.end_row();
                                        }
                                    });
                            });
                    }

                    if let Some(item) = to_import {
                        self.import_toolchain(&item);
                    }
                    if let Some(path) = to_open {
                        self.open_folder(&path);
                    }
                }
            }
        });

        if let Some(action) = pending {
            match action {
                PendingAction::Restart(target) => self.run_restart(target),
                PendingAction::Stop(target) => self.run_stop(target),
                PendingAction::ReloadNginx => self.run_reload_nginx(),
            }
        }

        // Popup konfirmasi keluar jika masih ada service aktif
        if self.show_exit_dialog {
            let mut active_list = Vec::new();
            if self.status.nginx.is_some() {
                active_list.push("Nginx");
            }
            if self.status.apache.is_some() {
                active_list.push("Apache");
            }
            if self.status.php.is_some() {
                active_list.push("PHP-CGI");
            }
            if self.status.mysql.is_some() {
                active_list.push("MySQL");
            }

            egui::Window::new("Service Masih Berjalan")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_min_width(380.0);
                    ui.label(format!(
                        "Service berikut masih aktif: {}.",
                        active_list.join(", ")
                    ));
                    ui.add_space(4.0);
                    ui.label("Pilih tindakan sebelum menutup OxideKit:");
                    ui.add_space(12.0);

                    ui.horizontal(|ui| {
                        // Tombol Merah: Hentikan semua service & tutup
                        let stop_btn = egui::Button::new(
                            egui::RichText::new("Hentikan Service & Tutup")
                                .color(egui::Color32::WHITE)
                                .strong(),
                        )
                        .fill(egui::Color32::from_rgb(190, 55, 55));

                        if ui.add(stop_btn).clicked() {
                            let _ = stop_services(&self.base_dir, "all");
                            self.show_exit_dialog = false;
                            self.allow_close = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }

                        // Tombol Biru: Tutup jendela, biarkan service tetap hidup
                        let bg_btn = egui::Button::new(
                            egui::RichText::new("Biarkan di Background")
                                .color(egui::Color32::WHITE)
                                .strong(),
                        )
                        .fill(egui::Color32::from_rgb(45, 115, 190));

                        if ui.add(bg_btn).clicked() {
                            self.show_exit_dialog = false;
                            self.allow_close = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }

                        // Tombol Netral: Batal
                        if ui.button("Batal").clicked() {
                            self.show_exit_dialog = false;
                        }
                    });
                });
        }
    }
}

fn render_service_row(
    ui: &mut egui::Ui,
    label: &str,
    service_key: &'static str,
    port: u16,
    owner: &Option<PortOwner>,
    can_reload: bool,
) -> Option<PendingAction> {
    let mut action = None;

    ui.label(label);
    ui.label(port.to_string());

    if let Some(info) = owner {
        ui.colored_label(
            egui::Color32::from_rgb(90, 200, 120),
            format!("RUNNING (PID: {})", info.pid),
        );
    } else {
        ui.colored_label(egui::Color32::from_rgb(160, 160, 160), "STOPPED");
    }

    ui.horizontal(|ui| {
        if owner.is_some() {
            if ui.button("Stop").clicked() {
                action = Some(PendingAction::Stop(service_key));
            }
            if ui.button("Restart").clicked() {
                action = Some(PendingAction::Restart(service_key));
            }
        } else if ui.button("Start").clicked() {
            action = Some(PendingAction::Restart(service_key));
        }

        if can_reload && owner.is_some() && ui.button("Reload").clicked() {
            action = Some(PendingAction::ReloadNginx);
        }
    });

    ui.end_row();
    action
}
