//! Models that can be downloaded: the `.basalt` files published on Hugging Face by Basalt's author and, marked as such,
//! those of the community its documentation links to. The list, the sizes and the SHA-256 come from Hugging Face's API;
//! what each model needs, from the first 64 KiB of the file itself. One download at a time, in the background.

use crate::config::{file_name, Config};
use crate::controller::Snapshot;
use crate::download::{self, Job, Step};
use crate::memory::{self, Pack, Usage};
use crate::platform;
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const OFFICIAL: &str = "jesdga";
const COMMUNITY: [&str; 2] = ["florian862-art/Qwen4-35B-A3B-STQ-Basalt", "florian862-art/ERNIE-5.5-Flash-Preview-Basalt"];
/// Room left on the disk besides the model.
const DISK_MARGIN: u64 = 1 << 30;

#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    /// "author/name"; empty for a file of the folder that is not published there.
    pub repo: String,
    pub community: bool,
    /// "Qwen4-35B-A3B-NVFP4.basalt"
    pub file: String,
    pub size: u64,
    sha256: String,
    /// None until its header is read, or if it cannot be.
    pub pack: Option<Pack>,
}

impl Model {
    pub fn name(&self) -> &str {
        self.file.trim_end_matches(".basalt")
    }

    /// Page with the description and the licence.
    pub fn page(&self) -> String {
        format!("https://huggingface.co/{}", self.repo)
    }

    fn url(&self) -> String {
        format!("{}/{}/resolve/main/{}", base(), self.repo, self.file)
    }

    fn part(&self, dir: &Path) -> PathBuf {
        download::part_path(&dir.join(&self.file), &self.sha256)
    }

    pub fn local(&self, dir: &Path) -> Local {
        let len = |p: &Path| std::fs::metadata(p).ok().filter(|m| m.is_file()).map(|m| m.len());
        match (len(&dir.join(&self.file)), len(&self.part(dir))) {
            (Some(n), _) if n == self.size => Local::Ready,
            (_, Some(n)) if n > 0 => Local::Partial(n),
            (Some(_), _) => Local::Different,
            _ => Local::Missing,
        }
    }
}

/// What the models folder has of a model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Local {
    Missing,
    /// Bytes of a download that did not finish.
    Partial(u64),
    /// A file with that name and another size: an earlier version of the pack.
    Different,
    Ready,
}

// ------------------------------------------------------------------------------------------------ does it fit?

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    /// All of it goes to the VRAM and the RAM.
    Fits,
    /// It runs, with part of the experts read from the SSD or with a shorter context.
    Tight,
    No,
    Unknown,
}

/// Up to this part of the experts on the SSD it is still worth it (measured: 45-57 tok/s with 49 %).
const MAX_ON_SSD: f64 = 0.5;

pub fn fit(u: &Usage) -> Fit {
    if u.missing.is_some() || u.missing_ram.is_some() || u.experts_ssd > u.experts_total * MAX_ON_SSD {
        Fit::No
    } else if u.experts_ssd > 0.0 || u.tight || u.ram_short || u.context_fits.is_some() {
        Fit::Tight
    } else {
        Fit::Fits
    }
}

/// How this model would fill the memory with the settings it would start with. None if something is not known.
pub fn usage(cfg: &Config, model: &Model, snap: &Snapshot) -> Option<Usage> {
    let (pack, machine) = (model.pack.as_ref()?, memory::idle_machine(snap)?);
    let mut c = cfg.clone();
    c.use_model(&model.file);
    let args = c.build_args(snap.probe.as_ref().and_then(|p| p.flags.as_ref())).0;
    (!memory::several_gpus(&args)).then(|| memory::estimate(pack, &args, &machine, c.memory.get(&pack.name)))
}

// ------------------------------------------------------------------------------------------------ Hugging Face

fn base() -> String {
    // debug builds can point to a local server, to try everything without downloading a real model
    #[cfg(debug_assertions)]
    if let Ok(u) = std::env::var("MAGMA_MODELS_URL") {
        return u;
    }
    "https://huggingface.co".into()
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// Repositories of an author with Basalt models that anyone can download.
fn parse_repos(list: &Value) -> Vec<String> {
    let flag = |r: &Value, key: &str| matches!(r.get(key), None | Some(Value::Bool(false)) | Some(Value::Null));
    list.as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["tags"].as_array().is_some_and(|t| t.iter().any(|x| x == "basalt")))
        .filter(|r| flag(r, "private") && flag(r, "gated"))
        .map(|r| text(r, "id").to_string())
        .filter(|id| id.split('/').count() == 2)
        .collect()
}

