//! Retain a creation instead of unlinking a name that may have changed.
//! Records are evidence for manual recovery, never instructions to mutate a path.

use super::{open_without_links, open_parent};
use crate::folder::Undo;
use sha2::{Digest, Sha256};
use std::ffi::{CStr, CString};
use std::fs::{File, Metadata};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path};
use std::time::{SystemTime, UNIX_EPOCH};

const DIR: i32 = libc::O_RDONLY | libc::O_DIRECTORY;

fn checked(ok: bool) -> io::Result<()> {
    ok.then_some(()).ok_or_else(|| io::ErrorKind::PermissionDenied.into())
}

fn child(dir: &File, name: &CStr, flags: i32) -> io::Result<File> {
    let fd = unsafe {
        libc::openat(dir.as_raw_fd(), name.as_ptr(), flags | libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK, 0o600 as libc::mode_t)
    };
    if fd < 0 { return Err(io::Error::last_os_error()); }
    Ok(unsafe { File::from_raw_fd(fd) })
}

fn private(file: &File, mode: u32) -> io::Result<()> {
    let m = file.metadata()?;
    checked(m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o7777 == mode)
}

fn mkdir(parent: &File, name: &CStr, exclusive: bool) -> io::Result<File> {
    if unsafe { libc::mkdirat(parent.as_raw_fd(), name.as_ptr(), 0o700) } != 0 {
        let e = io::Error::last_os_error();
        if exclusive || e.kind() != io::ErrorKind::AlreadyExists { return Err(e); }
    }
    let dir = child(parent, name, DIR)?;
    private(&dir, 0o700)?;
    parent.sync_all()?;
    Ok(dir)
}

fn store(path: &Path) -> io::Result<File> {
    checked(path.is_absolute() && !path.components().any(|c| c == Component::ParentDir))?;
    let base = path.parent().and_then(Path::parent).ok_or(io::ErrorKind::InvalidInput)?;
    checked(path == base.join("magma/recovery"))?;
    let data = open_without_links(base, DIR)?;
    let m = data.metadata()?;
    checked(m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o022 == 0)?;
    mkdir(&mkdir(&data, c"magma", false)?, c"recovery", false)
}

fn same(a: &Metadata, b: &Metadata) -> bool {
    a.dev() == b.dev() && a.ino() == b.ino()
}

fn matches(mut file: &File, expected: &[u8]) -> io::Result<()> {
    let m = file.metadata()?;
    checked(m.is_file() && m.nlink() == 1 && m.len() == expected.len() as u64)?;
    let mut bytes = vec![0; expected.len()];
    file.read_exact(&mut bytes)?;
    checked(bytes == expected && file.read(&mut [0])? == 0 && file.metadata()?.nlink() == 1)
}

fn record(dir: &File, name: &CStr, bytes: &[u8]) -> io::Result<()> {
    let mut f = child(dir, name, libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL)?;
    private(&f, 0o600)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    dir.sync_all()
}

fn move_new(from: &File, old: &CStr, to: &File, new: &CStr) -> io::Result<()> {
    let result = unsafe {
        libc::renameat2(from.as_raw_fd(), old.as_ptr(), to.as_raw_fd(), new.as_ptr(), libc::RENAME_NOREPLACE)
    };
    if result != 0 { return Err(io::Error::last_os_error()); }
    Ok(())
}

fn identity(dir: &File, name: &CStr) -> io::Result<Metadata> {
    child(dir, name, libc::O_PATH)?.metadata()
}

fn unchanged(path: &Path, handle: &File) -> io::Result<()> {
    checked(same(&open_parent(path)?.metadata()?, &handle.metadata()?))
}

// Only offer retention on the local filesystem family checked on Linux.
// A mount boundary (including a bind mount) is also checked by renameat2.
pub fn available(root: &Path, path: &Path) -> bool {
    let Some(base) = path.parent().and_then(Path::parent) else { return false };
    let (Ok(project), Ok(data)) = (open_parent(root), open_parent(base)) else { return false };
    supported(&project, &data).is_ok()
}

