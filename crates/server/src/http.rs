//! The page, served plain: the built `crates/client/dist` (ci/client.sh), and `/server.json` telling
//! it where the game listens and the certificate hash to pin. Plain HTTP on
//! localhost is a secure context, which WebTransport needs.
//!
//! In production nginx on the game box stands in front with the real
//! certificate (`ops/game-elopros-oneshot.nginx.conf`) and the page is on
//! elopros.com: `server.json` names the public address and no hash (the
//! browser checks a CA's certificate itself), and answers the page's origin
//! (`--allow-origin`) for CORS. `/health` says the process is up, `/ready`
//! whether it takes players (503 while it drains), `/health.json` what the
//! server counted since it started (`health.rs`); `POST /bugs` takes a
//! player's report (`bugs.rs`, with `--bugs`); `/k/` is kills' links
//! (`moments.rs`, with `--moments`).

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

pub async fn serve(
    at: SocketAddr,
    dir: PathBuf,
    game: SocketAddr,
    hash: Option<[u8; 32]>,
    ctx: std::sync::Arc<crate::Ctx>,
) -> Result<SocketAddr, String> {
    let listener = TcpListener::bind(at).await.map_err(|e| format!("http {at}: {e}"))?;
    let local = listener.local_addr().map_err(|e| e.to_string())?;
    tokio::spawn(async move {
        while let Ok((sock, _)) = listener.accept().await {
            let dir = dir.clone();
            let ctx = ctx.clone();
            tokio::spawn(async move {
                let _ = handle(sock, &dir, game, hash, &ctx).await;
            });
        }
    });
    Ok(local)
}

