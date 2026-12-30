use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    net::TcpStream,
    sync::mpsc,
    time::Duration,
};
use toa_viewer_serve::Bridge;

fn call(port: u16, key: &str, command: Option<&str>) -> (u16, Value) {
    request(port, key, command, "127.0.0.1", "")
}

fn request(port: u16, key: &str, command: Option<&str>, host: &str, origin: &str) -> (u16, Value) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let (path, body) = match command {
        None => ("GET /agent/health", String::new()),
        Some(name) => ("POST /agent/exec", json!({"command":name,"args":{}}).to_string()),
    };
    write!(s,"{path} HTTP/1.1\r\nHost: {host}:{port}\r\n{origin}Authorization: Bearer {key}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",body.len()).unwrap();
    let mut reply = String::new();
    s.read_to_string(&mut reply).unwrap();
    let (head, data) = reply.split_once("\r\n\r\n").unwrap();
    assert!(head.contains("Connection: close"));
    (head.split_whitespace().nth(1).unwrap().parse().unwrap(), serde_json::from_str(data).unwrap())
}

#[test]
fn health_bypasses_pending_commands_and_rotation_revokes_old_key() {
    let bridge = Bridge::default();
    assert!(bridge.manage("status", "test", |_| false).unwrap().is_null());
    let (tx, rx) = mpsc::channel();
    let info = bridge.manage("start", "test", move |v| tx.send(v).is_ok()).unwrap();
    let port = u16::try_from(info["port"].as_u64().unwrap()).unwrap();
    let key = info["key"].as_str().unwrap();
    assert_eq!(call(port, "invalid", None).0, 403);
    bridge.status(true, true, true);
    std::thread::scope(|scope| {
        let result = scope.spawn(|| call(port, key, Some("state")));
        let message = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(message["command"], "state");
        assert_eq!(
            call(port, key, None).1,
            json!({"ok":true,"version":"test","ready":true,"busy":true,"loaded":true,"shell":"desktop"})
        );
        bridge.complete(message["id"].as_str().unwrap(), &json!({"ok":true,"state":{"busy":true}}));
        assert_eq!(result.join().unwrap().1["state"]["busy"], true);
    });
    let new = bridge.manage("rotate", "test", |_| false).unwrap();
    assert_eq!(call(port, key, Some("select")).0, 403);
    bridge.status(true, false, true);
    assert_eq!(call(port, new["key"].as_str().unwrap(), None).1["busy"], false);
    bridge.manage("stop", "test", |_| false).unwrap();
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
}

#[test]
fn bridge_only_accepts_exact_loopback_origins() {
    let bridge = Bridge::default();
    let key = "test-key";
    let info = bridge.start("test", 0, Some(key.into()), |_| false).unwrap();
    let port = u16::try_from(info["port"].as_u64().unwrap()).unwrap();
    let local = format!("Origin: http://localhost:{port}\r\n");
    let ip = format!("Origin: http://127.0.0.1:{port}\r\n");
    for (host, origin, code) in [
        ("localhost", local.as_str(), 200),
        ("localhost", "", 200),
        ("127.0.0.1", ip.as_str(), 200),
        ("localhost", ip.as_str(), 403),
        ("127.0.0.1", local.as_str(), 403),
        ("untrusted.example", "", 403),
        ("localhost", "Origin: https://untrusted.example\r\n", 403),
        ("localhost", "Origin: http://localhost:0\r\n", 403),
    ] {
        assert_eq!(request(port, key, None, host, origin).0, code)
    }
    assert_eq!(request(port, "wrong", None, "localhost", &local).0, 403);
}
