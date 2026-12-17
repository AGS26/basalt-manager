//! HTTPS downloads: resumable (`<file>.part` + Range), with retries, progress, cancellation and SHA-256 verification.
//! A file only gets its final name once its hash matches.

use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::net::{SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Connections in a row that bring nothing before giving up: the count starts again whenever one makes progress.
const ATTEMPTS: u32 = 5;

/// What `fetch` is doing, with the bytes it has gone through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// Reading again what is already on the disk, to verify it (about a second per GB): how much of it, and all of it.
    Checking(u64, u64),
    /// Waiting for the server to answer, or to try again.
    Connecting(u64),
    Downloading(u64),
}

#[derive(Debug, PartialEq)]
pub enum Error {
    Cancelled,
    Failed(String),
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Failed(e.to_string())
    }
}

/// What to download and how to check it.
pub struct Job<'a> {
    pub url: &'a str,
    pub dest: &'a Path,
    pub size: u64,
    /// Lowercase hex.
    pub sha256: &'a str,
}

/// HTTP agent for the Internet (api.rs has its own for the local server). On Linux ureq uses rustls by itself.
pub fn agent() -> Result<ureq::Agent, String> {
    let b = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(30))
        .resolver(addresses)
        .user_agent(concat!("magma/", env!("CARGO_PKG_VERSION")));
    #[cfg(windows)]
    let b = b.tls_connector(std::sync::Arc::new(
        native_tls::TlsConnector::new().map_err(|e| e.to_string())?,
    ));
    Ok(b.build())
}

/// IPv4 first: the time to connect is shared out among all the addresses, and where IPv6 is announced but does not work,
/// the ones of a big site (eight at Hugging Face) used it all up.
fn addresses(host: &str) -> std::io::Result<Vec<SocketAddr>> {
    let mut all: Vec<SocketAddr> = host.to_socket_addrs()?.collect();
    all.sort_by_key(SocketAddr::is_ipv6);
    Ok(all)
}

/// Where an unfinished download is kept. The name has part of the hash: if the file changes on the server, the old piece
/// is not continued with bytes of the new one.
pub fn part_path(dest: &Path, sha256: &str) -> PathBuf {
    let mut s = dest.as_os_str().to_os_string();
    s.push(format!(".{}.part", sha256.get(..8).unwrap_or("")));
    PathBuf::from(s)
}

/// One lock per destination, independent of the release hash. Keep it through publication
/// and any immediate use of the downloaded file.
#[derive(Debug)]
pub struct Guard {
    _file: File,
    #[cfg(target_os = "linux")]
    created: Option<PathBuf>,
}