fn mime(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript",
        "css" => "text/css",
        "json" => "application/json",
        "wasm" => "application/wasm",
        "glb" => "model/gltf-binary",
        "ktx2" => "image/ktx2",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "ogg" => "audio/ogg",
        "svg" => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

async fn handle(
    mut sock: TcpStream,
    dir: &Path,
    game: SocketAddr,
    hash: Option<[u8; 32]>,
    ctx: &crate::Ctx,
) -> std::io::Result<()> {
    let mut req = vec![0u8; 8192];
    let n = sock.read(&mut req).await?;
    let text = String::from_utf8_lossy(&req[..n]);
    let mut lines = text.lines();
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or("/"));
    let header = |name: &str| {
        text.lines()
            .skip(1)
            .take_while(|l| !l.is_empty())
            .find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case(name)))
            .map(|(_, v)| v.trim().to_string())
    };
    let host = header("host")
        .map(|h| h.rsplit_once(':').map_or(h.as_str(), |(h, _)| h).to_string())
        .unwrap_or_else(|| "127.0.0.1".into());
    // A page on an origin we were told to answer may read what we say.
    let cors = header("origin").filter(|o| ctx.allow_origins.iter().any(|a| a == o));
    let cors = cors.as_deref();
    let path = target.split('?').next().unwrap_or("/");
    // (A map's picture for a link's card is the page's own file.)
    if let Some(rest) = path.strip_prefix("/k/").filter(|r| !r.ends_with(".jpg")) {
        let query = target.split_once('?').map_or("", |(_, q)| q);
        return kill(&mut sock, ctx, method, rest, query).await;
    }
    if method == "OPTIONS" && cors.is_some() {
        return reply_cors(&mut sock, 204, "text/plain", b"", cors).await;
    }
    let take = match path {
        "/bugs" => ctx.bugs.as_ref().map(|_| crate::bugs::BODY_MAX),
        "/visit" => Some(crate::visits::BODY_MAX),
        _ => None,
    };
    if method == "POST" && (path == "/bugs" || path == "/visit") {
        let Some(max) = take else {
            return reply(&mut sock, 404, "text/plain", b"not taken here").await;
        };
        // Behind nginx every peer is loopback: then its X-Real-IP says who.
        let peer = sock.peer_addr().map(|a| a.ip()).unwrap_or([0u8; 4].into());
        let from = if peer.is_loopback() {
            header("x-real-ip").and_then(|v| v.parse().ok()).unwrap_or(peer)
        } else {
            peer
        };
        let len = header("content-length");
        let body = match read_body(&mut sock, &req[..n], len.as_deref(), max).await {
            Ok(b) => b,
            Err((code, said)) => return reply_cors(&mut sock, code, "text/plain", said, cors).await,
        };
        let (unix_s, now) = (crate::auth::now_unix(), std::time::Instant::now());
        let kept = match (path, &ctx.bugs, &ctx.visits) {
            ("/bugs", Some(b), _) => b.keep(from, &body, unix_s, now),
            ("/visit", _, Some(v)) => v.note(from, &body, unix_s, now),
            // Counted nowhere: the page needn't know.
            _ => Ok(()),
        };
        let (code, said): (u16, &[u8]) = match kept {
            Ok(()) => (204, b""),
            Err(crate::bugs::No::Bad) => (400, b"not a report"),
            Err(crate::bugs::No::Busy) => (429, b"too many: later"),
            Err(crate::bugs::No::Full) => (503, b"full today"),
        };
        return reply_cors(&mut sock, code, "text/plain", said, cors).await;
    }
    if method != "GET" {
        return reply(&mut sock, 405, "text/plain", b"GET only").await;
    }
    if path == "/server.json" {
        let live = match &ctx.live_file {
            Some(f) => tokio::fs::read_to_string(f).await.ok().and_then(|s| live_addr(&s)),
            None => None,
        };
        let body = server_json(ctx, &host, game, hash, live.as_deref());
        return reply_cors(&mut sock, 200, "application/json", body.as_bytes(), cors).await;
    }
    if path == "/nonce" {
        // For a pass: the page asks Elo Pros to sign this, once.
        let body = format!("{{\"nonce\":\"{}\",\"game\":\"{}\"}}", ctx.nonces.issue(), ctx.slug);
        return reply_cors(&mut sock, 200, "application/json", body.as_bytes(), cors).await;
    }
    if path == "/online.json" || path == "/status.json" {
        // Who plays, for Elo Pros (`online`): this slot and the others.
        // The roster names every wallet playing; with `--roster-key` only
        // a reader that gives it (Elo Pros' poller) is told.
        if path == "/online.json" {
            if let Some(k) = &ctx.roster_key {
                if header("x-roster-key").as_deref() != Some(k.as_str()) {
                    return reply_cors(&mut sock, 403, "text/plain", b"a roster key", cors).await;
                }
            }
        }
        let slot = merged(ctx).await;
        let body = if path == "/online.json" {
            crate::online::online_json(&slot, &ctx.slug)
        } else {
            crate::online::status_json(&slot, ctx.gate.capacity, proto::PROTO_VER)
        };
        return reply_cors(&mut sock, 200, "application/json", body.as_bytes(), cors).await;
    }
    if path == "/health" {
        return reply(&mut sock, 200, "text/plain", b"ok").await;
    }
    if path == "/health.json" {
        // Everything counted since start (`health.rs`); one line of numbers.
        // (`/status.json` is the Elo Pros server-list row, `online.rs`.)
        let body = crate::health::json(ctx.now(), &ctx.health.read(&ctx.counts));
        return reply_cors(&mut sock, 200, "application/json", body.as_bytes(), cors).await;
    }
    if path == "/ready" {
        use std::sync::atomic::Ordering::Relaxed;
        let draining = ctx.draining.load(Relaxed);
        // And what the session writers counted since start (outlet.rs):
        // snapshots dropped or too big for the path, sessions cut behind.
        let n = &ctx.counts;
        let body = format!(
            "{{\"ready\":{},\"proto\":{},\"players\":{},\"capacity\":{},\"rooms\":{},\
             \"snapshots_dropped\":{},\"snapshots_oversize\":{},\"cut_behind\":{}}}",
            !draining,
            proto::PROTO_VER,
            ctx.gate.players(),
            ctx.gate.capacity,
            ctx.rooms.load(Relaxed),
            n.datagrams_dropped.load(Relaxed),
            n.datagrams_oversize.load(Relaxed),
            n.stream_overflows.load(Relaxed),
        );
        let code = if draining { 503 } else { 200 };
        return reply_cors(&mut sock, code, "application/json", body.as_bytes(), cors).await;
    }
    let rel = path.trim_start_matches('/');
    if rel.split('/').any(|s| s == ".." || s.starts_with('.')) {
        return reply(&mut sock, 404, "text/plain", b"not found").await;
    }
    let mut file = dir.join(if rel.is_empty() { "index.html" } else { rel });
    if file.is_dir() {
        file = file.join("index.html");
    }
    match tokio::fs::read(&file).await {
        Ok(body) => reply(&mut sock, 200, mime(&file), &body).await,
        // A page served from here finds the game here (`origin.json` is what
        // a published page is given to find the game box).
        Err(_) if path == "/origin.json" => reply(&mut sock, 200, "application/json", b"{}").await,
        Err(_) => reply(&mut sock, 404, "text/plain", b"not found").await,
    }
}

