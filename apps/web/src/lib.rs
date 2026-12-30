//! Single-worker ABI. Each request gets its own instance and owns its input
//! and output buffers. No pointers from the caller are dereferenced by Rust.
use serde_json::{json, Value};
use std::{cell::RefCell, collections::BTreeMap};
#[cfg(not(target_os = "wasi"))]
use toa_core::{name, source};
#[cfg(not(target_os = "wasi"))]
use toa_viewer_core::{External, Library};

#[derive(Default)]
struct Session {
    buffer: Vec<u8>,
    files: BTreeMap<String, Vec<u8>>,
}
thread_local! {static SESSION:RefCell<Session>=RefCell::default();}
#[no_mangle]
pub extern "C" fn reserve(size: usize) -> *mut u8 {
    SESSION.with_borrow_mut(|s| {
        s.buffer.resize(size, 0);
        s.buffer.as_mut_ptr()
    })
}
#[no_mangle]
pub extern "C" fn add(split: usize) {
    SESSION.with_borrow_mut(|s| {
        let bytes = s.buffer.split_off(split);
        let path = String::from_utf8_lossy(&s.buffer).into_owned();
        s.files.insert(path, bytes);
    });
}
#[no_mangle]
pub extern "C" fn output() -> *const u8 {
    SESSION.with_borrow(|s| s.buffer.as_ptr())
}
#[no_mangle]
pub extern "C" fn execute() -> usize {
    SESSION.with_borrow_mut(|s| {
        let result = run(s).unwrap_or_else(|error| json!({"error":error}));
        s.buffer = serde_json::to_vec(&result).unwrap();
        s.buffer.len()
    })
}

#[cfg(target_os = "wasi")]
fn run(s: &mut Session) -> Result<Value, String> {
    use std::path::Path;
    let args: Value = serde_json::from_slice(&s.buffer).map_err(|e| e.to_string())?;
    let root = Path::new("/library");
    let target = root.join(args["path"].as_str().ok_or("missing path")?);
    let mode = args["mode"].as_str().ok_or("missing mode")?;
    let dest = if mode == "rnl" { root } else { Path::new("/run") };
    toa_cli::handoff(&target, dest, None, mode, args["entry"].as_str())
}

#[cfg(not(target_os = "wasi"))]
fn run(s: &mut Session) -> Result<Value, String> {
    let mut library = Library::default();
    let mut paths = BTreeMap::new();
    for (path, bytes) in std::mem::take(&mut s.files) {
        if path == source::LIBRARY_LIST || path.starts_with("library.source/") && path.ends_with(source::SUFFIX) {
            let r = source::read(&bytes, false, source::Kind::Library, source::MAX_VOLUME, &path);
            library.warnings.extend(r.warnings);
            library.lines.extend(r.lines);
            continue;
        }
        let mut offset = 0;
        for part in path.split('/') {
            offset += part.len() + 1;
            if offset >= path.len() {
                break;
            }
            if !name::is_object_name(part) && !name::is_draft_name(part) {
                continue;
            }
            let dir = &path[..offset - 1];
            if paths.entry(part.to_string()).or_insert(dir.to_owned()) != dir {
                return Err(format!("duplicate {part}"));
            }
            let tree = library.trees.entry(part.to_owned()).or_default();
            let rel = &path[offset..];
            for (i, _) in rel.match_indices('/') {
                let sub = rel[..i].to_string();
                if !tree.dirs.contains(&sub) {
                    tree.dirs.push(sub)
                }
            }
            tree.files.push((rel.to_string(), bytes));
            break;
        }
    }
    let snapshot = library.snapshot(|_, item| External::unchecked(item));
    Ok(json!({"snapshot":snapshot,"paths":paths}))
}
