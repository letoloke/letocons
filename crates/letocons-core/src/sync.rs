//! LAN sync endpoint for the Android companion app.
//!
//! The desktop app serves the same `.letocons.zip` bundle format that file export/import uses:
//! the phone pushes its bundle to `POST /api/import` and pulls the desktop bundle from
//! `GET /api/export`. Merging is delegated to `import_bundle`, so conflicts keep the newer
//! reading and nothing is ever deleted. All routes require the shared `X-Sync-Token` (or
//! `Authorization: Bearer`) header. Plain HTTP, intended for a trusted local network.

use crate::db::Db;
use crate::exchange::{export_bundle, import_bundle};
use crate::default_config_path;
use chrono::Local;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Default LAN port for letocons (LetoBank uses 8787).
pub const DEFAULT_SYNC_PORT: u16 = 8788;
const MAX_BODY_BYTES: usize = 50 * 1024 * 1024;
const MAX_HEADER_BYTES: usize = 64 * 1024;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Generate a random-looking shared sync token (64 hex characters).
pub fn generate_token() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let mut h = Sha256::new();
    h.update(now.as_nanos().to_le_bytes());
    h.update(std::process::id().to_le_bytes());
    h.update(format!("{:?}", thread::current().id()).as_bytes());
    // Mix in a stack address for extra entropy on first launch.
    let x = 0u8;
    h.update((&x as *const u8 as usize).to_le_bytes());
    hex::encode(h.finalize())
}

/// Best guess at this machine's LAN IPv4 address, without sending a packet.
pub fn lan_ip() -> String {
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("8.8.8.8:80").is_ok() {
            if let Ok(addr) = sock.local_addr() {
                if !addr.ip().is_loopback() {
                    return addr.ip().to_string();
                }
            }
        }
    }
    "127.0.0.1".to_string()
}

fn query_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(*b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

/// Deep link used to pair the Android app: `letocons://connect?url=...&token=...`.
pub fn pairing_uri(url: &str, token: &str) -> String {
    format!(
        "letocons://connect?url={}&token={}",
        query_encode(url.trim()),
        query_encode(token.trim())
    )
}

pub fn sync_url(port: u16) -> String {
    format!("http://{}:{}", lan_ip(), port)
}

fn temp_bundle_path(tag: &str) -> PathBuf {
    let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "letocons-sync-{}-{}-{}.zip",
        tag,
        std::process::id(),
        n
    ))
}

struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

fn read_request(stream: &mut TcpStream) -> Result<Request, String> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(20)));
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    let header_end = loop {
        if let Some(pos) = find_header_end(&buf) {
            break pos;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return Err("headers too large".into());
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Err("connection closed".into()),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) => return Err(format!("read error: {e}")),
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.split("\r\n");
    let first = lines.next().ok_or_else(|| "empty request".to_string())?;
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_ascii_uppercase();
    let target = parts.next().unwrap_or("/");
    let path = target.split('?').next().unwrap_or("/").trim_end_matches('/').to_string();
    let path = if path.is_empty() { "/".to_string() } else { path };
    let mut headers = Vec::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    let content_length = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse::<usize>().ok())
        .unwrap_or(0);
    if content_length > MAX_BODY_BYTES {
        return Err("body too large".into());
    }
    let body_start = header_end + 4;
    while buf.len() < body_start + content_length {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) => return Err(format!("read error: {e}")),
        }
    }
    let body = if buf.len() >= body_start + content_length {
        buf[body_start..body_start + content_length].to_vec()
    } else {
        buf.get(body_start..).unwrap_or(&[]).to_vec()
    };
    Ok(Request {
        method,
        path,
        headers,
        body,
    })
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn send_response(stream: &mut TcpStream, status: u16, reason: &str, content_type: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn send_json(stream: &mut TcpStream, status: u16, reason: &str, value: serde_json::Value) {
    let body = serde_json::to_vec(&value).unwrap_or_else(|_| b"{}".to_vec());
    send_response(stream, status, reason, "application/json; charset=utf-8", &body);
}

fn authorized(req: &Request, token: &str) -> bool {
    if let Some(v) = req.header("x-sync-token") {
        return v.trim() == token;
    }
    if let Some(v) = req.header("authorization") {
        let v = v.trim();
        if let Some(rest) = v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")) {
            return rest.trim() == token;
        }
    }
    false
}

