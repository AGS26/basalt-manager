//! Unpacks a Python wheel, which is a zip, on Linux: there `tar` does not open them, and `unzip` is not always there. Only what
//! those of NVIDIA need. Their hash is checked before, so this one does not look for mistakes; it only never writes outside its folder.

use flate2::read::DeflateDecoder;
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

fn bad(what: &str) -> Error {
    Error::new(ErrorKind::InvalidData, format!("zip: {what}"))
}

fn number(b: &[u8], at: usize, len: usize) -> Result<u64> {
    let bytes = b.get(at..at + len).ok_or_else(|| bad("too short"))?;
    Ok(bytes.iter().rev().fold(0, |n, b| n << 8 | *b as u64))
}

fn read_at(f: &mut File, at: u64, len: usize) -> Result<Vec<u8>> {
    f.seek(SeekFrom::Start(at))?;
    let mut b = vec![0; len];
    f.read_exact(&mut b)?;
    Ok(b)
}

/// Err(Interrupted): cancelled.
pub fn unpack(mut f: File, to: &Path, cancel: &AtomicBool) -> Result<()> {
    // the list of files is at the end, and where it begins, after it
    let size = f.metadata()?.len();
    let tail = read_at(&mut f, size.saturating_sub(65_557), size.min(65_557) as usize)?;
    let end = tail.windows(4).rposition(|w| w == b"PK\x05\x06").ok_or_else(|| bad("not a zip"))?;
    let (count, length, start) = (number(&tail, end + 10, 2)?, number(&tail, end + 12, 4)?, number(&tail, end + 16, 4)?);
    if start == u32::MAX as u64 || start + length > size {
        return Err(bad("of a kind that is not known"));
    }
    let list = read_at(&mut f, start, length as usize)?;
    let mut at = 0;
    for _ in 0..count {
        if list.get(at..at + 4) != Some(b"PK\x01\x02") {
            return Err(bad("its list is damaged"));
        }
        let n = |from: usize, len: usize| number(&list, at + from, len);
        let (method, packed, whole, name_len) = (n(10, 2)?, n(20, 4)?, n(24, 4)?, n(28, 2)? as usize);
        let (extra, comment, place) = (n(30, 2)? as usize, n(32, 2)? as usize, n(42, 4)?);
        let name = String::from_utf8_lossy(list.get(at + 46..at + 46 + name_len).ok_or_else(|| bad("too short"))?).to_string();
        at += 46 + name_len + extra + comment;
        let path = PathBuf::from(&name);
        if !path.components().all(|c| matches!(c, Component::Normal(_))) {
            return Err(bad(&name));
        }
        let path = to.join(path);
        if name.ends_with('/') {
            std::fs::create_dir_all(path)?;
            continue;
        }
        path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
        // each file has its name again before it, with another length of what is extra
        let own = read_at(&mut f, place, 30)?;
        f.seek(SeekFrom::Start(place + 30 + number(&own, 26, 2)? + number(&own, 28, 2)?))?;
        let data = (&mut f).take(packed);
        let written = match method {
            0 => copy(data, &path, cancel)?,
            8 => copy(DeflateDecoder::new(data), &path, cancel)?,
            _ => return Err(bad("compressed in another way")),
        };
        if written != whole {
            return Err(bad(&name));
        }
    }
    Ok(())
}

fn copy(mut from: impl Read, to: &Path, cancel: &AtomicBool) -> Result<u64> {
    let (mut out, mut buf, mut total) = (File::create(to)?, vec![0; 1 << 20], 0);
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(ErrorKind::Interrupted.into());
        }
        match from.read(&mut buf)? {
            0 => return Ok(total),
            n => {
                out.write_all(&buf[..n])?;
                total += n as u64;
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use flate2::{write::DeflateEncoder, Compression};

    /// A zip with these files, compressed or not.
    pub(crate) fn zip(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let (mut out, mut list) = (vec![], vec![]);
        let le = |n: usize, len: usize| n.to_le_bytes()[..len].to_vec();
        for (name, data, compress) in files {
            let packed = if *compress {
                let mut e = DeflateEncoder::new(vec![], Compression::default());
                e.write_all(data).unwrap();
                e.finish().unwrap()
            } else {
                data.to_vec()
            };
            let place = out.len();
            let common = [le(*compress as usize * 8, 2), le(0, 8), le(packed.len(), 4), le(data.len(), 4), le(name.len(), 2)].concat();
            out.extend([b"PK\x03\x04".to_vec(), le(20, 2), le(0, 2), common.clone(), le(3, 2), name.as_bytes().to_vec(), vec![9; 3], packed].concat());
            list.extend([b"PK\x01\x02".to_vec(), le(20, 4), le(0, 2), common, le(0, 2), le(2, 2), le(0, 8), le(place, 4), name.as_bytes().to_vec(), vec![7; 2]].concat());
        }
        let (start, length) = (out.len(), list.len());
        out.extend(list);
        out.extend([b"PK\x05\x06".to_vec(), le(0, 4), le(files.len(), 2), le(files.len(), 2), le(length, 4), le(start, 4), le(0, 2)].concat());
        out
    }

    #[test]
    fn unpacks_and_stays_in_its_folder() {
        let unpack = |path: &Path, to: &Path, cancel: &AtomicBool| super::unpack(File::open(path)?, to, cancel);
        let d = std::env::temp_dir().join(format!("magma-test-wheel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let file = d.join("a.whl");
        let go = AtomicBool::new(false);
        let big = vec![5u8; 3_000_000];
        std::fs::write(&file, zip(&[("nvidia/", b"", false), ("nvidia/lib/a.so.13", &big, true), ("b.txt", b"hello", false), ("empty", b"", true)])).unwrap();
        unpack(&file, &d.join("out"), &go).unwrap();
        assert_eq!(std::fs::read(d.join("out/nvidia/lib/a.so.13")).unwrap(), big);
        assert_eq!(std::fs::read(d.join("out/b.txt")).unwrap(), b"hello");
        assert_eq!(std::fs::read(d.join("out/empty")).unwrap(), b"");
        assert_eq!(unpack(&file, &d.join("no"), &AtomicBool::new(true)).unwrap_err().kind(), ErrorKind::Interrupted);
        for name in ["../up.txt", "/tmp/magma-up.txt"] {
            std::fs::write(&file, zip(&[(name, b"x", false)])).unwrap();
            assert!(unpack(&file, &d.join("out"), &go).is_err());
        }
        assert!(!d.join("up.txt").exists());
        std::fs::write(&file, b"not a zip").unwrap();
        assert!(unpack(&file, &d.join("out"), &go).is_err());
        let _ = std::fs::remove_dir_all(d);
    }
}
