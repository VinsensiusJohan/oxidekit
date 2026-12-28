use std::net::{Ipv4Addr, SocketAddrV4, TcpListener};
use std::path::Path;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

fn new_cmd<S: AsRef<std::ffi::OsStr>>(program: S) -> std::process::Command {
    let mut cmd = std::process::Command::new(program);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

#[derive(Debug, Clone)]
pub struct PortOwner {
    pub pid: u32,
    pub name: String,
}

pub fn is_port_available(port: u16) -> bool {
    // Jika sudah ada pemilik port di LISTENING (IPv4 maupun IPv6), berarti tidak FREE
    if find_port_owner(port).is_some() {
        return false;
    }

    let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
    TcpListener::bind(addr).is_ok()
}

pub fn check_vcredist() -> bool {
    let system32 = std::env::var("SystemRoot")
        .map(|root| Path::new(&root).join("System32").join("vcruntime140.dll"))
        .unwrap_or_else(|_| Path::new(r"C:\Windows\System32\vcruntime140.dll").to_path_buf());
    system32.exists()
}

/// Mencari PID dan nama proses yang sedang LISTENING pada port tertentu (Windows)
pub fn find_port_owner(port: u16) -> Option<PortOwner> {
    #[cfg(windows)]
    {
        // Hapus "-p", "TCP" agar output mencakup TCP IPv4 (0.0.0.0 / 127.0.0.1) dan IPv6 ([::])
        let output = new_cmd("netstat").args(["-ano"]).output().ok()?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        let port_suffix = format!(":{}", port);

        for line in stdout.lines() {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() >= 5
                && cols[0] == "TCP"
                && cols[3] == "LISTENING"
                && cols[1].ends_with(&port_suffix)
            {
                if let Ok(pid) = cols[4].parse::<u32>() {
                    let name = get_process_name(pid).unwrap_or_else(|| "unknown".to_string());
                    return Some(PortOwner { pid, name });
                }
            }
        }
    }
    None
}

#[cfg(windows)]
fn get_process_name(pid: u32) -> Option<String> {
    let output = new_cmd("tasklist")
        .args(["/FI", &format!("PID eq {}", pid), "/FO", "CSV", "/NH"])
        .output()
        .ok()?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout.lines().next()?.trim();
    if line.starts_with('"') {
        let end = line[1..].find('"')?;
        return Some(line[1..1 + end].to_string());
    }
    None
}
