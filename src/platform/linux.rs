//! Linux, with what is only for Wayland in `wayland.rs`.

use super::{wayland, ProcInfo};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const WINDOW_TITLE: &str = "Magma";

/// The caller has already resolved allowed links. Reject new ones in any component.
pub fn open_resolved(path: &Path, write: bool) -> std::io::Result<std::fs::File> {
    let access = if write { libc::O_RDWR } else { libc::O_RDONLY };
    open_without_links(path, access | libc::O_NONBLOCK)
}

pub fn open_parent(path: &Path) -> std::io::Result<std::fs::File> {
    open_without_links(path, libc::O_PATH | libc::O_DIRECTORY)
}

pub fn list_resolved(path: &Path, limit: usize) -> std::io::Result<Vec<super::FolderEntry>> {
    let dir = open_parent(path)?;
    // Keep the descriptor alive while read_dir opens the directory it points to.
    let entries = std::fs::read_dir(format!("/proc/self/fd/{}", dir.as_raw_fd()))?;
    entries.take(limit).map(|entry| {
        let entry = entry?;
        let kind = entry.file_type()?;
        Ok(super::FolderEntry {
            name: entry.file_name().to_string_lossy().into_owned(),
            directory: (!kind.is_symlink()).then(|| kind.is_dir()),
        })
    }).collect()
}

fn open_without_links(path: &Path, flags: i32) -> std::io::Result<std::fs::File> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = (flags | libc::O_CLOEXEC) as u64;
    how.resolve = libc::RESOLVE_NO_SYMLINKS;
    let fd = unsafe {
        libc::syscall(libc::SYS_openat2, libc::AT_FDCWD, path.as_ptr(), &how, std::mem::size_of_val(&how))
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(unsafe { std::fs::File::from_raw_fd(fd as i32) })
}

pub(super) fn create_child(parent: &std::fs::File, name: &std::ffi::OsStr, directory: bool) -> std::io::Result<std::fs::File> {
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::CString::new(name.as_bytes())?;
    let parent = parent.as_raw_fd();
    let flags = if directory {
        if unsafe { libc::mkdirat(parent, name.as_ptr(), 0o777) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        // A link may have replaced the directory since mkdirat.
        libc::O_PATH | libc::O_DIRECTORY
    } else {
        libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL
    };
    let fd = unsafe { libc::openat(parent, name.as_ptr(), flags | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o666 as libc::mode_t) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(unsafe { std::fs::File::from_raw_fd(fd) })
}

pub fn backup_id(file: &std::fs::File) -> std::io::Result<u128> {
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata()?;
    Ok((u128::from(meta.dev()) << 64) | u128::from(meta.ino()))
}

pub fn single_link(file: &std::fs::File) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    Ok(file.metadata()?.nlink() == 1)
}

// unlinkat cannot require the inode we checked. Keep new files until undo can recover a swapped entry.
pub const CAN_UNDO_CREATION: bool = false;

pub mod recovery;
mod replace;
pub use replace::{copy_carry, create_private, publish_download, replace_checked};

/// Independent of the selected project, portable settings and chat lifetime.
pub fn recovery_path() -> Option<PathBuf> {
    dirs::data_dir().filter(|p| p.is_absolute()).map(|p| p.join("magma/recovery"))
}

/// Inspect the store without creating it or opening any of its contents.
pub fn recovery_folder(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(dir) = open_parent(path) else { return false };
    let Ok(info) = dir.metadata() else { return false };
    if info.uid() != unsafe { libc::geteuid() } || info.mode() & 0o777 != 0o700 {
        return false;
    }
    let Ok(mut entries) = std::fs::read_dir(format!("/proc/self/fd/{}", dir.as_raw_fd())) else { return false };
    entries.any(|e| e.is_ok_and(|entry| entry.file_type().is_ok_and(|t| t.is_dir())))
}

pub fn remove_resolved(_: &Path, _: impl FnOnce(&std::fs::File) -> bool) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// Move within the update folder only if the destination is free.
pub fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    let result = unsafe {
        libc::renameat2(libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), libc::RENAME_NOREPLACE)
    };
    if result != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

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

/// After exec, /proc shows the system Python. Check both the entry point and the project.
pub fn python_server(pid: u32, dir: &Path) -> bool {
    let Some(exe) = exe_path(pid) else { return false };
    let Some(name) = exe.file_name().and_then(|n| n.to_str()) else { return false };
    if !name.strip_prefix("python").is_some_and(|v| v.bytes().all(|c| c.is_ascii_digit() || c == b'.')) {
        return false;
    }
    let Ok(dir) = dir.canonicalize() else { return false };
    let Ok(cwd) = std::fs::read_link(format!("/proc/{pid}/cwd")) else { return false };
    let Ok(line) = std::fs::read(format!("/proc/{pid}/cmdline")) else { return false };
    server_command(&line, &cwd, &dir)
}

