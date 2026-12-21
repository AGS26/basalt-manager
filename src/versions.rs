//! Versions of Basalt: the published ones (its GitHub releases) and the ones on the disk, side by side in one folder
//! (`basalt-vX.Y.Z-windows-x64`, or `-linux-x64`). Installing one never touches another: it is unpacked and tried apart, and only then gets
//! its place. A release brings neither Python nor CUDA; what they need is shared by all of them, in `env` beside them:
//!
//! - `uv-*.exe`, the tool Basalt's documentation uses to make its Python environment, and `python`, a private one;
//! - `packages-<hash>`, an environment per set of pinned packages: the one of the previous version is never modified;
//! - `cuda`, the CUDA libraries, and `msvc`, the Visual C++ ones, if Windows does not have them.

use crate::catalog::{disk_free, Meter};
use crate::config::Config;
use crate::download::{self, Job, Step};
use files::*;
use crate::github;
use crate::platform;
use crate::probe::{self, parse_version};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub type Version = (u32, u32, u32);

/// The only archives Magma can install for now.
pub const SUPPORTED: bool = cfg!(all(any(windows, target_os = "linux"), target_arch = "x86_64"));
const REPOSITORY: &str = "https://github.com/jesdga95/basalt";
/// Room left on the disk besides what is installed.
const DISK_MARGIN: u64 = 1 << 30;
/// Python for the environment, or a later one if a version asks for it.
const PYTHON: (u32, u32) = (3, 12);

/// A file that does not depend on the version of Basalt: always the same one, checked against the hash written here.
struct Fixed {
    name: &'static str,
    url: &'static str,
    size: u64,
    sha256: &'static str,
}

/// What is downloaded for each system, besides Basalt.
#[cfg(windows)]
mod files {
    use super::Fixed;

    /// End of the name of the folder of a version, and of its file.
    pub const FOLDER_END: &str = "-windows-x64";
    pub const ARCHIVE: &str = ".zip";
    /// What uv downloads, that Python and the packages, and what both take.
    pub const PYTHON_SIZE: u64 = 22_405_108;
    pub const PACKAGES_SIZE: u64 = 21_100_000;
    pub const PYTHON_DISK: u64 = 220_000_000;
    pub const UV_EXE: &str = "uv-0.13.15.exe";
    /// Where it is in its file.
    pub const UV_INSIDE: &str = "uv.exe";
    pub const UV: Fixed = Fixed {
        name: "uv-x86_64-pc-windows-msvc.zip",
        url: "https://github.com/astral-sh/uv/releases/download/0.13.15/uv-x86_64-pc-windows-msvc.zip",
        size: 16_060_919,
        sha256: "acd56d3aa1f34368c52f7f5d3230abdf3e17f43247c396c0096821f5219b5c6c",
    };

    /// NVIDIA's packages on PyPI (a wheel is a zip): cuBLAS, what it loads and the CUDA runtime.
    pub const CUDA: [Fixed; 3] = [
        Fixed {
            name: "nvidia_cublas-13.11.0.59-py3-none-win_amd64.whl",
            url: "https://files.pythonhosted.org/packages/a9/c8/1cffcc871945b15f841dc38b0667cc9c47581e355765f6a334e5718bdf5f/nvidia_cublas-13.11.0.59-py3-none-win_amd64.whl",
            size: 382_714_188,
            sha256: "d588500dea1bbb55139862456cfb9d869c984ffd408a28f04351a47f19eec3b0",
        },
        Fixed {
            name: "nvidia_cuda_nvrtc-13.5.79-py3-none-win_amd64.whl",
            url: "https://files.pythonhosted.org/packages/9c/ee/fe8d7ad2c5b1622f468679ac61f2d45e046c93e9c53db5a22e8049ce1a02/nvidia_cuda_nvrtc-13.5.79-py3-none-win_amd64.whl",
            size: 50_215_425,
            sha256: "2c0103d6359b7e4cc772545e61cc0e0c7eb2cc5c20065bd6439293f20eea969f",
        },
        Fixed {
            name: "nvidia_cuda_runtime-13.5.76-py3-none-win_amd64.whl",
            url: "https://files.pythonhosted.org/packages/37/8c/a1a67a5279c74ee8c81645b7525f20fe9a7470015d5af6c6a0146a9b6977/nvidia_cuda_runtime-13.5.76-py3-none-win_amd64.whl",
            size: 2_799_982,
            sha256: "424d690b162ede9cfca058fb9f48a195d34cd67a424040a75fceb467b5caf9c8",
        },
    ];
    /// What those libraries take once unpacked.
    pub const CUDA_DISK: u64 = 630_000_000;
    /// Where the wheels have them.
    pub const CUDA_IN_WHEEL: [&str; 5] = ["nvidia", "cu13", "bin", "x86_64", ""];
    /// Without any of these Basalt does not start.
    pub const CUDA_FILES: [&str; 3] = ["cudart64_13.dll", "cublas64_13.dll", "cublasLt64_13.dll"];
    /// In the name of a library.
    pub const LIBRARY: &str = ".dll";
}

#[cfg(not(windows))]
mod files {
    use super::Fixed;

    pub const FOLDER_END: &str = "-linux-x64";
    pub const ARCHIVE: &str = ".tar.gz";
    pub const PYTHON_SIZE: u64 = 31_012_386;
    pub const PACKAGES_SIZE: u64 = 27_000_000;
    pub const PYTHON_DISK: u64 = 260_000_000;
    pub const UV_EXE: &str = "uv-0.13.15";
    pub const UV_INSIDE: &str = "uv-x86_64-unknown-linux-gnu/uv";
    pub const UV: Fixed = Fixed {
        name: "uv-x86_64-unknown-linux-gnu.tar.gz",
        url: "https://github.com/astral-sh/uv/releases/download/0.13.15/uv-x86_64-unknown-linux-gnu.tar.gz",
        size: 17_665_243,
        sha256: "0bfe1e1319fcf977189b2cae1e39de6525f9412714a580b5c6d209d03e7dceab",
    };

    pub const CUDA: [Fixed; 3] = [
        Fixed {
            name: "nvidia_cublas-13.11.0.59-py3-none-manylinux1_x86_64.manylinux_2_5_x86_64.whl",
            url: "https://files.pythonhosted.org/packages/04/00/2e4c5fea10635a4c722f5d6e6b854ab6846ece521c0f78c6fe873a84e937/nvidia_cublas-13.11.0.59-py3-none-manylinux1_x86_64.manylinux_2_5_x86_64.whl",
            size: 401_110_711,
            sha256: "f174229685d908a1c98313d1ac6c9acb7e5072d6c8c3830c237deb8ea3789ad8",
        },
        Fixed {
            name: "nvidia_cuda_nvrtc-13.5.79-py3-none-manylinux2010_x86_64.manylinux_2_12_x86_64.whl",
            url: "https://files.pythonhosted.org/packages/8e/1d/dcba3aded6bd4a14f9dea04e701681969a2fdfe59e8e5eeb3c5559dcc294/nvidia_cuda_nvrtc-13.5.79-py3-none-manylinux2010_x86_64.manylinux_2_12_x86_64.whl",
            size: 58_985_366,
            sha256: "6aa9dc4ff34175ec50027965859672e10adeab03aecf8b1cf67ca37b2764b313",
        },
        Fixed {
            name: "nvidia_cuda_runtime-13.5.76-py3-none-manylinux2014_x86_64.manylinux_2_17_x86_64.whl",
            url: "https://files.pythonhosted.org/packages/88/50/3e587a53bc63b696945a9d40b61c30d4bf96d811883fd84f0b745a3981ce/nvidia_cuda_runtime-13.5.76-py3-none-manylinux2014_x86_64.manylinux_2_17_x86_64.whl",
            size: 2_510_506,
            sha256: "9b23c3a1cfd00e47ab730c5f74c5ae75521feb803bf4e65b7870e8b6bbff5f13",
        },
    ];
    pub const CUDA_DISK: u64 = 720_000_000;
    pub const CUDA_IN_WHEEL: [&str; 3] = ["nvidia", "cu13", "lib"];
    pub const CUDA_FILES: [&str; 3] = ["libcudart.so.13", "libcublas.so.13", "libcublasLt.so.13"];
    pub const LIBRARY: &str = ".so";
}

/// The Visual C++ runtime. Windows does not bring it and, without it, `basalt.exe` ends without a word. Microsoft's installer
/// asks for an administrator; this package of PyPI has the same files, signed by Microsoft (checked with this hash).
const MSVC: Fixed = Fixed {
    name: "msvc_runtime-14.51.36231-cp312-cp312-win_amd64.whl",
    url: "https://files.pythonhosted.org/packages/98/33/be9ef68901200813fc174a06758b4ae48ca4eb58fa783280dd879d5fd048/msvc_runtime-14.51.36231-cp312-cp312-win_amd64.whl",
    size: 2_052_033,
    sha256: "89f70d1a37bb64164cdb09d02dd82d6b1400e1310be2995b4ed5a9f23efe2222",
};
const MSVC_IN_WHEEL: [&str; 3] = ["msvc_runtime-14.51.36231.data", "data", "Scripts"];
const MSVC_DISK: u64 = 6_000_000;
/// The ones `basalt.exe` asks for.
const MSVC_FILES: [&str; 4] = ["msvcp140.dll", "msvcp140_atomic_wait.dll", "vcruntime140.dll", "vcruntime140_1.dll"];

pub fn label(v: Version) -> String {
    format!("{}.{}.{}", v.0, v.1, v.2)
}

// ------------------------------------------------------------------------------------------------ published versions

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    /// "2026-12-11"
    pub date: String,
    /// Markdown.
    pub notes: String,
    pub page: String,
    /// Folder inside its file, and its name here: "basalt-v0.7.3-windows-x64".
    pub folder: String,
    pub size: u64,
    url: String,
    sha256: String,
}

fn api_url(all: bool) -> String {
    let what = if all { "releases?per_page=30" } else { "releases/latest" };
    // debug builds can point to a local server, to try failures without a broken release
    #[cfg(debug_assertions)]
    if let Ok(u) = std::env::var("MAGMA_BASALT_URL") {
        return format!("{u}/{what}");
    }
    github::api(REPOSITORY, what)
}

fn trusted(url: &str) -> bool {
    url.starts_with(&format!("{REPOSITORY}/releases/download/"))
}

/// The releases (a list, or only one) that can be installed here, newest first. One without a hash to verify it, or from
/// another address, is left out.
fn parse_releases(v: &Value) -> Vec<Release> {
    let one = std::slice::from_ref(v);
    let list = v.as_array().map_or(one, Vec::as_slice);
    let flag = |v: &Value, key: &str| v.get(key).and_then(Value::as_bool).unwrap_or(false);
    let mut out: Vec<Release> = list
        .iter()
        .filter(|r| !flag(r, "draft") && !flag(r, "prerelease"))
        .filter_map(|r| {
            let tag = github::text(r, "tag_name");
            let version = parse_version(&tag)?;
            let folder = format!("basalt-v{}{FOLDER_END}", label(version));
            let file = github::file(r, |name| name == format!("{folder}{ARCHIVE}"), trusted).ok()?;
            Some(Release {
                version,
                date: github::date(r),
                notes: github::text(r, "body"),
                page: format!("{REPOSITORY}/releases/tag/{tag}"),
                folder,
                size: file.size,
                url: file.url,
                sha256: file.sha256,
            })
        })
        .collect();
    out.sort_by(|a, b| b.version.cmp(&a.version));
    out
}

pub fn published() -> Result<Vec<Release>, String> {
    get_releases(true)
}

fn get_releases(all: bool) -> Result<Vec<Release>, String> {
    github::get(&api_url(all))?.map(|v| parse_releases(&v)).ok_or_else(|| "HTTP 404".into())
}

// ------------------------------------------------------------------------------------------------ release notes

/// A piece of a line of the notes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    pub text: String,
    pub strong: bool,
    pub code: bool,
}

/// The points of the sections whose title starts with `title`, without links.
pub fn notes_section(notes: &str, title: &str) -> Vec<String> {
    let (mut out, mut inside): (Vec<String>, bool) = (vec![], false);
    for line in notes.lines() {
        if let Some(t) = line.strip_prefix("## ") {
            inside = t.trim().to_lowercase().starts_with(&title.to_lowercase());
        } else if inside && !line.trim().is_empty() {
            match line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
                Some(point) => out.push(point.trim().to_string()),
                // a paragraph, or what follows of the point before
                None => match out.last_mut().filter(|_| line.starts_with(' ')) {
                    Some(last) => *last = format!("{last} {}", line.trim()),
                    None => out.push(line.trim().to_string()),
                },
            }
        }
    }
    out.iter().map(|p| without_links(p)).collect()
}

