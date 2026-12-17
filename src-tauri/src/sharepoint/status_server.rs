use std::sync::Arc;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, Semaphore, watch};

use crate::error::AppError;
use crate::state::AppState;

const HELPER_HTML: &str = include_str!("helper_page.html");
const DEFAULT_HELPER_PORT: u16 = 17420;
const HELPER_PORT_ATTEMPTS: u16 = 25;
const MAX_CONCURRENT_CONNECTIONS: usize = 32;
const MAX_HEADER_BYTES: usize = 8 * 1024;
const MAX_KEEPALIVE_REQUESTS: usize = 64;
const READ_IDLE_TIMEOUT: Duration = Duration::from_secs(15);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const SSE_POLL_INTERVAL: Duration = Duration::from_millis(450);
const SSE_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(15);
const HTML_CSP: &str = "Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'; img-src data:\r\n";

type SnapshotFn = Arc<dyn Fn() -> String + Send + Sync>;

#[derive(Clone)]
struct ServerContext {
    snapshot_fn: SnapshotFn,
    notify: Arc<Notify>,
    shutdown: watch::Sender<bool>,
}

#[derive(Debug, PartialEq, Eq)]
struct HttpRequest<'a> {
    method: &'a str,
    path: &'a str,
    keep_alive: bool,
}

async fn bind_helper_listener_from(start: u16) -> Result<TcpListener, AppError> {
    for offset in 0..HELPER_PORT_ATTEMPTS {
        let port = start.saturating_add(offset);
        if let Ok(listener) = TcpListener::bind(("127.0.0.1", port)).await {
            return Ok(listener);
        }
    }
    Ok(TcpListener::bind("127.0.0.1:0").await?)
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|pos| pos + 4)
}

fn parse_http_request(raw: &str) -> Option<HttpRequest<'_>> {
    let mut lines = raw.split("\r\n");
    let request_line = lines.next()?.trim_end_matches('\r');
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?;
    let target = parts.next()?;
    let version = parts.next().unwrap_or("HTTP/1.1");
    if parts.next().is_some() {
        return None;
    }

    let path = target.split('?').next().unwrap_or("/");
    let mut keep_alive = version.eq_ignore_ascii_case("HTTP/1.1");
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("connection")
        {
            let lower = value.to_ascii_lowercase();
            if lower.split(',').any(|t| t.trim() == "close") {
                keep_alive = false;
            } else if lower.split(',').any(|t| t.trim() == "keep-alive") {
                keep_alive = true;
            }
        }
    }

    Some(HttpRequest {
        method,
        path,
        keep_alive,
    })
}

async fn write_all_timed(stream: &mut TcpStream, bytes: &[u8]) -> std::io::Result<()> {
    tokio::time::timeout(WRITE_TIMEOUT, stream.write_all(bytes))
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "write timed out"))?
}

async fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
    head_only: bool,
    keep_alive: bool,
    extra_headers: &str,
) -> std::io::Result<()> {
    let connection = if keep_alive { "keep-alive" } else { "close" };
    let headers = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n{extra_headers}Connection: {connection}\r\n\r\n",
        body.len(),
    );
    write_all_timed(stream, headers.as_bytes()).await?;
    if !head_only && !body.is_empty() {
        write_all_timed(stream, body).await?;
    }
    Ok(())
}

async fn write_no_content(stream: &mut TcpStream, keep_alive: bool) -> std::io::Result<()> {
    let connection = if keep_alive { "keep-alive" } else { "close" };
    let headers = format!(
        "HTTP/1.1 204 No Content\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: {connection}\r\n\r\n"
    );
    write_all_timed(stream, headers.as_bytes()).await
}

