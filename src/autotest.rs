//! Performance test: starts Basalt with each combination of `autotest.vary` (drafter × KV cache by default) and the rest
//! of the current settings, measures the generation speed with fixed prompts and stops it cleanly. The best combination
//! becomes Auto's recommendation. It only uses what the app already uses (start/stop) and the standard chat API.

use crate::api;
use crate::config::{AutoRec, Config, LaunchOption, TestRow, Vary};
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

/// Values to try of an option, in order of preference: those the model accepts. If it has none of those formats of the KV
/// cache, its own ones, the default first.
fn candidates(cfg: &Config, v: &Vary, opt: &LaunchOption) -> Vec<String> {
    let offered = |x: &&String| opt.choices.iter().any(|c| c.value == **x) && cfg.accepts(&v.key, x);
    let mut vals: Vec<String> = v.values.iter().filter(offered).cloned().collect();
    if vals.is_empty() && v.key == "kv" {
        let own: Vec<String> = cfg.family().map(|f| f.kv.iter().map(|x| x.to_string()).collect()).unwrap_or_default();
        vals = own.iter().filter(offered).cloned().collect();
    }
    vals
}

/// Combinations to try: the product of `vary`, limited to options and values that exist in the configuration.
pub fn combos(cfg: &Config) -> Vec<BTreeMap<String, String>> {
    let mut out: Vec<BTreeMap<String, String>> = vec![BTreeMap::new()];
    for v in &cfg.autotest.vary {
        let Some(opt) = cfg.option(&v.key) else {
            continue;
        };
        let vals = candidates(cfg, v, opt);
        if vals.is_empty() {
            continue;
        }
        out = out
            .into_iter()
            .flat_map(|base| {
                vals.iter().map(move |val| {
                    let mut m = base.clone();
                    m.insert(v.key.clone(), val.clone());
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
                let order = cfg.option(&v.key).map(|o| candidates(cfg, v, o)).unwrap_or_default();
                r.values.get(&v.key).and_then(|x| order.iter().position(|y| y == x)).unwrap_or(9)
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

/// `memory`: memory options calculated for this machine (recommend::memory_options). The test runs with them, so that a
/// leftover setting does not spoil the measurements.
pub fn run(
    cfg: &Config,
    probe: &ProbeResult,
    lang: Lang,
    base_rec: &BTreeMap<String, String>,
    memory: &BTreeMap<String, String>,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32, String),
) -> Result<AutoRec, String> {
    let mut tuned = cfg.clone();
    set_values(&mut tuned, memory);
    let cfg = &tuned;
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
    let later = second_phase(cfg, memory);
    let n = (combos.len() + later.len()) as f32;
    let mut done = 0;
    // starts Basalt with some values changed, measures it and stops it
    let mut attempt = |changes: &BTreeMap<String, String>| -> Result<TestRow, String> {
        let (i, total) = (done, n as usize);
        done += 1;
        let label = changes.values().filter(|v| !v.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
        let step = |f: f32, what: &str| progress((i as f32 + f) / n, format!("{}/{total} {label}  {what}", i + 1));
        let mut c = cfg.clone();
        set_values(&mut c, changes);
        let mut row = TestRow { values: changes.clone(), ..Default::default() };
        step(0.0, t(lang, "starting"));
        match launcher::start(&c, probe, lang) {
            Err(e) => row.error = e,
            Ok(started) => {
                let mut child = started.child;
                let outcome = measure(&c, &mut child, &started.log, lang, cancel, &|f, w| step(f, w));
                step(0.93, t(lang, "stopping_btn"));
                let report = launcher::stop_benchmark(&c, &mut child);
                if report.foreign {
                    return Err(t(lang, "test_unverified").into());
                }
                if report.still_listening {
                    return Err(launcher::stop_summary(&report, lang).1);
                }
                if !matches!(child.try_wait(), Ok(Some(_))) {
                    return Err(t(lang, "stop_failed").into());
                }
                match outcome {
                    Ok((load_s, speeds)) => {
                        row.tok_s = Some(speeds.iter().sum::<f64>() / speeds.len() as f64);
                        row.speeds = speeds;
                        row.load_s = Some(load_s);
                    }
                    Err(e) => row.error = e,
                }
            }
        }
        if cancel.load(Ordering::SeqCst) {
            return Err(t(lang, "test_cancelled").into());
        }
        Ok(row)
    };
    let mut rows = vec![];
    for combo in &combos {
        rows.push(attempt(combo)?);
    }
    if first_again {
        if let Some(repeat) = rows.pop() {
            if repeat.tok_s > rows[0].tok_s {
                rows[0] = repeat;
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
                .map(|e| if api::is_low_ram(&e) { t(lang, "results_low_ram").to_string() } else { e })
                .unwrap_or_default()
        )
    })?;
    // second phase: one change at a time on the winner
    let mut winner = rows[best].values.clone();
    let mut speed = rows[best].tok_s.unwrap_or(0.0);
    for (key, value) in later {
        let mut changed = winner.clone();
        changed.insert(key.clone(), value);
        let row = attempt(&changed)?;
        if clearly_faster(row.tok_s, speed, cfg.autotest.tie_percent) {
            winner = changed;
            speed = row.tok_s.unwrap_or(speed);
        } else {
            // remembered as measured, so that the recommendation says which value won
            winner.entry(key.clone()).or_insert_with(|| in_use(cfg, &key));
        }
        rows.push(row);
    }
    progress(1.0, String::new());
    let mut values = base_rec.clone();
    values.extend(winner);
    Ok(AutoRec {
        source: "test".into(),
        at: platform::local_timestamp().1,
        values,
        results: rows,
    })
}

fn set_values(cfg: &mut Config, values: &BTreeMap<String, String>) {
    for o in cfg.options.iter_mut() {
        if let Some(v) = values.get(&o.key) {
            o.value = v.clone();
        }
    }
}

/// Value to store for an option: empty stays empty (Basalt's default), never the "auto" the UI shows for it.
fn in_use(cfg: &Config, key: &str) -> String {
    cfg.option(key).map(|o| o.value.trim().to_string()).unwrap_or_default()
}

fn current_value(o: &crate::config::LaunchOption) -> String {
    if o.value.trim().is_empty() { o.default_hint.clone() } else { o.value.clone() }
}

/// Changes to try on the winner (`autotest.then`): the values that are not already in use. One that would leave this
/// machine short of memory is not worth its minute: the n-gram table goes to RAM only if the calculation says it fits,
/// and then it is compared with leaving it on the SSD.
fn second_phase(cfg: &Config, memory: &BTreeMap<String, String>) -> Vec<(String, String)> {
    cfg.autotest
        .then
        .iter()
        .filter(|v| v.values.iter().all(|x| cfg.accepts(&v.key, x)))
        .filter(|v| v.key != "ple_io" || memory.get("ple_io").is_some_and(|x| x == "ram"))
        .filter_map(|v| cfg.option(&v.key).map(|o| (v, o)))
        .flat_map(|(v, o)| {
            let other = |x: &&String| **x != o.value && **x != current_value(o);
            v.values.iter().filter(other).map(|x| (v.key.clone(), x.clone())).collect::<Vec<_>>()
        })
        .collect()
}

fn clearly_faster(new: Option<f64>, old: f64, tie_percent: f64) -> bool {
    new.is_some_and(|x| x > old * (1.0 + tie_percent / 100.0))
}

/// Waits for the load and measures. Returns the seconds it took to load and the tok/s of each fixed prompt.
fn measure(
    cfg: &Config,
    child: &mut std::process::Child,
    log: &std::path::Path,
    lang: Lang,
    cancel: &AtomicBool,
    step: &dyn Fn(f32, &str),
) -> Result<(f64, Vec<f64>), String> {
    let t0 = Instant::now();
    let model = loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(t(lang, "test_cancelled").into());
        }
        if let Ok(Some(_)) = child.try_wait() {
            return Err(launcher::why_it_ended(launcher::last_error(log).as_deref(), lang));
        }
        if t0.elapsed() > Duration::from_secs(600) {
            return Err(crate::i18n::reason(lang, "timeout"));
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
    let load_s = t0.elapsed().as_secs_f64();
    let speeds = measure_speeds(cfg, child.id(), &model, lang, cancel, step)?;
    Ok((load_s, speeds))
}

fn measure_speeds(
    cfg: &Config,
    pid: u32,
    model: &str,
    lang: Lang,
    cancel: &AtomicBool,
    step: &dyn Fn(f32, &str),
) -> Result<Vec<f64>, String> {
    let unverified = || t(lang, "test_unverified").to_string();
    let listener = launcher::benchmark_listener(cfg, pid).ok_or_else(unverified)?;
    let key = cfg.api_key();
    let cancelled = || cancel.load(Ordering::SeqCst);
    let measure = |prompt: &str, max| {
        let result = api::chat_speed(&listener, key.as_deref(), model, prompt, max, &cancelled);
        if cancelled() {
            return Err(t(lang, "test_cancelled").to_string());
        }
        if !listener.current() {
            return Err(unverified());
        }
        result.map_err(|error| match error {
            api::SpeedError::Unverified => unverified(),
            api::SpeedError::LowRam => t(lang, "results_low_ram").into(),
            api::SpeedError::Http(401 | 403) => t(lang, "chat_key").into(),
            api::SpeedError::Http(code) => crate::i18n::reason(lang, &format!("HTTP {code}")),
            api::SpeedError::Timeout => crate::i18n::reason(lang, "timeout"),
            api::SpeedError::NoReply => crate::i18n::reason(lang, "response without tokens"),
        })
    };
    step(0.62, t(lang, "test_measuring"));
    measure(WARMUP.0, WARMUP.1)?;
    let mut speeds = vec![];
    for (k, (prompt, max)) in PROMPTS.iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            return Err(t(lang, "test_cancelled").into());
        }
        step(
            0.65 + 0.27 * k as f32 / PROMPTS.len() as f32,
            t(lang, "test_measuring"),
        );
        speeds.push(measure(prompt, *max)?);
    }
    Ok(speeds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_requests_stay_with_the_started_process() {
        #[cfg(target_os = "linux")]
        if crate::platform::run_socket_test_in_child() { return; }
        use std::cell::RefCell;
        use std::io::{BufRead, BufReader, Read, Write};
        use std::net::{TcpListener, TcpStream};

        let me = std::process::id();
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Case { WrongChild, Conflict(usize), LateConflict, Cancel, CancelRead, Redirect, BadKey, LowRam, Fallback, Normal }
        use Case::*;
        for (case, expected) in [
            (CancelRead, 1), (WrongChild, 0), (Conflict(0), 0), (Conflict(1), 1), (Conflict(2), 2),
            (LateConflict, 3), (Cancel, 1), (Redirect, 1),
            (BadKey, 1), (LowRam, 1), (Fallback, 3), (Normal, 3),
        ] {
            let pid = if case == WrongChild { me + 1 } else { me };
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let mut cfg = Config::default();
            cfg.executable = platform::exe_path(me).unwrap().display().to_string();
            cfg.options.iter_mut().find(|o| o.key == "port").unwrap().value = addr.port().to_string();
            if case != Fallback {
                cfg.extra_args.extend(["--api-key".into(), "dummy".into()]);
            }
            let cancel = std::sync::Arc::new(AtomicBool::new(false));
            let signal = cancel.clone();
            let server = std::thread::spawn(move || {
                let mut requests = Vec::new();
                let mut _late = None;
                loop {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut reader = BufReader::new(&stream);
                    let mut headers = String::new();
                    while reader.read_line(&mut headers).unwrap() > 0 && !headers.ends_with("\r\n\r\n") {}
                    if headers.is_empty() {
                        return requests;
                    }
                    let headers = headers.to_ascii_lowercase();
                    let len = headers.lines().find_map(|s| s.strip_prefix("content-length: ")).unwrap_or("0");
                    let mut bytes = vec![0; len.parse().unwrap()];
                    reader.read_exact(&mut bytes).unwrap();
                    if case == LateConflict && requests.len() == 2 {
                        _late = Some(TcpListener::bind(("127.0.0.2", addr.port())).unwrap());
                    }
                    if case == CancelRead {
                        signal.store(true, Ordering::SeqCst);
                        stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                        assert_eq!(stream.read(&mut [0]).unwrap(), 0, "client kept waiting after cancellation");
                        requests.push(headers);
                        continue;
                    }
                    let status = match case {
                        Redirect => "307 Temporary Redirect\r\nLocation: /other",
                        BadKey => "401 Unauthorized",
                        LowRam => "503 Service Unavailable",
                        _ => "200 OK",
                    };
                    let body = match case {
                        BadKey => String::new(),
                        LowRam => r#"{"error":{"message":"RAM low"}}"#.to_string(),
                        Fallback => r#"{"usage":{"completion_tokens":12}}"#.to_string(),
                        _ => format!(r#"{{"timings":{{"predicted_per_second":{}}}}}"#, requests.len() + 1),
                    };
                    requests.push(headers);
                    write!(stream, "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
                }
            });
            let conflict = RefCell::new(None);
            let index = std::cell::Cell::new(0);
            let result = measure_speeds(&cfg, pid, "test", Lang::Es, &cancel, &|_, _| {
                if case == Conflict(index.get()) {
                    conflict.replace(Some(TcpListener::bind(("127.0.0.2", addr.port())).unwrap()));
                }
                if case == Cancel && index.get() == 1 {
                    cancel.store(true, Ordering::SeqCst);
                }
                index.set(index.get() + 1);
            });
            let _ = TcpStream::connect(addr);
            let requests = server.join().unwrap();
            assert_eq!(requests.len(), expected, "{case:?}");
            for headers in requests {
                assert!(headers.starts_with("post /v1/chat/completions "));
                assert_eq!(headers.contains("authorization: bearer dummy\r\n"), case != Fallback);
                assert!(headers.contains("connection: close\r\n"));
            }
            match case {
                Normal => assert_eq!(result.unwrap(), [2.0, 3.0]),
                Cancel | CancelRead => assert_eq!(result.unwrap_err(), t(Lang::Es, "test_cancelled")),
                LowRam => assert_eq!(result.unwrap_err(), t(Lang::Es, "results_low_ram")),
                BadKey => assert_eq!(result.unwrap_err(), t(Lang::Es, "chat_key")),
                Fallback => assert!(result.unwrap().iter().all(|v| v.is_finite() && *v > 0.0)),
                Redirect => assert!(result.is_err()),
                _ => assert_eq!(result.unwrap_err(), t(Lang::Es, "test_unverified")),
            }
        }
    }

    fn row(d: &str, kv: &str, tps: Option<f64>) -> TestRow {
        let mut values = BTreeMap::new();
        values.insert("drafter".to_string(), d.to_string());
        values.insert("kv".to_string(), kv.to_string());
        TestRow {
            values,
            tok_s: tps,
            ..Default::default()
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

    /// With a model that has other formats, those are compared, and a tie goes to the more precise one.
    #[test]
    fn combinations_of_another_model() {
        let mut cfg = Config::default();
        cfg.use_model("Gemma-4-26B-A4B-it-NVFP4-F8.basalt");
        let kv: Vec<String> = combos(&cfg).iter().map(|m| m["kv"].clone()).collect();
        assert_eq!(kv, ["fp16", "fp8"]);
        assert!(combos(&cfg).iter().all(|m| !m.contains_key("drafter")));
        let rows = vec![row("", "fp16", Some(98.0)), row("", "fp8", Some(100.0))];
        assert_eq!(pick_best(&cfg, &rows), Some(0));
    }

    #[test]
    fn second_phase_only_where_it_makes_sense() {
        let memory = |ple: &str| BTreeMap::from([("ple_io".to_string(), ple.to_string())]);
        let mut cfg = Config::default();
        assert!(second_phase(&cfg, &memory("direct")).is_empty()); // it would not fit in RAM
        set_values(&mut cfg, &memory("ram"));
        assert_eq!(second_phase(&cfg, &memory("ram")), vec![("ple_io".to_string(), "direct".to_string())]);
        assert_eq!(in_use(&cfg, "vram_reserve"), ""); // shown as "auto", but that is not a value for Basalt
        assert_eq!(in_use(&cfg, "ple_io"), "ram");
        assert!(clearly_faster(Some(106.0), 100.0, 5.0));
        assert!(!clearly_faster(Some(104.0), 100.0, 5.0) && !clearly_faster(None, 0.0, 5.0));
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
