//! One request on the exact loopback connection whose server process was verified.
//! ureq-proto handles HTTP framing only. There is no pool, proxy, redirect or replay.

use crate::launcher::PinnedListener;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};
use ureq_proto::client::{Call, RecvResponseResult, SendRequestResult};
use ureq_proto::http::{header, Request, StatusCode};
use ureq_proto::BodyMode;

const HEADER_LIMIT: usize = 32 * 1024;
const COUNT_LIMIT: usize = 64 * 1024;
// Preserve the previous ureq into_string limit for metadata and benchmark responses.
const JSON_LIMIT: usize = 10 * 1024 * 1024;
const ERROR_LIMIT: usize = 64 * 1024;

enum Operation<'a> {
    Count(&'a [u8]),
    Metadata(&'static str),
    Speed(&'a [u8]),
}

struct Response {
    status: StatusCode,
    elapsed: Duration,
    body: Vec<u8>,
}

impl Response {
    fn json(self) -> Option<serde_json::Value> {
        if !self.status.is_success() {
            return None;
        }
        serde_json::from_slice(&self.body).ok()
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

    fn exchange(mut self, operation: Operation<'_>, key: Option<&str>) -> Option<Response> {
        let addr = self.socket.peer_addr().ok()?;
        let (path, data) = match operation {
            Operation::Count(body) => ("/v1/messages/count_tokens", Some(body)),
            Operation::Speed(body) => ("/v1/chat/completions", Some(body)),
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
        let limit = match operation {
            Operation::Speed(_) if !status.is_success() => ERROR_LIMIT,
            _ if !status.is_success() => return None,
            Operation::Count(_) => COUNT_LIMIT,
            _ => JSON_LIMIT,
        };

        let mut incoming = match response.proceed()? {
            RecvResponseResult::RecvBody(body) => body,
            RecvResponseResult::Cleanup(_) => return Some(Response { status, elapsed, body: Vec::new() }),
            _ => return None,
        };
        let close = matches!(incoming.body_mode(), BodyMode::CloseDelimited);
        if matches!(incoming.body_mode(), BodyMode::LengthDelimited(n) if n > limit as u64) {
            return None;
        }
        let mut result = Vec::new();
        loop {
            let (used, n) = incoming.read(&pending, &mut buf).ok()?;
            pending.drain(..used);
            if result.len() + n > limit {
                return None;
            }
            result.extend_from_slice(&buf[..n]);
            if !close && incoming.can_proceed() {
                break;
            }
            if used == 0 && n == 0 {
                if pending.len() >= HEADER_LIMIT {
                    return None;
                }
                if self.fill(&mut pending)? == 0 {
                    if !close {
                        return None;
                    }
                    break;
                }
            }
        }
        Some(Response { status, elapsed, body: result })
    }
}

pub(super) fn token_count(listener: &PinnedListener, key: Option<String>, body: &[u8]) -> Option<serde_json::Value> {
    let connection = Connection::open(listener, Duration::from_secs(20), &|| false)?;
    connection.exchange(Operation::Count(body), key.as_deref())?.json()
}

pub(super) fn metadata(listener: &PinnedListener, key: &str, path: &'static str, timeout: Duration) -> Option<serde_json::Value> {
    let connection = Connection::open(listener, timeout, &|| false)?;
    connection.exchange(Operation::Metadata(path), Some(key))?.json()
}

pub(super) fn speed(listener: &PinnedListener, key: Option<&str>, body: &[u8], cancelled: &dyn Fn() -> bool)
    -> Result<(serde_json::Value, Duration), super::SpeedError>
{
    use super::SpeedError;
    let connection = Connection::open(listener, Duration::from_secs(300), cancelled).ok_or(SpeedError::Unverified)?;
    let deadline = connection.deadline;
    let response = connection.exchange(Operation::Speed(body), key).ok_or_else(|| {
        if Instant::now() >= deadline { SpeedError::Timeout } else { SpeedError::NoReply }
    })?;
    if !response.status.is_success() {
        let message = super::error_text(&String::from_utf8_lossy(&response.body));
        return Err(if super::is_low_ram(&message) { SpeedError::LowRam } else { SpeedError::Http(response.status.as_u16()) });
    }
    let elapsed = response.elapsed;
    Ok((response.json().ok_or(SpeedError::NoReply)?, elapsed))
}