fn server_command(line: &[u8], cwd: &Path, dir: &Path) -> bool {
    let mut args = line.split(|b| *b == 0).skip(1);
    while let Some(a) = args.next() {
        match a {
            b"-c" | b"-" | b"" => return false,
            b"-m" => return args.next() == Some(b"serve.server".as_slice()) && cwd == dir,
            b"-X" | b"-W" => {
                args.next();
            }
            a if a.starts_with(b"-") => {}
            a => {
                use std::os::unix::ffi::OsStrExt;
                return cwd.join(std::ffi::OsStr::from_bytes(a)) == dir.join("serve/server.py");
            }
        }
    }
    false
}

pub fn process_alive(pid: u32) -> bool {
    parent(pid).is_some()
}

/// What finds the libraries of a program besides its own folder.
pub const LIBRARY_PATH: &str = "LD_LIBRARY_PATH";

/// Where the system looks for a library: the folders of the variable and those of the loader, which has in a file where each
/// one is.
pub fn library_folders(library: &str) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::env::var_os(LIBRARY_PATH).map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    out.extend(folders_of(library, &std::fs::read("/etc/ld.so.cache").unwrap_or_default()));
    out
}

/// Among its texts, which end in a 0, there are the paths.
fn folders_of(library: &str, cache: &[u8]) -> Vec<PathBuf> {
    let paths = cache.split(|b| *b == 0).filter(|t| t.starts_with(b"/")).filter_map(|t| std::str::from_utf8(t).ok()).map(Path::new);
    paths.filter(|p| p.file_name().is_some_and(|n| n == library)).filter_map(|p| p.parent().map(Path::to_path_buf)).collect()
}

/// Before anything else in the program. An AppImage tells the program about itself with these variables; those that it starts
/// (Basalt, the browser, a file manager) would take them for their own. The same with the file it leaves open to know when the
/// program ends: Basalt would keep the AppImage mounted after Magma, also one already replaced by an update.
pub fn begin() {
    image();
    keep_token(std::env::var(TOKEN_VARIABLE).ok());
    for name in ["APPIMAGE", "APPDIR", "ARGV0", "OWD", TOKEN_VARIABLE] {
        std::env::remove_var(name);
    }
    let open: Vec<i32> = std::fs::read_dir("/proc/self/fd").into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).collect();
    for fd in open.into_iter().filter(|fd| *fd > 2) {
        unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    // (without this, the lists of processes call it "AppRun")
    unsafe { libc::prctl(libc::PR_SET_NAME, c"magma".as_ptr()) };
}

/// The AppImage this program runs from. Its own executable is in a folder that is only there while it runs. (A terminal opened
/// by another AppImage has the variables of that one.)
fn image() -> Option<PathBuf> {
    static IMAGE: OnceLock<Option<PathBuf>> = OnceLock::new();
    let look = || image_of(&std::env::current_exe().ok()?, std::env::var_os("APPIMAGE")?.into(), std::env::var_os("APPDIR")?.into());
    IMAGE.get_or_init(look).clone()
}

fn image_of(exe: &Path, image: PathBuf, dir: PathBuf) -> Option<PathBuf> {
    (image.is_file() && !dir.as_os_str().is_empty() && exe.starts_with(dir)).then_some(image)
}

/// The file of this program: the one that is started, updated and has the settings beside it.
pub fn program_file() -> Option<PathBuf> {
    image().or_else(|| std::env::current_exe().ok())
}

/// Can a new version take the place of this one? Only of an AppImage: one built or installed in another way is another file.
pub fn can_update() -> bool {
    cfg!(target_arch = "x86_64") && image().is_some()
}

/// How long a lease waits for writers to go before it refuses. A child that another thread of any program has just
/// forked keeps the file open until it runs its program: a moment, even with the processor busy.
const LEASE_WAIT: Duration = Duration::from_millis(500);

pub struct CheckedDownload {
    pub file: std::fs::File,
    path: PathBuf,
    original: std::fs::Metadata,
}

