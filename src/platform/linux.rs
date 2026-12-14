//! Linux. To do: installing Basalt (versions.rs, setup.rs), what the chat takes from the desktop, shortcuts and the tray
//! (`ksni`, StatusNotifierItem).

use super::{path_in, ProcInfo};
use std::collections::HashMap;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};

pub const WINDOW_TITLE: &str = "Magma";

pub fn no_window(_cmd: &mut Command) {}

/// In a session of its own: it does not end with the terminal that Magma was opened from.
pub fn detach(cmd: &mut Command) {
    // (setsid is one of the few things allowed between fork and exec)
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        })
    };
}

/// State and parent of a process. None: it is not there, or it has ended and only waits for its parent to notice.
fn parent(pid: u32) -> Option<u32> {
    // pid (comm) state ppid ...  — comm may contain spaces and parentheses: split at the last ')'
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let mut rest = stat[stat.rfind(')')? + 1..].split_whitespace();
    let state = rest.next()?;
    (!matches!(state, "Z" | "X")).then(|| rest.next()?.parse().ok())?
}

pub fn processes() -> Vec<ProcInfo> {
    let mut out = vec![];
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        if let Some(ppid) = parent(pid) {
            out.push(ProcInfo { pid, ppid });
        }
    }
    out
}

pub fn exe_path(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}

/// Does it run something of `dir`? Its executable or, if it is Python, its code: `basalt serve` becomes the Python of its
/// server (`exec`: `python -m serve.server`, from that folder), which can be anywhere. Only Python, and only with code of
/// that folder: a terminal opened there, or an editor with one of its files, is not Basalt.
pub fn runs_from(pid: u32, dir: &Path) -> bool {
    if dir.as_os_str().is_empty() {
        return false;
    }
    let Some(exe) = exe_path(pid) else { return false };
    // (/proc has the real paths, without symbolic links)
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    if path_in(&exe, &dir) {
        return true;
    }
    if !exe.file_name().is_some_and(|n| n.to_string_lossy().starts_with("python")) {
        return false;
    }
    let line = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    let cwd = std::fs::read_link(format!("/proc/{pid}/cwd")).unwrap_or_default();
    python_code(&line).and_then(|s| cwd.join(s).canonicalize().ok()).is_some_and(|s| path_in(&s, &dir))
}

/// What a Python runs, from its command line: its script, or the first folder of its module (`serve` in `-m serve.server`).
fn python_code(line: &[u8]) -> Option<PathBuf> {
    let mut args = line.split(|b| *b == 0).skip(1).map(String::from_utf8_lossy);
    while let Some(a) = args.next() {
        match a.as_ref() {
            "-c" | "-" | "" => return None,
            "-m" => return args.next()?.split('.').next().map(PathBuf::from),
            "-X" | "-W" => {
                args.next();
            }
            a if a.starts_with('-') => {}
            a => return Some(a.into()),
        }
    }
    None
}

pub fn process_alive(pid: u32) -> bool {
    parent(pid).is_some()
}

/// What finds the libraries of a program besides its own folder.
pub const LIBRARY_PATH: &str = "LD_LIBRARY_PATH";

/// Where a font of the system is: each distribution has them in other folders, so they are all looked at, once.
pub fn font_file(name: &str) -> Option<PathBuf> {
    static FONTS: OnceLock<HashMap<String, PathBuf>> = OnceLock::new();
    fn look(dir: &Path, depth: u8, found: &mut HashMap<String, PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = e.path();
            if path.is_dir() {
                if depth > 0 {
                    look(&path, depth - 1, found);
                }
            } else {
                found.entry(e.file_name().to_string_lossy().to_string()).or_insert(path);
            }
        }
    }
    let fonts = FONTS.get_or_init(|| {
        let mut found = HashMap::new();
        let home = dirs::home_dir().unwrap_or_default();
        let own = [dirs::data_dir().unwrap_or_default().join("fonts"), home.join(".fonts")];
        let all = ["/usr/share/fonts", "/usr/local/share/fonts", "/run/current-system/sw/share/X11/fonts"].map(PathBuf::from);
        own.iter().chain(&all).for_each(|d| look(d, 6, &mut found));
        found
    });
    fonts.get(name).cloned()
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

pub fn map_file(path: &Path) -> Option<&'static [u8]> {
    map(path).map(|b| &*b)
}

/// What is written there stays in the memory of this program: the file does not change.
fn map(path: &Path) -> Option<&'static mut [u8]> {
    use std::os::fd::AsRawFd;
    let file = std::fs::File::open(path).ok()?;
    let len = usize::try_from(file.metadata().ok()?.len()).ok().filter(|n| *n > 0)?;
    unsafe {
        let at = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE, file.as_raw_fd(), 0);
        (at != libc::MAP_FAILED).then(|| std::slice::from_raw_parts_mut(at as *mut u8, len))
    }
}

/// A font with rows of another height: what they have over and under the line, for letters of size 1. egui takes it from the
/// font, and it is the only way to change it.
pub fn map_font(path: &Path, row: (f32, f32)) -> Option<&'static [u8]> {
    let font = map(path)?;
    set_row(font, row);
    Some(font)
}

