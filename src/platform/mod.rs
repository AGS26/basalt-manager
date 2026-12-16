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
pub fn basalt_tree(root: u32, procs: &[ProcInfo], owned: impl Fn(u32) -> bool) -> Vec<u32> {
    let mut ids = Vec::new();
    if root == 0 || !owned(root) {
        return ids;
    }
    ids.push(root);
    let mut i = 0;
    while i < ids.len() {
        let id = ids[i];
        for p in procs.iter().filter(|p| p.ppid == id) {
            if p.pid != 0 && !ids.contains(&p.pid) && owned(p.pid) {
                ids.push(p.pid);
            }
        }
        i += 1;
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let tree = |id| basalt_tree(id, &procs, |pid| engine(pid) || server(pid));
        assert_eq!(tree(10), Vec::<u32>::new());
        assert_eq!(tree(11), [11, 12, 16]);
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