impl CheckedDownload {
    pub fn open(path: &Path) -> std::io::Result<Self> {
        let file = open_resolved(path, false)?;
        let original = file.metadata()?;
        if !original.is_file() || !single_link(&file)? {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        // A read lease refuses existing writers and delays new ones until
        // close or the kernel's lease break timeout.
        // Request the normally ignored SIGURG instead of the fatal default SIGIO
        // for this descriptor only. libc omits F_SETSIG on Linux x86-64.
        const F_SETSIG: libc::c_int = 10;
        let fd = file.as_raw_fd();
        if unsafe { libc::fcntl(fd, F_SETSIG, libc::SIGURG) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // A writer refuses it with EAGAIN: wait a moment for one that is going (see LEASE_WAIT).
        let until = Instant::now() + LEASE_WAIT;
        while unsafe { libc::fcntl(fd, libc::F_SETLEASE, libc::F_RDLCK) } < 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::EAGAIN) || Instant::now() >= until {
                return Err(error);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(Self { file, path: path.into(), original })
    }

    pub fn command(&self) -> std::io::Result<Command> {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let now = self.file.metadata()?;
        if now.ctime() != self.original.ctime() || now.ctime_nsec() != self.original.ctime_nsec()
            || !self.still_present()? {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        self.file.set_permissions(std::fs::Permissions::from_mode(0o755))?;
        // Keep the descriptor alive in the command. A writer can request a
        // lease break, so check again in the child immediately before exec.
        let file = self.file.try_clone()?;
        let mut cmd = Command::new(format!("/proc/self/fd/{}", file.as_raw_fd()));
        unsafe {
            cmd.pre_exec(move || {
                if libc::fcntl(file.as_raw_fd(), libc::F_GETLEASE) != libc::F_RDLCK {
                    return Err(std::io::Error::from_raw_os_error(libc::EBUSY));
                }
                Ok(())
            });
        }
        Ok(cmd)
    }

    pub fn still_present(&self) -> std::io::Result<bool> {
        use std::os::unix::fs::MetadataExt;
        if unsafe { libc::fcntl(self.file.as_raw_fd(), libc::F_GETLEASE) } != libc::F_RDLCK {
            return Ok(false);
        }
        let now = self.path.symlink_metadata()?;
        Ok(now.dev() == self.original.dev() && now.ino() == self.original.ino()
            && now.nlink() == 1 && now.len() == self.original.len() && now.modified()? == self.original.modified()?)
    }
}

fn make_runnable(file: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755))
}

/// Name of this Linux, and version of its C library.
pub fn linux() -> Option<(String, (u32, u32))> {
    let text = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let name = text.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).map_or("Linux", |n| n.trim_matches('"')).to_string();
    let version = unsafe { std::ffi::CStr::from_ptr(libc::gnu_get_libc_version()) }.to_string_lossy();
    let mut numbers = version.split('.').map(|n| n.parse().ok());
    Some((name, (numbers.next()??, numbers.next()??)))
}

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

pub struct StopTarget(OwnedFd);

impl StopTarget {
    pub fn open(pid: u32) -> Option<Self> {
        // Never fall back to a numeric PID on kernels without pidfds.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0u32) };
        (fd >= 0).then(|| Self(unsafe { OwnedFd::from_raw_fd(fd as i32) }))
    }

    pub fn alive(&self) -> bool {
        let mut fd = libc::pollfd { fd: self.0.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        unsafe { libc::poll(&mut fd, 1, 0) == 0 }
    }

    pub fn kill(&self) -> bool {
        unsafe {
            libc::syscall(libc::SYS_pidfd_send_signal, self.0.as_raw_fd(), libc::SIGKILL,
                std::ptr::null::<libc::siginfo_t>(), 0u32) == 0
        }
    }
}

/// PID listening on the port: socket inode from /proc/net/tcp{,6}, then a search in /proc/*/fd.
pub fn listener_pid(port: u16) -> Option<u32> {
    find_listener(port, None)
}

pub fn local_listener(port: u16, address: std::net::Ipv4Addr) -> Option<u32> {
    find_listener(port, Some(address))
}

fn find_listener(port: u16, address: Option<std::net::Ipv4Addr>) -> Option<u32> {
    let texts: Vec<String> = ["/proc/net/tcp", "/proc/net/tcp6"].iter().filter_map(|f| std::fs::read_to_string(f).ok()).collect();
    let inodes = listening_inodes(&texts, port, address)?;
    if inodes.is_empty() {
        return None;
    }
    socket_owner(&inodes, address.is_some())
}

/// Sockets listening on `port` in the texts of /proc/net/tcp and tcp6. With `address`, only one IPv4 socket bound to it
/// or to all interfaces may listen there: anything else gives `None`. The kernel writes those files in pieces while the
/// table changes, so one read can show a socket twice: it is still one.
fn listening_inodes(texts: &[String], port: u16, address: Option<std::net::Ipv4Addr>) -> Option<Vec<String>> {
    let mut inodes = vec![];
    for text in texts {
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
                let inode = format!("socket:[{}]", cols[9]);
                if inodes.contains(&inode) {
                    continue;
                }
                if let Some(addr) = address {
                    // Require one IPv4 socket bound to this address or all interfaces.
                    let (ip, _) = cols[1].split_once(':')?;
                    if !inodes.is_empty() || ip.len() != 8 {
                        return None;
                    }
                    let bound = u32::from_str_radix(ip, 16).ok()?;
                    if bound != 0 && bound.to_ne_bytes() != addr.octets() {
                        return None;
                    }
                }
                inodes.push(inode);
            }
        }
    }
    Some(inodes)
}

fn socket_owner(inodes: &[String], unique: bool) -> Option<u32> {
    let mut owner = None;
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
                    if !unique {
                        return Some(pid);
                    }
                    if owner.is_some_and(|other| other != pid) {
                        return None;
                    }
                    owner = Some(pid);
                    break;
                }
            }
        }
    }
    owner
}