/// An answer under `/k/`: for any page to read, in any state.
async fn kill(sock: &mut TcpStream, ctx: &crate::Ctx, method: &str, rest: &str, query: &str) -> std::io::Result<()> {
    use crate::moments::Answer;
    let a = match (&ctx.moments, method) {
        (_, m) if m != "GET" && m != "HEAD" => Answer::text(405, "GET only"),
        (Some(m), _) => m.answer(rest, query).await,
        (None, _) => Answer::text(404, "not kept here"),
    };
    let cache = if a.keep { "public, max-age=86400" } else { "no-store" };
    let more = format!("Cache-Control: {cache}\r\nAccess-Control-Allow-Origin: *\r\nX-Robots-Tag: noindex\r\n");
    send(sock, a.code, a.kind, &a.body, &more, method != "HEAD").await
}

/// A posted body of the length its head (`len`) says, `max` at most: what
/// came with the head in `got`, and the rest off the socket. Else the code
/// and the word it is turned away with.
async fn read_body(
    sock: &mut TcpStream,
    got: &[u8],
    len: Option<&str>,
    max: usize,
) -> Result<Vec<u8>, (u16, &'static [u8])> {
    let len: usize = match len.map(|v| v.parse()) {
        Some(Ok(n)) if n <= max => n,
        Some(Ok(_)) => return Err((413, b"too big")),
        _ => return Err((400, b"length")),
    };
    let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Err((400, b"head"));
    };
    let mut body = got[at + 4..].to_vec();
    let read = async {
        let mut more = [0u8; 4096];
        while body.len() < len {
            let k = sock.read(&mut more).await?;
            if k == 0 {
                break;
            }
            body.extend_from_slice(&more[..k]);
        }
        Ok::<_, std::io::Error>(())
    };
    let late = tokio::time::timeout(std::time::Duration::from_secs(5), read)
        .await
        .is_err();
    if late || body.len() < len {
        return Err((400, b"short"));
    }
    body.truncate(len);
    Ok(body)
}

/// This slot's roster and every other slot's fresh file in the roster dir.
async fn merged(ctx: &crate::Ctx) -> crate::online::Slot {
    let own = ctx.roster.lock().map(|r| r.clone()).unwrap_or_default();
    let mut others = Vec::new();
    if let Some(dir) = &ctx.roster_dir {
        if let Ok(mut d) = tokio::fs::read_dir(dir).await {
            while let Ok(Some(e)) = d.next_entry().await {
                let name = e.file_name().to_string_lossy().to_string();
                if name == ctx.roster_file || !name.starts_with("online-") || !name.ends_with(".json") {
                    continue;
                }
                let doc = tokio::fs::read(e.path()).await.ok();
                if let Some(s) = doc
                    .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                    .and_then(|v| crate::online::Slot::from_json(&v))
                {
                    others.push(s);
                }
            }
        }
    }
    crate::online::merge(&own, &others, crate::auth::now_unix())
}