/// The models among the files of a repository. One without a size or a hash to verify it is left out, as is a name that
/// is not a plain file name: it becomes a path of this computer.
fn parse_files(repo: &str, community: bool, tree: &Value) -> Vec<Model> {
    let plain = |n: &str| n.chars().all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c)) && !n.starts_with('.');
    tree.as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| {
            let file = text(f, "path").to_string();
            let sha256 = text(f.get("lfs")?, "oid").to_lowercase();
            let size = f.get("size")?.as_u64().filter(|s| *s > 0)?;
            let valid = file.ends_with(".basalt") && plain(&file) && sha256.len() == 64 && sha256.chars().all(|c| c.is_ascii_hexdigit());
            valid.then(|| Model { repo: repo.into(), community, file, size, sha256, pack: None })
        })
        .collect()
}

fn get_json(agent: &ureq::Agent, path: &str) -> Result<Value, String> {
    match agent.get(&format!("{}{path}", base())).call() {
        Ok(r) => serde_json::from_reader(r.into_reader()).map_err(|e| e.to_string()),
        Err(ureq::Error::Status(code, _)) => Err(format!("HTTP {code}")),
        Err(e) => Err(e.to_string()),
    }
}

fn get_pack(agent: &ureq::Agent, m: &Model) -> Option<Pack> {
    let range = format!("bytes=0-{}", memory::HEADER_BYTES - 1);
    let mut head = vec![];
    agent.get(&m.url()).set("Range", &range).call().ok()?.into_reader().take(memory::HEADER_BYTES).read_to_end(&mut head).ok()?;
    memory::parse_pack(&m.file, &head)
}

/// Calls `f` with every item, several at once.
fn in_parallel<T: Sync>(items: &[T], f: impl Fn(&T) + Sync) {
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..items.len().min(6) {
            s.spawn(|| {
                while let Some(item) = items.get(next.fetch_add(1, Ordering::SeqCst)) {
                    f(item);
                }
            });
        }
    });
}

// ------------------------------------------------------------------------------------------------ state and threads

#[derive(Clone, Debug, PartialEq)]
pub struct Active {
    pub file: String,
    pub size: u64,
    pub step: Step,
    /// Bytes per second.
    pub speed: f64,
}

impl Active {
    /// How far what it is doing now is: what was already here is checked from 0 to 100 %.
    pub fn fraction(&self) -> f32 {
        match self.step {
            Step::Checking(n, all) => n as f32 / all.max(1) as f32,
            _ => self.have(),
        }
    }

    /// Part of the model that is already here.
    pub fn have(&self) -> f32 {
        let (Step::Checking(_, n) | Step::Connecting(n) | Step::Downloading(n)) = self.step;
        n as f32 / self.size.max(1) as f32
    }

    /// Seconds left at the current speed.
    pub fn left(&self) -> Option<u64> {
        let Step::Downloading(done) = self.step else { return None };
        (self.speed > 1000.0).then(|| (self.size.saturating_sub(done) as f64 / self.speed) as u64)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    Delete(String),
    /// Bytes missing on the disk.
    NoSpace(u64),
    Other(String),
}

#[derive(Clone, Default)]
pub struct State {
    pub models: Vec<Model>,
    /// The list or some header is still on its way.
    pub loading: bool,
    /// Why (part of) the list is missing.
    pub error: Option<String>,
    pub active: Option<Active>,
    /// Last download or deletion that failed: file and reason.
    pub failed: Option<(String, Failure)>,
}

pub struct Catalog {
    state: Arc<Mutex<State>>,
    cancel: Arc<AtomicBool>,
    notify: Arc<dyn Fn() + Send + Sync>,
}

fn update(state: &Mutex<State>, notify: &Arc<dyn Fn() + Send + Sync>, f: impl FnOnce(&mut State)) {
    if let Ok(mut s) = state.lock() {
        f(&mut s);
    }
    notify();
}

impl Catalog {
    pub fn new(notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        Catalog { state: Default::default(), cancel: Default::default(), notify }
    }

