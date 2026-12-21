//! One request on the exact loopback connection whose server process was verified.
//! ureq-proto handles HTTP framing only. There is no pool, proxy, redirect or replay.

use crate::launcher::PinnedListener;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};
use ureq_proto::client::{state::RecvBody, Call, RecvResponseResult, SendRequestResult};
use ureq_proto::http::{header, Request, StatusCode};
use ureq_proto::BodyMode;

const HEADER_LIMIT: usize = 32 * 1024;
const COUNT_LIMIT: usize = 64 * 1024;
// Preserve the previous ureq into_string limit for metadata and benchmark responses.
const JSON_LIMIT: usize = 10 * 1024 * 1024;
const ERROR_LIMIT: usize = 64 * 1024;
const CHAT_IDLE: Duration = Duration::from_secs(180);

enum Operation<'a> {
    Count(&'a [u8]),
    Metadata(&'static str),
    Speed(&'a [u8]),
    Chat(&'a [u8]),
    AnswerNow(&'a [u8]),
    Unload,
    UnloadModel(&'a [u8]),
}

struct Incoming<'a> {
    status: StatusCode,
    elapsed: Duration,
    connection: Connection<'a>,
    pending: Vec<u8>,
    body: Option<Call<RecvBody>>,
    streaming: bool,
}

impl Incoming<'_> {
    fn bytes(self, limit: usize) -> Option<Vec<u8>> {
        if self.body.as_ref().is_some_and(|body| matches!(body.body_mode(), BodyMode::LengthDelimited(n) if n > limit as u64)) {
            return None;
        }
        let mut result = Vec::new();
        self.take(limit as u64 + 1).read_to_end(&mut result).ok()?;
        (result.len() <= limit).then_some(result)
    }

    fn json(self, limit: usize) -> Option<serde_json::Value> {
        if !self.status.is_success() {
            return None;
        }
        serde_json::from_slice(&self.bytes(limit)?).ok()
    }
}

/// Decode HTTP framing incrementally. Never wait for another chunk before returning an event.
impl Read for Incoming<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let Some(body) = &mut self.body else { return Ok(0) };
        let close = matches!(body.body_mode(), BodyMode::CloseDelimited);
        while !out.is_empty() && (close || !body.can_proceed()) {
            let (used, n) = body.read(&self.pending, out).map_err(|_| io::ErrorKind::InvalidData)?;
            self.pending.drain(..used);
            if n > 0 {
                return Ok(n);
            }
            if used > 0 {
                continue;
            }
            if self.pending.len() >= HEADER_LIMIT {
                return Err(io::ErrorKind::InvalidData.into());
            }
            if self.connection.fill(&mut self.pending).ok_or(io::ErrorKind::ConnectionAborted)? == 0 {
                return if close { Ok(0) } else { Err(io::ErrorKind::UnexpectedEof.into()) };
            }
            if self.streaming {
                self.connection.deadline = Instant::now() + CHAT_IDLE;
            }
        }
        Ok(0)
    }
}

struct Connection<'a> {
    socket: TcpStream,
    listener: &'a PinnedListener,
    deadline: Instant,
    cancelled: &'a dyn Fn() -> bool,
}

impl<'a> Connection<'a> {
    fn open(listener: &'a PinnedListener, timeout: Duration, cancelled: &'a dyn Fn() -> bool) -> Option<Self> {
        let deadline = Instant::now() + timeout;
        let socket = listener.connect(deadline, cancelled)?;
        socket.set_nonblocking(true).ok()?;
        Some(Self { socket, listener, deadline, cancelled })
    }

