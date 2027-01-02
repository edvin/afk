//! Sessions in a browser: a small web server on this machine, one WebSocket per open terminal, with nothing between it
//! and the keeper. Whatever says or does anything needs the machine's key (~/.config/afk/key). The page keeps it in its own
//! storage and sends it along; it's no cookie, which a browser would give to every other port of this address too.

use crate::{client::{self, New}, keeper::{frame, read_frame}, keys, spec::*, sys, wire::{self, Tls, Wire}};
use serde_json::{json, Value};
use std::{
    collections::HashMap, fs, io::{self, BufRead, BufReader, Read, Write}, net::{IpAddr, TcpListener, TcpStream, ToSocketAddrs},
    sync::{Arc, Mutex}, thread, time::{Duration, Instant},
};
use tungstenite::{protocol::{Role, WebSocketConfig}, Message, WebSocket};

pub fn key() -> Res<String> { a_key(false) }

/// `new`: another one, so browsers signed in with the old one aren't any more.
pub fn a_key(new: bool) -> Res<String> {
    let p = home().join(".config/afk/key");
    if !new { if let Ok(k) = fs::read_to_string(&p) { if k.trim().len() >= 32 { return Ok(k.trim().into()) } } }
    fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
    let k = random_hex(24);
    sys::private(fs::OpenOptions::new().create(true).truncate(true).write(true)).open(&p).and_then(|mut f| f.write_all(k.as_bytes())).map_err(|e| format!("{}: {e}", p.display()))?;
    Ok(k)
}

fn tickets() -> Res<std::path::PathBuf> {
    let d = run_dir()?.join("tickets");
    fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    Ok(d)
}

/// A link that signs one browser in, once, within a minute: the address of the running server with a ticket on it.
pub fn ticket() -> Res<String> {
    let at = running(false)?;
    let t = random_hex(24);
    sys::private(fs::OpenOptions::new().create_new(true).write(true)).open(tickets()?.join(&t)).and_then(|mut f| f.write_all(now().to_string().as_bytes())).map_err(|e| e.to_string())?;
    Ok(format!("{at}/#ticket={t}"))
}

fn by() -> Res<std::path::PathBuf> { Ok(run_dir()?.join("served-by")) }

/// The address of the running server. `keys`: one that has the page to put in a key.
pub fn running(keys: bool) -> Res<String> {
    let at = served().ok_or("The sessions here aren't served to browsers (`afk serve`).")?;
    let a = at.split_once("://").map_or(at.as_str(), |(_, a)| a);
    if !a.to_socket_addrs().is_ok_and(|mut l| l.any(|a| TcpStream::connect_timeout(&a, Duration::from_secs(2)).is_ok())) { return Err("The web server isn't running (`afk serve`).".into()) }
    // One from before there was such a page left no word of itself.
    if keys && fs::read_to_string(by()?).is_ok_and(|b| b.trim() == at) { return Ok(at) }
    if keys { return Err("The web server here is an older afk's: start it again (`afk serve`).".into()) }
    Ok(at)
}

/// Where the sessions are served, or were last.
pub fn served() -> Option<String> {
    let at = fs::read_to_string(run_dir().ok()?.join("served")).ok()?.trim().to_string();
    // One from before HTTPS wrote the address alone.
    Some(if at.contains("://") { at } else { format!("http://{at}") })
}

fn redeem(t: &str) -> bool {
    if t.len() != 48 || !t.bytes().all(|b| b.is_ascii_hexdigit()) { return false }
    let Ok(d) = tickets() else { return false };
    let ok = fs::read_to_string(d.join(t)).ok().and_then(|s| s.parse::<u64>().ok()).is_some_and(|at| now().saturating_sub(at) <= 60);
    // Whoever takes the file away has it: once only.
    let ok = fs::remove_file(d.join(t)).is_ok() && ok;
    for e in fs::read_dir(d).into_iter().flatten().flatten() { if e.metadata().and_then(|m| m.modified()).is_ok_and(|m| m.elapsed().is_ok_and(|e| e > Duration::from_secs(120))) { let _ = fs::remove_file(e.path()); } }
    ok
}

