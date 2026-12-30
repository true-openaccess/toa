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
        "favicon.svg",
        "favicon-32.png",
        "apple-touch-icon.png",
        "style.css",
        "app.js",
        "splitter.js",
        "updates.js",
        "startup.js",
        "actions.js",
        "commands.js",
        "menubar.js",
        "menu.css",
        "shell.js",
        "shells/local.js",
        "model.js",
        "tree.js",
        "details.js",
        "lang.js"
    )
}
fn reply(req: Request, status: u16, mime: &str, data: Vec<u8>) {
    let mut response = Response::from_data(data).with_status_code(status);
    const CSP: &str = concat!(
        "default-src 'none'; img-src 'self'; script-src 'self'; style-src 'self' 'sha256-WucyvS4R83diEKfoRehhj4LS+m1uOCqptakkb9FqkiQ='; connect-src 'self' https://api.github.com; ",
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
fn route(mut req: Request, host: &str, key: &str, input: &Path, viewer: &mut Viewer) {
    let header = |name: &'static str| {
        let mut values = req.headers().iter().filter(|h| h.field.equiv(name));
        let v = values.next()?.value.as_str();
        Some(if values.next().is_some() { "" } else { v })
    };
    let deny = |r| reply(r, 403, "text/plain", vec![]);
    if header("Host") != Some(host) || header("Origin").is_some_and(|o| o != format!("http://{host}")) {
        return deny(req);
    }
    let url = req.url().split('?').next().unwrap_or_default();
    if req.method() == &Method::Get {
        let path = if url == "/" { "/index.html" } else { url };
        if let Some(data) = asset(path) {
            let mime = if path.ends_with(".svg") {
                "image/svg+xml"
            } else if path.ends_with(".png") {
                "image/png"
            } else if path.ends_with(".css") {
                "text/css"
            } else if path.ends_with(".js") {
                "text/javascript"
            } else {
                "text/html; charset=utf-8"
            };
            return reply(req, 200, mime, data.to_vec());
        }
    }
    if req.method() != &Method::Post || url != "/api" || header("X-TOA-Key") != Some(key) || header("Origin").is_none()
    {
        return deny(req);
    }
    let query = serde_json::from_reader::<_, Value>(req.as_reader().take(8192));
    let result = match query {
        Ok(v) if v["action"] == "reload" => Viewer::load(input).map_err(err).and_then(|fresh| {
            *viewer = fresh;
            serde_json::to_vec(&viewer.snapshot).map_err(|e| e.to_string())
        }),
        Ok(v) if v["action"] == "snapshot" => serde_json::to_vec(&viewer.snapshot).map_err(|e| e.to_string()),
        Ok(v) => serde_json::from_value(v)
            .map_err(|e| e.to_string())
            .and_then(|q| viewer.request(q))
            .map(|v| v.to_string().into_bytes()),
        Err(e) => Err(e.to_string()),
    };
    let (code, body) = match result {
        Ok(b) => (200, b),
        Err(e) => (400, json!({"error":e}).to_string().into_bytes()),
    };
    reply(req, code, "application/json", body)
}

/// Arguments: INPUT [--ticket-file NEW_FILE]. The file is for headless clients.
pub fn serve(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<(), String> {
    let input = args.next().ok_or("expected directory or source list")?;
    let input = std::path::absolute(input).map_err(err)?;
    let mut viewer = Viewer::load(&input).map_err(err)?;
    let server = Server::http("127.0.0.1:0").map_err(|e| e.to_string())?;
    let host = server.server_addr().to_string();
    let mut random = [0; 32];
    getrandom::fill(&mut random).map_err(|e| e.to_string())?;
    let key = toa_core::hash::hex(&random);
    let url = format!("http://{host}/#key={key}");
    if let Some(flag) = args.next() {
        if flag != "--ticket-file" {
            return Err("expected --ticket-file NEW_FILE".into());
        }
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(args.next().ok_or("missing ticket path")?).map_err(err)?.write_all(url.as_bytes()).map_err(err)?;
    } else {
        open::that_detached(url).map_err(|_| "cannot open browser")?
    }
    eprintln!("TOA Viewer on http://{host}/");
    for req in server.incoming_requests() {
        route(req, &host, &key, &input, &mut viewer)
    }
    Ok(())
}