/// "[text](address)" -> "text". A link at the end, after the last full stop, only says where to read more: it goes.
fn without_links(text: &str) -> String {
    let mut s = text.trim().to_string();
    while let Some(at) = s.rfind(". [").filter(|at| s.ends_with(')') && s[at + 3..].matches("](").count() == 1 && s[at + 3..].find(')') == Some(s.len() - at - 4)) {
        s.truncate(at + 1);
    }
    let mut out = String::new();
    let mut rest = s.as_str();
    while let Some(open) = rest.find('[') {
        let link = rest[open..].find("](").and_then(|mid| rest[open + mid..].find(')').map(|end| (open + mid, open + mid + end)));
        let Some((mid, end)) = link.filter(|(mid, _)| !rest[open + 1..*mid].contains('[')) else {
            out.push_str(&rest[..=open]);
            rest = &rest[open + 1..];
            continue;
        };
        out.push_str(&rest[..open]);
        out.push_str(&rest[open + 1..mid]);
        rest = &rest[end + 1..];
    }
    out + rest
}

/// The beginning of a point: its first sentence, cut if it is a long one.
pub fn first_sentence(point: &str, max: usize) -> String {
    let end = point.find(". ").map_or(point.len(), |i| i + 1);
    let sentence = &point[..end];
    if sentence.chars().count() <= max {
        return sentence.to_string();
    }
    let cut: String = sentence.chars().take(max).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |x| x.0).trim_end_matches([',', ';', ':']);
    // nothing is left open
    let close = |mark: &str| if cut.matches(mark).count() % 2 == 1 { mark.to_string() } else { String::new() };
    format!("{cut}{}…{}", close("`"), close("**"))
}

/// **bold** and `code`; *italics* are only left without their marks.
pub fn spans(text: &str) -> Vec<Span> {
    let mut out = vec![];
    for (i, part) in text.split('`').enumerate() {
        if i % 2 == 1 {
            out.push(Span { text: part.into(), code: true, strong: false });
            continue;
        }
        let before = text.split('`').take(i).step_by(2).map(|p| p.matches("**").count()).sum::<usize>();
        for (j, piece) in part.split("**").enumerate() {
            // (a pair around some words, not a product)
            let italics = piece.matches('*').count() % 2 == 0 && !piece.contains(" * ");
            let piece = if italics { piece.replace('*', "") } else { piece.to_string() };
            if !piece.is_empty() {
                out.push(Span { text: piece, strong: (before + j) % 2 == 1, code: false });
            }
        }
    }
    out
}

// ------------------------------------------------------------------------------------------------ on the disk

const EXE: &str = if cfg!(windows) { "basalt.exe" } else { "basalt" };

fn venv_python(venv: &Path) -> PathBuf {
    if cfg!(windows) { venv.join("Scripts").join("python.exe") } else { venv.join("bin").join("python") }
}

fn has_exe(dir: &Path) -> bool {
    dir.join("bin").join(EXE).is_file()
}

fn is_version_folder(dir: &Path) -> bool {
    dir.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with("basalt-v")) && has_exe(dir)
}

/// The folders of Basalt: `basalt-v*` in `home` and the one in use, whatever its name. Newest first.
fn folders(home: &Path, current: &Path) -> Vec<(Option<Version>, PathBuf)> {
    let named = |d: &Path| d.file_name().and_then(|n| parse_version(&n.to_string_lossy()));
    let mut found: Vec<PathBuf> =
        std::fs::read_dir(home).into_iter().flatten().flatten().map(|e| e.path()).filter(|d| is_version_folder(d)).collect();
    if !current.as_os_str().is_empty() && has_exe(current) && !found.iter().any(|d| d == current) {
        found.push(current.to_path_buf());
    }
    let mut out: Vec<_> = found.into_iter().map(|d| (named(&d), d)).collect();
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    pub version: Version,
    pub dir: PathBuf,
    /// Its Python and CUDA are there: it can be used at once.
    pub ready: bool,
    /// Flags it takes (None: not known).
    pub flags: Option<HashSet<String>>,
    /// Bytes that deleting it frees.
    pub size: u64,
    /// The only version, with nothing else using the Python and CUDA it shares: deleting it takes them too (and `size`
    /// counts them).
    pub alone: bool,
}

/// What is installed, newest first. Only the configured executable may answer probes.
/// Other folders get their version from the name and their flags from earlier checks, if any.
/// Without `whole`, only which ones there are: the flags and the size take a moment.
pub fn installed(cfg: &Config, before: &[Installed], whole: bool) -> Vec<Installed> {
    let current = PathBuf::from(cfg.basalt_dir.trim());
    let env = Env::of(cfg);
    let mut out: Vec<Installed> = folders(&cfg.basalt_home(), &current)
        .into_iter()
        .filter_map(|(version, dir)| {
            let selected = dir == current;
            if !selected && version.is_none() {
                return None;
            }
            let runtime_known = env.runtime(cfg, &dir).is_some();
            let mut ready = runtime_known || selected;
            let alone = alone(cfg, &dir);
            let old = before.iter().find(|i| {
                i.dir == dir && i.ready == ready && i.alone == alone && (!whole || i.size > 0 && (!selected || i.flags.is_some()))
            });
            if let Some(i) = old {
                return Some(i.clone());
            }
            let exe = if selected { cfg.executable() } else { None };
            let version = version.or_else(|| parse_version(&probe::version(cfg, exe.as_deref()?)?))?;
            let flags = if whole { exe.as_deref().and_then(|p| probe::help_flags(cfg, p)) } else { None };
            // the one in use may run with a Python of the user's: it is ready if it answers
            ready = ready && (runtime_known || !whole || flags.is_some());
            let size = match (whole, alone) {
                (false, _) => 0,
                (true, false) => folder_size(&dir, &env.cuda()),
                (true, true) => folder_size(&dir, &env.cuda()) + folder_size(&env.root, Path::new("")),
            };
            Some(Installed { version, dir, ready, flags, size, alone })
        })
        .collect();
    out.sort_by(|a, b| b.version.cmp(&a.version));
    out
}

/// Bytes of a folder, without the CUDA libraries that `cuda` also has: they are the same file twice (see `share_cuda`).
fn folder_size(dir: &Path, cuda: &Path) -> u64 {
    let mut total = 0;
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(m) = e.metadata() else { continue };
        if m.is_dir() {
            total += folder_size(&e.path(), cuda);
        } else if !(m.len() > 100_000 && cuda.join(e.file_name()).is_file()) {
            total += m.len();
        }
    }
    total
}

/// What of the user's is inside a folder: it is not deleted then.
fn belongings(cfg: &Config, dir: &Path) -> Option<String> {
    let inside = |p: &str| !p.trim().is_empty() && Path::new(p.trim()).starts_with(dir);
    let paths = [&cfg.model, &cfg.models_dir, &cfg.executable, &cfg.log_dir, &cfg.python].into_iter().chain(&cfg.env_path_prepend);
    let options = cfg.options.iter().filter(|o| matches!(o.widget.as_str(), "file" | "save")).map(|o| &o.value);
    let saved = cfg.models.values().flat_map(|m| m.values.values());
    if let Some(p) = paths.chain(options).chain(saved).find(|p| inside(p)) {
        return Some(p.clone());
    }
    fn look(dir: &Path, depth: u32) -> Option<PathBuf> {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            let is = |ext: &str| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext));
            if p.is_dir() && depth < 3 && p.file_name().is_some_and(|n| n != ".venv") {
                if let Some(found) = look(&p, depth + 1) {
                    return Some(found);
                }
            } else if p.is_file() && (is("basalt") || (depth == 0 && is("json"))) {
                return Some(p); // a model, or a configuration written by hand
            }
        }
        None
    }
    look(dir, 0).map(|p| p.to_string_lossy().to_string())
}

// ------------------------------------------------------------------------------------------------ Python and CUDA

/// What a version starts with, besides itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Runtime {
    /// None: the `.venv` of its own folder, which Basalt finds by itself.
    pub python: Option<PathBuf>,
    /// Folder of the CUDA libraries to add to the PATH. None: the ones already set are good.
    pub cuda: Option<PathBuf>,
    /// The same for the Visual C++ runtime. None: Windows has it.
    pub msvc: Option<PathBuf>,
}

fn has_msvc(dir: &Path) -> bool {
    MSVC_FILES.iter().all(|f| dir.join(f).is_file())
}

/// Does Windows have the Visual C++ runtime? (debug builds: `MAGMA_NO_MSVC`, to try without it)
fn system_msvc() -> bool {
    if cfg!(debug_assertions) && std::env::var_os("MAGMA_NO_MSVC").is_some() {
        return false;
    }
    !cfg!(windows) || std::env::var_os("SystemRoot").is_none_or(|r| has_msvc(&PathBuf::from(r).join("System32")))
}

pub fn has_cuda(dir: &Path) -> bool {
    CUDA_FILES.iter().all(|f| dir.join(f).is_file())
}

fn cuda_in(root: &Path) -> PathBuf {
    CUDA_IN_WHEEL.iter().filter(|p| !p.is_empty()).fold(root.to_path_buf(), |d, p| d.join(p))
}

pub struct Env {
    root: PathBuf,
    legacy: Option<PathBuf>,
}

const OWNER: &str = ".magma-runtime-v1";

fn redirected(m: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT includes junctions.
        if m.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    m.is_symlink()
}

fn owned(root: &Path) -> bool {
    root.symlink_metadata().is_ok_and(|m| m.is_dir() && !redirected(&m))
        && root.join(OWNER).symlink_metadata().is_ok_and(|m| m.is_file() && !redirected(&m) && m.len() == 0)
}

impl Env {
    pub fn of(cfg: &Config) -> Self {
        let home = cfg.basalt_home();
        let root = home.join("env");
        let alternate = home.join(".magma-env");
        // Never adopt a pre-existing directory. Older installations can still supply ready runtimes.
        if root.symlink_metadata().is_ok_and(|m| m.is_dir() && !redirected(&m)) && !owned(&root) {
            return Env { root: alternate, legacy: Some(root) };
        }
        if !root.exists() && owned(&alternate) {
            return Env { root: alternate, legacy: None };
        }
        Env { root, legacy: None }
    }

    /// Only the creator may mark a new directory. Check before entering any cleanup path, including on failure.
    pub(crate) fn writable(&self) -> Result<std::fs::File, Failure> {
        self.ensure_root()?;
        let parent = platform::open_parent(&self.root).map_err(|e| Failure::Other(e.to_string()))?;
        self.validate()?;
        Ok(parent)
    }

