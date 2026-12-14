//! Files that go with a message of the chat. Basalt reads images, PDF and Office files by itself from their path (it is on
//! this computer), so they are never held here; only a text file is read, when it is sent, because Basalt wants UTF-8.

use crate::api::Abilities;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Image,
    Document,
    Text,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Attached {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub kind: Kind,
}

/// Why a file cannot go.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Refusal {
    /// It is not there, or it is a folder.
    Missing,
    /// The most it can have, in MiB.
    TooLarge(u64),
    /// The loaded model does not see, or Basalt runs without `--vision`.
    NoImages,
    NoDocuments,
    Audio,
    Video,
    /// Neither text nor one of the formats Basalt reads.
    Unknown,
}

const IMAGES: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff"];
const DOCUMENTS: &[&str] = &["pdf", "docx", "pptx", "xlsx"];
const AUDIO: &[&str] = &["mp3", "wav", "m4a", "ogg", "opus", "flac", "aac", "wma"];
const VIDEO: &[&str] = &["mp4", "mkv", "mov", "avi", "webm", "wmv", "m4v"];
/// Limits of Basalt, in MiB, and one for the text: more would not fit in any context.
const LIMITS: [(Kind, u64); 3] = [(Kind::Image, 32), (Kind::Document, 64), (Kind::Text, 8)];

fn extension(path: &Path) -> String {
    path.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

pub fn is_image(path: &Path) -> bool {
    IMAGES.contains(&extension(path).as_str())
}

/// Looks at a file to send.
pub fn look(path: &Path, can: &Abilities) -> Result<Attached, Refusal> {
    let size = std::fs::metadata(path).ok().filter(|m| m.is_file()).ok_or(Refusal::Missing)?.len();
    let is = |list: &[&str]| list.contains(&extension(path).as_str());
    let kind = match () {
        _ if is(IMAGES) && !can.images => return Err(Refusal::NoImages),
        _ if is(IMAGES) => Kind::Image,
        _ if is(DOCUMENTS) && !can.documents => return Err(Refusal::NoDocuments),
        _ if is(DOCUMENTS) => Kind::Document,
        _ if is(AUDIO) => return Err(Refusal::Audio),
        _ if is(VIDEO) => return Err(Refusal::Video),
        _ => Kind::Text,
    };
    let limit = LIMITS.iter().find(|l| l.0 == kind).map_or(0, |l| l.1);
    if size > limit << 20 {
        // (a large file that is nothing known is not a text either)
        return Err(if kind == Kind::Text && text(&start_of(path)).is_none() { Refusal::Unknown } else { Refusal::TooLarge(limit) });
    }
    if kind == Kind::Text && text(&start_of(path)).is_none() {
        return Err(Refusal::Unknown);
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
    Ok(Attached { path: path.to_path_buf(), name, size, kind })
}

/// The first 64 KB, without cutting a character.
fn start_of(path: &Path) -> Vec<u8> {
    use std::io::Read;
    let mut bytes = Vec::new();
    if let Ok(file) = std::fs::File::open(path) {
        let _ = file.take(64 * 1024).read_to_end(&mut bytes);
    }
    if bytes.len() == 64 * 1024 {
        let end = bytes.iter().rposition(|b| *b == b'\n').unwrap_or(bytes.len());
        bytes.truncate(end);
    }
    bytes
}

/// The text of a file: UTF-8, UTF-16 with its mark, or the one of Windows before them. None if it is not a text.
pub fn text(bytes: &[u8]) -> Option<String> {
    let wide = |of: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..].chunks_exact(2).map(|c| of([c[0], c[1]])).collect();
        String::from_utf16(&units).ok()
    };
    let text = match bytes {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes)?,
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes)?,
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8(rest.to_vec()).ok()?,
        _ => match std::str::from_utf8(bytes) {
            Ok(t) => t.to_string(),
            Err(_) => bytes.iter().map(|b| windows_1252(*b)).collect(),
        },
    };
    let odd = |c: char| c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\u{c}' | '\u{1b}');
    (!text.contains(odd)).then_some(text)
}

fn windows_1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š',
        '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9f => HIGH[b as usize - 0x80],
        _ => b as char,
    }
}

