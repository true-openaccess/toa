use super::*;
use std::io::{Read, Write};
use tiny_http::{Header, Method, Request, Response, Server};

fn asset(url: &str) -> Option<&'static [u8]> {
    macro_rules! assets {
        ($($p:literal),*) => {
            match url {
                $(concat!("/", $p) => Some(include_bytes!(concat!("../../../apps/viewer-ui/", $p)).as_slice()),)*
                _ => None,
            }
        }
    }
    assets!(
        "index.html",
        "toa-logo.svg",
        "toa-logo-dark.svg",
        "plain-analog/card-included-light.svg",
        "plain-analog/card-included-dark.svg",
        "plain-analog/card-included-zh-light.svg",
        "plain-analog/card-included-zh-dark.svg",
        "favicon.svg",
        "favicon-32.png",
        "apple-touch-icon.png",
        "style.css",
        "app.js",
        "splitter.js",
        "updates.js",
        "startup.js",
        "preferences.js",
        "actions.js",
        "commands.js",
        "menubar.js",
        "menu.css",
        "shell.js",
        "shells/panel.js",
        "panel-sw.js",
        "agent.js",
        "model.js",
        "tree.js",
        "details.js",
        "symbol.js",
        "symbol-model.js",
        "lang.js"
    )
}
pub(crate) fn reply(req: Request, status: u16, mime: &str, data: Vec<u8>) {
    let mut response = Response::from_data(data).with_status_code(status).with_chunked_threshold(usize::MAX);
    const CSP: &str = concat!(
        "default-src 'none'; img-src 'self'; script-src 'self' 'sha256-C082laze56pUI7BT9s3f7d/eFTqNaurfbiz/g/qYwyg='; style-src 'self' 'sha256-V0yFgCB55SZbdNtR2WgGkHb7WB1RbTj9exXcqwCmbW0='; connect-src 'self'; worker-src 'self'; ",
        "frame-ancestors 'none'; base-uri 'none'; form-action 'none'"
    );
    for (k, v) in [
        ("Content-Type", mime),
        ("Cache-Control", "no-store"),
        ("X-Content-Type-Options", "nosniff"),
        ("Referrer-Policy", "no-referrer"),
        ("Content-Security-Policy", CSP),
    ] {
        response.add_header(Header::from_bytes(k, v).unwrap());
    }
    let _ = req.respond(response);
}

use hmac::{Hmac, Mac};
use std::time::{Duration, Instant};

pub(crate) fn token() -> Result<String, String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(toa_core::hash::hex(&bytes))
}
pub(crate) fn header<'a>(r: &'a Request, name: &'static str) -> Option<&'a str> {
    let mut values = r.headers().iter().filter(|h| h.field.equiv(name));
    let first = values.next()?.value.as_str();
    Some(if values.next().is_some() { "" } else { first })
}
pub(crate) fn same_origin(req: &Request, port: u16) -> bool {
    let Some(host) = header(req, "Host") else { return false };
    (host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}"))
        && header(req, "Origin").is_none_or(|origin| origin == format!("http://{host}"))
}

pub(crate) fn respond(r: Request, code: u16, data: &Value) {
    reply(r, code, "application/json", data.to_string().into_bytes());
}
pub(crate) fn body(r: &mut Request, max: usize) -> Option<Value> {
    if r.body_length()? > max || header(r, "Content-Type")?.split(';').next()?.trim() != "application/json" {
        return None;
    }
    serde_json::from_reader(r.as_reader().take(max as u64)).ok()
}
fn static_file(r: Request) {
    let url = r.url().split('?').next().unwrap_or_default();
    let path = if url == "/" { "/index.html" } else { url };
    let Some(bytes) = asset(path) else { return reply(r, 404, "text/plain", vec![]) };
    let mime = match path.rsplit('.').next() {
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("css") => "text/css",
        Some("js") => "text/javascript",
        _ => "text/html; charset=utf-8",
    };
    reply(r, 200, mime, bytes.to_vec());
}

fn sign(key: &str, data: &str) -> String {
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(key.as_bytes()).expect("HMAC accepts any key size");
    mac.update(data.as_bytes());
    toa_core::hash::hex(&mac.finalize().into_bytes())
}

pub(crate) fn package(viewer: &Viewer, lang: Option<&str>, theme: Option<&str>) -> Value {
    let mut left = 12 * 1024 * 1024;
    let mut previews = BTreeMap::new();
    for obj in &viewer.snapshot.objects {
        let mut files = BTreeMap::new();
        for (name, &size) in &obj.files {
            if size > toa_viewer_core::PREVIEW_LIMIT || size > left {
                continue;
            }
            let q = Query {
                action: "file".into(),
                id: obj.id.clone(),
                file: name.clone(),
                mode: String::new(),
                entry: None,
            };
            if let Ok(value) = viewer.request(q) {
                if let Some(text) = value["text"].as_str().filter(|s| s.len() <= left && value["truncated"] == false) {
                    left -= text.len();
                    files.insert(name, text.to_owned());
                }
            }
        }
        previews.insert(&obj.id, files);
    }
    json!({"snapshot":viewer.snapshot,"previews":previews,"lang":lang,"theme":theme})
}