/// Running LAN sync server. Dropping it stops the listener.
pub struct SyncServer {
    port: u16,
    token: String,
    url: String,
    generation: Arc<AtomicU64>,
    running: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl SyncServer {
    /// Start the endpoint on `0.0.0.0:port`. Pass port `0` only in tests to pick a free port.
    pub fn start(
        db_path: &Path,
        data_dir: &Path,
        port: u16,
        token: &str,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))?;
        listener.set_nonblocking(true)?;
        let actual_port = listener.local_addr()?.port();
        let db_path = db_path.to_path_buf();
        let data_dir = data_dir.to_path_buf();
        let token_owned = token.to_string();
        let token_inner = token_owned.clone();
        let generation = Arc::new(AtomicU64::new(0));
        let generation_inner = generation.clone();
        let running = Arc::new(AtomicBool::new(true));
        let running_inner = running.clone();
        let handle = thread::Builder::new()
            .name("letocons-lansync".into())
            .spawn(move || {
                while running_inner.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let db = db_path.clone();
                            let data = data_dir.clone();
                            let tok = token_inner.clone();
                            let gen = generation_inner.clone();
                            thread::spawn(move || {
                                let mut stream = stream;
                                handle_connection(&mut stream, &db, &data, &tok, &gen);
                            });
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(40));
                        }
                        Err(_) => {
                            thread::sleep(Duration::from_millis(100));
                        }
                    }
                }
            })?;
        let url = sync_url(actual_port);
        Ok(Self {
            port: actual_port,
            token: token_owned,
            url,
            generation,
            running,
            handle: Some(handle),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn pairing_uri(&self) -> String {
        pairing_uri(&self.url, &self.token)
    }

    /// Incremented whenever a phone import changed the database.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }
}

impl Drop for SyncServer {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn handle_connection(
    stream: &mut TcpStream,
    db_path: &Path,
    data_dir: &Path,
    token: &str,
    generation: &Arc<AtomicU64>,
) {
    let req = match read_request(stream) {
        Ok(r) => r,
        Err(e) => {
            send_json(stream, 400, "Bad Request", json!({"error": e}));
            return;
        }
    };
    if !authorized(&req, token) {
        send_json(stream, 401, "Unauthorized", json!({"error": "invalid or missing sync token"}));
        return;
    }
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/ping") => {
            let body = json!({
                "app": "letocons",
                "version": env!("CARGO_PKG_VERSION"),
                "time": Local::now().to_rfc3339(),
            });
            send_json(stream, 200, "OK", body);
        }
        ("GET", "/api/export") => {
            let db = match Db::open(db_path) {
                Ok(d) => d,
                Err(e) => {
                    send_json(stream, 500, "Internal Server Error", json!({"error": format!("database error: {e}")}));
                    return;
                }
            };
            let tmp = temp_bundle_path("export");
            let res = export_bundle(&db, data_dir, &tmp, None);
            match res {
                Ok(report) => match std::fs::read(&tmp) {
                    Ok(bytes) => {
                        let _ = std::fs::remove_file(&tmp);
                        send_response(stream, 200, "OK", "application/zip", &bytes);
                        let _ = report;
                    }
                    Err(e) => {
                        let _ = std::fs::remove_file(&tmp);
                        send_json(stream, 500, "Internal Server Error", json!({"error": format!("read export: {e}")}));
                    }
                },
                Err(e) => {
                    let _ = std::fs::remove_file(&tmp);
                    send_json(stream, 500, "Internal Server Error", json!({"error": format!("export failed: {e}")}));
                }
            }
        }
        ("POST", "/api/import") => {
            if req.body.is_empty() {
                send_json(stream, 400, "Bad Request", json!({"error": "empty bundle body"}));
                return;
            }
            let db = match Db::open(db_path) {
                Ok(d) => d,
                Err(e) => {
                    send_json(stream, 500, "Internal Server Error", json!({"error": format!("database error: {e}")}));
                    return;
                }
            };
            let tmp = temp_bundle_path("import");
            if let Err(e) = std::fs::write(&tmp, &req.body) {
                send_json(stream, 500, "Internal Server Error", json!({"error": format!("write temp: {e}")}));
                return;
            }
            let res = import_bundle(&db, data_dir, &tmp, false);
            let _ = std::fs::remove_file(&tmp);
            match res {
                Ok(rep) => {
                    generation.fetch_add(1, Ordering::Relaxed);
                    let body = json!({
                        "ok": true,
                        "summary": rep.summary(),
                        "report": {
                            "meters_created": rep.meters_created,
                            "meters_updated": rep.meters_updated,
                            "registers_created": rep.registers_created,
                            "tariffs_updated": rep.tariffs_updated,
                            "readings_new": rep.readings_new,
                            "readings_updated": rep.readings_updated,
                            "readings_unchanged": rep.readings_unchanged,
                            "other_updates": rep.other_updates,
                        }
                    });
                    send_json(stream, 200, "OK", body);
                }
                Err(e) => {
                    send_json(stream, 400, "Bad Request", json!({"error": format!("import failed: {e}")}));
                }
            }
        }
        _ => {
            send_json(stream, 404, "Not Found", json!({"error": "not found"}));
        }
    }
}