/// Whether it can be served there: an address with a port, and a certificate where it takes one.
pub fn can(a: &str) -> Res<()> {
    if !a.rsplit_once(':').is_some_and(|(h, p)| !h.is_empty() && p.parse::<u16>().is_ok()) || a.contains(|c: char| c.is_whitespace() || c == '"') { return Err(format!("{a} isn't an address with a port, like 127.0.0.1:7420")) }
    Tls::of(a).map(|_| ())
}

/// Served for as long as the machine is on: when it can't be (its address is in use, or the network isn't there yet), tried again.
#[cfg(windows)]
pub fn kept(addr: &str) -> ! {
    let mut said = String::new();
    loop {
        if let Err(e) = main(addr) { if e != said { eprintln!("{e}. Trying again every 5 seconds."); said = e } }
        thread::sleep(Duration::from_secs(5));
    }
}

pub fn main(addr: &str) -> Res<()> {
    std::env::set_var("AFK_SERVE", "1");
    crate::kept::restore_and_say(true);
    let k = key()?;
    let tls = Arc::new(Tls::of(addr)?);
    let l = TcpListener::bind(addr).map_err(|e| format!("{addr}: {e}"))?;
    let port = l.local_addr().map_err(|e| e.to_string())?.port();
    let at = wire::url(&format!("{}:{port}", addr.rsplit_once(':').map_or(addr, |(h, _)| h)));
    fs::write(run_dir()?.join("served"), &at).map_err(|e| e.to_string())?;
    fs::write(by()?, &at).map_err(|e| e.to_string())?;
    println!("afk is at {at} (`afk key` gives the link that signs a browser in)");
    sys::many_files();
    let door = Door::default();
    for s in l.incoming() {
        // Out of files, most likely: some will be closed soon.
        let Ok(s) = s else { thread::sleep(Duration::from_millis(100)); continue };
        let Some(wait) = s.peer_addr().ok().and_then(|a| door.enter(a.ip())) else { continue };
        let (k, tls) = (k.clone(), tls.clone());
        let _ = thread::Builder::new().spawn(move || { let _ = handle(s, (*tls).as_ref(), &k, wait); });
    }
    Ok(())
}

/// Those who haven't shown the key yet: only so many at once, and only so many from one address, so they can't keep others out.
#[derive(Default, Clone)]
struct Door(Arc<Mutex<HashMap<IpAddr, usize>>>);
struct Waiting(Door, IpAddr);
impl Door {
    fn enter(&self, ip: IpAddr) -> Option<Waiting> {
        let mut m = self.0.lock().unwrap();
        if m.values().sum::<usize>() >= 128 || m.get(&ip).is_some_and(|n| *n >= 32) { return None }
        *m.entry(ip).or_default() += 1;
        Some(Waiting(self.clone(), ip))
    }
}
impl Drop for Waiting {
    fn drop(&mut self) {
        let mut m = self.0.0.lock().unwrap();
        if let Some(n) = m.get_mut(&self.1) { *n -= 1; if *n == 0 { m.remove(&self.1); } }
    }
}

struct Req { method: String, path: String, query: String, head: Vec<(String, String)>, body: Vec<u8> }
impl Req {
    fn h(&self, n: &str) -> &str { self.head.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str()).unwrap_or("") }
    /// It carries the key: as a header, or for a WebSocket, whose headers a page can't set, among its protocols.
    fn knows(&self, key: &str) -> bool {
        self.h("authorization").strip_prefix("Bearer ").is_some_and(|k| same(k, key)) || self.h("sec-websocket-protocol").split(',').any(|k| same(k.trim(), key))
    }
    fn q(&self, n: &str) -> Option<&str> { self.query.split('&').filter_map(|p| p.split_once('=')).find(|(k, _)| *k == n).map(|(_, v)| v) }
}

