use super::*;
use crate::controller::{Snapshot, Worker};
use crate::i18n::Lang;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{atomic::{AtomicBool, Ordering}, Mutex};
use std::time::Duration;

#[test]
fn successful_chat_overrides_only_its_own_models_warning() {
    let mut monitor = Monitor::default();
    monitor.server.generation = 2;
    for warning in [KeyWarning::Missing, KeyWarning::Rejected] {
        monitor.server.key_warning = warning;
        let (tx, rx) = mpsc::channel();
        monitor.pending = Some(rx);
        monitor.chat_succeeded(1);
        assert_eq!(monitor.server.key_warning, warning);
        assert!(monitor.pending.is_some());
        monitor.chat_succeeded(2);
        assert_eq!(monitor.server.key_warning, KeyWarning::None);
        assert!(tx.send(Err(api::MetadataError::Http(401))).is_err());
    }
}

#[derive(Debug)]
struct Request {
    path: String,
    authorization: Option<String>,
    bytes: usize,
}

// Keep the listener alive across polls, including while the models reply is in flight.
fn fixture(
    mut reply: impl FnMut(&Request) -> (u16, &'static str) + Send + 'static,
    run: impl FnOnce(&mut Worker),
) -> Vec<Request> {
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    socket.set_nonblocking(true).unwrap();
    let mut cfg = Config::default();
    cfg.set("port", socket.local_addr().unwrap().port().to_string());
    cfg.executable = crate::platform::exe_path(std::process::id()).unwrap().display().to_string();
    cfg.basalt_dir.clear();
    cfg.ui.show_status = false;
    let mut worker = Worker::new(Default::default(), Arc::new(Mutex::new(cfg)), Lang::En, Arc::new(|| {}), Default::default());
    let done = Arc::new(AtomicBool::new(false));
    let end = done.clone();
    let thread = std::thread::spawn(move || {
        let start = Instant::now();
        let mut requests = Vec::new();
        while !end.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(30) {
            let (mut stream, _) = match socket.accept() {
                Ok(pair) => pair,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
                Err(e) => panic!("{e}"),
            };
            stream.set_nonblocking(false).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let mut lines = BufReader::new(&stream).lines();
            let Some(Ok(first)) = lines.next() else { continue };
            let mut req = Request {
                path: first.split_whitespace().nth(1).unwrap().to_string(),
                authorization: None,
                bytes: 0,
            };
            assert!(first.starts_with("GET "));
            for line in lines {
                let line = line.unwrap();
                if line.is_empty() { break; }
                let (name, value) = line.split_once(':').unwrap();
                if name.eq_ignore_ascii_case("authorization") {
                    assert!(req.authorization.replace(value.trim().to_owned()).is_none());
                }
                if name.eq_ignore_ascii_case("content-length") {
                    req.bytes = value.trim().parse().unwrap();
                }
            }
            let (code, body) = reply(&req);
            requests.push(req);
            if code == 0 { continue; }
            let location = if code == 302 { "Location: /wrong\r\n" } else { "" };
            write!(stream, "HTTP/1.1 {code} Test\r\n{location}Connection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        }
        requests
    });
    run(&mut worker);
    done.store(true, Ordering::Release);
    thread.join().unwrap()
}

fn stable(w: &mut Worker) -> Snapshot {
    let start = Instant::now();
    loop {
        w.poll();
        if w.monitor.pending.is_none() {
            return w.shared.lock().unwrap().clone();
        }
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn s1_controller_separates_reachability_identity_and_access() {
    #[cfg(target_os = "linux")]
    if crate::platform::run_socket_test_in_child() { return; }
    for (shape, body, phase) in [
        ("loaded", r#"{"loaded":true,"model":"qwen4"}"#, Phase::Running),
        ("idle", r#"{"loaded":false}"#, Phase::Idle),
        ("unknown", "{}", Phase::Running),
    ] {
        for same in [true, false] {
            for keyed in [true, false] {
                let requests = fixture(move |req| {
                    if shape == "unknown" { (401, "") }
                    else if req.path == "/health" { (200, body) }
                    else { (200, "{}") }
                }, |w| {
                    {
                        let mut cfg = w.cfg.lock().unwrap();
                        cfg.ui.show_status = true;
                        if !same { cfg.executable = "missing-test-engine".into(); }
                        if keyed { cfg.extra_args.push("--api-key=dummy".into()); }
                    }
                    let s = stable(w);
                    assert!(s.health.reachable);
                    assert_eq!(s.phase, phase);
                    assert_eq!(s.server.identity, if same { Identity::Verified } else { Identity::Unverified });
                    assert_eq!(s.server.model_unknown, same && shape == "unknown");
                    assert_eq!(w.monitor.ready(), same && shape != "unknown");
                    assert_eq!(s.status.is_some(), same && shape == "loaded");
                    if !same {
                        use crate::chat::{ask, Ask, Problem, Said};
                        let cfg = w.cfg();
                        assert!(api::status(&cfg).is_none());
                        assert!(api::abilities(&cfg, "qwen4").is_none());
                        assert!(api::count_tokens(&cfg, "qwen4", &[(true, "private")]).is_none());
                        let question = Ask {
                            model: "qwen4", instructions: "", effort: None, folder: None,
                            messages: vec![Said { mine: true, text: "private".into(), files: vec![], trace: vec![] }],
                        };
                        let request = ask(&cfg, question, || {});
                        let start = Instant::now();
                        while request.look().end.is_none() {
                            assert!(start.elapsed() < Duration::from_secs(8));
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        assert_eq!(request.look().end, Some(Err(Problem::Unverified)));
                    }
                });
                assert!(requests.iter().all(|r| r.bytes == 0 && matches!(r.path.as_str(), "/health" | "/v1/models" | "/v1/status")));
                let models = requests.iter().filter(|r| r.path == "/v1/models").count();
                assert_eq!(models, usize::from(same || shape == "unknown"));
                let status = requests.iter().filter(|r| r.path == "/v1/status").count();
                assert_eq!(status > 0, same && shape == "loaded");
                for r in &requests {
                    let authenticated = same && keyed && shape != "unknown" && r.path != "/health";
                    assert_eq!(r.authorization.as_deref(), authenticated.then_some("Bearer dummy"));
                }
            }
        }
    }
}

#[test]
fn discovery_never_follows_redirects_or_loses_an_http_answer() {
    #[cfg(target_os = "linux")]
    if crate::platform::run_socket_test_in_child() { return; }
    let requests = fixture(|r| if r.path == "/health" { (302, "") } else { (0, "") }, |w| {
        let s = stable(w);
        assert!(s.health.reachable && s.server.model_unknown);
        assert!(!w.monitor.ready());
    });
    assert_eq!(requests.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(), ["/health", "/v1/models"]);
}

#[test]
fn launch_waits_only_for_a_possible_child_and_foreign_loading_cannot_hide_exit() {
    #[cfg(target_os = "linux")]
    if crate::platform::run_socket_test_in_child() { return; }
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = socket.local_addr().unwrap().port();
    let mut cfg = Config::default();
    cfg.set("port", port.to_string());
    cfg.executable = crate::platform::exe_path(std::process::id()).unwrap().display().to_string();
    let h = Health { reachable: true, loading: Some(true), ..Default::default() };
    let child = Some(std::process::id());
    let mut m = Monitor::default();
    // Simulate an incomplete Python process snapshot, then a complete one.
    let (phase, s) = m.observe(&cfg, &h, None, Phase::Starting, child, false, true);
    assert_eq!((phase, s.identity, m.ready()), (Phase::Starting, Identity::Pending, false));
    m.uncertain_since = Some(Instant::now() - Duration::from_secs(16));
    for _ in 0..2 {
        let (p, s) = m.observe(&cfg, &h, None, phase, child, false, true);
        assert_eq!((p, s.identity, m.ready()), (Phase::Starting, Identity::Unverified, false));
    }
    let pin = crate::launcher::pin_listener(&cfg).unwrap();
    let (_, verified) = m.observe(&cfg, &h, Some(pin), phase, child, false, true);
    assert_eq!(verified.identity, Identity::Verified);
    let _other = TcpListener::bind(("127.0.0.2", port)).unwrap();
    assert!(crate::launcher::pin_listener(&cfg).is_none());
    let (_, foreign) = m.observe(&cfg, &h, None, phase, Some(u32::MAX), false, true);
    assert_eq!(foreign.identity, Identity::Unverified);
    assert!(!m.ready());
    let (phase, _) = m.observe(&cfg, &h, None, phase, None, true, true);
    assert_eq!(phase, Phase::Error);
    assert_eq!(m.observe(&cfg, &h, None, phase, None, false, false).0, Phase::Error);
}

#[test]
fn a_changed_installation_invalidates_access_even_with_the_same_listener() {
    #[cfg(target_os = "linux")]
    if crate::platform::run_socket_test_in_child() { return; }
    let requests = fixture(|req| {
        if req.path == "/health" { (200, r#"{"loaded":false}"#) } else { (401, "") }
    }, |w| {
        let first = stable(w);
        assert_eq!(first.server.key_warning, KeyWarning::Missing);
        w.cfg.lock().unwrap().executable = "missing-test-engine".into();
        let foreign = stable(w);
        assert_eq!(foreign.server.identity, Identity::Unverified);
        assert_eq!(foreign.server.key_warning, KeyWarning::None);
        assert_ne!(first.server.generation, foreign.server.generation);
        assert!(!w.monitor.ready());
    });
    assert_eq!(requests.iter().filter(|r| r.path == "/v1/models").count(), 1);
}

#[test]
fn managed_child_keeps_its_phase_but_loses_access_while_pending() {
    #[cfg(target_os = "linux")]
    if crate::platform::run_socket_test_in_child() { return; }
    for (phase, loaded) in [(Phase::Running, true), (Phase::Idle, false)] {
        let requests = fixture(move |r| match r.path.as_str() {
            "/health" if loaded => (200, r#"{"loaded":true}"#),
            "/health" => (200, r#"{"loaded":false}"#),
            "/v1/models" => (200, "{}"),
            // (the memory card is always shown: a verified running server is also asked its status)
            "/v1/status" => (200, "{}"),
            _ => panic!("unexpected request"),
        }, |w| {
            // Finish the first read before simulating a missed poll. A late reply
            // from that read must not race the request count at fixture shutdown.
            assert_eq!(stable(w).phase, phase);
            let cfg = w.cfg();
            let child = Some(std::process::id());
            let h = Health { reachable: true, loaded: Some(loaded), ..Default::default() };
            let pin = || Some(crate::launcher::pin_listener(&cfg).unwrap());
            let m = &mut w.monitor;
            let (mut prev, first) = m.observe(&cfg, &h, pin(), phase, child, false, false);
            assert_eq!((prev, first.identity, m.ready()), (phase, Identity::Verified, true));
            let loading = Health { reachable: true, loading: Some(true), ..Default::default() };
            for answer in [&h, &loading] {
                let (p, s) = m.observe(&cfg, answer, None, prev, child, false, false);
                assert_eq!((p, s.identity), (phase, Identity::Pending));
                assert!(!m.ready() && m.pending.is_none() && !m.current(&cfg));
                prev = p;
            }
            let (p, last) = m.observe(&cfg, &h, pin(), prev, child, false, false);
            assert_eq!((p, last.identity, m.ready()), (phase, Identity::Verified, true));
            stable(w);
        });
        assert_eq!(requests.iter().filter(|r| r.path == "/v1/models").count(), 2);
    }
}

#[test]
fn rotating_key_file_contents_rechecks_models_at_the_same_path() {
    #[cfg(target_os = "linux")]
    if crate::platform::run_socket_test_in_child() { return; }
    struct KeyFile(std::path::PathBuf);
    impl Drop for KeyFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let path = std::env::temp_dir().join(format!("magma-rotation-{}-{nonce}.txt", std::process::id()));
    std::fs::File::create_new(&path).unwrap();
    let key = KeyFile(path);
    let requests = fixture(|req| match (req.path.as_str(), req.authorization.as_deref()) {
        ("/health", None) => (200, r#"{"loaded":true,"model":"same"}"#),
        ("/v1/models", Some("Bearer dummy-A")) => (401, ""),
        ("/v1/models", Some("Bearer dummy-B")) => (200, "{}"),
        // (the memory card is always shown: a verified running server is also asked its status)
        ("/v1/status", _) => (200, "{}"),
        _ => panic!("unexpected route or credentials"),
    }, |w| {
        std::fs::write(&key.0, "dummy-A\n").unwrap();
        w.cfg.lock().unwrap().set("api_key_file", key.0.to_string_lossy().into_owned());
        let first = stable(w).server;
        assert_eq!(first.key_warning, KeyWarning::Rejected);
        assert_eq!(stable(w).server, first);
        std::fs::write(&key.0, "dummy-B\n").unwrap();
        let second = stable(w).server;
        assert_ne!(second.generation, first.generation);
        assert_eq!(second.key_warning, KeyWarning::None);
        assert_eq!(stable(w).server, second);
    });
    let auth: Vec<_> = requests.iter().filter(|r| r.path == "/v1/models").map(|r| r.authorization.as_deref()).collect();
    assert_eq!(auth, [Some("Bearer dummy-A"), Some("Bearer dummy-B")]);
}

#[test]
fn loss_of_the_original_handle_invalidates_even_an_identical_query() {
    // Simulate current() returning false despite the same numeric PID and address.
    // The real handle's lifetime is exercised in the child HTTP fixture.
    let mut m = Monitor::default();
    let query = || Some(Query {
        address: "http://127.0.0.1:8080".into(),
        folder: "installation".into(),
        executable: "engine".into(),
        configured_model: "m".into(),
        model: Some("m".into()),
        phase: Phase::Running,
        key: None,
    });
    m.update_access(Identity::Verified, query(), false);
    let generation = m.server.generation;
    m.accept(Err(api::MetadataError::Http(401)));
    m.update_access(Identity::Verified, query(), true);
    assert_eq!(m.server.key_warning, KeyWarning::Missing);
    assert_eq!(m.server.generation, generation);
    m.update_access(Identity::Verified, query(), false);
    assert_eq!(m.server.key_warning, KeyWarning::None);
    assert_ne!(m.server.generation, generation);
}

#[test]
fn models_retry_once_and_ignore_obsolete_replies() {
    #[cfg(target_os = "linux")]
    if crate::platform::run_socket_test_in_child() { return; }
    let mut attempt = 0;
    let requests = fixture(move |req| {
        if req.path == "/health" { return (200, r#"{"loaded":true}"#); }
        // (the memory card is always shown: a verified running server is also asked its status)
        if req.path == "/v1/status" { return (200, "{}"); }
        attempt += 1;
        match attempt {
            1 | 2 => (503, ""),
            3 | 4 => (401, ""),
            5 => (403, ""),
            _ => (200, "{}"),
        }
    }, |w| {
        let first = stable(w);
        assert!(w.monitor.retried);
        assert_eq!(stable(w).server.key_warning, KeyWarning::None);
        w.cfg.lock().unwrap().model = "new".into();
        let missing = stable(w);
        assert_ne!(missing.server.generation, first.server.generation);
        assert_eq!(missing.server.key_warning, KeyWarning::Missing);
        w.cfg.lock().unwrap().extra_args.push("--api-key=dummy".into());
        let rejected = stable(w);
        assert_eq!(rejected.server.key_warning, KeyWarning::Rejected);
        assert!(w.monitor.ready());
        let (old, pending) = mpsc::channel();
        w.monitor.pending = Some(pending);
        w.cfg.lock().unwrap().basalt_dir = "another-folder".into();
        w.poll();
        assert!(old.send(Err(api::MetadataError::Http(401))).is_err());
        assert_eq!(stable(w).server.key_warning, KeyWarning::None);
        assert!(!w.monitor.retried);
        w.cfg.lock().unwrap().extra_args.clear();
        assert_eq!(stable(w).server.key_warning, KeyWarning::None);
    });
    assert_eq!(requests.iter().filter(|r| r.path == "/v1/models").map(|r| r.authorization.is_some()).collect::<Vec<_>>(),
        [false, false, false, true, true, false]);
}
