//! What each model Basalt runs accepts, from its documentation (docs/models/index.md and docs/configuration, 0.10.0): the
//! engine refuses to start with a value of another model. A file is recognised by its name; nothing is limited for the
//! ones that are not here.

pub struct Family {
    /// Start of the file name, in lower case.
    prefix: &'static str,
    params: Params,
    /// Formats of `--kv`, the default one first.
    pub kv: &'static [&'static str],
    pub max_context: u64,
    /// Values of `--vision` besides "off". With "cpu", the number of a GPU is valid too.
    vision: &'static [&'static str],
    /// The only drafter of the pack, on by default; empty if it has two and `--drafter` chooses.
    pub drafter: &'static str,
    /// N-gram table: `--ple-io`.
    table: bool,
    /// Conversation partly in RAM: `--kv-resident`.
    streaming: bool,
    /// Learned placement of the experts: `--expert-profile-save`.
    profile: bool,
    /// The experts that do not fit in the GPU can stay in RAM or on the SSD.
    pub experts_outside: bool,
}

/// Thousands of millions of parameters, as the authors of each model give them, without n-gram tables or drafters. In a
/// mixture of experts only the active ones work on each token: they say how fast it is, and the total, how big.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub total: f64,
    pub active: f64,
}

impl Params {
    pub fn dense(&self) -> bool {
        self.active >= self.total
    }
}

const K256: u64 = 262_144;
const M1: u64 = 1_048_576;
const DYNAMIC: &[&str] = &["dynamic"];
const ANY_VISION: &[&str] = &["dynamic", "cpu"];

const fn family(
    prefix: &'static str,
    (total, active): (f64, f64),
    kv: &'static [&'static str],
    max_context: u64,
    vision: &'static [&'static str],
    drafter: &'static str,
) -> Family {
    Family { prefix, params: Params { total, active }, kv, max_context, vision, drafter, table: false, streaming: false, profile: false, experts_outside: true }
}

// (0.7.3 took "q4_0" too, another name of "nvfp4"; 0.8.0 refuses it)
const QWEN4_KV: &[&str] = &["fp16", "int8", "nvfp4", "k8v4", "k8v5"];
const FLASH_NEXT: Family = Family { streaming: true, profile: true, ..family("qwen3.8-fn", (125.0, 6.0), QWEN4_KV, K256, ANY_VISION, "MTP") };

/// The first one that matches counts.
const FAMILIES: &[Family] = &[
    family("mistral-5-nano", (95.0, 7.0), &["fp8", "int8"], M1, DYNAMIC, "MTP"),
    Family { table: true, streaming: true, profile: true, ..family("qwen4-35b", (35.0, 3.0), QWEN4_KV, M1, ANY_VISION, "") },
    FLASH_NEXT,
    Family { prefix: "qwen3.8-flash-next", ..FLASH_NEXT },
    Family { streaming: true, ..family("qwen3.8-27b", (27.0, 27.0), &["fp16", "int8", "nvfp4", "k8v5"], K256, ANY_VISION, "DFlash 2") },
    Family { experts_outside: false, ..family("qwen3.6-35b", (35.0, 3.0), &["fp16", "int8", "nvfp4", "k8v5"], K256, ANY_VISION, "MTP") },
    Family { table: true, ..family("deepseek-v4.1", (748.0, 16.0), &["fp8", "fp16"], M1, DYNAMIC, "DSpark") },
    Family { table: true, ..family("hy4-flash", (156.0, 12.0), &["fp16", "fp8"], M1, DYNAMIC, "DFly2") },
    // its middle layers run three times: 3.4 by size
    family("inkling-2-mini", (26.4, 5.4), &["fp16", "fp8", "int8", "nvfp4"], M1, DYNAMIC, "DSpark"),
    family("ernie-5.5", (280.0, 14.0), &["fp8", "fp16"], M1, &[], "DSpark"),
    family("gemma-4-12b", (12.0, 12.0), &["fp16", "fp8"], K256, &[], "Assistant"),
    family("gemma-4-31b", (30.7, 30.7), &["fp16", "fp8"], K256, DYNAMIC, "Assistant"),
    family("gemma-4-26b", (25.2, 3.8), &["fp16", "fp8"], K256, DYNAMIC, "Assistant"),
    // Basalt 0.10.0; no memory of its own measured here (a dense 30B does not fit the cards at hand)
    family("muse-glimmer", (30.0, 30.0), &["fp16", "int8", "fp8", "nvfp4"], M1, DYNAMIC, "DFlash 2"),
];

/// `file`: name of the model file, without its folder.
pub fn of(file: &str) -> Option<&'static Family> {
    let name = file.to_lowercase();
    FAMILIES.iter().find(|f| name.starts_with(f.prefix))
}

/// Parameters of a model: the known ones or those in its name ("X-30B-A4B", "X-12B").
pub fn params(file: &str) -> Option<Params> {
    if let Some(f) = of(file) {
        return Some(f.params);
    }
    let number = |s: &str| s.strip_suffix('B')?.parse::<f64>().ok().filter(|n| *n > 0.0);
    let mut parts = file.trim_end_matches(".basalt").split(['-', '_']).skip_while(|p| number(p).is_none());
    let total = number(parts.next()?)?;
    let active = parts.next().and_then(|p| number(p.strip_prefix('A')?)).unwrap_or(total);
    Some(Params { total, active })
}

impl Family {
    pub fn dense(&self) -> bool {
        self.params.dense()
    }

    pub fn single_slot(&self) -> bool {
        self.prefix == "ernie-5.5"
    }