#[cfg(target_os = "linux")]
impl Drop for Guard {
    fn drop(&mut self) {
        if let Some(path) = &self.created {
            if same_file(&self._file, path) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn same_file(file: &File, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    matches!((file.metadata(), path.symlink_metadata()), (Ok(a), Ok(b)) if a.dev() == b.dev() && a.ino() == b.ino())
}

pub fn lock(dest: &Path) -> Result<Guard, String> {
    let mut name = dest.as_os_str().to_os_string();
    name.push(".magma-lock");
    let path = PathBuf::from(name);
    let busy = || "download destination busy".to_string();
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE;
        let file = options.share_mode(0).custom_flags(FILE_FLAG_DELETE_ON_CLOSE).open(path)
            .map_err(|e| if e.kind() == std::io::ErrorKind::AlreadyExists { busy() } else { e.to_string() })?;
        Ok(Guard { _file: file })
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // A crash can leave the name behind. Reuse the kernel lock without deleting a pre-existing file.
        let (file, created) = match options.open(&path) {
            Ok(file) => (file, true),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let file = OpenOptions::new().write(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                    .open(&path).map_err(|e| e.to_string())?;
                (file, false)
            }
            Err(e) => return Err(e.to_string()),
        };
        file.try_lock().map_err(|_| busy())?;
        // The previous owner may have unlinked the name between open and try_lock.
        if !same_file(&file, &path) {
            return Err(busy());
        }
        Ok(Guard { _file: file, created: created.then_some(path) })
    }
}

pub fn is_part(name: &str, dest: &str) -> bool {
    name.strip_prefix(dest).and_then(|s| s.strip_prefix('.')).and_then(|s| s.strip_suffix(".part"))
        .is_some_and(|s| s.len() == 8 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Deletes the pieces of other versions of the same file.
fn remove_old_parts(dest: &Path, current: &Path) {
    let (Some(dir), Some(name)) = (dest.parent(), dest.file_name()) else { return };
    let Some(name) = name.to_str() else { return };
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.file_name().to_str().is_some_and(|n| is_part(n, name)) && e.path() != current {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn hex(h: Sha256) -> String {
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Feeds a file to the hasher and returns its length.
fn hash_into(mut f: &File, h: &mut Sha256, cancel: &AtomicBool, progress: &dyn Fn(Step)) -> Result<u64, Error> {
    let size = f.metadata()?.len();
    let mut buf = vec![0u8; 1 << 20];
    let mut total = 0;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(Error::Cancelled);
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(total);
        }
        h.update(&buf[..n]);
        total += n as u64;
        progress(Step::Checking(total, size));
    }
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    sha256_open(&file)
}

pub fn sha256_open(file: &File) -> Result<String, String> {
    let mut h = Sha256::new();
    match hash_into(file, &mut h, &AtomicBool::new(false), &|_| {}) {
        Ok(_) => Ok(hex(h)),
        Err(Error::Failed(e)) => Err(e),
        Err(Error::Cancelled) => Err("cancelled".into()),
    }
}

/// Downloads `job`. If `dest` is already there with the right hash, nothing is downloaded. Cancelling or losing the
/// connection keeps the `.part` file, so the next call goes on from there. Keep the guard
/// while using the result if another download must not replace it.
pub fn fetch(job: &Job, cancel: &AtomicBool, progress: &dyn Fn(Step)) -> Result<Guard, Error> {
    if cancel.load(Ordering::SeqCst) {
        return Err(Error::Cancelled);
    }
    let guard = lock(job.dest).map_err(Error::Failed)?;
    if job.dest.try_exists()? && reuse(job, cancel, progress)? {
        return Ok(guard);
    }
    let agent = agent().map_err(Error::Failed)?;
    let part = part_path(job.dest, job.sha256);
    remove_old_parts(job.dest, &part);
    let mut done = 0;
    match part.symlink_metadata() {
        Ok(m) if !m.is_file() => return Err(Error::Failed("invalid download file".into())),
        Ok(m) if m.len() > job.size => {
            std::fs::remove_file(&part)?;
        }
        Ok(m) => done = m.len(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let mut failed = 0;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(Error::Cancelled);
        }
        let before = done;
        progress(Step::Connecting(before));
        match transfer(&agent, job, &part, &mut done, cancel, progress) {
            Ok(()) => {
                if crate::platform::publish_download(&part, job.dest, |file| {
                    use crate::platform::Publication;
                    matches_download(file, job, cancel, progress).map(|valid| {
                        if valid { Publication::Replace } else { Publication::Discard }
                    })
                })? {
                    return Ok(guard);
                }
                return Err(Error::Failed("SHA-256 mismatch".into()));
            }
            Err(Attempt::Stop(e)) => return Err(e),
            Err(Attempt::Retry(e)) => {
                failed = if done > before { 1 } else { failed + 1 };
                if failed >= ATTEMPTS {
                    return Err(Error::Failed(e));
                }
                progress(Step::Connecting(done));
            }
        }
        // 1, 2, 4, 8 s, in short steps so that cancelling answers at once
        for _ in 0..(10u32 << (failed - 1)) {
            if cancel.load(Ordering::SeqCst) {
                return Err(Error::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// A stale download can be replaced. If the file changes during verification,
/// stop instead of trusting or overwriting the new occupant of the path.
fn reuse(job: &Job, cancel: &AtomicBool, progress: &dyn Fn(Step)) -> Result<bool, Error> {
    let before = job.dest.symlink_metadata()?;
    if !before.is_file() || before.len() != job.size {
        return Ok(false);
    }
    let cached = crate::platform::CheckedDownload::open(job.dest)?;
    let valid = matches_download(&cached.file, job, cancel, progress)?;
    if !cached.still_present()? {
        return Err(Error::Failed("invalid download file".into()));
    }
    if !valid {
        return Ok(false);
    }
    progress(Step::Downloading(job.size));
    if cancel.load(Ordering::SeqCst) {
        return Err(Error::Cancelled);
    }
    if !cached.still_present()? {
        return Err(Error::Failed("invalid download file".into()));
    }
    Ok(true)
}

pub fn matches_download(file: &File, job: &Job, cancel: &AtomicBool, progress: &dyn Fn(Step)) -> Result<bool, Error> {
    let mut h = Sha256::new();
    let size = hash_into(file, &mut h, cancel, progress)?;
    Ok(size == job.size && hex(h) == job.sha256)
}

enum Attempt {
    /// Network trouble: try again from where it stopped.
    Retry(String),
    Stop(Error),
}

impl From<Error> for Attempt {
    fn from(e: Error) -> Self {
        Attempt::Stop(e)
    }
}

impl From<std::io::Error> for Attempt {
    fn from(e: std::io::Error) -> Self {
        Attempt::Stop(e.into())
    }
}

/// One connection, starting at the last byte count.
fn transfer(
    agent: &ureq::Agent,
    job: &Job,
    part: &Path,
    count: &mut u64,
    cancel: &AtomicBool,
    progress: &dyn Fn(Step),
) -> Result<(), Attempt> {
    let done = *count;
    if done == job.size && done > 0 {
        return Ok(());
    }
    let mut req = agent.get(job.url);
    if done > 0 {
        req = req.set("Range", &format!("bytes={done}-"));
    }
    let resp = match req.call() {
        Ok(r) => r,
        Err(ureq::Error::Status(code, _)) if code == 429 || code >= 500 => {
            return Err(Attempt::Retry(format!("HTTP {code}")))
        }
        Err(ureq::Error::Status(code, _)) => {
            return Err(Attempt::Stop(Error::Failed(format!("HTTP {code}"))))
        }
        Err(e) => return Err(Attempt::Retry(e.to_string())),
    };
    let resumed = resp.status() == 206
        && resp
            .header("Content-Range")
            .is_some_and(|v| v.starts_with(&format!("bytes {done}-")));
    let mut file = if done > 0 && resumed {
        OpenOptions::new().append(true).open(part)?
    } else {
        *count = 0;
        if part.try_exists()? {
            std::fs::remove_file(part)?;
        }
        File::create_new(part)?
    };
    let mut body = resp.into_reader();
    let mut buf = vec![0u8; 256 << 10];
    progress(Step::Downloading(*count));
    while *count < job.size {
        if cancel.load(Ordering::SeqCst) {
            return Err(Error::Cancelled.into());
        }
        let n = match body.read(&mut buf) {
            Ok(0) => return Err(Attempt::Retry("the connection was closed early".into())),
            Ok(n) => n.min((job.size - *count) as usize),
            Err(e) => return Err(Attempt::Retry(e.to_string())),
        };
        file.write_all(&buf[..n])?;
        *count += n as u64;
        progress(Step::Downloading(*count));
    }
    file.sync_all()?;
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::cell::Cell;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    fn data() -> Vec<u8> {
        (0..700_000u32).map(|i| (i % 251) as u8).collect()
    }

    fn bytes(s: Step) -> u64 {
        let (Step::Checking(n, _) | Step::Connecting(n) | Step::Downloading(n)) = s;
        n
    }

    fn sha(d: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(d);
        hex(h)
    }

    /// Tiny HTTP server with Range support. The first responses are cut after `cuts` bytes. Returns the URL and
    /// the offsets asked for.
    pub fn serve(body: Vec<u8>, cuts: &[usize]) -> (String, std::sync::mpsc::Receiver<usize>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/f", l.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        let cuts = cuts.to_vec();
        std::thread::spawn(move || {
            let mut cuts = cuts.into_iter();
            for s in l.incoming() {
                let Ok(mut s) = s else { break };
                let mut from = 0usize;
                let mut lines = BufReader::new(s.try_clone().unwrap()).lines();
                while let Some(Ok(line)) = lines.next() {
                    if line.is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_lowercase().strip_prefix("range: bytes=") {
                        from = v.trim_end_matches('-').parse().unwrap();
                    }
                }
                let _ = tx.send(from);
                let rest = &body[from..];
                let head = if from > 0 {
                    format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{}/{}\r\n", body.len() - 1, body.len())
                } else {
                    "HTTP/1.1 200 OK\r\n".to_string()
                };
                let _ = write!(s, "{head}Content-Length: {}\r\nConnection: close\r\n\r\n", rest.len());
                let _ = s.write_all(&rest[..cuts.next().unwrap_or(rest.len()).min(rest.len())]);
            }
        });
        (url, rx)
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("magma-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn existing_download_must_still_match_at_completion() {
        let d = dir("reuse");
        let dest = d.join("existing.bin");
        let (url, asked) = serve(b"verified".to_vec(), &[]);
        let job = Job { url: &url, dest: &dest, size: 8, sha256: &sha(b"verified") };
        let cancel = AtomicBool::new(false);
        for step in [Step::Checking(8, 8), Step::Downloading(8)] {
            std::fs::write(&dest, b"verified").unwrap();
            let other = d.join("other");
            std::fs::write(&other, b"switched").unwrap();
            File::options().write(true).open(&other).unwrap()
                .set_modified(dest.metadata().unwrap().modified().unwrap()).unwrap();
            let tried = Cell::new(false);
            let replaced = Cell::new(false);
            let result = fetch(&job, &cancel, &|s| {
                if s == step && !tried.replace(true) {
                    replaced.set(std::fs::rename(&other, &dest).is_ok());
                }
            });
            assert!(tried.get());
            if replaced.get() {
                assert!(matches!(result, Err(Error::Failed(_))), "{step:?}");
                assert_eq!(std::fs::read(&dest).unwrap(), b"switched");
            } else {
                result.unwrap();
                assert_eq!(std::fs::read(&dest).unwrap(), b"verified");
            }
            assert!(asked.try_recv().is_err());
        }
        std::fs::write(&dest, b"outdated").unwrap();
        fetch(&job, &cancel, &|_| {}).unwrap();
        assert_eq!(asked.try_recv(), Ok(0));
        assert_eq!(std::fs::read(&dest).unwrap(), b"verified");
        let result = fetch(&job, &cancel, &|s| {
            if s == Step::Downloading(8) {
                cancel.store(true, Ordering::SeqCst);
            }
        });
        assert!(matches!(result, Err(Error::Cancelled)));
        assert_eq!(std::fs::read(&dest).unwrap(), b"verified");
        fetch(&job, &AtomicBool::new(false), &|_| {}).unwrap();
        assert!(asked.try_recv().is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn publication_uses_the_checked_file() {
        let d = dir("publish");
        let dest = d.join("f.bin");
        let hash = sha(b"verified");
        let job = Job { url: "", dest: &dest, size: 8, sha256: &hash };
        let part = part_path(&dest, &hash);
        std::fs::write(&dest, b"old").unwrap();
        std::fs::write(&part, b"verified").unwrap();
        let time = part.metadata().unwrap().modified().unwrap();
        let tried = Cell::new(false);
        let result = fetch(&job, &AtomicBool::new(false), &|s| {
            if s == Step::Checking(8, 8) && !tried.replace(true) {
                if part.exists() && std::fs::rename(&part, d.join("saved")).is_err() {
                    return;
                }
                let mut other = File::create_new(&part).unwrap();
                other.write_all(b"switched").unwrap();
                other.set_modified(time).unwrap();
            }
        });
        assert!(tried.get());
        drop(result.unwrap());
        assert_eq!(std::fs::read(dest).unwrap(), b"verified");
        if part.exists() {
            assert_eq!(std::fs::read(part).unwrap(), b"switched");
        }
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn failed_publication_keeps_the_verified_part_for_retry() {
        let d = dir("publish-retry");
        let dest = d.join("f.bin");
        let hash = sha(b"verified");
        let job = Job { url: "", dest: &dest, size: 8, sha256: &hash };
        let part = part_path(&dest, &hash);
        let cancel = AtomicBool::new(false);
        std::fs::write(&part, b"verified").unwrap();
        let result = fetch(&job, &cancel, &|s| {
            if s == Step::Checking(8, 8) {
                std::fs::create_dir(&dest).unwrap();
            }
        });
        assert!(matches!(result, Err(Error::Failed(_))));
        assert_eq!(std::fs::read(&part).unwrap(), b"verified");
        std::fs::remove_dir(&dest).unwrap();
        fetch(&job, &cancel, &|_| {}).unwrap();
        assert_eq!(std::fs::read(dest).unwrap(), b"verified");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn changed_partial_is_not_published() {
        let (body, d) = (data(), dir("changed-part"));
        let dest = d.join("f.bin");
        let (url, asked) = serve(body.clone(), &[]);
        let hash = sha(&body);
        let job = Job { url: &url, dest: &dest, size: body.len() as u64, sha256: &hash };
        let part = part_path(&dest, &hash);
        std::fs::write(&dest, b"previous").unwrap();
        std::fs::write(&part, &body[..50_000]).unwrap();
        let result = fetch(&job, &AtomicBool::new(false), &|s| {
            if s == Step::Connecting(50_000) {
                std::fs::write(&part, [3; 50_000]).unwrap();
            }
        });
        assert_eq!(asked.try_recv(), Ok(50_000));
        assert!(matches!(result, Err(Error::Failed(e)) if e == "SHA-256 mismatch"));
        assert_eq!(std::fs::read(dest).unwrap(), b"previous");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn competing_download_cannot_remove_an_active_part() {
        let (body, d) = (data(), dir("competing"));
        let dest = d.join("f.bin");
        let (url, asked) = serve(body.clone(), &[]);
        let hash = sha(&body);
        let job = Job { url: &url, dest: &dest, size: body.len() as u64, sha256: &hash };
        let cancel = AtomicBool::new(false);
        let tried = Cell::new(false);
        let notes = d.join("f.bin.notes.part");
        std::fs::write(&notes, b"notes").unwrap();
        let guard = fetch(&job, &cancel, &|s| {
            if matches!(s, Step::Downloading(n) if n > 0) && !tried.replace(true) {
                std::thread::scope(|scope| {
                    scope.spawn(|| {
                        for digest in [&sha(b"other"), &hash] {
                            let other = Job { sha256: digest, ..job };
                            let result = fetch(&other, &cancel, &|_| panic!("second writer"));
                            assert!(matches!(result, Err(Error::Failed(e)) if e == "download destination busy"));
                        }
                        lock(&d.join("other.bin")).unwrap();
                    });
                });
            }
        }).unwrap();
        assert!(tried.get());
        assert!(lock(&dest).is_err());
        drop(guard);
        lock(&dest).unwrap();
        assert_eq!(std::fs::read(notes).unwrap(), b"notes");
        assert_eq!(asked.try_iter().collect::<Vec<_>>(), [0]);
        assert_eq!(std::fs::read(dest).unwrap(), body);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn cancelled_verification_resumes_without_another_request() {
        let (body, d) = (data(), dir("cancel-check"));
        let dest = d.join("f.bin");
        let (url, asked) = serve(body.clone(), &[]);
        let hash = sha(&body);
        let job = Job { url: &url, dest: &dest, size: body.len() as u64, sha256: &hash };
        let cancel = AtomicBool::new(false);
        let result = fetch(&job, &cancel, &|s| {
            if matches!(s, Step::Checking(..)) {
                cancel.store(true, Ordering::SeqCst);
            }
        });
        assert!(matches!(result, Err(Error::Cancelled)));
        assert!(!dest.exists());
        assert_eq!(std::fs::read(part_path(&dest, &hash)).unwrap(), body);
        fetch(&job, &AtomicBool::new(false), &|_| {}).unwrap();
        assert_eq!(std::fs::read(dest).unwrap(), body);
        assert_eq!(asked.try_iter().collect::<Vec<_>>(), [0]);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn resumes_after_a_cut_and_verifies() {
        let (body, d) = (data(), dir("resume"));
        let dest = d.join("f.bin");
        let (url, asked) = serve(body.clone(), &[300_000]);
        let hash = sha(&body);
        let job = Job { url: &url, dest: &dest, size: body.len() as u64, sha256: &hash };
        let seen = Cell::new(0);
        fetch(&job, &AtomicBool::new(false), &|s| seen.set(bytes(s))).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), body);
        assert_eq!(seen.get(), body.len() as u64);
        assert_eq!(asked.recv().unwrap(), 0);
        assert!(asked.recv().unwrap() > 0, "the second request must resume");
        assert!(!part_path(&dest, job.sha256).exists());
        // already there: no request at all
        fetch(&job, &AtomicBool::new(false), &|_| {}).unwrap();
        assert!(asked.try_recv().is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    /// Many cuts are not a failure while each connection brings something; what was on the disk is checked only once.
    #[test]
    fn keeps_going_while_it_advances() {
        let (body, d) = (data(), dir("cuts"));
        let dest = d.join("f.bin");
        let (url, asked) = serve(body.clone(), &[100_000; 6]);
        let hash = sha(&body);
        let job = Job { url: &url, dest: &dest, size: body.len() as u64, sha256: &hash };
        std::fs::write(part_path(&dest, &hash), &body[..50_000]).unwrap();
        std::fs::write(part_path(&dest, "0123456789"), b"piece of an older version").unwrap();
        let checked = Cell::new(0);
        fetch(&job, &AtomicBool::new(false), &|s| {
            if let Step::Checking(..) = s {
                checked.set(checked.get() + 1)
            }
        })
        .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), body);
        assert_eq!((checked.get(), asked.try_iter().next()), (1, Some(50_000)));
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "nothing else is left");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn wrong_hash_leaves_nothing() {
        let (body, d) = (data(), dir("hash"));
        let dest = d.join("f.bin");
        let (url, _rx) = serve(body.clone(), &[]);
        let job = Job { url: &url, dest: &dest, size: body.len() as u64, sha256: &sha(b"other") };
        assert!(matches!(fetch(&job, &AtomicBool::new(false), &|_| {}), Err(Error::Failed(_))));
        assert!(!dest.exists() && !part_path(&dest, job.sha256).exists());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn cancel_keeps_the_partial_file() {
        let (body, d) = (data(), dir("cancel"));
        let dest = d.join("f.bin");
        let (url, _rx) = serve(body.clone(), &[]);
        let hash = sha(&body);
        let job = Job { url: &url, dest: &dest, size: body.len() as u64, sha256: &hash };
        let cancel = AtomicBool::new(false);
        let r = fetch(&job, &cancel, &|s| {
            if bytes(s) > 0 {
                cancel.store(true, Ordering::SeqCst)
            }
        });
        assert!(matches!(r, Err(Error::Cancelled)));
        assert!(!dest.exists() && part_path(&dest, job.sha256).exists());
        let _ = std::fs::remove_dir_all(d);
    }

    /// Real HTTPS, redirect and resume against GitHub (82 MB): `cargo test -- --ignored`
    #[test]
    #[ignore = "needs the Internet"]
    fn github_release_asset() {
        let d = dir("github");
        let dest = d.join("basalt.zip");
        let job = Job {
            url: "https://github.com/jesdga95/basalt/releases/download/v0.7.3/basalt-v0.7.3-windows-x64.zip",
            dest: &dest,
            size: 81_687_865,
            sha256: "7da2e73c36262bec8d7d320eea5ac13eb8257989ff031332bd4975535ab11fbb",
        };
        let cancel = AtomicBool::new(false);
        let r = fetch(&job, &cancel, &|s| cancel.store(bytes(s) > 10_000_000, Ordering::SeqCst));
        assert!(matches!(r, Err(Error::Cancelled)));
        let first = Cell::new(None);
        fetch(&job, &AtomicBool::new(false), &|s| {
            if let (None, Step::Downloading(n)) = (first.get(), s) {
                first.set(Some(n))
            }
        })
        .unwrap();
        assert!(first.get().unwrap() > 10_000_000, "must resume, not start again");
        let _ = std::fs::remove_dir_all(d);
    }
}
