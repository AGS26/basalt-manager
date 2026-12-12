//! Configuration (basalt-manager.json). Everything that depends on the Basalt version lives here as data:
//! flags, values, paths of the status data. A Basalt update is then fixed by editing the JSON.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const CONFIG_FILE: &str = "basalt-manager.json";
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
    /// Folders prepended to the PATH of the Basalt process (e.g. CUDA DLLs). For the child only.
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
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct AutotestCfg {
    pub vary: Vec<Vary>,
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
            tie_percent: 5.0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct AutoRec {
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
    pub tok_s: Option<f64>,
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
    /// "slider" = slider that snaps to the values of `choices` (numeric, log scale); empty = dropdown
    /// (or a text field if there are no `choices`).
    pub widget: String,
    /// Do not show the "?" button for this option.
    pub hide_help: bool,
    /// Sliders only: highest value offered (empty = the largest of `choices`). Changed in Settings → Advanced.
    pub limit: String,
    pub visible: bool,
}

impl LaunchOption {
    /// Numeric slider values that do not exceed the limit.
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
        all.into_iter().filter(|v| *v <= limit).collect()
    }

    /// Selectable limits: every value except the two smallest (with 32K…1M: 128K…1M).
    pub fn limit_choices(&self) -> Vec<u64> {
        let all: Vec<u64> = self
            .choices
            .iter()
            .filter_map(|c| c.value.trim().parse().ok())
            .collect();
        all.into_iter().skip(2).collect()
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
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            language: "auto".into(),
            backdrop: "acrylic".into(),
            tray_notice_shown: false,
            settings_open: true,
            show_status: false,
            close_action: "tray".into(),
            check_updates: true,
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
                    visible: true,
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
                    visible: true,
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
                    visible: true,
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
                    visible: true,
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
                    visible: true,
                },
            ],
            extra_args: vec![],
            status_fields: default_status_fields(),
            tested_version: "0.7.3".into(),
            ui: UiPrefs::default(),
            autotest: AutotestCfg::default(),
            auto: None,
        }
    }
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
    pub fn option(&self, key: &str) -> Option<&LaunchOption> {
        self.options.iter().find(|o| o.key == key)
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
        let ok = |a: &str| match supported {
            Some(set) => !a.starts_with("--") || set.contains(flag_name(a)),
            None => true,
        };
        let mut skipped = vec![];
        for opt in &self.options {
            let value = opt.value.trim();
            if value.is_empty() {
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
        let unknown_extra = self.extra_args.iter().filter(|a| !ok(a)).cloned().collect();
        args.extend(self.extra_args.iter().cloned());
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

/// "--max-context=4" -> "--max-context"
pub fn flag_name(arg: &str) -> &str {
    arg.split('=').next().unwrap_or(arg)
}

/// Where the JSON lives: next to the executable (portable mode: the JSON or the marker is there) or in the user's config folder.
pub fn config_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join(CONFIG_FILE);
            if p.is_file() || dir.join(PORTABLE_MARKER).is_file() {
                return p;
            }
        }
    }
    dirs::config_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("basalt-manager")
        .join(CONFIG_FILE)
}

pub fn load(path: &Path) -> Result<Config, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(text.trim_start_matches('\u{feff}'))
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
        let c: Config = serde_json::from_str(include_str!("../basalt-manager.example.json")).unwrap();
        assert_eq!(c.port(), 8080);
        assert_eq!(c.option("context").unwrap().slider_stops().last(), Some(&262144));
        assert_eq!(c.ui.close_action, "tray");
        let (args, skipped, _) = c.build_args(None);
        assert!(skipped.is_empty());
        assert!(args.windows(2).any(|w| w == ["--kv", "int8"]));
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
}
