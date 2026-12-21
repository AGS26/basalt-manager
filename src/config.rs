//! Configuration (magma.json). Everything that depends on the Basalt version lives here as data:
//! flags, values, paths of the status data. A Basalt update is then fixed by editing the JSON.

use crate::family::Family;
use crate::versions::{self, Runtime};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const CONFIG_FILE: &str = "magma.json";
/// Its name while the app was called Basalt Manager (up to 0.3.0).
pub const OLD_CONFIG_FILE: &str = "basalt-manager.json";
/// An empty file with this name next to the executable turns on portable mode (the release zip brings it). It is not the
/// JSON itself so that unzipping a new version over an old one never overwrites the settings.
pub const PORTABLE_MARKER: &str = "portable.txt";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Basalt release folder (the one that contains bin/).
    pub basalt_dir: String,
    /// Explicit executable; empty = look for bin/basalt(.exe) and then basalt(.exe) in basalt_dir.
    pub executable: String,
    /// Model file (.basalt).
    pub model: String,
    /// Model flag ("--model"); empty = positional argument.
    pub model_flag: String,
    /// Arguments before the model (usually ["serve"]).
    pub serve_args: Vec<String>,
    /// Host used to talk to the server.
    pub host: String,
    /// Python Basalt runs its server with (`--python`); empty = it looks for it (`.venv` in its folder, or the PATH).
    /// Written when changing the version of Basalt (versions.rs).
    pub python: String,
    /// Folders of libraries for the Basalt process (those of CUDA), put first in its PATH or, on Linux, in its LD_LIBRARY_PATH.
    pub env_path_prepend: Vec<String>,
    /// Logs folder; empty = <basalt_dir>/logs.
    pub log_dir: String,
    /// Settings the UI shows as selectors.
    pub options: Vec<LaunchOption>,
    /// Fixed arguments appended at the end.
    pub extra_args: Vec<String>,
    /// Data shown while Basalt runs, read from /v1/status by path.
    pub status_fields: Vec<StatusField>,
    /// Basalt version this configuration was tested with (only used for a notice).
    pub tested_version: String,
    pub ui: UiPrefs,
    /// What the performance test combines (option -> values to try).
    pub autotest: AutotestCfg,
    /// Recommendation applied by the Auto button: the test's if one was run; otherwise estimated from the hardware at startup.
    pub auto: Option<AutoRec>,
    /// Earlier measurements by model file name. The latest stays in auto for older readers.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub test_history: std::collections::BTreeMap<String, Vec<AutoRec>>,
    /// Releases already offered or silently adopted for a previously used model. Never a measurement.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub test_skips: std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
    /// What real starts taught the memory estimate, per model file name (written by the app).
    pub memory: std::collections::BTreeMap<String, crate::memory::Learned>,
    /// Models that were started without the test that is offered the first time, per file name.
    pub started: std::collections::BTreeSet<String>,
    /// Folder for the downloaded models; empty = that of the current model.
    pub models_dir: String,
    /// Settings left behind by the models used before, per file name: they come back with the model (written by the app).
    pub models: std::collections::BTreeMap<String, ModelSettings>,
    /// First installation (setup.rs).
    pub setup: SetupCfg,
    /// The same context with every model, instead of the one each had.
    pub context_shared: bool,
    /// The one wanted then: a model that admits less, or that fits less, does not change it.
    pub context_wanted: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct SetupCfg {
    /// Folder chosen for everything; it counts while there is no Basalt folder.
    pub folder: String,
    /// Model file of an installation that did not finish, to go on with it.
    pub model: String,
    /// What that installation began to download, the only thing deleted if it is cancelled: model files and, if there was
    /// no Basalt before, Basalt with its Python and CUDA.
    pub new_models: Vec<String>,
    pub new_basalt: bool,
}

/// What belongs to a model and not to the computer.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct ModelSettings {
    /// Option -> value.
    pub values: std::collections::BTreeMap<String, String>,
    pub auto: Option<AutoRec>,
}

