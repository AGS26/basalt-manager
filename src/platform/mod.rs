//! Everything that depends on the operating system, behind the same functions on every platform.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use self::windows::*;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub mod wayland;
#[cfg(target_os = "linux")]
pub use self::linux::*;

// The updater also prepares a command from this same checked file.
pub use CheckedDownload as UpdateProbe;

/// Report only what the save operation established. A generic I/O error
/// cannot identify a metadata class or prove that publication succeeded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NotSaved {
    Changed,
    Gone,
    CannotOpen,
    Access,
    Metadata,
    #[cfg(windows)]
    Attributes,
    #[cfg(windows)]
    Indexing,
    Linked,
    Failed,
    Uncertain,
}

impl From<std::io::Error> for NotSaved {
    fn from(error: std::io::Error) -> Self {
        // Keep the existing conservative review outcome for undo.
        match error.kind() {
            std::io::ErrorKind::Other => Self::Uncertain,
            _ => Self::Failed,
        }
    }
}

/// Why a private copy of a draft was not created. Only `Uncertain` may leave a new file behind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NotCopied {
    /// Something already has that name, in any case.
    Collision,
    /// Not one name with the original's extension beside it, or a place that is never written.
    Name,
    /// The original changed since it was opened.
    Changed,
    /// The original has data that a copy cannot carry.
    Metadata,
    /// This storage cannot create a file only the user can read, or publish it without replacing.
    Unsafe,
    Failed,
    /// Published, then a check or flush failed: look at the file.
    Uncertain,
}

impl From<std::io::Error> for NotCopied {
    fn from(_: std::io::Error) -> Self {
        Self::Failed
    }
}

/// What a copy keeps from the original: the indexing exclusion and one provenance mark
/// (Zone.Identifier on Windows, user.xdg.origin.url on Linux), as opaque bytes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Carry {
    pub unindexed: bool,
    pub provenance: Option<Vec<u8>>,
}

/// Larger provenance marks are refused rather than truncated.
pub const MAX_PROVENANCE: usize = 64 << 10;

/// Test points inside `create_private`: before publication (false fails the copy) and after it
/// (false is treated as a failed post-check).
#[cfg(test)]
pub mod copy_hooks {
    use std::cell::RefCell;
    type Hook = RefCell<Option<Box<dyn FnMut() -> bool>>>;
    thread_local! {
        pub static BEFORE_PUBLISH: Hook = RefCell::new(None);
        pub static AFTER_PUBLISH: Hook = RefCell::new(None);
    }

    pub(crate) fn passes(hook: &'static std::thread::LocalKey<Hook>) -> bool {
        hook.with(|h| h.borrow_mut().as_mut().is_none_or(|f| f()))
    }
}

#[cfg(target_os = "linux")]
pub use open_parent as open_version;

/// The name is never reused. Each backend also requires exclusive creation.
fn staging_name() -> String {
    use std::hash::BuildHasher;
    let random = std::collections::hash_map::RandomState::new();
    format!(".magma-{:016x}.tmp", random.hash_one(()))
}

