//! Updates of the app itself, from the GitHub releases of `repository` (Cargo.toml). The new executable is downloaded
//! next to the running one, checked against the SHA-256 GitHub publishes and, when the user asks for it, swapped in:
//! Windows allows renaming a running exe, so no helper program is needed. On Linux it is an AppImage, and the same is done.

use crate::download::{self, Job};
use crate::github;
use crate::platform;
use crate::probe::parse_version;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Can this copy be updated?
pub fn supported() -> bool {
    platform::can_update()
}

pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
/// Addresses of the project: the first one, from when it was called Basalt Manager, and the one it can be renamed to
/// (GitHub redirects the old one, but the files then come from the new one).
const TRUSTED: [&str; 2] = ["https://github.com/AGS26/basalt-manager", "https://github.com/AGS26/magma"];
const ASSET_SUFFIX: &str = if cfg!(windows) { "-windows-x64.exe" } else { "-linux-x64.AppImage" };
const LOST: &str = "the program does not know where it is";
/// First start: previous PID, backup timestamp, digest and file identity.
pub const AFTER_UPDATE: &str = "--after-update";

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    /// "0.3.0"
    pub version: String,
    /// "2026-12-11"
    pub date: String,
    /// Markdown.
    pub notes: String,
    pub page: String,
    pub file: github::File,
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
                let f = done as f32 / release.file.size.max(1) as f32;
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
    github::api(REPOSITORY, "releases/latest")
}

fn trusted(url: &str) -> bool {
    TRUSTED.iter().any(|repo| url.starts_with(&format!("{repo}/releases/download/")))
}

fn latest() -> Result<Option<Release>, String> {
    match github::get(&api_url())? {
        Some(v) => parse_release(&v, env!("CARGO_PKG_VERSION")),
        None => Ok(None), // nothing published yet
    }
}

/// The release if it is newer than `current`. A newer one that cannot be verified or has no executable for this
/// system is an error, not an update.
fn parse_release(v: &Value, current: &str) -> Result<Option<Release>, String> {
    let tag = github::text(v, "tag_name");
    let new = parse_version(&tag).ok_or("the release has no version")?;
    if Some(new) <= parse_version(current) {
        return Ok(None);
    }
    Ok(Some(Release {
        version: format!("{}.{}.{}", new.0, new.1, new.2),
        date: github::date(v),
        notes: github::text(v, "body"),
        page: page(&tag),
        file: github::file(v, |name| name.ends_with(ASSET_SUFFIX), trusted)?,
    }))
}

fn page(tag: &str) -> String {
    format!("{REPOSITORY}/releases/tag/{tag}")
}

