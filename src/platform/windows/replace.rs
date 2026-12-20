//! Rename only the handles we own. A late hard link keeps pointing at the old bytes.
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::AsRawHandle;
use crate::platform::{Carry, NotCopied, NotSaved, Publication};
use std::path::Path;
use windows_sys::Win32::Storage::FileSystem::*;

pub(super) fn rename(file: &File, dir: &File, name: &OsStr) -> io::Result<()> {
    rename_handle(file, dir, name, false)
}

fn rename_handle(file: &File, dir: &File, name: &OsStr, replace: bool) -> io::Result<()> {
    use windows_sys::Wdk::Storage::FileSystem::{NtSetInformationFile, FileRenameInformation, FILE_RENAME_INFORMATION};
    use windows_sys::Win32::Foundation::RtlNtStatusToDosError;
    let wide: Vec<u16> = name.encode_wide().collect();
    let bytes = wide.len() * 2;
    let len = std::mem::size_of::<FILE_RENAME_INFORMATION>() + bytes;
    let mut buffer = vec![0usize; len.div_ceil(std::mem::size_of::<usize>())];
    let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
    let mut status = std::mem::MaybeUninit::uninit();
    // Only downloads replace an existing destination. Project edits and rollback never do.
    let result = unsafe {
        (*info).Anonymous.ReplaceIfExists = replace.into();
        (*info).RootDirectory = dir.as_raw_handle();
        (*info).FileNameLength = bytes as u32;
        std::ptr::copy_nonoverlapping(wide.as_ptr(), std::ptr::addr_of_mut!((*info).FileName).cast(), wide.len());
        NtSetInformationFile(file.as_raw_handle(), status.as_mut_ptr(), info.cast(), len as u32, FileRenameInformation)
    };
    if result < 0 {
        return Err(io::Error::from_raw_os_error(unsafe { RtlNtStatusToDosError(result) } as i32));
    }
    Ok(())
}

/// Exclude writes and renames from the first read through publication or discard.
pub fn publish_download<E: From<io::Error>>(
    part: &Path, dest: &Path, verify: impl FnOnce(&File) -> Result<Publication, E>,
) -> Result<bool, E> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    let dest = std::path::absolute(dest)?;
    let parent = dest.parent().ok_or(io::Error::from(io::ErrorKind::InvalidInput))?.canonicalize()?;
    let dir = super::open_parent(&parent)?;
    let path = parent.join(part.file_name().ok_or(io::Error::from(io::ErrorKind::InvalidInput))?);
    let file = File::options().access_mode(FILE_GENERIC_READ | DELETE)
        .share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(&path)?;
    let file = super::check_path(file, &path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 || !super::single_link(&file)? {
        return Err(io::Error::from(io::ErrorKind::PermissionDenied).into());
    }
    let action = verify(&file)?;
    if matches!(action, Publication::Discard) {
        super::discard(&file)?;
        Ok(false)
    } else {
        let name = dest.file_name().ok_or(io::Error::from(io::ErrorKind::InvalidInput))?;
        rename_handle(&file, &dir, name, matches!(action, Publication::Replace))?;
        Ok(true)
    }
}

