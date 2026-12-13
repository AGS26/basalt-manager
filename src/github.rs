//! Releases on GitHub: what looking for a new Magma and for a new Basalt have in common.

use crate::download;
use serde_json::Value;

/// A file of a release, with what it takes to verify it.
#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

/// A text of the answer; empty if it is not there.
pub fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

/// "https://github.com/someone/thing" -> the address of its releases in the API.
pub fn api(repository: &str, what: &str) -> String {
    format!("{}/{what}", repository.replace("https://github.com/", "https://api.github.com/repos/"))
}

/// Asks the API. None: there is nothing there (a project without releases).
pub fn get(url: &str) -> Result<Option<Value>, String> {
    match download::agent()?.get(url).set("Accept", "application/vnd.github+json").call() {
        Ok(r) => serde_json::from_reader(r.into_reader()).map(Some).map_err(|e| e.to_string()),
        Err(ureq::Error::Status(404, _)) => Ok(None),
        Err(ureq::Error::Status(code, _)) => Err(format!("HTTP {code}")),
        Err(e) => Err(e.to_string()),
    }
}

/// The file of a release with that name. One that cannot be verified, or from an address that is not `trusted`, is an
/// error.
pub fn file(release: &Value, named: impl Fn(&str) -> bool, trusted: impl Fn(&str) -> bool) -> Result<File, String> {
    let tag = text(release, "tag_name");
    let files = release.get("assets").and_then(Value::as_array).into_iter().flatten();
    let file = files.into_iter().find(|a| named(&text(a, "name"))).ok_or_else(|| format!("{tag}: no file for this system"))?;
    let sha256 = text(file, "digest")
        .strip_prefix("sha256:")
        .filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()))
        .ok_or_else(|| format!("{tag}: no SHA-256"))?
        .to_lowercase();
    let url = text(file, "browser_download_url");
    if !trusted(&url) && !(cfg!(debug_assertions) && url.starts_with("http://127.0.0.1:")) {
        return Err(format!("{tag}: unexpected address {url}"));
    }
    let size = file.get("size").and_then(Value::as_u64).filter(|s| *s > 0).ok_or_else(|| format!("{tag}: no size"))?;
    Ok(File { url, size, sha256 })
}

/// The day it was published: "2026-12-11".
pub fn date(release: &Value) -> String {
    text(release, "published_at").chars().take(10).collect()
}
