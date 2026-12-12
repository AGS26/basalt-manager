//! HTTPS downloads: resumable (`<file>.part` + Range), with retries, progress, cancellation and SHA-256 verification.
//! A file only gets its final name once its hash matches.

use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const ATTEMPTS: u32 = 5;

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
        .user_agent(concat!("basalt-manager/", env!("CARGO_PKG_VERSION")));
    #[cfg(windows)]
    let b = b.tls_connector(std::sync::Arc::new(
        native_tls::TlsConnector::new().map_err(|e| e.to_string())?,
    ));
    Ok(b.build())
}

fn part_path(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_os_string();
    s.push(".part");
    PathBuf::from(s)
}

fn hex(h: Sha256) -> String {
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Feeds a file to the hasher and returns its length.
fn hash_into(path: &Path, h: &mut Sha256, cancel: &AtomicBool) -> Result<u64, Error> {
    let mut f = File::open(path)?;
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
    }
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut h = Sha256::new();
    match hash_into(path, &mut h, &AtomicBool::new(false)) {
        Ok(_) => Ok(hex(h)),
        Err(Error::Failed(e)) => Err(e),
        Err(Error::Cancelled) => Err("cancelled".into()),
    }
}

/// Downloads `job`; `progress` gets the bytes done so far. If `dest` is already there with the right hash, nothing is
/// downloaded. Cancelling or losing the connection keeps the `.part` file, so the next call goes on from there.
pub fn fetch(job: &Job, cancel: &AtomicBool, progress: &dyn Fn(u64)) -> Result<(), Error> {
    if job.dest.is_file() && sha256_file(job.dest).is_ok_and(|h| h == job.sha256) {
        progress(job.size);
        return Ok(());
    }
    let agent = agent().map_err(Error::Failed)?;
    let part = part_path(job.dest);
    let mut last = String::new();
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            // 1, 2, 4, 8 s, in short steps so that cancelling answers at once
            for _ in 0..(10u32 << (attempt - 1)) {
                if cancel.load(Ordering::SeqCst) {
                    return Err(Error::Cancelled);
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        match transfer(&agent, job, &part, cancel, progress) {
            Ok(hash) if hash == job.sha256 => {
                std::fs::rename(&part, job.dest)?;
                return Ok(());
            }
            Ok(_) => {
                // corrupt data: never resume from it
                let _ = std::fs::remove_file(&part);
                return Err(Error::Failed("SHA-256 mismatch".into()));
            }
            Err(Attempt::Stop(e)) => return Err(e),
            Err(Attempt::Retry(e)) => last = e,
        }
    }
    Err(Error::Failed(last))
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

/// One connection: goes on from the `.part` file if there is one. Returns the hash of the complete file.
fn transfer(
    agent: &ureq::Agent,
    job: &Job,
    part: &Path,
    cancel: &AtomicBool,
    progress: &dyn Fn(u64),
) -> Result<String, Attempt> {
    let mut hasher = Sha256::new();
    let mut done = 0u64;
    if part.is_file() {
        done = hash_into(part, &mut hasher, cancel)?;
        if done > job.size {
            std::fs::remove_file(part)?;
            hasher = Sha256::new();
            done = 0;
        }
    }
    if done == job.size && done > 0 {
        return Ok(hex(hasher));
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
        hasher = Sha256::new();
        done = 0;
        File::create(part)?
    };
    let mut body = resp.into_reader();
    let mut buf = vec![0u8; 256 << 10];
    progress(done);
    while done < job.size {
        if cancel.load(Ordering::SeqCst) {
            return Err(Error::Cancelled.into());
        }
        let n = match body.read(&mut buf) {
            Ok(0) => return Err(Attempt::Retry("the connection was closed early".into())),
            Ok(n) => n.min((job.size - done) as usize),
            Err(e) => return Err(Attempt::Retry(e.to_string())),
        };
        file.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        done += n as u64;
        progress(done);
    }
    file.sync_all()?;
    Ok(hex(hasher))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    fn data() -> Vec<u8> {
        (0..700_000u32).map(|i| (i % 251) as u8).collect()
    }

    fn sha(d: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(d);
        hex(h)
    }

    /// Tiny HTTP server with Range support. The first response is cut after `cut` bytes. Returns the URL and the
    /// offsets asked for.
    fn serve(body: Vec<u8>, cut: Option<usize>) -> (String, std::sync::mpsc::Receiver<usize>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/f", l.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut cut = cut;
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
                let _ = s.write_all(&rest[..cut.take().unwrap_or(rest.len()).min(rest.len())]);
            }
        });
        (url, rx)
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("basalt-manager-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn resumes_after_a_cut_and_verifies() {
        let (body, d) = (data(), dir("resume"));
        let dest = d.join("f.bin");
        let (url, asked) = serve(body.clone(), Some(300_000));
        let hash = sha(&body);
        let job = Job { url: &url, dest: &dest, size: body.len() as u64, sha256: &hash };
        let seen = Cell::new(0);
        fetch(&job, &AtomicBool::new(false), &|n| seen.set(n)).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), body);
        assert_eq!(seen.get(), body.len() as u64);
        assert_eq!(asked.recv().unwrap(), 0);
        assert!(asked.recv().unwrap() > 0, "the second request must resume");
        assert!(!part_path(&dest).exists());
        // already there: no request at all
        fetch(&job, &AtomicBool::new(false), &|_| {}).unwrap();
        assert!(asked.try_recv().is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn wrong_hash_leaves_nothing() {
        let (body, d) = (data(), dir("hash"));
        let dest = d.join("f.bin");
        let (url, _rx) = serve(body.clone(), None);
        let job = Job { url: &url, dest: &dest, size: body.len() as u64, sha256: &sha(b"other") };
        assert!(matches!(fetch(&job, &AtomicBool::new(false), &|_| {}), Err(Error::Failed(_))));
        assert!(!dest.exists() && !part_path(&dest).exists());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn cancel_keeps_the_partial_file() {
        let (body, d) = (data(), dir("cancel"));
        let dest = d.join("f.bin");
        let (url, _rx) = serve(body.clone(), None);
        let hash = sha(&body);
        let job = Job { url: &url, dest: &dest, size: body.len() as u64, sha256: &hash };
        let cancel = AtomicBool::new(false);
        let r = fetch(&job, &cancel, &|n| {
            if n > 0 {
                cancel.store(true, Ordering::SeqCst)
            }
        });
        assert_eq!(r, Err(Error::Cancelled));
        assert!(!dest.exists() && part_path(&dest).exists());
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
        let r = fetch(&job, &cancel, &|n| cancel.store(n > 10_000_000, Ordering::SeqCst));
        assert_eq!(r, Err(Error::Cancelled));
        let first = Cell::new(None);
        fetch(&job, &AtomicBool::new(false), &|n| {
            if first.get().is_none() {
                first.set(Some(n))
            }
        })
        .unwrap();
        assert!(first.get().unwrap() > 10_000_000, "must resume, not start again");
        let _ = std::fs::remove_dir_all(d);
    }
}