fn security(file: &File) -> io::Result<Vec<u8>> {
    use windows_sys::Win32::Security::*;
    let requested = OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    let mut size = 0;
    unsafe { GetKernelObjectSecurity(file.as_raw_handle(), requested, std::ptr::null_mut(), 0, &mut size) };
    let mut bytes = vec![0u8; size as usize];
    if size == 0 || unsafe { GetKernelObjectSecurity(file.as_raw_handle(), requested, bytes.as_mut_ptr().cast(), size, &mut size) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(bytes)
}

/// What a replacement keeps: the indexing exclusion and the Zone.Identifier. Any other attribute or stream refuses it.
fn kept_by_replacement(file: &File) -> Result<(u32, Option<Vec<u8>>), NotSaved> {
    let attrs = file.metadata()?.file_attributes();
    if attrs & !(FILE_ATTRIBUTE_NORMAL | FILE_ATTRIBUTE_ARCHIVE | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED) != 0 {
        return Err(NotSaved::Attributes);
    }
    // A replacement must not silently discard additional data streams.
    let zone = zone_only(file).map_err(|e| if e == NotCopied::Metadata { NotSaved::Metadata } else { NotSaved::Failed })?;
    Ok((attrs & FILE_ATTRIBUTE_NOT_CONTENT_INDEXED, zone))
}

fn check_indexing(file: &File, expected: u32) -> io::Result<()> {
    if file.metadata()?.file_attributes() & FILE_ATTRIBUTE_NOT_CONTENT_INDEXED != expected {
        return Err(io::ErrorKind::Unsupported.into());
    }
    Ok(())
}

// The staging file may inherit the opposite setting. Match it before writing any content.
fn set_indexing(file: &File, expected: u32) -> io::Result<()> {
    let attrs = file.metadata()?.file_attributes();
    if attrs & FILE_ATTRIBUTE_NOT_CONTENT_INDEXED == expected {
        return Ok(());
    }
    let updated = (attrs & !(FILE_ATTRIBUTE_NORMAL | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED)) | expected;
    // Zero timestamps leave them unchanged. Zero attributes would leave the old flag in place.
    let info = FILE_BASIC_INFO {
        CreationTime: 0, LastAccessTime: 0, LastWriteTime: 0, ChangeTime: 0,
        FileAttributes: if updated == 0 { FILE_ATTRIBUTE_NORMAL } else { updated },
    };
    let ok = unsafe {
        SetFileInformationByHandle(file.as_raw_handle(), FileBasicInfo,
            std::ptr::from_ref(&info).cast(), std::mem::size_of_val(&info) as u32)
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    check_indexing(file, expected)
}

/// The current user's SID, from the process token.
fn token_user() -> io::Result<Vec<u64>> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::Security::*;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut token = std::ptr::null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut size = 0;
    unsafe { GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut size) };
    let mut info = vec![0u64; (size as usize).div_ceil(8)];
    let ok = size != 0 && unsafe { GetTokenInformation(token, TokenUser, info.as_mut_ptr().cast(), size, &mut size) } != 0;
    let result = if ok {
        let sid = unsafe { (*info.as_ptr().cast::<TOKEN_USER>()).User.Sid };
        let len = unsafe { GetLengthSid(sid) };
        let mut copy = vec![0u64; (len as usize).div_ceil(8)];
        if unsafe { CopySid(len, copy.as_mut_ptr().cast(), sid) } == 0 { Err(io::Error::last_os_error()) } else { Ok(copy) }
    } else {
        Err(io::Error::last_os_error())
    };
    unsafe { CloseHandle(token) };
    result
}

/// Owner = the user, a protected DACL with one entry: full access for the user. Nothing inherited.
struct Private {
    descriptor: Box<windows_sys::Win32::Security::SECURITY_DESCRIPTOR>,
    _acl: Vec<u64>,
}

impl Private {
    fn new(user: &[u64]) -> io::Result<Self> {
        use windows_sys::Win32::Security::*;
        let sid = user.as_ptr() as PSID;
        let mut acl = vec![0u64; 64];
        let size = (acl.len() * 8) as u32;
        let mut descriptor: Box<SECURITY_DESCRIPTOR> = Box::new(unsafe { std::mem::zeroed() });
        let sd = std::ptr::from_mut(&mut *descriptor).cast();
        let ok = unsafe {
            InitializeAcl(acl.as_mut_ptr().cast(), size, ACL_REVISION) != 0
                && AddAccessAllowedAceEx(acl.as_mut_ptr().cast(), ACL_REVISION, 0, FILE_ALL_ACCESS, sid) != 0
                && InitializeSecurityDescriptor(sd, 1) != 0
                && SetSecurityDescriptorOwner(sd, sid, 0) != 0
                && SetSecurityDescriptorDacl(sd, 1, acl.as_mut_ptr().cast(), 0) != 0
                && SetSecurityDescriptorControl(sd, SE_DACL_PROTECTED, SE_DACL_PROTECTED) != 0
        };
        if !ok {
            return Err(io::Error::last_os_error());
        }
        Ok(Private { descriptor, _acl: acl })
    }
}

