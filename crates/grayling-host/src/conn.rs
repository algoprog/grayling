//! One connection: hello first, then requests (each handled in a task of its own, so that answers come in any order), events from
//! the service, lines of at most 8 MB, and a slow reader that is dropped rather than allowed to hold anything up.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use grayling_protocol::messages::*;
use serde_json::json;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, watch};

use crate::ipc::BoxStream;
use crate::service::Service;

/// How many lines may wait to be written to one client before it is dropped as too slow.
const OUT_QUEUE: usize = 512;
/// A write that takes this long means the client does not read: it is dropped.
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);
/// Requests in flight on one connection.
const MAX_INFLIGHT: usize = 256;

enum Out {
    Line(String),
    Close,
}

/// How the service speaks to a connection. Sending never waits: a client whose queue is full is cut off.
#[derive(Clone)]
pub struct ConnHandle {
    tx: mpsc::Sender<Out>,
    kill: Arc<watch::Sender<bool>>,
}

impl ConnHandle {
    pub fn send(&self, line: String) {
        if self.tx.try_send(Out::Line(line)).is_err() {
            self.kill();
        }
    }

    /// Ends the connection after the lines already queued are written.
    pub fn close_after_flush(&self) {
        if self.tx.try_send(Out::Close).is_err() {
            self.kill();
        }
    }

    /// Ends it now.
    pub fn kill(&self) {
        self.kill.send_replace(true);
    }
}

#[derive(Debug)]
enum ReadError {
    TooLong,
    Io,
}

/// The next line, without its line feed (and carriage return), at most `max` bytes. Ok(false): the stream ended.
async fn read_line<R: AsyncBufRead + Unpin>(r: &mut R, buf: &mut Vec<u8>, max: usize) -> Result<bool, ReadError> {
    buf.clear();
    loop {
        let avail = r.fill_buf().await.map_err(|_| ReadError::Io)?;
        if avail.is_empty() {
            return Ok(false);
        }
        match avail.iter().position(|b| *b == b'\n') {
            Some(i) => {
                buf.extend_from_slice(&avail[..i]);
                r.consume(i + 1);
                if buf.len() > max {
                    return Err(ReadError::TooLong);
                }
                if buf.last() == Some(&b'\r') {
                    buf.pop();
                }
                return Ok(true);
            }
            None => {
                let n = avail.len();
                buf.extend_from_slice(avail);
                r.consume(n);
                if buf.len() > max {
                    return Err(ReadError::TooLong);
                }
            }
        }
    }
}

async fn write_loop<W: AsyncWrite + Unpin>(mut w: W, mut rx: mpsc::Receiver<Out>, kill: Arc<watch::Sender<bool>>) {
    while let Some(o) = rx.recv().await {
        match o {
            Out::Line(mut l) => {
                l.push('\n');
                match tokio::time::timeout(WRITE_TIMEOUT, async {
                    w.write_all(l.as_bytes()).await?;
                    w.flush().await
                })
                .await
                {
                    Ok(Ok(())) => {}
                    _ => break,
                }
            }
            Out::Close => break,
        }
    }
    let _ = tokio::time::timeout(Duration::from_secs(2), w.shutdown()).await;
    kill.send_replace(true);
}

/// Serves one connection until it ends.
pub async fn serve(stream: BoxStream, svc: Arc<Service>, open: Arc<AtomicUsize>) {
    open.fetch_add(1, Ordering::SeqCst);
    run(stream, &svc).await;
    open.fetch_sub(1, Ordering::SeqCst);
}