/// A parallel test can fork while a fixture owns a socket, a lock, a lease or a file open for writing. Until exec, the
/// child is a second owner and must cause the same refusal as any other process, so a test that checks one of them right
/// after closing it runs alone in a process of its own.
#[cfg(test)]
pub fn run_socket_test_in_child() -> bool {
    const MARKER: &str = "MAGMA_ISOLATED_SOCKET_TEST";
    let thread = std::thread::current();
    let name = thread.name().expect("named test thread");
    if std::env::var(MARKER).as_deref() == Ok(name) {
        return false;
    }
    let output = Command::new(exe_path(std::process::id()).unwrap())
        .args(["--exact", name])
        .env(MARKER, name)
        .output().unwrap();
    let log = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success() && log.contains("1 passed"), "{log}{}", String::from_utf8_lossy(&output.stderr));
    true
}

pub fn connection_peer(server: std::net::SocketAddrV4, client: std::net::SocketAddrV4) -> Option<super::Peer> {
    let endpoint = |addr: std::net::SocketAddrV4| {
        format!("{:08X}:{:04X}", u32::from_ne_bytes(addr.ip().octets()), addr.port())
    };
    let table = std::fs::read_to_string("/proc/net/tcp").ok()?;
    // The TCP snapshot may precede publication of the accepted socket.
    let Some(inode) = established_inode(&table, &endpoint(server), &endpoint(client))? else {
        return Some(super::Peer::AwaitingAccept);
    };
    socket_owner(&[format!("socket:[{inode}]")], true).map(super::Peer::Process)
}

/// Inode of the server side of the established connection `local` ← `remote` in a text of /proc/net/tcp: `Some(None)`
/// while it is not listed or not accepted yet (inode 0), `None` when the text cannot tell which socket it is.
/// The kernel writes that file in pieces while the table changes, so one read can show the connection twice, also once
/// before accept and once after. One connection is one socket: only two different inodes are a doubt.
fn established_inode<'a>(table: &'a str, local: &str, remote: &str) -> Option<Option<&'a str>> {
    let matches = table.lines().skip(1).filter_map(|line| {
        let mut fields = line.split_whitespace().skip(1);
        if fields.next()? != local || fields.next()? != remote || fields.next()? != "01" {
            return None;
        }
        fields.nth(5) // inode of the established server socket
    });
    let mut found = None;
    for inode in matches.filter(|i| *i != "0") {
        match found {
            Some(seen) if seen != inode => return None,
            _ => found = Some(inode),
        }
    }
    Some(found)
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
    font_bytes(path, None)
}

/// Even a private mapping can raise SIGBUS if the file is truncated. Keep one snapshot
/// per variant for the life of the app, reused when another script is loaded.
fn font_bytes(path: &Path, row: Option<(f32, f32)>) -> Option<&'static [u8]> {
    type Key = (PathBuf, Option<(u32, u32)>);
    static CACHE: OnceLock<Mutex<HashMap<Key, &'static [u8]>>> = OnceLock::new();
    let key = (path.to_owned(), row.map(|(a, b)| (a.to_bits(), b.to_bits())));
    let mut fonts = CACHE.get_or_init(Default::default).lock().ok()?;
    if let Some(bytes) = fonts.get(&key) {
        return Some(*bytes);
    }
    let mut file = std::fs::File::open(path).ok()?;
    let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
    if len == 0 || len > 64 * 1024 * 1024 {
        return None;
    }
    let mut bytes = vec![0; len];
    file.read_exact(&mut bytes).ok()?;
    if let Some(row) = row {
        set_row(&mut bytes, row);
    }
    let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
    fonts.insert(key, bytes);
    Some(bytes)
}

/// A font with rows of another height: what they have over and under the line, for letters of size 1. egui takes it from the
/// font, and it is the only way to change it.
pub fn map_font(path: &Path, row: (f32, f32)) -> Option<&'static [u8]> {
    font_bytes(path, Some(row))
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

/// Can a window wait for the screen each time it is drawn (vsync)? On Wayland the turn of one that is not seen (minimized, behind
/// another) may never come, and Magma would stop there: without answering, and without closing. `ui::pace` sets the pace instead.
pub fn waits_for_screen() -> bool {
    // (the same that winit looks at to choose Wayland)
    !["WAYLAND_DISPLAY", "WAYLAND_SOCKET"].iter().any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()))
}

pub use wayland::{clipboard_files, clipboard_has_files, clipboard_has_image, clipboard_image};

/// Can files be dropped on a window? With X11, winit does it.
pub fn takes_drops() -> bool {
    waits_for_screen() || wayland::ready()
}

pub fn open_camera() -> Option<PathBuf> {
    None
}

/// Puts a text on the clipboard without any window: only one that is being used can do it on Wayland, and this is for the
/// menu of the tray. The clipboard of Plasma does it. (In a window, see `ui::copy`)
pub fn copy_text(text: &str) {
    let text = text.to_string();
    let copy = move || -> zbus::Result<()> {
        let bus = zbus::blocking::Connection::session()?;
        bus.call_method(Some("org.kde.klipper"), "/klipper", Some("org.kde.klipper.klipper"), "setClipboardContents", &(text,))?;
        Ok(())
    };
    let _ = std::thread::Builder::new().name("copy".into()).spawn(copy);
}