fn read(r: &mut BufReader<Wire>, key: &str) -> io::Result<Option<Req>> {
    let mut lim = r.take(32 << 10);
    let mut line = String::new();
    if lim.read_line(&mut line)? == 0 { return Ok(None) }
    let mut p = line.split_whitespace();
    let (method, url) = (p.next().unwrap_or("").to_string(), p.next().unwrap_or("/").to_string());
    let (path, query) = url.split_once('?').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((url, String::new()));
    let mut head = vec![];
    loop {
        let mut l = String::new();
        if lim.read_line(&mut l)? == 0 { return Err(io::ErrorKind::UnexpectedEof.into()) }
        if l.trim().is_empty() { break }
        if let Some((k, v)) = l.split_once(':') { head.push((k.trim().to_lowercase(), v.trim().to_string())) }
    }
    let mut q = Req { method, path, query, head, body: vec![] };
    let n: usize = q.h("content-length").parse().unwrap_or(0);
    if n > if q.knows(key) { 1 << 20 } else { 1 << 10 } { return Err(io::Error::other("too long")) }
    q.body = vec![0; n];
    r.read_exact(&mut q.body)?;
    Ok(Some(q))
}

fn same(a: &str, b: &str) -> bool { a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |x, (p, q)| x | (p ^ q)) == 0 }

/// The host asked for is an address or this machine's own name: not a name someone pointed here.
fn host_ok(h: &str) -> bool {
    let n = h.rsplit_once(':').map(|(a, _)| a).unwrap_or(h).trim_matches(['[', ']']);
    n == "localhost" || n.parse::<IpAddr>().is_ok() || config().is_ok_and(|c| c.hosts.iter().any(|(k, v)| k == n || v.rsplit('@').next() == Some(n)))
}

/// On the page to put in a key, which gives it to other machines too. It has nothing else in it, and no key of a machine's.
const OTHERS: &str = "X-Afk-Page: key\r\n";

fn reply(r: &mut BufReader<Wire>, code: &str, kind: &str, extra: &str, body: &[u8]) -> io::Result<()> {
    let s = r.get_mut();
    s.write_all(format!("HTTP/1.1 {code}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'self'; style-src 'self' 'unsafe-inline'; connect-src {}; img-src 'self' data:\r\n{extra}\r\n", body.len(), if extra.contains(OTHERS) { "'self' https: http://127.0.0.1:*" } else { "'self' ws: wss:" }).as_bytes())?;
    s.write_all(body)?;
    s.flush()
}

