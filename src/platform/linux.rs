//! Linux (skeleton for a future version; checked to compile with `cargo check --target x86_64-unknown-linux-gnu`).
//! To do: tray with `ksni` (StatusNotifierItem), single instance with a lock file, and bringing the other window to front.

use super::ProcInfo;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

pub const WINDOW_TITLE: &str = "Magma";

pub fn no_window(_cmd: &mut Command) {}

/// Basalt in its own process group, so it can be stopped as a whole.
pub fn detach(cmd: &mut Command) {
    cmd.process_group(0);
}

pub fn processes() -> Vec<ProcInfo> {
    let mut out = vec![];
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(e.path().join("stat")) else {
            continue;
        };
        // pid (comm) state ppid ...  — comm may contain spaces and parentheses: split at the last ')'
        let ppid = stat
            .rfind(')')
            .and_then(|i| stat[i + 1..].split_whitespace().nth(1))
            .and_then(|s| s.parse().ok());
        if let Some(ppid) = ppid {
            out.push(ProcInfo { pid, ppid });
        }
    }
    out
}

pub fn exe_path(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}

pub fn process_alive(pid: u32) -> bool {
    std::path::Path::new(&format!("/proc/{pid}")).exists()
}

pub fn kill(pid: u32) -> bool {
    unsafe { libc::kill(pid as i32, libc::SIGKILL) == 0 }
}

/// PID listening on the port: socket inode from /proc/net/tcp{,6}, then a search in /proc/*/fd.
pub fn listener_pid(port: u16) -> Option<u32> {
    let mut inodes = vec![];
    for file in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        for line in text.lines().skip(1) {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() < 10 || cols[3] != "0A" {
                continue; // 0A = LISTEN
            }
            let p = cols[1]
                .rsplit(':')
                .next()
                .and_then(|h| u16::from_str_radix(h, 16).ok());
            if p == Some(port) {
                inodes.push(format!("socket:[{}]", cols[9]));
            }
        }
    }
    if inodes.is_empty() {
        return None;
    }
    for e in std::fs::read_dir("/proc").ok()?.flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        for fd in std::fs::read_dir(e.path().join("fd"))
            .into_iter()
            .flatten()
            .flatten()
        {
            if let Ok(target) = std::fs::read_link(fd.path()) {
                if inodes.iter().any(|i| target.to_string_lossy() == *i) {
                    return Some(pid);
                }
            }
        }
    }
    None
}

pub fn local_timestamp() -> (String, String) {
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        let (y, mo, d, h, mi, s) = (
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec,
        );
        (
            format!("{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}"),
            format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}"),
        )
    }
}

/// Physical RAM in MiB: (total, available).
pub fn ram_mib() -> Option<(u64, u64)> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let mib = |key: &str| -> Option<u64> {
        let line = text.lines().find(|l| l.starts_with(key))?;
        Some(line.split_whitespace().nth(1)?.parse::<u64>().ok()? / 1024)
    };
    Some((mib("MemTotal:")?, mib("MemAvailable:")?))
}

/// Linux has no such limit by default.
pub fn commit_mib() -> Option<(u64, u64)> {
    None
}

pub fn system_build() -> Option<u32> {
    None
}

/// Bytes the user can still write on the disk of an existing folder.
pub fn disk_free(dir: &std::path::Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    let ok = unsafe { libc::statvfs(path.as_ptr(), &mut s) } == 0;
    ok.then(|| s.f_bavail as u64 * s.f_frsize as u64)
}

pub fn map_file(path: &std::path::Path) -> Option<&'static [u8]> {
    std::fs::read(path).ok().map(|b| &*b.leak())
}

pub fn screen_of_own_window(_title: &str) -> Option<(f32, f32)> {
    None
}

pub fn system_is_spanish() -> bool {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
        .map_or(false, |v| v.starts_with("es"))
}

pub fn copy_text(text: &str) -> bool {
    use std::io::Write;
    for (prog, args) in [
        ("wl-copy", vec![]),
        ("xclip", vec!["-selection", "clipboard"]),
    ] {
        if let Ok(mut child) = Command::new(prog)
            .args(&args)
            .stdin(std::process::Stdio::piped())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            return child.wait().map_or(false, |s| s.success());
        }
    }
    false
}

pub fn clipboard_files() -> Vec<PathBuf> {
    vec![] // to do, as the rest of what the chat takes from the desktop
}

pub fn clipboard_has_files() -> bool {
    false
}

pub fn clipboard_has_image() -> bool {
    false
}

pub fn clipboard_image() -> Option<Vec<u8>> {
    None
}

pub fn pasting() -> bool {
    false
}

pub fn open_camera() -> Option<PathBuf> {
    None
}

pub fn open(target: &str) -> bool {
    Command::new("xdg-open").arg(target).spawn().is_ok()
}

pub fn attach_console() {}

pub struct InstanceGuard;

pub fn single_instance() -> Option<InstanceGuard> {
    Some(InstanceGuard) // to do: lock file in $XDG_RUNTIME_DIR
}

pub fn show_other_instance() -> bool {
    false
}

/// There is no tray yet.
pub fn in_tray() -> bool {
    false
}

/// Not done yet.
pub fn has_shortcut(_: super::Shortcut) -> bool {
    false
}

pub fn set_shortcut(_: super::Shortcut, _: bool) -> Result<(), String> {
    Err("not supported".into())
}
