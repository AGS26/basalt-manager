//! The git of a folder, through the `git` program of the computer: how it is, starting it, changing the branch and saving
//! the changes. Status and commits cover only the folder. Switching affects the whole repository. Nothing here is in the hands of the
//! model, which cannot write in `.git` either.

use crate::folder::shown;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Once, OnceLock};

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Kind {
    /// There is no git in this computer.
    Missing,
    /// The folder has none.
    #[default]
    None,
    Ready,
    /// What git says, when it does not want to.
    Broken(String),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct State {
    pub kind: Kind,
    /// Its name or, outside any branch, the start of the commit.
    pub branch: String,
    pub detached: bool,
    /// What is not in any commit: 'N' new, 'M' changed, 'D' gone, '!' in conflict.
    pub changes: Vec<(char, String)>,
    /// All of them, the last one used first.
    pub branches: Vec<String>,
}

fn run(dir: &Path, args: &[&str]) -> std::io::Result<std::process::Output> {
    let mut cmd = Command::new("git");
    // (without starting the program a repository says that watches its files, nor asking anything in a console)
    cmd.arg("-C").arg(shown(dir)).args(["-c", "core.fsmonitor=false", "-c", "core.quotepath=false"]).args(args);
    cmd.env("GIT_TERMINAL_PROMPT", "0").env("GIT_OPTIONAL_LOCKS", "0").env("GIT_EDITOR", "true").env("LC_ALL", "C").stdin(Stdio::null());
    crate::platform::no_window(&mut cmd);
    cmd.output()
}

/// What it wrote, or why not.
fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = run(dir, args).map_err(|e| e.to_string())?;
    let text = |b: &[u8]| String::from_utf8_lossy(b).to_string();
    if out.status.success() {
        return Ok(text(&out.stdout));
    }
    let why = text(&out.stderr);
    Err(if why.trim().is_empty() { text(&out.stdout) } else { why }.trim().to_string())
}

/// Status can run a clean or long-running process filter to compare a file with
/// the index. Override the effective drivers for this command only, including
/// those from included and global config. Never recurse into another config.
fn status(dir: &Path) -> std::io::Result<std::process::Output> {
    let config = run(dir, &["config", "--includes", "--null", "--name-only", "--list"])?;
    if !config.status.success() {
        return Ok(config);
    }
    let mut overrides = Vec::new();
    for key in config.stdout.split(|&b| b == 0).filter(|k| k.starts_with(b"filter.")) {
        let key = std::str::from_utf8(key).map_err(std::io::Error::other)?;
        let value = match key.rsplit_once('.') {
            Some((_, "clean" | "process")) => "",
            Some((_, "required")) => "false",
            _ => continue,
        };
        // A subsection containing '=' cannot be passed as a -c key.
        if key.contains('=') {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        overrides.push(format!("{key}={value}"));
    }
    let mut args = Vec::new();
    for setting in &overrides {
        args.extend(["-c", setting.as_str()]);
    }
    args.extend(["status", "--porcelain=v2", "--branch", "-z", "--untracked-files=normal", "--ignore-submodules=dirty", "--", "."]);
    run(dir, &args)
}

pub fn look(dir: &Path) -> State {
    let out = match status(dir) {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return State { kind: Kind::Missing, ..Default::default() },
        Err(e) => return State { kind: Kind::Broken(e.to_string()), ..Default::default() },
    };
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let kind = if why.contains("not a git repository") { Kind::None } else { Kind::Broken(why) };
        return State { kind, ..Default::default() };
    }
    let mut state = parse(&String::from_utf8_lossy(&out.stdout));
    let all = git(dir, &["for-each-ref", "--sort=-committerdate", "--format=%(refname:short)", "refs/heads"]).unwrap_or_default();
    state.branches = all.lines().map(String::from).collect();
    state
}

