//! Write an unnamed file, then exchange it with the checked project entry.
//! Never truncate the original or unlink a project filename.
use std::ffi::{CStr, CString};
use std::fs::{File, Metadata};
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use crate::platform::{Carry, NotCopied, NotSaved, Publication, MAX_PROVENANCE};
use std::path::Path;

fn check(ok: bool) -> io::Result<()> {
    ok.then_some(()).ok_or_else(|| io::ErrorKind::PermissionDenied.into())
}

fn syscall(status: i32) -> io::Result<()> {
    if status < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn open_at(dir: &File, name: &CStr, flags: i32) -> io::Result<File> {
    let fd = unsafe {
        libc::openat(dir.as_raw_fd(), name.as_ptr(), flags | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o600 as libc::mode_t)
    };
    syscall(fd)?;
    Ok(unsafe { File::from_raw_fd(fd) })
}

fn same(dir: &File, name: &CStr, expected: &Metadata) -> io::Result<bool> {
    let m = open_at(dir, name, libc::O_PATH)?.metadata()?;
    Ok(m.dev() == expected.dev() && m.ino() == expected.ino())
}

/// Isolate the completed part before hashing. A new entry at the public part
/// name cannot be published, discarded or overwritten by rollback.
pub fn publish_download<E: From<io::Error>>(
    part: &Path, dest: &Path, verify: impl FnOnce(&File) -> Result<Publication, E>,
) -> Result<bool, E> {
    let dest = std::path::absolute(dest)?;
    let invalid = || io::Error::from(io::ErrorKind::InvalidInput);
    let name = |p: &Path| CString::new(p.file_name().ok_or_else(invalid)?.as_bytes()).map_err(io::Error::from);
    let dir = super::open_parent(&dest.parent().ok_or_else(invalid)?.canonicalize()?)?;
    let source = name(part)?;
    let target = name(&dest)?;
    let file = open_at(&dir, &source, libc::O_RDONLY | libc::O_NONBLOCK)?;
    let original = file.metadata()?;
    check(original.is_file() && original.nlink() == 1)?;
    let temp = CString::new(super::super::staging_name()).map_err(io::Error::from)?;
    syscall(unsafe { libc::mkdirat(dir.as_raw_fd(), temp.as_ptr(), 0o700) })?;
    let stage = open_at(&dir, &temp, libc::O_RDONLY | libc::O_DIRECTORY)?;
    let private = stage.metadata()?;
    check(private.uid() == unsafe { libc::geteuid() } && private.mode() & 0o777 == 0o700)?;
    let move_entry = |from: &File, old: &CStr, to: &File, new: &CStr, flags| {
        syscall(unsafe { libc::renameat2(from.as_raw_fd(), old.as_ptr(), to.as_raw_fd(), new.as_ptr(), flags) })
    };
    let entry = c"entry";
    let publish = || -> Result<bool, E> {
        check(same(&stage, entry, &original)?)?;
        let before = file.metadata()?;
        let action = verify(&file)?;
        let after = file.metadata()?;
        check(after.nlink() == 1 && before.len() == after.len()
            && before.ctime() == after.ctime() && before.ctime_nsec() == after.ctime_nsec()
            && before.modified()? == after.modified()? && same(&stage, entry, &original)?)?;
        if matches!(action, Publication::Discard) {
            syscall(unsafe { libc::unlinkat(stage.as_raw_fd(), entry.as_ptr(), 0) })?;
            Ok(false)
        } else {
            let flags = if matches!(action, Publication::Create) { libc::RENAME_NOREPLACE } else { 0 };
            move_entry(&stage, entry, &dir, &target, flags)?;
            Ok(true)
        }
    };
    let result = match move_entry(&dir, &source, &stage, entry, libc::RENAME_NOREPLACE) {
        Ok(()) => {
            let result = publish();
            if result.is_err() {
                let _ = move_entry(&stage, entry, &dir, &source, libc::RENAME_NOREPLACE);
            }
            result
        }
        Err(e) => Err(e.into()),
    };
    if same(&dir, &temp, &private).unwrap_or(false) {
        unsafe { libc::unlinkat(dir.as_raw_fd(), temp.as_ptr(), libc::AT_REMOVEDIR); }
    }
    result
}

fn exchange(dir: &File, name: &CStr, stage: &File) -> io::Result<()> {
    syscall(unsafe {
        libc::renameat2(dir.as_raw_fd(), name.as_ptr(), stage.as_raw_fd(), c"entry".as_ptr(), libc::RENAME_EXCHANGE)
    })
}

const ORIGIN: &CStr = c"user.xdg.origin.url";
/// Not carried and never a reason to refuse: the copy gets its own label and its own, narrower access.
const OWN_TO_EACH_FILE: [&[u8]; 2] = [b"security.selinux", b"system.posix_acl_access"];

/// The names of the extended attributes, bounded.
fn attribute_names(file: &File) -> Result<Vec<Vec<u8>>, NotCopied> {
    let mut list = vec![0u8; 16 << 10];
    let len = unsafe { libc::flistxattr(file.as_raw_fd(), list.as_mut_ptr().cast(), list.len()) };
    if len < 0 {
        // ERANGE: more names than an ordinary text file has.
        return Err(if io::Error::last_os_error().raw_os_error() == Some(libc::ERANGE) { NotCopied::Metadata } else { NotCopied::Failed });
    }
    list.truncate(len as usize);
    Ok(list.split(|b| *b == 0).filter(|n| !n.is_empty()).map(<[u8]>::to_vec).collect())
}

fn origin(file: &File) -> Result<Vec<u8>, NotCopied> {
    let mut value = vec![0u8; MAX_PROVENANCE + 1];
    let len = unsafe { libc::fgetxattr(file.as_raw_fd(), ORIGIN.as_ptr(), value.as_mut_ptr().cast(), value.len()) };
    if len < 0 {
        return Err(if io::Error::last_os_error().raw_os_error() == Some(libc::ERANGE) { NotCopied::Metadata } else { NotCopied::Failed });
    }
    if len as usize > MAX_PROVENANCE {
        return Err(NotCopied::Metadata);
    }
    value.truncate(len as usize);
    Ok(value)
}

fn not_saved(e: NotCopied) -> NotSaved {
    if e == NotCopied::Metadata { NotSaved::Metadata } else { NotSaved::Failed }
}

/// What a replacement keeps: the origin URL. Any other attribute, ACL or label refuses it (R12).
fn kept_by_replacement(file: &File) -> Result<Option<Vec<u8>>, NotSaved> {
    let mut mark = None;
    for name in attribute_names(file).map_err(not_saved)? {
        if name != ORIGIN.to_bytes() {
            return Err(NotSaved::Metadata);
        }
        mark = Some(origin(file).map_err(not_saved)?);
    }
    Ok(mark)
}

/// Put the origin URL on a file and read it back.
fn set_origin(file: &File, mark: &[u8]) -> Result<(), NotCopied> {
    syscall(unsafe { libc::fsetxattr(file.as_raw_fd(), ORIGIN.as_ptr(), mark.as_ptr().cast(), mark.len(), 0) })
        .map_err(|_| NotCopied::Metadata)?;
    if origin(file).ok().as_deref() != Some(mark) {
        return Err(NotCopied::Failed);
    }
    Ok(())
}

/// What a copy of this open file keeps. Any other attribute refuses the copy.
pub fn copy_carry(original: &File) -> Result<Carry, NotCopied> {
    let mut carry = Carry::default();
    for name in attribute_names(original)? {
        if name == ORIGIN.to_bytes() {
            carry.provenance = Some(origin(original)?);
        } else if !OWN_TO_EACH_FILE.contains(&name.as_slice()) {
            return Err(NotCopied::Metadata);
        }
    }
    Ok(carry)
}

/// A new file at `path` that only the user can open, complete before it has that name, never over another entry.
pub fn create_private(path: &Path, bytes: &[u8], carry: &Carry) -> Result<(), NotCopied> {
    use std::os::unix::fs::{FileExt, PermissionsExt};
    let parent = path.parent().ok_or(NotCopied::Name)?;
    let dir = super::open_without_links(parent, libc::O_DIRECTORY | libc::O_RDONLY)?;
    let name = CString::new(path.file_name().ok_or(NotCopied::Name)?.as_bytes()).map_err(|_| NotCopied::Name)?;
    // Without an unnamed file there is no private, complete-before-named route: refuse.
    let mut new = open_at(&dir, c".", libc::O_RDWR | libc::O_TMPFILE).map_err(|e| match e.raw_os_error() {
        Some(libc::EOPNOTSUPP | libc::EISDIR | libc::EINVAL) => NotCopied::Unsafe,
        _ => NotCopied::Failed,
    })?;
    new.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    let fresh = new.metadata()?;
    // With an ACL the group bits are its mask, so 0600 also leaves named entries without access.
    if fresh.uid() != unsafe { libc::geteuid() } || fresh.mode() & 0o7777 != 0o600 {
        return Err(NotCopied::Unsafe);
    }
    if attribute_names(&new)?.iter().any(|n| !OWN_TO_EACH_FILE.contains(&n.as_slice())) {
        return Err(NotCopied::Unsafe);
    }
    if let Some(mark) = &carry.provenance {
        set_origin(&new, mark)?;
    }
    new.write_all(bytes)?;
    new.sync_all()?;
    let mut written = vec![0u8; bytes.len()];
    new.read_exact_at(&mut written, 0)?;
    if written != bytes || new.metadata()?.len() != bytes.len() as u64 {
        return Err(NotCopied::Failed);
    }
    #[cfg(test)]
    if !super::super::copy_hooks::passes(&super::super::copy_hooks::BEFORE_PUBLISH) {
        return Err(NotCopied::Failed);
    }
    // An unpublished unnamed file disappears with its descriptor: nothing to clean up on failure.
    let from = CString::new(format!("/proc/self/fd/{}", new.as_raw_fd())).map_err(io::Error::from)?;
    if unsafe { libc::linkat(libc::AT_FDCWD, from.as_ptr(), dir.as_raw_fd(), name.as_ptr(), libc::AT_SYMLINK_FOLLOW) } != 0 {
        return Err(match io::Error::last_os_error().raw_os_error() {
            Some(libc::EEXIST) => NotCopied::Collision,
            _ => NotCopied::Failed,
        });
    }
    let checked = || -> io::Result<bool> {
        #[cfg(test)]
        if !super::super::copy_hooks::passes(&super::super::copy_hooks::AFTER_PUBLISH) {
            return Ok(false);
        }
        dir.sync_all()?;
        same(&dir, &name, &fresh)
    };
    match checked() {
        Ok(true) => Ok(()),
        _ => Err(NotCopied::Uncertain),
    }
}

pub fn replace_checked(path: &Path, old: &File, bytes: &[u8], verify: impl FnOnce() -> Result<(), NotSaved>) -> Result<(), NotSaved> {
    let parent = path.parent().ok_or(NotSaved::Failed)?;
    let dir = super::open_without_links(parent, libc::O_DIRECTORY | libc::O_RDONLY)?;
    let name = CString::new(path.file_name().ok_or(NotSaved::Failed)?.as_bytes()).map_err(io::Error::from)?;
    let original = old.metadata()?;
    let mut new = open_at(&dir, c".", libc::O_RDWR | libc::O_TMPFILE)?;
    let fresh = new.metadata()?;
    // Do not discard ACLs, extended attributes, ownership or special permissions.
    if original.uid() != fresh.uid() || original.gid() != fresh.gid() || original.mode() & 0o7000 != 0 {
        return Err(NotSaved::Access);
    }
    // Keep the origin URL; refuse any other attribute, ACL or label rather than drop it.
    let mark = kept_by_replacement(old)?;
    // Nothing inherited on the fresh file either: an ACL or label there would change access.
    if !attribute_names(&new).map_err(not_saved)?.is_empty() {
        return Err(NotSaved::Metadata);
    }
    // The unnamed file is 0600 and unreachable until published: the mark goes on before the data.
    if let Some(mark) = &mark {
        set_origin(&new, mark).map_err(not_saved)?;
    }
    new.write_all(bytes)?;
    new.set_permissions(original.permissions())?;
    new.sync_all()?;
    let temp = CString::new(super::super::staging_name()).map_err(io::Error::from)?;
    syscall(unsafe { libc::mkdirat(dir.as_raw_fd(), temp.as_ptr(), 0o700) })?;
    let stage = open_at(&dir, &temp, libc::O_RDONLY | libc::O_DIRECTORY)?;
    let private = stage.metadata()?;
    check(private.uid() == unsafe { libc::geteuid() } && private.mode() & 0o777 == 0o700)?;
    let publish = || {
        let from = CString::new(format!("/proc/self/fd/{}", new.as_raw_fd())).map_err(io::Error::from)?;
        syscall(unsafe {
            libc::linkat(libc::AT_FDCWD, from.as_ptr(), stage.as_raw_fd(), c"entry".as_ptr(), libc::AT_SYMLINK_FOLLOW)
        })?;
        let ready = || {
            check(same(&dir, &name, &original)? && same(&stage, c"entry", &fresh)?)?;
            verify()?;
            // A mark added, changed or removed meanwhile would be lost or outdated: like any other change by somebody else.
            if kept_by_replacement(old).ok().as_ref() != Some(&mark) {
                return Err(NotSaved::Changed);
            }
            let names = attribute_names(&new).map_err(not_saved)?;
            if names != mark.iter().map(|_| ORIGIN.to_bytes().to_vec()).collect::<Vec<_>>() || origin(&new).ok() != mark {
                return Err(NotSaved::Failed);
            }
            exchange(&dir, &name, &stage).map_err(NotSaved::from)
        };
        if let Err(e) = ready() {
            if !same(&stage, c"entry", &fresh).unwrap_or(false)
                || unsafe { libc::unlinkat(stage.as_raw_fd(), c"entry".as_ptr(), 0) } != 0
            {
                return Err(NotSaved::Uncertain);
            }
            return Err(e);
        }
        // The source may have been substituted just before the exchange. Restore
        // it if our new file is still in place. Otherwise retain both for review.
        let finish = || {
            check(same(&dir, &name, &fresh)?)?;
            let displaced = open_at(&stage, c"entry", libc::O_PATH)?.metadata()?;
            let expected = displaced.dev() == original.dev() && displaced.ino() == original.ino()
                && displaced.mtime() == original.mtime() && displaced.mtime_nsec() == original.mtime_nsec()
                && displaced.len() == original.len();
            if !expected {
                exchange(&dir, &name, &stage)?;
            }
            dir.sync_all()?;
            check(same(&stage, c"entry", if expected { &original } else { &fresh })?)?;
            syscall(unsafe { libc::unlinkat(stage.as_raw_fd(), c"entry".as_ptr(), 0) })?;
            Ok::<_, io::Error>(expected)
        };
        if !finish().map_err(|_| NotSaved::Uncertain)? {
            return Err(NotSaved::Changed);
        }
        Ok(())
    };
    let result = publish();
    if !same(&dir, &temp, &private).unwrap_or(false)
        || unsafe { libc::unlinkat(dir.as_raw_fd(), temp.as_ptr(), libc::AT_REMOVEDIR) } != 0
    {
        return Err(NotSaved::Uncertain);
    }
    result
}