/// FILE_CREATE relative to `parent`. With `private`, the security descriptor applies from creation.
fn create_at(parent: &File, name: &OsStr, private: Option<&Private>, access: u32, share: u32, disposition: u32) -> io::Result<File> {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
    use windows_sys::Wdk::Storage::FileSystem::{NtCreateFile, FILE_NON_DIRECTORY_FILE, FILE_SYNCHRONOUS_IO_NONALERT};
    use windows_sys::Win32::Foundation::{RtlNtStatusToDosError, UNICODE_STRING};
    use windows_sys::Win32::System::Kernel::{OBJ_CASE_INSENSITIVE, OBJ_DONT_REPARSE};
    let mut wide: Vec<u16> = name.encode_wide().collect();
    let len = u16::try_from(wide.len() * 2).map_err(|_| io::ErrorKind::InvalidInput)?;
    let name = UNICODE_STRING { Length: len, MaximumLength: len, Buffer: wide.as_mut_ptr() };
    let attrs = OBJECT_ATTRIBUTES {
        Length: std::mem::size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: parent.as_raw_handle(),
        ObjectName: &name,
        Attributes: (OBJ_CASE_INSENSITIVE | OBJ_DONT_REPARSE) as u32,
        SecurityDescriptor: private.map_or(std::ptr::null_mut(), |p| std::ptr::from_ref(&*p.descriptor).cast_mut().cast()),
        SecurityQualityOfService: std::ptr::null_mut(),
    };
    let mut handle = std::ptr::null_mut();
    let mut io = std::mem::MaybeUninit::uninit();
    // The parent, the name and the descriptor stay alive through this synchronous call.
    let status = unsafe {
        NtCreateFile(&mut handle, access | SYNCHRONIZE, &attrs, io.as_mut_ptr(), std::ptr::null(), FILE_ATTRIBUTE_NORMAL,
            share, disposition, FILE_NON_DIRECTORY_FILE | FILE_SYNCHRONOUS_IO_NONALERT, std::ptr::null(), 0)
    };
    if status < 0 {
        return Err(io::Error::from_raw_os_error(unsafe { RtlNtStatusToDosError(status) } as i32));
    }
    Ok(unsafe { File::from_raw_handle(handle) })
}

/// Exactly what `Private` sets: owner = user, protected, one non-inherited full-access entry for the user.
fn only_user(file: &File, user: &[u64]) -> io::Result<bool> {
    use windows_sys::Win32::Security::*;
    let requested = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    let mut size = 0;
    unsafe { GetKernelObjectSecurity(file.as_raw_handle(), requested, std::ptr::null_mut(), 0, &mut size) };
    let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
    if size == 0 || unsafe { GetKernelObjectSecurity(file.as_raw_handle(), requested, buffer.as_mut_ptr().cast(), size, &mut size) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let sd = buffer.as_mut_ptr().cast();
    let sid = user.as_ptr() as PSID;
    unsafe {
        let (mut control, mut revision) = (0, 0);
        let (mut owner, mut defaulted) = (std::ptr::null_mut(), 0);
        let (mut present, mut acl, mut dacl_defaulted) = (0, std::ptr::null_mut(), 0);
        if GetSecurityDescriptorControl(sd, &mut control, &mut revision) == 0
            || GetSecurityDescriptorOwner(sd, &mut owner, &mut defaulted) == 0
            || GetSecurityDescriptorDacl(sd, &mut present, &mut acl, &mut dacl_defaulted) == 0
        {
            return Err(io::Error::last_os_error());
        }
        if control & SE_DACL_PROTECTED == 0 || owner.is_null() || EqualSid(owner, sid) == 0 || present == 0 || acl.is_null() {
            return Ok(false);
        }
        let mut info: ACL_SIZE_INFORMATION = std::mem::zeroed();
        if GetAclInformation(acl, std::ptr::from_mut(&mut info).cast(), std::mem::size_of_val(&info) as u32, AclSizeInformation) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut ace = std::ptr::null_mut();
        if info.AceCount != 1 || GetAce(acl, 0, &mut ace) == 0 {
            return Ok(false);
        }
        let entry = &*ace.cast::<ACCESS_ALLOWED_ACE>();
        Ok(entry.Header.AceType == 0 && entry.Header.AceFlags == 0 && entry.Mask == FILE_ALL_ACCESS
            && EqualSid(std::ptr::addr_of!(entry.SidStart).cast_mut().cast(), sid) != 0)
    }
}

const ZONE: &str = ":Zone.Identifier";

/// The names of all data streams, bounded.
fn streams(file: &File) -> Result<Vec<String>, NotCopied> {
    let mut buffer = [0u64; 512];
    if unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), FileStreamInfo, buffer.as_mut_ptr().cast(), std::mem::size_of_val(&buffer) as u32) } == 0 {
        // More streams than fit here are not an ordinary text file. Any other failure says nothing about the file.
        let more = io::Error::last_os_error().raw_os_error() == Some(windows_sys::Win32::Foundation::ERROR_MORE_DATA as i32);
        return Err(if more { NotCopied::Metadata } else { NotCopied::Failed });
    }
    let bytes: &[u8] = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast(), std::mem::size_of_val(&buffer)) };
    let (mut names, mut at) = (vec![], 0usize);
    loop {
        let start = std::mem::offset_of!(FILE_STREAM_INFO, StreamName);
        let header = bytes.get(at..at + start).ok_or(NotCopied::Failed)?;
        let next = u32::from_le_bytes(header[0..4].try_into().unwrap()) as usize;
        let len = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
        let raw = bytes.get(at + start..at + start + len).ok_or(NotCopied::Failed)?;
        let wide: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        names.push(String::from_utf16_lossy(&wide));
        if next == 0 {
            return Ok(names);
        }
        at += next;
    }
}