/// Page of the version that is running.
pub fn this_page() -> String {
    page(concat!("v", env!("CARGO_PKG_VERSION")))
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

fn update_job<'a>(new: &'a Path, r: &'a Release) -> Job<'a> {
    Job { url: &r.file.url, dest: new, size: r.file.size, sha256: &r.file.sha256 }
}

fn fetch(r: &Release, cancel: &AtomicBool, progress: &dyn Fn(u64)) -> Result<(), download::Error> {
    let exe = platform::program_file().ok_or_else(|| download::Error::Failed(LOST.into()))?;
    let new = sibling(&exe, "new");
    let _guard = download::fetch(
        &update_job(&new, r),
        cancel,
        &|step| {
            if let download::Step::Downloading(done) = step {
                progress(done)
            }
        },
    )?;
    check_version(&new, r, cancel, |cmd| crate::probe::run_capture(cmd, Duration::from_secs(30)))
}

fn check_version(
    new: &Path, r: &Release, cancel: &AtomicBool, run: impl FnOnce(Command) -> Option<String>,
) -> Result<(), download::Error> {
    // The destination lock only coordinates Magma instances. Pin the program
    // before hashing it again, including when fetch reused an existing download.
    let program = platform::UpdateProbe::open(new)?;
    if !download::matches_download(&program.file, &update_job(new, r), cancel, &|_| {})? {
        return Err(download::Error::Failed("SHA-256 mismatch".into()));
    }
    let mut cmd = program.command()?;
    cmd.arg("--version");
    platform::no_window(&mut cmd);
    let out = run(cmd).unwrap_or_default();
    // Never delete by name on failure. A replacement could now occupy it.
    if parse_version(&out) != parse_version(&r.version) || !program.still_present()? {
        return Err(download::Error::Failed("the new version does not start".into()));
    }
    Ok(())
}

fn install(r: &Release) -> Result<(), String> {
    let exe = platform::program_file().ok_or(LOST)?;
    let new = sibling(&exe, "new");
    let _guard = download::lock(&new)?;
    let pid = std::process::id();
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let old = backup(&exe, pid, stamp);
    let id = backup_id(&exe).map_err(|e| e.to_string())?;
    let hash = download::sha256_file(&exe)?;
    replace_and_start(&exe, &new, &old, &r.file.sha256, &hash, |mut cmd| {
        cmd.arg(AFTER_UPDATE).arg(pid.to_string()).arg(stamp.to_string()).arg(&hash).arg(id.to_string());
        platform::detach(&mut cmd);
        cmd.spawn().map(|_| ())
    })
}

fn replace_and_start(
    exe: &Path, new: &Path, old: &Path, expected: &str, original: &str,
    start: impl FnOnce(Command) -> std::io::Result<()>,
) -> Result<(), String> {
    swap(exe, new, old, expected, original)?;
    // Keep the installed file open through spawn, then release it before rollback.
    let launch = || -> std::io::Result<()> {
        let program = platform::UpdateProbe::open(exe)?;
        verify_executable(&program.file, expected)?;
        start(program.command()?)
    };
    if let Err(e) = launch() {
        swap(exe, old, new, original, expected)?;
        return Err(e.to_string());
    }
    Ok(())
}

fn backup(exe: &Path, pid: u32, stamp: u128) -> PathBuf {
    sibling(exe, &format!("old-{pid}-{stamp}"))
}

fn verify_executable(file: &std::fs::File, expected: &str) -> std::io::Result<()> {
    if download::sha256_open(file).map_err(std::io::Error::other)? != expected {
        return Err(std::io::Error::other("SHA-256 mismatch"));
    }
    Ok(())
}

/// Verify the incoming file before moving the running program. Both directions
/// require a free destination and preserve a mismatched release or backup.
fn swap(exe: &Path, new: &Path, old: &Path, expected: &str, original: &str) -> Result<(), String> {
    let mut moved = false;
    let result = platform::publish_download(new, exe, |file| {
        verify_executable(file, expected)?;
        platform::rename_new(exe, old)?;
        moved = true;
        Ok::<_, std::io::Error>(platform::Publication::Create)
    });
    if let Err(e) = result {
        if moved {
            platform::publish_download(old, exe, |file| {
                verify_executable(file, original)?;
                Ok::<_, std::io::Error>(platform::Publication::Create)
            }).map_err(|err| err.to_string())?;
        }
        return Err(e.to_string());
    }
    Ok(())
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
        if !platform::process_alive(pid) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Deletes the previous version left by an update, in the background: Windows can keep the file of a process that has
/// just ended in use for a moment.
pub fn clean_up(args: &[String]) {
    let Some(exe) = platform::program_file().filter(|_| supported()) else {
        return;
    };
    let Some((old, hash, id)) = previous(&exe, args) else { return };
    std::thread::spawn(move || {
        for _ in 0..20 {
            if remove_previous(&old, &hash, id, || {}).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

/// Never infer ownership from a filename alone, even on a restart from a legacy updater.
fn previous(exe: &Path, args: &[String]) -> Option<(PathBuf, String, u128)> {
    let [flag, pid, stamp, hash, id] = args else { return None };
    if flag != AFTER_UPDATE || hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some((backup(exe, pid.parse().ok()?, stamp.parse().ok()?), hash.clone(), id.parse().ok()?))
}

fn backup_id(path: &Path) -> std::io::Result<u128> {
    platform::backup_id(&std::fs::File::open(path)?)
}

fn remove_previous(old: &Path, hash: &str, id: u128, verified: impl FnOnce()) -> std::io::Result<()> {
    // Discard by handle on Windows or from private staging on Linux. A refusal
    // restores the staged entry without overwriting a new occupant.
    let result = platform::publish_download(old, old, |file| {
        if platform::backup_id(file)? != id || download::sha256_open(file).map_err(std::io::Error::other)? != hash {
            return Err(std::io::Error::from(std::io::ErrorKind::InvalidData));
        }
        verified();
        Ok(platform::Publication::Discard)
    });
    match result {
        Err(e) if e.kind() != std::io::ErrorKind::InvalidData => Err(e),
        _ => Ok(()),
    }
}

/// Debug builds with `--snapshot`: `MAGMA_UPDATE_DEMO=available|downloading|ready` shows that state.
#[cfg(debug_assertions)]
pub fn demo(u: &Updater) {
    let r = Release {
        version: "9.9.9".into(),
        date: "2026-12-20".into(),
        notes: "## New in 9.9.9\n\n- **Something new.** What it does.\n- **Another thing.** And this.\n\n## Good to know\n\n- Your settings are kept.".into(),
        page: this_page(),
        file: github::File { url: String::new(), size: 14_600_000, sha256: String::new() },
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
                {"name": format!("magma-{tag}-other-x64.zip"), "size": 5, "digest": "sha256:00",
                 "browser_download_url": "x"},
                {"name": format!("magma-{tag}{ASSET_SUFFIX}"), "size": 4_000_000,
                 "digest": format!("sha256:{}", "Ab".repeat(32)),
                 "browser_download_url":
                    format!("{REPOSITORY}/releases/download/{tag}/magma-{tag}{ASSET_SUFFIX}")}
            ]
        })
    }

    #[test]
    fn newer_release_is_offered() {
        let r = parse_release(&release("v0.10.0"), "0.9.3").unwrap().unwrap();
        assert_eq!(r.version, "0.10.0");
        assert_eq!(r.file.size, 4_000_000);
        assert_eq!(r.file.sha256, "ab".repeat(32));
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
    #[cfg(target_os = "linux")]
    #[ignore = "requires a trusted MAGMA_TEST_APPIMAGE, its SHA256 and version"]
    fn real_appimage_version_and_restart_command() {
        let source = std::env::var_os("MAGMA_TEST_APPIMAGE").unwrap();
        let version = std::env::var("MAGMA_TEST_APPIMAGE_VERSION").unwrap();
        assert!(parse_version(&version).is_some());
        let hash = std::env::var("MAGMA_TEST_APPIMAGE_SHA256").unwrap();
        let mut r = parse_release(&release("v9.0.0"), "0.1.0").unwrap().unwrap();
        r.version = version.clone();
        r.file.sha256 = hash.clone();
        let dir = std::env::temp_dir().join(format!("magma-test-image-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let exe = dir.join("Magma.AppImage");
        let new = sibling(&exe, "new");
        let old = backup(&exe, 123, 456);
        std::fs::write(&exe, "original").unwrap();
        let original = download::sha256_file(&exe).unwrap();
        r.file.size = std::fs::copy(source, &new).unwrap();
        let run = |cmd| crate::probe::run_capture(cmd, Duration::from_secs(30));
        check_version(&new, &r, &AtomicBool::new(false), run).unwrap();
        // Only exercise the runtime and version output, never open the GUI.
        replace_and_start(&exe, &new, &old, &hash, &original, |mut cmd| {
            cmd.arg("--version");
            platform::detach(&mut cmd);
            assert_eq!(parse_version(&run(cmd).unwrap()), parse_version(&version));
            Ok(())
        }).unwrap();
        assert_eq!(download::sha256_file(&exe).unwrap(), hash);
        assert_eq!(std::fs::read(old).unwrap(), b"original");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn update_probe_can_start_a_local_binary() {
        let d = std::env::temp_dir().join(format!("magma-test-probe-binary-{}", std::process::id()));
        std::fs::create_dir(&d).unwrap();
        let new = d.join("Magma.new.exe");
        std::fs::copy(platform::program_file().unwrap(), &new).unwrap();
        let program = platform::UpdateProbe::open(&new).unwrap();
        let mut cmd = program.command().unwrap();
        platform::no_window(&mut cmd);
        // Ask the test harness to list one test without running it.
        cmd.args(["--list", "updater::tests::swap_and_undo"]);
        let out = crate::probe::run_capture(cmd, Duration::from_secs(30)).unwrap();
        assert!(out.contains("updater::tests::swap_and_undo"));
        assert!(program.still_present().unwrap());
        drop(program);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn version_probe_checks_the_download_before_running_it() {
        let d = std::env::temp_dir().join(format!("magma-test-probe-update-{}", std::process::id()));
        std::fs::create_dir(&d).unwrap();
        let new = d.join("Magma.new.exe");
        let mut r = parse_release(&release("v9.0.0"), "0.1.0").unwrap().unwrap();
        std::fs::write(&new, b"verified").unwrap();
        r.file.size = 8;
        r.file.sha256 = download::sha256_file(&new).unwrap();
        let cancel = AtomicBool::new(false);
        std::fs::write(&new, b"switched").unwrap();
        assert!(check_version(&new, &r, &cancel, |_| panic!("unverified program")).is_err());
        assert_eq!(std::fs::read(&new).unwrap(), b"switched");
        std::fs::write(&new, b"verified").unwrap();
        assert_eq!(check_version(&new, &r, &AtomicBool::new(true), |_| panic!("cancelled")),
            Err(download::Error::Cancelled));
        check_version(&new, &r, &cancel, |cmd| {
            assert_eq!(std::fs::read(cmd.get_program()).unwrap(), b"verified");
            Some("Magma 9.0.0".into())
        }).unwrap();
        assert!(check_version(&new, &r, &cancel, |cmd| {
            let _ = std::fs::rename(&new, d.join("moved"));
            if !new.exists() {
                std::fs::write(&new, b"switched").unwrap();
            }
            assert_eq!(std::fs::read(cmd.get_program()).unwrap(), b"verified");
            None
        }).is_err());
        let expected = if d.join("moved").exists() { b"switched" } else { b"verified" };
        assert_eq!(std::fs::read(&new).unwrap(), expected);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn install_rechecks_the_pending_release_and_rolls_back() {
        let d = std::env::temp_dir().join(format!("magma-test-install-update-{}", std::process::id()));
        std::fs::create_dir(&d).unwrap();
        let exe = d.join("Magma.exe");
        let (new, old) = (sibling(&exe, "new"), backup(&exe, 123, 456));
        std::fs::write(&exe, "original").unwrap();
        std::fs::write(&new, "verified").unwrap();
        let original = download::sha256_file(&exe).unwrap();
        let expected = download::sha256_file(&new).unwrap();
        let guard = download::lock(&new).unwrap();
        std::fs::write(&new, "switched").unwrap();
        assert!(replace_and_start(&exe, &new, &old, &expected, &original, |_| panic!("wrong release")).is_err());
        assert_eq!(std::fs::read(&exe).unwrap(), b"original");
        assert_eq!(std::fs::read(&new).unwrap(), b"switched");
        std::fs::write(&new, "verified").unwrap();
        let result = replace_and_start(&exe, &new, &old, &expected, &original, |cmd| {
            assert_eq!(std::fs::read(cmd.get_program()).unwrap(), b"verified");
            Err(std::io::Error::other("launch failed"))
        });
        assert_eq!(result.unwrap_err(), "launch failed");
        assert_eq!(std::fs::read(&exe).unwrap(), b"original");
        assert_eq!(std::fs::read(&new).unwrap(), b"verified");
        assert!(!old.exists());
        let result = replace_and_start(&exe, &new, &old, &expected, &original, |_| {
            std::fs::write(&old, "unrelated").unwrap();
            Err(std::io::Error::other("launch failed"))
        });
        assert_eq!(result.unwrap_err(), "SHA-256 mismatch");
        assert_eq!(std::fs::read(&old).unwrap(), b"unrelated");
        assert_eq!(std::fs::read(&exe).unwrap(), b"verified");
        drop(guard);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn swap_and_undo() {
        let d = std::env::temp_dir().join(format!("magma-test-swap-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let exe = d.join("Magma.exe");
        let (new, old) = (sibling(&exe, "new"), sibling(&exe, "old"));
        assert_eq!(new.file_name().unwrap(), "Magma.new.exe");
        std::fs::write(&exe, "1").unwrap();
        let original = download::sha256_file(&exe).unwrap();
        assert!(swap(&exe, &new, &old, "", &original).is_err()); // nothing downloaded
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "1");
        std::fs::write(&new, "2").unwrap();
        assert_eq!(swap(&exe, &new, &old, "different", &original).unwrap_err(), "SHA-256 mismatch");
        let hash = download::sha256_file(&new).unwrap();
        let guard = download::lock(&new).unwrap();
        assert!(download::lock(&new).is_err());
        std::fs::write(&old, "personal").unwrap();
        assert!(swap(&exe, &new, &old, &hash, &original).is_err());
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "personal");
        let old = backup(&exe, 123, 456);
        swap(&exe, &new, &old, &hash, &original).unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "2");
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "1");
        // A failed launch rolls back, without overwriting a file that appeared in the meantime.
        std::fs::write(&new, "unrelated").unwrap();
        assert!(swap(&exe, &old, &new, &original, &hash).is_err());
        assert_eq!(std::fs::read_to_string(&new).unwrap(), "unrelated");
        std::fs::remove_file(&new).unwrap();
        swap(&exe, &old, &new, &original, &hash).unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "1");
        assert_eq!(std::fs::read_to_string(&new).unwrap(), "2");
        drop(guard);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn restart_uses_the_verified_program_despite_a_late_rename() {
        let d = std::env::temp_dir().join(format!("magma-test-late-rename-{}", std::process::id()));
        std::fs::create_dir(&d).unwrap();
        let exe = d.join("Magma.exe");
        let (new, old) = (sibling(&exe, "new"), backup(&exe, 123, 456));
        std::fs::write(&exe, "1").unwrap();
        std::fs::write(&new, "2").unwrap();
        let expected = download::sha256_file(&new).unwrap();
        let original = download::sha256_file(&exe).unwrap();
        replace_and_start(&exe, &new, &old, &expected, &original, |cmd| {
            // Windows blocks the rename. Linux launches through the open descriptor.
            if std::fs::rename(&exe, &new).is_ok() {
                std::fs::write(&exe, "replacement").unwrap();
            }
            assert_eq!(std::fs::read(cmd.get_program()).unwrap(), b"2");
            Ok(())
        }).unwrap();
        assert_eq!(std::fs::read(&old).unwrap(), b"1");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn cleanup_preserves_a_late_replacement() {
        use std::fs;
        let d = std::env::temp_dir().join(format!("magma-test-cleanup-{}", std::process::id()));
        fs::create_dir(&d).unwrap();
        let old = backup(&d.join("Magma"), 123, 456);
        fs::write(&old, "original").unwrap();
        let hash = download::sha256_file(&old).unwrap();
        let mut replaced = false;
        remove_previous(&old, &hash, backup_id(&old).unwrap(), || {
            let _ = fs::rename(&old, d.join("moved"));
            replaced = fs::File::create_new(&old).is_ok();
            if replaced {
                fs::write(&old, "personal").unwrap();
            }
        }).unwrap();
        if replaced {
            assert_eq!(fs::read(&old).unwrap(), b"personal");
        } else {
            assert!(!old.exists());
        }
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn restart_removes_only_the_matching_backup() {
        let d = std::env::temp_dir().join(format!("magma-test-restart-{}", std::process::id()));
        std::fs::create_dir(&d).unwrap();
        let exe = d.join("Magma.AppImage");
        let personal = sibling(&exe, "old");
        let new = sibling(&exe, "new");
        let old = backup(&exe, 123, 456);
        std::fs::write(&personal, "personal").unwrap();
        std::fs::write(&exe, "1").unwrap();
        std::fs::write(&new, "2").unwrap();
        let args = [AFTER_UPDATE.into(), "123".into(), "456".into(), download::sha256_file(&exe).unwrap(),
            backup_id(&exe).unwrap().to_string()];
        let expected = download::sha256_file(&new).unwrap();
        replace_and_start(&exe, &new, &old, &expected, &args[3], |cmd| {
            assert_eq!(std::fs::read(cmd.get_program()).unwrap(), b"2");
            Ok(())
        }).unwrap();
        assert!(previous(&exe, &[]).is_none());
        assert!(previous(&exe, &args[..2]).is_none());
        assert!(previous(&exe, &args[..4]).is_none());
        let (path, hash, id) = previous(&exe, &args).unwrap();
        assert_eq!(path, old);
        let interrupted = backup(&exe, 123, 455);
        std::fs::rename(&old, &interrupted).unwrap();
        std::fs::copy(&interrupted, &old).unwrap();
        remove_previous(&path, &hash, id, || panic!("different file")).unwrap();
        assert_eq!(std::fs::read(&old).unwrap(), b"1");
        std::fs::rename(&old, d.join("copy")).unwrap();
        std::fs::rename(&interrupted, &old).unwrap();
        std::fs::write(&old, "changed").unwrap();
        remove_previous(&path, &hash, id, || panic!("different bytes")).unwrap();
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "changed");
        std::fs::write(&old, "1").unwrap();
        remove_previous(&path, &hash, id, || {}).unwrap();
        assert!(!old.exists());
        assert_eq!(std::fs::read_to_string(&personal).unwrap(), "personal");
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "2");
        let _ = std::fs::remove_dir_all(d);
    }
}