    /// Which multi-card modes the model takes (Basalt's model table, unchanged from 0.9.0 to 0.10.0 but for the new
    /// models). A server pool runs independent copies.
    pub fn shared_gpu_mode(&self, mode: &str) -> bool {
        match mode {
            "peer" => !self.prefix.starts_with("gemma-") && self.prefix != "qwen3.6-35b" && !self.is_muse_glimmer(),
            "split" => self.prefix.starts_with("qwen3.8-") || matches!(self.prefix, "qwen4-35b" | "inkling-2-mini" | "muse-glimmer"),
            _ => false,
        }
    }

    /// Can this option take this value? An empty one is Basalt's default: always valid.
    pub fn accepts(&self, key: &str, value: &str) -> bool {
        let v = value.trim();
        if v.is_empty() {
            return true;
        }
        match key {
            "gpu_mode" if self.is_mistral_nano() => matches!(v, "peer" | "pool"),
            // a dense model has no experts to lend: Basalt refuses peer
            "gpu_mode" if self.is_muse_glimmer() => matches!(v, "split" | "pool"),
            "kv" => self.kv.contains(&v),
            "context" => v.parse::<u64>().map_or(true, |n| n <= self.max_context),
            "vision" => v == "off" || self.vision.contains(&v) || (self.vision.contains(&"cpu") && v.parse::<u32>().is_ok()),
            "drafter" => v == "off" || self.drafter.is_empty(),
            "ple_io" => self.table,
            "kv_resident" => self.streaming,
            "profile_save" => self.profile,
            _ => true,
        }
    }

    pub fn is_mistral_nano(&self) -> bool {
        self.prefix == "mistral-5-nano"
    }

    /// Its nvfp4 cache is a hybrid: 4 bits in the global layers, fp16 in the window rings.
    pub fn is_muse_glimmer(&self) -> bool {
        self.prefix == "muse-glimmer"
    }

    /// A good cache format to start with: 8 bits halves the conversation of fp16 at hardly any cost. Not always the default.
    pub fn usual_kv(&self) -> &'static str {
        self.kv.iter().copied().find(|f| matches!(*f, "int8" | "fp8")).unwrap_or(self.kv[0])
    }

    /// Options this model has nothing to choose in.
    pub fn ignores(&self, key: &str) -> bool {
        matches!(key, "ple_io" | "kv_resident" | "profile_save") && !self.accepts(key, "x")
    }

    pub fn same(&self, other: &Family) -> bool {
        self.prefix == other.prefix
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_recognised() {
        let qwen4 = of("Qwen4-35B-A3B-STQ-2.500bpw-8GB.basalt").unwrap();
        assert!(qwen4.same(of("Qwen4-35B-A3B-NVFP4.basalt").unwrap()));
        assert!(qwen4.accepts("kv", "nvfp4") && qwen4.accepts("drafter", "mtp") && qwen4.accepts("context", "1048576"));
        assert!(!qwen4.accepts("kv", "q4_0"), "refused since 0.8.0");
        let deepseek = of("DeepSeek-V4.1-Flash-1017-NVFP4.basalt").unwrap();
        assert!(!deepseek.accepts("kv", "int8") && !deepseek.accepts("drafter", "mtp") && deepseek.accepts("drafter", "off"));
        assert!(deepseek.accepts("ple_io", "ram") && deepseek.ignores("kv_resident") && !deepseek.ignores("ple_io"));
        // the 12B of Gemma reads text only; the others of its family, images too
        assert!(!of("Gemma-4-12B-it-F8.basalt").unwrap().accepts("vision", "dynamic"));
        assert!(of("Gemma-4-31B-it-NVFP4-F8.basalt").unwrap().accepts("vision", "dynamic"));
        assert!(!of("Gemma-4-31B-it-NVFP4-F8.basalt").unwrap().accepts("vision", "1"));
        assert!(of("Qwen3.8-FN-UD-IQ1_S.basalt").unwrap().accepts("vision", "1"));
        assert!(of("something-new.basalt").is_none());
        // Basalt 0.10.0: dense, one drafter, peer refused
        let muse = of("Muse-Glimmer-1.5-30B-NVFP4.basalt").unwrap();
        assert!(muse.is_muse_glimmer() && muse.dense() && muse.accepts("context", "1048576") && !muse.accepts("context", "2097152"));
        assert!(muse.accepts("kv", "fp8") && muse.accepts("kv", "nvfp4") && !muse.accepts("kv", "k8v4") && muse.usual_kv() == "int8");
        assert!(muse.accepts("drafter", "off") && !muse.accepts("drafter", "mtp") && muse.drafter == "DFlash 2");
        assert!(muse.accepts("vision", "dynamic") && !muse.accepts("vision", "cpu"));
        assert!(!muse.accepts("gpu_mode", "peer") && muse.accepts("gpu_mode", "split") && muse.accepts("gpu_mode", "pool"));
        assert!(!muse.shared_gpu_mode("peer") && muse.shared_gpu_mode("split"));
        assert!(muse.ignores("ple_io") && muse.ignores("kv_resident") && muse.ignores("profile_save"));
    }

    #[test]
    fn parameters() {
        let p = |total: f64, active: f64| Some(Params { total, active });
        assert_eq!(params("Gemma-4-26B-A4B-it-NVFP4-F8.basalt"), p(25.2, 3.8));
        assert!(params("Qwen3.8-27B-QUASAR-NVFP4.basalt").unwrap().dense());
        // not known: by its name
        assert_eq!(params("New-2-80B-A5B-NVFP4.basalt"), p(80.0, 5.0));
        assert_eq!(params("New-7B.basalt"), p(7.0, 7.0));
        assert_eq!(params("New-Flash-NVFP4.basalt"), None);
    }
}