/// The file as a part of a message. Err: it is no longer there.
pub fn part(file: &Attached) -> Result<Value, ()> {
    if !file.path.is_file() {
        return Err(());
    }
    let path = file.path.to_string_lossy();
    Ok(match file.kind {
        Kind::Image => json!({"type": "image_url", "image_url": {"url": path}}),
        Kind::Document => json!({"type": "file", "file": {"filename": file.name, "file_url": path}}),
        Kind::Text => {
            let text = std::fs::read(&file.path).ok().and_then(|b| text(&b)).ok_or(())?;
            json!({"type": "file", "file": {"filename": file.name, "file_data": format!("data:text/plain;base64,{}", base64(text.as_bytes()))}})
        }
    })
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = c.iter().fold(0u32, |n, b| n << 8 | *b as u32) << (8 * (3 - c.len()));
        for i in 0..4 {
            out.push(if i <= c.len() { LETTERS[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    out
}

/// Where pasted images are written: Basalt reads them from there.
pub fn pasted_dir() -> PathBuf {
    std::env::temp_dir().join("magma-chat")
}

/// The images of the chats that were not saved are not needed when the program ends, nor those left by one that ended badly.
pub fn forget_pasted() {
    let _ = std::fs::remove_dir_all(pasted_dir());
}

/// Keeps a pasted image (PNG) and returns its path.
pub fn keep_pasted(png: &[u8]) -> Option<PathBuf> {
    let dir = pasted_dir();
    std::fs::create_dir_all(&dir).ok()?;
    let path = (1..).map(|n| dir.join(format!("{}-{n}.png", crate::platform::local_timestamp().0))).find(|p| !p.exists())?;
    std::fs::write(&path, png).ok()?;
    Some(path)
}

/// A bitmap as Windows leaves it in the clipboard (a DIB, without a palette), as PNG.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn dib_to_png(dib: &[u8]) -> Option<Vec<u8>> {
    let int = |at: usize| Some(i32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?));
    let (header, width, height, compression) = (int(0)? as usize, int(4)?, int(8)?, int(16)?);
    let bytes = match u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?) {
        24 => 3,
        32 => 4,
        _ => return None,
    };
    if !matches!(compression, 0 | 3) || width <= 0 || height == 0 || width > 32_768 || height.unsigned_abs() > 32_768 {
        return None;
    }
    let masks = if compression == 3 && header == 40 { 12 } else { 0 };
    let (w, h) = (width as usize, height.unsigned_abs() as usize);
    let row = (w * bytes).div_ceil(4) * 4;
    let pixels = dib.get(header + masks..header + masks + row * h)?;
    let mut rgb = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        // from the bottom up, unless its height is negative
        let y = if height > 0 { h - 1 - y } else { y };
        rgb.extend(pixels[y * row..][..w * bytes].chunks_exact(bytes).flat_map(|p| [p[2], p[1], p[0]]));
    }
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, w as u32, h as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().ok()?.write_image_data(&rgb).ok()?;
    Some(out)
}

