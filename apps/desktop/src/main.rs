mod menu;
use serde_json::{json, Value};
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
                if !matches!(url, "https://true-openaccess.org" | "https://github.com/true-openaccess/toa") {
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
fn main() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    if matches!(first.as_ref().and_then(|a| a.to_str()), Some("--version" | "-V")) {
        println!("toa-viewer {} (TOA 0.3)", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("--serve")) {
        return toa_viewer_serve::serve(args);
    }
    tauri::Builder::default()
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
        .run(tauri::generate_context!())
        .map_err(|e| e.to_string())
}
