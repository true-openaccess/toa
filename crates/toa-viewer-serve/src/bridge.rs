//! Opt-in desktop transport. The WebView owns the command policy and viewer state.
use super::http::{body, header, same_origin, token};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::Write,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tiny_http::{Method, Request, Server};

// A bridge can disappear between two calls. Do not leave clients trying
// to reuse an idle connection after Stop. tiny_http filters Connection
// headers on normal responses, so write a single close-delimited exchange.
fn respond(request: Request, code: u16, value: &Value) {
    let reason = match code {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Internal Server Error",
    };
    let data = value.to_string();
    let mut stream = request.into_writer();
    let _ = write!(stream,
        "HTTP/1.1 {code} {reason}\r\nConnection: close\r\nCache-Control: no-store\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{data}",
        data.len()
    );
    let _ = stream.flush();
}

#[derive(Default)]
pub struct Bridge {
    active: Mutex<Option<Listener>>,
}
struct Listener {
    port: u16,
    shared: Arc<Shared>,
    thread: Option<thread::JoinHandle<()>>,
}
struct Shared {
    alive: AtomicBool,
    key: Mutex<String>,
    health: Mutex<Value>,
    pending: Mutex<HashMap<String, (Instant, Request)>>,
}
impl Drop for Listener {
    fn drop(&mut self) {
        self.shared.alive.store(false, Ordering::Release);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Bridge {
    pub fn manage(
        &self,
        action: &str,
        version: &str,
        dispatch: impl Fn(Value) -> bool + Send + Sync + 'static,
    ) -> Result<Value, String> {
        self.configure(action, version, 0, None, dispatch)
    }

    pub fn start(
        &self,
        version: &str,
        port: u16,
        key: Option<String>,
        dispatch: impl Fn(Value) -> bool + Send + Sync + 'static,
    ) -> Result<Value, String> {
        self.configure("start", version, port, key, dispatch)
    }

    fn configure(
        &self,
        action: &str,
        version: &str,
        port: u16,
        key: Option<String>,
        dispatch: impl Fn(Value) -> bool + Send + Sync + 'static,
    ) -> Result<Value, String> {
        let mut slot = self.active.lock().unwrap();
        match action {
            "start" if slot.is_none() => {
                let key = match key {
                    Some(key) if super::valid_key(&key) => key,
                    Some(_) => return Err("Invalid bridge key".into()),
                    None => token()?,
                };
                let server = Server::http(("127.0.0.1", port)).map_err(|e| e.to_string())?;
                let port = server.server_addr().to_ip().unwrap().port();
                let shared = Arc::new(Shared {
                    alive: AtomicBool::new(true),
                    key: Mutex::new(key),
                    health: Mutex::new(
                        json!({"ok":true,"version":version,"shell":"desktop","ready":false,"busy":true,"loaded":false}),
                    ),
                    pending: Mutex::default(),
                });
                let state = shared.clone();
                let callback = Arc::new(dispatch);
                let handle = thread::spawn(move || {
                    while state.alive.load(Ordering::Acquire) {
                        if let Ok(Some(r)) = server.recv_timeout(Duration::from_millis(40)) {
                            let state = state.clone();
                            let callback = callback.clone();
                            if !same_origin(&r, port) {
                                respond(r, 403, &json!({"ok":false}));
                                continue;
                            }
                            thread::spawn(move || state.handle(r, &*callback));
                        }
                        let mut pending = state.pending.lock().unwrap();
                        let expired: Vec<_> = pending
                            .iter()
                            .filter(|(_, (when, _))| when.elapsed() > Duration::from_secs(30))
                            .map(|(id, _)| id.clone())
                            .collect();
                        for id in expired {
                            if let Some((_, r)) = pending.remove(&id) {
                                respond(r, 200, &json!({"ok":false,"reason":"timeout","error":"Viewer timed out"}));
                            }
                        }
                    }
                });
                *slot = Some(Listener { port, shared, thread: Some(handle) });
            }
            "rotate" => {
                let l = slot.as_ref().ok_or("Bridge is stopped")?;
                *l.shared.key.lock().unwrap() = token()?;
            }
            "stop" => *slot = None,
            "status" | "start" => {}
            _ => return Err("Unknown bridge action".into()),
        }
        Ok(slot.as_ref().map_or(Value::Null, |l| json!({"port":l.port,"key":*l.shared.key.lock().unwrap()})))
    }
    pub fn status(&self, ready: bool, busy: bool, loaded: bool) {
        if let Some(l) = self.active.lock().unwrap().as_ref() {
            let mut h = l.shared.health.lock().unwrap();
            h["ready"] = json!(ready);
            h["busy"] = json!(busy);
            h["loaded"] = json!(loaded);
        }
    }
    pub fn complete(&self, id: &str, value: &Value) {
        let item = self.active.lock().unwrap().as_ref().and_then(|l| l.shared.pending.lock().unwrap().remove(id));
        if let Some((_, r)) = item {
            respond(r, 200, value)
        }
    }
}
impl Shared {
    fn handle(&self, mut r: Request, dispatch: &impl Fn(Value) -> bool) {
        if header(&r, "Authorization") != Some(&format!("Bearer {}", self.key.lock().unwrap())) {
            return respond(r, 403, &json!({"ok":false}));
        }
        if r.method() == &Method::Get && r.url() == "/agent/health" {
            return respond(r, 200, &self.health.lock().unwrap().clone());
        }
        if r.method() != &Method::Post || r.url() != "/agent/exec" {
            return respond(r, 404, &json!({"ok":false}));
        }
        let Some(mut input) =
            body(&mut r, 128 * 1024).filter(|v| v["command"].is_string() && v.get("args").is_none_or(Value::is_object))
        else {
            return respond(r, 400, &json!({"ok":false,"reason":"invalid"}));
        };
        if !self.alive.load(Ordering::Acquire)
            || header(&r, "Authorization") != Some(&format!("Bearer {}", self.key.lock().unwrap()))
        {
            return respond(r, 403, &json!({"ok":false}));
        }
        let Ok(id) = token() else { return respond(r, 500, &json!({"ok":false})) };
        input["id"] = json!(id);
        self.pending.lock().unwrap().insert(id.clone(), (Instant::now(), r));
        if !dispatch(input) {
            if let Some((_, r)) = self.pending.lock().unwrap().remove(&id) {
                respond(r, 200, &json!({"ok":false,"reason":"unavailable","error":"Viewer is not ready"}));
            }
        }
    }
}