/// Waits for a new photo in the folder where the camera of the system leaves them. None: five minutes went by, or `stop`.
pub fn next_photo(dir: &Path, stop: &dyn Fn() -> bool) -> Option<PathBuf> {
    use std::time::{Duration, Instant};
    let photos = || -> Vec<PathBuf> { std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| is_image(p)).collect() };
    let before = photos();
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(300) && !stop() {
        std::thread::sleep(Duration::from_millis(400));
        if let Some(new) = photos().into_iter().find(|p| !before.contains(p)) {
            // until it is written whole
            let size = || std::fs::metadata(&new).map_or(0, |m| m.len());
            let mut last = 0;
            for _ in 0..25 {
                let now = size();
                if now > 0 && now == last {
                    break;
                }
                last = now;
                std::thread::sleep(Duration::from_millis(200));
            }
            return Some(new);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("magma-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn what_can_be_sent() {
        let dir = folder("attach");
        let all = Abilities { images: true, documents: true, ..Default::default() };
        let file = |name: &str, bytes: &[u8]| {
            let p = dir.join(name);
            std::fs::write(&p, bytes).unwrap();
            p
        };
        let kind = |p: &Path, can: &Abilities| look(p, can).map(|a| a.kind);
        let photo = file("Foto.JPG", b"\xff\xd8");
        assert_eq!(kind(&photo, &all), Ok(Kind::Image));
        assert_eq!(kind(&photo, &Abilities::default()), Err(Refusal::NoImages));
        let pdf = file("a.pdf", b"%PDF");
        assert_eq!(kind(&pdf, &all), Ok(Kind::Document));
        assert_eq!(kind(&pdf, &Abilities::default()), Err(Refusal::NoDocuments));
        assert_eq!(kind(&file("a.mp3", b"ID3"), &all), Err(Refusal::Audio));
        assert_eq!(kind(&file("a.mp4", b"x"), &all), Err(Refusal::Video));
        // any text will do, whatever it is called
        assert_eq!(kind(&file("main.rs", "fn ñ() {}".as_bytes()), &all), Ok(Kind::Text));
        assert_eq!(kind(&file("Makefile", b"all:\n\tcc"), &all), Ok(Kind::Text));
        assert_eq!(kind(&file("a.bin", &[0, 1, 2, 3]), &all), Err(Refusal::Unknown));
        assert_eq!(kind(&dir, &all), Err(Refusal::Missing));
        assert_eq!(kind(&file("big.log", &vec![b'a'; (8 << 20) + 1]), &all), Err(Refusal::TooLarge(8)));
        assert_eq!(kind(&file("big.iso", &vec![0; (8 << 20) + 1]), &all), Err(Refusal::Unknown));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn texts_of_any_time() {
        assert_eq!(text("año 日本".as_bytes()).as_deref(), Some("año 日本"));
        assert_eq!(text(b"\xef\xbb\xbfa\xc3\xb1o").as_deref(), Some("año"));
        assert_eq!(text(b"a\xf1o, 5 \x80").as_deref(), Some("año, 5 €"));
        assert_eq!(text(b"\xff\xfea\0\xf1\0o\0").as_deref(), Some("año"));
        assert_eq!(text(b"\x7fELF\0\0"), None);
        assert_eq!([base64(b""), base64(b"a"), base64(b"ab"), base64(b"abc"), base64(b"\xff\xfe\xfd\xfc")], ["", "YQ==", "YWI=", "YWJj", "//79/A=="]);
    }

    #[test]
    fn a_bitmap_of_the_clipboard() {
        // 1 x 2, 24 bits: blue below, red above
        let mut dib = vec![0u8; 40];
        for (at, v) in [(0, 40), (4, 1), (8, 2)] {
            dib[at..at + 4].copy_from_slice(&i32::to_le_bytes(v));
        }
        dib[14] = 24;
        dib.extend([255, 0, 0, 0, 0, 0, 255, 0]);
        let png = dib_to_png(&dib).unwrap();
        let mut reader = png::Decoder::new(png.as_slice()).read_info().unwrap();
        let mut rgb = vec![0; reader.output_buffer_size()];
        reader.next_frame(&mut rgb).unwrap();
        assert_eq!(rgb, [255, 0, 0, 0, 0, 255]);
        assert!(dib_to_png(&dib[..45]).is_none() && dib_to_png(b"x").is_none());
    }

    #[test]
    fn parts_of_a_message() {
        let dir = folder("parts");
        let p = dir.join("nota ñ.txt");
        std::fs::write(&p, b"a\xf1o").unwrap();
        let can = Abilities { images: true, documents: true, ..Default::default() };
        let a = look(&p, &can).unwrap();
        let v = part(&a).unwrap();
        assert_eq!(v["file"]["filename"], "nota ñ.txt");
        assert_eq!(v["file"]["file_data"], format!("data:text/plain;base64,{}", base64("año".as_bytes())));
        let photo = dir.join("a.png");
        std::fs::write(&photo, b"x").unwrap();
        let image = look(&photo, &can).unwrap();
        assert_eq!(part(&image).unwrap()["image_url"]["url"], photo.to_string_lossy().as_ref());
        std::fs::remove_dir_all(dir).unwrap();
        assert!(part(&image).is_err() && part(&a).is_err(), "it was deleted meanwhile");
    }

    #[test]
    fn a_new_photo() {
        let dir = folder("photo");
        std::fs::write(dir.join("old.jpg"), b"x").unwrap();
        let new = dir.join("new.jpg");
        let (d, n) = (dir.clone(), new.clone());
        let camera = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(600));
            std::fs::write(d.join("new.tmp"), b"x").unwrap();
            std::fs::write(n, b"photo").unwrap();
        });
        assert_eq!(next_photo(&dir, &|| false), Some(new));
        camera.join().unwrap();
        assert_eq!(next_photo(&dir, &|| true), None);
        assert_eq!(next_photo(&dir.join("nothing"), &|| true), None);
        // the first photo of all makes the folder
        let first = dir.join("Camera Roll");
        let f = first.clone();
        let camera = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(600));
            std::fs::create_dir(&f).unwrap();
            std::fs::write(f.join("1.jpg"), b"photo").unwrap();
        });
        assert_eq!(next_photo(&first, &|| false), Some(first.join("1.jpg")));
        camera.join().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