pub(crate) struct Panel {
    pub port: u16,
    pub key: String,
    pub file: Option<PathBuf>,
    pub temporary_url: bool,
    pub browser: bool,
    pub timeout: Duration,
}
impl Panel {
    fn launch(&self, host: &str) -> Result<Option<tempfile::NamedTempFile>, String> {
        let url = format!("http://{host}/?shell=panel#k={}", self.key);
        if let Some(file) = &self.file {
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            options.open(file).map_err(err)?.write_all(url.as_bytes()).map_err(err)?;
        } else if self.temporary_url {
            let mut launch = tempfile::NamedTempFile::new().map_err(err)?;
            launch.write_all(url.as_bytes()).map_err(err)?;
            eprintln!("Private panel URL file (removed on exit): {}", launch.path().display());
            return Ok(Some(launch));
        } else if self.browser {
            open::that_detached(url).map_err(|_| "Cannot open browser")?;
        } else {
            eprintln!("Waiting for panel on {host}");
        }
        Ok(None)
    }

    // Authenticate the short-lived listener before the page sends any data.
    // The browser never forwards its stored key to a reused loopback port.
    pub fn deliver(&self, mut payload: Value) -> Result<Value, String> {
        let server = Server::http(("127.0.0.1", self.port)).map_err(|e| e.to_string())?;
        let port = server.server_addr().to_ip().unwrap().port();
        let host = format!("127.0.0.1:{port}");
        let id = token()?;
        let take = format!("Bearer {}", sign(&self.key, &format!("take:{id}")));
        let done = format!("Bearer {}", sign(&self.key, &format!("done:{id}")));
        let push = payload.get("snapshot").is_some();
        let _launch_file = if push { self.launch(&host)? } else { None };
        let end = Instant::now() + self.timeout;
        let mut rev = None;
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            let Some(mut req) = server.recv_timeout(left).map_err(err)? else { break };
            let deny = |r| reply(r, 403, "text/plain", vec![]);
            let source = header(&req, "Origin");
            if !same_origin(&req, port) {
                deny(req);
                continue;
            }
            if req.method() == &Method::Get && push {
                static_file(req);
                continue;
            }
            if req.method() != &Method::Post || source.is_none() {
                deny(req);
                continue;
            }
            let path = req.url().to_owned();
            match path.as_str() {
                "/panel/probe" => {
                    let Some(v) = body(&mut req, 1024) else {
                        deny(req);
                        continue;
                    };
                    let Some(nonce) =
                        v["nonce"].as_str().filter(|n| n.len() == 32 && n.bytes().all(|b| b.is_ascii_hexdigit()))
                    else {
                        deny(req);
                        continue;
                    };
                    respond(req, 200, &json!({"id":id,"proof":sign(&self.key,&format!("server:{nonce}:{id}"))}));
                }
                "/panel/take" if header(&req, "Authorization") == Some(&take) => {
                    let Some(v) = body(&mut req, 1024) else {
                        deny(req);
                        continue;
                    };
                    let revision =
                        *rev.get_or_insert_with(|| v["rev"].as_u64().unwrap_or(0).saturating_add(u64::from(push)));
                    payload["rev"] = json!(revision);
                    respond(req, 200, &payload);
                }
                "/panel/done" if rev.is_some() && header(&req, "Authorization") == Some(&done) => {
                    let Some(v) = body(&mut req, 32 * 1024 * 1024) else {
                        deny(req);
                        continue;
                    };
                    let result = if push && v["ok"] == true {
                        if v["persisted"] != true {
                            return Err("Panel did not persist the snapshot".into());
                        }
                        json!({"ok":true,"port":port,"objects":payload["snapshot"]["objects"].as_array().map(Vec::len),"rev":rev,"persisted":true,"warnings":payload["snapshot"]["warnings"]})
                    } else {
                        v
                    };
                    respond(req, 200, &json!({"ok":true}));
                    return Ok(result);
                }
                _ => deny(req),
            }
        }
        Err("Timed out waiting for an authenticated panel".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, net::TcpStream};

    #[test]
    fn inclusion_cards_are_local_svg_responses() {
        let server = Server::http(("127.0.0.1", 0)).unwrap();
        let addr = server.server_addr().to_ip().unwrap();
        for suffix in ["light", "dark", "zh-light", "zh-dark"] {
            let path = format!("/plain-analog/card-included-{suffix}.svg");
            let mut client = TcpStream::connect(addr).unwrap();
            client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            write!(client, "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n").unwrap();
            let request = server.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
            static_file(request);
            let mut response = String::new();
            client.read_to_string(&mut response).unwrap();
            let (headers, body) = response.split_once("\r\n\r\n").unwrap();
            assert!(headers.starts_with("HTTP/1.1 200 "));
            assert!(headers.lines().any(|line| line.eq_ignore_ascii_case("Content-Type: image/svg+xml")));
            assert!(body.starts_with("<svg "));
            assert_eq!(body.as_bytes(), asset(&path).unwrap());
        }
    }
}
