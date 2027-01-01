#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod auto_bridge;
#[cfg(windows)]
mod console;
mod menu;
mod startup;
use serde_json::{json, Value};
use std::io::Write;
use std::{path::PathBuf, sync::Mutex};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::DialogExt;
use toa_viewer_serve::{Query, Viewer};

#[derive(Default)]
struct State {
    launch: Option<auto_bridge::Launch>,
    initial: Option<std::thread::JoinHandle<Result<(PathBuf, Viewer), String>>>,
    viewer: Option<Viewer>,
    pending: Option<PathBuf>,
    current: Option<PathBuf>,
}

fn allowed_link(url: &str) -> bool {
    matches!(
        url,
        "https://true-openaccess.github.io/toa/"
            | "https://plain-analog.github.io/"
            | "https://plain-analog.github.io/zh/"
            | "https://github.com/true-openaccess/toa"
            | "https://github.com/true-openaccess/toa/releases"
    ) || url
        .strip_prefix("https://github.com/true-openaccess/toa/releases/tag/viewer-v")
        .is_some_and(|version| semver::Version::parse(version).is_ok())
}

#[tauri::command]
async fn request(app: tauri::AppHandle, q: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<Mutex<State>>();
        let action = q["action"].as_str().ok_or("missing action")?;
        let path = match action {
            "snapshot" => {
                let mut state = state.lock().unwrap();
                if let Some(task) = state.initial.take() {
                    if state.pending.is_none() {
                        let (path, viewer) = task.join().map_err(|_| "Initial load failed")??;
                        state.current = Some(path);
                        state.viewer = Some(viewer);
                    }
                }
                state.pending.take()
            }
            "git_times" => {
                let root =
                    state.lock().unwrap().viewer.as_ref().ok_or("No library open")?.export_directory().to_owned();
                return Ok(json!(toa_viewer_serve::commits(&root)));
            }
            "load_path" => {
                Some(PathBuf::from(q["path"].as_str().filter(|s| !s.is_empty()).ok_or("Missing input path")?))
            }
            "save_path" => {
                let out = q["out"].as_str().filter(|s| !s.is_empty()).ok_or("Missing output path")?;
                let file = std::path::absolute(out).map_err(|e| e.to_string())?;
                let mut query: Query = serde_json::from_value(q).map_err(|e| e.to_string())?;
                query.action = "export".into();
                state.lock().unwrap().viewer.as_ref().ok_or("No library open")?.save_export(&query, &file)?;
                return Ok(json!({"out":file}));
            }
            "reload" => state.lock().unwrap().current.clone(),
            "link" => {
                let url = q["url"].as_str().ok_or("Missing URL")?;
                if !allowed_link(url) {
                    return Err("Unknown link".into());
                }
                tauri_plugin_opener::open_url(url, None::<&str>).map_err(|e| e.to_string())?;
                return Ok(Value::Null);
            }
            "export" => {
                let query: Query = serde_json::from_value(q).map_err(|e| e.to_string())?;
                let root =
                    state.lock().unwrap().viewer.as_ref().ok_or("No library open")?.export_directory().to_owned();
                let picked = app
                    .dialog()
                    .file()
                    .set_directory(root)
                    .set_file_name(query.export_name())
                    .add_filter("JSON", &["json"])
                    .blocking_save_file();
                if let Some(file) = picked {
                    let path = file.into_path().map_err(|e| e.to_string())?;
                    state.lock().unwrap().viewer.as_ref().ok_or("No library open")?.save_export(&query, &path)?;
                }
                return Ok(Value::Null);
            }
            "folder" | "list" => {
                let dialog = app.dialog().file();
                let picked = if action == "folder" {
                    dialog.blocking_pick_folder()
                } else {
                    dialog.add_filter("TOA source", &["jsonl"]).blocking_pick_file()
                };
                let Some(file) = picked else { return Ok(Value::Null) };
                Some(file.into_path().map_err(|e| e.to_string())?)
            }
            _ => None,
        };
        let mut state = state.lock().unwrap();
        if let Some(path) = path {
            let path = std::path::absolute(path).map_err(|e| e.to_string())?;
            state.viewer = Some(Viewer::load(&path).map_err(|e| e.to_string())?);
            state.current = Some(path);
        }
        let Some(viewer) = state.viewer.as_ref() else { return Ok(json!({"objects":[],"catalog":{},"warnings":[]})) };
        match action {
            "snapshot" | "folder" | "list" | "reload" | "load_path" => {
                let mut data = json!(viewer.snapshot);
                data["loaded"] = Value::Bool(true);
                Ok(data)
            }
            "reveal" => {
                tauri_plugin_opener::reveal_item_in_dir(viewer.directory(q["id"].as_str().unwrap_or_default())?)
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            _ => viewer.request(serde_json::from_value(q).map_err(|e| e.to_string())?),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
fn finish_startup(window: tauri::WebviewWindow, startup: tauri::State<'_, startup::Startup>) -> Result<(), String> {
    startup.finish(&window)
}

#[tauri::command]
fn bridge(app: AppHandle, action: String) -> Result<Value, String> {
    let handle = app.clone();
    let dispatch = move |data: Value| handle.emit_to("main", "agent-request", data).is_ok();
    let service = app.state::<toa_viewer_serve::Bridge>();
    let version = env!("CARGO_PKG_VERSION");
    if action == "attach" {
        // Only publish connection details once the front end has installed its listener.
        let launch = app.state::<Mutex<State>>().lock().unwrap().launch.take();
        if let Some(mut launch) = launch {
            let info = service.start(version, launch.port, launch.key.take(), dispatch)?;
            if let Err(error) = launch.announce(&info) {
                service.manage("stop", version, |_| false)?;
                return Err(error.to_string());
            }
            return Ok(info);
        }
        return service.manage("status", version, dispatch);
    }
    service.manage(&action, version, dispatch)
}
#[tauri::command]
fn agent_status(app: AppHandle, ready: bool, busy: bool, loaded: bool) {
    app.state::<toa_viewer_serve::Bridge>().status(ready, busy, loaded);
}
#[tauri::command]
fn agent_result(app: AppHandle, id: String, result: Value) {
    app.state::<toa_viewer_serve::Bridge>().complete(&id, &result);
}

const HELP: &str = "TOA Viewer (TOA 0.3)
Usage: toa-viewer [DIRECTORY | SOURCE.jsonl]
       toa-viewer --panel-push [--port P] [--key K] [--no-browser] [--url-file PATH]
                  [--lang en|zh] [--theme light|dark] [--timeout SEC] INPUT
       toa-viewer --panel-exec --port P [--key K] [--timeout SEC] COMMAND [--arg KEY=VALUE] [--json KEY=JSON]
       toa-viewer --agent-bridge [--port P] [--key K] [--url-file NEW_FILE] [INPUT]
       toa-viewer --agent-exec --port P [--key K] [--timeout SEC] COMMAND [--arg KEY=VALUE] [--json KEY=JSON]

  --panel-push   Send a library once. Reuse the panel port and key for hot refresh.
  --panel-exec   Control an open offline panel (TOA_PANEL_KEY).
  --agent-bridge Start a desktop window with a loopback bridge. Use TOA_AGENT_KEY or --key.
  --agent-exec   Control a connected desktop window (TOA_AGENT_KEY).
  --url-file     Create a private panel launch file or desktop JSON with url, port and key.
  --timeout      1..120 seconds (push 60, panel command 15, desktop command 30).
  --version, -V  Print the version and exit
  --help, -h     Print this help and exit
Use commands to discover operations. Environment keys take precedence over --key.";

fn main() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let mut first = args.next();
    let mut launch = None;
    if let Some(flag) = first.as_ref().and_then(|a| a.to_str()).filter(|v| v.starts_with('-')) {
        #[cfg(windows)]
        console::attach();
        match flag {
            "--agent-bridge" => {
                let mut options =
                    auto_bridge::Launch::parse(args, std::env::var("TOA_AGENT_KEY").ok()).unwrap_or_else(|e| {
                        eprintln!("{e}");
                        std::process::exit(2)
                    });
                first = options.input.take().map(PathBuf::into_os_string);
                launch = Some(options);
            }
            "--panel-push" | "--panel-exec" | "--agent-exec" => {
                let (code, value) = toa_viewer_serve::run_cli(flag, args);
                println!("{value}");
                let _ = std::io::stdout().flush();
                std::process::exit(code)
            }
            "--version" | "-V" => println!("toa-viewer {} (TOA 0.3)", env!("CARGO_PKG_VERSION")),
            "--help" | "-h" => println!("{HELP}"),
            _ => {
                eprintln!("Unknown option. Use --help.");
                std::process::exit(2)
            }
        }
        if launch.is_none() {
            return std::io::stdout().flush().map_err(|e| e.to_string());
        }
    }
    // Parse and verify the initial library in parallel with WebView creation.
    let initial = first.map(|input| {
        std::thread::spawn(move || {
            let path = std::path::absolute(input).map_err(|e| e.to_string())?;
            let viewer = Viewer::load_without_git(&path).map_err(|e| e.to_string())?;
            Ok((path, viewer))
        })
    });
    let context = tauri::generate_context!();
    let startup = startup::Startup::new(&context.config().identifier);
    #[cfg(windows)]
    let context = {
        let mut context = context;
        context.set_default_window_icon(Some(tauri::include_image!("icons/32x32.png")));
        context
    };
    tauri::Builder::default()
        .manage(startup)
        .manage(toa_viewer_serve::Bridge::default())
        .manage(Mutex::new(State { initial, launch, ..State::default() }))
        .manage(menu::NativeMenu::default())
        .menu(tauri::menu::Menu::new)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "exit" | "quit" => app.exit(0),
            id => {
                let _ = app.emit_to("main", "menu", id);
            }
        })
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            request,
            bridge,
            agent_result,
            agent_status,
            finish_startup,
            startup::startup_theme,
            menu::set_menu,
            menu::set_check,
            menu::set_enabled,
            menu::set_title
        ])
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                let _ = window.state::<toa_viewer_serve::Bridge>().manage("stop", "", |_| false);
            }
            if let tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) = event {
                window.state::<Mutex<State>>().lock().unwrap().pending = paths.first().cloned();
                let _ = window.emit("open-drop", ());
            }
        })
        .run(context)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::allowed_link;

    #[test]
    fn only_the_two_plain_analog_landing_pages_are_allowed() {
        assert!(allowed_link("https://plain-analog.github.io/"));
        assert!(allowed_link("https://plain-analog.github.io/zh/"));
        for url in [
            "http://plain-analog.github.io/",
            "https://plain-analog.github.io",
            "https://plain-analog.github.io/zh",
            "https://plain-analog.github.io/zh/extra",
            "https://plain-analog.github.io/?redirect=other",
            "https://plain-analog.github.io/zh/#fragment",
            "https://plain-analog.github.io.invalid/",
        ] {
            assert!(!allowed_link(url), "{url}");
        }
    }

    #[test]
    fn only_project_pages_and_exact_viewer_tags_can_leave_the_webview() {
        let repo = "https://github.com/true-openaccess/toa";
        assert!(allowed_link("https://true-openaccess.github.io/toa/"));
        assert!(allowed_link(repo));
        assert!(allowed_link(&format!("{repo}/releases")));
        for version in ["0.1.1", "1.0.0+build.2", "2.0.0-rc.1"] {
            assert!(allowed_link(&format!("{repo}/releases/tag/viewer-v{version}")));
        }
        for suffix in [
            "/releases/",
            "/releases/tag/v0.3.3",
            "/releases/tag/spec-0.3-r1",
            "/releases/tag/viewer-v01.2.3",
            "/releases/tag/viewer-v1.2",
            "/releases/tag/viewer-v1.2.3/extra",
            "/releases/tag/viewer-v1.2.3?next=other",
            "/releases/tag/viewer-v1.2.3#fragment",
            "/releases/tag/viewer-v1.2.3%2f..",
        ] {
            assert!(!allowed_link(&format!("{repo}{suffix}")), "{suffix}");
        }
        for url in [
            "https://true-openaccess.github.io/toa/other",
            "https://github.com.invalid/true-openaccess/toa",
            "http://github.com/true-openaccess/toa",
            "file:///local",
            "javascript:alert(1)",
        ] {
            assert!(!allowed_link(url), "{url}");
        }
    }
}
