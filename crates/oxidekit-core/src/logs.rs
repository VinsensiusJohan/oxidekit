use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct LogFileInfo {
    pub name: String,
    pub path: PathBuf,
    pub size_bytes: u64,
}

/// Memindai semua file .log di dalam folder logs/
pub fn list_log_files(logs_dir: &Path) -> Vec<LogFileInfo> {
    let mut files = Vec::new();
    let Ok(entries) = fs::read_dir(logs_dir) else {
        return files;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("log") {
            let name = entry.file_name().to_string_lossy().to_string();
            let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
            files.push(LogFileInfo {
                name,
                path,
                size_bytes,
            });
        }
    }

    files.sort_by(|a, b| a.name.cmp(&b.name));
    files
}

/// Membaca N baris terakhir dari sebuah file log
pub fn tail_log_file(path: &Path, lines: usize) -> Result<Vec<String>, std::io::Error> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let all_lines: Vec<String> = reader.lines().collect::<Result<_, _>>()?;
    let start = all_lines.len().saturating_sub(lines);
    Ok(all_lines[start..].to_vec())
}