pub fn open(target: &str) -> bool {
    let mut cmd = Command::new("xdg-open");
    if let Some(token) = kept_token() {
        cmd.env(TOKEN_VARIABLE, token); // chosen in the menu of the tray: it opens in front
    }
    cmd.arg(target).spawn().is_ok()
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

/// Asks the other instance to show its window (see `when_asked_to_show`). It goes with the token that the menu of the desktop
/// gave to this one. (Not if this one was only going to the tray: the session can open again what it had, besides this)
pub fn show_other_instance() -> bool {
    if std::env::args().any(|a| a == super::TO_TRAY) {
        return false;
    }
    let Ok(mut other) = UnixStream::connect(runtime_file("magma.sock")) else { return false };
    let _ = other.write_all(kept_token().unwrap_or_default().as_bytes());
    true
}

/// `show` is called, in another thread, each time that another instance asks for this window.
pub fn when_asked_to_show(show: impl Fn() + Send + 'static) {
    let Some(asked) = ASKED.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    std::thread::spawn(move || {
        for other in asked.incoming().map_while(Result::ok) {
            keep_token(token_from(other));
            ask_to_show();
            show();
        }
    });
}

fn token_from(other: UnixStream) -> Option<String> {
    let mut token = String::new();
    other.set_read_timeout(Some(Duration::from_secs(1))).ok()?;
    other.take(1024).read_to_string(&mut token).ok()?;
    Some(token).filter(|t| !t.is_empty())
}

/// How a program gives to another one the right to put a window in front: the desktop only lets that be done by what the user
/// has just used (xdg-activation).
const TOKEN_VARIABLE: &str = "XDG_ACTIVATION_TOKEN";
const TOKEN_LASTS: Duration = Duration::from_secs(10);

/// The last token, for the next window that has to come to the front.
static TOKEN: Mutex<Option<(String, Instant)>> = Mutex::new(None);

pub fn keep_token(token: Option<String>) {
    if let Some(token) = token.filter(|t| !t.is_empty()) {
        *TOKEN.lock().unwrap_or_else(|e| e.into_inner()) = Some((token, Instant::now()));
    }
}

fn kept_token() -> Option<String> {
    let kept = TOKEN.lock().unwrap_or_else(|e| e.into_inner()).take();
    kept.filter(|(_, at)| at.elapsed() < TOKEN_LASTS).map(|t| t.0)
}

pub fn has_token() -> bool {
    TOKEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|t| t.1.elapsed() < TOKEN_LASTS)
}

/// A window on its way to the front.
struct Raising {
    chat: bool,
    /// Times it has to be drawn before: what it had is of when it was hidden.
    drawings: u8,
    since: Instant,
}

static RAISING: Mutex<Option<Raising>> = Mutex::new(None);

/// Puts the main window or the one of the chat in front. `go_on_raising` ends it.
pub fn raise(chat: bool) {
    if !has_token() {
        wayland::ask_for_token();
    }
    *RAISING.lock().unwrap_or_else(|e| e.into_inner()) = Some(Raising { chat, drawings: 2, since: Instant::now() });
}

/// In each drawing of the main window. True: it needs another one.
pub fn go_on_raising() -> bool {
    let mut raising = RAISING.lock().unwrap_or_else(|e| e.into_inner());
    let Some(r) = raising.as_mut() else { return false };
    if r.drawings > 0 {
        r.drawings -= 1;
        return true;
    }
    let token = kept_token();
    if token.is_none() && r.since.elapsed() < Duration::from_millis(300) {
        return true;
    }
    wayland::raise(r.chat, token.unwrap_or_default());
    *raising = None;
    false
}

static TRAY: AtomicBool = AtomicBool::new(false);
static IN_TRAY: AtomicBool = AtomicBool::new(false);
static SHOW: AtomicBool = AtomicBool::new(false);

/// There is an icon in the tray, or there is none any more.
pub fn set_tray(there: bool) {
    TRAY.store(there, Ordering::SeqCst);
}

/// Can the window go to the tray?
pub fn has_tray() -> bool {
    TRAY.load(Ordering::SeqCst)
}

pub fn in_tray() -> bool {
    IN_TRAY.load(Ordering::SeqCst)
}

/// From the tray or from another instance, for the next drawing of the window.
pub fn ask_to_show() {
    SHOW.store(true, Ordering::SeqCst);
}

pub fn asked_to_show(_window: isize) -> bool {
    SHOW.swap(false, Ordering::SeqCst)
}

/// Leaves only the tray icon. Wayland has no hidden windows: it is also minimized (the caller does it, through egui), and goes
/// on being drawn as any minimized one.
pub fn hide_window(_window: isize) {
    IN_TRAY.store(true, Ordering::SeqCst);
    *RAISING.lock().unwrap_or_else(|e| e.into_inner()) = None;
    wayland::out_of_taskbar(true);
}

