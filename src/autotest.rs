//! Performance test: starts Basalt with each combination of `autotest.vary` (drafter × KV cache by default) and the rest
//! of the current settings, measures the generation speed with fixed prompts and stops it cleanly. The best combination
//! becomes Auto's recommendation. It only uses what the app already uses (start/stop) and the standard chat API.

use crate::api;
use crate::config::{AutoRec, Config, TestRow};
use crate::i18n::{t, Lang};
use crate::launcher;
use crate::platform;
use crate::probe::ProbeResult;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const WARMUP: (&str, u32) = ("Reply with the word ready.", 8);
const PROMPTS: [(&str, u32); 2] = [
    ("Write a Python function that reads a CSV file and returns the sum of a numeric column chosen by name. \
      Include error handling, type hints and a docstring, and a short usage example.", 400),
    ("Explain in about 250 words how a mixture-of-experts language model decides which experts to use for each token, \
      and why that makes it faster than a dense model of the same size.", 350),
];

/// Combinations to try: the product of `vary`, limited to options and values that exist in the configuration.
pub fn combos(cfg: &Config) -> Vec<BTreeMap<String, String>> {
    let mut out: Vec<BTreeMap<String, String>> = vec![BTreeMap::new()];
    for v in &cfg.autotest.vary {
        let Some(opt) = cfg.option(&v.key) else {
            continue;
        };
        let vals: Vec<&String> = v
            .values
            .iter()
            .filter(|x| opt.choices.iter().any(|c| &c.value == *x))
            .collect();
        if vals.is_empty() {
            continue;
        }
        out = out
            .into_iter()
            .flat_map(|base| {
                vals.iter().map(move |val| {
                    let mut m = base.clone();
                    m.insert(v.key.clone(), (*val).clone());
                    m
                })
            })
            .collect();
    }
    out.retain(|m| !m.is_empty());
    out
}

/// Picks the best row: the fastest, but if a more preferred one (earlier in `vary`) is within
/// `tie_percent`, the preferred one wins.
pub fn pick_best(cfg: &Config, rows: &[TestRow]) -> Option<usize> {
    let best = rows
        .iter()
        .filter_map(|r| r.tok_s)
        .fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.max(x))))?;
    let floor = best * (1.0 - cfg.autotest.tie_percent / 100.0);
    let rank = |r: &TestRow| -> usize {
        cfg.autotest
            .vary
            .iter()
            .map(|v| {
                r.values
                    .get(&v.key)
                    .and_then(|x| v.values.iter().position(|y| y == x))
                    .unwrap_or(9)
            })
            .sum()
    };
    rows.iter()
        .enumerate()
        .filter(|(_, r)| r.tok_s.map_or(false, |x| x >= floor))
        .min_by(|(_, a), (_, b)| {
            rank(a).cmp(&rank(b)).then(
                b.tok_s
                    .partial_cmp(&a.tok_s)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
        })
        .map(|(i, _)| i)
}

pub fn run(
    cfg: &Config,
    probe: &ProbeResult,
    lang: Lang,
    base_rec: &BTreeMap<String, String>,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32, String),
) -> Result<AutoRec, String> {
    let mut combos = combos(cfg);
    if combos.is_empty() {
        return Err(t(lang, "test_nothing").into());
    }
    // The first combination is measured with the OS file cache still cold (experts that do not fit in RAM are
    // read from the SSD) and comes out penalized: it is repeated at the end and its best measurement is kept.
    let first_again = combos.len() > 1;
    if first_again {
        combos.push(combos[0].clone());
    }
    let n = combos.len() as f32;
    let mut rows = vec![];
    for (i, combo) in combos.iter().enumerate() {
        let base = i as f32 / n;
        let label = combo.values().cloned().collect::<Vec<_>>().join(" · ");
        let step = |f: f32, what: &str| {
            progress(
                base + f / n,
                format!("{}/{} {label}  {what}", i + 1, combos.len()),
            )
        };
        let mut c = cfg.clone();
        for (k, v) in combo {
            if let Some(o) = c.options.iter_mut().find(|o| &o.key == k) {
                o.value = v.clone();
            }
        }
        let mut row = TestRow {
            values: combo.clone(),
            ..Default::default()
        };
        step(0.0, t(lang, "starting"));
        match launcher::start(&c, probe, lang) {
            Err(e) => row.error = e,
            Ok(started) => {
                let mut child = started.child;
                let pid = child.id();
                let outcome = measure(&c, &mut child, &started.log, lang, cancel, &|f, w| {
                    step(f, w)
                });
                step(0.93, t(lang, "stopping_btn"));
                launcher::stop(&c, Some(pid), lang, &|_| {});
                let _ = child.wait();
                match outcome {
                    Ok(tps) => row.tok_s = Some(tps),
                    Err(e) => row.error = e,
                }
            }
        }
        rows.push(row);
        if cancel.load(Ordering::SeqCst) {
            return Err(t(lang, "test_cancelled").into());
        }
    }
    progress(1.0, String::new());
    if first_again {
        if let Some(repeat) = rows.pop() {
            let first = &mut rows[0];
            first.tok_s = match (first.tok_s, repeat.tok_s) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
            if first.tok_s.is_some() {
                first.error.clear();
            }
        }
    }
    let best = pick_best(cfg, &rows).ok_or_else(|| {
        format!(
            "{}: {}",
            t(lang, "test_all_failed"),
            rows.iter()
                .map(|r| r.error.clone())
                .filter(|e| !e.is_empty())
                .next()
                .unwrap_or_default()
        )
    })?;
    let mut values = base_rec.clone();
    values.extend(rows[best].values.clone());
    Ok(AutoRec {
        source: "test".into(),
        at: platform::local_timestamp().1,
        values,
        results: rows,
    })
}