async fn run(stream: BoxStream, svc: &Arc<Service>) {
    let (rd, wr) = tokio::io::split(stream);
    let (tx, rx) = mpsc::channel(OUT_QUEUE);
    let (ktx, mut krx) = watch::channel(false);
    let kill = Arc::new(ktx);
    let handle = ConnHandle { tx, kill: kill.clone() };
    let writer = tokio::spawn(write_loop(wr, rx, kill.clone()));
    let mut reader = BufReader::with_capacity(64 * 1024, rd);
    let mut buf = Vec::new();
    let inflight = Arc::new(AtomicUsize::new(0));
    let mut conn: Option<u64> = None;
    let hello_by = tokio::time::Instant::now() + svc.cfg.timings.hello;

    loop {
        let got = tokio::select! {
            r = read_line(&mut reader, &mut buf, MAX_LINE) => r,
            _ = krx.changed() => break,
            _ = tokio::time::sleep_until(hello_by), if conn.is_none() => break,
        };
        match got {
            Ok(true) => {}
            Ok(false) | Err(ReadError::Io) => break,
            Err(ReadError::TooLong) => {
                handle.send(error_line(None, &WireError::bad(format!("a line is at most {MAX_LINE} bytes")), None));
                handle.close_after_flush();
                break;
            }
        }
        let Ok(text) = std::str::from_utf8(&buf) else {
            handle.send(error_line(None, &WireError::bad("not UTF-8"), None));
            if conn.is_none() {
                handle.close_after_flush();
                break;
            }
            continue;
        };
        let frame = match Frame::parse(text) {
            Ok(f) => f,
            Err(r) => {
                handle.send(error_line(r.id.as_ref(), &r.error, None));
                if conn.is_none() {
                    handle.close_after_flush();
                    break;
                }
                continue;
            }
        };
        let id = frame.id.clone();
        if conn.is_none() && frame.op != "hello" {
            handle.send(error_line(Some(&id), &WireError::new(code::HELLO, "say hello first"), None));
            handle.close_after_flush();
            break;
        }
        // `bye`: the client is done. The connection is let go of at once, here, so that the host counts the clients that are left truthfully (a named
        // pipe on Windows is not closed by a client that merely stops using it while a thread of its own still waits for a line from it).
        if frame.op == "bye" {
            if conn.is_some() {
                handle.send(answer_line(&id, json!({ "ok": true })));
            }
            break;
        }
        let req = match Request::from_frame(frame) {
            Ok(r) => r,
            Err(e) => {
                handle.send(error_line(Some(&id), &e, None));
                if conn.is_none() {
                    handle.close_after_flush();
                    break;
                }
                continue;
            }
        };
        if let Request::Hello(h) = &req {
            if conn.is_some() {
                handle.send(error_line(Some(&id), &WireError::bad("hello was said already"), None));
                continue;
            }
            match svc.register(h, handle.clone()) {
                Ok((cid, answer)) => {
                    conn = Some(cid);
                    handle.send(answer_line(&id, serde_json::to_value(answer).unwrap_or_default()));
                }
                Err(e) => {
                    let extra = (e.code == code::PROTOCOL).then(|| ("protocols", json!(PROTOCOLS)));
                    handle.send(error_line(Some(&id), &e, extra));
                    handle.close_after_flush();
                    break;
                }
            }
            continue;
        }
        let Some(cid) = conn else { break };
        if inflight.fetch_add(1, Ordering::SeqCst) >= MAX_INFLIGHT {
            inflight.fetch_sub(1, Ordering::SeqCst);
            handle.send(error_line(Some(&id), &WireError::new(code::BUSY, "too many requests at once"), None));
            continue;
        }
        let (svc, handle, inflight) = (svc.clone(), handle.clone(), inflight.clone());
        tokio::spawn(async move {
            let reply = svc.handle(cid, &id, req).await;
            inflight.fetch_sub(1, Ordering::SeqCst);
            handle.send(match reply.body {
                Ok(v) => answer_line(&id, v),
                Err(e) => error_line(Some(&id), &e, None),
            });
            if let Some(end) = reply.end {
                svc.begin_end(end);
            }
        });
    }
    if let Some(cid) = conn {
        svc.unregister(cid);
    }
    kill.send_replace(true);
    // What was queued for it goes out first (an error line before the connection is closed).
    handle.close_after_flush();
    let _ = tokio::time::timeout(Duration::from_secs(3), writer).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::BufReader;

    #[tokio::test]
    async fn lines_are_cut_and_limited() {
        let data: &[u8] = b"one\r\ntwo\n\nthree";
        let mut r = BufReader::with_capacity(4, data);
        let mut b = Vec::new();
        assert!(read_line(&mut r, &mut b, 100).await.unwrap());
        assert_eq!(b, b"one");
        assert!(read_line(&mut r, &mut b, 100).await.unwrap());
        assert_eq!(b, b"two");
        assert!(read_line(&mut r, &mut b, 100).await.unwrap());
        assert_eq!(b, b"");
        // A last line without its line feed is not a line.
        assert!(!read_line(&mut r, &mut b, 100).await.unwrap());
        let long = [b'x'; 50];
        let mut r = BufReader::with_capacity(8, &long[..]);
        assert!(matches!(read_line(&mut r, &mut b, 20).await, Err(ReadError::TooLong)));
        // Exactly the limit is fine.
        let mut exact = vec![b'y'; 20];
        exact.push(b'\n');
        let mut r = BufReader::with_capacity(8, &exact[..]);
        assert!(read_line(&mut r, &mut b, 20).await.unwrap());
    }
}
