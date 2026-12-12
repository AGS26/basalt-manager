//! Instant recommendation for the Auto button, from the hardware. It is an estimate: the test (autotest.rs)
//! replaces it with measured values. It only proposes values that exist in the JSON options.

use crate::config::Config;
use std::collections::BTreeMap;
use std::process::Command;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hw {
    pub gpu_name: Option<String>,
    pub vram_mib: Option<u64>,
    /// Free when it was asked (Basalt may have been running).
    pub vram_free_mib: Option<u64>,
    /// NVIDIA cards in the computer.
    pub gpus: usize,
    pub ram_mib: Option<u64>,
}

/// VRAM of GPU 0 (nvidia-smi ships with the NVIDIA driver on Windows and Linux) and total RAM.
pub fn detect() -> Hw {
    let mut hw = Hw {
        ram_mib: crate::platform::ram_mib().map(|r| r.0),
        ..Default::default()
    };
    let mut cmd = Command::new("nvidia-smi");
    cmd.args([
        "--query-gpu=name,memory.total,memory.free",
        "--format=csv,noheader,nounits",
    ]);
    crate::platform::no_window(&mut cmd);
    if let Ok(out) = cmd.output() {
        let text = String::from_utf8_lossy(&out.stdout);
        hw.gpus = text.lines().filter(|l| l.contains(',')).count();
        if let Some(line) = text.lines().next() {
            let mut parts = line.rsplitn(3, ',');
            hw.vram_free_mib = parts.next().and_then(|v| v.trim().parse().ok());
            hw.vram_mib = parts.next().and_then(|v| v.trim().parse().ok());
            hw.gpu_name = parts.next().map(|n| n.trim().to_string());
        }
    }
    hw
}

/// Recommended value per option. General rules for models whose experts do not all fit on the GPU:
/// with little VRAM, save memory (KV nvfp4, MTP drafter) so more experts fit; with plenty, favour
/// precision (int8) and the default drafter. The context grows with VRAM and never exceeds the slider's limit.
pub fn estimate(cfg: &Config, hw: &Hw) -> BTreeMap<String, String> {
    let vram = hw.vram_mib.unwrap_or(0);
    let small = vram == 0 || vram <= 12 * 1024;
    let mut want: Vec<(&str, String)> = vec![
        ("kv", if small { "nvfp4" } else { "int8" }.into()),
        ("drafter", if small { "mtp" } else { "dflash2" }.into()),
        ("vision", "dynamic".into()),
    ];
    let ctx_target: u64 = match vram {
        0..=8_800 => 131_072,
        8_801..=17_000 => 262_144,
        17_001..=25_000 => 524_288,
        _ => 1_048_576,
    };
    want.push(("context", ctx_target.to_string()));

    let mut out = BTreeMap::new();
    for (key, value) in want {
        let Some(opt) = cfg.option(key) else { continue };
        if key == "context" {
            // the largest slider value that does not exceed the target (nor the limit)
            let stops = opt.slider_stops();
            let pick = stops
                .iter()
                .copied()
                .filter(|s| *s <= ctx_target)
                .max()
                .or_else(|| stops.first().copied());
            if let Some(v) = pick {
                out.insert(key.to_string(), v.to_string());
            }
        } else if opt.choices.iter().any(|c| c.value == value) {
            out.insert(key.to_string(), value);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        let mut c = Config::default();
        c.options
            .iter_mut()
            .find(|o| o.key == "context")
            .unwrap()
            .limit = "1048576".into();
        c
    }

    #[test]
    fn small_gpu() {
        let r = estimate(
            &cfg(),
            &Hw {
                vram_mib: Some(8151),
                ram_mib: Some(32_000),
                ..Default::default()
            },
        );
        assert_eq!(r["kv"], "nvfp4");
        assert_eq!(r["drafter"], "mtp");
        assert_eq!(r["context"], "131072");
        assert_eq!(r["vision"], "dynamic");
    }

    #[test]
    fn big_gpu_and_limit() {
        let mut c = cfg();
        let r = estimate(
            &c,
            &Hw {
                vram_mib: Some(32_607),
                ..Default::default()
            },
        );
        assert_eq!(r["kv"], "int8");
        assert_eq!(r["drafter"], "dflash2");
        assert_eq!(r["context"], "1048576");
        c.options
            .iter_mut()
            .find(|o| o.key == "context")
            .unwrap()
            .limit = "262144".into();
        assert_eq!(
            estimate(
                &c,
                &Hw {
                    vram_mib: Some(32_607),
                    ..Default::default()
                }
            )["context"],
            "262144"
        );
    }

    #[test]
    fn only_existing_choices() {
        let mut c = cfg();
        c.options
            .iter_mut()
            .find(|o| o.key == "kv")
            .unwrap()
            .choices
            .retain(|ch| ch.value != "nvfp4");
        let r = estimate(
            &c,
            &Hw {
                vram_mib: Some(8000),
                ..Default::default()
            },
        );
        assert!(!r.contains_key("kv"));
        // no GPU detected: a cautious estimate, without failing
        let r = estimate(&c, &Hw::default());
        assert_eq!(r["drafter"], "mtp");
    }
}