fn read_bounded(file: &File) -> Result<Vec<u8>, NotCopied> {
    use std::io::Read;
    let mut bytes = Vec::new();
    file.take(super::super::MAX_PROVENANCE as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > super::super::MAX_PROVENANCE {
        return Err(NotCopied::Metadata);
    }
    Ok(bytes)
}

/// What a copy of this open file keeps. Anything else attached to it refuses the copy.
pub fn copy_carry(original: &File) -> Result<Carry, NotCopied> {
    let attrs = original.metadata()?.file_attributes();
    if attrs & !(FILE_ATTRIBUTE_NORMAL | FILE_ATTRIBUTE_ARCHIVE | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED) != 0 {
        return Err(NotCopied::Metadata);
    }
    Ok(Carry { unindexed: attrs & FILE_ATTRIBUTE_NOT_CONTENT_INDEXED != 0, provenance: zone_only(original)? })
}

/// The Zone.Identifier of a file whose only other stream is its data, as opaque bytes. Any other stream: Metadata.
fn zone_only(file: &File) -> Result<Option<Vec<u8>>, NotCopied> {
    let mut zone = None;
    for name in streams(file)? {
        match name.as_str() {
            "::$DATA" => (),
            ":Zone.Identifier:$DATA" => {
                let stream = create_at(file, OsStr::new(ZONE), None, FILE_GENERIC_READ,
                    FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, windows_sys::Wdk::Storage::FileSystem::FILE_OPEN)?;
                zone = Some(read_bounded(&stream)?);
            }
            _ => return Err(NotCopied::Metadata),
        }
    }
    Ok(zone)
}

/// Write the mark on a staged file before its data, and read it back.
fn write_zone(file: &File, mark: &[u8]) -> Result<(), NotCopied> {
    use std::io::Seek;
    use windows_sys::Wdk::Storage::FileSystem::FILE_CREATE;
    // The stream shares the file's security: it is as private as the file already is.
    let all = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    let mut stream = create_at(file, OsStr::new(ZONE), None, FILE_GENERIC_READ | FILE_GENERIC_WRITE, all, FILE_CREATE)?;
    stream.write_all(mark)?;
    stream.sync_all()?;
    stream.rewind()?;
    if read_bounded(&stream)? != mark {
        return Err(NotCopied::Failed);
    }
    Ok(())
}

/// The streams a file has once its mark is written: its data, and the mark if there is one.
fn streams_with(zone: &Option<Vec<u8>>) -> &'static [&'static str] {
    if zone.is_some() { &["::$DATA", ":Zone.Identifier:$DATA"] } else { &["::$DATA"] }
}

/// A new file at `path` that only the user can open, complete before it has that name, never over another entry.
pub fn create_private(path: &Path, bytes: &[u8], carry: &Carry) -> Result<(), NotCopied> {
    use std::io::{Read, Seek};
    use windows_sys::Wdk::Storage::FileSystem::FILE_CREATE;
    let dir = super::open_parent(path.parent().ok_or(NotCopied::Name)?)?;
    let name = path.file_name().ok_or(NotCopied::Name)?;
    let user = token_user()?;
    let private = Private::new(&user)?;
    let temp = super::super::staging_name();
    let access = FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE;
    let mut new = create_at(&dir, OsStr::new(&temp), Some(&private), access, 0, FILE_CREATE)?;
    let staged = |new: &mut File| -> Result<(), NotCopied> {
        if !only_user(new, &user)? {
            return Err(NotCopied::Unsafe);
        }
        // The parent may have added the flag already: never clear it on a copy.
        if carry.unindexed {
            set_indexing(new, FILE_ATTRIBUTE_NOT_CONTENT_INDEXED).map_err(|_| NotCopied::Unsafe)?;
        }
        if let Some(mark) = &carry.provenance {
            write_zone(new, mark).map_err(|_| NotCopied::Failed)?;
        }
        new.write_all(bytes)?;
        new.sync_all()?;
        new.rewind()?;
        let mut written = Vec::with_capacity(bytes.len());
        (&*new).take(bytes.len() as u64 + 1).read_to_end(&mut written)?;
        let wanted = streams_with(&carry.provenance);
        let attrs = new.metadata()?.file_attributes();
        if written != bytes || streams(new).map_err(|_| NotCopied::Failed)? != wanted
            || (carry.unindexed && attrs & FILE_ATTRIBUTE_NOT_CONTENT_INDEXED == 0)
            || !only_user(new, &user)?
        {
            return Err(NotCopied::Failed);
        }
        #[cfg(test)]
        if !super::super::copy_hooks::passes(&super::super::copy_hooks::BEFORE_PUBLISH) {
            return Err(NotCopied::Failed);
        }
        Ok(())
    };
    let published = staged(&mut new).and_then(|()| {
        rename(&new, &dir, name).map_err(|e| match e.raw_os_error() {
            Some(183) => NotCopied::Collision,
            _ => NotCopied::Failed,
        })
    });
    if let Err(e) = published {
        super::discard(&new).map_err(|_| NotCopied::Uncertain)?;
        return Err(e);
    }
    let checked = || -> io::Result<bool> {
        #[cfg(test)]
        if !super::super::copy_hooks::passes(&super::super::copy_hooks::AFTER_PUBLISH) {
            return Ok(false);
        }
        Ok(only_user(&new, &user)? && new.metadata()?.len() == bytes.len() as u64)
    };
    match checked() {
        Ok(true) => Ok(()),
        _ => Err(NotCopied::Uncertain),
    }
}

