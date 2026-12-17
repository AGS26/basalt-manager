//! Tolerant HTTP client. Only /health and /v1/models (standard) decide whether Basalt is up; /v1/status is read as
//! generic JSON through paths, so a new, renamed or missing field never breaks anything: it shows as "—".

use crate::config::{Config, StatusField};
use serde_json::Value;
use std::time::Duration;

mod local;

#[derive(Clone, Debug, Default)]
pub struct Health {
    /// Something answers HTTP on the port.
    pub reachable: bool,
    pub loaded: Option<bool>,
    pub loading: Option<bool>,
    /// The server is starting and has not registered the model yet (503 "starting").
    pub starting: bool,
    pub percent: Option<f64>,
    pub model: Option<String>,
    pub max_context: Option<u64>,
}

impl Health {
    /// Its answer is the one of Basalt, and not just of any server.
    pub fn is_basalt(&self) -> bool {
        self.loaded.is_some() || self.loading.is_some()
    }
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(timeout).build()
}

/// Adds the API key when one is configured (with a key, Basalt refuses /v1/* requests without it).
pub fn with_key(cfg: &Config, req: ureq::Request) -> ureq::Request {
    match cfg.api_key() {
        Some(k) => req.set("Authorization", &format!("Bearer {k}")),
        None => req,
    }
}

fn body_json(resp: ureq::Response) -> Value {
    resp.into_string()
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null)
}

pub fn health(cfg: &Config) -> Health {
    let base = cfg.base_url();
    let a = agent(Duration::from_millis(1500));
    let v = match a.get(&format!("{base}/health")).call() {
        Ok(r) => body_json(r),
        Err(ureq::Error::Status(503, r)) => {
            let v = body_json(r);
            let mut h = from_health_json(&v);
            h.reachable = true;
            h.starting = h.loading != Some(true);
            return h;
        }
        Err(ureq::Error::Status(_, _)) => Value::Null, // unknown shape: try the standard endpoint
        Err(ureq::Error::Transport(_)) => return Health::default(),
    };
    if v.is_object() && (v.get("loaded").is_some() || v.get("status").is_some()) {
        let mut h = from_health_json(&v);
        h.reachable = true;
        return h;
    }
    // Any HTTP response, including 401, proves reachability. Never send a key to discover a server.
    Health {
        reachable: matches!(a.get(&format!("{base}/v1/models")).call(), Ok(_) | Err(ureq::Error::Status(..))),
        ..Default::default()
    }
}

pub fn from_health_json(v: &Value) -> Health {
    Health {
        reachable: false,
        loaded: v.get("loaded").and_then(Value::as_bool),
        loading: v.get("loading").and_then(Value::as_bool),
        starting: v.get("status").and_then(Value::as_str) == Some("starting"),
        percent: v.get("percent").and_then(Value::as_f64),
        model: v.get("model").and_then(Value::as_str).map(str::to_string),
        max_context: v.get("max_context").and_then(Value::as_u64),
    }
}

/// Pin one process and read the key once for the whole query, including the optional /props.
fn automatic_get(cfg: &Config, timeout: Duration) -> Option<impl Fn(&'static str) -> Option<Value> + '_> {
    enum Client {
        Authenticated(crate::launcher::PinnedListener, String),
        Plain(ureq::Agent),
    }
    let client = match cfg.api_key() {
        Some(key) => Client::Authenticated(crate::launcher::pin_listener(cfg)?, key),
        None => Client::Plain(agent(timeout)),
    };
    Some(move |path: &'static str| match &client {
        Client::Authenticated(listener, key) => local::metadata(listener, key, path, timeout),
        Client::Plain(agent) => {
            let response = agent.get(&format!("{}{path}", cfg.base_url())).call().ok()?;
            (200..300).contains(&response.status()).then(|| body_json(response))
        }
    })
}

pub fn status(cfg: &Config) -> Option<Value> {
    automatic_get(cfg, Duration::from_secs(2))?("/v1/status")
}