/// Is it a name that `staging_name` makes?
pub fn is_staging_name(name: &str) -> bool {
    name.strip_prefix(".magma-").and_then(|n| n.strip_suffix(".tmp"))
        .is_some_and(|hex| hex.len() == 16 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Never recursively remove the public name of an installation directory.
pub struct InstallDir {
    pub path: std::path::PathBuf,
    dir: std::fs::File,
    parent: std::fs::File,
    recursive: bool,
}

impl InstallDir {
    /// Keep the same runtime for every version and for the final cleanup.
    pub fn runtime(path: &std::path::Path, create_with_marker: Option<&str>) -> std::io::Result<Self> {
        let parent = open_parent(path.parent().ok_or(std::io::ErrorKind::InvalidInput)?)?;
        let dir = if let Some(marker) = create_with_marker {
            // Never adopt a directory that appeared during the version scan.
            let name = path.file_name().ok_or(std::io::ErrorKind::InvalidInput)?;
            let dir = create_child(&parent, name, true)?;
            create_child(&dir, marker.as_ref(), false)?;
            dir
        } else {
            open_parent(path)?
        };
        Ok(Self { path: path.to_owned(), dir, parent, recursive: true })
    }

    pub fn checked_handle(&self) -> std::io::Result<std::fs::File> {
        self.check()?;
        self.dir.try_clone()
    }

    pub fn scratch(root: &std::path::Path) -> std::io::Result<Self> {
        let parent = open_parent(root)?;
        let name = staging_name();
        let dir = create_child(&parent, name.as_ref(), true)?;
        Ok(Self { path: root.join(name), dir, parent, recursive: true })
    }

    /// A staging folder that an installation or a removal left when it ended abruptly. Only names that `scratch` and
    /// `stage_version` make, opened without following links; `clean` checks it again before removing anything.
    pub fn stale(root: &std::path::Path, name: &str) -> std::io::Result<Self> {
        if !is_staging_name(name) {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        let parent = open_parent(root)?;
        let path = root.join(name);
        let dir = open_parent(&path)?;
        let staged = Self { path, dir, parent, recursive: true };
        staged.check()?;
        Ok(staged)
    }

    /// Move only to a fresh name. Keep the original open through cleanup.
    pub fn stage_version(
        root: &std::path::Path, parent: std::fs::File, source: &std::path::Path, dir: std::fs::File,
    ) -> std::io::Result<Self> {
        if backup_id(&open_parent(root)?)? != backup_id(&parent)? {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        let name = staging_name();
        #[cfg(windows)]
        {
            windows::check_path(dir.try_clone()?, source)?;
            windows::move_version(&dir, &parent, name.as_ref())?;
        }
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::AsRawFd;
            if backup_id(&open_parent(source)?)? != backup_id(&dir)? {
                return Err(std::io::ErrorKind::PermissionDenied.into());
            }
            let target = std::path::PathBuf::from(format!("/proc/self/fd/{}", parent.as_raw_fd())).join(&name);
            rename_new(source, &target)?;
        }
        let staged = Self { path: root.join(name), dir, parent, recursive: true };
        staged.check()?;
        Ok(staged)
    }

    /// Downloads can survive a failed attempt. Pin them before validation.
    pub fn downloads(root: &std::path::Path) -> std::io::Result<Self> {
        let parent = open_parent(root)?;
        let path = root.join("downloads");
        let dir = match open_parent(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => create_child(&parent, "downloads".as_ref(), true)?,
            other => other?,
        };
        Ok(Self { path, dir, parent, recursive: false })
    }

    pub fn check(&self) -> std::io::Result<()> {
        if backup_id(&open_parent(self.path.parent().unwrap())?)? != backup_id(&self.parent)? {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        // The Windows version handle has DELETE access and excludes other delete opens.
        #[cfg(windows)]
        windows::check_path(self.dir.try_clone()?, &self.path)?;
        #[cfg(target_os = "linux")]
        if backup_id(&open_parent(&self.path)?)? != backup_id(&self.dir)? {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }

    pub fn clean(self) -> std::io::Result<()> {
        use std::fs;
        self.check()?;
        // Windows holds both directories without delete sharing. Linux can
        // rename either, so enumerate and remove children through the fd.
        #[cfg(windows)]
        let base = &self.path;
        #[cfg(target_os = "linux")]
        let base = format!("/proc/self/fd/{}", std::os::fd::AsRawFd::as_raw_fd(&self.dir));
        for entry in fs::read_dir(base)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if !self.recursive && !kind.is_file() {
                return Err(std::io::ErrorKind::PermissionDenied.into());
            }
            if kind.is_dir() {
                fs::remove_dir_all(entry.path())?;
            } else {
                fs::remove_file(entry.path())?;
            }
        }
        self.check()?;
        // Only an empty directory can be removed at this last lookup.
        #[cfg(windows)]
        {
            drop(self.dir);
            fs::remove_dir(self.path)
        }
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::AsRawFd;
            let parent = std::path::PathBuf::from(format!("/proc/self/fd/{}", self.parent.as_raw_fd()));
            fs::remove_dir(parent.join(self.path.file_name().unwrap()))
        }
    }
}

pub enum Publication {
    Replace,
    Create,
    Discard,
}

pub struct FolderEntry {
    pub name: String,
    /// Links need a separate check against the project root.
    pub directory: Option<bool>,
}

/// Open the nearest existing parent without accepting redirects, then create
/// one name at a time relative to that handle. Never recreate a project root.
pub fn create_resolved(path: &std::path::Path, root: Option<&std::path::Path>) -> std::io::Result<std::fs::File> {
    use std::io::ErrorKind;
    let path = std::path::absolute(path)?;
    let name = path.file_name().ok_or(ErrorKind::InvalidInput)?;
    let mut parent = path.parent().ok_or(ErrorKind::InvalidInput)?;
    let mut missing = Vec::new();
    let mut dir = loop {
        if root.is_some_and(|r| !parent.starts_with(r)) {
            return Err(ErrorKind::PermissionDenied.into());
        }
        match open_parent(parent) {
            Ok(dir) => break dir,
            Err(e) if e.kind() == ErrorKind::NotFound && Some(parent) != root => {
                missing.push(parent.file_name().ok_or(ErrorKind::InvalidInput)?);
                parent = parent.parent().ok_or(ErrorKind::InvalidInput)?;
            }
            Err(e) => return Err(e),
        }
    };
    for part in missing.into_iter().rev() {
        dir = create_child(&dir, part, true)?;
    }
    create_child(&dir, name, false)
}

#[derive(Clone, Copy, Debug)]
pub struct ProcInfo {
    pub pid: u32,
    pub ppid: u32,
}

/// Owner of the server side of an established loopback connection.
pub enum Peer {
    AwaitingAccept,
    Process(u32),
}

/// Where a shortcut to this program can be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shortcut {
    Desktop,
    /// The list of programs of the start menu: the search of Windows finds it too.
    StartMenu,
    /// Opened when the user signs in, without showing the window.
    SignIn,
}

/// Argument of a start that only leaves the icon of the tray.
pub const TO_TRAY: &str = "--tray";

/// Windows keeps the Basalt launcher above Python (sometimes with a venv redirector).
/// On Linux the launcher becomes the server itself.
pub fn basalt_root(
    listener: Option<u32>,
    known: Option<u32>,
    procs: &[ProcInfo],
    engine: &dyn Fn(u32) -> bool,
    server: &dyn Fn(u32) -> bool,
) -> Option<u32> {
    // A known child is useful before the port opens, never as proof about another listener.
    let pid = listener.or(known).filter(|&p| p != 0)?;
    if engine(pid) {
        return Some(pid);
    }
    if !server(pid) {
        return None;
    }
    if cfg!(target_os = "linux") {
        return Some(pid);
    }
    let parent = |id| procs.iter().find(|p| p.pid == id).map(|p| p.ppid).filter(|p| *p != 0);
    let p = parent(pid)?;
    if engine(p) {
        return Some(p);
    }
    if !server(p) {
        return None;
    }
    parent(p).filter(|&id| engine(id))
}

/// Follow only Basalt processes. An unrelated child cuts off its entire branch.
pub fn basalt_tree<T>(root: u32, procs: &[ProcInfo], open: impl Fn(u32) -> Option<T>) -> Vec<(u32, T)> {
    if root == 0 {
        return Vec::new();
    }
    let Some(target) = open(root) else { return Vec::new() };
    let mut targets = vec![(root, target)];
    let mut i = 0;
    while i < targets.len() {
        let id = targets[i].0;
        for p in procs.iter().filter(|p| p.ppid == id) {
            if p.pid != 0 && !targets.iter().any(|t| t.0 == p.pid) {
                if let Some(target) = open(p.pid) {
                    targets.push((p.pid, target));
                }
            }
        }
        i += 1;
    }
    targets
}

pub fn original_target<T>(targets: &[(u32, T)], pid: u32, alive: impl Fn(&T) -> bool) -> Option<&T> {
    let (_, target) = targets.iter().find(|t| t.0 == pid)?;
    alive(target).then_some(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shutdown_keeps_the_original_processes_across_unload() {
        use std::cell::Cell;
        let procs = [ProcInfo { pid: 12, ppid: 11 }, ProcInfo { pid: 13, ppid: 11 }];
        // Even another instance of the same executable would pass an ownership check.
        let current = Cell::new([Some(1), Some(2), Some(3)]);
        let open = |pid: u32| current.get()[(pid - 11) as usize];
        let targets = basalt_tree(11, &procs, open);
        let stop = || {
            let closing = basalt_tree(11, &procs, |pid| {
                original_target(&targets, pid, |target| open(pid) == Some(*target))
            });
            closing.into_iter().rev().map(|(_, target)| *target).collect::<Vec<_>>()
        };
        assert_eq!(stop(), [3, 2, 1]);
        current.set([Some(1), Some(4), None]);
        assert_eq!(stop(), [1]);
        current.set([Some(5), Some(2), Some(3)]);
        assert!(stop().is_empty());
    }

    #[test]
    fn stop_target_tracks_a_child_until_exit() {
        use std::process::{Command, Stdio};
        #[cfg(windows)]
        let mut cmd = Command::new("more.com");
        #[cfg(target_os = "linux")]
        let mut cmd = Command::new("cat");
        no_window(&mut cmd);
        let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        let target = StopTarget::open(child.id()).unwrap();
        assert!(target.alive());
        assert!(target.kill());
        assert!(!child.wait().unwrap().success());
        assert!(!target.alive());
    }

    #[test]
    fn shared_directory_does_not_authorize_the_shell() {
        let p = |pid, ppid| ProcInfo { pid, ppid };
        let procs = [p(10, 0), p(11, 10), p(12, 11), p(13, 10), p(14, 12), p(15, 14), p(16, 12)];
        let engine = |id| matches!(id, 11 | 15 | 16);
        let server = |id| id == 12;
        let root = |id| basalt_root(Some(id), None, &procs, &engine, &server);
        assert_eq!(root(10), None);
        assert_eq!(root(13), None);
        assert_eq!(root(14), None);
        let top = root(12).unwrap();
        let tree = |id| basalt_tree(id, &procs, |pid| (engine(pid) || server(pid)).then_some(()));
        assert!(tree(10).is_empty());
        assert_eq!(tree(11), [(11, ()), (12, ()), (16, ())]);
        assert_eq!(top, if cfg!(windows) { 11 } else { 12 });
    }

    #[test]
    fn a_known_child_cannot_authorize_another_listener() {
        let root = |listener| basalt_root(listener, Some(11), &[], &|id| id == 11, &|_| false);
        assert_eq!(root(None), Some(11));
        assert_eq!(root(Some(11)), Some(11));
        assert_eq!(root(Some(13)), None);
    }

    #[cfg(windows)]
    #[test]
    fn python_needs_the_launcher_even_with_a_venv_redirector() {
        let procs = [ProcInfo { pid: 3, ppid: 2 }, ProcInfo { pid: 2, ppid: 1 }];
        let root = |exe| basalt_root(Some(3), None, &procs, &|id| id == exe, &|id| id == 2 || id == 3);
        assert_eq!(root(1), Some(1));
        assert_eq!(root(4), None);
    }
}
