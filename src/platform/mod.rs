//! Everything that depends on the operating system, behind the same functions on every platform.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use self::windows::*;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use self::linux::*;

use std::path::Path;

#[derive(Clone, Copy, Debug)]
pub struct ProcInfo {
    pub pid: u32,
    pub ppid: u32,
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
#[cfg_attr(not(windows), allow(dead_code))]
pub const TO_TRAY: &str = "--tray";

/// Is `child` inside `dir`? (case-insensitive on Windows)
pub fn path_in(child: &Path, dir: &Path) -> bool {
    let norm = |p: &Path| -> String {
        let s = p.to_string_lossy().replace('\\', "/");
        let s = s.trim_end_matches('/').to_string();
        if cfg!(windows) {
            s.to_lowercase()
        } else {
            s
        }
    };
    let (c, d) = (norm(child), norm(dir));
    !d.is_empty() && (c == d || c.starts_with(&(d + "/")))
}

/// The highest process in the parent chain of `pid` whose executable is inside `dir`.
pub fn top_owned_ancestor(pid: u32, dir: &Path, procs: &[ProcInfo]) -> Option<u32> {
    let mut top = None;
    let mut cur = Some(pid);
    for _ in 0..16 {
        let Some(p) = cur else { break };
        if exe_path(p).map_or(false, |e| path_in(&e, dir)) {
            top = Some(p);
        }
        cur = procs
            .iter()
            .find(|x| x.pid == p)
            .map(|x| x.ppid)
            .filter(|pp| *pp != 0 && *pp != p);
    }
    top
}

/// `root` and all its descendants.
pub fn tree(root: u32, procs: &[ProcInfo]) -> Vec<u32> {
    let mut ids = vec![root];
    let mut i = 0;
    while i < ids.len() {
        let id = ids[i];
        let kids: Vec<u32> = procs
            .iter()
            .filter(|p| p.ppid == id && p.pid != id && !ids.contains(&p.pid))
            .map(|p| p.pid)
            .collect();
        ids.extend(kids);
        i += 1;
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_inside() {
        assert!(path_in(Path::new("/a/b/c.exe"), Path::new("/a/b")));
        assert!(!path_in(Path::new("/a/bc/c.exe"), Path::new("/a/b")));
        assert!(!path_in(Path::new("/a/b"), Path::new("")));
    }

    #[test]
    fn process_tree() {
        let p = |pid, ppid| ProcInfo { pid, ppid };
        let procs = [p(1, 0), p(10, 1), p(11, 10), p(12, 11), p(20, 1)];
        let mut t = tree(10, &procs);
        t.sort();
        assert_eq!(t, vec![10, 11, 12]);
    }
}