fn parse(text: &str) -> State {
    let mut state = State { kind: Kind::Ready, ..Default::default() };
    let mut commit = "";
    let mut parts = text.split('\0');
    while let Some(line) = parts.next() {
        let (kind, rest) = line.split_once(' ').unwrap_or((line, ""));
        // (the path is the last field, and can have spaces)
        let path = |fields: usize| rest.splitn(fields, ' ').nth(fields - 1).unwrap_or_default().to_string();
        let code = rest.get(..2).unwrap_or_default();
        match kind {
            "#" => match rest.split_once(' ') {
                Some(("branch.head", name)) => state.branch = name.into(),
                Some(("branch.oid", id)) => commit = id,
                _ => {}
            },
            "1" => {
                let letter = if code.contains('D') {
                    'D'
                } else if code.contains('A') {
                    'N'
                } else {
                    'M'
                };
                state.changes.push((letter, path(8)));
            }
            "2" => {
                state.changes.push(('M', path(9)));
                parts.next(); // the name it had
            }
            "u" => state.changes.push(('!', path(10))),
            "?" => state.changes.push(('N', rest.to_string())),
            _ => {}
        }
    }
    if state.branch == "(detached)" {
        (state.detached, state.branch) = (true, commit.chars().take(7).collect());
    }
    state
}

/// How git calls the first branch in this computer, or "main" if nobody has said it.
fn usual_in(dir: &Path) -> String {
    git(dir, &["config", "init.defaultBranch"]).map(|b| b.trim().to_string()).ok().filter(|b| !b.is_empty()).unwrap_or("main".into())
}

/// The same, asked only once and without waiting for it: None until it is known.
pub fn usual_branch() -> Option<&'static str> {
    static BRANCH: OnceLock<String> = OnceLock::new();
    static ASKED: Once = Once::new();
    ASKED.call_once(|| {
        let _ = std::thread::Builder::new().name("git-branch".into()).spawn(|| BRANCH.set(usual_in(&dirs::home_dir().unwrap_or_default())));
    });
    BRANCH.get().map(String::as_str)
}

/// `branch`: name of the first one; empty, the usual one.
pub fn init(dir: &Path, branch: &str) -> Result<(), String> {
    let branch = if branch.trim().is_empty() { usual_in(dir) } else { branch.trim().to_string() };
    git(dir, &["init", "-b", &branch]).map(|_| ())
}

/// All that has changed in the folder, also what is new.
pub fn commit(dir: &Path, message: &str) -> Result<(), String> {
    git(dir, &["add", "-A", "--", "."])?;
    let message = format!("--message={}", message.trim());
    // (inside a bigger one, only what is of this folder)
    let whole = git(dir, &["rev-parse", "--show-prefix"])?.trim().is_empty();
    let args: &[&str] = if whole { &["commit", &message] } else { &["commit", &message, "--", "."] };
    git(dir, args).map(|_| ())
}

#[derive(Debug, PartialEq)]
pub struct Confirmation {
    pub branch: String,
    pub root: String,
}