/// Tokens that some messages (whether it is of the user, and its text) take with the loaded model.
pub fn count_tokens(cfg: &Config, model: &str, messages: &[(bool, &str)]) -> Option<u64> {
    // Imported conversations are private even when the server needs no API key.
    let listener = crate::launcher::pin_listener(cfg)?;
    let of = |(mine, text): &(bool, &str)| serde_json::json!({"role": if *mine { "user" } else { "assistant" }, "content": text});
    let body = serde_json::json!({"model": model, "messages": messages.iter().map(of).collect::<Vec<_>>()}).to_string();
    let answer = local::token_count(&listener, cfg.api_key(), body.as_bytes())?;
    answer.get("input_tokens")?.as_u64().filter(|n| *n > 0)
}

/// What the chat can ask of the loaded model.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Abilities {
    /// Levels of thinking to choose from, the least first. Empty: it does not think, or does not say.
    pub efforts: Vec<String>,
    /// The thinking can be ended while it runs (`answer_now`).
    pub answer_now: bool,
    /// It reads images: the model can and Basalt runs with `--vision`.
    pub images: bool,
    /// Basalt reads PDF and Office files.
    pub documents: bool,
    /// The model can call tools, so it can work with a folder.
    pub tools: bool,
}

pub fn abilities(cfg: &Config, model: &str) -> Option<Abilities> {
    let get = automatic_get(cfg, Duration::from_secs(5))?;
    Some(read_abilities(&get("/v1/models")?, &get("/props").unwrap_or_default(), model))
}

fn read_abilities(models: &Value, props: &Value, model: &str) -> Abilities {
    let rows = lookup(models, "data").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let row = rows.iter().find(|r| r.get("id").and_then(Value::as_str) == Some(model)).or(rows.first());
    let texts = |v: Option<&Value>| -> Vec<String> {
        v.and_then(Value::as_array).into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect()
    };
    let efforts = texts(row.and_then(|r| lookup(r, "reasoning.supported_efforts")));
    let images = texts(row.and_then(|r| lookup(r, "architecture.input_modalities"))).iter().any(|m| m == "image");
    let able = texts(lookup(props, "basalt.capabilities"));
    let able = |what: &str| able.iter().any(|c| c == what);
    Abilities { efforts: offered(&efforts), answer_now: able("answer_now"), images, documents: able("documents"), tools: lookup(props, "chat_template_caps.supports_tool_calls") == Some(&Value::Bool(true)) }
}

/// Basalt lists every name a model takes, and several are the same level (for Qwen4, "max" is "xhigh" and "medium" is
/// "high"): these four are enough, and different in most models.
fn offered(efforts: &[String]) -> Vec<String> {
    let has = |e: &&str| efforts.iter().any(|x| x == e);
    let usual: Vec<String> = ["none", "low", "high", "max"].iter().filter(|e| has(e)).map(|e| e.to_string()).collect();
    let others = || ["minimal", "medium", "xhigh"].iter().find(|e| has(e)).map(|e| e.to_string());
    match usual.as_slice() {
        [] => vec![],
        // it only thinks or not
        [only] if only == "none" => vec!["none".into(), others().unwrap_or_else(|| "on".into())],
        _ => usual,
    }
}

#[derive(Debug, PartialEq)]
pub enum Unload {
    Unverified,
    Done,
    Busy,
    NotFound,
    Failed(String),
}

fn post_unload(cfg: &Config, url: &str, body: &str, listening: &impl Fn() -> bool) -> Unload {
    // Each POST needs its own check, including the fallback. Never follow a redirect.
    let a = ureq::AgentBuilder::new().timeout(Duration::from_secs(120)).redirects(0).build();
    let request = with_key(cfg, a.post(url)).set("Content-Type", "application/json");
    if !listening() {
        return Unload::Unverified;
    }
    match request.send_string(body) {
        Ok(r) if (200..300).contains(&r.status()) => Unload::Done,
        Ok(r) => Unload::Failed(format!("HTTP {}", r.status())),
        Err(ureq::Error::Status(409, _)) => Unload::Busy,
        Err(ureq::Error::Status(404, _)) | Err(ureq::Error::Status(405, _)) => Unload::NotFound,
        Err(ureq::Error::Status(code, r)) => Unload::Failed(format!(
            "HTTP {code}: {}",
            r.into_string().unwrap_or_default()
        )),
        Err(e) => Unload::Failed(e.to_string()),
    }
}

