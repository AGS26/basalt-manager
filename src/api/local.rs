//! One request on the exact loopback connection whose server process was verified.
//! ureq-proto handles HTTP framing only. There is no pool, proxy, redirect or replay.

use crate::launcher::PinnedListener;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};
use ureq_proto::client::{Call, RecvResponseResult, SendRequestResult};
use ureq_proto::http::{header, Request};
use ureq_proto::BodyMode;

const HEADER_LIMIT: usize = 32 * 1024;
const COUNT_LIMIT: usize = 64 * 1024;
// Preserve the previous ureq into_string limit for server metadata.
const METADATA_LIMIT: usize = 10 * 1024 * 1024;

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

    fn exchange(mut self, request: Request<()>, data: Option<&[u8]>, limit: usize) -> Option<Vec<u8>> {
        let mut head = Call::new(request).ok()?.proceed();
        let mut buf = vec![0; HEADER_LIMIT];
        let n = head.write(&mut buf).ok()?;
        if !head.can_proceed() {
            return None;
        }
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
        loop {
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
                if !res.status().is_success()
                    || lengths.next().is_some() || encodings.next().is_some()
                    || (length.is_some() && encoding.is_some())
                    || encoding.is_some_and(|v| !v.as_bytes().eq_ignore_ascii_case(b"chunked"))
                {
                    return None;
                }
                break;
            }
            if used == 0 && (header_bytes + pending.len() >= HEADER_LIMIT || self.fill(&mut pending)? == 0) {
                return None;
            }
        }

        let RecvResponseResult::RecvBody(mut incoming) = response.proceed()? else { return None };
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
                return Some(result);
            }
            if used == 0 && n == 0 {
                if pending.len() >= HEADER_LIMIT {
                    return None;
                }
                if self.fill(&mut pending)? == 0 {
                    return close.then_some(result);
                }
            }
        }
    }
}

pub(super) fn token_count(listener: &PinnedListener, key: Option<String>, body: &[u8]) -> Option<serde_json::Value> {
    let connection = Connection::open(listener, Duration::from_secs(20), &|| false)?;
    let addr = connection.socket.peer_addr().ok()?;
    let mut request = Request::post(format!("http://{addr}/v1/messages/count_tokens"))
        .header(header::CONNECTION, "close")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CONTENT_LENGTH, body.len());
    if let Some(key) = key {
        request = request.header(header::AUTHORIZATION, format!("Bearer {key}"));
    }
    let data = connection.exchange(request.body(()).ok()?, Some(body), COUNT_LIMIT)?;
    serde_json::from_slice(&data).ok()
}

pub(super) fn metadata(listener: &PinnedListener, key: &str, path: &'static str, timeout: Duration) -> Option<serde_json::Value> {
    let connection = Connection::open(listener, timeout, &|| false)?;
    let addr = connection.socket.peer_addr().ok()?;
    let request = Request::get(format!("http://{addr}{path}"))
        .header(header::CONNECTION, "close")
        .header(header::AUTHORIZATION, format!("Bearer {key}"))
        .body(()).ok()?;
    let data = connection.exchange(request, None, METADATA_LIMIT)?;
    serde_json::from_slice(&data).ok()
}
