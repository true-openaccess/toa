use super::{
    http::{package, token, Panel},
    *,
};
use std::{
    env,
    ffi::OsString,
    io::{Read, Write},
    net::{Ipv4Addr, TcpStream},
    time::Duration,
};

struct Options {
    panel: Panel,
    target: String,
    args: Value,
    lang: Option<String>,
    theme: Option<String>,
}

fn parse(mode: &str, args: impl Iterator<Item = OsString>) -> Result<Options, String> {
    let push = mode == "--panel-push";
    let agent = mode == "--agent-exec";
    let mut port = 0;
    let mut key = None;
    let mut timeout = if push {
        60
    } else if agent {
        30
    } else {
        15
    };
    let (mut file, mut lang, mut theme, mut target) = (None, None, None, None);
    let mut no_browser = false;
    let mut values = json!({});
    let mut it = args.map(|a| a.into_string().map_err(|_| "Expected UTF-8 arguments".to_owned()));
    while let Some(flag) = it.next() {
        let flag = flag?;
        let mut next = || it.next().ok_or("Missing option value")?;
        match flag.as_str() {
            "--port" => port = next()?.parse().map_err(|_| "Invalid port")?,
            "--key" => key = Some(next()?),
            "--timeout" => timeout = next()?.parse().map_err(|_| "Invalid timeout")?,
            "--no-browser" if push => no_browser = true,
            "--url-file" if push => file = Some(PathBuf::from(next()?)),
            "--theme" if push => theme = Some(next()?),
            "--lang" if push => lang = Some(next()?),
            "--arg" | "--json" if !push => {
                let pair = next()?;
                let (k, v) = pair.split_once('=').filter(|(k, _)| !k.is_empty()).ok_or("Expected KEY=VALUE")?;
                values[k] = if flag == "--json" {
                    serde_json::from_str(v).map_err(|_| "Invalid JSON argument")?
                } else {
                    json!(v)
                };
            }
            _ if !flag.starts_with('-') && !flag.is_empty() && target.is_none() => target = Some(flag),
            _ => return Err("Invalid option or unexpected argument".into()),
        }
    }
    let target = target.ok_or(if push { "Missing input" } else { "Missing command" })?;
    if !push && port == 0 {
        return Err("Expected --port 1..65535".into());
    }
    if !(1..=120).contains(&timeout) {
        return Err("Expected timeout 1..120".into());
    }
    if !matches!(lang.as_deref(), None | Some("en" | "zh"))
        || !matches!(theme.as_deref(), None | Some("light" | "dark"))
    {
        return Err("Expected --lang en|zh and --theme light|dark".into());
    }
    let key = env::var(if agent { "TOA_AGENT_KEY" } else { "TOA_PANEL_KEY" }).ok().or(key);
    let reuse = port != 0 && key.is_some();
    let temporary_url = push && no_browser && file.is_none() && key.is_none();
    let key = match key {
        Some(k) if valid_key(&k) => k,
        None if push => token()?,
        _ => return Err("Expected an 8..128 character key (letters, digits, _ or -)".into()),
    };
    let panel =
        Panel { port, key, file, temporary_url, browser: !no_browser && !reuse, timeout: Duration::from_secs(timeout) };
    Ok(Options { panel, target, args: values, lang, theme })
}

fn agent(opts: &Panel, data: &Value) -> Result<Value, String> {
    let mut stream = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, opts.port).into(), opts.timeout).map_err(err)?;
    stream.set_read_timeout(Some(opts.timeout)).map_err(err)?;
    stream.set_write_timeout(Some(opts.timeout)).map_err(err)?;
    let (route, body) = if data["command"] == "health" {
        ("GET /agent/health", String::new())
    } else {
        ("POST /agent/exec", data.to_string())
    };
    write!(stream,"{route} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",opts.port,opts.key,body.len()).map_err(err)?;
    let mut response = String::new();
    stream.take(32 * 1024 * 1024).read_to_string(&mut response).map_err(err)?;
    let (head, body) = response.split_once("\r\n\r\n").ok_or("Incomplete bridge response")?;
    if head.split_whitespace().nth(1) != Some("200") {
        return Err("Bridge refused the request. Check the port and key.".into());
    }
    serde_json::from_str(body).map_err(|_| "Invalid bridge response".into())
}

fn execute(mode: &str, o: Options) -> Result<Value, String> {
    if mode == "--panel-push" {
        let viewer = Viewer::load(Path::new(&o.target)).map_err(err)?;
        return o.panel.deliver(package(&viewer, o.lang.as_deref(), o.theme.as_deref()));
    }
    let data = json!({"command":o.target,"args":o.args});
    if mode == "--agent-exec" {
        agent(&o.panel, &data)
    } else {
        o.panel.deliver(data)
    }
}

pub fn run_cli(mode: &str, args: impl Iterator<Item = OsString>) -> (i32, Value) {
    match parse(mode, args) {
        Err(e) => (2, json!({"ok":false,"reason":"arguments","error":e})),
        Ok(options) => match execute(mode, options) {
            Ok(v) => (i32::from(v["ok"] != true), v),
            Err(e) => (1, json!({"ok":false,"reason":"connection","error":e})),
        },
    }
}