pub fn show_window(_window: isize) {
    if IN_TRAY.swap(false, Ordering::SeqCst) {
        wayland::out_of_taskbar(false);
    }
    raise(false);
}

pub fn free_memory() {}

/// Can it be made here? Without a tray, opening Magma with the session would leave its window in the way.
pub fn offers(place: super::Shortcut) -> bool {
    shortcut_file(place).is_some() && (place != super::Shortcut::SignIn || has_tray() || has_shortcut(place))
}

fn shortcut_file(place: super::Shortcut) -> Option<PathBuf> {
    let dir = match place {
        super::Shortcut::Desktop => dirs::desktop_dir()?,
        super::Shortcut::StartMenu => dirs::data_dir()?.join("applications"),
        super::Shortcut::SignIn => dirs::config_dir()?.join("autostart"),
    };
    Some(dir.join("magma.desktop"))
}

pub fn has_shortcut(place: super::Shortcut) -> bool {
    // (the settings of the desktop do not delete the ones of the session: they say there that it is not used)
    shortcut_file(place).and_then(|f| std::fs::read_to_string(f).ok()).is_some_and(|text| !text.lines().any(|l| l.trim() == "Hidden=true"))
}

/// Makes it, or takes it away.
pub fn set_shortcut(place: super::Shortcut, on: bool) -> Result<(), String> {
    let file = shortcut_file(place).ok_or("there is no such folder")?;
    let failed = |e: std::io::Error| e.to_string();
    if !on {
        return match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(failed(e)),
            _ => Ok(()),
        };
    }
    let exe = program_file().ok_or("the program does not know where it is")?;
    let icon = dirs::data_dir().ok_or("there is no such folder")?.join("icons/hicolor/256x256/apps/magma.png");
    for dir in [file.parent(), icon.parent()].into_iter().flatten() {
        std::fs::create_dir_all(dir).map_err(failed)?;
    }
    std::fs::write(&icon, crate::ui::ICON_256).map_err(failed)?;
    std::fs::write(&file, entry(&exe, &icon, place)).map_err(failed)?;
    // (on the desktop, only one that can be run is opened; systemd complains of those of the session)
    if place == super::Shortcut::Desktop { make_runnable(&file).map_err(failed) } else { Ok(()) }
}