/// Waits for the load and measures. Returns the mean tok/s of the fixed prompts.
fn measure(
    cfg: &Config,
    child: &mut std::process::Child,
    log: &std::path::Path,
    lang: Lang,
    cancel: &AtomicBool,
    step: &dyn Fn(f32, &str),
) -> Result<f64, String> {
    let t0 = Instant::now();
    let model = loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(t(lang, "test_cancelled").into());
        }
        if let Ok(Some(_)) = child.try_wait() {
            return Err(format!(
                "{}: {}",
                t(lang, "exited"),
                launcher::last_line(log).unwrap_or_default()
            ));
        }
        if t0.elapsed() > Duration::from_secs(600) {
            return Err("timeout".into());
        }
        let h = api::health(cfg);
        if h.reachable && h.loaded == Some(true) {
            break h.model.unwrap_or_default();
        }
        step(
            0.6 * h.percent.unwrap_or(0.0).clamp(0.0, 100.0) as f32 / 100.0,
            t(lang, "starting"),
        );
        std::thread::sleep(Duration::from_millis(700));
    };
    step(0.62, t(lang, "test_measuring"));
    api::chat_speed(cfg, &model, WARMUP.0, WARMUP.1)?;
    let mut speeds = vec![];
    for (k, (prompt, max)) in PROMPTS.iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            return Err(t(lang, "test_cancelled").into());
        }
        step(
            0.65 + 0.27 * k as f32 / PROMPTS.len() as f32,
            t(lang, "test_measuring"),
        );
        speeds.push(api::chat_speed(cfg, &model, prompt, *max)?);
    }
    Ok(speeds.iter().sum::<f64>() / speeds.len() as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(d: &str, kv: &str, tps: Option<f64>) -> TestRow {
        let mut values = BTreeMap::new();
        values.insert("drafter".to_string(), d.to_string());
        values.insert("kv".to_string(), kv.to_string());
        TestRow {
            values,
            tok_s: tps,
            error: String::new(),
        }
    }

    #[test]
    fn four_combos() {
        let c = combos(&Config::default());
        assert_eq!(c.len(), 4);
        assert!(c
            .iter()
            .all(|m| m.contains_key("drafter") && m.contains_key("kv")));
    }

    #[test]
    fn fastest_wins() {
        let cfg = Config::default();
        let rows = vec![
            row("dflash2", "int8", Some(80.0)),
            row("mtp", "nvfp4", Some(126.0)),
            row("mtp", "int8", None),
        ];
        assert_eq!(pick_best(&cfg, &rows), Some(1));
    }

    #[test]
    fn tie_prefers_earlier_values() {
        let cfg = Config::default(); // 5 % tie, int8 before nvfp4
        let rows = vec![
            row("mtp", "nvfp4", Some(100.0)),
            row("mtp", "int8", Some(98.5)),
        ];
        assert_eq!(pick_best(&cfg, &rows), Some(1));
        let rows = vec![
            row("mtp", "nvfp4", Some(100.0)),
            row("mtp", "int8", Some(90.0)),
        ];
        assert_eq!(pick_best(&cfg, &rows), Some(0));
        assert_eq!(pick_best(&cfg, &[row("mtp", "int8", None)]), None);
    }
}
