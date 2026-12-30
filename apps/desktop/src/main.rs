#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(windows)]
mod console;
mod menu;
mod startup;
use serde_json::{json, Value};
use std::io::Write;
use std::{path::PathBuf, sync::Mutex};
use tauri::{Emitter, Manager};
use tauri_plugin_dialog::DialogExt;
use toa_viewer_serve::{Query, Viewer};

#[derive(Default)]
struct State {
    viewer: Option<Viewer>,
    pending: Option<PathBuf>,
    current: Option<PathBuf>,
}

fn allowed_link(url: &str) -> bool {
    matches!(
        url,
        "https://true-openaccess.github.io/toa/"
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
            "snapshot" => state.lock().unwrap().pending.take(),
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
            "snapshot" | "folder" | "list" | "reload" => {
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

const HELP: &str = "TOA Viewer (TOA 0.3)
Usage: toa-viewer [DIRECTORY | SOURCE.jsonl]
       toa-viewer --serve INPUT [--ticket-file NEW_FILE]

  --serve           Browse a local directory or source list in a browser
  --ticket-file     Write a private launch URL instead of opening the browser
  --version, -V     Print the version and exit
  --help, -h        Print this help and exit";

fn main() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    if let Some(flag @ ("--version" | "-V" | "--help" | "-h" | "--serve")) = first.as_ref().and_then(|a| a.to_str()) {
        #[cfg(windows)]
        console::attach();
        match flag {
            "--serve" => {
                std::io::stdout().flush().map_err(|e| e.to_string())?;
                return toa_viewer_serve::serve(args);
            }
            "--version" | "-V" => println!("toa-viewer {} (TOA 0.3)", env!("CARGO_PKG_VERSION")),
            _ => println!("{HELP}"),
        }
        return std::io::stdout().flush().map_err(|e| e.to_string());
    }
    let startup = startup::Startup::new();
    let context = tauri::generate_context!();
    #[cfg(windows)]
    let context = {
        let mut context = context;
        context.set_default_window_icon(Some(tauri::include_image!("icons/32x32.png")));
        context
    };
    tauri::Builder::default()
        .manage(startup)
        .manage(Mutex::new(State { pending: first.map(PathBuf::from), ..State::default() }))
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
            finish_startup,
            menu::set_menu,
            menu::set_check,
            menu::set_enabled,
            menu::set_title
        ])
        .on_window_event(|window, event| {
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
