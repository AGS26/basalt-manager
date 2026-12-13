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

/// HTTP agent for the Internet (api.rs has its own for the local server). On Linux there is no TLS backend yet:
/// https URLs return an error.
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

/// Deletes the pieces of other versions of the same file.
fn remove_old_parts(dest: &Path, current: &Path) {
    let (Some(dir), Some(name)) = (dest.parent(), dest.file_name()) else { return };
    let start = format!("{}.", name.to_string_lossy());
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if n.starts_with(&start) && n.ends_with(".part") && e.path() != current {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn hex(h: Sha256) -> String {
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Feeds a file to the hasher and returns its length.
fn hash_into(path: &Path, h: &mut Sha256, cancel: &AtomicBool, progress: &dyn Fn(Step)) -> Result<u64, Error> {
    let mut f = File::open(path)?;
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
    let mut h = Sha256::new();
    match hash_into(path, &mut h, &AtomicBool::new(false), &|_| {}) {
        Ok(_) => Ok(hex(h)),
        Err(Error::Failed(e)) => Err(e),
        Err(Error::Cancelled) => Err("cancelled".into()),
    }
}

/// Downloads `job`. If `dest` is already there with the right hash, nothing is downloaded. Cancelling or losing the
/// connection keeps the `.part` file, so the next call goes on from there.
pub fn fetch(job: &Job, cancel: &AtomicBool, progress: &dyn Fn(Step)) -> Result<(), Error> {
    if std::fs::metadata(job.dest).is_ok_and(|m| m.is_file() && m.len() == job.size) {
        let mut h = Sha256::new();
        hash_into(job.dest, &mut h, cancel, progress)?;
        if hex(h) == job.sha256 {
            progress(Step::Downloading(job.size));
            return Ok(());
        }
    }
    let agent = agent().map_err(Error::Failed)?;
    let part = part_path(job.dest, job.sha256);
    remove_old_parts(job.dest, &part);
    // what is already on the disk is only read once, not on every retry
    let mut state = Partial::default();
    if part.is_file() {
        state.done = hash_into(&part, &mut state.hasher, cancel, progress)?;
        if state.done > job.size {
            std::fs::remove_file(&part)?;
            state = Partial::default();
        }
    }
    let mut failed = 0;
    loop {
        let before = state.done;
        progress(Step::Connecting(before));
        match transfer(&agent, job, &part, &mut state, cancel, progress) {
            Ok(()) if hex(std::mem::take(&mut state.hasher)) == job.sha256 => {
                std::fs::rename(&part, job.dest)?;
                return Ok(());
            }
            Ok(()) => {
                // corrupt data: never resume from it
                let _ = std::fs::remove_file(&part);
                return Err(Error::Failed("SHA-256 mismatch".into()));
            }
            Err(Attempt::Stop(e)) => return Err(e),
            Err(Attempt::Retry(e)) => {
                failed = if state.done > before { 1 } else { failed + 1 };
                if failed >= ATTEMPTS {
                    return Err(Error::Failed(e));
                }
                progress(Step::Connecting(state.done));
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

/// What the `.part` file has.
#[derive(Default)]
struct Partial {
    hasher: Sha256,
    done: u64,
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

/// One connection: goes on from `state` until the file is complete.
fn transfer(
    agent: &ureq::Agent,
    job: &Job,
    part: &Path,
    state: &mut Partial,
    cancel: &AtomicBool,
    progress: &dyn Fn(Step),
) -> Result<(), Attempt> {
    let done = state.done;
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
        *state = Partial::default();
        File::create(part)?
    };
    let mut body = resp.into_reader();
    let mut buf = vec![0u8; 256 << 10];
    progress(Step::Downloading(state.done));
    while state.done < job.size {
        if cancel.load(Ordering::SeqCst) {
            return Err(Error::Cancelled.into());
        }
        let n = match body.read(&mut buf) {
            Ok(0) => return Err(Attempt::Retry("the connection was closed early".into())),
            Ok(n) => n.min((job.size - state.done) as usize),
            Err(e) => return Err(Attempt::Retry(e.to_string())),
        };
        file.write_all(&buf[..n])?;
        state.hasher.update(&buf[..n]);
        state.done += n as u64;
        progress(Step::Downloading(state.done));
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
        assert_eq!(r, Err(Error::Cancelled));
        assert!(!dest.exists() && part_path(&dest, job.sha256).exists());
        let _ = std::fs::remove_dir_all(d);
    }

    /// Real HTTPS, redirect and resume against GitHub (82 MB): `cargo test -- --ignored`
    #[cfg(windows)]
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
        assert_eq!(r, Err(Error::Cancelled));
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