/// Default config path helper for callers that want to show where the token lives.
pub fn config_path_hint() -> PathBuf {
    default_config_path()
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::exchange::BundleImportReport;
    use crate::model::{MeterKind, ReadingSource, RegisterRole};
    use crate::seed::default_tariff;
    use chrono::NaiveDate;

    fn http(addr: &str, method: &str, path: &str, token: Option<&str>, body: &[u8]) -> (u16, Vec<u8>) {
        let mut stream = TcpStream::connect(addr).unwrap();
        let mut head = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n");
        if let Some(t) = token {
            head.push_str(&format!("X-Sync-Token: {t}\r\n"));
        }
        if !body.is_empty() {
            head.push_str(&format!("Content-Length: {}\r\nContent-Type: application/zip\r\n", body.len()));
        }
        head.push_str("\r\n");
        stream.write_all(head.as_bytes()).unwrap();
        if !body.is_empty() {
            stream.write_all(body).unwrap();
        }
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).unwrap();
        let pos = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(raw.len());
        let head_text = String::from_utf8_lossy(&raw[..pos]);
        let code: u16 = head_text.lines().next().unwrap_or("").split_whitespace().nth(1).unwrap_or("0").parse().unwrap_or(0);
        let body = raw.get(pos + 4..).unwrap_or(&[]).to_vec();
        (code, body)
    }

    #[test]
    fn ping_export_and_import_roundtrip() {
        let dir1 = tempfile::tempdir().unwrap();
        let db1_path = dir1.path().join("letocons.db");
        let db1 = Db::open(&db1_path).unwrap();
        let m1 = db1.add_meter("Casa", MeterKind::Electricity, Some("DEMO-LUZ-01"), None, "digital", 0, None).unwrap();
        let r1 = db1.add_register(m1, "Consumo", RegisterRole::Consumption).unwrap();
        db1.save_tariff(&default_tariff(m1, MeterKind::Electricity)).unwrap();
        db1.upsert_reading(r1, NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(), 100.0, ReadingSource::Manual, None, None, None).unwrap();

        let token = "test-token-0123456789";
        let server = SyncServer::start(&db1_path, dir1.path(), 0, token).unwrap();
        let addr = format!("127.0.0.1:{}", server.port());
        assert!(server.url().starts_with("http://"));
        assert_eq!(server.pairing_uri().starts_with("letocons://connect?url="), true);

        // Unauthorized request is rejected.
        let (code, _) = http(&addr, "GET", "/api/ping", None, &[]);
        assert_eq!(code, 401);
        let (code, body) = http(&addr, "GET", "/api/ping", Some(token), &[]);
        assert_eq!(code, 200);
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["app"], "letocons");

        // Export returns a zip bundle.
        let (code, bundle) = http(&addr, "GET", "/api/export", Some(token), &[]);
        assert_eq!(code, 200);
        assert_eq!(&bundle[..2], b"PK");

        // Import a bundle from a second database with a new reading.
        let dir2 = tempfile::tempdir().unwrap();
        let db2 = Db::open(&dir2.path().join("letocons.db")).unwrap();
        let m2 = db2.add_meter("Casa", MeterKind::Electricity, Some("DEMO-LUZ-01"), None, "digital", 0, None).unwrap();
        let r2 = db2.add_register(m2, "Consumo", RegisterRole::Consumption).unwrap();
        db2.upsert_reading(r2, NaiveDate::from_ymd_opt(2026, 1, 2).unwrap(), 112.0, ReadingSource::Manual, None, None, Some("phone")).unwrap();
        let zip_path = dir2.path().join("phone.zip");
        export_bundle(&db2, dir2.path(), &zip_path, None).unwrap();
        let phone_bytes = std::fs::read(&zip_path).unwrap();
        let (code, body) = http(&addr, "POST", "/api/import", Some(token), &phone_bytes);
        assert_eq!(code, 200, "{}", String::from_utf8_lossy(&body));
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["ok"], true);
        assert_eq!(server.generation(), 1);

        let check = Db::open(&db1_path).unwrap();
        let merged = check.get_reading(r1, NaiveDate::from_ymd_opt(2026, 1, 2).unwrap()).unwrap();
        assert!(merged.is_some());
        assert_eq!(merged.unwrap().value, 112.0);
        let _ = BundleImportReport::default();
    }

    #[test]
    fn pairing_uri_encodes_url_and_token() {
        let uri = pairing_uri("http://192.168.1.5:8788", "abc 123");
        assert!(uri.starts_with("letocons://connect?url=http%3A%2F%2F192.168.1.5%3A8788&token=abc%20123"));
        let token = generate_token();
        assert_eq!(token.len(), 64);
        assert_ne!(token, generate_token());
    }
}