pub const PER_MODEL: &[&str] = &["context", "kv", "drafter", "vision", "ple_io", "kv_resident", "profile_save", "alias"];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct AutotestCfg {
    pub vary: Vec<Vary>,
    /// Second phase: tried one by one on the winner of `vary`, and kept only if clearly faster.
    pub then: Vec<Vary>,
    /// If two combinations are within this % of speed, the one listed earlier in `vary` is preferred
    /// (e.g. int8 before nvfp4: more precision at equal speed).
    pub tie_percent: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Vary {
    pub key: String,
    /// In order of preference on a tie.
    pub values: Vec<String>,
}

impl Default for AutotestCfg {
    fn default() -> Self {
        let v = |key: &str, values: &[&str]| Vary {
            key: key.into(),
            values: values.iter().map(|s| s.to_string()).collect(),
        };
        Self {
            vary: vec![
                v("drafter", &["dflash2", "mtp"]),
                v("kv", &["int8", "nvfp4"]),
            ],
            // the only newer option whose best value depends on the machine and shows in a short test (measured: the
            // VRAM reserve makes no difference; keeping part of the conversation in RAM is decided by calculation)
            then: vec![v("ple_io", &["direct", "ram"])],
            tie_percent: 5.0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct AutoRec {
    /// Unknown for older measurements or when the executable did not report a release.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub basalt_version: Option<String>,
    /// "hardware" (estimated) or "test" (measured)
    pub source: String,
    /// Local date when it was computed.
    pub at: String,
    /// Option -> recommended value.
    pub values: std::collections::BTreeMap<String, String>,
    /// Test results (empty if estimated).
    pub results: Vec<TestRow>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct TestRow {
    pub values: std::collections::BTreeMap<String, String>,
    /// Mean generation speed of the fixed prompts.
    pub tok_s: Option<f64>,
    /// Speed of each prompt (code, prose).
    pub speeds: Vec<f64>,
    /// Seconds until the model was loaded.
    pub load_s: Option<f64>,
    pub error: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct LaunchOption {
    pub key: String,
    pub label: String,
    /// Basalt flag; empty = the option is only expressed through the `args` of its values.
    pub flag: String,
    pub value: String,
    /// Possible values; empty = free text field.
    pub choices: Vec<Choice>,
    pub note: String,
    /// Explanation shown by the "?" button. Empty = the built-in one for known options (i18n::option_help).
    /// Lines "• value: explanation" are shown as bullets.
    pub help: String,
    /// "slider" = slider that snaps to the values of `choices` (numeric, log scale); "range" = slider over
    /// `range`, with the exact value editable beside it; "number" = only digits; "file" / "save" = path with a button to choose it; empty = dropdown (or a text field if there are no `choices`).
    pub widget: String,
    /// Do not show the "?" button for this option.
    pub hide_help: bool,
    /// Sliders only: highest value offered (empty = the largest of `choices`). Settings → Basalt.
    pub limit: String,
    /// The user chose the limit; if not, it follows the model and the computer (recommend::context_limit).
    pub fixed_limit: bool,
    /// Heading in Settings → Basalt, for the options that are not in the main window (MAIN_TOP, MAIN_LEFT, MAIN_RIGHT):
    /// "memory", "conversation", "server" or "gpu".
    pub group: String,
    /// Basalt's default, shown while the value is empty (an empty value passes nothing).
    pub default_hint: String,
    /// For `widget: "range"`.
    pub range: Range,
    /// Only offered on computers with more than one NVIDIA card.
    pub multi_gpu: bool,
}

/// Linear slider of an amount. The exact value can also be typed, even outside the slider's ends.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Range {
    pub min: u64,
    pub max: u64,
    pub step: u64,
    /// "MiB", "GiB" or "tokens"
    pub unit: String,
    /// Takes `max` from the computer or the settings instead: "half_vram", "half_ram", "ram" or "context".
    pub max_from: String,
    /// Where the knob rests while the value is empty and Basalt decides (`default_hint` is not a number).
    pub auto_at: u64,
    /// Basalt does not take less than `min`: a smaller amount typed by hand is raised to it.
    pub strict: bool,
    /// Values the bar sticks to (besides the default): the recommended ones.
    pub magnets: Vec<u64>,
}

/// What `Range::max_from` refers to, in MiB and tokens.
#[derive(Clone, Copy, Debug, Default)]
pub struct Limits {
    pub vram_mib: Option<u64>,
    pub ram_mib: Option<u64>,
    pub context: Option<u64>,
}

impl Range {
    pub fn top(&self, l: &Limits) -> u64 {
        let unit = if self.unit == "GiB" { 1024 } else { 1 };
        let top = match self.max_from.as_str() {
            "half_vram" => l.vram_mib.map(|v| v / 2 / unit),
            "half_ram" => l.ram_mib.map(|v| v / 2 / unit),
            "ram" => l.ram_mib.map(|v| v / unit),
            "context" => l.context,
            _ => None,
        };
        let step = self.step.max(1);
        (top.unwrap_or(self.max) / step * step).max(self.min + step)
    }

    /// Nearest value of the slider.
    pub fn snap(&self, v: f64, top: u64) -> u64 {
        let step = self.step.max(1);
        ((v / step as f64).round().max(0.0) as u64 * step).clamp(self.min, top)
    }
}

/// "131072" -> "128K", "1048576" -> "1M", "100000" -> "100000" (tokens); "512" -> "512 MB"; "6" -> "6 GB"
pub fn format_amount(value: &str, unit: &str) -> String {
    let v = value.trim();
    match (unit, v.parse::<u64>()) {
        (_, Err(_)) => v.to_string(),
        ("tokens", Ok(n)) if n > 0 && n % 1_048_576 == 0 => format!("{}M", n / 1_048_576),
        ("tokens", Ok(n)) if n > 0 && n % 1024 == 0 => format!("{}K", n / 1024),
        ("MiB", Ok(n)) => format!("{n} MB"),
        ("GiB", Ok(n)) => format!("{n} GB"),
        (_, Ok(n)) => n.to_string(),
    }
}

/// What the user typed, in the option's unit. Accepts a unit ("2 GB", "128K", "1M"); without one, the option's own. For
/// tokens, a number under 1000 means thousands ("64" = 64K), as nobody wants a context of 64 tokens.
pub fn parse_amount(text: &str, unit: &str) -> Option<u64> {
    let text = text.trim().replace(',', ".").to_lowercase();
    let end = text.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(text.len());
    let n: f64 = text[..end].parse().ok()?;
    const K: f64 = 1024.0;
    let factor = match (unit, text[end..].trim()) {
        ("tokens", "") => if n < 1000.0 { K } else { 1.0 },
        ("tokens", "k") => K,
        ("tokens", "m") => K * K,
        ("MiB", "" | "m" | "mb" | "mib") | ("GiB", "" | "g" | "gb" | "gib") => 1.0,
        ("MiB", "g" | "gb" | "gib") => K,
        ("GiB", "m" | "mb" | "mib") => 1.0 / K,
        _ => return None,
    };
    Some((n * factor).round() as u64)
}

impl LaunchOption {
    /// Shown in the main window: the important ones and any custom option of the JSON.
    pub fn in_main(&self) -> bool {
        [MAIN_TOP, MAIN_LEFT, MAIN_RIGHT].iter().any(|keys| keys.contains(&self.key.as_str()))
            || !more_options().iter().any(|o| o.key == self.key)
    }

    /// Numeric slider values that do not exceed the limit. A limit set by hand between two of them is one more.
    pub fn slider_stops(&self) -> Vec<u64> {
        let limit: u64 = self.limit.trim().parse().unwrap_or(u64::MAX);
        let all: Vec<u64> = self
            .choices
            .iter()
            .filter_map(|c| c.value.trim().parse().ok())
            .collect();
        if all.len() != self.choices.len() {
            return vec![];
        }
        let mut stops: Vec<u64> = all.iter().copied().filter(|v| *v <= limit).collect();
        if !stops.is_empty() && !stops.contains(&limit) && all.iter().any(|v| *v > limit) {
            stops.push(limit);
        }
        stops
    }

    /// Where the slider of the limit stops, up to `max`: every value but the smallest (with 32K…1M: 64K…1M), as the slider
    /// of the value needs some room.
    pub fn limit_stops(&self, max: u64) -> Vec<u64> {
        self.all_stops().into_iter().skip(1).filter(|l| *l <= max).collect()
    }

    /// The limit chosen by hand, or "" for the recommended one, which is calculated later.
    pub fn set_limit(&mut self, limit: &str, stops: &[u64]) {
        let (Some(least), Some(most)) = (stops.first(), stops.last()) else { return };
        self.fixed_limit = false;
        if let Ok(l) = limit.trim().parse::<u64>() {
            let l = l.clamp(*least, *most);
            (self.limit, self.fixed_limit) = (l.to_string(), true);
            if self.value.trim().parse::<u64>().is_ok_and(|v| v > l) {
                self.value = l.to_string();
            }
        }
    }

    /// The numeric choices, whatever the limit.
    pub fn all_stops(&self) -> Vec<u64> {
        self.choices.iter().filter_map(|c| c.value.trim().parse().ok()).collect()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Choice {
    pub value: String,
    pub label: String,
    /// Arguments that replace `flag value` for this value (e.g. drafter off -> ["--spec","0"]).
    pub args: Option<Vec<String>>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct StatusField {
    pub label: String,
    /// Dotted path inside the /v1/status JSON (e.g. "machine.gpu.used_mib").
    pub path: String,
    /// Optional path of a total ("used / total").
    pub total_path: String,
    /// text | tokens | duration | tps | mib | gib | celsius | watts | percent
    pub format: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct UiPrefs {
    /// auto | es | en
    pub language: String,
    /// dark | light | auto (that of the system)
    pub theme: String,
    /// acrylic | mica | none
    pub backdrop: String,
    pub tray_notice_shown: bool,
    pub settings_open: bool,
    /// Panel with the /v1/status data (model, speeds, VRAM…). Hidden by default: the web console already shows them.
    pub show_status: bool,
    /// What the X does while Basalt runs: "tray" (minimize to the tray), "stop" (quit and stop Basalt) or
    /// "leave" (quit without stopping Basalt, to free the app's memory).
    pub close_action: String,
    /// Look for a new version of the app at startup (asks GitHub; nothing is downloaded until the user clicks).
    pub check_updates: bool,
    /// Newest version of Basalt there was when the user chose an older one: it is not announced again.
    pub passed_over: String,
    /// How much the model thinks in the chat: the last level chosen ("none", "low", "high"…, "on" in models without levels).
    pub chat_effort: String,
    /// Keep the chats, in the folder `chats` beside this file.
    pub chat_history: bool,
    /// Context used as a percentage, instead of "3.2K / 128K".
    pub chat_percent: bool,
    /// Open the chat as soon as Basalt has loaded.
    pub chat_at_start: bool,
    /// Size of the text of the chat, in points.
    pub chat_size: f32,
    /// Instructions for the model, in every conversation.
    pub chat_instructions: String,
    /// Colours for people who do not tell some of them apart.
    pub color_blind: bool,
    /// The main window without the launch settings, tall and narrow. Off in the files from before it existed.
    pub simple: bool,
    /// Name of the first branch when git is started from the chat. Empty: the one git has set.
    pub git_branch: String,
    /// Ask before switching the entire repository from a subfolder. Otherwise block it.
    pub git_switch_from_subfolder: bool,
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            language: "auto".into(),
            theme: "dark".into(),
            backdrop: "acrylic".into(),
            tray_notice_shown: false,
            settings_open: true,
            show_status: false,
            close_action: "tray".into(),
            check_updates: true,
            passed_over: String::new(),
            chat_effort: "high".into(),
            chat_history: true,
            chat_percent: false,
            chat_at_start: false,
            chat_size: 14.0,
            chat_instructions: String::new(),
            color_blind: false,
            simple: false,
            git_branch: String::new(),
            git_switch_from_subfolder: false,
        }
    }
}

fn ch(value: &str, label: &str) -> Choice {
    Choice {
        value: value.into(),
        label: label.into(),
        args: None,
    }
}

impl Default for Config {
    /// Generic values for a new machine, taken from Basalt's documentation, with labels in the system
    /// language. Each installation then saves its own JSON.
    fn default() -> Self {
        let es = crate::platform::system_is_spanish();
        let l = |a: &str, b: &str| -> String {
            if es {
                a.into()
            } else {
                b.into()
            }
        };
        Self {
            basalt_dir: String::new(),
            executable: String::new(),
            model: String::new(),
            model_flag: "--model".into(),
            serve_args: vec!["serve".into()],
            host: "127.0.0.1".into(),
            python: String::new(),
            env_path_prepend: vec![],
            log_dir: String::new(),
            options: vec![
                LaunchOption {
                    key: "context".into(),
                    label: l("Contexto", "Context"),
                    flag: "--max-context".into(),
                    value: "32768".into(),
                    choices: vec![
                        ch("32768", "32K"),
                        ch("65536", "64K"),
                        ch("131072", "128K"),
                        ch("262144", "256K"),
                        ch("524288", "512K"),
                        ch("786432", "768K"),
                        ch("1048576", "1M"),
                    ],
                    note: String::new(),
                    help: String::new(),
                    widget: "slider".into(),
                    hide_help: true,
                    limit: "262144".into(),
                    ..Default::default()
                },
                LaunchOption {
                    key: "kv".into(),
                    label: l("Caché KV", "KV cache"),
                    flag: "--kv".into(),
                    value: "int8".into(),
                    choices: vec![
                        ch("int8", "int8"),
                        ch("nvfp4", "nvfp4"),
                        ch("k8v4", "k8v4"),
                        ch("fp16", "fp16"),
                    ],
                    note: String::new(),
                    help: String::new(),
                    widget: String::new(),
                    hide_help: false,
                    limit: String::new(),
                    ..Default::default()
                },
                LaunchOption {
                    key: "drafter".into(),
                    label: "Drafter".into(),
                    flag: "--drafter".into(),
                    value: "dflash2".into(),
                    choices: vec![
                        ch("dflash2", "DFlash 2"),
                        ch("mtp", "MTP"),
                        Choice {
                            value: "off".into(),
                            label: l("Sin drafter", "No drafter"),
                            args: Some(vec!["--spec".into(), "0".into()]),
                        },
                    ],
                    note: String::new(),
                    help: String::new(),
                    widget: String::new(),
                    hide_help: false,
                    limit: String::new(),
                    ..Default::default()
                },
                LaunchOption {
                    key: "port".into(),
                    label: l("Puerto", "Port"),
                    flag: "--port".into(),
                    value: "8080".into(),
                    choices: vec![],
                    note: String::new(),
                    help: String::new(),
                    widget: String::new(),
                    hide_help: false,
                    limit: String::new(),
                    ..Default::default()
                },
                LaunchOption {
                    key: "vision".into(),
                    label: l("Visión", "Vision"),
                    flag: "--vision".into(),
                    value: "off".into(),
                    choices: vec![ch("dynamic", "dynamic"), ch("off", "off"), ch("cpu", "cpu")],
                    note: String::new(),
                    help: String::new(),
                    widget: String::new(),
                    hide_help: false,
                    limit: String::new(),
                    ..Default::default()
                },
            ],
            extra_args: vec![],
            status_fields: default_status_fields(),
            tested_version: "0.10.0".into(),
            ui: UiPrefs::default(),
            autotest: AutotestCfg::default(),
            auto: None,
            test_history: Default::default(),
            test_skips: Default::default(),
            memory: Default::default(),
            started: Default::default(),
            models_dir: String::new(),
            models: Default::default(),
            setup: Default::default(),
            context_shared: false,
            context_wanted: String::new(),
        }
        .with_more_options()
    }
}

/// Options of the main window: sliders over the whole width and, under them, two columns. The other known ones are in Settings → Basalt.
pub const MAIN_TOP: &[&str] = &["context", "kv_resident", "vram_reserve", "ram_reserve", "resident_budget"];
pub const MAIN_LEFT: &[&str] = &["kv", "drafter", "vision", "idle_unload"];
pub const MAIN_RIGHT: &[&str] = &["ple_io", "max_running", "port", "listen"];
/// Groups of the options in Settings → Basalt, in two columns. Their titles are the texts "group_…".
pub const GROUPS_LEFT: &[&str] = &["memory", "conversation", "gpu"];
pub const GROUPS_RIGHT: &[&str] = &["server"];

/// Options that earlier builds had and belong elsewhere (reasoning effort: the chat client decides it).
const RETIRED: &[&str] = &["effort"];

/// Options added after the first version. They start empty, so they change nothing until used.
fn more_options() -> Vec<LaunchOption> {
    let o = |group: &str, key: &str, flag: &str, widget: &str, hint: &str, choices: &[&str]| LaunchOption {
        key: key.into(),
        flag: flag.into(),
        widget: widget.into(),
        group: group.into(),
        default_hint: hint.into(),
        // the labels come from i18n. While the value is empty the default one shows as chosen; without a default, "" is
        // one more choice
        choices: std::iter::once("")
            .filter(|_| hint.is_empty() && !choices.is_empty())
            .chain(choices.iter().copied())
            .map(|v| ch(v, v))
            .collect(),
        multi_gpu: group == "gpu",
        ..Default::default()
    };
    let amount = |group: &str, key: &str, flag: &str, hint: &str, range: Range| LaunchOption {
        range,
        ..o(group, key, flag, "range", hint, &[])
    };
    let mib = |min: u64, max: u64, step: u64, max_from: &str| Range {
        min,
        max,
        step,
        unit: "MiB".into(),
        max_from: max_from.into(),
        ..Default::default()
    };
    vec![
        o("memory", "ple_io", "--ple-io", "", "direct", &["direct", "ram"]),
        // unset, each model has its own: 700 on most
        amount("memory", "vram_reserve", "--vram-reserve-mib", "auto", Range {
            auto_at: 700,
            strict: true,
            magnets: vec![512, 1024],
            ..mib(256, 4096, 64, "half_vram")
        }),
        amount("memory", "ram_reserve", "--ram-reserve-mib", "2048", Range { magnets: vec![4096], ..mib(512, 16384, 256, "half_ram") }),
        // unset, all that fit: the right end
        amount("memory", "resident_budget", "--resident-budget-gib", "auto", Range {
            unit: "GiB".into(),
            auto_at: u64::MAX,
            strict: true,
            ..mib(1, 64, 1, "ram")
        }),
        amount("memory", "checkpoint_pool", "--checkpoint-pool-mib", "4096", Range {
            strict: true,
            magnets: vec![1024, 2048],
            ..mib(256, 8192, 256, "")
        }),
        // unset, the whole conversation: the right end. Less than 20480 is refused by Qwen4
        amount("memory", "kv_resident", "--kv-resident", "all", Range {
            unit: "tokens".into(),
            auto_at: u64::MAX,
            strict: true,
            magnets: vec![32_768, 65_536],
            ..mib(20_480, 131_072, 4096, "context")
        }),
        o("memory", "profile_save", "--expert-profile-save", "save", "", &[]),
        o("conversation", "max_running", "--max-running", "number", "1", &[]),
        amount("conversation", "conv_ram", "--conversation-cache-mib", "0", Range { magnets: vec![4096, 8192], ..mib(0, 16384, 512, "half_ram") }),
        amount("conversation", "conv_disk", "--conversation-cache-disk-mib", "0", Range { magnets: vec![10_240, 20_480, 51_200], ..mib(0, 102_400, 1024, "") }),
        o("server", "alias", "--alias", "", "", &[]),
        o("server", "listen", "--host", "", "127.0.0.1", &["127.0.0.1", "0.0.0.0"]),
        o("server", "api_key_file", "--api-key-file", "file", "", &[]),
        o("server", "idle_unload", "--idle-unload", "", "", &["300", "900", "1800", "3600"]),
        o("gpu", "gpu", "--gpu", "", "0", &[]),
        o("gpu", "gpu_mode", "--gpu-mode", "", "", &["peer", "split", "tensor", "pool"]),
    ]
}

/// Splits a line typed by the user into arguments: spaces separate, double quotes group. Backslashes are plain
/// characters (Windows paths).
pub fn split_args(line: &str) -> Vec<String> {
    let (mut out, mut cur, mut quoted, mut any) = (vec![], String::new(), false, false);
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            c => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The opposite of `split_args`.
pub fn join_args(args: &[String]) -> String {
    let quote = |a: &String| {
        if a.is_empty() || a.contains(char::is_whitespace) {
            format!("\"{a}\"")
        } else {
            a.clone()
        }
    };
    args.iter().map(quote).collect::<Vec<_>>().join(" ")
}

/// Last value of a flag in a command line ("--kv int8" or "--kv=int8").
pub fn arg_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    arg_values(args, flag).next_back()
}

fn arg_values<'a, 'b>(args: &'a [String], flag: &'b str) -> impl DoubleEndedIterator<Item = &'a str> + 'b
where
    'a: 'b,
{
    args.iter().enumerate().filter_map(move |(i, a)| match a.strip_prefix(flag) {
        Some("") => args.get(i + 1).map(String::as_str),
        Some(rest) => rest.strip_prefix('='),
        None => None,
    })
}

/// Basalt leaves a leading UTF-8 BOM out of a key file's first line (seen with 0.10.0; its notes date it from 0.9.0).
fn without_bom(line: &str) -> &str {
    line.strip_prefix('\u{FEFF}').unwrap_or(line)
}

/// Diagnostics must account for every occurrence, even if a later flag overrides it.
/// Relative key files are opened from the server's working directory. A line with a BOM counts with and without it.
pub fn secrets(args: &[String], dir: &Path) -> Vec<String> {
    use std::io::{BufRead, BufReader};
    let files = arg_values(args, "--api-key-file").flat_map(|name| {
        let path = dir.join(name);
        if !path.is_file() {
            return vec![];
        }
        let Ok(file) = std::fs::File::open(path) else { return vec![] };
        let mut line = String::new();
        if BufReader::new(file).read_line(&mut line).is_err() {
            return vec![];
        }
        vec![line.trim().to_owned(), without_bom(&line).trim().to_owned()]
    });
    let mut keys = Vec::new();
    for key in arg_values(args, "--api-key").map(String::from).chain(files) {
        if !key.is_empty() && !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

pub fn default_status_fields() -> Vec<StatusField> {
    let es = crate::platform::system_is_spanish();
    let l = |a: &'static str, b: &'static str| if es { a } else { b };
    let f = |label: &str, path: &str, total: &str, format: &str| StatusField {
        label: label.into(),
        path: path.into(),
        total_path: total.into(),
        format: format.into(),
    };
    vec![
        f(l("Modelo", "Model"), "model", "", "text"),
        f(
            l("Contexto", "Context"),
            "context.max_positions",
            "",
            "tokens",
        ),
        f(l("Activo", "Uptime"), "uptime_s", "", "duration"),
        f("Decode", "last_timings.predicted_per_second", "", "tps"),
        f("Prefill", "last_timings.prompt_per_second", "", "tps"),
        f(l("Peticiones", "Requests"), "activity.requests", "", "text"),
        f(
            "VRAM",
            "machine.gpu.used_mib",
            "machine.gpu.total_mib",
            "mib",
        ),
        f("GPU", "machine.gpu.temp_c", "", "celsius"),
        f(l("Potencia", "Power"), "machine.gpu.power_w", "", "watts"),
        f(
            "RAM",
            "machine.ram.used_gib",
            "machine.ram.total_gib",
            "gib",
        ),
    ]
}

impl Config {
    /// Adds the options this version knows and the JSON (written by an older one) lacks. A value the user had in
    /// `extra_args` moves to its option, so nothing is passed twice and the command line stays equivalent.
    fn with_more_options(mut self) -> Self {
        for o in self.options.extract_if(.., |o| RETIRED.contains(&o.key.as_str())) {
            if !o.value.trim().is_empty() {
                self.extra_args.extend([o.flag, o.value]); // what was set keeps applying
            }
        }
        for mut new in more_options() {
            let new_key = new.key.clone();
            // how a known option is shown belongs to the app, not to the JSON an older version wrote
            if let Some(o) = self.options.iter_mut().find(|o| o.key == new.key) {
                *o = LaunchOption {
                    label: std::mem::take(&mut o.label),
                    flag: std::mem::take(&mut o.flag),
                    value: std::mem::take(&mut o.value),
                    choices: if o.choices.is_empty() || !new.default_hint.is_empty() { new.choices } else { std::mem::take(&mut o.choices) },
                    note: std::mem::take(&mut o.note),
                    help: std::mem::take(&mut o.help),
                    ..new
                };
                // a JSON without the option's value but with the flag among the extra arguments
                if o.value.trim().is_empty() {
                    let flag = o.flag.clone();
                    if let Some(v) = self.take_extra(&flag) {
                        self.options.iter_mut().filter(|o| o.key == new_key).for_each(|o| o.value = v.clone());
                    }
                }
                continue;
            }
            let known = self.options.iter().any(|o| {
                o.flag == new.flag
                    || o.choices.iter().flat_map(|c| c.args.iter().flatten()).any(|a| flag_name(a) == new.flag)
            });
            if known {
                continue;
            }
            new.value = self.take_extra(&new.flag).unwrap_or_default();
            self.options.push(new);
        }
        self.restore_model_options();
        self.tidy();
        self
    }

    /// Takes a flag given once, with its value, out of `extra_args`.
    fn take_extra(&mut self, flag: &str) -> Option<String> {
        let found: Vec<usize> =
            (0..self.extra_args.len()).filter(|i| flag_name(&self.extra_args[*i]) == flag).collect();
        let [i] = found[..] else { return None };
        let inline = self.extra_args[i].split_once('=').map(|(_, v)| v.to_string());
        let next = self.extra_args.get(i + 1).filter(|v| !v.starts_with("--")).cloned();
        let value = inline.clone().or(next).filter(|v| !v.trim().is_empty())?;
        self.extra_args.drain(i..i + if inline.is_some() { 1 } else { 2 });
        Some(value)
    }

    /// Values that depend on another one: with at least the whole context in VRAM, that is all of the conversation (no
    /// value), also if the context grows later.
    pub fn tidy(&mut self) {
        let number = |c: &Config, key: &str| c.option(key).and_then(|o| o.value.trim().parse::<u64>().ok());
        if let (Some(context), Some(kv)) = (number(self, "context"), number(self, "kv_resident")) {
            if kv >= context {
                self.options.iter_mut().filter(|o| o.key == "kv_resident").for_each(|o| o.value.clear());
            }
        }
    }

    /// Flags of `extra_args` that an option already passes.
    pub fn repeated_extra(&self) -> Vec<String> {
        let own = Config { extra_args: vec![], ..self.clone() }.build_args(None).0;
        self.extra_args
            .iter()
            .map(|a| flag_name(a))
            .filter(|f| f.starts_with("--") && own.iter().any(|a| flag_name(a) == *f))
            .map(String::from)
            .collect()
    }

    /// `extra_args` writes the API key itself: `--api-key=<key>` or `--api-key <key>`, read as `secrets` reads them.
    /// An empty `--api-key=` or a trailing `--api-key` writes none (Basalt refuses that start on its own).
    pub fn direct_key_in_extra(&self) -> bool {
        arg_values(&self.extra_args, "--api-key").any(|k| !k.is_empty())
    }

    /// The latest measurement may belong to another release after a version switch.
    pub fn test_for_release(&self, release: &str) -> Option<&AutoRec> {
        let matches = |r: &&AutoRec| r.source == "test" && !r.values.is_empty() && r.basalt_version.as_deref() == Some(release);
        self.auto.as_ref().filter(matches).or_else(|| {
            self.test_history.get(&file_name(&self.model))?.iter().find(matches)
        })
    }

    /// Save a successful measurement for the model that ran it. Only show results for the current model.
    pub fn record_test(&mut self, model: &str, rec: AutoRec) -> bool {
        let name = file_name(model);
        let current = name == file_name(&self.model);
        let slot = if current {
            &mut self.auto
        } else {
            &mut self.models.entry(name.clone()).or_default().auto
        };
        let history = self.test_history.entry(name.clone()).or_default();
        if rec.basalt_version.is_some() {
            history.retain(|old| old.basalt_version != rec.basalt_version);
        }
        if let Some(old) = slot.take().filter(|old| old.source == "test") {
            // An unknown release cannot supersede a legacy measurement. Keep the first such record.
            let keep = match &old.basalt_version {
                Some(_) => old.basalt_version != rec.basalt_version,
                None => !history.iter().any(|r| r.basalt_version.is_none()),
            };
            if keep {
                history.push(old);
            }
        }
        if history.is_empty() {
            self.test_history.remove(&name);
        }
        *slot = Some(rec);
        current
    }

    pub fn model_test(&self, name: &str) -> Option<&AutoRec> {
        let auto = if name == file_name(&self.model) { self.auto.as_ref() } else { self.models.get(name)?.auto.as_ref() };
        auto.filter(|r| r.source == "test")
    }

    fn measured_releases<'a>(&'a self, name: &str) -> impl Iterator<Item = &'a str> {
        self.model_test(name).into_iter().chain(self.test_history.get(name).into_iter().flatten())
            .filter_map(|r| r.basalt_version.as_deref())
    }

    /// Adopt the first detected release for all old models, including those not currently selected.
    pub fn baseline_tests(&mut self, release: &str) -> bool {
        let current = file_name(&self.model);
        let names = self.started.iter().chain(self.memory.keys()).chain(self.models.keys()).chain([&current]);
        let mut changed = false;
        for name in names {
            if !self.is_new(name) && !self.test_skips.contains_key(name) && self.measured_releases(name).next().is_none() {
                self.test_skips.insert(name.clone(), [release.to_owned()].into());
                changed = true;
            }
        }
        changed
    }

    /// A known model needs a repeat offer only when there is a previous release to compare with.
    pub fn offer_retest(&self, path: &str, release: &str) -> bool {
        let name = file_name(path);
        let skipped = self.test_skips.get(&name);
        if skipped.is_some_and(|s| s.contains(release)) {
            return false;
        }
        let mut known = skipped.is_some_and(|s| !s.is_empty());
        for measured in self.measured_releases(&name) {
            if measured == release {
                return false;
            }
            known = true;
        }
        known
    }

    /// Nothing is known of that model in this computer: it has not started, its first start was not decided, and it has no test.
    pub fn is_new(&self, path: &str) -> bool {
        let name = file_name(path);
        !name.is_empty() && !self.started.contains(&name) && !self.memory.contains_key(&name) && self.model_test(&name).is_none()
    }

    /// API key clients must send, if one is configured (`--api-key-file`: first line of the file, or `--api-key`).
    /// Read as Basalt reads it: a relative path from its working directory, without a leading BOM.
    pub fn api_key(&self) -> Option<String> {
        let (args, _, _) = self.build_args(None);
        let from_file = arg_value(&args, "--api-key-file")
            .and_then(|p| std::fs::read_to_string(Path::new(&self.basalt_dir).join(p)).ok())
            .and_then(|t| t.lines().next().map(|l| without_bom(l).trim().to_string()));
        from_file
            .or_else(|| arg_value(&args, "--api-key").map(String::from))
            .filter(|k| !k.is_empty())
    }

    /// Would other devices reach a server without a key?
    pub fn exposed_without_key(&self) -> bool {
        let (args, _, _) = self.build_args(None);
        arg_value(&args, "--host").is_some_and(|h| !matches!(h, "127.0.0.1" | "localhost" | "::1"))
            && self.api_key().is_none()
    }

    pub fn option(&self, key: &str) -> Option<&LaunchOption> {
        self.options.iter().find(|o| o.key == key)
    }

    pub fn set(&mut self, key: &str, value: String) {
        self.options.iter_mut().filter(|o| o.key == key).for_each(|o| o.value = value.clone());
    }

    /// What is known of the configured model.
    pub fn family(&self) -> Option<&'static Family> {
        crate::family::of(&file_name(&self.model))
    }

    /// Would the configured model take this value? Yes, if the model is not a known one.
    pub fn accepts(&self, key: &str, value: &str) -> bool {
        self.family().is_none_or(|f| f.accepts(key, value))
    }

    /// Choices that make sense for the configured model. One without any of its own gets "" (Basalt's default).
    pub fn choices_for(&self, o: &LaunchOption) -> Vec<Choice> {
        let mut out: Vec<Choice> = o.choices.iter().filter(|c| self.accepts(&o.key, &c.value)).cloned().collect();
        let nothing = !out.iter().any(|c| c.value != "off") && o.choices.iter().any(|c| c.value != "off");
        if o.default_hint.is_empty() && !out.iter().any(|c| c.value.is_empty()) && (nothing || o.value.trim().is_empty()) && o.key != "vision" {
            // with a single drafter, the default is that one: it goes by its name
            let only = self.family().filter(|_| o.key == "drafter").map_or("", |f| f.drafter);
            out.insert(0, ch("", only));
        }
        out
    }

    /// Changes the model. Its settings come back if it was used before; if not, the ones of the previous model that it
    /// does not accept, or that only made sense with it, go back to their default.
    pub fn use_model(&mut self, path: &str) {
        const LIMIT: &str = "context_limit"; // the one set by hand, among the settings of a model
        let (old, new) = (file_name(&self.model), file_name(path));
        let limit_of_new = self.models.get(&new).and_then(|m| m.values.get(LIMIT).cloned());
        let Some((value, limit, fixed)) = self.option("context").map(|o| (o.value.clone(), o.limit.clone(), o.fixed_limit)) else {
            return self.settings_of_model(path);
        };
        self.settings_of_model(path);
        if old == new || new.is_empty() {
            return;
        }
        if let Some(m) = self.models.get_mut(&old).filter(|_| fixed) {
            m.values.insert(LIMIT.into(), limit.clone());
        }
        let max = self.model_max_context();
        let at_most = |n: &str| n.trim().parse::<u64>().map_or_else(|_| n.to_string(), |v| v.min(max).to_string());
        if self.context_shared {
            let wanted = if self.context_wanted.trim().is_empty() { value } else { self.context_wanted.clone() };
            self.set("context", at_most(&wanted));
        }
        // without one of its own, the limit is the recommended one (calculated later)
        let limit = if self.context_shared { fixed.then_some(limit) } else { limit_of_new };
        if let Some(o) = self.options.iter_mut().find(|o| o.key == "context") {
            o.fixed_limit = limit.is_some();
            if let Some(l) = limit {
                o.limit = at_most(&l);
            }
        }
    }

    /// The most the model admits, whatever fits in this computer.
    pub fn model_max_context(&self) -> u64 {
        let all = self.option("context").and_then(|o| o.all_stops().into_iter().max()).unwrap_or(u64::MAX);
        self.family().map_or(all, |f| f.max_context)
    }

    /// A context chosen by its amount, that can be more than the slider offers: then the limit goes up with it.
    pub fn choose_context(&mut self, tokens: u64) {
        let tokens = tokens.min(self.model_max_context());
        if let Some(o) = self.options.iter_mut().find(|o| o.key == "context") {
            o.value = tokens.to_string();
            if o.limit.trim().parse::<u64>().is_ok_and(|l| l < tokens) {
                (o.limit, o.fixed_limit) = (tokens.to_string(), true);
            }
        }
        self.remember_context();
    }

    /// The user changed the context: it is the one for all the models, if they share it.
    pub fn remember_context(&mut self) {
        if let Some(value) = self.option("context").map(|o| o.value.clone()).filter(|_| self.context_shared) {
            self.context_wanted = value;
        }
    }

    fn settings_of_model(&mut self, path: &str) {
        let (old, new) = (file_name(&self.model), file_name(path));
        let old_family = self.family();
        self.model = path.trim().to_string();
        if old == new {
            return; // the same file in another folder
        }
        if !old.is_empty() {
            let values = PER_MODEL.iter().filter_map(|k| self.option(k).map(|o| (k.to_string(), o.value.clone()))).collect();
            self.models.insert(old, ModelSettings { values, auto: self.auto.clone() });
        }
        if new.is_empty() {
            self.auto = None;
            return; // none: the options wait for the next one
        }
        if let Some(saved) = self.models.remove(&new) {
            for (key, value) in saved.values {
                self.set(&key, value);
            }
            self.auto = saved.auto;
            self.restore_model_options();
            return;
        }
        // the test measured the other model
        self.auto = None;
        let family = self.family();
        let is_same = |other: Option<&Family>| family.zip(other).is_some_and(|(a, b)| a.same(b));
        if !is_same(old_family) {
            // what was set for another pack of the same model suits this one
            let sibling = self.models.iter().find(|(file, _)| is_same(crate::family::of(file))).map(|(_, m)| m.values.clone());
            match sibling {
                Some(values) => values.into_iter().for_each(|(key, value)| self.set(&key, value)),
                None => self.set("alias", String::new()),
            }
        }
        // each model keeps its own profile of experts, beside the one that was in use
        let profile = self
            .option("profile_save")
            .map(|o| o.value.clone())
            .into_iter()
            .chain(self.models.values().filter_map(|m| m.values.get("profile_save").cloned()))
            .find(|v| !v.trim().is_empty());
        let own = profile.map(|p| Path::new(p.trim()).with_file_name(&new).with_extension("prof").to_string_lossy().to_string());
        self.set("profile_save", own.unwrap_or_default());
        let Some(family) = family else {
            // nothing is known about it: what Basalt does by default is what is sure to work
            for key in ["kv", "drafter", "ple_io", "kv_resident", "profile_save"] {
                self.set(key, String::new());
            }
            self.set("vision", "off".into());
            return;
        };
        self.adapt_model_options(family);
    }

    fn restore_model_options(&mut self) {
        // Older versions treated Nano as unknown and could save another model's drafter.
        if let Some(family) = self.family().filter(|f| f.is_mistral_nano()) {
            self.adapt_model_options(family);
        } else {
            self.offer_model_kv();
        }
    }

    fn adapt_model_options(&mut self, family: &Family) {
        for key in PER_MODEL {
            let Some(value) = self.option(key).map(|o| o.value.clone()) else { continue };
            // (with several to choose from, "default" would be one of them under another name)
            let unnamed = value.trim().is_empty() && (*key == "kv" || (*key == "drafter" && family.drafter.is_empty()));
            if family.accepts(key, &value) && !unnamed {
                continue;
            }
            self.set(key, match *key {
                "drafter" if unnamed => "dflash2".to_string(),
                "kv" => family.usual_kv().to_string(),
                "context" => family.max_context.to_string(),
                "vision" => "off".to_string(),
                _ => String::new(),
            });
        }
        self.offer_model_kv();
    }

    /// The formats only some models have, for the list of the KV cache.
    fn offer_model_kv(&mut self) {
        let wanted = self.family().is_some_and(|f| f.kv.contains(&"fp8"));
        if let Some(o) = self.options.iter_mut().find(|o| o.key == "kv" && wanted && !o.choices.is_empty()) {
            if !o.choices.iter().any(|c| c.value == "fp8") {
                o.choices.push(ch("fp8", "fp8"));
            }
        }
    }

    /// Where new models are saved.
    pub fn models_dir(&self) -> PathBuf {
        let parent = |p: &str| Path::new(p.trim()).parent().filter(|d| !d.as_os_str().is_empty()).map(Path::to_path_buf);
        if !self.models_dir.trim().is_empty() {
            return PathBuf::from(self.models_dir.trim());
        }
        parent(&self.model).unwrap_or_else(|| self.basalt_home().join("models"))
    }

    /// `--python`, unless the user already passes one.
    pub fn python_args(&self) -> Vec<String> {
        let own = self.extra_args.iter().chain(&self.serve_args).any(|a| flag_name(a) == "--python");
        let python = self.python.trim();
        if own || python.is_empty() { vec![] } else { vec!["--python".into(), python.into()] }
    }

    /// Folder with the versions of Basalt, one beside the other.
    pub fn basalt_home(&self) -> PathBuf {
        let chosen = Some(self.setup.folder.trim()).filter(|f| !f.is_empty()).map(Path::new);
        let parent = Path::new(self.basalt_dir.trim()).parent().filter(|d| !d.as_os_str().is_empty());
        parent.or(chosen).map(Path::to_path_buf).unwrap_or_else(|| dirs::home_dir().unwrap_or_else(std::env::temp_dir).join("basalt"))
    }

    /// Changes to another folder of Basalt, that runs with `runtime`. The settings stay as they are: what a version does
    /// not take is only left out when starting it, so going back leaves everything as it was.
    pub fn use_install(&mut self, dir: &Path, runtime: &Runtime) {
        let old = PathBuf::from(self.basalt_dir.trim());
        let mut paths: Vec<String> = vec![];
        for p in &self.env_path_prepend {
            let inside = Path::new(p.trim()).strip_prefix(&old).ok().filter(|_| !old.as_os_str().is_empty());
            let moved = inside.map(|rest| dir.join(rest)).filter(|d| d.is_dir());
            match moved {
                // the shared libraries take the place of those that were inside the old version
                _ if inside.is_some() && runtime.cuda.is_some() && versions::has_cuda(Path::new(p.trim())) => {}
                Some(d) => paths.push(d.to_string_lossy().to_string()),
                None => paths.push(p.clone()),
            }
        }
        for shared in runtime.msvc.iter().chain(&runtime.cuda).map(|c| c.to_string_lossy().to_string()) {
            if !paths.contains(&shared) {
                paths.insert(0, shared);
            }
        }
        self.env_path_prepend = paths;
        self.python = runtime.python.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
        self.basalt_dir = dir.to_string_lossy().to_string();
        self.executable.clear();
    }

    /// Port: the value of the "port" option; if missing, Basalt's default (8080).
    pub fn port(&self) -> u16 {
        self.option("port")
            .and_then(|o| o.value.trim().parse().ok())
            .unwrap_or(8080)
    }

    pub fn host(&self) -> &str {
        if self.host.trim().is_empty() {
            "127.0.0.1"
        } else {
            self.host.trim()
        }
    }

    pub fn base_url(&self) -> String {
        format!("http://{}:{}", self.host(), self.port())
    }

    /// Basalt listens to the other devices of the network too.
    pub fn on_the_network(&self) -> bool {
        arg_value(&self.build_args(None).0, "--host").is_some_and(|h| matches!(h, "0.0.0.0" | "::"))
    }

    /// The address to give to others: with access from the network, the one this computer has in it (127.0.0.1 is, in each
    /// device, that same device). The app itself always uses `base_url`.
    pub fn shared_url(&self) -> String {
        match network_address().filter(|_| self.on_the_network()) {
            Some(ip) => format!("http://{ip}:{}", self.port()),
            None => self.base_url(),
        }
    }

    pub fn log_dir(&self) -> PathBuf {
        if !self.log_dir.trim().is_empty() {
            PathBuf::from(self.log_dir.trim())
        } else {
            Path::new(&self.basalt_dir).join("logs")
        }
    }

    /// Basalt executable: explicit, or searched inside basalt_dir.
    pub fn executable(&self) -> Option<PathBuf> {
        if !self.executable.trim().is_empty() {
            let p = PathBuf::from(self.executable.trim());
            return p.is_file().then_some(p);
        }
        let name = if cfg!(windows) {
            "basalt.exe"
        } else {
            "basalt"
        };
        let dir = Path::new(&self.basalt_dir);
        [dir.join("bin").join(name), dir.join(name)]
            .into_iter()
            .find(|p| p.is_file())
    }

    /// Full argument line. `supported`: flags listed by `--help` (None = unknown, nothing is filtered).
    /// Returns (arguments, keys of options skipped as unsupported, unknown flags in extra_args).
    pub fn build_args(
        &self,
        supported: Option<&HashSet<String>>,
    ) -> (Vec<String>, Vec<String>, Vec<String>) {
        let mut args: Vec<String> = self.serve_args.clone();
        if !self.model.trim().is_empty() {
            if !self.model_flag.trim().is_empty() {
                args.push(self.model_flag.trim().to_string());
            }
            args.push(self.model.trim().to_string());
        }
        args.extend(self.python_args());
        let ok = |a: &str| match supported {
            Some(set) => !a.starts_with("--") || set.contains(flag_name(a)),
            None => true,
        };
        let mut skipped = vec![];
        // Keep global GPU preferences intact when switching models: what these refuse stays saved and is not sent.
        let strict = self.family().filter(|f| f.is_mistral_nano() || f.is_muse_glimmer());
        for opt in &self.options {
            let value = opt.value.trim();
            if value.is_empty() {
                continue;
            }
            if strict.is_some_and(|f| !f.accepts(&opt.key, value)) {
                skipped.push(opt.key.clone());
                continue;
            }
            let piece: Vec<String> = match opt
                .choices
                .iter()
                .find(|c| c.value == value)
                .and_then(|c| c.args.clone())
            {
                Some(a) => a,
                None if !opt.flag.trim().is_empty() => {
                    vec![opt.flag.trim().to_string(), value.to_string()]
                }
                None => continue,
            };
            if piece.iter().all(|a| ok(a)) {
                args.extend(piece);
            } else {
                skipped.push(opt.key.clone());
            }
        }
        let extra_start = args.len();
        args.extend(self.extra_args.iter().cloned());
        // Mask before filtering so a key beginning with "--" cannot become a warning.
        let unknown_extra = (extra_start..args.len())
            .map(|i| diagnostic_arg(&args, i))
            .filter(|a| !ok(a))
            .map(String::from)
            .collect();
        (args, skipped, unknown_extra)
    }

    /// Is the option supported with its current value? None = unknown.
    pub fn option_supported(
        &self,
        opt: &LaunchOption,
        supported: Option<&HashSet<String>>,
    ) -> Option<bool> {
        let set = supported?;
        let value = opt.value.trim();
        let piece: Vec<String> = match opt
            .choices
            .iter()
            .find(|c| c.value == value)
            .and_then(|c| c.args.clone())
        {
            Some(a) => a,
            None => vec![opt.flag.trim().to_string()],
        };
        Some(
            piece
                .iter()
                .filter(|a| a.starts_with("--"))
                .all(|a| set.contains(flag_name(a))),
        )
    }
}

fn diagnostic_arg(args: &[String], i: usize) -> &str {
    if i > 0 && args[i - 1] == "--api-key" {
        "***"
    } else if args[i].starts_with("--api-key=") {
        "--api-key=***"
    } else {
        &args[i]
    }
}

/// For logs and CLI output only. Pass the original arguments to Basalt.
pub fn diagnostic_command(args: &[String]) -> String {
    (0..args.len()).map(|i| diagnostic_arg(args, i)).collect::<Vec<_>>().join(" ")
}

/// Name of a file without its folder ("" for an empty path).
pub fn file_name(path: &str) -> String {
    Path::new(path.trim()).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

/// "--max-context=4" -> "--max-context"
pub fn flag_name(arg: &str) -> &str {
    arg.split('=').next().unwrap_or(arg)
}

/// Where the JSON lives: next to the executable (portable mode: the JSON or the marker is there) or in the user's config folder.
pub fn config_path() -> PathBuf {
    if let Some(dir) = crate::platform::program_file().as_deref().and_then(Path::parent) {
        let p = dir.join(CONFIG_FILE);
        adopt(&dir.join(OLD_CONFIG_FILE), &p);
        if p.is_file() || dir.join(PORTABLE_MARKER).is_file() {
            return p;
        }
    }
    let base = dirs::config_dir().unwrap_or_else(std::env::temp_dir);
    let p = base.join("magma").join(CONFIG_FILE);
    adopt(&base.join("basalt-manager").join(OLD_CONFIG_FILE), &p);
    p
}

/// First start with the new name: the settings of the old one are copied (the old file stays, as a backup).
fn adopt(old: &Path, new: &Path) {
    if new.exists() || !old.is_file() {
        return;
    }
    if let Some(dir) = new.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::copy(old, new);
}

pub fn load(path: &Path) -> Result<Config, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map(Config::with_more_options)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

pub fn save(path: &Path, cfg: &Config) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// The address of this computer in its network, if it is in one. Looked at again every few seconds: it changes with the Wi-Fi.
fn network_address() -> Option<std::net::IpAddr> {
    use std::time::{Duration, Instant};
    static LAST: std::sync::Mutex<Option<(Instant, Option<std::net::IpAddr>)>> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, ip)) = *last {
        if at.elapsed() < Duration::from_secs(5) {
            return ip;
        }
    }
    // the system chooses by where it would go out; with UDP nothing is sent
    let look = || {
        let socket = std::net::UdpSocket::bind(("0.0.0.0", 0)).ok()?;
        socket.connect(("8.8.8.8", 80)).ok()?;
        Some(socket.local_addr().ok()?.ip()).filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
    };
    let ip = look();
    *last = Some((Instant::now(), ip));
    ip
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        let mut c = Config::default();
        c.model = "m.basalt".into();
        c.extra_args = vec!["--alias".into(), "qwen4".into()];
        c
    }

    #[test]
    fn secrets_include_overridden_values_and_only_the_first_file_line() {
        let args = split_args("--api-key --dummy --api-key=a=b --api-key= --api-key=a=b \
            --api-key-file serve-help.txt --api-key-file=engine-help.txt --api-key-file missing.txt --api-key");
        let keys = secrets(&args, Path::new("tests/fixtures"));
        assert_eq!(keys, [
            "--dummy", "a=b",
            include_str!("../tests/fixtures/serve-help.txt").lines().next().unwrap(),
            include_str!("../tests/fixtures/engine-help.txt").lines().next().unwrap(),
        ]);
        assert_eq!(arg_value(&args, "--api-key"), Some("a=b"));
    }

    #[test]
    fn key_files_are_read_as_basalt_reads_them() {
        let dir = std::env::temp_dir().join(format!("magma-key-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("keys")).unwrap();
        std::fs::write(dir.join("keys/bom.txt"), "\u{FEFF} dummy-bom-key \r\nsecond line\n").unwrap();
        std::fs::write(dir.join("keys/plain.txt"), "dummy-plain-key\n").unwrap();
        // masking: a BOM line with and without its BOM, a plain line once
        let args = split_args("--api-key-file keys/bom.txt --api-key-file=keys/plain.txt");
        assert_eq!(secrets(&args, &dir), ["\u{FEFF} dummy-bom-key", "dummy-bom-key", "dummy-plain-key"]);

        let mut c = cfg();
        c.basalt_dir = dir.to_string_lossy().into();
        c.set("api_key_file", "keys/bom.txt".into());
        assert_eq!(c.api_key().as_deref(), Some("dummy-bom-key"));
        // a relative path is Basalt's: from basalt_dir, not from Magma's working directory
        c.basalt_dir = dir.join("keys").to_string_lossy().into();
        c.set("api_key_file", "plain.txt".into());
        assert_eq!(c.api_key().as_deref(), Some("dummy-plain-key"));
        c.basalt_dir = dir.join("other").to_string_lossy().into();
        assert_eq!(c.api_key(), None);
        // an absolute one stays as it is
        c.set("api_key_file", dir.join("keys/plain.txt").to_string_lossy().into());
        assert_eq!(c.api_key().as_deref(), Some("dummy-plain-key"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn launch_diagnostics_hide_api_keys() {
        let mut c = cfg();
        c.extra_args = split_args(
            r#"--api-key "dummy secret" --api-key=dummy=inline --api-key-file keys.txt --alias=demo"#,
        );
        let (args, _, unknown) = c.build_args(Some(&HashSet::new()));
        assert!(diagnostic_command(&args).ends_with(
            "--api-key *** --api-key=*** --api-key-file keys.txt --alias=demo"
        ));
        assert_eq!(unknown, ["--api-key", "--api-key=***", "--api-key-file", "--alias=demo"]);
        assert!(args.ends_with(&c.extra_args));

        c.extra_args = split_args("--api-key --dummy-secret --other");
        let supported = HashSet::from(["--api-key".to_string()]);
        let (args, _, unknown) = c.build_args(Some(&supported));
        assert_eq!(unknown, ["--other"]);
        assert!(diagnostic_command(&args).ends_with("--api-key *** --other"));
    }

    #[test]
    fn builds_args_without_help() {
        let (args, skipped, unknown) = cfg().build_args(None);
        assert_eq!(&args[..3], &["serve", "--model", "m.basalt"]);
        assert!(args.windows(2).any(|w| w == ["--max-context", "32768"]));
        assert!(args.ends_with(&["--alias".to_string(), "qwen4".to_string()]));
        assert!(skipped.is_empty() && unknown.is_empty());
    }

    #[test]
    fn choice_args_replace_flag() {
        let mut c = cfg();
        c.options
            .iter_mut()
            .find(|o| o.key == "drafter")
            .unwrap()
            .value = "off".into();
        let (args, _, _) = c.build_args(None);
        assert!(args.windows(2).any(|w| w == ["--spec", "0"]));
        assert!(!args.iter().any(|a| a == "--drafter"));
    }

    #[test]
    fn unsupported_flags_are_skipped() {
        let set: HashSet<String> = [
            "--model",
            "--max-context",
            "--kv",
            "--port",
            "--vision",
            "--alias",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let (args, skipped, unknown) = cfg().build_args(Some(&set));
        assert_eq!(skipped, vec!["drafter".to_string()]);
        assert!(!args.iter().any(|a| a == "--drafter"));
        assert!(unknown.is_empty());
    }

    #[test]
    fn positional_model() {
        let mut c = cfg();
        c.model_flag.clear();
        let (args, _, _) = c.build_args(None);
        assert_eq!(&args[..2], &["serve", "m.basalt"]);
    }

    #[test]
    fn example_config_parses() {
        let c: Config = serde_json::from_str(include_str!("../magma.example.json")).unwrap();
        assert_eq!(c.port(), 8080);
        assert_eq!(c.option("context").unwrap().slider_stops().last(), Some(&262144));
        assert_eq!(c.ui.close_action, "tray");
        let (args, skipped, _) = c.build_args(None);
        assert!(skipped.is_empty());
        assert!(args.windows(2).any(|w| w == ["--kv", "int8"]));
    }

    /// A 0.2 configuration: the new options appear empty and hidden, what was in extra_args moves to them.
    #[test]
    fn older_json_gains_options_without_changing_the_command() {
        let old: Config = serde_json::from_str(
            r#"{"model":"m.basalt",
                "options":[{"key":"port","flag":"--port","value":"8090"}],
                "extra_args":["--alias","qwen4","--ple-io","direct","--vram-reserve-mib=512","--debug",
                              "--expert-profile-save","C:\\my ia\\q.prof"]}"#,
        )
        .unwrap();
        let before = old.build_args(None).0;
        let new = old.with_more_options();
        assert_eq!(new.extra_args, vec!["--debug"]);
        assert_eq!(new.option("alias").unwrap().value, "qwen4");
        assert_eq!(new.option("vram_reserve").unwrap().value, "512");
        let after = new.build_args(None).0;
        for f in ["--port", "--alias", "--ple-io", "--vram-reserve-mib", "--expert-profile-save"] {
            assert_eq!(arg_value(&before, f), arg_value(&after, f), "{f}");
        }
        // the only difference in length is "--flag=value" written as two arguments
        assert_eq!(after.len(), before.len() + 1);
        // and doing it again changes nothing
        assert_eq!(new.clone().with_more_options(), new);
    }

    /// Nothing of the previous model is left that would stop the new one from starting, and it all comes back with it.
    #[test]
    fn mistral_nano_settings() {
        let old = Config { model: "Mistral-5-Nano-Preview-MXFP4.basalt".into(), ..Config::default() };
        let restored = old.with_more_options();
        assert_eq!(restored.option("drafter").unwrap().value, "");
        assert_eq!(restored.choices_for(restored.option("drafter").unwrap())[0].label, "MTP");
        let mut c = Config { model: "Qwen4-35B-A3B.basalt".into(), ..Config::default() };
        for (key, value) in [("kv", "nvfp4"), ("vision", "cpu"), ("drafter", "dflash2"), ("gpu_mode", "split")] {
            c.set(key, value.into());
        }
        c.use_model("Mistral-5-Nano-Preview-MXFP4.basalt");
        let f = c.family().unwrap();
        assert_eq!((f.max_context, f.drafter), (1_048_576, "MTP"));
        assert!(f.accepts("vision", "dynamic") && !f.accepts("vision", "1"));
        assert!(f.accepts("gpu_mode", "peer") && !f.accepts("gpu_mode", "tensor"));
        let choices = c.choices_for(c.option("kv").unwrap());
        assert!(choices.iter().any(|v| v.value == "fp8"));
        assert!(choices.iter().any(|v| v.value == "int8"));
        let (args, skipped, _) = c.build_args(None);
        assert_eq!(arg_value(&args, "--kv"), Some("fp8"));
        assert_eq!(arg_value(&args, "--drafter"), None);
        assert_eq!(arg_value(&args, "--gpu-mode"), None);
        assert_eq!(skipped, ["gpu_mode"]);
        c.use_model("Qwen4-35B-A3B.basalt");
        assert_eq!(arg_value(&c.build_args(None).0, "--gpu-mode"), Some("split"));
    }

    /// Basalt 0.10.0 refuses peer for Muse Glimmer 1.5 (dense); what the previous model had that it refuses is not sent.
    #[test]
    fn muse_glimmer_settings() {
        let mut c = Config { model: "Qwen4-35B-A3B.basalt".into(), ..Config::default() };
        for (key, value) in [("kv", "k8v4"), ("drafter", "mtp"), ("gpu_mode", "peer")] {
            c.set(key, value.into());
        }
        c.use_model("Muse-Glimmer-1.5-30B-NVFP4.basalt");
        assert_eq!(c.choices_for(c.option("drafter").unwrap())[0].label, "DFlash 2");
        let kv: Vec<_> = c.choices_for(c.option("kv").unwrap()).into_iter().map(|v| v.value).collect();
        assert!(kv.contains(&"fp8".into()) && kv.contains(&"nvfp4".into()) && !kv.contains(&"k8v4".into()), "{kv:?}");
        let modes: Vec<_> = c.choices_for(c.option("gpu_mode").unwrap()).into_iter().map(|v| v.value).collect();
        assert!(!modes.contains(&"peer".into()) && modes.contains(&"split".into()), "{modes:?}");
        let (args, skipped, _) = c.build_args(None);
        assert_eq!(arg_value(&args, "--drafter"), None);
        assert_eq!(arg_value(&args, "--gpu-mode"), None);
        assert_ne!(arg_value(&args, "--kv"), Some("k8v4"));
        assert!(skipped.contains(&"gpu_mode".to_string()), "{skipped:?}");
    }

    #[test]
    fn legacy_models_get_one_silent_baseline_without_relabeling_tests() {
        let mut c = cfg();
        c.started.insert("skipped.basalt".into());
        c.memory.insert("learned.basalt".into(), Default::default());
        c.auto = Some(AutoRec { source: "test".into(), ..Default::default() });
        c.use_model("unused.basalt");
        c.use_model("active.basalt");
        c.record_test("active.basalt", AutoRec {
            source: "test".into(), basalt_version: Some("0.8.0".into()), ..Default::default()
        });
        assert!(c.baseline_tests("0.9.0"));
        let mut c: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert!(!c.baseline_tests("0.10.0"));
        assert_eq!(c.test_skips.len(), 3);
        for name in ["skipped.basalt", "learned.basalt", "m.basalt"] {
            assert!(!c.offer_retest(name, "0.9.0"));
            assert!(c.offer_retest(name, "0.10.0"));
        }
        assert_eq!(c.model_test("m.basalt").unwrap().basalt_version, None);
        assert!(c.is_new("unused.basalt"));
        assert!(c.offer_retest("active.basalt", "0.9.0"));
        assert!(!c.offer_retest("active.basalt", "0.8.0"));
    }

    #[test]
    fn test_history_survives_retesting_and_model_changes() {
        let mut c = cfg();
        let measured = |version: &str, speed| AutoRec {
            basalt_version: Some(version.into()),
            source: "test".into(),
            values: [("kv".into(), "int8".into())].into(),
            results: vec![TestRow { tok_s: Some(speed), ..Default::default() }],
            ..Default::default()
        };
        let a = measured("0.9.0", 10.0);
        let b = measured("0.10.0", 20.0);
        c.set("kv", "nvfp4".into());
        let before = c.build_args(None);
        assert!(c.record_test("models/m.basalt", a.clone()));
        assert!(c.record_test("m.basalt", b.clone()));
        assert_eq!(c.build_args(None), before);
        assert_eq!(c.test_history["m.basalt"], [a]);
        c.use_model("other.basalt");
        let other = measured("0.9.0", 30.0);
        assert!(c.record_test("other.basalt", other.clone()));
        // The first model's result arrives after the user has selected another one.
        let again = measured("0.9.0", 40.0);
        assert!(!c.record_test("m.basalt", again.clone()));
        assert_eq!(c.auto, Some(other.clone()));
        let mut c: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        c.use_model("m.basalt");
        assert_eq!(c.auto, Some(again));
        assert_eq!(c.test_history["m.basalt"], [b.clone()]);
        let latest = measured("0.9.0", 50.0);
        c.record_test("m.basalt", latest.clone());
        assert_eq!(c.auto, Some(latest));
        assert_eq!(c.test_history["m.basalt"], [b]);
        assert_eq!(c.test_history.len(), 1);
        assert_eq!(c.models["other.basalt"].auto, Some(other));
    }

    #[test]
    fn test_history_keeps_legacy_results_unversioned() {
        let mut c: Config = serde_json::from_str(r#"{
            "model":"m.basalt", "tested_version":"0.10.0",
            "auto":{"source":"test","at":"legacy","results":[{"tok_s":42.0}]}
        }"#).unwrap();
        let legacy = c.auto.clone().unwrap();
        assert_eq!(legacy.basalt_version, None);
        assert_eq!(legacy.results[0].tok_s, Some(42.0));
        assert!(c.test_history.is_empty());
        let known = AutoRec { basalt_version: Some("0.10.0".into()), ..legacy.clone() };
        let unknown = AutoRec { source: "test".into(), at: "later".into(), ..Default::default() };
        c.record_test("m.basalt", unknown.clone());
        c.record_test("m.basalt", known.clone());
        c.record_test("m.basalt", unknown.clone());
        let c: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(c.auto, Some(unknown));
        assert_eq!(c.test_history["m.basalt"], [legacy, known]);
        assert!(c.started.is_empty());
    }

    #[test]
    fn changing_the_model() {
        let dir = std::path::Path::new("models");
        let at = |name: &str| dir.join(name).to_string_lossy().to_string();
        let value = |c: &Config, key: &str| c.option(key).unwrap().value.clone();
        let mut c = Config { model: at("Qwen4-35B-A3B-NVFP4.basalt"), ..Config::default() };
        for (key, v) in [("context", "524288"), ("kv", "nvfp4"), ("drafter", "mtp"), ("vision", "dynamic"), ("ple_io", "direct"),
                         ("kv_resident", "32768"), ("alias", "qwen4"), ("port", "8090")] {
            c.set(key, v.into());
        }
        c.set("profile_save", at("qwen4.prof"));
        c.auto = Some(AutoRec { source: "test".into(), ..Default::default() });
        let before = c.clone();

        // another pack of the same model: only what depends on the file changes
        c.use_model(&at("Qwen4-35B-A3B-STQ-2.500bpw-8GB.basalt"));
        assert_eq!((value(&c, "alias"), value(&c, "kv"), value(&c, "drafter")), ("qwen4".into(), "nvfp4".into(), "mtp".into()));
        assert_eq!(value(&c, "profile_save"), at("Qwen4-35B-A3B-STQ-2.500bpw-8GB.prof"));
        assert!(c.auto.is_none());

        c.use_model(&at("Gemma-4-12B-it-F8.basalt"));
        for key in ["drafter", "ple_io", "kv_resident", "profile_save", "alias"] {
            assert_eq!(value(&c, key), "", "{key}");
        }
        assert_eq!((value(&c, "kv"), value(&c, "vision"), value(&c, "context")), ("fp8".into(), "off".into(), "262144".into()));
        assert_eq!(value(&c, "port"), "8090");
        let offered = |c: &Config, key: &str| -> Vec<String> {
            c.choices_for(c.option(key).unwrap()).into_iter().map(|c| c.value).collect()
        };
        assert_eq!(offered(&c, "kv"), ["fp16", "fp8"]);
        assert_eq!(offered(&c, "drafter"), ["", "off"]);
        assert_eq!(c.choices_for(c.option("drafter").unwrap())[0].label, "Assistant", "its only drafter, not a \"default\"");
        assert_eq!(offered(&c, "vision"), ["off"]);

        // a pack not used yet of a model that was: with the settings of the other one
        let mut back = c.clone();
        back.use_model(&at("Qwen4-35B-A3B-MXFP8.basalt"));
        assert_eq!((value(&back, "alias"), value(&back, "kv"), value(&back, "drafter")), ("qwen4".into(), "nvfp4".into(), "mtp".into()));
        assert_eq!(value(&back, "profile_save"), at("Qwen4-35B-A3B-MXFP8.prof"));

        // none selected, and then one again
        let mut none = c.clone();
        none.use_model("");
        assert!(none.model.is_empty() && none.family().is_none());
        none.use_model(&at("Gemma-4-26B-A4B-it-NVFP4-F8.basalt"));
        assert_eq!((value(&none, "kv"), value(&none, "drafter")), ("fp8".into(), String::new()));
        none.use_model("");
        none.use_model(&before.model);
        assert_eq!(none.build_args(None), before.build_args(None));

        // a model that is not known: Basalt's defaults. The profiles come back with one that has them
        c.use_model(&at("New-Model.basalt"));
        assert_eq!((value(&c, "kv"), value(&c, "profile_save")), (String::new(), String::new()));
        // from there to one with several drafters never used: no "default" beside their names
        let mut known = Config { models: Default::default(), ..c.clone() };
        known.use_model(&at("Qwen4-35B-A3B-NVFP4.basalt"));
        assert_eq!(offered(&known, "drafter"), ["dflash2", "mtp", "off"]);
        assert!(!offered(&known, "kv").contains(&String::new()));
        c.use_model(&at("Qwen3.8-FN-UD-IQ1_S.basalt"));
        assert_eq!(value(&c, "profile_save"), at("Qwen3.8-FN-UD-IQ1_S.prof"));

        c.use_model(&before.model);
        assert_eq!((c.auto.clone(), c.build_args(None)), (before.auto.clone(), before.build_args(None)));
        assert_eq!(offered(&c, "kv"), ["int8", "nvfp4", "k8v4", "fp16"]);
        // the first start is only asked about once, and not of what has been measured
        let mut first = c.clone();
        let gemma = at("Gemma-4-12B-it-F8.basalt");
        assert!(first.is_new(&gemma) && !first.is_new(&first.model) && !first.is_new(""), "the one in use has a test");
        first.use_model(&gemma);
        assert!(first.is_new(&gemma) && !first.is_new(&before.model), "the test of the other one is kept with it");
        first.started.insert(file_name(&gemma));
        assert!(!first.is_new("elsewhere/Gemma-4-12B-it-F8.basalt"));
        first.started.clear();
        first.memory.insert(file_name(&gemma), Default::default());
        assert!(!first.is_new(&gemma), "it has started here before");
        // the same file in another folder keeps everything
        c.use_model("elsewhere/Qwen4-35B-A3B-NVFP4.basalt");
        assert_eq!(value(&c, "alias"), "qwen4");
    }

    #[test]
    fn folder_for_the_models() {
        let mut c = Config { basalt_dir: "ia/basalt-v0.7.3".into(), ..Config::default() };
        assert_eq!(c.models_dir(), Path::new("ia").join("models"));
        c.model = "packs/m.basalt".into();
        assert_eq!(c.models_dir(), Path::new("packs"));
        c.models_dir = "other".into();
        assert_eq!(c.models_dir(), Path::new("other"));
    }

    /// Every option has a place: the main window or a heading of the settings.
    #[test]
    fn every_option_is_shown_somewhere() {
        let c = cfg();
        for key in MAIN_TOP.iter().chain(MAIN_LEFT).chain(MAIN_RIGHT) {
            assert!(c.option(key).is_some(), "{key}");
        }
        for o in c.options.iter().filter(|o| !o.in_main()) {
            assert!(GROUPS_LEFT.iter().chain(GROUPS_RIGHT).any(|g| *g == o.group), "{}", o.key);
        }
        for group in GROUPS_LEFT.iter().chain(GROUPS_RIGHT) {
            assert_ne!(crate::i18n::t(crate::i18n::Lang::En, &format!("group_{group}")), "?", "{group}");
        }
    }

    /// A JSON written by hand, without the list of options: those of the app are used and take the values too.
    #[test]
    fn extra_args_move_also_without_a_list_of_options() {
        let c: Config = serde_json::from_str(r#"{"extra_args":["--vram-reserve-mib","512","--debug"]}"#).unwrap();
        let before = c.build_args(None).0;
        let c = c.with_more_options();
        assert_eq!(c.option("vram_reserve").unwrap().value, "512");
        assert_eq!(c.extra_args, vec!["--debug"]);
        assert_eq!(c.build_args(None).0.len(), before.len());
    }

    #[test]
    fn new_options_are_silent_by_default() {
        let (args, _, _) = cfg().build_args(None);
        for o in more_options() {
            assert!(!args.contains(&o.flag) || o.flag == "--alias", "{}", o.flag);
        }
    }

    #[test]
    fn a_limit_set_by_hand() {
        let mut o = cfg().option("context").unwrap().clone();
        o.value = "131072".into();
        let stops = o.limit_stops(262_144);
        assert_eq!(stops, [65_536, 131_072, 262_144]);
        o.set_limit("100000", &stops);
        assert_eq!((o.limit.as_str(), o.fixed_limit, o.value.as_str()), ("100000", true, "100000"));
        assert_eq!(o.slider_stops(), [32_768, 65_536, 100_000]);
        o.set_limit("9000000", &stops);
        assert_eq!((o.limit.as_str(), o.value.as_str()), ("262144", "100000"));
        o.set_limit("1", &stops);
        assert_eq!(o.limit, "65536");
        o.set_limit("", &stops);
        assert!(!o.fixed_limit && o.limit == "65536", "until it is calculated");
    }

    #[test]
    fn conversation_in_vram_never_exceeds_the_context() {
        let mut c = cfg();
        let set = |c: &mut Config, key: &str, v: &str| {
            c.options.iter_mut().find(|o| o.key == key).unwrap().value = v.into();
            c.tidy();
        };
        set(&mut c, "context", "131072");
        set(&mut c, "kv_resident", "65536");
        assert_eq!(arg_value(&c.build_args(None).0, "--kv-resident"), Some("65536"));
        set(&mut c, "context", "32768");
        assert_eq!(c.option("kv_resident").unwrap().value, "");
        assert_eq!(arg_value(&c.build_args(None).0, "--kv-resident"), None);
    }

    #[test]
    fn retired_options_leave_their_value_in_extra_args() {
        let old: Config = serde_json::from_str(
            r#"{"options":[{"key":"effort","flag":"--reasoning-effort","value":"high"},
                           {"key":"idle_unload","flag":"--idle-unload","value":"120","widget":"number"},
                           {"key":"ple_io","flag":"--ple-io","value":"","choices":[{"value":""},{"value":"ram"}]}]}"#,
        )
        .unwrap();
        let new = old.with_more_options();
        assert!(new.option("effort").is_none());
        assert_eq!(new.extra_args, vec!["--reasoning-effort", "high"]);
        let idle = new.option("idle_unload").unwrap();
        assert!(idle.value == "120" && idle.choices.len() == 5 && idle.widget.is_empty());
        assert_eq!(new.option("ple_io").unwrap().choices.len(), 2); // no "default" apart from the default one
    }

    #[test]
    fn amounts() {
        for (text, unit, want) in [
            ("512", "MiB", Some(512)),
            ("512 MB", "MiB", Some(512)),
            ("1,5 GB", "MiB", Some(1536)),
            ("6", "GiB", Some(6)),
            ("2048 MB", "GiB", Some(2)),
            ("128K", "tokens", Some(131_072)),
            ("64", "tokens", Some(65_536)),
            ("1m", "tokens", Some(1_048_576)),
            ("100000", "tokens", Some(100_000)),
            ("0", "tokens", Some(0)),
            ("", "MiB", None),
            ("abc", "MiB", None),
            ("5 km", "MiB", None),
        ] {
            assert_eq!(parse_amount(text, unit), want, "{text} {unit}");
        }
        // what is shown can be typed back
        for (v, unit) in [("131072", "tokens"), ("100000", "tokens"), ("1048576", "tokens"), ("2048", "MiB"), ("7", "GiB")] {
            assert_eq!(parse_amount(&format_amount(v, unit), unit).unwrap().to_string(), v);
        }
    }

    #[test]
    fn ranges() {
        let c = cfg();
        let range = |key: &str| c.option(key).unwrap().range.clone();
        let pc = Limits { vram_mib: Some(8151), ram_mib: Some(32_400), context: Some(131_072) };
        assert_eq!(range("vram_reserve").top(&pc), 4032);
        assert_eq!(range("resident_budget").top(&pc), 31);
        assert_eq!(range("kv_resident").top(&pc), 131_072);
        assert_eq!(range("ram_reserve").top(&Limits::default()), 16_384);
        let kv = range("kv_resident");
        assert_eq!(kv.snap(5000.0, 131_072), 20_480);
        assert_eq!(kv.snap(33_000.0, 131_072), 32_768);
        assert_eq!(range("vram_reserve").snap(0.0, 4032), 256);
    }

    #[test]
    fn args_line_round_trip() {
        let v = split_args(r#"--a  1 --p "C:\my dir\x.prof" --e "" --b=2"#);
        assert_eq!(v, vec!["--a", "1", "--p", r"C:\my dir\x.prof", "--e", "", "--b=2"]);
        assert_eq!(split_args(&join_args(&v)), v);
        assert_eq!(arg_value(&v, "--b"), Some("2"));
        assert_eq!(arg_value(&v, "--p"), Some(r"C:\my dir\x.prof"));
        assert_eq!(arg_value(&v, "--none"), None);
    }

    #[test]
    fn repeated_flags_and_exposure() {
        let mut c = cfg();
        assert!(c.repeated_extra().is_empty() && !c.exposed_without_key());
        c.extra_args.extend(["--port".into(), "1".into(), "--host=0.0.0.0".into()]);
        assert_eq!(c.repeated_extra(), vec!["--port"]);
        assert!(c.exposed_without_key());
        c.extra_args.extend(["--api-key".into(), "k".into()]);
        assert_eq!(c.api_key().as_deref(), Some("k"));
        assert!(!c.exposed_without_key());
    }

    #[test]
    fn a_key_written_in_the_extra_arguments() {
        let with = |line: &str| Config { extra_args: split_args(line), ..cfg() }.direct_key_in_extra();
        for line in [
            "--api-key secret1",
            "--api-key=secret1",
            "--api-key \"two words\"",
            "--api-key=\"two words\"",
            "--port 1 --api-key secret1 --api-key secret2",
            "--api-key-file key.txt --api-key secret1",
            "--api-key= --api-key secret1",
            "--api-key --port",
        ] {
            assert!(with(line), "{line}");
        }
        for line in [
            "",
            "--api-key=",
            "--api-key",
            "--api-key \"\"",
            "--api-key-file key.txt",
            "--api-key-file=key.txt",
            "--api-keys=secret1",
            "--alias api-key --api-key-file key.txt",
            "-api-key secret1",
        ] {
            assert!(!with(line), "{line}");
        }
        let mut c = cfg();
        c.set("api_key_file", "key.txt".into());
        assert!(!c.direct_key_in_extra(), "the option is not an extra argument");
    }

    #[test]
    fn the_address_for_others() {
        let mut c = Config::default();
        assert_eq!(c.shared_url(), c.base_url(), "only this computer");
        c.set("listen", "0.0.0.0".into());
        assert!(c.base_url().contains("127.0.0.1"));
        if let Some(ip) = network_address() {
            assert!(!ip.is_loopback() && !ip.is_unspecified());
            assert_eq!(c.shared_url(), format!("http://{ip}:{}", c.port()));
        }
    }

    #[test]
    fn settings_of_the_old_name_are_adopted_once() {
        let d = std::env::temp_dir().join(format!("magma-test-adopt-{}", std::process::id()));
        let (old, new) = (d.join(OLD_CONFIG_FILE), d.join("sub").join(CONFIG_FILE));
        std::fs::create_dir_all(&d).unwrap();
        adopt(&old, &new);
        assert!(!new.exists());
        std::fs::write(&old, r#"{"model":"a"}"#).unwrap();
        adopt(&old, &new);
        assert_eq!(load(&new).unwrap().model, "a");
        // what is saved later with the new name is not overwritten
        std::fs::write(&new, r#"{"model":"b"}"#).unwrap();
        adopt(&old, &new);
        assert_eq!(load(&new).unwrap().model, "b");
        assert!(old.is_file());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn tolerant_json() {
        let c: Config = serde_json::from_str(
            r#"{"basalt_dir":"x","unknown_key":1,"options":[{"key":"port","value":"9000"}]}"#,
        )
        .unwrap();
        assert_eq!(c.port(), 9000);
        assert_eq!(c.serve_args, vec!["serve"]);
        assert!(c.ui.check_updates, "on for settings saved by older versions");
    }

    #[test]
    fn context_of_each_model_or_of_all() {
        let (qwen, gemma) = ("m/Qwen4-35B-A3B-NVFP4.basalt", "m/Gemma-4-31B-it-NVFP4-F8.basalt");
        let context = |c: &Config| c.option("context").map(|o| (o.value.clone(), o.limit.clone(), o.fixed_limit)).unwrap();
        let fix = |c: &mut Config, limit: &str| {
            let o = c.options.iter_mut().find(|o| o.key == "context").unwrap();
            (o.limit, o.fixed_limit) = (limit.into(), true);
        };
        let mut c = Config { model: qwen.into(), ..Default::default() };
        fix(&mut c, "1048576");
        c.set("context", "524288".into());
        // each one its own, the limit set by hand too
        c.use_model(gemma);
        assert_eq!((context(&c).0.as_str(), context(&c).2), ("262144", false));
        c.set("context", "32768".into());
        c.use_model(qwen);
        assert_eq!(context(&c), ("524288".into(), "1048576".into(), true));
        c.use_model(gemma);
        assert_eq!((context(&c).0.as_str(), context(&c).2), ("32768", false));
        // the same for all, as far as each one goes
        c.use_model(qwen);
        c.context_shared = true;
        c.remember_context();
        c.use_model(gemma);
        assert_eq!(context(&c), ("262144".into(), "262144".into(), true));
        c.use_model(qwen);
        assert_eq!(context(&c).0, "524288", "a smaller model does not lower it for the others");
        c.set("context", "65536".into());
        c.remember_context();
        c.use_model(gemma);
        assert_eq!(context(&c).0, "65536");
        assert_eq!(c.model_max_context(), 262_144);
    }

    #[test]
    fn a_context_chosen_in_the_chat() {
        let mut c = Config { model: "m/Gemma-4-31B-it-NVFP4-F8.basalt".into(), ..Default::default() };
        let set_limit = |c: &mut Config| {
            let o = c.options.iter_mut().find(|o| o.key == "context").unwrap();
            (o.limit, o.fixed_limit) = ("65536".into(), false);
        };
        let context = |c: &Config| c.option("context").map(|o| (o.value.clone(), o.limit.clone(), o.fixed_limit)).unwrap();
        set_limit(&mut c);
        c.choose_context(32_768);
        assert_eq!(context(&c), ("32768".into(), "65536".into(), false));
        c.choose_context(131_072);
        assert_eq!(context(&c), ("131072".into(), "131072".into(), true), "more than recommended: the slider reaches it");
        c.choose_context(1_048_576);
        assert_eq!(context(&c).0, "262144", "never more than the model admits");
    }
}
