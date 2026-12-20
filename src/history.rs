//! The chats on disk: one file for each, beside the settings. Its first line has what the list shows, so that the list does
//! not read the conversations; the second one, the messages. Pasted images go in a folder with the name of the chat.

use crate::attach::{self, Attached};
use crate::folder::Step;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Error, Result, Write};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Entry {
    #[serde(skip)]
    pub id: String,
    pub title: String,
    /// "2026-12-13 15:49:23", local time.
    pub updated: String,
    /// Tokens of the context it takes, and what it took before the last question.
    pub used: u64,
    pub used_before: u64,
    /// The last one it was used with: any model can go on with any chat.
    pub model: String,
    /// The workspace it works in, if it is one of the list.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub workspace: String,
    /// The folder it works in, if any (the first one), and whether it can write there.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub folder: String,
    pub folder_write: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Saved {
    pub mine: bool,
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Attached>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub thoughts: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub thought_for: f64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The one that wrote it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// What it did in the folder, and the same for Basalt (see `chat::Reply`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Step>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub trace: Vec<serde_json::Value>,
    /// Added to a question, for the model only.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub aside: String,
}

fn is_zero(n: &f64) -> bool {
    *n == 0.0
}

/// A name of ours, and nothing that could lead out of the folder.
fn file(dir: &Path, id: &str) -> Option<PathBuf> {
    let ours = !id.is_empty() && id.chars().all(|c| c.is_ascii_digit() || c == '-');
    ours.then(|| dir.join(format!("{id}.json")))
}

/// A name that is not taken.
pub fn new_id(dir: &Path) -> String {
    let now = crate::platform::local_timestamp().0;
    (1..).map(|n| if n == 1 { now.clone() } else { format!("{now}-{n}") }).find(|id| !dir.join(format!("{id}.json")).exists()).unwrap_or(now)
}

/// The start of the first question or, without words, the name of its file.
pub fn title(messages: &[Saved]) -> String {
    let Some(first) = messages.iter().find(|m| m.mine) else { return String::new() };
    let line = first.text.lines().map(str::trim).find(|l| !l.is_empty()).map(String::from);
    let line = line.or_else(|| first.files.first().map(|f| f.name.clone())).unwrap_or_default();
    line.chars().take(100).collect()
}

/// Writes it whole or not at all. The images that were pasted move to the folder of the chat: their new paths are in
/// `messages`.
pub fn save(dir: &Path, entry: &Entry, messages: &mut [Saved]) -> Result<()> {
    let path = file(dir, &entry.id).ok_or_else(|| Error::other("name"))?;
    std::fs::create_dir_all(dir)?;
    for f in messages.iter_mut().flat_map(|m| &mut m.files).filter(|f| f.path.starts_with(attach::pasted_dir())) {
        let own = dir.join(&entry.id);
        std::fs::create_dir_all(&own)?;
        let to = own.join(f.path.file_name().unwrap_or_default());
        // (it may be in another disk, where it cannot be just renamed)
        if !to.exists() {
            if !f.path.exists() {
                continue; // someone cleaned the temporary folder
            }
            std::fs::copy(&f.path, &to)?;
        }
        let _ = std::fs::remove_file(&f.path);
        f.path = to;
    }
    let half = path.with_extension("tmp");
    let mut out = std::fs::File::create(&half)?;
    writeln!(out, "{}", serde_json::to_string(entry)?)?;
    writeln!(out, "{}", serde_json::to_string(messages)?)?;
    // On the disk before it takes the place of the last one: after a power cut the chat is the last one or this one, never
    // empty or half written.
    out.sync_all()?;
    drop(out);
    std::fs::rename(&half, &path)
}

fn first_line(path: &Path) -> Option<Entry> {
    let mut line = String::new();
    BufReader::new(std::fs::File::open(path).ok()?).read_line(&mut line).ok()?;
    let id = path.file_stem()?.to_string_lossy().to_string();
    Some(Entry { id, ..serde_json::from_str(&line).ok()? })
}

/// Those there are, the last one used first. What is not one of them is left out.
pub fn list(dir: &Path) -> Vec<Entry> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
    let mut all: Vec<Entry> = files.filter(|p| p.extension().is_some_and(|e| e == "json")).filter_map(|p| first_line(&p)).filter(|e| file(dir, &e.id).is_some()).collect();
    all.sort_by(|a, b| (&b.updated, &b.id).cmp(&(&a.updated, &a.id)));
    all
}

pub fn load(dir: &Path, id: &str) -> Option<(Entry, Vec<Saved>)> {
    let path = file(dir, id)?;
    let text = std::fs::read_to_string(&path).ok()?;
    Some((first_line(&path)?, serde_json::from_str(text.lines().nth(1)?).ok()?))
}

pub fn delete(dir: &Path, id: &str) -> Result<()> {
    let path = file(dir, id).ok_or_else(|| Error::other("name"))?;
    std::fs::remove_file(path)?;
    let _ = std::fs::remove_dir_all(dir.join(id));
    Ok(())
}