/// If it is not as expected, the font stays as it is.
fn set_row(font: &mut [u8], (over, under): (f32, f32)) -> Option<()> {
    let u16_at = |f: &[u8], at: usize| Some(u16::from_be_bytes(f.get(at..at + 2)?.try_into().ok()?));
    let table = |f: &[u8], name: &[u8]| -> Option<usize> {
        let entry = (0..u16_at(f, 4)? as usize).map(|i| 12 + 16 * i).find(|e| f.get(*e..e + 4) == Some(name))?;
        Some(u32::from_be_bytes(f.get(entry + 8..entry + 12)?.try_into().ok()?) as usize)
    };
    let unit = u16_at(font, table(font, b"head")? + 18)? as f32;
    let (over, under) = ((over * unit).round() as i16, (-under * unit).round() as i16);
    // (over, under and between rows: in two tables, and each font says which of them counts)
    for at in [table(font, b"hhea")? + 4, table(font, b"OS/2")? + 68] {
        let row = font.get_mut(at..at + 6)?;
        row[..2].copy_from_slice(&over.to_be_bytes());
        row[2..4].copy_from_slice(&under.to_be_bytes());
        row[4..].fill(0);
    }
    Some(())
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

/// The lock lasts as long as its file is open: the system releases it however the program ends.
pub struct InstanceGuard(#[allow(dead_code)] Option<std::fs::File>);

/// Where the other instances ask for the window.
static ASKED: Mutex<Option<UnixListener>> = Mutex::new(None);

fn runtime_file(name: &str) -> PathBuf {
    dirs::runtime_dir().or_else(dirs::config_dir).unwrap_or_else(std::env::temp_dir).join(name)
}

pub fn single_instance() -> Option<InstanceGuard> {
    let guard = lock(&runtime_file("magma.lock"))?;
    if guard.0.is_some() {
        // (a socket stays there when its program ends)
        let socket = runtime_file("magma.sock");
        let _ = std::fs::remove_file(&socket);
        *ASKED.lock().unwrap_or_else(|e| e.into_inner()) = UnixListener::bind(socket).ok();
    }
    Some(guard)
}

/// None: another one has it. Without a file to lock, nothing is blocked.
fn lock(path: &Path) -> Option<InstanceGuard> {
    use std::os::fd::AsRawFd;
    let Ok(file) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(path) else {
        return Some(InstanceGuard(None));
    };
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        return Some(InstanceGuard(Some(file)));
    }
    (std::io::Error::last_os_error().raw_os_error() != Some(libc::EWOULDBLOCK)).then_some(InstanceGuard(None))
}

/// Asks the other instance to show its window (see `when_asked_to_show`).
pub fn show_other_instance() -> bool {
    UnixStream::connect(runtime_file("magma.sock")).is_ok()
}

/// `show` is called, in another thread, each time that another instance asks for this window.
pub fn when_asked_to_show(show: impl Fn() + Send + 'static) {
    if let Some(asked) = ASKED.lock().unwrap_or_else(|e| e.into_inner()).take() {
        std::thread::spawn(move || asked.incoming().take_while(Result::is_ok).for_each(|_| show()));
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_of_python() {
        let of = |line: &str| python_code(line.replace(' ', "\0").as_bytes());
        assert_eq!(of("python3 /b/serve/server.py --port 8080"), Some("/b/serve/server.py".into()));
        assert_eq!(of("python3 -u -X utf8 -W ignore serve/server.py"), Some("serve/server.py".into()));
        assert_eq!(of("/b/.venv/bin/python -m serve.server --engine-bin /b/bin/basalt"), Some("serve".into()));
        assert_eq!((of("python3 -c x /b/a.py"), of("python3"), of("python3 -m")), (None, None, None));
    }

    #[test]
    fn what_runs_from_a_folder() {
        let me = std::process::id();
        let exe = std::env::current_exe().unwrap();
        assert!(runs_from(me, exe.parent().unwrap()));
        assert!(!runs_from(me, Path::new("/nowhere")) && !runs_from(me, Path::new("")));
    }

    /// A process that has ended stays in the list until its parent asks: it does not count.
    #[test]
    fn an_ended_process_is_not_alive() {
        let mut child = Command::new("true").spawn().unwrap();
        let pid = child.id();
        let t0 = std::time::Instant::now();
        while process_alive(pid) && t0.elapsed().as_secs() < 10 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(Path::new(&format!("/proc/{pid}")).exists() && !process_alive(pid));
        assert!(!processes().iter().any(|p| p.pid == pid));
        let _ = child.wait();
        assert!(process_alive(std::process::id()));
    }

    #[test]
    fn the_rows_of_a_font() {
        let mut font = vec![0u8; 400];
        font[5] = 3;
        for (i, (name, at)) in [(b"head", 100u32), (b"hhea", 200), (b"OS/2", 300)].into_iter().enumerate() {
            font[12 + 16 * i..][..4].copy_from_slice(name);
            font[20 + 16 * i..][..4].copy_from_slice(&at.to_be_bytes());
        }
        font[118..120].copy_from_slice(&1000u16.to_be_bytes());
        font[208..210].fill(9);
        assert!(set_row(&mut font, (1.079, 0.251)).is_some());
        let row = [1079i16.to_be_bytes(), (-251i16).to_be_bytes(), [0, 0]].concat();
        assert_eq!((&font[204..210], &font[368..374]), (&row[..], &row[..]));
        assert!(set_row(&mut [0; 20], (1.0, 0.2)).is_none() && set_row(&mut [], (1.0, 0.2)).is_none());
    }

    #[test]
    fn only_one_instance() {
        let file = std::env::temp_dir().join(format!("magma-lock-{}", std::process::id()));
        let first = lock(&file).unwrap();
        assert!(first.0.is_some() && lock(&file).is_none());
        drop(first);
        assert!(lock(&file).is_some());
        let _ = std::fs::remove_file(file);
    }
}
