//! The workspaces of the chat: one or several folders under a name, in `workspaces.json` beside the settings.

use crate::folder::shown;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Workspace {
    /// "" if it is not in the list: the folder of an old chat, or one opened in an incognito chat.
    pub id: String,
    pub name: String,
    pub folders: Vec<String>,
    /// Whether the model could write in it the last time.
    pub write: bool,
}

impl Workspace {
    /// The one of a folder, called like it.
    pub fn of(folder: &Path, write: bool) -> Self {
        let name = folder.file_name().unwrap_or_default().to_string_lossy().to_string();
        Workspace { id: String::new(), name, folders: vec![shown(folder)], write }
    }
}

/// Is it the same folder, written in another way?
pub fn same(a: &str, b: &str) -> bool {
    let real = |p: &str| Path::new(p).canonicalize().ok();
    a == b || real(a).zip(real(b)).is_some_and(|(a, b)| a == b)
}

pub struct List {
    path: PathBuf,
    pub all: Vec<Workspace>,
}

impl List {
    pub fn load(path: PathBuf) -> Self {
        let text = std::fs::read_to_string(&path).ok();
        let all: Option<Vec<Workspace>> = text.as_ref().and_then(|t| serde_json::from_str(t).ok());
        if text.is_some() && all.is_none() {
            // somebody edited it and it cannot be read: it is not lost with the next one that is saved
            let _ = std::fs::rename(&path, path.with_extension("json.bad"));
        }
        List { path, all: all.unwrap_or_default() }
    }

    fn save(&self) -> Result<(), String> {
        let write = || -> std::io::Result<()> {
            let text = serde_json::to_string_pretty(&self.all)?;
            self.path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
            let half = self.path.with_extension("json.tmp");
            std::fs::write(&half, text)?;
            std::fs::rename(&half, &self.path)
        };
        write().map_err(|e| e.to_string())
    }

    pub fn get(&self, id: &str) -> Option<&Workspace> {
        self.all.iter().find(|w| !id.is_empty() && w.id == id)
    }

    /// The one that is only this folder.
    pub fn of_folder(&self, folder: &str) -> Option<&Workspace> {
        self.all.iter().find(|w| w.folders.len() == 1 && same(&w.folders[0], folder))
    }

    /// Adds it, or puts it in the place of the one with its `id`. Returns it as it was saved.
    pub fn put(&mut self, mut w: Workspace) -> Result<Workspace, String> {
        if let Some(old) = self.all.iter_mut().find(|o| !w.id.is_empty() && o.id == w.id) {
            *old = w.clone();
        } else {
            if w.id.is_empty() {
                let now = crate::platform::local_timestamp().0;
                let mut ids = (1..).map(|n| if n == 1 { now.clone() } else { format!("{now}-{n}") });
                w.id = ids.find(|id| self.get(id).is_none()).unwrap_or_default();
            }
            self.all.push(w.clone());
        }
        self.all.sort_by_key(|w| w.name.to_lowercase());
        self.save().map(|_| w)
    }

    /// Only from the list: its folders are not touched.
    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        self.all.retain(|w| w.id != id);
        self.save()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_on_the_disk() {
        let dir = std::env::temp_dir().join(format!("magma-test-workspaces-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("web")).unwrap();
        let file = dir.join("workspaces.json");
        let mut list = List::load(file.clone());
        assert!(list.all.is_empty() && !file.exists());
        let web = list.put(Workspace::of(&dir.join("web"), true)).unwrap();
        let other = list.put(Workspace { name: "api".into(), folders: vec!["x".into(), "y".into()], ..Default::default() }).unwrap();
        assert!(web.name == "web" && web.id != other.id);
        assert_eq!(list.of_folder(&dir.join("web/../web").to_string_lossy()).map(|w| &w.id), Some(&web.id));
        assert!(list.of_folder("x").is_none(), "it has another one too");
        list.put(Workspace { name: "Shop".into(), ..web.clone() }).unwrap();
        let back = List::load(file.clone());
        assert_eq!(back.all.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(), ["api", "Shop"]);
        list.remove(&other.id).unwrap();
        assert!(List::load(file.clone()).get(&other.id).is_none() && dir.join("web").exists());
        std::fs::write(&file, "{oh").unwrap();
        assert!(List::load(file.clone()).all.is_empty() && file.with_extension("json.bad").exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
