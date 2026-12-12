//! Updates of the app itself, from the GitHub releases of `repository` (Cargo.toml). The new executable is downloaded
//! next to the running one, checked against the SHA-256 GitHub publishes and, when the user asks for it, swapped in:
//! Windows allows renaming a running exe, so no helper program is needed.

use crate::download::{self, Job};
use crate::probe::parse_version;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Only Windows releases are published for now.
pub const SUPPORTED: bool = cfg!(all(windows, target_arch = "x86_64"));
pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
/// Addresses of the project: the first one, from when it was called Basalt Manager, and the one it can be renamed to
/// (GitHub redirects the old one, but the files then come from the new one).
const TRUSTED: [&str; 2] = ["https://github.com/AGS26/basalt-manager", "https://github.com/AGS26/magma"];
const ASSET_SUFFIX: &str = "-windows-x64.exe";
/// Argument of the new version's first start: the PID of the old one, to wait for it.
pub const AFTER_UPDATE: &str = "--after-update";

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    /// "0.3.0"
    pub version: String,
    /// Release notes page.
    pub page: String,
    url: String,
    size: u64,
    sha256: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Idle,
    Checking,
    UpToDate,
    CheckFailed(String),
    /// A newer version, and why the last download failed, if it did.
    Available(Release, Option<String>),
    /// Progress, 0..1.
    Downloading(Release, f32),
    /// Downloaded and verified; a restart installs it.
    Ready(Release),
}

pub struct Updater {
    state: Arc<Mutex<State>>,
    cancel: Arc<AtomicBool>,
    notify: Arc<dyn Fn() + Send + Sync>,
}

impl Updater {
    pub fn new(notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        Updater {
            state: Default::default(),
            cancel: Default::default(),
            notify,
        }
    }

    pub fn state(&self) -> State {
        self.state.lock().map(|s| s.clone()).unwrap_or_default()
    }

    fn set(&self, new: State) {
        set(&self.state, &self.notify, new);
    }

    /// Asks GitHub for the latest release, in the background.
    pub fn check(&self) {
        if matches!(self.state(), State::Checking | State::Downloading(..) | State::Ready(_)) {
            return;
        }
        self.set(State::Checking);
        let (state, notify) = (self.state.clone(), self.notify.clone());
        std::thread::spawn(move || {
            let new = match latest() {
                Ok(Some(r)) => State::Available(r, None),
                Ok(None) => State::UpToDate,
                Err(e) => State::CheckFailed(e),
            };
            set(&state, &notify, new);
        });
    }

