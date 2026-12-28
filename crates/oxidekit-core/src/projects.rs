use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct ProjectInfo {
    pub name: String,
    pub path: PathBuf,
    pub url: String,
}

/// Memindai semua subfolder di dalam document root (www/)
pub fn list_projects(doc_root: &Path, http_port: u16) -> Vec<ProjectInfo> {
    let mut projects = Vec::new();
    let Ok(entries) = fs::read_dir(doc_root) else {
        return projects;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let name = entry.file_name().to_string_lossy().to_string();
            // Abaikan folder tersembunyi (seperti .git atau .vscode)
            if name.starts_with('.') {
                continue;
            }
            let url = format!("http://127.0.0.1:{}/{}", http_port, name);
            projects.push(ProjectInfo { name, path, url });
        }
    }

    projects.sort_by(|a, b| a.name.cmp(&b.name));
    projects
}
