//! The connection to a browser: TLS, or as it is when it doesn't leave this machine.

use crate::spec::*;
use rustls::{pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer, ServerName}, server::ParsedCertificate, ServerConfig, ServerConnection};
use std::{
    io::{self, Read, Write}, net::{IpAddr, TcpStream}, path::PathBuf, sync::{Arc, Mutex}, time::{Duration, Instant, SystemTime},
};

/// The certificate, with those that vouch for it, and its key.
pub fn files() -> [PathBuf; 2] { ["cert.pem", "cert.key"].map(|n| home().join(".config/afk").join(n)) }

/// The name or address in what's given as `<name>:<port>`.
pub fn host(addr: &str) -> &str { addr.rsplit_once(':').map(|(h, _)| h).unwrap_or(addr).trim_matches(['[', ']']) }

/// It's only for this machine itself: what's sent there is on no network.
pub fn local(addr: &str) -> bool { let h = host(addr); h == "localhost" || h.parse::<IpAddr>().is_ok_and(|a| a.is_loopback()) }

pub fn url(addr: &str) -> String { format!("{}://{addr}", if local(addr) { "http" } else { "https" }) }

/// The certificate as it is now: a renewed one is taken into use as soon as it's there.
pub struct Tls { name: String, now: Mutex<([Option<SystemTime>; 2], Arc<ServerConfig>)> }

fn times() -> [Option<SystemTime>; 2] { files().map(|f| f.metadata().and_then(|m| m.modified()).ok()) }

fn load(name: &str) -> Res<Arc<ServerConfig>> {
    let [cert, key] = files();
    if !cert.exists() || !key.exists() {
        return Err(format!("{name} is on a network, so afk needs a certificate to serve it with HTTPS: {} and its key, {}. How to get one: https://edvin.github.io/afk/docs/browser.html\nWithout one, `afk serve` serves this machine only.", cert.display(), key.display()))
    }
    let bad = |p: &PathBuf, e: String| format!("{}: {e}", p.display());
    let chain = CertificateDer::pem_file_iter(&cert).and_then(|i| i.collect::<Result<Vec<_>, _>>()).map_err(|e| bad(&cert, e.to_string()))?;
    let first = chain.first().ok_or_else(|| bad(&cert, "there's no certificate in it".into()))?;
    let is = ParsedCertificate::try_from(first).map_err(|e| bad(&cert, e.to_string()))?;
    let who = ServerName::try_from(name.to_string()).map_err(|_| format!("{name} isn't a name"))?;
    rustls::client::verify_server_name(&is, &who).map_err(|_| bad(&cert, format!("this certificate isn't for {name}. Serve at the name it's for: --addr <name>:7420")))?;
    let secret = PrivateKeyDer::from_pem_file(&key).map_err(|e| bad(&key, e.to_string()))?;
    ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider())).with_protocol_versions(&[&rustls::version::TLS13]).map_err(|e| e.to_string())?
        .with_no_client_auth().with_single_cert(chain, secret).map(Arc::new).map_err(|e| bad(&key, e.to_string()))
}

impl Tls {
    /// None for this machine's own address.
    pub fn of(addr: &str) -> Res<Option<Tls>> {
        if local(addr) { return Ok(None) }
        let t = times();
        Ok(Some(Tls { name: host(addr).into(), now: Mutex::new((t, load(host(addr))?)) }))
    }
    fn config(&self) -> Arc<ServerConfig> {
        let mut n = self.now.lock().unwrap();
        let t = times();
        // Half of a new one is there, say: the one before goes on until it's whole.
        if t != n.0 { match load(&self.name) { Ok(c) => *n = (t, c), Err(e) => eprintln!("{e}") } }
        n.1.clone()
    }
}

pub struct Wire { s: TcpStream, tls: Option<Box<ServerConnection>>, until: Option<Instant> }

impl Wire {
    pub fn new(s: TcpStream, tls: Option<&Tls>, until: Instant) -> io::Result<Wire> {
        let tls = tls.map(|t| ServerConnection::new(t.config()).map(Box::new)).transpose().map_err(io::Error::other)?;
        Ok(Wire { s, tls, until: Some(until) })
    }
    pub fn socket(&self) -> &TcpStream { &self.s }
    /// It's read from until then and no longer.
    pub fn until(&mut self, t: Instant) { self.until = Some(t) }
    /// Reading and writing never wait from here on.
    pub fn no_waiting(&mut self) -> io::Result<()> {
        self.until = None;
        self.s.set_write_timeout(None)?;
        self.s.set_read_timeout(None)?;
        self.s.set_nonblocking(true)
    }
    fn out(&mut self) -> io::Result<()> {
        if let Some(t) = &mut self.tls { while t.wants_write() { if t.write_tls(&mut self.s)? == 0 { return Err(io::ErrorKind::WriteZero.into()) } } }
        Ok(())
    }
    fn time(&self) -> io::Result<()> {
        let Some(t) = self.until else { return Ok(()) };
        let left = t.saturating_duration_since(Instant::now());
        if left.is_zero() { return Err(io::ErrorKind::TimedOut.into()) }
        self.s.set_read_timeout(Some(left.max(Duration::from_millis(1))))
    }
}

impl Read for Wire {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        loop {
            // What's waiting to go out goes if it can, but one who sends isn't kept from being heard by not reading.
            match self.out() { Err(e) if e.kind() != io::ErrorKind::WouldBlock => return Err(e), _ => {} }
            if let Some(t) = &mut self.tls { match t.reader().read(b) { Err(e) if e.kind() == io::ErrorKind::WouldBlock => {} r => return r } }
            self.time()?;
            let Some(t) = &mut self.tls else { return self.s.read(b) };
            if t.read_tls(&mut self.s)? == 0 { return Ok(0) }
            if let Err(e) = t.process_new_packets() { let _ = self.out(); return Err(io::Error::other(e)) }
        }
    }
}

impl Write for Wire {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if self.tls.is_none() { return self.s.write(b) }
        self.out()?;
        let n = self.tls.as_mut().unwrap().writer().write(b)?;
        // It's taken, whether it goes now or later.
        match self.out() { Err(e) if e.kind() != io::ErrorKind::WouldBlock => Err(e), _ => Ok(n) }
    }
    fn flush(&mut self) -> io::Result<()> { self.out()?; self.s.flush() }
}

impl Drop for Wire {
    fn drop(&mut self) { if let Some(t) = &mut self.tls { t.send_close_notify(); let _ = self.out(); } }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_is_local() {
        for a in ["127.0.0.1:7420", "localhost:1", "[::1]:7420", "127.0.0.9:0"] { assert_eq!(url(a), format!("http://{a}")) }
        for a in ["10.0.0.5:7420", "0.0.0.0:7420", "[::]:7420", "box.example:7420", "localhost.example:7420", "[fd00::1]:1", "127.0.0.1.example:1"] { assert_eq!(url(a), format!("https://{a}")) }
    }
}
