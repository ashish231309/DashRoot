//! Temporary HTTPS browser sharing for phones on the same LAN.
//!
//! This is deliberately separate from the DashRoot peer protocol: a browser joins by scanning a
//! one-time URL, while DashRoot peers continue to use the authenticated QUIC protocol. The
//! certificate is self-signed and must be shown to the user as such before the QR code is scanned.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context as _, anyhow};
use ring::rand::{SecureRandom, SystemRandom};
use rustls::pki_types::PrivateKeyDer;
use rustls::{ServerConfig, ServerConnection, StreamOwned};

const SESSION_LIFETIME: Duration = Duration::from_secs(10 * 60);
const MAX_CONNECTIONS: usize = 4;
const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_UPLOAD_BYTES: u64 = 20 * 1024 * 1024 * 1024;

/// A running, short-lived browser share. Dropping it stops the HTTPS listener.
pub struct WebShare {
    pub url: String,
    pub certificate_fingerprint: String,
    stop: Arc<AtomicBool>,
}

impl WebShare {
    /// Starts a LAN-only phone share, advertising the supplied local address. Files in `paths`
    /// are downloadable; browser uploads are written without overwriting into `inbox`.
    pub fn start(ip: IpAddr, paths: Vec<PathBuf>, inbox: PathBuf) -> anyhow::Result<Self> {
        anyhow::ensure!(!paths.is_empty() || inbox.is_dir() || std::fs::create_dir_all(&inbox).is_ok(), "cannot create the receive folder");
        let listener = TcpListener::bind(SocketAddr::new(ip, 0))
            .context("cannot open the local sharing port")?;
        listener.set_nonblocking(true).context("cannot configure the local sharing port")?;
        let port = listener.local_addr()?.port();
        let (config, fingerprint) = https_config(ip)?;
        let token = random_token()?;
        let host = match ip {
            IpAddr::V4(_) => ip.to_string(),
            IpAddr::V6(_) => format!("[{ip}]"),
        };
        let url = format!("https://{host}:{port}/{token}/");
        let session = Arc::new(Session { token, paths, inbox, expires: Instant::now() + SESSION_LIFETIME, upload_bytes: AtomicU64::new(0) });
        let stop = Arc::new(AtomicBool::new(false));
        let server_stop = stop.clone();
        let active = Arc::new(AtomicUsize::new(0));
        thread::Builder::new().name("dashroot-local-share".into()).spawn(move || {
            serve(listener, config, session, server_stop, active);
        }).context("cannot start the local sharing service")?;
        Ok(Self { url, certificate_fingerprint: fingerprint, stop })
    }

    /// Stops the share immediately, invalidating its QR URL.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl Drop for WebShare {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Session {
    token: String,
    paths: Vec<PathBuf>,
    inbox: PathBuf,
    expires: Instant,
    upload_bytes: AtomicU64,
}

fn https_config(ip: IpAddr) -> anyhow::Result<(Arc<ServerConfig>, String)> {
    let key = rcgen::KeyPair::generate().context("cannot create the temporary HTTPS key")?;
    let mut params = rcgen::CertificateParams::new(vec!["localhost".into()]).context("cannot create HTTPS certificate parameters")?;
    params.subject_alt_names.push(rcgen::SanType::IpAddress(ip));
    let cert = params.self_signed(&key).context("cannot sign the temporary HTTPS certificate")?;
    let der = cert.der().clone();
    let digest = ring::digest::digest(&ring::digest::SHA256, der.as_ref());
    let fingerprint = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect::<String>();
    let private_key = PrivateKeyDer::try_from(key.serialize_der()).map_err(|e| anyhow!("invalid HTTPS private key: {e}"))?;
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut tls = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(vec![der], private_key)?;
    tls.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok((Arc::new(tls), fingerprint))
}