fn handle(s: TcpStream, tls: Option<&Tls>, key: &str, waiting: Waiting) -> io::Result<()> {
    s.set_nodelay(true)?;
    s.set_write_timeout(Some(Duration::from_secs(20)))?;
    let mut _waiting = Some(waiting);
    let mut r = BufReader::new(Wire::new(s, tls, Instant::now() + Duration::from_secs(5))?);
    while let Some(q) = read(&mut r, key)? {
        let html = "text/html; charset=utf-8";
        // With a certificate, a browser has made sure of the name.
        if tls.is_none() && !host_ok(q.h("host")) { return reply(&mut r, "421 Misdirected Request", "text/plain", "", b"Open this by its address.\n") }
        let js = "text/javascript; charset=utf-8";
        // The page itself holds nothing, and is there to take the key from the link it's opened by. Older ones kept the key in a cookie.
        let page: Option<(&str, &str, &[u8])> = match q.path.as_str() {
            "/" => Some((html, "Cache-Control: no-store\r\nSet-Cookie: afk=; Path=/; Max-Age=0\r\n", include_bytes!("../web/index.html"))),
            "/app.js" => Some((js, "Cache-Control: no-store\r\n", include_bytes!("../web/app.js"))),
            "/key" => Some((html, "Cache-Control: no-store\r\nX-Afk-Page: key\r\n", include_bytes!("../web/key.html"))),
            "/key.js" => Some((js, "Cache-Control: no-store\r\n", include_bytes!("../web/key.js"))),
            "/xterm.js" => Some((js, "Cache-Control: max-age=86400\r\n", include_bytes!("../web/vendor/xterm.js"))),
            "/xterm.css" => Some(("text/css", "Cache-Control: max-age=86400\r\n", include_bytes!("../web/vendor/xterm.css"))),
            "/unicode.js" => Some((js, "Cache-Control: max-age=86400\r\n", include_bytes!("../web/vendor/addon-unicode11.js"))),
            "/fit.js" => Some((js, "Cache-Control: max-age=86400\r\n", include_bytes!("../web/vendor/addon-fit.js"))),
            "/webgl.js" => Some((js, "Cache-Control: max-age=86400\r\n", include_bytes!("../web/vendor/addon-webgl.js"))),
            _ => None,
        };
        if let Some((kind, extra, body)) = page.filter(|_| q.method == "GET") { reply(&mut r, "200 OK", kind, extra, body)?; continue }
        // Asked by that page, also by another machine's: what it may do is all in the link it was opened by.
        if q.method == "POST" && (q.path == "/api/key-for" || q.path == "/api/key-put") {
            let b = serde_json::from_slice::<Value>(&q.body).unwrap_or_default();
            let (code, a) = match keys::by_ticket(&b, q.path == "/api/key-put") { Some(Ok(v)) => ("200 OK", v), Some(Err(e)) => ("400 Bad Request", json!({ "error": e })), None => ("403 Forbidden", json!({ "error": "This link has been used, or is more than 15 minutes old." })) };
            return reply(&mut r, code, "application/json", "Cache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n", a.to_string().as_bytes())
        }
        let origin = q.h("origin");
        if !(origin.is_empty() || origin == format!("{}://{}", if tls.is_some() { "https" } else { "http" }, q.h("host"))) { return reply(&mut r, "403 Forbidden", "text/plain", "", b"Not from this page.\n") }
        if q.path == "/api/redeem" && q.method == "POST" {
            let t = serde_json::from_slice::<Value>(&q.body).unwrap_or_default();
            if redeem(t["ticket"].as_str().unwrap_or("")) { reply(&mut r, "200 OK", "application/json", "Cache-Control: no-store\r\n", json!({ "key": key }).to_string().as_bytes())?; continue }
        }
        if !q.knows(key) { return reply(&mut r, "403 Forbidden", "text/plain", "", b"This needs the key (`afk key`).\n") }
        _waiting = None;
        r.get_mut().until(Instant::now() + Duration::from_secs(60));
        if let Some(name) = q.path.strip_prefix("/ws/") {
            let accept = tungstenite::handshake::derive_accept_key(q.h("sec-websocket-key").as_bytes());
            let c = match client::connect(name) { Ok(c) => c, Err(e) => return reply(&mut r, "404 Not Found", "text/plain", "", e.as_bytes()) };
            let mut s = r.into_inner();
            s.write_all(format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n{}\r\n", if q.h("sec-websocket-protocol").split(',').any(|p| p.trim() == "afk") { "Sec-WebSocket-Protocol: afk\r\n" } else { "" }).as_bytes())?;
            s.flush()?;
            s.no_waiting()?;
            return bridge(s, c, &q);
        }
        if q.method == "POST" {
            let a = serde_json::from_slice(&q.body).map_err(|e| e.to_string()).and_then(|b| act(&q.path, &b));
            let (code, a) = match a { Ok(v) => ("200 OK", v), Err(e) => ("400 Bad Request", json!({ "error": e })) };
            reply(&mut r, code, "application/json", "Cache-Control: no-store\r\n", a.to_string().as_bytes())?;
            continue;
        }
        match q.path.as_str() {
            "/api/ls" => {
                let l = client::list().map(|l| json!({ "host": hostname(), "home": home().to_string_lossy(), "linux": sys::LIMITS, "asks": sys::ASKS, "accounts": { "claude": crate::accounts::names("claude")[1..], "codex": crate::accounts::names("codex")[1..] }, "sessions": l })).unwrap_or_else(|e| json!({ "error": e }));
                reply(&mut r, "200 OK", "application/json", "Cache-Control: no-store\r\n", l.to_string().as_bytes())?
            }
            "/api/accounts" => {
                let l = crate::accounts::full(crate::accounts::list(&crate::accounts::KINDS));
                reply(&mut r, "200 OK", "application/json", "Cache-Control: no-store\r\n", json!({ "accounts": l }).to_string().as_bytes())?
            }
            "/api/wt" => reply(&mut r, "200 OK", "application/json", "Cache-Control: no-store\r\n", json!({ "worktrees": crate::worktrees::list(&crate::places(), q.q("size").is_some()) }).to_string().as_bytes())?,
            _ => reply(&mut r, "404 Not Found", "text/plain", "", b"Nothing here.\n")?,
        }
    }
    Ok(())
}

pub fn hostname() -> String { sys::hostname().split('.').next().unwrap_or("").to_string() }

fn act(path: &str, b: &Value) -> Res<Value> {
    let s = |k: &str| b[k].as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    match path {
        "/api/new" => {
            let kind = s("kind").unwrap_or_else(|| "shell".into());
            if !crate::agents::KINDS.contains(&kind.as_str()) { return Err("unknown kind".into()) }
            let memory = s("memory").map(|m| crate::bytes(&m)).transpose()?;
            let n = client::new(New { name: s("name"), kind, cwd: Some(s("cwd").unwrap_or_else(|| "~".into())), account: s("account"), model: s("model"), memory, yolo: b["yolo"] == true, autoremove: false, resume: None, prompt: s("prompt"), helper: false, worktree: b["worktree"] == true, boot: false, args: vec![] })?;
            Ok(json!({ "name": n.name, "id": n.id }))
        }
        "/api/rm" => {
            let n = s("name").ok_or("which?")?;
            let w = crate::worktrees_of(&n);
            client::remove(&n)?;
            Ok(json!({ "ok": true, "said": if b["worktrees"] == true { crate::clear(&w) } else { vec![] } }))
        }
        "/api/ps" => client::procs(&s("name").ok_or("which?")?).map(|p| json!({ "processes": p })),
        "/api/kill" => client::kill_in(&s("name").ok_or("which?")?, b["pid"].as_i64().and_then(|p| i32::try_from(p).ok()).ok_or("which process?")?, b["started"].as_u64(), b["force"] == true).map(|(said, gone)| json!({ "ok": true, "said": said, "gone": gone })),
        "/api/of" => Ok(json!({ "worktrees": crate::worktrees_of(&s("name").ok_or("which?")?) })),
        "/api/resume" | "/api/shell" => client::ask(&s("name").ok_or("which?")?, json!({ "op": &path[5..] })),
        "/api/move" => {
            let to = s("account").ok_or("which account?")?;
            if let Some(from) = s("from") {
                let r = crate::accounts::move_all(&s("kind").ok_or("whose?")?, &from, &to, false)?;
                return Ok(json!({ "ok": true, "went": r.into_iter().map(|(n, r)| match r { Ok(t) => json!({ "name": n, "said": t }), Err(e) => json!({ "name": n, "error": e }) }).collect::<Vec<_>>() }))
            }
            client::ask(&s("name").ok_or("which?")?, json!({ "op": "move", "account": to, "force": b["force"] == true }))
        }
        "/api/sign-in" => match s("id") {
            Some(id) if b["cancel"] == true => crate::accounts::call_off(&id).map(|i| json!(i)),
            Some(id) => match s("code") { Some(c) => crate::accounts::give_code(&id, &c), None => crate::accounts::signing_in(&id) }.map(|i| json!(i)),
            None => {
                let n = crate::accounts::sign_in(&s("kind").unwrap_or_default(), &s("account").unwrap_or_default(), b["far"] == true)?;
                crate::accounts::signing_in_soon(&n.id, "", 15).map(|i| json!(i))
            }
        },
        "/api/key" => keys::put(&s("kind").unwrap_or_default(), &s("account").unwrap_or_default(), &s("key").unwrap_or_default(), b["again"] == true).map(|p| json!(p)),
        "/api/account-rm" => crate::accounts::remove(&s("kind").unwrap_or_default(), &s("account").ok_or("which account?")?).map(|_| json!({ "ok": true })),
        "/api/wt-rm" => crate::worktrees::remove(&s("path").ok_or("which?")?, &crate::places()).map(|p| json!({ "removed": p })),
        _ => Err("unknown request".into()),
    }
}

/// The browser's WebSocket and the keeper's socket, joined. While the browser is behind, nothing more is read from the
/// keeper, which then skips ahead to the screen as it is.
fn bridge(s: Wire, mut c: sys::Conn, q: &Req) -> io::Result<()> {
    let n = |k: &str, d: u16| q.q(k).and_then(|v| v.parse::<u16>().ok()).unwrap_or(d);
    c.write_all(format!("{}\n", json!({ "op": "attach", "browser": true, "cols": n("cols", 120), "rows": n("rows", 40) })).as_bytes())?;
    let (tfd, cfd) = (sys::fd(s.socket()), sys::fd(&c));
    let mut ws = WebSocket::from_raw_socket(s, Role::Server, Some(WebSocketConfig::default().max_message_size(Some(8 << 20)).write_buffer_size(0)));
    let mut rd = BufReader::with_capacity(1 << 17, c.try_clone()?);
    let (mut behind, mut heard, mut pinged) = (false, Instant::now(), Instant::now());
    let blocked = |e: &tungstenite::Error| matches!(e, tungstenite::Error::Io(e) if e.kind() == io::ErrorKind::WouldBlock);
    loop {
        if behind { match ws.flush() { Ok(()) => behind = false, Err(e) if blocked(&e) => {} Err(_) => break } }
        if behind || rd.buffer().is_empty() {
            let [from_browser, from_keeper] = sys::ready([(tfd, true, behind), (cfd, !behind, false)], 10_000).unwrap_or_default();
            if from_browser {
                loop {
                    match ws.read() {
                        Ok(Message::Binary(b)) => { heard = Instant::now(); c.write_all(&frame(b'i', &b))? }
                        Ok(Message::Text(t)) => { heard = Instant::now(); c.write_all(&frame(b'r', t.as_bytes()))? }
                        Ok(Message::Close(_)) => return Ok(()),
                        Ok(_) => heard = Instant::now(),
                        Err(e) if blocked(&e) => break,
                        Err(_) => return Ok(()),
                    }
                }
            }
            if heard.elapsed() > Duration::from_secs(60) { break }
            if !behind && pinged.elapsed() > Duration::from_secs(20) { pinged = Instant::now(); let _ = ws.send(Message::Ping(Vec::new().into())); }
            if !from_keeper { continue }
        }
        let m = match read_frame(&mut rd) {
            Ok((b'o', b)) => Message::Binary(b.into()),
            Ok((b's', b)) => Message::Text(String::from_utf8_lossy(&b).to_string().into()),
            Ok((b'x', _)) => Message::Text(json!({ "state": "removed" }).to_string().into()),
            Ok(_) => continue,
            Err(_) => { let _ = ws.close(None); break }
        };
        match ws.send(m) { Ok(()) => {} Err(e) if blocked(&e) => behind = true, Err(_) => break }
    }
    Ok(())
}