fn supported(project: &File, data: &File) -> io::Result<()> {
    checked(project.metadata()?.dev() == data.metadata()?.dev())?;
    let mut info = std::mem::MaybeUninit::uninit();
    if unsafe { libc::fstatfs(project.as_raw_fd(), info.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    checked(unsafe { info.assume_init() }.f_type == libc::EXT4_SUPER_MAGIC as libc::c_long)
}

pub fn retain(root: &Path, source: &Path, expected: &[u8], path: &Path) -> Undo {
    if !available(root, path) || expected.len() > crate::folder::MAX_FILE as usize { return Undo::Refused; }
    transfer(root, source, expected, path, |_, _| Ok(())).unwrap_or(Undo::Refused)
}

#[derive(Clone, Copy, PartialEq)]
enum Stage { Intent, Move, Verify, Rollback, Finish }

fn transfer(root: &Path, source: &Path, expected: &[u8], path: &Path,
            hook: impl Fn(Stage, &Path) -> io::Result<()>) -> io::Result<Undo> {
    let relative = source.strip_prefix(root).map_err(|_| io::ErrorKind::InvalidInput)?;
    checked(relative.components().all(|c| matches!(c, Component::Normal(_))) && !path.starts_with(root) && !root.starts_with(path))?;
    let parent_path = source.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let name = CString::new(source.file_name().ok_or(io::ErrorKind::InvalidInput)?.as_bytes())?;
    let parent = open_without_links(parent_path, DIR)?;
    let file = child(&parent, &name, libc::O_RDONLY)?;
    matches(&file, expected)?;
    let original = file.metadata()?;
    let project = open_parent(root)?.metadata()?;
    let base = store(path)?;
    checked(original.dev() == project.dev() && original.dev() == base.metadata()?.dev())?;
    file.sync_all()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_err(io::Error::other)?.as_nanos();
    let id = format!("{now}-{}", std::process::id());
    let place = path.join(&id);
    let id = CString::new(id)?;
    let operation = mkdir(&base, &id, true)?;
    // Until the move nothing has left the project: a failure takes back what this attempt wrote,
    // or the store would ask for review with nothing to recover (a bind mount refuses only the move).
    let prepared = (|| -> io::Result<Vec<u8>> {
        checked(root.to_str().is_some() && relative.to_str().is_some())?;
        let intent = serde_json::json!({
            "version": 1, "time_ns": now.to_string(), "root": root, "relative": relative,
            "project": [project.dev(), project.ino()], "file": [original.dev(), original.ino()],
            "sha256": format!("{:x}", Sha256::digest(expected))
        });
        let bytes = serde_json::to_vec(&intent)?;
        hook(Stage::Intent, &place)?;
        record(&operation, c"intent.json", &bytes)?;
        unchanged(&place, &operation)?;
        unchanged(parent_path, &parent)?;
        let current = identity(&parent, &name)?;
        checked(same(&original, &current) && current.nlink() == 1)?;
        hook(Stage::Move, &place)?;
        move_new(&parent, &name, &operation, c"payload")?;
        Ok(bytes)
    })();
    let bytes = match prepared {
        Ok(bytes) => bytes,
        Err(e) => {
            abandon(&base, &id, &operation);
            return Err(e);
        }
    };

    // From here on a failure can mean displacement, even if the source name exists.
    let finish = || -> io::Result<Undo> {
        hook(Stage::Verify, &place)?;
        let pinned = child(&operation, c"payload", libc::O_PATH)?;
        let moved = pinned.metadata()?;
        let verified = same(&original, &moved) && moved.is_file() && {
            let reopened = child(&operation, c"payload", libc::O_RDONLY)?;
            same(&original, &reopened.metadata()?) && matches(&reopened, expected).is_ok()
        };
        unchanged(&place, &operation)?;
        unchanged(parent_path, &parent)?;
        checked(same(&moved, &identity(&operation, c"payload")?))?;
        if !verified {
            hook(Stage::Rollback, &place)?;
            move_new(&operation, c"payload", &parent, &name)?;
            checked(same(&moved, &identity(&parent, &name)?))?;
        }
        hook(Stage::Finish, &place)?;
        parent.sync_all()?;
        operation.sync_all()?;
        if verified {
            let final_entry = identity(&operation, c"payload")?;
            checked(same(&original, &final_entry) && final_entry.nlink() == 1)?;
            checked(final_entry.mtime() == moved.mtime() && final_entry.mtime_nsec() == moved.mtime_nsec())?;
            checked(identity(&parent, &name).is_err_and(|e| e.kind() == io::ErrorKind::NotFound))?;
            record(&operation, c"complete", format!("{:x}", Sha256::digest(&bytes)).as_bytes())?;
            Ok(Undo::Retained(place.display().to_string()))
        } else {
            record(&operation, c"returned", format!("{:x}", Sha256::digest(&bytes)).as_bytes())?;
            Ok(Undo::RolledBack)
        }
    };
    Ok(finish().unwrap_or_else(|_| Undo::Review(place.display().to_string())))
}

/// Remove the intent and the folder of an attempt that moved nothing. Anything else in it stays for review.
fn abandon(base: &File, id: &CStr, operation: &File) {
    let absent = |name: &CStr| identity(operation, name).is_err_and(|e| e.kind() == io::ErrorKind::NotFound);
    if !absent(c"payload") {
        return;
    }
    if !absent(c"intent.json") && unsafe { libc::unlinkat(operation.as_raw_fd(), c"intent.json".as_ptr(), 0) } != 0 {
        return;
    }
    let ours = identity(base, id).and_then(|now| Ok(same(&now, &operation.metadata()?))).unwrap_or(false);
    if ours && unsafe { libc::unlinkat(base.as_raw_fd(), id.as_ptr(), libc::AT_REMOVEDIR) } == 0 {
        let _ = base.sync_all();
    }
}

/// Inspection is advisory. Never use a saved path to open a project or restore a file.
fn inspect(dir: &File) -> io::Result<()> {
    private(dir, 0o700)?;
    let read = |name: &CStr| -> io::Result<Vec<u8>> {
        let f = child(dir, name, libc::O_RDONLY)?;
        private(&f, 0o600)?;
        let m = f.metadata()?;
        checked(m.is_file() && m.nlink() == 1 && m.len() <= 65536)?;
        let mut bytes = vec![];
        f.take(65537).read_to_end(&mut bytes)?;
        checked(bytes.len() <= 65536)?;
        Ok(bytes)
    };
    let bytes = read(c"intent.json")?;
    let intent: serde_json::Value = serde_json::from_slice(&bytes)?;
    checked(intent["version"] == 1)?;
    let digest = format!("{:x}", Sha256::digest(&bytes));
    if read(c"returned").is_ok_and(|v| v == digest.as_bytes()) {
        return checked(identity(dir, c"payload").is_err_and(|e| e.kind() == io::ErrorKind::NotFound));
    }
    checked(read(c"complete")? == digest.as_bytes())?;
    let m = identity(dir, c"payload")?;
    checked(m.is_file() && m.nlink() == 1 && intent["file"] == serde_json::json!([m.dev(), m.ino()]))
}

/// Entries inspected before a store asks for review anyway: about 16 µs each on ext4 (run44).
const INSPECTED: usize = 1024;

pub fn needs_review(path: &Path) -> bool {
    let Ok(store) = open_parent(path) else { return true };
    let Ok(entries) = std::fs::read_dir(format!("/proc/self/fd/{}", store.as_raw_fd())) else { return true };
    for (i, entry) in entries.enumerate() {
        let Ok(entry) = entry else { return true };
        if i >= INSPECTED { return true; }
        let Ok(name) = CString::new(entry.file_name().as_bytes()) else { return true };
        if child(&store, &name, DIR).and_then(|d| inspect(&d)).is_err() { return true; }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::{symlink, PermissionsExt};

    struct Fixture(std::path::PathBuf);

    impl Fixture {
        fn new() -> Self {
            let id = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
            let base = std::env::temp_dir().join(format!("magma-recovery-{}-{id}", std::process::id()));
            fs::create_dir(&base).unwrap();
            fs::set_permissions(&base, fs::Permissions::from_mode(0o700)).unwrap();
            fs::create_dir(base.join("project")).unwrap();
            fs::write(base.join("project/new"), b"mine").unwrap();
            Self(base)
        }

        fn run(&self, hook: impl Fn(Stage, &Path) -> io::Result<()>) -> io::Result<Undo> {
            transfer(&self.0.join("project"), &self.0.join("project/new"), b"mine", &self.0.join("magma/recovery"), hook)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn retained_entry_survives_conflict_and_records_are_checked() {
        let f = Fixture::new();
        let Undo::Retained(place) = f.run(|_, _| Ok(())).unwrap() else { panic!() };
        let dir = Path::new(&place);
        let store = dir.parent().unwrap();
        assert!(!needs_review(store));
        assert_eq!(fs::read(dir.join("payload")).unwrap(), b"mine");
        let project = open_parent(&f.0.join("project")).unwrap();
        let op = open_parent(dir).unwrap();
        fs::write(f.0.join("project/new"), b"other").unwrap();
        assert!(move_new(&op, c"payload", &project, c"new").is_err());
        assert_eq!(fs::read(f.0.join("project/new")).unwrap(), b"other");
        fs::write(dir.join("intent.json"), b"{}").unwrap();
        assert!(needs_review(store));
        move_new(&op, c"payload", &project, c"free").unwrap();
        assert_eq!(fs::read(f.0.join("project/free")).unwrap(), b"mine");
    }

    #[test]
    fn substituted_entries_return_without_following_or_overwriting() {
        for case in ["regular", "rewritten", "link", "directory", "conflict", "interrupted"] {
            let f = Fixture::new();
            let source = f.0.join("project/new");
            let previous = f.0.join("previous");
            let result = f.run(|stage, _| {
                if stage == Stage::Move {
                    if case == "rewritten" {
                        fs::write(&source, b"else")?;
                    } else {
                        fs::rename(&source, &previous)?;
                        match case {
                            "link" => symlink(&previous, &source)?,
                            "directory" => {
                                fs::create_dir(&source)?;
                                fs::write(source.join("child"), b"other")?;
                            }
                            "regular" => fs::write(&source, b"mine")?,
                            _ => fs::write(&source, b"other")?,
                        }
                    }
                }
                if stage == Stage::Rollback {
                    if case == "conflict" { fs::write(&source, b"third")?; }
                    if case == "interrupted" { return Err(io::ErrorKind::Interrupted.into()); }
                }
                Ok(())
            }).unwrap();
            if case != "rewritten" { assert_eq!(fs::read(previous).unwrap(), b"mine"); }
            if matches!(case, "conflict" | "interrupted") {
                let Undo::Review(place) = result else { panic!() };
                assert_eq!(fs::read(Path::new(&place).join("payload")).unwrap(), b"other");
                assert!(needs_review(&f.0.join("magma/recovery")));
                if case == "conflict" { assert_eq!(fs::read(source).unwrap(), b"third"); }
            } else {
                assert_eq!(result, Undo::RolledBack);
                assert!(!needs_review(&f.0.join("magma/recovery")));
                match case {
                    "link" => assert!(source.is_symlink()),
                    "directory" => assert_eq!(fs::read(source.join("child")).unwrap(), b"other"),
                    "rewritten" => assert_eq!(fs::read(source).unwrap(), b"else"),
                    _ => assert_eq!(fs::read(source).unwrap(), b"mine"),
                }
            }
        }
    }

    #[test]
    fn recovery_after_process_exit() {
        const CHILD: &str = "MAGMA_RECOVERY_TEST_CHILD";
        if let Some(case) = std::env::var_os(CHILD) {
            let root = std::env::current_dir().unwrap();
            let source = root.join("project/new");
            transfer(&root.join("project"), &source, b"mine", &root.join("magma/recovery"), |at, _| {
                if at == Stage::Move && case == "swap" {
                    fs::rename(&source, root.join("previous"))?;
                    fs::write(&source, b"other")?;
                }
                if at == Stage::Verify { std::process::exit(42); }
                Ok(())
            }).unwrap();
            panic!("did not reach the interruption");
        }
        for case in ["normal", "swap"] {
            let f = Fixture::new();
            let status = std::process::Command::new(crate::platform::program_file().unwrap())
                .arg("recovery_after_process_exit").env(CHILD, case).current_dir(&f.0).status().unwrap();
            assert_eq!(status.code(), Some(42));
            let store = f.0.join("magma/recovery");
            assert!(super::super::recovery_folder(&store) && needs_review(&store));
            let op = fs::read_dir(store).unwrap().next().unwrap().unwrap().path();
            assert!(op.join("intent.json").is_file());
            assert_eq!(fs::read_to_string(op.join("payload")).unwrap(), if case == "swap" { "other" } else { "mine" });
        }
    }

    #[test]
    fn recovery_refuses_cross_device_and_unsafe_stores() {
        let f = Fixture::new();
        let other = Path::new("/dev/shm");
        if other.metadata().is_ok_and(|m| m.dev() != f.0.metadata().unwrap().dev()) {
            assert!(!available(&f.0, &other.join("magma/recovery")));
        }
        fs::create_dir(f.0.join("magma")).unwrap();
        fs::set_permissions(f.0.join("magma"), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(f.run(|_, _| Ok(())).is_err());
        assert_eq!(fs::read(f.0.join("project/new")).unwrap(), b"mine");
    }

    #[test]
    fn failures_before_and_after_the_move_are_distinct() {
        for stage in [Stage::Intent, Stage::Move, Stage::Verify, Stage::Finish] {
            let f = Fixture::new();
            let result = f.run(|at, _| {
                if at == stage {
                    let code = if at == Stage::Move { libc::EOPNOTSUPP } else { libc::ENOSPC };
                    return Err(io::Error::from_raw_os_error(code));
                }
                Ok(())
            });
            if matches!(stage, Stage::Intent | Stage::Move) {
                assert!(result.is_err());
                assert_eq!(fs::read(f.0.join("project/new")).unwrap(), b"mine");
                // Nothing moved: nothing left to review (F15).
                let store = f.0.join("magma/recovery");
                assert_eq!(fs::read_dir(&store).unwrap().count(), 0);
                assert!(!needs_review(&store) && !super::super::recovery_folder(&store));
            } else {
                let Undo::Review(place) = result.unwrap() else { panic!() };
                assert_eq!(fs::read(Path::new(&place).join("payload")).unwrap(), b"mine");
                assert!(needs_review(&f.0.join("magma/recovery")));
            }
        }
        let f = Fixture::new();
        assert!(f.run(|at, dir| {
            if at == Stage::Move { fs::write(dir.join("payload"), b"taken")?; }
            Ok(())
        }).is_err());
        assert_eq!(fs::read(f.0.join("project/new")).unwrap(), b"mine");
        // A payload that is not ours stays, with its intent, for review.
        let store = f.0.join("magma/recovery");
        let op = fs::read_dir(&store).unwrap().next().unwrap().unwrap().path();
        assert_eq!(fs::read(op.join("payload")).unwrap(), b"taken");
        assert!(op.join("intent.json").is_file() && needs_review(&store));
        let f = Fixture::new();
        symlink(f.0.join("project"), f.0.join("magma")).unwrap();
        assert!(f.run(|_, _| Ok(())).is_err());
        assert!(!f.0.join("project/recovery").exists());
    }

    #[test]
    fn many_complete_entries_need_no_review() {
        // Nothing is purged, so a store grows with every undone creation (F17: 129 asked for review).
        let f = Fixture::new();
        let store = f.0.join("magma/recovery");
        for _ in 0..130 {
            fs::write(f.0.join("project/new"), b"mine").unwrap();
            assert!(matches!(f.run(|_, _| Ok(())).unwrap(), Undo::Retained(_)));
        }
        assert_eq!(fs::read_dir(&store).unwrap().count(), 130);
        assert!(!needs_review(&store));
        fs::create_dir(store.join("empty")).unwrap();
        assert!(needs_review(&store));
    }
}
