//! Native rendering of the shared command table. Only the translated shape
//! changes on rebuild. Checks and availability can change on every selection.
use serde::Deserialize;
use std::{collections::HashMap, sync::Mutex};
use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem, MenuItemKind, PredefinedMenuItem, Submenu},
    AppHandle, State, Wry,
};

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Entry {
    Item { id: String, text: String, enabled: bool, checked: Option<bool>, shortcut: Option<String> },
    Submenu { id: String, text: String, enabled: bool, items: Vec<Entry> },
    Separator,
}

type Handles = HashMap<String, MenuItemKind<Wry>>;
#[derive(Default)]
pub struct NativeMenu(Mutex<Handles>);

// Windows WebView2 receives the key first. Registering it a second time with
// the native menu interferes with editing in the search field.
fn label(text: &str, shortcut: Option<&str>, windows: bool) -> (String, Option<String>) {
    match shortcut {
        None => (text.to_owned(), None),
        Some(key) if windows => (format!("{text}\t{key}"), None),
        Some(key) => (text.to_owned(), Some(key.replace("Ctrl+", "CmdOrCtrl+"))),
    }
}

fn build(app: &AppHandle, entry: Entry, handles: &mut Handles) -> tauri::Result<MenuItemKind<Wry>> {
    let (id, handle) = match entry {
        Entry::Separator => return Ok(MenuItemKind::Predefined(PredefinedMenuItem::separator(app)?)),
        Entry::Submenu { id, text, enabled, items } => {
            let sub = Submenu::with_id(app, id.as_str(), text, enabled)?;
            for child in items {
                let child = build(app, child, handles)?;
                sub.append(&child)?;
            }
            (id, MenuItemKind::Submenu(sub))
        }
        Entry::Item { id, text, enabled, checked, shortcut } => {
            let (name, accelerator) = label(&text, shortcut.as_deref(), cfg!(windows));
            let handle = if let Some(value) = checked {
                MenuItemKind::Check(CheckMenuItem::with_id(app, id.as_str(), name, enabled, value, accelerator)?)
            } else {
                MenuItemKind::MenuItem(MenuItem::with_id(app, id.as_str(), name, enabled, accelerator)?)
            };
            (id, handle)
        }
    };
    handles.insert(id, handle.clone());
    Ok(handle)
}

#[tauri::command]
pub fn set_menu(app: AppHandle, state: State<'_, NativeMenu>, plan: Vec<Entry>) -> Result<(), String> {
    let mut handles = Handles::new();
    let bar = Menu::new(&app).map_err(|e| e.to_string())?;
    for entry in plan {
        let item = build(&app, entry, &mut handles).map_err(|e| e.to_string())?;
        bar.append(&item).map_err(|e| e.to_string())?;
    }
    app.set_menu(bar).map_err(|e| e.to_string())?;
    *state.0.lock().unwrap() = handles;
    Ok(())
}

#[tauri::command]
pub fn set_check(state: State<'_, NativeMenu>, id: String, checked: bool) -> Result<(), String> {
    if let Some(MenuItemKind::Check(item)) = state.0.lock().unwrap().get(&id) {
        item.set_checked(checked).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn set_enabled(state: State<'_, NativeMenu>, id: String, enabled: bool) -> Result<(), String> {
    match state.0.lock().unwrap().get(&id) {
        Some(MenuItemKind::Check(item)) => item.set_enabled(enabled),
        Some(MenuItemKind::Submenu(item)) => item.set_enabled(enabled),
        Some(MenuItemKind::MenuItem(item)) => item.set_enabled(enabled),
        _ => Ok(()),
    }
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_title(window: tauri::WebviewWindow, title: String) -> Result<(), String> {
    window.set_title(&title).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_plan_preserves_unchecked_and_disabled_items() {
        let plan: Vec<Entry> = serde_json::from_value(serde_json::json!([
          {"kind":"submenu","id":"view","text":"View","enabled":true,"items":[
            {"kind":"item","id":"back","text":"Back","enabled":false,"shortcut":"Alt+Left"},
            {"kind":"separator"},
            {"kind":"submenu","id":"scope","text":"Scope","enabled":false,"items":[
              {"kind":"item","id":"scope:all","text":"All","enabled":true,"checked":false}
            ]}
          ]}
        ]))
        .unwrap();
        let Entry::Submenu { items, .. } = &plan[0] else { panic!() };
        assert!(matches!(items[0], Entry::Item { enabled: false, checked: None, .. }));
        assert!(matches!(items[1], Entry::Separator));
        let Entry::Submenu { items, enabled: false, .. } = &items[2] else { panic!() };
        assert!(matches!(items[0], Entry::Item { checked: Some(false), .. }));
    }
    #[test]
    fn shortcuts_have_one_owner() {
        assert_eq!(label("Open", Some("Ctrl+Shift+O"), true), ("Open\tCtrl+Shift+O".into(), None));
        assert_eq!(label("Open", Some("Ctrl+O"), false), ("Open".into(), Some("CmdOrCtrl+O".into())));
        assert_eq!(label("Back", Some("Alt+Left"), false).1.as_deref(), Some("Alt+Left"));
        assert_eq!(label("About", None, true), ("About".into(), None));
    }
}