async fn handle_sse(stream: &mut TcpStream, ctx: &ServerContext, head_only: bool) {
    let headers = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n";
    if write_all_timed(stream, headers.as_bytes()).await.is_err() || head_only {
        return;
    }

    let mut shutdown_rx = ctx.shutdown.subscribe();
    let mut last_snapshot = String::new();
    let mut last_write = Instant::now();

    loop {
        if *shutdown_rx.borrow() {
            break;
        }

        let notified = ctx.notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();

        let snapshot = (ctx.snapshot_fn)();
        if snapshot != last_snapshot {
            let payload = format!("event: status\ndata: {snapshot}\n\n");
            if write_all_timed(stream, payload.as_bytes()).await.is_err() {
                break;
            }
            last_snapshot = snapshot;
            last_write = Instant::now();
        } else if last_write.elapsed() >= SSE_HEARTBEAT_INTERVAL {
            if write_all_timed(stream, b": ping\n\n").await.is_err() {
                break;
            }
            last_write = Instant::now();
        }

        tokio::select! {
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    break;
                }
            }
            () = notified => {}
            () = tokio::time::sleep(SSE_POLL_INTERVAL) => {}
        }
    }
}

enum ReadOutcome {
    Ready(usize),
    EofOrTimeout,
    HeadersTooLarge,
}

async fn read_next_header_block(
    stream: &mut TcpStream,
    buf: &mut Vec<u8>,
    shutdown_rx: &mut watch::Receiver<bool>,
) -> ReadOutcome {
    let deadline = tokio::time::sleep(READ_IDLE_TIMEOUT);
    tokio::pin!(deadline);

    loop {
        if let Some(end) = find_header_end(buf) {
            return ReadOutcome::Ready(end);
        }
        if buf.len() >= MAX_HEADER_BYTES {
            return ReadOutcome::HeadersTooLarge;
        }

        let mut chunk = [0u8; 2048];
        tokio::select! {
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    return ReadOutcome::EofOrTimeout;
                }
            }
            () = &mut deadline => return ReadOutcome::EofOrTimeout,
            read_res = stream.read(&mut chunk) => match read_res {
                Ok(0) | Err(_) => return ReadOutcome::EofOrTimeout,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }
    }
}

async fn handle_client(mut stream: TcpStream, ctx: ServerContext) {
    let mut shutdown_rx = ctx.shutdown.subscribe();
    let mut buf = Vec::with_capacity(2048);

    for _ in 0..MAX_KEEPALIVE_REQUESTS {
        let header_end = match read_next_header_block(&mut stream, &mut buf, &mut shutdown_rx).await
        {
            ReadOutcome::Ready(end) => end,
            ReadOutcome::EofOrTimeout => break,
            ReadOutcome::HeadersTooLarge => {
                let _ = write_response(
                    &mut stream,
                    "431 Request Header Fields Too Large",
                    "text/plain; charset=utf-8",
                    b"Request headers too large",
                    false,
                    false,
                    "",
                )
                .await;
                break;
            }
        };

        let header_bytes: Vec<u8> = buf.drain(..header_end).collect();
        let Ok(raw_headers) = std::str::from_utf8(&header_bytes) else {
            let _ = write_response(
                &mut stream,
                "400 Bad Request",
                "text/plain; charset=utf-8",
                b"Invalid request encoding",
                false,
                false,
                "",
            )
            .await;
            break;
        };

        let Some(req) = parse_http_request(raw_headers) else {
            let _ = write_response(
                &mut stream,
                "400 Bad Request",
                "text/plain; charset=utf-8",
                b"Malformed request line",
                false,
                false,
                "",
            )
            .await;
            break;
        };

        if req.method != "GET" && req.method != "HEAD" {
            let _ = write_response(
                &mut stream,
                "405 Method Not Allowed",
                "text/plain; charset=utf-8",
                b"Method not allowed",
                false,
                false,
                "Allow: GET, HEAD\r\n",
            )
            .await;
            break;
        }

        let head_only = req.method == "HEAD";
        let keep_alive = req.keep_alive;

        let res = match req.path {
            "/events" => {
                handle_sse(&mut stream, &ctx, head_only).await;
                break;
            }
            "/status" => {
                let body = (ctx.snapshot_fn)();
                write_response(
                    &mut stream,
                    "200 OK",
                    "application/json; charset=utf-8",
                    body.as_bytes(),
                    head_only,
                    keep_alive,
                    "",
                )
                .await
            }
            "/health" => {
                write_response(
                    &mut stream,
                    "200 OK",
                    "application/json; charset=utf-8",
                    br#"{"ok":true}"#,
                    head_only,
                    keep_alive,
                    "",
                )
                .await
            }
            "/favicon.ico" => write_no_content(&mut stream, keep_alive).await,
            "/" | "/index.html" => {
                write_response(
                    &mut stream,
                    "200 OK",
                    "text/html; charset=utf-8",
                    HELPER_HTML.as_bytes(),
                    head_only,
                    keep_alive,
                    HTML_CSP,
                )
                .await
            }
            _ => {
                write_response(
                    &mut stream,
                    "404 Not Found",
                    "text/plain; charset=utf-8",
                    b"Not Found",
                    head_only,
                    keep_alive,
                    "",
                )
                .await
            }
        };

        if res.is_err() || !keep_alive {
            break;
        }
    }

    let _ = stream.shutdown().await;
}