    pub fn state(&self) -> State {
        self.state.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn active(&self) -> Option<Active> {
        self.state.lock().ok().and_then(|s| s.active.clone())
    }

    /// Asks for the list, in the background. What is already known stays meanwhile.
    pub fn refresh(&self) {
        let (state, notify) = (self.state.clone(), self.notify.clone());
        match state.lock() {
            Ok(mut s) if !s.loading => (s.loading, s.error) = (true, None),
            _ => return,
        }
        std::thread::spawn(move || {
            let error = load(&state, &notify).err();
            update(&state, &notify, |s| {
                s.loading = false;
                s.error = s.error.take().or(error);
            });
        });
    }

    /// Downloads a model to `dir`, in the background; what was already downloaded of it is kept.
    pub fn download(&self, model: &Model, dir: &Path) {
        let active = Active { file: model.file.clone(), size: model.size, step: Step::Connecting(0), speed: 0.0 };
        match self.state.lock() {
            Ok(mut s) if s.active.is_none() => (s.active, s.failed) = (Some(active), None),
            _ => return, // one at a time
        }
        self.cancel.store(false, Ordering::SeqCst);
        let (state, notify, cancel) = (self.state.clone(), self.notify.clone(), self.cancel.clone());
        let (model, dir) = (model.clone(), dir.to_path_buf());
        std::thread::spawn(move || {
            let meter = Mutex::new(Meter::default());
            let result = save(&model, &dir, &cancel, &|step| {
                let Some(speed) = meter.lock().ok().and_then(|mut m| m.tick(step, Instant::now())) else { return };
                update(&state, &notify, |s| {
                    if let Some(a) = &mut s.active {
                        (a.step, a.speed) = (step, speed);
                    }
                });
            });
            update(&state, &notify, |s| {
                s.active = None;
                s.failed = result.err().flatten().map(|e| (model.file.clone(), e));
            });
        });
    }

    /// Stops the download; what it has got stays on the disk, to go on later.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    /// Deletes a model from the disk, or what an unfinished download left of it. Returns whether it could.
    pub fn delete(&self, model: &Model, dir: &Path) -> bool {
        if self.active().is_some_and(|a| a.file == model.file) {
            return false;
        }
        let dest = dir.join(&model.file);
        let result = download::lock(&dest).map_err(Failure::Other).and_then(|_guard| {
            let what = if model.local(dir) == Local::Ready { dest } else { model.part(dir) };
            std::fs::remove_file(what).map_err(|e| Failure::Delete(e.to_string()))
        });
        let failed = result.err().map(|e| (model.file.clone(), e));
        let done = failed.is_none();
        update(&self.state, &self.notify, |s| s.failed = failed);
        done
    }

    #[cfg(test)]
    fn wait(&self) -> State {
        for _ in 0..1000 {
            let s = self.state();
            if !s.loading && s.active.is_none() {
                return s;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("still busy");
    }
}

fn load(state: &Mutex<State>, notify: &Arc<dyn Fn() + Send + Sync>) -> Result<(), String> {
    let agent = download::agent()?;
    let mut repos: Vec<(String, bool)> = vec![];
    let official = get_json(&agent, &format!("/api/models?author={OFFICIAL}&limit=100&full=true"));
    repos.extend(official.as_ref().map(parse_repos).unwrap_or_default().into_iter().map(|r| (r, false)));
    repos.extend(COMMUNITY.iter().map(|r| (r.to_string(), true)));
    let found = Mutex::new(vec![]);
    let error = Mutex::new(official.err());
    in_parallel(&repos, |(repo, community)| match get_json(&agent, &format!("/api/models/{repo}/tree/main")) {
        Ok(tree) => found.lock().unwrap().extend(parse_files(repo, *community, &tree)),
        Err(e) => *error.lock().unwrap() = Some(e),
    });
    let mut models: Vec<Model> = found.into_inner().unwrap();
    let error = error.into_inner().unwrap();
    models.sort_by(|a, b| (&a.repo, a.size).cmp(&(&b.repo, b.size)));
    update(state, notify, |s| {
        // the headers read before are still good if the file is the same
        for m in &mut models {
            m.pack = s.models.iter().find(|o| o.sha256 == m.sha256).and_then(|o| o.pack.clone());
        }
        if !models.is_empty() {
            s.models = models.clone();
        }
        s.error = error.clone();
    });
    let pending: Vec<Model> = models.into_iter().filter(|m| m.pack.is_none()).collect();
    in_parallel(&pending, |m| {
        let pack = get_pack(&agent, m);
        update(state, notify, |s| {
            s.models.iter_mut().filter(|x| x.sha256 == m.sha256).for_each(|x| x.pack = pack.clone());
        });
    });
    Ok(())
}

/// Bytes missing on the disk of `dir` to finish a download. None if there is room (or it is not known).
pub fn space_missing(size: u64, local: Local, free: Option<u64>) -> Option<u64> {
    let done = if let Local::Partial(n) = local { n } else { 0 };
    let needed = size.saturating_sub(done) + DISK_MARGIN;
    free.filter(|f| *f < needed).map(|f| needed - f)
}

/// Free room where `dir` is or will be created.
pub fn disk_free(dir: &Path) -> Option<u64> {
    dir.ancestors().find(|d| d.is_dir()).and_then(platform::disk_free)
}

/// Err(None): cancelled.
fn save(m: &Model, dir: &Path, cancel: &AtomicBool, progress: &dyn Fn(Step)) -> Result<(), Option<Failure>> {
    let other = |e: String| Some(Failure::Other(e));
    std::fs::create_dir_all(dir).map_err(|e| other(e.to_string()))?;
    if let Some(n) = space_missing(m.size, m.local(dir), disk_free(dir)) {
        return Err(Some(Failure::NoSpace(n)));
    }
    let job = Job { url: &m.url(), dest: &dir.join(&m.file), size: m.size, sha256: &m.sha256 };
    download::fetch(&job, cancel, progress).map(drop).map_err(|e| match e {
        download::Error::Cancelled => None,
        download::Error::Failed(e) => other(e),
    })
}

/// Speed of a download, and how often it is worth telling.
#[derive(Default)]
pub struct Meter {
    last: Option<(Instant, Step)>,
    speed: f64,
}

impl Meter {
    /// The speed, if enough time has passed since the last time or the step is another one.
    pub fn tick(&mut self, step: Step, now: Instant) -> Option<f64> {
        if let Some((at, before)) = self.last {
            let seconds = now.duration_since(at).as_secs_f64();
            match (before, step) {
                (Step::Downloading(a), Step::Downloading(b)) if b >= a => {
                    if seconds < 0.5 {
                        return None;
                    }
                    let current = (b - a) as f64 / seconds;
                    // smoothed: it goes up and down a lot
                    self.speed = if self.speed == 0.0 { current } else { self.speed * 0.8 + current * 0.2 };
                }
                (Step::Checking(..), Step::Checking(..)) if seconds < 0.1 => return None,
                _ => self.speed = 0.0,
            }
        }
        self.last = Some((now, step));
        Some(self.speed)
    }
}

/// Model files in a folder, in order.
pub fn installed(dir: &Path) -> Vec<PathBuf> {
    let model = |p: &PathBuf| p.extension().is_some_and(|e| e == "basalt") && p.is_file();
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(model).collect();
    files.sort();
    files
}

/// The ones that are not in the list of Hugging Face. `before`: what this returned last time, to read only new files.
pub fn only_here(dir: &Path, listed: &[Model], before: &[Model]) -> Vec<Model> {
    installed(dir)
        .into_iter()
        .filter_map(|path| {
            let file = path.file_name()?.to_string_lossy().to_string();
            let size = std::fs::metadata(&path).ok()?.len();
            if listed.iter().any(|m| m.file == file) {
                return None;
            }
            let known = before.iter().find(|m| m.file == file && m.size == size).cloned();
            known.or_else(|| {
                let pack = memory::read_pack(&path);
                Some(Model { repo: String::new(), community: false, file, size, sha256: String::new(), pack })
            })
        })
        .collect()
}

/// Is this the model the app is set to use?
pub fn selected(cfg: &Config, m: &Model) -> bool {
    file_name(&cfg.model) == m.file
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::memory::tests::{machine, qwen4};
    use crate::memory::Machine;
    use serde_json::json;
    use std::time::Duration;

    pub fn model(file: &str, pack: Option<Pack>) -> Model {
        Model { repo: "a/b".into(), community: false, file: file.into(), size: 1000, sha256: "ab".repeat(32), pack }
    }

    #[test]
    fn repositories_of_basalt() {
        let list = json!([
            {"id": "jesdga/Qwen4-35B-A3B-Basalt", "tags": ["basalt", "moe"], "private": false, "gated": false},
            {"id": "jesdga/Other-NInfer", "tags": ["ninfer"], "private": false, "gated": false},
            {"id": "jesdga/Closed", "tags": ["basalt"], "private": false, "gated": "manual"},
            {"id": "strange", "tags": ["basalt"]},
            {"tags": null}
        ]);
        assert_eq!(parse_repos(&list), ["jesdga/Qwen4-35B-A3B-Basalt"]);
        assert!(parse_repos(&json!({"error": "x"})).is_empty());
    }

    #[test]
    fn only_files_that_can_be_verified() {
        let oid = "AB".repeat(32);
        let f = |path: &str, size: u64, oid: &str| json!({"type": "file", "path": path, "size": size, "lfs": {"oid": oid}});
        let tree = json!([
            f("M-NVFP4.basalt", 34_000_000_000, &oid),
            f("M-NVFP4.basalt.sha256", 100, &oid),
            f("no-hash.basalt", 5, "123"),
            f("..\\..\\evil.basalt", 5, &oid),
            f("sub/evil.basalt", 5, &oid),
            f("C:evil.basalt", 5, &oid),
            {"type": "file", "path": "README.md", "size": 10},
            {"type": "file", "path": "no-lfs.basalt", "size": 10}
        ]);
        let m = parse_files("jesdga/M", false, &tree);
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].name(), m[0].size, m[0].sha256.as_str()), ("M-NVFP4", 34_000_000_000, "ab".repeat(32).as_str()));
        assert_eq!(m[0].url(), "https://huggingface.co/jesdga/M/resolve/main/M-NVFP4.basalt");
        assert_eq!(m[0].page(), "https://huggingface.co/jesdga/M");
    }