/// Days since 1970 of a date like "2026-12-13".
fn day(date: &str) -> Option<i64> {
    let mut n = date.get(..10)?.split('-').map(|x| x.parse::<i64>().ok());
    let (y, m, d) = (n.next()??, n.next()??, n.next()??);
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    Some(y * 365 + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (m * 153 + 2) / 5 + d - 719_469)
}

/// "14:32" today, "yesterday", "9 Dec" or, in other years, "Dec 2025".
pub fn when(updated: &str, now: &str, yesterday: &str, months: &str) -> String {
    let (Some(then), Some(today)) = (day(updated), day(now)) else { return String::new() };
    let month = updated[5..7].parse::<usize>().ok().and_then(|m| months.split(' ').nth(m.wrapping_sub(1))).unwrap_or_default();
    match today - then {
        0 => updated.get(11..16).unwrap_or_default().to_string(),
        1 => yesterday.to_string(),
        _ if updated[..4] == now[..4] => format!("{} {month}", updated[8..10].trim_start_matches('0')),
        _ => format!("{month} {}", &updated[..4]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attach::Kind;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("magma-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn said(mine: bool, text: &str) -> Saved {
        Saved { mine, text: text.into(), ..Default::default() }
    }

    #[test]
    fn saved_and_back() {
        let dir = folder("history");
        assert!(list(&dir).is_empty());
        let entry = |id: &str, title: &str, updated: &str| Entry { id: id.into(), title: title.into(), updated: updated.into(), used: 10, used_before: 4, model: "m".into(), folder: "C:/x".into(), workspace: "w1".into(), folder_write: true };
        let mut messages = vec![said(true, "línea 1\nlínea 2 \"ñ\""), Saved { thoughts: "mm".into(), thought_for: 2.5, note: "n".into(), ..said(false, "# a\n") }];
        let a = entry("20261213-100000", "a", "2026-12-13 10:00:00");
        save(&dir, &a, &mut messages).unwrap();
        save(&dir, &entry("20261212-100000", "b", "2026-12-13 11:00:00"), &mut [said(true, "b")]).unwrap();
        // what is not a chat, or is half written, is not in the way
        std::fs::write(dir.join("20261211-100000.json"), "{broken").unwrap();
        std::fs::write(dir.join("notes.json"), "{}").unwrap();
        std::fs::write(dir.join("20261210-100000.tmp"), "{}").unwrap();
        assert_eq!(list(&dir).iter().map(|e| e.title.as_str()).collect::<Vec<_>>(), ["b", "a"], "the last one used first");
        assert_eq!(load(&dir, &a.id), Some((a.clone(), messages)));
        assert!(load(&dir, "20261211-100000").is_none());
        for id in ["../magma", "", "a/b", "notes"] {
            assert!(load(&dir, id).is_none() && delete(&dir, id).is_err(), "{id}");
        }
        delete(&dir, &a.id).unwrap();
        assert_eq!(list(&dir).len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn pasted_images_stay_with_their_chat() {
        let dir = folder("history-images");
        let pasted = attach::keep_pasted(b"png").unwrap();
        let own = dir.join("mine.png");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&own, b"x").unwrap();
        let file = |p: &Path| Attached { path: p.into(), name: "i.png".into(), size: 3, kind: Kind::Image };
        let mut messages = [Saved { files: vec![file(&pasted), file(&own)], ..said(true, "") }];
        let entry = Entry { id: "20261213-100000".into(), ..Default::default() };
        save(&dir, &entry, &mut messages).unwrap();
        let kept = messages[0].files[0].path.clone();
        assert!(kept.starts_with(dir.join(&entry.id)) && kept.exists() && !pasted.exists());
        assert_eq!(messages[0].files[1].path, own, "the files of the user are left where they are");
        assert_eq!(title(&messages), "i.png");
        save(&dir, &entry, &mut messages).unwrap();
        delete(&dir, &entry.id).unwrap();
        assert!(!kept.exists() && own.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn titles_and_dates() {
        assert_eq!(title(&[said(true, "\n  Hola \nqué tal"), said(false, "x")]), "Hola");
        assert_eq!(title(&[]), "");
        let months = "ene feb mar abr may jun jul ago sep oct nov dic";
        let at = |updated: &str, now: &str| when(updated, now, "ayer", months);
        assert_eq!(at("2026-12-13 14:32:10", "2026-12-13 20:00:00"), "14:32");
        assert_eq!(at("2026-12-12 23:59:00", "2026-12-13 00:01:00"), "ayer");
        assert_eq!(at("2024-02-29 10:00:00", "2024-03-01 10:00:00"), "ayer");
        assert_eq!(at("2025-12-31 10:00:00", "2026-01-01 10:00:00"), "ayer");
        assert_eq!(at("2026-12-09 10:00:00", "2026-12-13 10:00:00"), "9 dic");
        assert_eq!(at("2025-08-09 10:00:00", "2026-12-13 10:00:00"), "ago 2025");
        assert_eq!(at("", "2026-12-13 10:00:00"), "");
    }
}