/// Unloads the model (the engine saves its profile). /unload and, if missing, /v1/unload (the one Basalt's web UI uses).
pub fn unload(cfg: &Config, model: Option<&str>, listening: impl Fn() -> bool) -> Unload {
    let base = cfg.base_url();
    match post_unload(cfg, &format!("{base}/unload"), "{}", &listening) {
        Unload::NotFound => {
            let body = serde_json::json!({ "model": model.unwrap_or("") }).to_string();
            post_unload(cfg, &format!("{base}/v1/unload"), &body, &listening)
        }
        other => other,
    }
}

/// Sends a message (no streaming, temperature 0, no reasoning) and returns the generation speed in tok/s.
/// Uses `timings.predicted_per_second` when the server provides it (llama.cpp and Basalt); otherwise generated tokens / total time.
pub fn chat_speed(cfg: &Config, model: &str, prompt: &str, max_tokens: u32, verify: &dyn Fn() -> Result<(), String>) -> Result<f64, String> {
    let body = serde_json::json!({
        "model": model,
        "messages": [{"role": "user", "content": prompt}],
        "max_tokens": max_tokens,
        "temperature": 0,
        "reasoning_effort": "none",
        "stream": false,
    });
    let body = body.to_string();
    let a = ureq::AgentBuilder::new().redirects(0).timeout(Duration::from_secs(300)).build();
    let request = with_key(cfg, a.post(&format!("{}/v1/chat/completions", cfg.base_url())))
        .set("Content-Type", "application/json");
    verify()?;
    let t0 = std::time::Instant::now();
    let resp = request.send_string(&body)
        .map_err(|e| match e {
            ureq::Error::Status(code, r) => format!("HTTP {code}: {}", error_text(&r.into_string().unwrap_or_default())),
            e => e.to_string(),
        })?;
    let wall = t0.elapsed().as_secs_f64();
    if !(200..300).contains(&resp.status()) {
        return Err(format!("HTTP {}", resp.status()));
    }
    let v = body_json(resp);
    verify()?;
    if let Some(tps) = lookup(&v, "timings.predicted_per_second")
        .and_then(num)
        .filter(|x| *x > 0.0)
    {
        return Ok(tps);
    }
    let n = lookup(&v, "usage.completion_tokens")
        .and_then(num)
        .unwrap_or(0.0);
    if n > 0.0 && wall > 0.0 {
        Ok(n / wall)
    } else {
        Err("response without tokens".into())
    }
}

/// What an error of the API says, without its JSON.
pub fn error_text(body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap_or_default();
    let message = lookup(&v, "error.message").and_then(Value::as_str).unwrap_or(body);
    message.chars().take(200).collect()
}

/// Did Basalt stop a request because there was hardly any RAM left?
pub fn is_low_ram(error: &str) -> bool {
    error.contains("RAM low") || error.contains("RAM critical")
}