    fn transfer(&mut self, mut op: impl FnMut(&mut TcpStream) -> io::Result<usize>) -> Option<usize> {
        while Instant::now() < self.deadline && !(self.cancelled)() && self.listener.alive() {
            match op(&mut self.socket) {
                Ok(n) => return Some(n),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(5)),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return None,
            }
        }
        None
    }

    fn send(&mut self, mut bytes: &[u8]) -> Option<()> {
        while !bytes.is_empty() {
            let n = self.transfer(|s| s.write(bytes))?;
            if n == 0 {
                return None;
            }
            bytes = &bytes[n..];
        }
        Some(())
    }

    fn fill(&mut self, pending: &mut Vec<u8>) -> Option<usize> {
        let mut buf = [0; 4096];
        let n = self.transfer(|s| s.read(&mut buf))?;
        pending.extend_from_slice(&buf[..n]);
        Some(n)
    }

    fn exchange(mut self, operation: Operation<'_>, key: Option<&str>) -> Option<Incoming<'a>> {
        let addr = self.socket.peer_addr().ok()?;
        let (path, data) = match operation {
            Operation::Count(body) => ("/v1/messages/count_tokens", Some(body)),
            Operation::Speed(body) | Operation::Chat(body) => ("/v1/chat/completions", Some(body)),
            Operation::AnswerNow(body) => ("/v1/answer_now", Some(body)),
            Operation::Unload => ("/unload", Some(b"{}".as_slice())),
            Operation::UnloadModel(body) => ("/v1/unload", Some(body)),
            Operation::Metadata(path) => (path, None),
        };
        let url = format!("http://{addr}{path}");
        let mut request = match data {
            Some(body) => Request::post(url)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::CONTENT_LENGTH, body.len()),
            None => Request::get(url),
        }.header(header::CONNECTION, "close");
        if let Some(key) = key {
            request = request.header(header::AUTHORIZATION, format!("Bearer {key}"));
        }
        let mut head = Call::new(request.body(()).ok()?).ok()?.proceed();
        let mut buf = vec![0; HEADER_LIMIT];
        let n = head.write(&mut buf).ok()?;
        if !head.can_proceed() {
            return None;
        }
        // The benchmark fallback times the request through the response headers, excluding verification.
        let start = Instant::now();
        let mut response = match (head.proceed().ok()??, data) {
            (SendRequestResult::RecvResponse(response), None) => {
                self.send(&buf[..n])?;
                response
            }
            (SendRequestResult::SendBody(mut body), Some(mut bytes)) => {
                self.send(&buf[..n])?;
                while !bytes.is_empty() {
                    let (used, n) = body.write(bytes, &mut buf).ok()?;
                    if used == 0 {
                        return None;
                    }
                    self.send(&buf[..n])?;
                    bytes = &bytes[used..];
                }
                body.proceed()?
            }
            _ => return None,
        };

        let mut pending = Vec::new();
        let mut header_bytes = 0;
        let status = loop {
            let (used, parsed) = response.try_response(&pending, false).ok()?;
            header_bytes += used;
            if header_bytes > HEADER_LIMIT {
                return None;
            }
            pending.drain(..used);
            if let Some(res) = parsed {
                let headers = res.headers();
                let mut lengths = headers.get_all(header::CONTENT_LENGTH).iter();
                let mut encodings = headers.get_all(header::TRANSFER_ENCODING).iter();
                let length = lengths.next();
                let encoding = encodings.next();
                if res.status().is_redirection()
                    || lengths.next().is_some() || encodings.next().is_some()
                    || (length.is_some() && encoding.is_some())
                    || encoding.is_some_and(|v| !v.as_bytes().eq_ignore_ascii_case(b"chunked"))
                {
                    return None;
                }
                break res.status();
            }
            if used == 0 && (header_bytes + pending.len() >= HEADER_LIMIT || self.fill(&mut pending)? == 0) {
                return None;
            }
        };
        let elapsed = start.elapsed();
        let body = match response.proceed()? {
            RecvResponseResult::RecvBody(body) => Some(body),
            RecvResponseResult::Cleanup(_) => None,
            _ => return None,
        };
        let streaming = matches!(operation, Operation::Chat(_)) && status.is_success();
        if streaming {
            self.deadline = Instant::now() + CHAT_IDLE;
        }
        Some(Incoming { status, elapsed, connection: self, pending, body, streaming })
    }
}

pub(super) fn token_count(listener: &PinnedListener, key: Option<String>, body: &[u8]) -> Option<serde_json::Value> {
    let connection = Connection::open(listener, Duration::from_secs(20), &|| false)?;
    connection.exchange(Operation::Count(body), key.as_deref())?.json(COUNT_LIMIT)
}