    /// Downloads and verifies the available release, in the background.
    pub fn download(&self) {
        let State::Available(release, _) = self.state() else {
            return;
        };
        self.cancel.store(false, Ordering::SeqCst);
        self.set(State::Downloading(release.clone(), 0.0));
        let (state, notify, cancel) = (self.state.clone(), self.notify.clone(), self.cancel.clone());
        std::thread::spawn(move || {
            let progress = |done: u64| {
                let f = done as f32 / release.size.max(1) as f32;
                set(&state, &notify, State::Downloading(release.clone(), f));
            };
            let new = match fetch(&release, &cancel, &progress) {
                Ok(()) => State::Ready(release.clone()),
                Err(download::Error::Cancelled) => State::Available(release.clone(), None),
                Err(download::Error::Failed(e)) => State::Available(release.clone(), Some(e)),
            };
            set(&state, &notify, new);
        });
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    /// Swaps the executables and starts the new version, which waits for this process to end. The caller must quit.
    pub fn install(&self) -> Result<(), String> {
        let State::Ready(release) = self.state() else {
            return Err("nothing to install".into());
        };
        let r = install(&release);
        if let Err(e) = &r {
            self.set(State::Available(release, Some(e.clone())));
        }
        r
    }
}

fn set(state: &Mutex<State>, notify: &Arc<dyn Fn() + Send + Sync>, new: State) {
    if let Ok(mut s) = state.lock() {
        *s = new;
    }
    notify();
}

fn api_url() -> String {
    // debug builds can point to a local server, to try the whole process without publishing a release
    #[cfg(debug_assertions)]
    if let Ok(u) = std::env::var("MAGMA_UPDATE_URL") {
        return u;
    }
    format!("{}/releases/latest", REPOSITORY.replace("https://github.com/", "https://api.github.com/repos/"))
}

fn trusted(url: &str) -> bool {
    TRUSTED.iter().any(|repo| url.starts_with(&format!("{repo}/releases/download/")))
        || (cfg!(debug_assertions) && url.starts_with("http://127.0.0.1:"))
}

fn latest() -> Result<Option<Release>, String> {
    let resp = download::agent()?
        .get(&api_url())
        .set("Accept", "application/vnd.github+json")
        .call();
    let text = match resp {
        Ok(r) => r.into_string().map_err(|e| e.to_string())?,
        Err(ureq::Error::Status(404, _)) => return Ok(None), // nothing published yet
        Err(ureq::Error::Status(code, _)) => return Err(format!("HTTP {code}")),
        Err(e) => return Err(e.to_string()),
    };
    let v = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    parse_release(&v, env!("CARGO_PKG_VERSION"))
}

/// The release if it is newer than `current`. A newer one that cannot be verified or has no executable for this
/// system is an error, not an update.
fn parse_release(v: &Value, current: &str) -> Result<Option<Release>, String> {
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let tag = text(v, "tag_name");
    let new = parse_version(&tag).ok_or("the release has no version")?;
    if Some(new) <= parse_version(current) {
        return Ok(None);
    }
    let asset = v
        .get("assets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|a| text(a, "name").ends_with(ASSET_SUFFIX))
        .ok_or_else(|| format!("{tag}: no *{ASSET_SUFFIX} file"))?;
    let sha256 = text(asset, "digest")
        .strip_prefix("sha256:")
        .filter(|h| h.len() == 64)
        .ok_or_else(|| format!("{tag}: no SHA-256"))?
        .to_lowercase();
    let url = text(asset, "browser_download_url");
    if !trusted(&url) {
        return Err(format!("{tag}: unexpected address {url}"));
    }
    Ok(Some(Release {
        version: format!("{}.{}.{}", new.0, new.1, new.2),
        page: format!("{REPOSITORY}/releases/tag/{tag}"),
        url,
        size: asset.get("size").and_then(Value::as_u64).filter(|s| *s > 0).ok_or("no size")?,
        sha256,
    }))
}

/// "Magma.exe" -> "Magma.new.exe", in the same folder (a rename only works within a volume).
fn sibling(exe: &Path, tag: &str) -> PathBuf {
    let mut name = exe.file_stem().unwrap_or_default().to_os_string();
    name.push(format!(".{tag}"));
    if let Some(ext) = exe.extension() {
        name.push(".");
        name.push(ext);
    }
    exe.with_file_name(name)
}

fn fetch(r: &Release, cancel: &AtomicBool, progress: &dyn Fn(u64)) -> Result<(), download::Error> {
    let exe = std::env::current_exe()?;
    let new = sibling(&exe, "new");
    download::fetch(
        &Job { url: &r.url, dest: &new, size: r.size, sha256: &r.sha256 },
        cancel,
        &|step| {
            if let download::Step::Downloading(done) = step {
                progress(done)
            }
        },
    )?;
    // it must run on this machine and be the version it claims before it replaces anything
    let mut cmd = Command::new(&new);
    cmd.arg("--version");
    crate::platform::no_window(&mut cmd);
    let out = crate::probe::run_capture(cmd, Duration::from_secs(30)).unwrap_or_default();
    if parse_version(&out) != parse_version(&r.version) {
        let _ = std::fs::remove_file(&new);
        return Err(download::Error::Failed("the new version does not start".into()));
    }
    Ok(())
}

fn install(r: &Release) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (new, old) = (sibling(&exe, "new"), sibling(&exe, "old"));
    if download::sha256_file(&new)? != r.sha256 {
        let _ = std::fs::remove_file(&new);
        return Err("SHA-256 mismatch".into());
    }
    swap(&exe, &new, &old)?;
    let mut cmd = Command::new(&exe);
    cmd.args([AFTER_UPDATE, &std::process::id().to_string()]);
    crate::platform::detach(&mut cmd);
    cmd.spawn().map(|_| ()).map_err(|e| {
        let _ = swap(&exe, &old, &new);
        e.to_string()
    })
}

/// exe -> old, new -> exe. If the second step fails, the first is undone.
fn swap(exe: &Path, new: &Path, old: &Path) -> Result<(), String> {
    std::fs::rename(exe, old).map_err(|e| e.to_string())?;
    std::fs::rename(new, exe).map_err(|e| {
        let _ = std::fs::rename(old, exe);
        e.to_string()
    })
}

/// First start after an update: waits for the old version to end (it holds the single-instance lock).
pub fn wait_for_old(args: &[String]) {
    let Some(pid) = args
        .iter()
        .position(|a| a == AFTER_UPDATE)
        .and_then(|i| args.get(i + 1))
        .and_then(|p| p.parse().ok())
    else {
        return;
    };
    for _ in 0..150 {
        if !crate::platform::process_alive(pid) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Deletes the previous version left by an update, in the background: Windows can keep the file of a process that has
/// just ended in use for a moment.
pub fn clean_up() {
    let Ok(old) = std::env::current_exe().map(|exe| sibling(&exe, "old")) else {
        return;
    };
    if !old.exists() {
        return;
    }
    std::thread::spawn(move || {
        for _ in 0..20 {
            if std::fs::remove_file(&old).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

/// Debug builds with `--snapshot`: `MAGMA_UPDATE_DEMO=available|downloading|ready` shows that state.
#[cfg(debug_assertions)]
pub fn demo(u: &Updater) {
    let r = Release {
        version: "9.9.9".into(),
        page: String::new(),
        url: String::new(),
        size: 1,
        sha256: String::new(),
    };
    match std::env::var("MAGMA_UPDATE_DEMO").as_deref() {
        Ok("available") => u.set(State::Available(r, None)),
        Ok("downloading") => u.set(State::Downloading(r, 0.6)),
        Ok("ready") => u.set(State::Ready(r)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release(tag: &str) -> Value {
        json!({
            "tag_name": tag,
            "assets": [
                {"name": format!("magma-{tag}-windows-x64.zip"), "size": 5, "digest": "sha256:00",
                 "browser_download_url": "x"},
                {"name": format!("magma-{tag}-windows-x64.exe"), "size": 4_000_000,
                 "digest": format!("sha256:{}", "Ab".repeat(32)),
                 "browser_download_url":
                    format!("{REPOSITORY}/releases/download/{tag}/magma-{tag}-windows-x64.exe")}
            ]
        })
    }

    #[test]
    fn newer_release_is_offered() {
        let r = parse_release(&release("v0.10.0"), "0.9.3").unwrap().unwrap();
        assert_eq!(r.version, "0.10.0");
        assert_eq!(r.size, 4_000_000);
        assert_eq!(r.sha256, "ab".repeat(32));
        assert_eq!(r.page, format!("{REPOSITORY}/releases/tag/v0.10.0"));
        assert_eq!(parse_release(&release("v0.9.3"), "0.9.3"), Ok(None));
        // also after renaming the repository
        assert!(trusted("https://github.com/AGS26/magma/releases/download/v1.0.0/magma-v1.0.0-windows-x64.exe"));
        assert!(!trusted("https://github.com/AGS26/magma-fake/releases/download/v1.0.0/a-windows-x64.exe"));
        assert!(TRUSTED.contains(&REPOSITORY));
        assert_eq!(parse_release(&release("v0.9.2"), "0.9.3"), Ok(None));
    }

    #[test]
    fn unverifiable_release_is_refused() {
        let mut v = release("v9.0.0");
        v["assets"][1]["digest"] = Value::Null;
        assert!(parse_release(&v, "0.1.0").is_err());
        let mut v = release("v9.0.0");
        v["assets"][1]["browser_download_url"] = json!("https://example.com/a-windows-x64.exe");
        assert!(parse_release(&v, "0.1.0").is_err());
        let mut v = release("v9.0.0");
        v["assets"] = json!([]);
        assert!(parse_release(&v, "0.1.0").is_err());
        assert!(parse_release(&json!({}), "0.1.0").is_err());
    }

    #[test]
    fn swap_and_undo() {
        let d = std::env::temp_dir().join(format!("magma-test-swap-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let exe = d.join("Magma.exe");
        let (new, old) = (sibling(&exe, "new"), sibling(&exe, "old"));
        assert_eq!(new.file_name().unwrap(), "Magma.new.exe");
        std::fs::write(&exe, "1").unwrap();
        assert!(swap(&exe, &new, &old).is_err()); // nothing downloaded: the current one stays in place
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "1");
        std::fs::write(&new, "2").unwrap();
        swap(&exe, &new, &old).unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "2");
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "1");
        let _ = std::fs::remove_dir_all(d);
    }
}