/// Return the scope to confirm without switching. Check it again when the user answers.
pub fn switch(dir: &Path, branch: &str, confirmed: Option<&Confirmation>) -> Result<Option<Confirmation>, String> {
    if git(dir, &["rev-parse", "--show-prefix"])? != "\n" || confirmed.is_some() {
        let root = git(dir, &["rev-parse", "--show-toplevel"])?;
        let request = Confirmation { branch: branch.into(), root: root.strip_suffix('\n').unwrap_or(&root).into() };
        if confirmed != Some(&request) {
            return Ok(Some(request));
        }
    }
    git(dir, &["switch", "--", branch]).map(|_| None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_git_says() {
        let lines = [
            "# branch.oid 1234567890abcdef",
            "# branch.head feature/x",
            "# branch.ab +1 -0",
            "1 .M N... 100644 100644 100644 a b src/a b.rs",
            "1 A. N... 0 1 1 a b new.rs",
            "1 .D N... 1 1 0 a b gone.rs",
            "2 R. N... 1 1 1 a b R100 to.rs",
            "from.rs",
            "u UU N... 1 1 1 1 a b c both.rs",
            "? docs/",
            "",
        ];
        let s = parse(&lines.join("\0"));
        assert_eq!((s.branch.as_str(), s.detached), ("feature/x", false));
        let found: Vec<(char, &str)> = s.changes.iter().map(|c| (c.0, c.1.as_str())).collect();
        assert_eq!(found, [('M', "src/a b.rs"), ('N', "new.rs"), ('D', "gone.rs"), ('M', "to.rs"), ('!', "both.rs"), ('N', "docs/")]);
        let s = parse("# branch.oid 1234567890abcdef\0# branch.head (detached)\0");
        assert_eq!((s.branch.as_str(), s.detached), ("1234567", true));
    }

    #[test]
    fn looking_does_not_run_filters() {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("magma-filter-{}-{stamp}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        if look(&dir).kind == Kind::Missing {
            std::fs::remove_dir(dir).unwrap();
            return;
        }
        init(&dir, "trunk").unwrap();
        for (key, value) in [("user.name", "Test"), ("user.email", "test@example.com"), ("commit.gpgsign", "false"), ("core.autocrlf", "false")] {
            git(&dir, &["config", key, value]).unwrap();
        }
        let marker = dir.join(".git/invoked");
        let file = dir.join("tracked.txt");
        std::fs::write(dir.join(".gitattributes"), "*.txt filter=Test.driver\n").unwrap();
        std::fs::write(&file, "first").unwrap();
        commit(&dir, "first").unwrap();
        git(&dir, &["config", "filter.Test.driver.clean", "echo clean >> .git/invoked; cat"]).unwrap();
        git(&dir, &["config", "filter.Test.driver.required", "true"]).unwrap();
        // A different size lets Git report the change without reading the file.
        std::fs::write(&file, "other").unwrap();
        let state = look(&dir);
        assert!(!marker.exists());
        assert_eq!(state.changes, [('M', "tracked.txt".into())]);
        git(&dir, &["config", "filter.Test.driver.process", "echo process >> .git/invoked; exit 1"]).unwrap();
        assert_eq!(look(&dir), state);
        assert!(!marker.exists());
        git(&dir, &["config", "--unset", "filter.Test.driver.process"]).unwrap();
        commit(&dir, "second").unwrap();
        assert!(marker.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// With the git of this computer; without it there is nothing to try.
    #[test]
    fn a_real_one() {
        let dir = std::env::temp_dir().join(format!("magma-test-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("part")).unwrap();
        let put = |path: &str, text: &str| std::fs::write(dir.join(path), text).unwrap();
        if look(&dir).kind == Kind::Missing {
            return;
        }
        assert_eq!(look(&dir).kind, Kind::None);
        init(&dir, "trunk").unwrap();
        assert_eq!(look(&dir).branch, "trunk");
        std::fs::remove_dir_all(dir.join(".git")).unwrap();
        init(&dir, "").unwrap();
        assert_eq!(look(&dir).branch, usual_in(&dir));
        for (key, value) in [("user.name", "Test"), ("user.email", "test@example.com"), ("commit.gpgsign", "false"), ("core.autocrlf", "false")] {
            git(&dir, &["config", key, value]).unwrap();
        }
        put("a.txt", "1");
        let s = look(&dir);
        assert!(s.kind == Kind::Ready && !s.branch.is_empty() && s.branches.is_empty(), "{s:?}");
        assert_eq!(s.changes, [('N', "a.txt".to_string())]);
        commit(&dir, "-- first").unwrap();
        let s = look(&dir);
        assert!(s.changes.is_empty() && s.branches == [s.branch.clone()]);
        assert!(commit(&dir, "nothing").is_err());
        // only the part that is open
        put("a.txt", "2");
        put("part/b.txt", "1");
        assert_eq!(look(&dir.join("part")).changes.len(), 1);
        commit(&dir.join("part"), "part").unwrap();
        assert!(look(&dir.join("part")).changes.is_empty());
        assert_eq!(look(&dir).changes, [('M', "a.txt".to_string())]);
        // another branch, unless something would be lost
        let first = s.branch;
        commit(&dir, "a").unwrap();
        git(&dir, &["branch", "old", "HEAD~2"]).unwrap();
        let part = dir.join("part");
        let request = switch(&part, "old", None).unwrap().unwrap();
        let stale = Confirmation { branch: "old".into(), root: "another repository".into() };
        assert_eq!(switch(&part, "old", Some(&stale)).unwrap().as_ref(), Some(&request));
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "2");
        put("a.txt", "3");
        assert!(switch(&dir, "old", None).is_err() && look(&dir).branch == first);
        commit(&dir, "b").unwrap();
        assert!(switch(&part, "old", Some(&request)).unwrap().is_none());
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "1");
        assert!(switch(&dir, &first, None).unwrap().is_none());
        assert!(switch(&dir, "old", None).unwrap().is_none());
        let s = look(&dir);
        assert!(s.branch == "old" && s.branches.len() == 2);
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "1");
        let _ = std::fs::remove_dir_all(dir);
    }
}