    /// Sizes of the real files (2026-12-12) on an RTX 5070 Laptop with 32 GB of RAM, 19 of them free.
    #[test]
    fn what_fits_in_this_computer() {
        let pack = |name: &str, weights: f64, experts: f64, mtp: f64| {
            let name = format!("{name}.basalt");
            model(&name, Some(Pack { name: name.clone(), weights, experts, mtp, ..Default::default() }))
        };
        let fit_in = |m: &Model, machine: Machine| {
            let snap = Snapshot { machine: Some(machine), ..Default::default() };
            let mut cfg = Config { model: "Qwen4-35B-A3B-NVFP4.basalt".into(), ..Default::default() };
            cfg.options.iter_mut().find(|o| o.key == "drafter").unwrap().value = "mtp".into();
            usage(&cfg, m, &snap).map_or(Fit::Unknown, |u| fit(&u))
        };
        let here = machine(19.0);
        let big = Machine { vram_total: 32.0, vram_free: 31.0, ram_total: 64.0, ram_free: 50.0 };
        let qwen = model("Qwen4-35B-A3B-NVFP4.basalt", Some(qwen4()));
        assert_eq!((fit_in(&qwen, here), fit_in(&qwen, big)), (Fit::Tight, Fit::Fits));
        assert_eq!(fit_in(&pack("Qwen4-35B-A3B-STQ-2.500bpw-8GB", 2.25, 9.52, 0.25), here), Fit::Fits);
        assert_eq!(fit_in(&pack("Gemma-4-26B-A4B-it-NVFP4-F8", 4.05, 11.96, 0.0), here), Fit::Fits);
        // all of it has to be in the GPU
        let qwen36 = pack("Qwen3.6-35B-A3B-NVFP4", 2.9, 16.88, 0.42);
        assert_eq!((fit_in(&qwen36, here), fit_in(&qwen36, big)), (Fit::No, Fit::Fits));
        let dense = pack("Qwen3.8-27B-QUASAR-NVFP4", 18.79, 0.0, 0.0);
        assert_eq!((fit_in(&dense, here), fit_in(&dense, big)), (Fit::No, Fit::Fits));
        // it could start, with most of it read from the SSD
        assert_eq!(fit_in(&pack("Qwen3.8-FN-Q8_0", 2.0, 119.5, 0.8), here), Fit::No);
        assert_eq!(fit_in(&model("x.basalt", None), here), Fit::Unknown);
        assert!(usage(&Config::default(), &qwen, &Snapshot::default()).is_none());
    }