/// The text of a .desktop file. Its window is known by `StartupWMClass` (see `ui::run`).
fn entry(exe: &Path, icon: &Path, place: super::Shortcut) -> String {
    // a path between quotes: first what the quotes need and then what every text of the file does
    let exe = exe.to_string_lossy().replace('%', "%%");
    let quoted: String = exe.chars().flat_map(|c| if "\"`$\\".contains(c) { vec!['\\', c] } else { vec![c] }).collect();
    let (quoted, icon) = (quoted.replace('\\', "\\\\"), icon.to_string_lossy().replace('\\', "\\\\"));
    // (only Plasma has where to leave it)
    let (arguments, only) = if place == super::Shortcut::SignIn { (format!(" {}", super::TO_TRAY), "OnlyShowIn=KDE;\n") } else { Default::default() };
    format!(
        "[Desktop Entry]\nType=Application\nName=Magma\nComment=Local models with Basalt\nComment[es]=Modelos en local con Basalt\n\
         Exec=\"{quoted}\"{arguments}\nIcon={icon}\nTerminal=false\nCategories=Utility;\nStartupWMClass=magma\n{only}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows as the kernel writes them (W/run01): 127.0.0.1:36363 listening and its connection from 127.0.0.1:33606.
    const HEADER: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode";
    fn row(local: &str, remote: &str, state: &str, inode: &str) -> String {
        format!("   1: {local} {remote} {state} 00000000:00000000 00:00000000 00000000  1000        0 {inode} 1 0000000000000000 20 0 0 10 -1")
    }
    fn table(rows: &[String]) -> String {
        std::iter::once(HEADER.to_string()).chain(rows.iter().cloned()).collect::<Vec<_>>().join("\n")
    }

    /// The kernel writes /proc/net/tcp in pieces while the table changes: one read can show a socket twice,
    /// or before accept (inode 0) and after it. Either way it is one socket.
    #[test]
    fn a_connection_listed_twice_in_one_read_is_one_socket() {
        let (server, client) = ("0100007F:8E0D", "0100007F:8346");
        let established = |inode| row(server, client, "01", inode);
        let found = |rows: &[String]| established_inode(&table(rows), server, client).map(|i| i.map(str::to_owned));
        assert_eq!(found(&[]), Some(None));
        assert_eq!(found(&[established("0")]), Some(None));
        assert_eq!(found(&[established("616477")]), Some(Some("616477".into())));
        assert_eq!(found(&[established("616477"), established("616477")]), Some(Some("616477".into())));
        assert_eq!(found(&[established("0"), established("616477")]), Some(Some("616477".into())));
        assert_eq!(found(&[established("616477"), established("0")]), Some(Some("616477".into())));
        assert_eq!(found(&[established("0"), established("0")]), Some(None));
        // other states and the client side are other sockets
        assert_eq!(found(&[row(server, client, "06", "0"), row(client, server, "01", "616478"), established("616477")]),
            Some(Some("616477".into())));
        // two sockets cannot share one connection: nothing to trust
        assert_eq!(found(&[established("616477"), established("616999")]), None);
    }

    #[test]
    fn a_listener_listed_twice_in_one_read_is_one_socket() {
        let localhost = std::net::Ipv4Addr::LOCALHOST;
        let listening = |address: &str, inode| row(&format!("{address}:8E0D"), "00000000:0000", "0A", inode);
        let found = |rows: &[String], address| listening_inodes(&[table(rows)], 0x8E0D, address);
        assert_eq!(found(&[listening("0100007F", "616400")], Some(localhost)), Some(vec!["socket:[616400]".into()]));
        assert_eq!(found(&[listening("0100007F", "616400"), listening("0100007F", "616400")], Some(localhost)),
            Some(vec!["socket:[616400]".into()]));
        assert_eq!(found(&[listening("0100007F", "616400"), listening("00000000", "616401")], Some(localhost)), None);
        assert_eq!(found(&[listening("0200007F", "616400")], Some(localhost)), None);
        assert_eq!(found(&[listening("0100007F", "616400"), listening("0100007F", "616400")], None),
            Some(vec!["socket:[616400]".into()]));
        assert_eq!(found(&[listening("0100007F", "616400"), listening("00000000", "616401")], None).map(|v| v.len()), Some(2));
    }

    fn write_held_for(path: &Path, held: Duration) -> std::thread::JoinHandle<()> {
        let writer = std::fs::File::options().write(true).open(path).unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(held);
            drop(writer);
        })
    }

    /// A writer that goes soon (W02, W08: a child between fork and exec) does not make the lease fail.
    #[test]
    fn the_lease_waits_for_a_writer_that_closes_soon() {
        let path = std::env::temp_dir().join(super::super::staging_name());
        std::fs::write(&path, b"verified").unwrap();
        let writer = write_held_for(&path, Duration::from_millis(50));
        let checked = CheckedDownload::open(&path);
        writer.join().unwrap();
        assert!(checked.is_ok(), "{:?}", checked.err());
        drop(checked);
        std::fs::remove_file(path).unwrap();
    }

    /// One that stays is refused as before, only later.
    #[test]
    fn the_lease_still_refuses_a_writer_that_stays() {
        let path = std::env::temp_dir().join(super::super::staging_name());
        std::fs::write(&path, b"verified").unwrap();
        let writer = write_held_for(&path, LEASE_WAIT + Duration::from_millis(500));
        let start = Instant::now();
        let checked = CheckedDownload::open(&path);
        let waited = start.elapsed();
        writer.join().unwrap();
        assert_eq!(checked.err().map(|e| e.kind()), Some(std::io::ErrorKind::WouldBlock));
        assert!(waited >= LEASE_WAIT && waited < LEASE_WAIT + Duration::from_millis(400), "{waited:?}");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn update_probe_blocks_writes_after_verification() {
        if run_socket_test_in_child() { return; }
        use std::fs::{self, File};
        use std::os::unix::fs::OpenOptionsExt;
        let path = std::env::temp_dir().join(super::super::staging_name());
        File::create_new(&path).unwrap().write_all(b"verified").unwrap();
        let writer = || File::options().write(true).custom_flags(libc::O_NONBLOCK).open(&path);
        let probe = CheckedDownload::open(&path).unwrap();
        let hash = crate::download::sha256_open(&probe.file).unwrap();
        let mut cmd = probe.command().unwrap();
        assert_eq!(writer().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
        assert!(!probe.still_present().unwrap());
        assert_eq!(fs::read(cmd.get_program()).unwrap(), b"verified");
        assert_eq!(crate::download::sha256_file(&path).unwrap(), hash);
        assert_eq!(cmd.spawn().unwrap_err().raw_os_error(), Some(libc::EBUSY));
        drop(cmd);
        drop(probe);
        let held = writer().unwrap();
        assert!(CheckedDownload::open(&path).is_err());
        drop(held);
        assert!(CheckedDownload::open(&path).is_ok());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn font_survives_file_changes() {
        use std::fs;
        if std::env::var_os("MAGMA_FONT_TEST").is_some() {
            let fonts = eframe::egui::FontDefinitions::default();
            let original = fonts.font_data.values().max_by_key(|f| f.font.len()).unwrap().font.as_ref();
            let path = Path::new("font.ttf");
            let mut file = fs::File::create_new(path).unwrap();
            assert!(map_file(path).is_none());
            file.set_len(64 * 1024 * 1024 + 1).unwrap();
            assert!(map_file(path).is_none());
            file.set_len(0).unwrap();
            file.write_all(original).unwrap();
            let plain = map_file(path).unwrap();
            let row = (1.079, 0.251);
            let adjusted = map_font(path, row).unwrap();
            let mut expected = original.to_vec();
            set_row(&mut expected, row).unwrap();
            assert!(fs::read(path).unwrap() == original);
            fs::File::create_new("other").unwrap();
            fs::rename("other", path).unwrap();
            assert!(adjusted == expected);
            assert!(plain == original);
            file.set_len(0).unwrap();
            assert!(adjusted == expected);
            assert!(plain == original);
            assert!(std::ptr::eq(map_file(path).unwrap(), plain));
            assert!(std::ptr::eq(map_font(path, row).unwrap(), adjusted));
            return;
        }

        // A truncated file mapping can kill the reader with SIGBUS. Keep it out of the test runner.
        let dir = std::env::temp_dir().join(format!("magma-font-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let status = Command::new(program_file().unwrap())
            .args(["--exact", "platform::linux::tests::font_survives_file_changes"])
            .env("MAGMA_FONT_TEST", "1")
            .current_dir(&dir)
            .status().unwrap();
        fs::remove_file(dir.join("font.ttf")).unwrap();
        fs::remove_dir(dir).unwrap();
        assert!(status.success(), "{status}");
    }

    #[test]
    fn the_code_of_python() {
        let of = |line: &str, cwd: &str| server_command(line.replace(' ', "\0").as_bytes(), Path::new(cwd), Path::new("/b"));
        assert!(of("python3 /b/serve/server.py --port 8080", "/tmp"));
        assert!(of("python3 -u -X utf8 -W ignore serve/server.py", "/b"));
        assert!(of("/b/.venv/bin/python -m serve.server --engine-bin /b/bin/basalt", "/b"));
        assert!(!of("python3 -m serve.server", "/other"));
        for line in ["python3 -m serve.other", "python3 -c x /b/serve/server.py", "python3", "python3 -m", "python3 /b/other.py"] {
            assert!(!of(line, "/b"));
        }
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
    fn where_the_libraries_are() {
        let cache = b"glibc-ld.so.cache1.1\0\x05\0libcublas.so.13\0/opt/cuda/lib/libcublas.so.13\0/usr/lib/libcublas.so.12\0/usr/lib/libm.so.6\0";
        assert_eq!(folders_of("libcublas.so.13", cache), [PathBuf::from("/opt/cuda/lib")]);
        assert!(folders_of("libcublas.so.13", b"").is_empty());
    }

    #[test]
    fn the_image_it_runs_from() {
        let file = std::env::temp_dir().join(format!("magma-image-{}", std::process::id()));
        std::fs::write(&file, "").unwrap();
        let of = |exe: &str, dir: &str| image_of(Path::new(exe), file.clone(), dir.into());
        assert_eq!(of("/tmp/.mount_MagAb/usr/bin/magma", "/tmp/.mount_MagAb"), Some(file.clone()));
        assert_eq!(of("/usr/bin/magma", "/tmp/.mount_OtherAb"), None, "the variables of another one");
        assert_eq!(of("/usr/bin/magma", ""), None);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(of("/tmp/.mount_MagAb/usr/bin/magma", "/tmp/.mount_MagAb"), None);
    }

    #[test]
    fn the_text_of_a_shortcut() {
        let of = |place| entry(Path::new("/home/a b/100% $x/Magma.AppImage"), Path::new("/i/magma.png"), place);
        let signing_in = of(super::super::Shortcut::SignIn);
        assert!(signing_in.contains("Magma.AppImage\" --tray\n") && signing_in.ends_with("\nOnlyShowIn=KDE;\n"), "{signing_in}");
        let text = of(super::super::Shortcut::StartMenu);
        assert!(!text.contains("--tray") && !text.contains("OnlyShowIn"));
        assert!(text.contains("\nExec=\"/home/a b/100%% \\\\$x/Magma.AppImage\"\n") && text.contains("\nIcon=/i/magma.png\n"), "{text}");
        assert!(linux().is_some_and(|(name, libc)| !name.is_empty() && libc >= (2, 17)));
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

    /// What the second instance gives to the first one, also if it has nothing or is an older one that says nothing.
    #[test]
    fn a_token_from_another_instance() {
        let give = |text: &[u8]| {
            let (mut one, other) = UnixStream::pair().unwrap();
            one.write_all(text).unwrap();
            drop(one);
            token_from(other)
        };
        assert_eq!(give(b"kwin-1234"), Some("kwin-1234".into()));
        assert_eq!((give(b""), give(b"\xff")), (None, None));
        assert_eq!(give(&[b'a'; 5000]).map(|t| t.len()), Some(1024));
        // each one is used once
        keep_token(Some("a".into()));
        keep_token(Some(String::new()));
        assert!(has_token());
        assert_eq!((kept_token(), kept_token()), (Some("a".into()), None));
    }

    #[test]
    fn only_one_instance() {
        if run_socket_test_in_child() { return; }
        let file = std::env::temp_dir().join(format!("magma-lock-{}", std::process::id()));
        let first = lock(&file).unwrap();
        assert!(first.0.is_some() && lock(&file).is_none());
        drop(first);
        assert!(lock(&file).is_some());
        let _ = std::fs::remove_file(file);
    }
}