    fn ensure_root(&self) -> Result<(), Failure> {
        let failed = |e: std::io::Error| Failure::Other(e.to_string());
        if let Some(home) = self.root.parent() {
            std::fs::create_dir_all(home).map_err(failed)?;
        }
        match std::fs::create_dir(&self.root) {
            Ok(()) => {
                std::fs::File::create_new(self.root.join(OWNER)).map_err(failed)?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(failed(e)),
        }
        if !owned(&self.root) {
            return Err(Failure::Other("unverified runtime folder".into()));
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), Failure> {
        let failed = |e: std::io::Error| Failure::Other(e.to_string());
        let unsafe_path = || Failure::Other("unverified runtime folder".into());
        if !owned(&self.root) {
            return Err(unsafe_path());
        }
        for entry in std::fs::read_dir(&self.root).map_err(failed)? {
            let path = entry.map_err(failed)?.path();
            if redirected(&path.symlink_metadata().map_err(failed)?) {
                return Err(unsafe_path());
            }
            if path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("downloads")) {
                for file in std::fs::read_dir(path).map_err(failed)? {
                    let m = file.map_err(failed)?.metadata().map_err(failed)?;
                    if !m.is_file() || redirected(&m) {
                        return Err(unsafe_path());
                    }
                }
            }
        }
        Ok(())
    }

    fn ready_dir(&self, name: impl AsRef<Path>, ready: impl Fn(&Path) -> bool) -> Option<PathBuf> {
        owned(&self.root).then_some(&self.root).into_iter().chain(&self.legacy)
            .map(|d| d.join(&name))
            .find(|d| d.symlink_metadata().is_ok_and(|m| m.is_dir() && !redirected(&m)) && ready(d))
    }

    fn uv(&self) -> PathBuf {
        self.root.join(UV_EXE)
    }

    fn cuda(&self) -> PathBuf {
        self.root.join("cuda")
    }

    fn msvc(&self) -> PathBuf {
        self.root.join("msvc")
    }

    /// Unfinished downloads are kept here.
    fn downloads(&self) -> PathBuf {
        self.root.join("downloads")
    }

    /// The environment for the packages a version asks for. None if it does not say which ones.
    fn packages(&self, version: &Path) -> Option<Packages> {
        let read = |name: &str| std::fs::read(version.join(name)).ok();
        let (text, locked) = read("uv.lock").map(|t| (t, true)).or_else(|| Some((read("requirements.txt")?, false)))?;
        let python = if locked { python_wanted(&String::from_utf8_lossy(&read("pyproject.toml")?)) } else { PYTHON };
        let mut h = Sha256::new();
        // a checkout can have changed the ends of the lines
        h.update(text.into_iter().filter(|b| *b != b'\r').collect::<Vec<u8>>());
        h.update(format!("{}.{}", python.0, python.1));
        let hash: String = h.finalize().iter().take(4).map(|b| format!("{b:02x}")).collect();
        Some(Packages { dir: self.root.join(format!("packages-{hash}")), python, locked })
    }

    fn ready_python(&self, packages: &Packages) -> Option<PathBuf> {
        let dir = self.ready_dir(packages.dir.file_name()?, |dir| {
            let candidate = Packages { dir: dir.to_path_buf(), ..*packages };
            candidate.ready()
        })?;
        Some(venv_python(&dir))
    }

    /// What a version would run with. None if something has to be installed first.
    pub fn runtime(&self, cfg: &Config, version: &Path) -> Option<Runtime> {
        let python = if venv_python(&version.join(".venv")).is_file() {
            None
        } else {
            Some(self.ready_python(&self.packages(version)?)?)
        };
        let common = self.ready_dir("cuda", has_cuda);
        let own = || Some(cuda_in(&site_packages(&version.join(".venv")))).filter(|d| has_cuda(d));
        let cuda = common.or_else(own);
        if cuda.is_none() && !has_other_cuda(cfg, None) {
            return None;
        }
        let msvc = if system_msvc() { None } else { Some(self.ready_dir("msvc", has_msvc)?) };
        Some(Runtime { python, cuda, msvc })
    }
}

fn site_packages(venv: &Path) -> PathBuf {
    if cfg!(windows) {
        return venv.join("Lib").join("site-packages");
    }
    // ("lib/python3.12")
    let version = |e: &std::fs::DirEntry| e.file_name().to_string_lossy().starts_with("python3.");
    let lib = venv.join("lib");
    let dir = std::fs::read_dir(&lib).into_iter().flatten().flatten().find(version).map(|e| e.path());
    dir.unwrap_or_else(|| lib.join(format!("python{}.{}", PYTHON.0, PYTHON.1))).join("site-packages")
}

/// Are the libraries in the folders the user set or where the system looks for them? `outside`: not counting the ones inside a
/// version of Basalt, which would go with it.
fn has_other_cuda(cfg: &Config, outside: Option<&Path>) -> bool {
    let set = cfg.env_path_prepend.iter().map(|p| PathBuf::from(p.trim())).filter(|p| match outside {
        Some(home) => !in_a_version(p, home, Path::new(cfg.basalt_dir.trim())),
        None => true,
    });
    set.chain(platform::library_folders(CUDA_FILES[1])).any(|d| has_cuda(&d))
}

fn in_a_version(p: &Path, home: &Path, current: &Path) -> bool {
    p.starts_with(current) || p.ancestors().any(|a| a.parent() == Some(home) && is_version_folder(a))
}

/// "requires-python = ">=3.13"" -> (3, 13), if it is more than usual.
fn python_wanted(pyproject: &str) -> (u32, u32) {
    let line = pyproject.lines().find(|l| l.trim_start().starts_with("requires-python")).unwrap_or("");
    let wanted = line.split_once(">=").and_then(|(_, v)| {
        let mut n = v.split(|c: char| !c.is_ascii_digit()).map(str::parse::<u32>);
        Some((n.next()?.ok()?, n.next()?.ok()?))
    });
    wanted.unwrap_or(PYTHON).max(PYTHON)
}

struct Packages {
    dir: PathBuf,
    python: (u32, u32),
    /// The version brings `uv.lock` (since 0.8); if not, `requirements.txt`.
    locked: bool,
}

impl Packages {
    fn python_exe(&self) -> PathBuf {
        venv_python(&self.dir)
    }

    /// Written when the environment is complete, with its place: one that was moved does not work.
    fn mark(&self) -> PathBuf {
        self.dir.join("magma-ready")
    }

    fn ready(&self) -> bool {
        std::fs::read(self.mark()).is_ok_and(|place| place == self.dir.to_string_lossy().as_bytes()) && self.python_exe().is_file()
    }
}

// ------------------------------------------------------------------------------------------------ installing

/// What to install: a release, or a folder that is already here without its Python.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Release(Release),
    Folder(Version, PathBuf),
}

impl Target {
    fn version(&self) -> Version {
        match self {
            Target::Release(r) => r.version,
            Target::Folder(v, _) => *v,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Basalt(Step),
    Unpack,
    Cuda(Step),
    /// The Visual C++ runtime.
    Msvc,
    Python,
    Check,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Active {
    pub version: Version,
    pub stage: Stage,
    /// Bytes of the download of this stage.
    pub size: u64,
    pub speed: f64,
}

impl Active {
    /// How far the whole installation is, by what each part usually takes.
    pub fn fraction(&self) -> f32 {
        let of = |s: &Step| {
            let (Step::Checking(n, _) | Step::Connecting(n) | Step::Downloading(n)) = s;
            (*n as f32 / self.size.max(1) as f32).min(1.0)
        };
        match &self.stage {
            Stage::Basalt(s) => 0.4 * of(s),
            Stage::Unpack => 0.4,
            Stage::Cuda(s) => 0.45 + 0.35 * of(s),
            Stage::Msvc | Stage::Python => 0.8,
            Stage::Check => 0.95,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    /// Bytes missing on the disk.
    NoSpace(u64),
    /// It did not answer, or not with its version.
    DoesNotStart(String),
    /// Something of the user's is inside the folder.
    Belongings(String),
    Delete(String),
    Other(String),
}

impl From<download::Error> for Stop {
    fn from(e: download::Error) -> Self {
        match e {
            download::Error::Cancelled => Stop::Cancelled,
            download::Error::Failed(e) => Stop::Failed(Failure::Other(e)),
        }
    }
}

impl From<std::io::Error> for Stop {
    fn from(e: std::io::Error) -> Self {
        Stop::Failed(Failure::Other(e.to_string()))
    }
}

#[derive(Debug, PartialEq)]
enum Stop {
    Cancelled,
    Failed(Failure),
}

/// What installing something downloads and takes on the disk, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Needs {
    pub basalt: u64,
    pub python: u64,
    pub cuda: u64,
    pub msvc: u64,
    pub disk: u64,
}

impl Needs {
    pub fn download(&self) -> u64 {
        self.basalt + self.python + self.cuda + self.msvc
    }
}

/// The most it can be: which packages a release asks for is only known once it is downloaded.
pub fn needs(cfg: &Config, target: &Target) -> Needs {
    let env = Env::of(cfg);
    let mut n = Needs::default();
    let mut packages = true;
    match target {
        // unpacked it takes about two and a half times its size, and for a moment the zip is there too
        Target::Release(r) => (n.basalt, n.disk) = (r.size, r.size * 7 / 2),
        Target::Folder(_, dir) => {
            let own = venv_python(&dir.join(".venv")).is_file();
            packages = !own && env.packages(dir).and_then(|p| env.ready_python(&p)).is_none();
        }
    }
    if packages {
        let uv = if env.uv().is_file() { 0 } else { UV.size };
        let python = if env.root.join("python").is_dir() { 0 } else { PYTHON_SIZE };
        n.python = uv + python + PACKAGES_SIZE;
        n.disk += uv * 4 + PYTHON_DISK;
    }
    if cuda_source(cfg, &env).is_none() {
        n.cuda = CUDA.iter().map(|f| f.size).sum();
        n.disk += n.cuda + CUDA_DISK;
    }
    if !system_msvc() && env.ready_dir("msvc", has_msvc).is_none() {
        n.msvc = MSVC.size;
        n.disk += MSVC.size + MSVC_DISK;
    }
    n
}

/// Where the libraries are already: nothing has to be downloaded then.
fn cuda_source(cfg: &Config, env: &Env) -> Option<CudaSource> {
    if env.ready_dir("cuda", has_cuda).is_some() || has_other_cuda(cfg, Some(&cfg.basalt_home())) {
        return Some(CudaSource::Ready);
    }
    let set = cfg.env_path_prepend.iter().map(|p| PathBuf::from(p.trim()));
    let venvs = folders(&cfg.basalt_home(), Path::new(cfg.basalt_dir.trim())).into_iter().map(|(_, d)| cuda_in(&site_packages(&d.join(".venv"))));
    set.chain(venvs).find(|d| has_cuda(d)).map(CudaSource::Version)
}

enum CudaSource {
    /// In a place that no version takes with it.
    Ready,
    /// Inside a version: they are shared.
    Version(PathBuf),
}

/// The package hash is only known after extraction. Pin existing candidates
/// before any progress callback, then clean only the one actually needed.
struct Components {
    root: platform::InstallDir,
    dirs: Vec<platform::InstallDir>,
}

impl Components {
    fn pin(env: &Env) -> std::io::Result<Self> {
        let root = platform::InstallDir::runtime(&env.root, None)?;
        let mut dirs = Vec::new();
        for entry in std::fs::read_dir(&env.root)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let packages = name.strip_prefix("packages-").is_some_and(|s| s.len() == 8 && s.bytes().all(|b| b.is_ascii_hexdigit()));
            if (matches!(name, "cuda" | "msvc") || packages) && entry.file_type()?.is_dir() {
                dirs.push(platform::InstallDir::runtime(&entry.path(), None)?);
            }
        }
        root.check()?;
        Ok(Self { root, dirs })
    }

    fn clear(&mut self, path: &Path) -> std::io::Result<()> {
        use std::io::ErrorKind;
        self.root.check()?;
        if !owned(&self.root.path) || path.parent() != Some(self.root.path.as_path()) {
            return Err(ErrorKind::PermissionDenied.into());
        }
        if let Some(i) = self.dirs.iter().position(|d| d.path == path) {
            self.dirs.swap_remove(i).clean()?;
        }
        match path.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
            Ok(_) => Err(ErrorKind::AlreadyExists.into()),
        }
    }
}

struct Work<'a> {
    cfg: &'a Config,
    env: Env,
    tmp: &'a Path,
    cancel: &'a AtomicBool,
    report: &'a dyn Fn(Stage, u64),
}

struct Archive {
    checked: platform::CheckedDownload,
    _guard: download::Guard,
    #[cfg(target_os = "linux")]
    wheel: bool,
}

/// Prefer the Windows system tar because other versions on PATH may not read zip files.
fn tar() -> Command {
    let system = std::env::var_os("SystemRoot").map(|r| PathBuf::from(r).join("System32").join("tar.exe"));
    Command::new(system.filter(|t| t.is_file()).unwrap_or_else(|| "tar".into()))
}

impl Work<'_> {
    fn fetch(&self, name: &str, url: &str, size: u64, sha256: &str, stage: &dyn Fn(Step) -> (Stage, u64)) -> Result<Archive, Stop> {
        std::fs::create_dir_all(self.env.downloads())?;
        let dest = self.env.downloads().join(name);
        let job = Job { url, dest: &dest, size, sha256 };
        let guard = download::fetch(&job, self.cancel, &|step| {
            let (stage, size) = stage(step);
            (self.report)(stage, size)
        })?;
        // The lock coordinates Magma instances. Verify the exact handle that
        // the extractor will read, even when fetch reused an existing file.
        let mut checked = platform::CheckedDownload::open(&dest)?;
        if !download::matches_download(&checked.file, &job, self.cancel, &|_| {})? {
            return Err(Stop::Failed(Failure::Other("SHA-256 mismatch".into())));
        }
        checked.file.rewind()?;
        Ok(Archive {
            checked,
            _guard: guard,
            #[cfg(target_os = "linux")]
            wheel: name.ends_with(".whl"),
        })
    }

    /// Runs a program to its end. Its error is the line that says it.
    fn run(&self, cmd: Command, timeout: Duration) -> Result<(), Stop> {
        self.run_with_input(cmd, timeout, Stdio::null())
    }