pub(super) fn metadata(
    listener: &PinnedListener, key: Option<&str>, path: &'static str, timeout: Duration,
) -> Result<serde_json::Value, super::MetadataError> {
    use super::MetadataError::{Http, Unavailable};
    let connection = Connection::open(listener, timeout, &|| false).ok_or(Unavailable)?;
    let response = connection.exchange(Operation::Metadata(path), key).ok_or(Unavailable)?;
    if !response.status.is_success() {
        return Err(Http(response.status.as_u16()));
    }
    response.json(JSON_LIMIT).ok_or(Unavailable)
}

pub(super) fn speed(listener: &PinnedListener, key: Option<&str>, body: &[u8], cancelled: &dyn Fn() -> bool)
    -> Result<(serde_json::Value, Duration), super::SpeedError>
{
    use super::SpeedError;
    let connection = Connection::open(listener, Duration::from_secs(300), cancelled).ok_or(SpeedError::Unverified)?;
    let deadline = connection.deadline;
    let failed = || {
        if Instant::now() >= deadline { SpeedError::Timeout } else { SpeedError::NoReply }
    };
    let response = connection.exchange(Operation::Speed(body), key).ok_or_else(failed)?;
    if !response.status.is_success() {
        let code = response.status.as_u16();
        let message = super::error_text(&String::from_utf8_lossy(&response.bytes(ERROR_LIMIT).ok_or_else(failed)?));
        return Err(if super::is_low_ram(&message) { SpeedError::LowRam } else { SpeedError::Http(code) });
    }
    let elapsed = response.elapsed;
    Ok((response.json(JSON_LIMIT).ok_or_else(failed)?, elapsed))
}

pub(crate) fn unload(listener: &PinnedListener, key: Option<&str>, model: Option<&str>) -> super::Unload {
    use super::Unload;
    let post = |operation: Operation<'_>| {
        let Some(connection) = Connection::open(listener, Duration::from_secs(120), &|| false) else {
            return Unload::Unverified;
        };
        let Some(response) = connection.exchange(operation, key) else {
            return if listener.current() { Unload::Failed } else { Unload::Unverified };
        };
        match response.status.as_u16() {
            200..=299 => Unload::Done,
            401 | 403 => Unload::KeyRejected,
            409 => Unload::Busy,
            404 | 405 => Unload::NotFound,
            _ => Unload::Failed,
        }
    };
    match post(Operation::Unload) {
        Unload::NotFound => {
            let body = serde_json::json!({ "model": model.unwrap_or("") }).to_string();
            post(Operation::UnloadModel(body.as_bytes()))
        }
        other => other,
    }
}

pub(crate) fn answer_now(listener: &PinnedListener, key: Option<&str>, id: &str, cancelled: &dyn Fn() -> bool) {
    let body = serde_json::json!({"request_id": id}).to_string();
    if let Some(connection) = Connection::open(listener, Duration::from_secs(10), cancelled) {
        let _ = connection.exchange(Operation::AnswerNow(body.as_bytes()), key);
    }
}

pub(crate) fn chat_stream<'a>(
    listener: &'a PinnedListener,
    key: Option<&str>,
    body: &[u8],
    cancelled: &'a dyn Fn() -> bool,
) -> Result<impl Read + 'a, crate::chat::Problem> {
    use crate::chat::Problem;
    let connection = Connection::open(listener, CHAT_IDLE, cancelled).ok_or_else(|| {
        if listener.current() { Problem::Unreachable } else { Problem::Unverified }
    })?;
    let response = connection.exchange(Operation::Chat(body), key).ok_or(Problem::Cut)?;
    match response.status.as_u16() {
        200..=299 => Ok(response),
        401 | 403 => Err(Problem::Key),
        _ => {
            let bytes = response.bytes(ERROR_LIMIT).ok_or(Problem::Cut)?;
            Err(Problem::from_text(&super::error_text(&String::from_utf8_lossy(&bytes))))
        }
    }
}