/// Where the page connects: the live slot's address (`live`, read from
/// `--live-file`), else the public address if we were given one (the game
/// box behind its own name), else the host the page asked on at the bound
/// port; the certificate's hash only when it is ours to pin; the next match
/// night (`night`); and where kills' links live, while they are offered.
pub fn server_json(
    ctx: &crate::Ctx,
    host: &str,
    game: SocketAddr,
    hash: Option<[u8; 32]>,
    live: Option<&str>,
) -> String {
    let addr = live
        .map(str::to_string)
        .or_else(|| ctx.public_addr.clone())
        .unwrap_or_else(|| format!("{host}:{}", game.port()));
    let addr = spread(ctx, &addr);
    let hash = hash.map_or("null".to_string(), |h| format!("\"{}\"", crate::hex(&h)));
    // Its characters are checked as the server starts.
    let links = ctx
        .moments
        .as_ref()
        .and_then(|m| Some(format!(",\"links\":\"{}\"", m.offer()?)));
    let links = links.unwrap_or_default();
    format!(
        "{{\"addr\":\"{addr}\",\"hash\":{hash},\"game\":\"{}\",\"signin\":{},\"proto\":{},\"domain\":\"{}\",\"night\":{}{links}}}",
        ctx.slug,
        ctx.elo_pubkey.is_some(),
        proto::PROTO_VER,
        // The name a launcher's sign-in is for (`auth::verify_launcher`).
        ctx.domains.first().map_or("", String::as_str),
        ctx.night().map_or_else(|| "null".into(), |n| n.json())
    )
}

/// One of the endpoints of the slot `addr` names, in turn: ours as bound,
/// or the other slot's by the same flags (`net::ports`).
fn spread(ctx: &crate::Ctx, addr: &str) -> String {
    let Some((host, port)) = addr
        .rsplit_once(':')
        .and_then(|(h, p)| Some((h, p.parse::<u16>().ok()?)))
    else {
        return addr.to_string();
    };
    let (n, step) = ctx.endpoints;
    let ports = if ctx.ports.first() == Some(&port) {
        ctx.ports.clone()
    } else {
        crate::net::ports(port, n, step)
    };
    if ports.len() <= 1 {
        return addr.to_string();
    }
    let k = ctx.next_port.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{host}:{}", ports[k % ports.len()])
}

/// A live file's `host:port`, if that's what it holds (it is written by
/// `ci/deploy_server.sh`; anything else is ignored, never sent on).
pub fn live_addr(s: &str) -> Option<String> {
    let s = s.trim();
    let (host, port) = s.rsplit_once(':')?;
    let host_ok = !host.is_empty()
        && host.len() <= 253
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    (host_ok && port.parse::<u16>().is_ok_and(|p| p > 0)).then(|| s.to_string())
}

async fn reply(sock: &mut TcpStream, code: u16, kind: &str, body: &[u8]) -> std::io::Result<()> {
    reply_cors(sock, code, kind, body, None).await
}

async fn reply_cors(
    sock: &mut TcpStream,
    code: u16,
    kind: &str,
    body: &[u8],
    cors: Option<&str>,
) -> std::io::Result<()> {
    let cors = cors.map_or(String::new(), |o| {
        format!("Access-Control-Allow-Origin: {o}\r\nVary: Origin\r\nAccess-Control-Allow-Methods: GET, POST\r\n")
    });
    send(
        sock,
        code,
        kind,
        body,
        &format!("Cache-Control: no-cache\r\n{cors}"),
        true,
    )
    .await
}

/// The answer with the headers `more`; without `whole`, its head alone.
async fn send(
    sock: &mut TcpStream,
    code: u16,
    kind: &str,
    body: &[u8],
    more: &str,
    whole: bool,
) -> std::io::Result<()> {
    let status = match code {
        200 => "OK",
        202 => "Accepted",
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        413 => "Payload Too Large",
        429 => "Too Many Requests",
        503 => "Service Unavailable",
        _ => "Method Not Allowed",
    };
    let head = format!(
        "HTTP/1.1 {code} {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n{more}Connection: close\r\n\r\n",
        body.len()
    );
    sock.write_all(head.as_bytes()).await?;
    if whole {
        sock.write_all(body).await?;
    }
    sock.flush().await
}