fn random_token() -> anyhow::Result<String> {
    let mut bytes = [0u8; 24];
    SystemRandom::new().fill(&mut bytes).map_err(|_| anyhow!("secure random generation failed"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn serve(listener: TcpListener, config: Arc<ServerConfig>, session: Arc<Session>, stop: Arc<AtomicBool>, active: Arc<AtomicUsize>) {
    while !stop.load(Ordering::Acquire) && Instant::now() < session.expires {
        match listener.accept() {
            Ok((stream, _)) => {
                if active.fetch_add(1, Ordering::AcqRel) >= MAX_CONNECTIONS {
                    active.fetch_sub(1, Ordering::AcqRel);
                    drop(stream);
                    continue;
                }
                let (config, session, stop, active) = (config.clone(), session.clone(), stop.clone(), active.clone());
                let _ = thread::Builder::new().name("dashroot-local-share-client".into()).spawn(move || {
                    let _active = Active(active);
                    let _ = handle(stream, config, session, stop);
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(50)),
            Err(e) => {
                log::debug!("local share listener stopped: {e}");
                break;
            }
        }
    }
    stop.store(true, Ordering::Release);
}

struct Active(Arc<AtomicUsize>);
impl Drop for Active {
    fn drop(&mut self) { self.0.fetch_sub(1, Ordering::AcqRel); }
}

fn handle(stream: TcpStream, config: Arc<ServerConfig>, session: Arc<Session>, stop: Arc<AtomicBool>) -> anyhow::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(15)))?;
    stream.set_write_timeout(Some(Duration::from_secs(60)))?;
    let conn = ServerConnection::new(config)?;
    let mut io = BufReader::new(StreamOwned::new(conn, stream));
    let mut request = Vec::new();
    let mut byte = [0u8; 1];
    while request.len() < MAX_HEADER_BYTES {
        io.read_exact(&mut byte)?;
        request.push(byte[0]);
        if request.ends_with(b"\r\n\r\n") { break; }
    }
    if request.len() >= MAX_HEADER_BYTES || !request.ends_with(b"\r\n\r\n") {
        return response(io.get_mut(), 431, "Request Header Fields Too Large", "text/plain", b"Request too large");
    }
    if stop.load(Ordering::Acquire) || Instant::now() >= session.expires {
        return response(io.get_mut(), 410, "Gone", "text/plain", b"This share has expired.");
    }
    let request = String::from_utf8_lossy(&request);
    let mut lines = request.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split_whitespace();
    let method = first.next().unwrap_or_default();
    let target = first.next().unwrap_or_default();
    let mut length = 0u64;
    for line in lines {
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(u64::MAX);
        }
    }
    if target.starts_with(&format!("/{}/", session.token)) && method == "GET" {
        let rest = &target[session.token.len() + 2..];
        if rest.split('?').next().unwrap_or_default().is_empty() {
            let html = page(&session);
            return response(io.get_mut(), 200, "OK", "text/html; charset=utf-8", html.as_bytes());
        }
        if let Some(index) = rest.strip_prefix("download/").and_then(|s| s.split('/').next()).and_then(|s| s.parse::<usize>().ok()) {
            let Some(path) = session.paths.get(index).filter(|p| p.is_file()) else {
                return response(io.get_mut(), 404, "Not Found", "text/plain", b"File not found");
            };
            return download(io.get_mut(), path, &stop, session.expires);
        }
        return response(io.get_mut(), 404, "Not Found", "text/plain", b"Not found");
    }
    if method == "POST" && target.starts_with(&format!("/upload/{}/", session.token)) {
        if length == u64::MAX
            || session.upload_bytes.fetch_update(Ordering::AcqRel, Ordering::Acquire, |used| used.checked_add(length).filter(|total| *total <= MAX_UPLOAD_BYTES)).is_err()
        {
            return response(io.get_mut(), 413, "Content Too Large", "text/plain", b"Upload limit reached");
        }
        let name = target.trim_start_matches(&format!("/upload/{}/", session.token)).split('?').next().unwrap_or_default();
        let name = percent_decode(name).and_then(|s| safe_filename(&s)).ok_or_else(|| anyhow!("invalid upload filename"))?;
        std::fs::create_dir_all(&session.inbox).context("cannot create receive folder")?;
        let dest = unique_path(&session.inbox, &name)?;
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&dest).context("cannot create received file")?;
        let mut remaining = length;
        let mut chunk = [0u8; 64 * 1024];
        while remaining > 0 {
            if stop.load(Ordering::Acquire) || Instant::now() >= session.expires {
                let _ = std::fs::remove_file(&dest);
                return response(io.get_mut(), 410, "Gone", "text/plain", b"This share has expired.");
            }
            let take = remaining.min(chunk.len() as u64) as usize;
            if let Err(e) = io.read_exact(&mut chunk[..take]) {
                let _ = std::fs::remove_file(&dest);
                return Err(e.into());
            }
            file.write_all(&chunk[..take])?;
            remaining -= take as u64;
        }
        file.flush()?;
        return response(io.get_mut(), 201, "Created", "application/json", b"{\"ok\":true}");
    }
    response(io.get_mut(), 404, "Not Found", "text/plain", b"Not found")
}