fn spawn_status_server(listener: TcpListener, ctx: ServerContext) {
    let conn_limit = Arc::new(Semaphore::new(MAX_CONCURRENT_CONNECTIONS));
    let mut shutdown_rx = ctx.shutdown.subscribe();

    tokio::spawn(async move {
        loop {
            tokio::select! {
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
                accepted = listener.accept() => match accepted {
                    Ok((stream, _)) => {
                        let Ok(permit) = Arc::clone(&conn_limit).try_acquire_owned() else {
                            drop(stream);
                            continue;
                        };
                        let client_ctx = ctx.clone();
                        tokio::spawn(async move {
                            let _permit = permit;
                            handle_client(stream, client_ctx).await;
                        });
                    }
                    Err(_) => break,
                }
            }
        }
    });
}

pub async fn ensure_helper_url(app: &AppHandle, state: &AppState) -> Result<String, AppError> {
    let url = state
        .status_server_url
        .get_or_try_init(|| async {
            let listener = bind_helper_listener_from(DEFAULT_HELPER_PORT).await?;
            let addr = listener.local_addr()?;
            let app_arc = Arc::new(app.clone());
            let snapshot_fn: SnapshotFn = Arc::new(move || {
                app_arc
                    .try_state::<AppState>()
                    .and_then(|st| serde_json::to_string(&st.browser_status_snapshot()).ok())
                    .unwrap_or_else(|| "{}".to_string())
            });
            let ctx = ServerContext {
                snapshot_fn,
                notify: Arc::clone(&state.status_notify),
                shutdown: state.status_shutdown.clone(),
            };
            spawn_status_server(listener, ctx);
            Ok::<String, AppError>(format!("http://{addr}/"))
        })
        .await?;

    Ok(url.clone())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use tokio::sync::{Notify, watch};

    use super::{
        HttpRequest, ServerContext, bind_helper_listener_from, parse_http_request,
        spawn_status_server,
    };

    fn test_server(
        snapshot_fn: Arc<dyn Fn() -> String + Send + Sync>,
    ) -> (
        std::net::SocketAddr,
        Arc<Notify>,
        watch::Sender<bool>,
        impl std::future::Future<Output = ()>,
    ) {
        let notify = Arc::new(Notify::new());
        let (shutdown, _) = watch::channel(false);
        let notify_clone = Arc::clone(&notify);
        let shutdown_clone = shutdown.clone();
        let fut = async move {
            let _ = (&notify_clone, &shutdown_clone);
        };
        let std_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        std_listener.set_nonblocking(true).unwrap();
        let addr = std_listener.local_addr().unwrap();
        let listener = tokio::net::TcpListener::from_std(std_listener).unwrap();
        let ctx = ServerContext {
            snapshot_fn,
            notify: Arc::clone(&notify),
            shutdown: shutdown.clone(),
        };
        spawn_status_server(listener, ctx);
        (addr, notify, shutdown, fut)
    }

    async fn read_one_http_response(stream: &mut TcpStream) -> String {
        let mut raw = Vec::new();
        let mut tmp = [0u8; 4096];
        loop {
            let n = tokio::time::timeout(Duration::from_secs(2), stream.read(&mut tmp))
                .await
                .unwrap()
                .unwrap();
            assert!(n > 0);
            raw.extend_from_slice(&tmp[..n]);
            if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                let header_end = pos + 4;
                let headers = String::from_utf8_lossy(&raw[..header_end]).to_string();
                let content_len = headers
                    .lines()
                    .find_map(|line| {
                        let (k, v) = line.split_once(':')?;
                        k.trim()
                            .eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                let is_head_or_204 = headers.starts_with("HTTP/1.1 204");
                if is_head_or_204 || raw.len() >= header_end + content_len {
                    return String::from_utf8_lossy(&raw).to_string();
                }
            }
        }
    }

    #[test]
    fn parse_http_request_should_strip_query_and_detect_keep_alive() {
        assert_eq!(
            parse_http_request("GET /status?t=123 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"),
            Some(HttpRequest {
                method: "GET",
                path: "/status",
                keep_alive: true,
            })
        );
        assert_eq!(
            parse_http_request("GET / HTTP/1.1\r\nConnection: close\r\n\r\n"),
            Some(HttpRequest {
                method: "GET",
                path: "/",
                keep_alive: false,
            })
        );
        assert_eq!(
            parse_http_request("HEAD /health HTTP/1.0\r\n\r\n"),
            Some(HttpRequest {
                method: "HEAD",
                path: "/health",
                keep_alive: false,
            })
        );
    }

    #[tokio::test]
    async fn bind_helper_listener_from_should_increment_when_preferred_port_is_busy() {
        let busy = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let busy_port = busy.local_addr().unwrap().port();
        let listener = bind_helper_listener_from(busy_port).await.unwrap();
        let bound_port = listener.local_addr().unwrap().port();
        assert_ne!(bound_port, busy_port);
        assert!(bound_port > busy_port);
    }

    #[tokio::test]
    async fn status_server_should_reuse_keep_alive_and_handle_routes() {
        let (addr, _notify, shutdown, _) =
            test_server(Arc::new(|| r#"{"state":"idle","active":0}"#.to_string()));
        let mut stream = TcpStream::connect(addr).await.unwrap();

        stream
            .write_all(b"GET /status?t=1 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .await
            .unwrap();
        let r1 = read_one_http_response(&mut stream).await;
        assert!(r1.starts_with("HTTP/1.1 200 OK"));
        assert!(r1.contains(r#"{"state":"idle","active":0}"#));

        stream
            .write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .await
            .unwrap();
        let r2 = read_one_http_response(&mut stream).await;
        assert!(r2.starts_with("HTTP/1.1 200 OK"));
        assert!(r2.contains(r#"{"ok":true}"#));

        stream
            .write_all(b"GET /missing HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .await
            .unwrap();
        let r3 = read_one_http_response(&mut stream).await;
        assert!(r3.starts_with("HTTP/1.1 404 Not Found"));

        stream
            .write_all(b"POST /status HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .await
            .unwrap();
        let r4 = read_one_http_response(&mut stream).await;
        assert!(r4.starts_with("HTTP/1.1 405 Method Not Allowed"));

        let _ = shutdown.send(true);
    }

    #[tokio::test]
    async fn status_server_sse_should_push_initial_and_notified_updates() {
        let count = Arc::new(AtomicUsize::new(0));
        let count_fn = Arc::clone(&count);
        let (addr, notify, shutdown, _) = test_server(Arc::new(move || {
            format!(r#"{{"seq":{}}}"#, count_fn.load(Ordering::SeqCst))
        }));

        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream
            .write_all(b"GET /events HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .await
            .unwrap();

        let mut buf = [0u8; 2048];
        let mut received = String::new();
        for _ in 0..4 {
            let n = tokio::time::timeout(Duration::from_secs(2), stream.read(&mut buf))
                .await
                .unwrap()
                .unwrap();
            received.push_str(&String::from_utf8_lossy(&buf[..n]));
            if received.contains(r#"data: {"seq":0}"#) {
                break;
            }
        }
        assert!(received.contains("text/event-stream"));
        assert!(received.contains(r#"data: {"seq":0}"#));

        count.store(1, Ordering::SeqCst);
        notify.notify_waiters();

        let n = tokio::time::timeout(Duration::from_secs(2), stream.read(&mut buf))
            .await
            .unwrap()
            .unwrap();
        let second = String::from_utf8_lossy(&buf[..n]);
        assert!(second.contains(r#"data: {"seq":1}"#));

        let _ = shutdown.send(true);
    }
}