pub fn replace_checked(path: &Path, old: &File, bytes: &[u8], verify: impl FnOnce() -> Result<(), NotSaved>) -> Result<(), NotSaved> {
    let dir = super::open_parent(path.parent().ok_or(NotSaved::Failed)?)?;
    let name = path.file_name().ok_or(NotSaved::Failed)?;
    let (indexing, zone) = kept_by_replacement(old)?;
    let temp = super::super::staging_name();
    let mut new = super::create_entry(&dir, OsStr::new(&temp), false, true)?;
    let publish = || {
        // Refuse to broaden permissions or silently change ownership.
        if security(old)? != security(&new)? {
            return Err(NotSaved::Access);
        }
        set_indexing(&new, indexing).map_err(|_| NotSaved::Indexing)?;
        // The mark goes on only once the staged file is as restricted as the original.
        if let Some(mark) = &zone {
            write_zone(&new, mark).map_err(|_| NotSaved::Failed)?;
        }
        new.write_all(bytes)?;
        new.sync_all()?;
        verify()?;
        check_indexing(old, indexing).map_err(|_| NotSaved::Indexing)?;
        check_indexing(&new, indexing).map_err(|_| NotSaved::Indexing)?;
        // A mark added, changed or removed meanwhile would be lost or outdated: like any other change by somebody else.
        if zone_only(old).ok().as_ref() != Some(&zone) {
            return Err(NotSaved::Changed);
        }
        if !streams(&new).is_ok_and(|s| s == streams_with(&zone)) || zone_only(&new).ok().as_ref() != Some(&zone) {
            return Err(NotSaved::Failed);
        }
        rename(old, &dir, OsStr::new(&super::super::staging_name()))?;
        if let Err(e) = rename(&new, &dir, name) {
            rename(old, &dir, name).map_err(|_| NotSaved::Uncertain)?;
            return Err(e.into());
        }
        Ok(())
    };
    if let Err(e) = publish() {
        super::discard(&new).map_err(|_| NotSaved::Uncertain)?;
        return Err(e);
    }
    super::discard(old).map_err(|_| NotSaved::Uncertain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_is_only_the_users_from_creation_and_keeps_it_after_publication() {
        let dir = std::env::temp_dir().join(format!("magma-test-private-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let user = token_user().unwrap();
        // An ordinary new file inherits the folder's entries.
        std::fs::write(dir.join("control.txt"), "x").unwrap();
        assert!(!only_user(&File::open(dir.join("control.txt")).unwrap(), &user).unwrap());
        create_private(&dir.join("copy.txt"), b"draft", &Carry::default()).unwrap();
        let copy = File::open(dir.join("copy.txt")).unwrap();
        assert!(only_user(&copy, &user).unwrap());
        assert_eq!(std::fs::read(dir.join("copy.txt")).unwrap(), b"draft");
        assert_eq!(create_private(&dir.join("copy.txt"), b"other", &Carry::default()), Err(NotCopied::Collision));
        assert_eq!(create_private(&dir.join("COPY.TXT"), b"other", &Carry::default()), Err(NotCopied::Collision));
        drop(copy);
        let names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names.len(), 2, "{names:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