    fn run_with_input(&self, mut cmd: Command, timeout: Duration, input: Stdio) -> Result<(), Stop> {
        platform::no_window(&mut cmd);
        let mut child = cmd.stdin(input).stdout(Stdio::null()).stderr(Stdio::piped()).spawn()?;
        let mut err = child.stderr.take();
        let reader = std::thread::spawn(move || {
            let mut bytes = vec![];
            let _ = err.as_mut().map(|e| e.read_to_end(&mut bytes));
            String::from_utf8_lossy(&bytes).to_string()
        });
        let start = Instant::now();
        let status = loop {
            if let Some(s) = child.try_wait()? {
                break s;
            }
            let cancelled = self.cancel.load(Ordering::SeqCst);
            if cancelled || start.elapsed() > timeout {
                let _ = child.kill();
                let _ = child.wait();
                return Err(if cancelled { Stop::Cancelled } else { Stop::Failed(Failure::Other("timeout".into())) });
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let text = reader.join().unwrap_or_default();
        if status.success() { Ok(()) } else { Err(Stop::Failed(Failure::Other(error_line(&text)))) }
    }

    fn unpack(&self, archive: Archive, to: &Path) -> Result<(), Stop> {
        let check = || -> Result<(), Stop> {
            if self.cancel.load(Ordering::SeqCst) {
                return Err(Stop::Cancelled);
            }
            if !archive.checked.still_present()? {
                return Err(Stop::Failed(Failure::Other("invalid download file".into())));
            }
            Ok(())
        };
        check()?;
        std::fs::create_dir_all(to)?;
        let input = archive.checked.file.try_clone()?;
        #[cfg(target_os = "linux")]
        if archive.wheel {
            crate::wheel::unpack(input, to, self.cancel).map_err(|e| match e.kind() {
                std::io::ErrorKind::Interrupted => Stop::Cancelled,
                _ => e.into(),
            })?;
            return check();
        }
        // Windows tar reads zip and wheel files. Linux tar needs explicit gzip on stdin.
        let mut cmd = tar();
        cmd.arg(if ARCHIVE == ".tar.gz" { "-xzf" } else { "-xf" }).arg("-").arg("-C").arg(to);
        self.run_with_input(cmd, Duration::from_secs(600), input.into())?;
        check()
    }

    fn install(&self, target: &Target, mut components: Components) -> Result<(PathBuf, HashSet<String>), Stop> {
        let needs = needs(self.cfg, target);
        let tmp = self.tmp;
        // what an earlier download left is already counted as taken
        let part = folder_size(&self.env.downloads(), Path::new(""));
        let room = (needs.disk + DISK_MARGIN).saturating_sub(part);
        if let Some(free) = disk_free(tmp).filter(|f| *f < room) {
            return Err(Stop::Failed(Failure::NoSpace(room - free)));
        }
        let checked = match target {
            Target::Folder(_, dir) => {
                self.prepare(dir, &mut components)?;
                (dir.clone(), self.check(dir, target.version())?)
            }
            Target::Release(r) => {
                let place = self.cfg.basalt_home().join(&r.folder);
                if place.exists() {
                    return Err(Stop::Failed(Failure::Other(crate::i18n::VERSION_FOLDER_EXISTS.into())));
                }
                let zip = self.fetch(&format!("{}{ARCHIVE}", r.folder), &r.url, r.size, &r.sha256, &|s| (Stage::Basalt(s), r.size))?;
                (self.report)(Stage::Unpack, 0);
                self.unpack(zip, tmp)?;
                let new = tmp.join(&r.folder);
                self.prepare(&new, &mut components)?;
                let flags = self.check(&new, r.version)?;
                // its place at the end: what is there always works
                rename(&new, &place)?;
                (place, flags)
            }
        };
        Ok(checked)
    }

    /// Makes sure that the Python and the CUDA a version needs are there.
    fn prepare(&self, version: &Path, components: &mut Components) -> Result<(), Stop> {
        let libraries = match cuda_source(self.cfg, &self.env) {
            Some(CudaSource::Ready) => None,
            Some(CudaSource::Version(from)) => {
                let to = self.tmp.join("cuda");
                share_cuda(&from, &to)?;
                Some(to)
            }
            None => Some(self.download_cuda()?),
        };
        if let Some(libraries) = libraries {
            if !has_cuda(&libraries) {
                return Err(Stop::Failed(Failure::Other("the CUDA packages do not have the libraries".into())));
            }
            components.clear(&self.env.cuda())?;
            rename(&libraries, &self.env.cuda())?;
        }
        if !system_msvc() && self.env.ready_dir("msvc", has_msvc).is_none() {
            (self.report)(Stage::Msvc, 0);
            let wheel = self.fetch(MSVC.name, MSVC.url, MSVC.size, MSVC.sha256, &|_| (Stage::Msvc, 0))?;
            let to = self.tmp.join("msvc");
            self.unpack(wheel, &to)?;
            components.clear(&self.env.msvc())?;
            rename(&MSVC_IN_WHEEL.iter().fold(to, |d, p| d.join(p)), &self.env.msvc())?;
        }
        if venv_python(&version.join(".venv")).is_file() {
            return Ok(());
        }
        (self.report)(Stage::Python, 0);
        let none = || Stop::Failed(Failure::Other("no uv.lock or requirements.txt in this version".into()));
        let packages = self.env.packages(version).ok_or_else(none)?;
        if self.env.ready_python(&packages).is_some() {
            return Ok(());
        }
        if !self.env.uv().is_file() {
            let zip = self.fetch(UV.name, UV.url, UV.size, UV.sha256, &|_| (Stage::Python, 0))?;
            let to = self.tmp.join("uv");
            self.unpack(zip, &to)?;
            rename(&to.join(UV_INSIDE), &self.env.uv())?;
        }
        components.clear(&packages.dir)?; // one that was not finished
        let python = format!("{}.{}", packages.python.0, packages.python.1);
        let limit = Duration::from_secs(1800);
        if packages.locked {
            let mut sync = self.uv();
            sync.args(["sync", "--frozen", "--no-dev", "--no-build", "--python", &python, "--project"]).arg(version);
            sync.env("UV_PROJECT_ENVIRONMENT", &packages.dir);
            self.run(sync, limit)?;
        } else {
            let mut venv = self.uv();
            venv.args(["venv", "--python", &python]).arg(&packages.dir);
            self.run(venv, limit)?;
            let mut pip = self.uv();
            pip.args(["pip", "install", "--only-binary", ":all:", "--python"]).arg(&packages.dir);
            pip.arg("-r").arg(version.join("requirements.txt"));
            self.run(pip, limit)?;
        }
        std::fs::write(packages.mark(), packages.dir.to_string_lossy().as_bytes())?;
        Ok(())
    }

    /// uv with everything of its own inside `env`: no settings, cache, Python or registry of the user.
    fn uv(&self) -> Command {
        let mut cmd = Command::new(self.env.uv());
        for (key, _) in std::env::vars_os() {
            let name = key.to_string_lossy().to_uppercase();
            if name.starts_with("UV_") || ["VIRTUAL_ENV", "PYTHONHOME", "PYTHONPATH", "CONDA_PREFIX"].contains(&name.as_str()) {
                cmd.env_remove(key);
            }
        }
        cmd.current_dir(&self.env.root)
            .env("UV_PYTHON_INSTALL_DIR", self.env.root.join("python"))
            .env("UV_CACHE_DIR", self.tmp.join("cache"))
            .env("UV_PYTHON_PREFERENCE", "only-managed")
            .env("UV_PYTHON_INSTALL_BIN", "0")
            .env("UV_PYTHON_INSTALL_REGISTRY", "0")
            .env("UV_NO_CONFIG", "1")
            .env("UV_NO_PROGRESS", "1")
            // the certificates of the system, like the rest of the app
            .env("UV_SYSTEM_CERTS", "1");
        cmd
    }

    fn download_cuda(&self) -> Result<PathBuf, Stop> {
        let total: u64 = CUDA.iter().map(|f| f.size).sum();
        let to = self.tmp.join("cuda");
        let mut before = 0;
        for f in &CUDA {
            let add = |s: Step| match s {
                Step::Checking(n, all) => Step::Checking(before + n, before + all),
                Step::Connecting(n) => Step::Connecting(before + n),
                Step::Downloading(n) => Step::Downloading(before + n),
            };
            let wheel = self.fetch(f.name, f.url, f.size, f.sha256, &|s| (Stage::Cuda(add(s)), total))?;
            self.unpack(wheel, &to)?;
            before += f.size;
        }
        Ok(cuda_in(&to))
    }

    /// Does it run here? `serve --help` is answered by its server, so it tries Python and its packages too.
    fn check(&self, dir: &Path, version: Version) -> Result<HashSet<String>, Stop> {
        (self.report)(Stage::Check, 0);
        let fail = |what: &str| Stop::Failed(Failure::DoesNotStart(what.into()));
        let runtime = self.env.runtime(self.cfg, dir).ok_or_else(|| fail("Python / CUDA"))?;
        let mut cfg = self.cfg.clone();
        cfg.use_install(dir, &runtime);
        let exe = dir.join("bin").join(EXE);
        if probe::version(&cfg, &exe).as_deref().and_then(parse_version) != Some(version) {
            return Err(fail("--version"));
        }
        // (it ends as soon as it answers: the limit only counts when it is slow)
        probe::help_flags_within(&cfg, &exe, Duration::from_secs(180)).ok_or_else(|| fail("serve --help"))
    }
}

/// What a program says went wrong: the line that starts with "error", or the last one.
fn error_line(text: &str) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let line = lines.iter().find(|l| l.to_lowercase().starts_with("error")).or(lines.last()).copied().unwrap_or("?");
    line.chars().take(200).collect()
}

/// Puts the libraries of a version in `to`. On the same disk they are the same file with two names: no time, no room, and
/// they stay when that version is deleted.
fn share_cuda(from: &Path, to: &Path) -> Result<(), Stop> {
    std::fs::create_dir(to)?;
    for e in std::fs::read_dir(from)?.flatten() {
        let p = e.path();
        // ("libcublas.so.13" has its version after)
        if e.file_name().to_string_lossy().to_lowercase().contains(LIBRARY) {
            let dest = to.join(e.file_name());
            if std::fs::hard_link(&p, &dest).is_err() {
                std::fs::copy(&p, &dest)?;
            }
        }
    }
    Ok(())
}

/// The antivirus can have something just written open for a moment.
fn rename(from: &Path, to: &Path) -> Result<(), Stop> {
    let mut tries = 0;
    loop {
        match platform::rename_new(from, to) {
            Err(e) if tries >= 40 || matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::AlreadyExists) => return Err(e.into()),
            Err(_) => tries += 1,
            Ok(()) => return Ok(()),
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

// ------------------------------------------------------------------------------------------------ state and threads

#[derive(Clone, Default)]
pub struct State {
    /// Newest first. Only the latest one until the whole list is asked for.
    pub releases: Vec<Release>,
    pub checking: bool,
    /// The whole list is here.
    pub complete: bool,
    pub error: Option<String>,
    pub installed: Vec<Installed>,
    pub active: Option<Active>,
    /// Last installation or deletion that failed, and why.
    pub failed: Option<(Version, Failure)>,
}

impl State {
    /// The newest release, if it is newer than the version in use.
    pub fn newer(&self, current: Option<Version>) -> Option<&Release> {
        self.releases.first().filter(|r| current.is_some_and(|c| r.version > c))
    }
}

type Notify = Arc<dyn Fn() + Send + Sync>;

pub struct Versions {
    state: Arc<Mutex<State>>,
    /// The folder just installed, for the window to start using it.
    done: Arc<Mutex<Option<PathBuf>>>,
    cancel: Arc<AtomicBool>,
    notify: Notify,
}

fn update(state: &Mutex<State>, notify: &Notify, f: impl FnOnce(&mut State)) {
    if let Ok(mut s) = state.lock() {
        f(&mut s);
    }
    notify();
}

impl Versions {
    pub fn new(notify: Notify) -> Self {
        Versions { state: Default::default(), done: Default::default(), cancel: Default::default(), notify }
    }

    pub fn state(&self) -> State {
        self.state.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn active(&self) -> Option<Active> {
        self.state.lock().ok().and_then(|s| s.active.clone())
    }

    /// Asks GitHub for the latest release, or for all of them, in the background.
    pub fn check(&self, all: bool) {
        match self.state.lock() {
            Ok(mut s) if !s.checking => (s.checking, s.error) = (true, None),
            _ => return,
        }
        let (state, notify) = (self.state.clone(), self.notify.clone());
        std::thread::spawn(move || {
            let result = get_releases(all);
            update(&state, &notify, |s| {
                s.checking = false;
                match result {
                    Ok(found) => {
                        let others = std::mem::take(&mut s.releases).into_iter().filter(|o| !all && !found.iter().any(|f| f.version == o.version));
                        let mut releases: Vec<Release> = others.chain(found.iter().cloned()).collect();
                        releases.sort_by(|a, b| b.version.cmp(&a.version));
                        s.releases = releases;
                        s.complete |= all;
                    }
                    Err(e) => s.error = Some(e),
                }
            });
        });
    }

    /// Looks at the disk, in the background.
    pub fn look(&self, cfg: &Config, whole: bool) {
        let (state, notify, cfg) = (self.state.clone(), self.notify.clone(), cfg.clone());
        std::thread::spawn(move || {
            let before = state.lock().map(|s| s.installed.clone()).unwrap_or_default();
            let now = installed(&cfg, &before, whole);
            update(&state, &notify, |s| s.installed = now);
        });
    }

    /// Installs a version, in the background; what was already downloaded of it is kept.
    pub fn install(&self, cfg: &Config, target: &Target) {
        let version = target.version();
        match self.state.lock() {
            Ok(mut s) if s.active.is_none() => {
                (s.active, s.failed) = (Some(Active { version, stage: Stage::Basalt(Step::Downloading(0)), size: 0, speed: 0.0 }), None);
            }
            _ => return, // one at a time
        }
        self.cancel.store(false, Ordering::SeqCst);
        let (state, notify, cancel, done) = (self.state.clone(), self.notify.clone(), self.cancel.clone(), self.done.clone());
        let (cfg, target) = (cfg.clone(), target.clone());
        std::thread::spawn(move || {
            let result = install(&cfg, &target, &cancel, &|a| update(&state, &notify, |s| s.active = Some(a)));
            let before = state.lock().map(|s| s.installed.clone()).unwrap_or_default();
            let now = installed(&cfg, &before, true);
            update(&state, &notify, |s| {
                s.active = None;
                s.installed = now;
                match result {
                    Ok((dir, flags)) => {
                        // Keep the compatibility check for automatic switching without running the new binary again.
                        if let Some(i) = s.installed.iter_mut().find(|i| i.dir == dir) {
                            i.flags = Some(flags);
                        }
                        if let Ok(mut d) = done.lock() {
                            *d = Some(dir);
                        }
                    }
                    Err(f) => s.failed = f.map(|f| (version, f)),
                }
            });
        });
    }

    pub fn take_done(&self) -> Option<PathBuf> {
        self.done.lock().ok().and_then(|mut d| d.take())
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    /// Deletes a version from the disk, in the background. Never the one in use. `with_runtime`: what the user was told
    /// (`Installed::alone`), so that the Python and CUDA it shared go too if it is still the only one.
    pub fn delete(&self, cfg: &Config, version: Version, dir: &Path, with_runtime: bool) {
        let (state, notify, cfg, dir) = (self.state.clone(), self.notify.clone(), cfg.clone(), dir.to_path_buf());
        std::thread::spawn(move || {
            let failed = delete(&cfg, &dir, with_runtime).err().map(|f| (version, f));
            update(&state, &notify, |s| {
                if failed.is_none() {
                    s.installed.retain(|i| i.dir != dir);
                }
                s.failed = failed;
            });
        });
    }
}

/// Installs a version beside the others and returns its folder. Err(None): cancelled. Whatever happens, what was
/// installed before stays as it was.
pub fn install(cfg: &Config, target: &Target, cancel: &AtomicBool, progress: &dyn Fn(Active)) -> Result<(PathBuf, HashSet<String>), Option<Failure>> {
    let meter = Mutex::new(Meter::default());
    let report = |stage: Stage, size: u64| {
        let speed = match &stage {
            Stage::Basalt(step) | Stage::Cuda(step) => match meter.lock().ok().and_then(|mut m| m.tick(*step, Instant::now())) {
                Some(s) => s,
                None => return, // too soon to say it again
            },
            _ => 0.0,
        };
        progress(Active { version: target.version(), stage, size, speed });
    };
    if cancel.load(Ordering::SeqCst) {
        return Err(None);
    }
    let home = cfg.basalt_home();
    std::fs::create_dir_all(&home).map_err(|e| Some(Failure::Other(e.to_string())))?;
    // Installations share the runtime and clear all downloads on success.
    let _guard = download::lock(&home.join(".magma-install")).map_err(|e| Some(Failure::Other(e)))?;
    let env = Env::of(cfg);
    env.ensure_root().map_err(Some)?;
    clear_stale(&env, &_guard);
    let components = Components::pin(&env).map_err(|e| Some(Failure::Other(e.to_string())))?;
    let scratch = platform::InstallDir::scratch(&env.root).map_err(|e| Some(Failure::Other(e.to_string())))?;
    let work = Work { cfg, env, tmp: &scratch.path, cancel, report: &report };
    let result = with_downloads(&work.env, || work.install(target, components));
    let _ = scratch.clean();
    result.map_err(|e| match e {
        Stop::Cancelled => None,
        Stop::Failed(f) => Some(f),
    })
}

fn with_downloads<T>(env: &Env, install: impl FnOnce() -> Result<T, Stop>) -> Result<T, Stop> {
    let downloads = platform::InstallDir::downloads(&env.root)?;
    env.validate().map_err(Stop::Failed)?;
    downloads.check()?;
    let result = install()?;
    if owned(&env.root) {
        let _ = downloads.clean();
    }
    Ok(result)
}

pub fn delete(cfg: &Config, dir: &Path, with_runtime: bool) -> Result<(), Failure> {
    let guard = download::lock(&cfg.basalt_home().join(".magma-install")).map_err(Failure::Other)?;
    // Only if the user was told and it is still so with the lock held.
    if with_runtime && alone(cfg, dir) {
        return delete_all_locked(cfg, &guard, || {});
    }
    let result = delete_locked(cfg, dir, &guard, None);
    clear_stale(&Env::of(cfg), &guard);
    result
}

/// Is it the only version in its folder, with a runtime of Magma's that the settings do not use? Then deleting it
/// takes the Python and CUDA too: nothing else would ever use them, and nothing else would show them.
fn alone(cfg: &Config, dir: &Path) -> bool {
    let env = Env::of(cfg);
    let used = |p: &str| !p.trim().is_empty() && Path::new(p.trim()).starts_with(&env.root);
    let versions = folders(&cfg.basalt_home(), Path::new(""));
    owned(&env.root)
        && matches!(versions.as_slice(), [(_, only)] if only == dir)
        && Path::new(cfg.basalt_dir.trim()) != dir
        && !used(&cfg.python)
        && !cfg.env_path_prepend.iter().any(|p| used(p))
}

/// Removes what an installation or a removal left in the runtime when it ended abruptly (a closed program, a crash):
/// a whole unpacked version can stay there. Only with the installation lock held, so no other one is using them,
/// only in a runtime of Magma's without links in it (`validate`), and only folders with the names Magma gives them.
/// Best effort.
fn clear_stale(env: &Env, _guard: &download::Guard) {
    if env.validate().is_err() {
        return;
    }
    for entry in std::fs::read_dir(&env.root).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if platform::is_staging_name(&name) && entry.file_type().is_ok_and(|t| t.is_dir()) {
            if let Ok(stale) = platform::InstallDir::stale(&env.root, &name) {
                let _ = stale.clean();
            }
        }
    }
}

fn delete_locked(cfg: &Config, dir: &Path, _guard: &download::Guard, runtime: Option<&platform::InstallDir>) -> Result<(), Failure> {
    let failed = |e: std::io::Error| Failure::Delete(e.to_string());
    if dir == Path::new(cfg.basalt_dir.trim()) {
        return Err(Failure::Delete("in use".into()));
    }
    let version = platform::open_version(dir).map_err(failed)?;
    if !has_exe(dir) {
        return Err(Failure::Delete("in use".into()));
    }
    if let Some(what) = belongings(cfg, dir) {
        return Err(Failure::Belongings(what));
    }
    let (root, parent) = if let Some(runtime) = runtime {
        if !owned(&runtime.path) {
            return Err(Failure::Delete("unverified runtime folder".into()));
        }
        (runtime.path.clone(), runtime.checked_handle().map_err(failed)?)
    } else {
        let env = Env::of(cfg);
        let parent = env.writable()?;
        (env.root, parent)
    };
    let gone = platform::InstallDir::stage_version(&root, parent, dir, version).map_err(failed)?;
    if !owned(&root) {
        return Err(Failure::Delete("unverified runtime folder".into()));
    }
    gone.clean().map_err(failed)
}

/// Takes away every version in the folder of `cfg` and what they share: for an installation that is cancelled. `cfg` is
/// no longer using any of them.
pub fn delete_all(cfg: &Config) -> Result<(), Failure> {
    delete_all_with(cfg, || {})
}

fn delete_all_with(cfg: &Config, before_cleanup: impl FnOnce()) -> Result<(), Failure> {
    if !cfg.basalt_home().try_exists().map_err(|e| Failure::Other(e.to_string()))? {
        return Ok(());
    }
    let guard = download::lock(&cfg.basalt_home().join(".magma-install")).map_err(Failure::Other)?;
    delete_all_locked(cfg, &guard, before_cleanup)
}

fn delete_all_locked(cfg: &Config, guard: &download::Guard, before_cleanup: impl FnOnce()) -> Result<(), Failure> {
    let env = Env::of(cfg);
    let failed = |e: std::io::Error| Failure::Delete(e.to_string());
    let existing = platform::InstallDir::runtime(&env.root, None);
    let versions = folders(&cfg.basalt_home(), Path::new(""));
    let runtime = match existing {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if versions.is_empty() {
                return Ok(());
            }
            platform::InstallDir::runtime(&env.root, Some(OWNER)).map_err(failed)?
        }
        result => result.map_err(failed)?,
    };
    runtime.check().map_err(failed)?;
    if versions.is_empty() && !owned(&env.root) {
        return Ok(());
    }
    env.validate()?;
    for (_, dir) in versions {
        delete_locked(cfg, &dir, &guard, Some(&runtime))?;
    }
    before_cleanup();
    runtime.check().map_err(failed)?;
    env.validate()?;
    runtime.clean().map_err(failed)
}

/// Bytes of everything `delete_all` deletes.
pub fn size_of_all(cfg: &Config) -> u64 {
    let env = Env::of(cfg);
    let versions: u64 = folders(&cfg.basalt_home(), Path::new("")).iter().map(|f| folder_size(&f.1, &env.cuda())).sum();
    versions + if owned(&env.root) { folder_size(&env.root, Path::new("")) } else { 0 }
}

/// Does the folder have a version, or something they share? Then an installation there is not only its own.
pub fn any(cfg: &Config) -> bool {
    let env = Env::of(cfg);
    env.legacy.is_some() || env.root.symlink_metadata().is_ok() || !folders(&cfg.basalt_home(), Path::new("")).is_empty()
}

/// Debug builds with `--snapshot`: `MAGMA_VERSIONS_DEMO=available|installing|failed` shows that state.
#[cfg(debug_assertions)]
pub fn demo(v: &Versions) {
    let what = std::env::var("MAGMA_VERSIONS_DEMO").unwrap_or_default();
    let version = (0, 7, 3);
    update(&v.state, &v.notify, |s| match what.as_str() {
        "installing" => s.active = Some(Active { version, stage: Stage::Cuda(Step::Downloading(150_000_000)), size: 436_000_000, speed: 3e7 }),
        "failed" => s.failed = Some((version, Failure::Other("SHA-256 mismatch".into()))),
        _ => {}
    });
    if !what.is_empty() {
        v.check(false);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    pub fn release(version: Version) -> Release {
        parse_releases(&published(&format!("v{}", label(version)))).remove(0)
    }

    fn published(tag: &str) -> Value {
        let name = format!("basalt-{tag}{FOLDER_END}{ARCHIVE}");
        json!({
            "tag_name": tag, "draft": false, "prerelease": false, "published_at": "2026-12-11T01:54:08Z", "body": "# x",
            "assets": [
                {"name": format!("basalt-{tag}-other-arm64{ARCHIVE}"), "size": 5, "digest": "sha256:00", "browser_download_url": "x"},
                {"name": name, "size": 81_687_865, "digest": format!("sha256:{}", "Ab".repeat(32)),
                 "browser_download_url": format!("{REPOSITORY}/releases/download/{tag}/{name}")}
            ]
        })
    }

    fn home(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("magma-test-versions-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn touch(p: &Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    /// A version with its program and the packages it asks for.
    fn version(home: &Path, v: &str, requirements: &str) -> PathBuf {
        let dir = home.join(format!("basalt-v{v}{FOLDER_END}"));
        touch(&dir.join("bin").join(EXE), "");
        touch(&dir.join("requirements.txt"), requirements);
        dir
    }

    fn libraries(dir: &Path) {
        CUDA_FILES.iter().for_each(|f| touch(&dir.join(f), f));
    }

    #[cfg(unix)]
    #[test]
    fn scans_only_probe_the_configured_executable() {
        use std::os::unix::fs::PermissionsExt;
        let h = home("scan");
        let fake = |exe: &Path| {
            touch(exe, "#!/bin/sh\necho \"$*\" >> calls\necho '0.7.3 --one --two --three --four --five'\n");
            std::fs::set_permissions(exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        let unnamed = h.join("basalt-vother");
        let sibling = version(&h, "0.8.0", "numpy==1");
        let current = h.join("custom");
        for dir in [&unnamed, &sibling, &current] {
            fake(&dir.join("bin").join(EXE));
        }
        touch(&venv_python(&sibling.join(".venv")), "");
        libraries(&cuda_in(&site_packages(&sibling.join(".venv"))));
        let custom = current.join("chosen");
        fake(&custom);
        touch(&current.join("bin").join(EXE), "#!/bin/sh\ntouch wrong\n");
        let cfg = Config {
            basalt_dir: current.to_string_lossy().into(),
            executable: custom.to_string_lossy().into(),
            ..Config::default()
        };
        let quick = installed(&cfg, &[], false);
        let full = installed(&cfg, &quick, true);
        for dir in [&unnamed, &sibling] {
            assert!(!dir.join("calls").exists(), "unexpected probe in {}", dir.display());
        }
        assert!(!current.join("wrong").exists());
        assert_eq!(full.len(), 2);
        assert_eq!(full[0].dir, sibling);
        assert!(full[0].ready && full[0].flags.is_none());
        assert_eq!(full[1].version, (0, 7, 3));
        assert!(full[1].ready && full[1].flags.as_ref().unwrap().contains("--five"));
        let calls = std::fs::read_to_string(current.join("calls")).unwrap();
        assert!(calls.contains("--version") && calls.contains("serve --help"));
        let _ = std::fs::remove_dir_all(h);
    }

    #[test]
    fn only_releases_that_can_be_installed() {
        let mut no_hash = published("v0.9.0");
        no_hash["assets"][1]["digest"] = Value::Null;
        let mut elsewhere = published("v0.9.1");
        elsewhere["assets"][1]["browser_download_url"] = json!(format!("https://example.com/basalt-v0.9.1{FOLDER_END}{ARCHIVE}"));
        let mut draft = published("v0.9.2");
        draft["draft"] = json!(true);
        let mut no_files = published("v0.1.0");
        no_files["assets"] = json!([]);
        let list = json!([published("v0.7.3"), no_hash, elsewhere, draft, no_files, published("v0.10.0"), {}, null]);
        let found = parse_releases(&list);
        assert_eq!(found.iter().map(|r| r.version).collect::<Vec<_>>(), [(0, 10, 0), (0, 7, 3)]);
        let r = &found[1];
        assert_eq!((r.folder.clone(), r.date.as_str(), r.size), (format!("basalt-v0.7.3{FOLDER_END}"), "2026-12-11", 81_687_865));
        assert_eq!((r.sha256.clone(), r.page.clone()), ("ab".repeat(32), format!("{REPOSITORY}/releases/tag/v0.7.3")));
        // the latest one alone comes without a list
        assert_eq!(parse_releases(&published("v0.7.3")), found[1..]);
        let state = State { releases: found.clone(), ..Default::default() };
        assert_eq!(state.newer(Some((0, 9, 9))).map(|r| r.version), Some((0, 10, 0)));
        assert!(state.newer(Some((0, 10, 0))).is_none() && state.newer(None).is_none());
    }

    #[test]
    fn release_notes() {
        let notes = "# 0.7.3\n\nIntro with [a link](https://x).\n\n## Highlights\n\n- **Parked conversations stay** (Mayank). More [here](https://y/z#a).\n\
                     - **Config files** take `//` comments\n  in two lines.\n\n## Upgrading\n\n\
                     - **New flag:** `--health-loading 200|503` and [docs](https://x) too. [configuration](https://github.com/a/b.md)\n\
                     - Nothing [else\n\n## Known issues\n\nOne paragraph.\n";
        let highlights = notes_section(notes, "highlights");
        assert_eq!(highlights, ["**Parked conversations stay** (Mayank). More here.", "**Config files** take `//` comments in two lines."]);
        assert_eq!(first_sentence(&highlights[0], 200), "**Parked conversations stay** (Mayank).");
        assert_eq!(notes_section(notes, "Upgrading"), ["**New flag:** `--health-loading 200|503` and docs too.", "Nothing [else"]);
        assert_eq!(notes_section(notes, "Known"), ["One paragraph."]);
        assert!(notes_section("no sections", "Upgrading").is_empty());
        // a long one is cut between words, without leaving anything open
        assert_eq!(first_sentence("**A very long title** and more words", 12), "**A very…**");
        let s = |text: &str, strong, code| Span { text: text.into(), strong, code };
        assert_eq!(spans("**New `--x` flag** for `a**b`"), [s("New ", true, false), s("--x", false, true), s(" flag", true, false), s(" for ", false, false), s("a**b", false, true)]);
        assert_eq!(spans("press *Cancel…* now"), [s("press Cancel… now", false, false)]);
        assert_eq!(spans("2 * 3 * 4"), [s("2 * 3 * 4", false, false)]);
    }

    /// From a version with everything inside to one that uses the shared environment, and back.
    #[test]
    fn changing_and_going_back() {
        let h = home("change");
        let (old, new) = (version(&h, "0.7.3", "numpy==1"), version(&h, "0.8.0", "numpy==2"));
        touch(&venv_python(&old.join(".venv")), "");
        let inside = cuda_in(&site_packages(&old.join(".venv")));
        libraries(&inside);
        let text = |p: &Path| p.to_string_lossy().to_string();
        let mut cfg = Config { basalt_dir: text(&old), env_path_prepend: vec![text(&inside), "D:/ffmpeg".into()], ..Config::default() };
        let before = cfg.clone();
        let env = Env::of(&cfg);
        assert_eq!(env.root, h.join("env"));
        assert_eq!(env.runtime(&cfg, &old), Some(Runtime { cuda: Some(inside.clone()), ..Default::default() }));
        assert_eq!(env.runtime(&cfg, &new), None, "without its packages");

        // nothing to download for CUDA: the ones of the old version are shared
        let target = Target::Folder((0, 8, 0), new.clone());
        assert_eq!((needs(&cfg, &target).cuda, needs(&cfg, &target).basalt), (0, 0));
        let prior = env.root.join("cuda.new/personal");
        touch(&prior, "keep");
        let scratch = platform::InstallDir::scratch(&env.root).unwrap();
        let staged = scratch.path.join("cuda");
        share_cuda(&inside, &staged).unwrap();
        std::fs::create_dir(env.cuda()).unwrap();
        assert!(rename(&staged, &env.cuda()).is_err());
        std::fs::remove_dir(env.cuda()).unwrap();
        rename(&staged, &env.cuda()).unwrap();
        scratch.clean().unwrap();
        assert_eq!(std::fs::read(prior).unwrap(), b"keep");
        let packages = env.packages(&new).unwrap();
        // A runtime created before ownership markers must still work without being adopted.
        let env = Env::of(&cfg);
        touch(&packages.python_exe(), "");
        assert_eq!(env.runtime(&cfg, &new), None, "half made");
        touch(&packages.mark(), "elsewhere");
        assert_eq!(env.runtime(&cfg, &new), None, "moved");
        touch(&packages.mark(), &text(&packages.dir));
        let runtime = env.runtime(&cfg, &new).unwrap();
        assert_eq!(needs(&cfg, &target), Needs::default());

        cfg.use_install(&new, &runtime);
        assert_eq!((cfg.basalt_dir.clone(), cfg.python.clone()), (text(&new), text(&packages.python_exe())));
        assert_eq!(cfg.env_path_prepend, [text(&h.join("env").join("cuda")), "D:/ffmpeg".into()]);
        let args = cfg.build_args(None).0;
        assert!(args.windows(2).any(|w| w[0] == "--python" && w[1] == cfg.python));

        // the old one can go now: the libraries stay
        touch(&h.join("basalt-vother/bin").join(EXE), "");
        let seen = installed(&cfg, &[], false);
        assert_eq!(seen.iter().map(|i| (i.version, i.ready)).collect::<Vec<_>>(), [((0, 8, 0), true), ((0, 7, 3), true)]);
        let mut full = installed(&cfg, &seen, true);
        assert_eq!(full.len(), 2);
        assert!(full[1].ready && full[1].flags.is_none());
        full[1].flags = Some(HashSet::from(["--known".into()]));
        assert_eq!(installed(&cfg, &full, true)[1], full[1]);
        let back = env.runtime(&cfg, &old).unwrap();
        let mut again = cfg.clone();
        again.use_install(&old, &back);
        assert!(again.python.is_empty() && again.basalt_dir == before.basalt_dir);
        assert_eq!(again.build_args(None), before.build_args(None));
        assert!(delete(&cfg, &new, false).is_err(), "the one in use");
        delete(&cfg, &old, false).unwrap();
        assert!(!old.exists() && has_cuda(&h.join("env/cuda")) && new.exists());
        let _ = std::fs::remove_dir_all(h);
    }

    #[test]
    fn version_removal_respects_the_installation_lock() {
        let h = home("removal");
        let cfg = Config { basalt_dir: h.join("unused").to_string_lossy().into_owned(), ..Config::default() };
        let old = version(&h, "0.7.2", "original");
        let other = version(&h, "0.7.3", "");
        let env = Env::of(&cfg);
        env.writable().unwrap();
        let pending = env.root.join("tmp/deleted/pending");
        touch(&pending, "installing");

        let guard = download::lock(&h.join(".magma-install")).unwrap();
        assert!(delete(&cfg, &old, false).is_err());
        assert!(delete_all(&cfg).is_err());
        assert_eq!(std::fs::read_to_string(old.join("requirements.txt")).unwrap(), "original");
        assert_eq!(std::fs::read_to_string(&pending).unwrap(), "installing");
        assert!(has_exe(&old) && has_exe(&other));
        drop(guard);

        delete(&cfg, &old, false).unwrap();
        assert!(!old.exists() && has_exe(&other));
        assert_eq!(std::fs::read_to_string(&pending).unwrap(), "installing");
        delete_all(&cfg).unwrap();
        assert!(!other.exists() && !env.root.exists());
        let _ = std::fs::remove_dir_all(h);
    }

    fn link_folder(path: &Path, to: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, path).unwrap();
        #[cfg(windows)]
        assert!(std::process::Command::new("cmd").args(["/d", "/c", "mklink", "/J"]).arg(path).arg(to).output().unwrap().status.success());
    }

    #[test]
    fn removals_take_back_abandoned_staging() {
        let h = home("stale-staging");
        let cfg = Config { basalt_dir: h.join("unused").to_string_lossy().into_owned(), ..Config::default() };
        let old = version(&h, "0.7.2", "");
        let other = version(&h, "0.7.3", "");
        let env = Env::of(&cfg);
        env.writable().unwrap();
        // What a closed program leaves: a whole unpacked version, and an empty folder.
        let stale = env.root.join(".magma-0123456789abcdef.tmp");
        touch(&stale.join("basalt-v0.7.4/bin").join(EXE), "unpacked");
        let empty = env.root.join(".magma-fedcba9876543210.tmp");
        std::fs::create_dir(&empty).unwrap();
        // Other names are kept.
        touch(&env.root.join(".magma-notours.tmp/keep"), "keep");

        // With another installation running (the lock held), nothing is taken.
        let guard = download::lock(&h.join(".magma-install")).unwrap();
        assert!(delete(&cfg, &old, false).is_err());
        assert!(stale.exists() && empty.exists());
        drop(guard);

        // A link in the runtime, even with one of Magma's names, stops everything and is never followed.
        touch(&h.join("outside/keep"), "outside");
        let link = env.root.join(".magma-00000000000000aa.tmp");
        link_folder(&link, &h.join("outside"));
        assert!(delete(&cfg, &old, false).is_err() && has_exe(&old));
        assert!(stale.exists() && empty.exists() && link.symlink_metadata().is_ok());
        assert_eq!(std::fs::read_to_string(h.join("outside/keep")).unwrap(), "outside");
        if std::fs::remove_dir(&link).is_err() {
            std::fs::remove_file(&link).unwrap();
        }

        delete(&cfg, &old, false).unwrap();
        assert!(!old.exists() && has_exe(&other));
        assert!(!stale.exists() && !empty.exists(), "abandoned staging is taken back");
        assert_eq!(std::fs::read_to_string(env.root.join(".magma-notours.tmp/keep")).unwrap(), "keep");
        assert_eq!(std::fs::read_to_string(h.join("outside/keep")).unwrap(), "outside");
        assert!(owned(&env.root));
        let _ = std::fs::remove_dir_all(h);
    }

    #[test]
    fn the_last_version_takes_its_runtime_only_when_said() {
        let h = home("last-version");
        let mut cfg = Config { basalt_dir: h.join("unused").to_string_lossy().into_owned(), ..Config::default() };
        let old = version(&h, "0.7.2", "");
        let other = version(&h, "0.7.3", "");
        let env = Env::of(&cfg);
        env.writable().unwrap();
        touch(&env.root.join("python/python.exe"), "python");
        let listed = |cfg: &Config| installed(cfg, &[], true).into_iter().map(|i| (i.dir, i.alone, i.size)).collect::<Vec<_>>();

        // Two versions: neither takes the runtime, even if asked.
        assert!(listed(&cfg).iter().all(|(_, alone, _)| !alone));
        delete(&cfg, &old, true).unwrap();
        assert!(!old.exists() && env.root.join("python/python.exe").is_file());

        // The only one: said, and its size counts the runtime.
        let only = listed(&cfg);
        assert!(matches!(only.as_slice(), [(dir, true, size)] if *dir == other && *size >= folder_size(&env.root, Path::new(""))));
        // Settings that still use the runtime keep it.
        cfg.python = env.root.join("python/python.exe").to_string_lossy().into_owned();
        assert!(!listed(&cfg)[0].1);
        cfg.python = String::new();
        // Not said (the question showed only the version): only the version goes.
        let again = version(&h, "0.7.2", "");
        delete(&cfg, &again, false).unwrap();
        assert!(env.root.exists());
        delete(&cfg, &other, true).unwrap();
        assert!(!other.exists() && !env.root.exists(), "the last one takes the runtime when said");
        assert_eq!(std::fs::read_dir(&h).unwrap().flatten().filter(|e| e.file_name() != ".magma-install").count(), 0, "{:?}", std::fs::read_dir(&h).unwrap().flatten().map(|e| e.file_name()).collect::<Vec<_>>());
        let _ = std::fs::remove_dir_all(h);
    }

    #[test]
    fn bulk_removal_requires_the_runtime_marker_through_cleanup() {
        let h = home("bulk-marker");
        let cfg = Config { basalt_dir: h.join("unused").to_string_lossy().into(), ..Config::default() };
        let env = Env::of(&cfg);
        delete_all(&cfg).unwrap();
        assert!(!env.root.exists());
        let old = version(&h, "0.7.2", "");
        delete_all(&cfg).unwrap();
        assert!(!old.exists() && !env.root.exists());
        env.writable().unwrap();
        assert!(platform::InstallDir::runtime(&env.root, Some(OWNER)).is_err());
        let file = env.root.join("cuda/library");
        touch(&file, "keep");
        let marker = env.root.join(OWNER);
        let saved = h.join("marker");
        let result = delete_all_with(&cfg, || std::fs::rename(&marker, &saved).unwrap());
        assert!(result.is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"keep");
        delete_all(&cfg).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"keep");
        std::fs::rename(saved, marker).unwrap();
        delete_all(&cfg).unwrap();
        assert!(!env.root.exists());
        let _ = std::fs::remove_dir_all(h);
    }

    #[test]
    fn bulk_removal_preserves_a_substituted_runtime() {
        let h = home("bulk-swap");
        let cfg = Config { basalt_dir: h.join("unused").to_string_lossy().into(), ..Config::default() };
        let env = Env::of(&cfg);
        env.writable().unwrap();
        let old = version(&h, "0.7.2", "");
        let moved = h.join("moved");
        touch(&env.root.join("cuda/original"), "original");
        let result = delete_all_with(&cfg, || {
            assert!(!old.exists());
            if std::fs::rename(&env.root, &moved).is_ok() {
                touch(&env.root.join(OWNER), "");
                touch(&env.root.join("personal"), "keep");
            }
        });
        if moved.exists() {
            assert_eq!(std::fs::read(env.root.join("personal")).unwrap(), b"keep");
            assert_eq!(std::fs::read(moved.join("cuda/original")).unwrap(), b"original");
            assert!(result.is_err());
        } else {
            result.unwrap();
            assert!(!env.root.exists());
        }
        let _ = std::fs::remove_dir_all(h);
    }

    #[test]
    fn version_removal_checks_the_source_and_staged_directory() {
        let h = home("version-swap");
        let cfg = Config { basalt_dir: h.join("unused").to_string_lossy().into(), ..Config::default() };
        let env = Env::of(&cfg);
        let old = version(&h, "0.7.2", "original");
        let moved = h.join("moved");
        let parent = env.writable().unwrap();
        let source = platform::open_version(&old).unwrap();
        if std::fs::rename(&old, &moved).is_ok() {
            touch(&old.join("personal"), "keep");
            assert!(platform::InstallDir::stage_version(&env.root, parent, &old, source).is_err());
            assert_eq!(std::fs::read(old.join("personal")).unwrap(), b"keep");
            std::fs::rename(&old, h.join("replacement")).unwrap();
            std::fs::rename(&moved, &old).unwrap();
        } else {
            drop((parent, source));
        }

        let staged = platform::InstallDir::stage_version(
            &env.root, env.writable().unwrap(), &old, platform::open_version(&old).unwrap(),
        ).unwrap();
        let path = staged.path.clone();
        assert!(!old.exists());
        if std::fs::rename(&path, &moved).is_ok() {
            touch(&path.join("personal"), "keep");
            assert!(staged.clean().is_err());
            assert_eq!(std::fs::read(path.join("personal")).unwrap(), b"keep");
            assert_eq!(std::fs::read(moved.join("requirements.txt")).unwrap(), b"original");
        } else {
            staged.clean().unwrap();
            assert!(!path.exists());
        }
        let _ = std::fs::remove_dir_all(h);
    }

    #[test]
    fn nothing_of_the_user_is_deleted() {
        let h = home("belongings");
        let (old, new) = (version(&h, "0.7.2", ""), version(&h, "0.7.3", ""));
        let mut cfg = Config { basalt_dir: new.to_string_lossy().to_string(), ..Config::default() };
        // a profile saved inside, then a model nobody uses now
        cfg.options.iter_mut().find(|o| o.key == "profile_save").unwrap().value = old.join("q.prof").to_string_lossy().to_string();
        assert!(matches!(delete(&cfg, &old, false), Err(Failure::Belongings(_))));
        cfg.options.iter_mut().for_each(|o| o.value.clear());
        touch(&old.join("models").join("m.basalt"), "");
        assert!(matches!(delete(&cfg, &old, false), Err(Failure::Belongings(_))));
        std::fs::remove_dir_all(old.join("models")).unwrap();
        touch(&old.join("basalt_config.json"), "{}");
        assert!(matches!(delete(&cfg, &old, false), Err(Failure::Belongings(_))));
        std::fs::remove_file(old.join("basalt_config.json")).unwrap();
        touch(&old.join("data").join("bench").join("a.json"), "{}");
        delete(&cfg, &old, false).unwrap();
        assert!(!old.exists() && !h.join("env").join("tmp").join("deleted").exists());
        // what is not a version is not touched
        touch(&h.join("photos").join("a.png"), "");
        assert!(delete(&cfg, &h.join("photos"), false).is_err() && h.join("photos").exists());
        let _ = std::fs::remove_dir_all(h);
    }

    /// The same packages, the same environment; other ones, or another Python, get their own.
    #[test]
    fn an_environment_for_each_set_of_packages() {
        let h = home("packages");
        let cfg = Config { basalt_dir: h.join(format!("basalt-v0.7.2{FOLDER_END}")).to_string_lossy().to_string(), ..Config::default() };
        let env = Env::of(&cfg);
        let dir = |v: &Path| env.packages(v).map(|p| p.dir);
        let (a, b, c) = (version(&h, "0.7.2", "numpy==1\n"), version(&h, "0.7.3", "numpy==1\r\n"), version(&h, "0.7.4", "numpy==2\n"));
        assert!(dir(&a).is_some() && dir(&a) == dir(&b) && dir(&a) != dir(&c));
        // from 0.8 on, uv.lock; what pyproject.toml says besides the Python does not matter
        touch(&c.join("uv.lock"), "numpy==1\n");
        touch(&c.join("pyproject.toml"), "requires-python = \">=3.12\"");
        let locked = env.packages(&c).unwrap();
        assert!(locked.locked && locked.python == (3, 12));
        touch(&c.join("pyproject.toml"), "[project]\nrequires-python = \">=3.13,<4\" # new");
        assert!(env.packages(&c).unwrap().python == (3, 13) && dir(&c) != Some(locked.dir));
        std::fs::remove_file(a.join("requirements.txt")).unwrap();
        assert!(env.packages(&a).is_none());
        assert_eq!((python_wanted(""), python_wanted("requires-python = \">=3.10\"")), (PYTHON, PYTHON));
        let _ = std::fs::remove_dir_all(h);
    }

    #[test]
    fn a_custom_installation_does_not_own_its_neighbor() {
        let h = home("neighbor");
        let cfg = Config { basalt_dir: h.join("custom").to_string_lossy().into(), ..Config::default() };
        std::fs::create_dir(&cfg.basalt_dir).unwrap();
        let files = ["tmp/deleted/user", "downloads/user", "cache/user"].map(|p| h.join("env").join(p));
        for file in &files {
            touch(file, "keep");
        }
        let check = || assert!(files.iter().all(|p| std::fs::read_to_string(p).as_deref().ok() == Some("keep")));
        let r = release((0, 7, 3));
        std::fs::create_dir(h.join(&r.folder)).unwrap();
        let target = Target::Release(r);
        assert!(install(&cfg, &target, &AtomicBool::new(false), &|_| {}).is_err());
        check();
        assert_eq!(install(&cfg, &target, &AtomicBool::new(true), &|_| {}), Err(None));
        check();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir = PathBuf::from(&cfg.basalt_dir);
            let exe = dir.join("bin").join(EXE);
            touch(&exe, "#!/bin/sh\necho '0.7.3 --one --two --three --four --five'\n");
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
            touch(&venv_python(&dir.join(".venv")), "");
            libraries(&Env::of(&cfg).cuda());
            touch(&Env::of(&cfg).downloads().join("partial"), "");
            let target = Target::Folder((0, 7, 3), dir.clone());
            let (installed, flags) = install(&cfg, &target, &AtomicBool::new(false), &|_| {}).unwrap();
            assert_eq!(installed, dir);
            assert!(flags.contains("--five"));
            assert!(!Env::of(&cfg).downloads().exists());
            check();
        }
        delete(&cfg, &version(&h, "0.7.2", ""), false).unwrap();
        check();
        delete_all(&cfg).unwrap();
        check();
        let _ = std::fs::remove_dir_all(h);
    }

    #[test]
    fn redirected_runtime_folders_are_not_writable() {
        let h = home("redirect");
        let cfg = Config { basalt_dir: h.join("custom").to_string_lossy().into(), ..Config::default() };
        let outside = h.join("other");
        touch(&outside.join(OWNER), "");
        touch(&outside.join("deleted/user"), "keep");
        let link = |path: &Path| {
            #[cfg(unix)]
            std::os::unix::fs::symlink(&outside, path).unwrap();
            #[cfg(windows)]
            assert!(Command::new("cmd").args(["/d", "/c", "mklink", "/J"]).arg(path).arg(&outside).output().unwrap().status.success());
        };
        let env = Env::of(&cfg);
        env.writable().unwrap();
        link(&env.root.join("tmp"));
        let old = version(&h, "0.7.2", "");
        assert!(delete(&cfg, &old, false).is_err() && old.exists());
        assert!(outside.join("deleted/user").is_file());
        std::fs::remove_dir_all(&env.root).unwrap();
        link(&env.root);
        assert!(Env::of(&cfg).writable().is_err());
        assert!(delete_all(&cfg).is_err() && outside.join("deleted/user").is_file());
        let _ = std::fs::remove_dir_all(h);
    }

    #[test]
    fn unpack_uses_the_verified_archive() {
        let h = home("archive");
        let archive = |text: &str| {
            touch(&h.join("message"), text);
            let path = h.join(format!("{text}{ARCHIVE}"));
            let mut cmd = tar();
            platform::no_window(&mut cmd);
            assert!(cmd.current_dir(&h).arg("-acf").arg(&path).arg("message").status().unwrap().success());
            std::fs::read(path).unwrap()
        };
        check_archive(&h, &format!("package{ARCHIVE}"), archive("verified"), archive("switched"));
        let _ = std::fs::remove_dir_all(h);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn unpack_uses_the_verified_wheel() {
        let h = home("wheel");
        let wheel = |text: &[u8]| crate::wheel::tests::zip(&[("message", text, true)]);
        check_archive(&h, "package.whl", wheel(b"verified"), wheel(b"switched"));
        let _ = std::fs::remove_dir_all(h);
    }

    fn check_archive(h: &Path, name: &str, body: Vec<u8>, other: Vec<u8>) {
        let cfg = Config { basalt_dir: h.join("current").to_string_lossy().into(), ..Config::default() };
        let cancel = AtomicBool::new(false);
        let work = Work { cfg: &cfg, env: Env::of(&cfg), tmp: h, cancel: &cancel, report: &|_, _| {} };
        work.env.writable().unwrap();
        let dest = work.env.downloads().join(name);
        let hash = format!("{:x}", Sha256::digest(&body));
        let (url, asked) = download::tests::serve(body.clone(), &[]);
        let fetch = || work.fetch(name, &url, body.len() as u64, &hash, &|s| (Stage::Basalt(s), 0)).unwrap();
        for case in ["fresh", "cached"] {
            let zip = fetch();
            assert!(download::lock(&dest).is_err());
            let replacement = h.join("replacement");
            std::fs::write(&replacement, &other).unwrap();
            let replaced = std::fs::rename(&replacement, &dest).is_ok();
            let to = h.join(case);
            let result = work.unpack(zip, &to);
            if replaced {
                assert_eq!(result, Err(Stop::Failed(Failure::Other("invalid download file".into()))));
                assert!(!to.exists());
                assert_eq!(std::fs::read(&dest).unwrap(), other);
                std::fs::write(&dest, &body).unwrap();
            } else {
                result.unwrap();
                assert_eq!(std::fs::read(to.join("message")).unwrap(), b"verified");
            }
        }
        let zip = fetch();
        cancel.store(true, Ordering::SeqCst);
        assert_eq!(work.unpack(zip, &h.join("cancelled")), Err(Stop::Cancelled));
        assert!(!h.join("cancelled").exists());
        cancel.store(false, Ordering::SeqCst);
        work.unpack(fetch(), &h.join("normal")).unwrap();
        assert_eq!(std::fs::read(h.join("normal/message")).unwrap(), b"verified");
        assert_eq!(asked.try_iter().collect::<Vec<_>>(), [0]);
    }

    #[test]
    fn shared_components_require_the_original_directory_and_marker() {
        let h = home("components");
        let cfg = Config { basalt_dir: h.join("current").to_string_lossy().into(), ..Config::default() };
        let env = Env::of(&cfg);
        env.writable().unwrap();
        let packages = env.root.join("packages-0123abcd");
        for path in [env.cuda(), env.msvc(), packages.clone()] {
            touch(&path.join("partial"), "unfinished");
        }
        let mut components = Components::pin(&env).unwrap();
        let moved = h.join("moved");
        if std::fs::rename(env.cuda(), &moved).is_ok() {
            touch(&env.cuda().join("personal"), "keep");
            assert!(components.clear(&env.cuda()).is_err());
            assert_eq!(std::fs::read(env.cuda().join("personal")).unwrap(), b"keep");
            assert_eq!(std::fs::read(moved.join("partial")).unwrap(), b"unfinished");
        } else {
            components.clear(&env.cuda()).unwrap();
            assert!(!env.cuda().exists());
        }
        let marker = env.root.join(OWNER);
        std::fs::rename(&marker, h.join("marker")).unwrap();
        assert!(components.clear(&env.msvc()).is_err());
        assert_eq!(std::fs::read(env.msvc().join("partial")).unwrap(), b"unfinished");
        std::fs::rename(h.join("marker"), marker).unwrap();
        components.clear(&env.msvc()).unwrap();
        components.clear(&packages).unwrap();
        assert!(!env.msvc().exists() && !packages.exists());
        drop(components);
        let _ = std::fs::remove_dir_all(h);
    }

    #[test]
    fn preparation_preserves_packages_that_appear_after_validation() {
        let h = home("late-packages");
        let dir = version(&h, "0.7.3", "numpy==1");
        let cfg = Config { basalt_dir: dir.to_string_lossy().into(), ..Config::default() };
        let env = Env::of(&cfg);
        env.writable().unwrap();
        libraries(&env.cuda());
        MSVC_FILES.iter().for_each(|f| touch(&env.msvc().join(f), ""));
        touch(&env.uv(), "not an executable");
        let personal = env.packages(&dir).unwrap().dir.join("personal");
        let result = install(&cfg, &Target::Folder((0, 7, 3), dir), &AtomicBool::new(false), &|active| {
            if active.stage == Stage::Python {
                touch(&personal, "keep");
            }
        });
        assert!(result.is_err());
        assert_eq!(std::fs::read(personal).unwrap(), b"keep");
        let _ = std::fs::remove_dir_all(h);
    }

    #[test]
    fn download_cleanup_requires_success_and_a_managed_folder() {
        let h = home("download-cleanup");
        let cfg = Config { basalt_dir: h.join("current").to_string_lossy().into(), ..Config::default() };
        let env = Env::of(&cfg);
        env.writable().unwrap();
        let downloads = env.downloads();
        let partial = downloads.join("partial");
        let personal = downloads.join("nested/personal");
        let cancelled = with_downloads(&env, || {
            touch(&partial, "resume");
            Err::<(), _>(Stop::Cancelled)
        });
        assert_eq!(cancelled, Err(Stop::Cancelled));
        assert_eq!(std::fs::read(&partial).unwrap(), b"resume");
        with_downloads(&env, || Ok(())).unwrap();
        assert!(!downloads.exists());
        with_downloads(&env, || {
            touch(&partial, "keep");
            std::fs::rename(env.root.join(OWNER), h.join("marker")).unwrap();
            Ok(())
        }).unwrap();
        assert_eq!(std::fs::read(&partial).unwrap(), b"keep");
        std::fs::rename(h.join("marker"), env.root.join(OWNER)).unwrap();
        with_downloads(&env, || {
            touch(&personal, "keep");
            Ok(())
        }).unwrap();
        assert_eq!(std::fs::read(personal).unwrap(), b"keep");
        let _ = std::fs::remove_dir_all(h);
    }

    #[test]
    fn successful_install_preserves_substituted_downloads() {
        let h = home("download-swap");
        let cfg = Config { basalt_dir: h.join("current").to_string_lossy().into(), ..Config::default() };
        let env = Env::of(&cfg);
        env.writable().unwrap();
        let downloads = env.downloads();
        let moved = h.join("moved");
        touch(&downloads.join("partial"), "resume");
        with_downloads(&env, || {
            if std::fs::rename(&downloads, &moved).is_ok() {
                touch(&downloads.join("personal"), "keep");
            }
            Ok(())
        }).unwrap();
        if moved.exists() {
            assert_eq!(std::fs::read(downloads.join("personal")).unwrap(), b"keep");
            assert_eq!(std::fs::read(moved.join("partial")).unwrap(), b"resume");
        } else {
            assert!(!downloads.exists());
        }
        let _ = std::fs::remove_dir_all(h);
    }

    #[test]
    fn cancellation_preserves_substituted_scratch() {
        let h = home("scratch");
        let cfg = Config { basalt_dir: h.join("current").to_string_lossy().into(), ..Config::default() };
        let env = Env::of(&cfg);
        env.writable().unwrap();
        let body = b"cancel before extraction";
        let (url, _asked) = download::tests::serve(body.to_vec(), &[]);
        let r = Release { url, size: body.len() as u64, sha256: format!("{:x}", Sha256::digest(body)), ..release((0, 7, 3)) };
        let cancel = AtomicBool::new(false);
        let moved = h.join("moved");
        let result = install(&cfg, &Target::Release(r), &cancel, &|active| {
            if active.stage == Stage::Unpack {
                cancel.store(true, Ordering::SeqCst);
                let scratch = std::fs::read_dir(&env.root).unwrap().flatten().map(|e| e.path())
                    .find(|p| p.is_dir() && *p != env.downloads()).unwrap();
                touch(&scratch.join("nested/work"), "temporary");
                if std::fs::rename(&scratch, &moved).is_ok() {
                    touch(&scratch.join("personal"), "keep");
                }
            }
        });
        assert_eq!(result, Err(None));
        let dirs: Vec<_> = std::fs::read_dir(&env.root).unwrap().flatten().map(|e| e.path())
            .filter(|p| p.is_dir() && *p != env.downloads()).collect();
        if moved.exists() {
            assert_eq!(dirs.len(), 1);
            assert_eq!(std::fs::read(dirs[0].join("personal")).unwrap(), b"keep");
        } else {
            assert!(dirs.is_empty());
        }
        let _ = std::fs::remove_dir_all(h);
    }

    /// Failures leave resumable downloads and unrelated prior contents alone.
    #[test]
    fn a_failed_installation_leaves_nothing() {
        let h = home("failed");
        let old = version(&h, "0.7.2", "");
        let cfg = Config { basalt_dir: old.to_string_lossy().to_string(), ..Config::default() };
        Env::of(&cfg).writable().unwrap();
        let prior = h.join("env/tmp/prior");
        touch(&prior, "keep");
        libraries(&h.join("env").join("cuda"));
        let body = vec![7u8; 600_000];
        let (url, asked) = download::tests::serve(body.clone(), &[]);
        let hash: String = Sha256::digest(&body).iter().map(|b| format!("{b:02x}")).collect();
        let mut r = Release { url, size: body.len() as u64, ..release((0, 7, 3)) };
        let here = || -> Vec<String> {
            let mut v: Vec<String> = std::fs::read_dir(&h).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
            v.sort();
            v
        };
        let downloads = || std::fs::read_dir(h.join("env").join("downloads")).map_or(0, |d| d.count());
        let go = AtomicBool::new(false);
        let guard = download::lock(&h.join(".magma-install")).unwrap();
        assert!(matches!(install(&cfg, &Target::Release(r.clone()), &go, &|_| {}), Err(Some(Failure::Other(_)))));
        assert!(delete_all(&cfg).is_err());
        assert!(old.is_dir() && asked.try_recv().is_err());
        drop(guard);
        // another hash
        let e = install(&cfg, &Target::Release(r.clone()), &go, &|_| {});
        assert_eq!(e, Err(Some(Failure::Other("SHA-256 mismatch".into()))));
        assert_eq!(downloads(), 0);
        assert_eq!(asked.try_recv(), Ok(0));
        // the right one, but it is not a zip
        r.sha256 = hash;
        let dest = Env::of(&cfg).downloads().join(format!("{}{ARCHIVE}", r.folder));
        std::fs::write(download::part_path(&dest, &r.sha256), &body[..100_000]).unwrap();
        assert!(matches!(install(&cfg, &Target::Release(r.clone()), &go, &|_| {}), Err(Some(Failure::Other(_)))));
        assert_eq!(asked.try_recv(), Ok(100_000));
        // cancelled
        let _ = std::fs::remove_dir_all(h.join("env").join("downloads"));
        assert_eq!(install(&cfg, &Target::Release(r.clone()), &AtomicBool::new(true), &|_| {}), Err(None));
        // a folder with that name that is not a version
        std::fs::create_dir_all(h.join(&r.folder)).unwrap();
        let error = install(&cfg, &Target::Release(r.clone()), &go, &|_| {});
        assert_eq!(error, Err(Some(Failure::Other("the folder for this version already exists".into()))));
        assert!(asked.try_recv().is_err());
        std::fs::remove_dir(h.join(&r.folder)).unwrap();
        assert_eq!(here(), [format!("basalt-v0.7.2{FOLDER_END}"), "env".into()]);
        assert_eq!(std::fs::read(prior).unwrap(), b"keep");
        assert!(!std::fs::read_dir(h.join("env")).unwrap().flatten()
            .any(|e| e.file_name().to_string_lossy().ends_with(".tmp")));
        let _ = std::fs::remove_dir_all(h);
    }

    #[test]
    fn what_went_wrong() {
        assert_eq!(error_line("Using Python 3.12\nerror: Failed to fetch: `https://x`\n  Caused by: dns\n"), "error: Failed to fetch: `https://x`");
        assert_eq!(error_line("tar.exe: Error opening archive\n\n"), "tar.exe: Error opening archive");
        let a = |stage| Active { version: (0, 8, 0), stage, size: 100, speed: 0.0 }.fraction();
        let steps = [a(Stage::Basalt(Step::Downloading(50))), a(Stage::Unpack), a(Stage::Cuda(Step::Downloading(100))), a(Stage::Python), a(Stage::Check)];
        assert!(steps.windows(2).all(|w| w[0] < w[1] + 0.001) && steps[4] < 1.0);
    }
}