/// Value at a dotted path ("machine.gpu.used_mib"). Numeric indexes are allowed ("gpus.0.name").
pub fn lookup<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cur = v;
    for part in path.split('.').filter(|p| !p.is_empty()) {
        cur = match cur {
            Value::Object(m) => m.get(part)?,
            Value::Array(a) => a.get(part.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    (!cur.is_null()).then_some(cur)
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

fn group(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('\u{202f}');
        }
        out.push(c);
    }
    out
}

/// Text for a data field. Never fails: anything missing or mismatched shows as "—".
/// `comma`: use a decimal comma (Spanish).
pub fn format_field(status: &Value, f: &StatusField, comma: bool) -> String {
    const NONE: &str = "—";
    let Some(v) = lookup(status, &f.path) else {
        return NONE.into();
    };
    let total = (!f.total_path.is_empty())
        .then(|| lookup(status, &f.total_path).and_then(num))
        .flatten();
    let n = num(v);
    let d = |s: String| if comma { s.replace('.', ",") } else { s };
    let text = match (f.format.as_str(), n) {
        ("tokens", Some(x)) => {
            let x = x as u64;
            if x >= 1024 && x % 1024 == 0 {
                format!("{} ({}K)", group(x), x / 1024)
            } else {
                group(x)
            }
        }
        ("duration", Some(x)) => {
            let s = x as u64;
            match s {
                0..=59 => format!("{s} s"),
                60..=3599 => format!("{} min {} s", s / 60, s % 60),
                _ => format!("{} h {} min", s / 3600, (s % 3600) / 60),
            }
        }
        ("tps", Some(x)) => d(format!("{x:.1} tok/s")),
        ("mib", Some(x)) => match total {
            Some(t) => format!("{} / {} MiB", group(x as u64), group(t as u64)),
            None => format!("{} MiB", group(x as u64)),
        },
        ("gib", Some(x)) => match total {
            Some(t) => d(format!("{x:.1} / {t:.1} GiB")),
            None => d(format!("{x:.1} GiB")),
        },
        ("celsius", Some(x)) => format!("{x:.0} °C"),
        ("watts", Some(x)) => format!("{x:.0} W"),
        ("percent", Some(x)) => format!("{x:.0} %"),
        (_, _) => match v {
            Value::String(s) => s.clone(),
            Value::Number(x) => x.to_string(),
            Value::Bool(b) => b.to_string(),
            _ => return NONE.into(),
        },
    };
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::default_status_fields;

    fn load(name: &str) -> Value {
        let text = match name {
            "full" => include_str!("../tests/fixtures/status-full.json"),
            "partial" => include_str!("../tests/fixtures/status-partial.json"),
            _ => include_str!("../tests/fixtures/status-changed.json"),
        };
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn errors_without_their_json() {
        let body = r#"{"error": {"type": "server_error", "message": "RAM low (1997 MiB free < 2048 MiB guard): request stopped"}}"#;
        assert_eq!(error_text(body), "RAM low (1997 MiB free < 2048 MiB guard): request stopped");
        assert!(is_low_ram(&error_text(body)) && !is_low_ram(&error_text("<html>")));
        assert_eq!(error_text("<html>"), "<html>");
    }

    #[test]
    fn levels_of_thinking() {
        let models = serde_json::json!({"data": [
            {"id": "other", "reasoning": {"supported_efforts": ["none"]}},
            {"id": "qwen4", "architecture": {"input_modalities": ["text", "image"]}, "reasoning": {"supported_efforts": ["max", "xhigh", "high", "medium", "low", "none"]}},
            {"id": "plain"}]});
        let props = serde_json::json!({"basalt": {"capabilities": ["answer_now", "documents"]}, "chat_template_caps": {"supports_tool_calls": true}});
        let a = read_abilities(&models, &props, "qwen4");
        assert_eq!(a.efforts, ["none", "low", "high", "max"]);
        assert!(a.answer_now && a.images && a.documents && a.tools);
        assert_eq!(read_abilities(&models, &Value::Null, "other"), Abilities { efforts: vec!["none".into(), "on".into()], ..Default::default() });
        assert_eq!(read_abilities(&models, &Value::Null, "plain"), Abilities::default());
        assert_eq!(read_abilities(&Value::Null, &serde_json::json!({"basalt": 3}), "x"), Abilities::default());
        let names = |l: &[&str]| offered(&l.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(names(&["none", "medium"]), ["none", "medium"]);
    }

    #[test]
    fn full_status() {
        let v = load("full");
        let f = default_status_fields();
        let out: Vec<String> = f.iter().map(|x| format_field(&v, x, true)).collect();
        assert_eq!(out[0], "qwen4");
        assert!(out[3].contains(','), "coma decimal: {}", out[3]);
        assert!(out[1].contains("128K"), "{}", out[1]);
        assert!(out[3].ends_with("tok/s"));
        assert!(out[6].contains("MiB") && out[6].contains('/'));
        assert!(out[9].contains("GiB"));
    }

    #[test]
    fn partial_status_never_fails() {
        let v = load("partial");
        for f in default_status_fields() {
            let _ = format_field(&v, &f, true);
        }
        let gpu = default_status_fields()
            .into_iter()
            .find(|f| f.path == "machine.gpu.used_mib")
            .unwrap();
        assert_eq!(format_field(&v, &gpu, true), "—");
        let model = default_status_fields()
            .into_iter()
            .find(|f| f.path == "model")
            .unwrap();
        assert_eq!(
            format_field(&v, &model, true),
            "qwen4.5-test",
            "el texto no se toca"
        );
    }

    #[test]
    fn changed_types_never_fail() {
        let v = load("changed");
        let out: Vec<String> = default_status_fields()
            .iter()
            .map(|f| format_field(&v, f, false))
            .collect();
        assert_eq!(out.len(), 10);
        // uptime arrives as numeric text: accepted
        assert!(out[2].contains("min") || out[2].contains('s'));
        // machine is a list instead of an object: "—"
        assert_eq!(out[6], "—");
    }

    #[test]
    fn missing_path() {
        let v = load("full");
        let f = StatusField {
            label: "x".into(),
            path: "no.existe".into(),
            ..Default::default()
        };
        assert_eq!(format_field(&v, &f, true), "—");
    }

    fn read_local_request(stream: &std::net::TcpStream) -> Option<(String, Vec<u8>)> {
        use std::io::{BufRead, BufReader, Read};
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut reader = BufReader::new(stream);
        let mut headers = String::new();
        while reader.read_line(&mut headers).unwrap() > 0 && !headers.ends_with("\r\n\r\n") {}
        if headers.is_empty() {
            return None;
        }
        let headers = headers.to_ascii_lowercase();
        let len = headers.lines().find_map(|s| s.strip_prefix("content-length: ")).unwrap_or("0");
        let mut bytes = vec![0; len.parse().unwrap()];
        reader.read_exact(&mut bytes).unwrap();
        Some((headers, bytes))
    }

    fn accept_local(listener: &std::net::TcpListener) -> std::net::TcpStream {
        listener.set_nonblocking(true).unwrap();
        let start = std::time::Instant::now();
        loop {
            if let Ok((stream, _)) = listener.accept() {
                stream.set_nonblocking(false).unwrap();
                return stream;
            }
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn checked_http_requests_use_the_server_side_of_each_connection() {
        use std::io::{BufRead, BufReader, Write};
        use std::process::{Command, Stdio};
        use std::time::Instant;
        const SERVER: &str = "MAGMA_LOCAL_HTTP_FIXTURE";
        if std::env::var_os(SERVER).is_some() {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            println!("\nport={}", listener.local_addr().unwrap().port());
            assert!(read_local_request(&accept_local(&listener)).is_none());
            for (method, body) in [
                ("post /v1/messages/count_tokens", r#"{"input_tokens":37}"#),
                ("get /v1/status", r#"{"free":23}"#),
                ("get /v1/models", r#"{"data":[{"id":"model","architecture":{"input_modalities":["image"]}}]}"#),
                ("get /props", r#"{"basalt":{"capabilities":["documents"]}}"#),
            ] {
                let mut stream = accept_local(&listener);
                let (headers, bytes) = read_local_request(&stream).unwrap();
                assert!(headers.starts_with(&format!("{method} http/1.1\r\n")));
                assert!(headers.contains("authorization: bearer dummy\r\n"));
                assert_eq!(bytes.is_empty(), method.starts_with("get"));
                write!(stream, "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n", body.len()).unwrap();
            }
            // Keep the process alive until the client has consumed the response.
            std::io::stdin().read_line(&mut String::new()).unwrap();
            return;
        }
        let exe = crate::platform::exe_path(std::process::id()).unwrap();
        let mut cmd = Command::new(&exe);
        crate::platform::no_window(&mut cmd);
        let mut child = cmd.args(["--exact", "api::tests::checked_http_requests_use_the_server_side_of_each_connection", "--nocapture"])
            .env(SERVER, "1").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let port = (&mut output).lines().map(Result::unwrap).find_map(|s| s.strip_prefix("port=").map(str::to_owned)).unwrap();
        let mut cfg = Config::default();
        cfg.options.iter_mut().find(|o| o.key == "port").unwrap().value = port;
        cfg.executable = exe.display().to_string();
        cfg.extra_args.extend(["--api-key".into(), "dummy".into()]);
        let listener = crate::launcher::pin_listener(&cfg).unwrap();
        let checked = std::cell::Cell::new(false);
        assert!(listener.connect(Instant::now() + Duration::from_secs(2), &|| checked.replace(true)).is_none());
        let count = count_tokens(&cfg, "model", &[(true, "test")]);
        let metadata = status(&cfg);
        let can = abilities(&cfg, "model");
        assert!(child.wait().unwrap().success());
        assert_eq!(count, Some(37));
        assert_eq!(metadata.unwrap()["free"], 23);
        assert!(can.is_some_and(|a| a.images && a.documents));
    }

    #[test]
    fn token_count_framing_and_limits() {
        use std::io::Write;
        let json = r#"{"input_tokens":42}"#;
        let chunk = format!("{:x}\r\n{json}\r\n", json.len());
        let large = format!("{json}{}", " ".repeat(65536));
        for (response, expected) in [
            (format!("Connection: close\r\n\r\n{json}"), Some(42)),
            (format!("Transfer-Encoding: chunked\r\n\r\n{chunk}0\r\n\r\n"), Some(42)),
            (format!("Content-Length: {}\r\n\r\n{large}", large.len()), None),
            (format!("Transfer-Encoding: chunked\r\n\r\n{chunk}"), None),
            (format!("Content-Length: 500\r\n\r\n{json}"), None),
            (format!("Content-Length: {}\r\nTransfer-Encoding: chunked\r\n\r\n{chunk}0\r\n\r\n", json.len()), None),
            (format!("Transfer-Encoding: chunked\r\n\r\n{:x}\r\n{large}\r\n0\r\n\r\n", large.len()), None),
            (format!("X-Padding: {}\r\n\r\n{json}", "a".repeat(32768)), None),
        ] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let mut cfg = Config::default();
            cfg.options.iter_mut().find(|o| o.key == "port").unwrap().value = listener.local_addr().unwrap().port().to_string();
            cfg.executable = crate::platform::exe_path(std::process::id()).unwrap().display().to_string();
            let server = std::thread::spawn(move || {
                let mut stream = accept_local(&listener);
                read_local_request(&stream).unwrap();
                let _ = write!(stream, "HTTP/1.1 200 OK\r\n{response}");
            });
            let count = count_tokens(&cfg, "model", &[(true, "test")]);
            server.join().unwrap();
            assert_eq!(count, expected);
        }
    }

    #[test]
    fn token_counts_only_send_imported_messages_to_the_configured_server() {
        use std::io::Write;
        for keyed in [true, false] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let mut cfg = Config::default();
            cfg.options.iter_mut().find(|o| o.key == "port").unwrap().value = addr.port().to_string();
            if keyed {
                cfg.extra_args.extend(["--api-key".into(), "dummy".into()]);
            }
            let server = std::thread::spawn(move || {
                let mut requests = Vec::new();
                loop {
                    let mut stream = accept_local(&listener);
                    let Some((headers, bytes)) = read_local_request(&stream) else { return requests };
                    let status = if requests.len() == 1 { "307 Temporary Redirect\r\nLocation: /other" } else { "200 OK" };
                    requests.push((headers, bytes));
                    let body = r#"{"input_tokens":42}"#;
                    write!(stream, "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
                }
            });
            let count = |cfg: &Config| count_tokens(cfg, "model", &[(true, "private"), (false, "reply")]);
            cfg.executable = "missing-test-engine".into();
            let foreign = count(&cfg);
            cfg.executable = crate::platform::exe_path(std::process::id()).unwrap().display().to_string();
            let trusted = count(&cfg);
            let redirected = count(&cfg);
            drop(std::net::TcpStream::connect(addr).unwrap());
            let requests = server.join().unwrap();
            assert_eq!(requests.len(), 2, "keyed={keyed}");
            assert_eq!((foreign, trusted, redirected), (None, Some(42), None));
            for (headers, bytes) in requests {
                assert!(headers.starts_with("post /v1/messages/count_tokens "));
                assert_eq!(headers.contains("authorization: bearer dummy\r\n"), keyed);
                assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), serde_json::json!({
                    "model": "model", "messages": [
                        {"role": "user", "content": "private"}, {"role": "assistant", "content": "reply"}
                    ]
                }));
            }
        }
    }

    #[test]
    fn unload_rechecks_the_original_listener_before_fallback() {
        use std::io::{BufRead, BufReader, Read, Write};
        use std::sync::atomic::{AtomicBool, Ordering};

        for (initial, after, code, expected) in [
            (false, false, "404 Not Found", 0),
            (true, false, "404 Not Found", 1),
            (true, true, "302 Found", 1),
            (true, true, "405 Method Not Allowed", 2),
        ] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let mut cfg = Config::default();
            cfg.options.iter_mut().find(|o| o.key == "port").unwrap().value = addr.port().to_string();
            cfg.extra_args.extend(["--api-key".into(), "dummy".into()]);
            let original = AtomicBool::new(initial);
            std::thread::scope(|scope| {
                let server = scope.spawn(|| {
                    let mut requests = Vec::new();
                    for status in [code, "200 OK"] {
                        let (mut stream, _) = listener.accept().unwrap();
                        let mut reader = BufReader::new(&stream);
                        let mut headers = String::new();
                        while reader.read_line(&mut headers).unwrap() > 0 && !headers.ends_with("\r\n\r\n") {}
                        if headers.is_empty() {
                            break; // The client finished without another request.
                        }
                        let headers = headers.to_ascii_lowercase();
                        let len = headers.lines().find_map(|s| s.strip_prefix("content-length: ")).unwrap_or("0");
                        reader.read_exact(&mut vec![0; len.parse().unwrap()]).unwrap();
                        requests.push(headers);
                        original.store(after, Ordering::SeqCst);
                        let location = if status == "302 Found" { "Location: /other\r\n" } else { "" };
                        write!(stream, "HTTP/1.1 {status}\r\n{location}Connection: close\r\nContent-Length: 0\r\n\r\n").unwrap();
                    }
                    requests
                });
                let result = unload(&cfg, Some("model"), || original.load(Ordering::SeqCst));
                drop(std::net::TcpStream::connect(addr).unwrap());
                let requests = server.join().unwrap();
                assert_eq!(requests.len(), expected, "initial={initial}, after={after}");
                assert_eq!(result == Unload::Done, expected == 2);
                assert_eq!(result == Unload::Unverified, !after);
                for (request, path) in requests.iter().zip(["/unload", "/v1/unload"]) {
                    assert!(request.starts_with(&format!("post {path} ")));
                    assert!(request.contains("authorization: bearer dummy\r\n"));
                }
            });
        }
    }

    #[test]
    fn discovery_keeps_the_key_for_authenticated_requests() {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let mut cfg = Config::default();
        cfg.options.iter_mut().find(|o| o.key == "port").unwrap().value = addr.port().to_string();
        cfg.extra_args.extend(["--api-key".into(), "dummy".into()]);
        let server = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for (code, body) in [
                ("200 OK", "{}"),
                ("401 Unauthorized", ""),
                ("200 OK", r#"{"loaded":true}"#),
                ("200 OK", r#"{"free":42}"#),
                ("200 OK", r#"{"data":[{"id":"model","architecture":{"input_modalities":["image"]}}]}"#),
                ("200 OK", r#"{"basalt":{"capabilities":["answer_now"]}}"#),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut headers = String::new();
                let mut reader = BufReader::new(&stream);
                while reader.read_line(&mut headers).unwrap() > 0 && !headers.ends_with("\r\n\r\n") {}
                if headers.is_empty() {
                    break;
                }
                requests.push(headers.to_ascii_lowercase());
                write!(stream, "HTTP/1.1 {code}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            }
            (requests, listener)
        });
        let unknown = health(&cfg);
        assert!(unknown.reachable && !unknown.is_basalt());
        assert_eq!(unknown.loaded, None);
        assert_eq!(health(&cfg).loaded, Some(true));
        cfg.executable = "missing-test-engine".into();
        let foreign_status = status(&cfg);
        let foreign_abilities = abilities(&cfg, "model");
        cfg.executable = crate::platform::exe_path(std::process::id()).unwrap().display().to_string();
        let trusted_status = status(&cfg);
        let trusted_abilities = abilities(&cfg, "model");
        let _ = std::net::TcpStream::connect(addr);
        let (requests, _) = server.join().unwrap();
        assert!(foreign_status.is_none() && foreign_abilities.is_none());
        assert_eq!(trusted_status.unwrap()["free"], 42);
        assert!(trusted_abilities.is_some_and(|a| a.images && a.answer_now));
        assert!(requests[1].starts_with("get /v1/models "));
        assert!(requests[..3].iter().all(|r| !r.contains("authorization:")));
        assert!(requests[3].starts_with("get /v1/status "));
        assert!(requests[4].starts_with("get /v1/models "));
        assert!(requests[5].starts_with("get /props "));
        assert!(requests[3..].iter().all(|r| r.contains("authorization: bearer dummy\r\n")));
        assert!(requests[3..].iter().all(|r| r.contains("connection: close\r\n")));
    }

    #[test]
    fn authenticated_queries_require_an_unambiguous_local_address() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut cfg = Config::default();
        cfg.options.iter_mut().find(|o| o.key == "port").unwrap().value = port.to_string();
        cfg.executable = crate::platform::exe_path(std::process::id()).unwrap().display().to_string();
        cfg.host = "127.0.0.2".into();
        assert!(automatic_get(&cfg, Duration::from_secs(1)).is_some());
        cfg.extra_args.extend(["--api-key".into(), "dummy".into()]);
        assert!(automatic_get(&cfg, Duration::from_secs(1)).is_none());
        cfg.host = "127.0.0.1".into();
        let verified = crate::launcher::authenticated_listener(&cfg).unwrap();
        assert!(verified());
        let _other = std::net::TcpListener::bind(("127.0.0.2", port)).unwrap();
        assert!(!verified());
        assert!(automatic_get(&cfg, Duration::from_secs(1)).is_none());
    }

    #[test]
    fn authenticated_status_rejects_redirects_and_incomplete_json_responses() {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut cfg = Config::default();
        cfg.options.iter_mut().find(|o| o.key == "port").unwrap().value = listener.local_addr().unwrap().port().to_string();
        cfg.executable = crate::platform::exe_path(std::process::id()).unwrap().display().to_string();
        cfg.extra_args.extend(["--api-key".into(), "dummy".into()]);
        let server = std::thread::spawn(move || {
            for response in [
                "302 Found\r\nLocation: /other\r\nContent-Length: 2",
                "200 OK\r\nContent-Length: 100",
            ] {
                let mut stream = accept_local(&listener);
                let (headers, _) = read_local_request(&stream).unwrap();
                assert!(headers.starts_with("get /v1/status "));
                write!(stream, "HTTP/1.1 {response}\r\n\r\n{{}}").unwrap();
            }
        });
        assert!(status(&cfg).is_none());
        assert!(status(&cfg).is_none());
        server.join().unwrap();
    }

    #[test]
    fn no_props_after_the_listener_disappears_even_on_keep_alive() {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let mut cfg = Config::default();
        cfg.options.iter_mut().find(|o| o.key == "port").unwrap().value = addr.port().to_string();
        cfg.extra_args.extend(["--api-key".into(), "dummy".into()]);
        cfg.executable = crate::platform::exe_path(std::process::id()).unwrap().display().to_string();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let mut reader = BufReader::new(&stream);
            let mut headers = String::new();
            while reader.read_line(&mut headers).unwrap() > 0 && !headers.ends_with("\r\n\r\n") {}
            assert!(headers.starts_with("GET /v1/models "));
            drop(listener);
            let body = r#"{"data":[{"id":"model","architecture":{"input_modalities":["image"]}}]}"#;
            write!(&stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            assert_eq!(stream.read(&mut [0]).unwrap(), 0);
        });
        let partial = abilities(&cfg, "model").unwrap();
        assert!(partial.images && !partial.answer_now);
        server.join().unwrap();
    }

    #[test]
    fn health_shapes() {
        let h = from_health_json(
            &serde_json::json!({"status":"ok","loaded":true,"loading":false,"max_context":131072,"model":"qwen4"}),
        );
        assert_eq!(h.loaded, Some(true));
        assert_eq!(h.max_context, Some(131072));
        let h = from_health_json(&serde_json::json!({"status":"starting"}));
        assert!(h.starting);
    }
}