fn page(session: &Session) -> String {
    let mut files = String::new();
    for (i, path) in session.paths.iter().enumerate() {
        if !path.is_file() { continue; }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let size = path.metadata().map(|m| m.len()).unwrap_or(0);
        let href = format!("download/{i}");
        files.push_str(&format!("<li><a href=\"{href}\" download>{}</a> <small>{}</small></li>", html_escape(&name), size_text(size)));
    }
    if files.is_empty() { files.push_str("<li>No files were selected on the PC.</li>"); }
    format!(r#"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>DashRoot Local Share</title>
<style>body{{font:16px system-ui,sans-serif;max-width:42rem;margin:2rem auto;padding:0 1rem;color:#17202a}}h1{{font-size:1.5rem}}li{{margin:.8rem 0}}small{{color:#566}}button{{padding:.7rem 1rem}}#status{{white-space:pre-wrap}}</style>
<h1>DashRoot Local Share</h1><h2>Download from this PC</h2><ul>{files}</ul>
<h2>Send files to this PC</h2><p>Choose files from your phone, then upload them to the PC's receive folder.</p><input id="files" type="file" multiple><p><button id="send">Upload selected files</button></p><progress id="progress" max="1" value="0" hidden></progress><p id="status" role="status"></p>
<script>const input=document.querySelector('#files'),status=document.querySelector('#status'),bar=document.querySelector('#progress');document.querySelector('#send').onclick=async()=>{{const all=[...input.files];if(!all.length){{status.textContent='Choose at least one file.';return}}for(let i=0;i<all.length;i++){{const f=all[i];status.textContent=`Uploading ${{f.name}} (${{i+1}}/${{all.length}})…`;bar.hidden=false;bar.value=0;try{{const r=await fetch('/upload/{token}/'+encodeURIComponent(f.name),{{method:'POST',body:f}});if(!r.ok)throw Error('HTTP '+r.status);bar.value=1}}catch(e){{status.textContent='Upload failed: '+e;return}}}}status.textContent='Upload complete.';input.value=''}};</script></html>"#,
        files = files, token = session.token)
}

fn response(stream: &mut StreamOwned<ServerConnection, TcpStream>, code: u16, reason: &str, kind: &str, body: &[u8]) -> anyhow::Result<()> {
    write!(stream, "HTTP/1.1 {code} {reason}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self';\r\n\r\n", body.len())?;
    stream.write_all(body)?;
    stream.flush()?;
    Ok(())
}

fn download(stream: &mut StreamOwned<ServerConnection, TcpStream>, path: &Path, stop: &AtomicBool, expires: Instant) -> anyhow::Result<()> {
    let mut file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let encoded = percent_encode(name.as_bytes());
    write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {size}\r\nContent-Disposition: attachment; filename*=UTF-8''{encoded}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\r\n")?;
    let mut chunk = [0u8; 64 * 1024];
    loop {
        if stop.load(Ordering::Acquire) || Instant::now() >= expires { return Ok(()); }
        let n = file.read(&mut chunk)?;
        if n == 0 { break; }
        stream.write_all(&chunk[..n])?;
    }
    stream.flush()?;
    Ok(())
}

fn unique_path(dir: &Path, name: &str) -> anyhow::Result<PathBuf> {
    let first = dir.join(name);
    if !first.exists() { return Ok(first); }
    let p = Path::new(name);
    let stem = p.file_stem().unwrap_or_default().to_string_lossy();
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    for n in 2..=10_000u32 {
        let candidate = dir.join(format!("{stem} ({n}){ext}"));
        if !candidate.exists() { return Ok(candidate); }
    }
    Err(anyhow!("too many files with the same name"))
}

fn safe_filename(name: &str) -> Option<String> {
    let name = name.trim();
    if name.is_empty() || name == "." || name == ".." || name.chars().any(|c| matches!(c, '/' | '\\' | ':' | '\0')) { return None; }
    Some(name.chars().filter(|c| !c.is_control()).take(240).collect())
}

fn percent_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let h = *bytes.get(i + 1)?;
            let l = *bytes.get(i + 2)?;
            out.push((hex(h)? << 4) | hex(l)?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}
fn hex(b: u8) -> Option<u8> {
    match b { b'0'..=b'9' => Some(b - b'0'), b'a'..=b'f' => Some(b - b'a' + 10), b'A'..=b'F' => Some(b - b'A' + 10), _ => None }
}
fn percent_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(b) { (*b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}
fn size_text(n: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = n as f64;
    let mut unit = 0;
    while value >= 1024. && unit < UNITS.len() - 1 { value /= 1024.; unit += 1; }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upload_names_cannot_escape_the_receive_directory() {
        for name in ["../secret", "..\\secret", "C:\\file.txt", "/root/file", "", "."] {
            assert!(safe_filename(name).is_none(), "accepted {name:?}");
        }
        assert_eq!(safe_filename("photo 1.jpg").as_deref(), Some("photo 1.jpg"));
    }

    #[test]
    fn percent_encoded_file_names_round_trip() {
        let value = "वाराणसी photo (1).jpg";
        assert_eq!(percent_decode(&percent_encode(value.as_bytes())).as_deref(), Some(value));
    }

    #[test]
    fn page_escapes_selected_file_names() {
        let session = Session { token: "a".repeat(48), paths: vec![PathBuf::from("<bad>.txt")], inbox: PathBuf::new(), expires: Instant::now(), upload_bytes: AtomicU64::new(0) };
        let html = page(&session);
        assert!(html.contains("&lt;bad&gt;.txt"));
        assert!(!html.contains("<bad>.txt"));
    }
}