    #[test]
    fn room_on_the_disk() {
        const G: u64 = 1 << 30;
        assert_eq!(space_missing(34 * G, Local::Missing, Some(30 * G)), Some(5 * G));
        assert_eq!(space_missing(34 * G, Local::Partial(20 * G), Some(30 * G)), None);
        assert_eq!(space_missing(34 * G, Local::Missing, None), None);
        assert!(disk_free(&std::env::temp_dir().join("not").join("created").join("yet")).unwrap() > 0);
    }

    #[test]
    fn speed_and_time_left() {
        let (mut m, t) = (Meter::default(), Instant::now());
        let at = |ms: u64| t + Duration::from_millis(ms);
        assert_eq!(m.tick(Step::Checking(5, 10), at(0)), Some(0.0));
        assert_eq!(m.tick(Step::Downloading(1_000_000), at(10)), Some(0.0));
        assert_eq!(m.tick(Step::Downloading(1_500_000), at(200)), None);
        let speed = m.tick(Step::Downloading(11_000_000), at(1010)).unwrap();
        assert!((speed - 1e7).abs() < 1.0);
        let a = Active { file: String::new(), size: 111_000_000, step: Step::Downloading(11_000_000), speed };
        assert_eq!(a.left(), Some(10));
        assert_eq!(Active { speed: 0.0, ..a }.left(), None);
    }

    #[test]
    fn what_the_folder_has() {
        let d = std::env::temp_dir().join(format!("magma-test-local-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let m = model("m.basalt", None);
        assert_eq!(m.local(&d), Local::Missing);
        std::fs::write(d.join("m.basalt"), [0; 10]).unwrap();
        assert_eq!(m.local(&d), Local::Different);
        std::fs::write(m.part(&d), [0; 300]).unwrap();
        assert_eq!(m.local(&d), Local::Partial(300));
        let c = Catalog::new(Arc::new(|| {}));
        let guard = download::lock(&d.join(&m.file)).unwrap();
        assert!(!c.delete(&m, &d));
        assert_eq!(m.local(&d), Local::Partial(300));
        drop(guard);
        assert!(c.delete(&m, &d));
        assert_eq!(m.local(&d), Local::Different, "only the piece of the download is deleted");
        std::fs::write(d.join("m.basalt"), [0; 1000]).unwrap();
        assert_eq!(m.local(&d), Local::Ready);
        // a file of the folder that is not in the list
        std::fs::write(d.join("own.basalt"), [0; 7]).unwrap();
        let own = only_here(&d, &[m.clone()], &[]);
        assert_eq!((own.len(), own[0].name(), own[0].size, own[0].local(&d)), (1, "own", 7, Local::Ready));
        assert_eq!(installed(&d).len(), 2);
        assert!(c.delete(&m, &d));
        assert_eq!(m.local(&d), Local::Missing);
        assert!(c.state().failed.is_none() && !c.delete(&m, &d));
        assert!(matches!(c.state().failed, Some((_, Failure::Delete(_)))));
        let _ = std::fs::remove_dir_all(d);
    }

    /// The real list and headers (a few MB): `cargo test -- --ignored`
    #[test]
    #[ignore = "needs the Internet"]
    fn real_catalog() {
        let c = Catalog::new(Arc::new(|| {}));
        c.refresh();
        let s = c.wait();
        assert_eq!(s.error, None);
        assert!(s.models.iter().any(|m| m.community) && s.models.len() > 15);
        let cfg = Config { model: "Qwen4-35B-A3B-NVFP4.basalt".into(), ..Default::default() };
        let snap = Snapshot { machine: Some(machine(19.0)), ..Default::default() };
        for m in &s.models {
            let u = usage(&cfg, m, &snap);
            let parts = u.as_ref().map(|u| (u.vram.fixed, u.experts_ssd, u.experts_total, u.missing, u.context_fits));
            println!("{:45} {:6.1} GB {:?} {parts:.1?}", m.name(), m.size as f64 / 1e9, u.as_ref().map(fit));
            assert!(m.pack.is_some(), "{}", m.file);
            assert!(crate::family::of(&m.file).is_some(), "{}", m.file);
        }
    }
}
