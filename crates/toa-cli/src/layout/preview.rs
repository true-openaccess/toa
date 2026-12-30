//! Project a local layout run into a Viewer envelope. No fetching or evaluation.
mod config;
mod snapshot;
use snapshot::Directory;
#[cfg(test)]
mod tests;
use super::*;
use crate::args::flag;
use crate::export::paths;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::Map;
use std::fs;
use toa_repo::fs as files;

pub(super) const OPTIONS: &[Opt] =
    &[value(None, "mode"), value(None, "map"), value(Some('o'), "out"), flag(Some('n'), "dry-run")];
const FRAME: usize = 65536;
const WORKSPACE: usize = 8 * 1024 * 1024;
const CONTROL: usize = 4 * 1024 * 1024;
const CONFIG: &str = "eval-config.json";
type Result<T> = std::result::Result<T, String>;
type Object = Map<String, Value>;

fn object(v: &Value) -> Result<&Object> {
    v.as_object().ok_or("expected a JSON object".into())
}
fn json_file(path: &Path) -> Result<(Value, String)> {
    let data = files::read_plain(path, CONTROL as u64).map_err(|e| e.to_string())?;
    let value = toa_core::source::read_json(&data).map_err(|e| format!("invalid JSON: {e}"))?;
    Ok((value, rundir::sha256(&data)))
}

struct Export {
    mode: String,
    directories: Object,
    sources: BTreeSet<PathBuf>,
    urls: BTreeMap<String, String>,
    attachments: BTreeMap<String, Vec<u8>>,
    inventory: Vec<Value>,
    index: Vec<Value>,
    remaining: usize,
    // The run inventory identifies staged netlists and GDS files.
    written: BTreeMap<String, String>,
    // External inputs can remain in place. If the local run recorded one
    // of these members, compare it without opening any audit-log path.
    verified: BTreeMap<PathBuf, String>,
}

impl Export {
    fn new(mode: String, report: &Value, config_hash: &str) -> Result<Self> {
        if report["toa"] != "run/1" || report["kind"] != "layout" || report["eval_config"] != CONFIG {
            return Err("expected a local TOA layout run/1".into());
        }
        let mut written = BTreeMap::new();
        for row in report["written"].as_array().ok_or("missing run inventory")? {
            let path = string(&row["path"])?;
            if written.insert(path.to_owned(), string(&row["sha256"])?.to_owned()).is_some() {
                return Err("duplicate run member".into());
            }
        }
        if written.remove(CONFIG).as_deref() != Some(config_hash) {
            return Err("changed eval-config.json; assemble again".into());
        }
        let mut verified = BTreeMap::new();
        for row in ["verified_files", "unlocked"].into_iter().flat_map(|k| report[k].as_array().into_iter().flatten()) {
            if row.get("path").is_none() {
                continue;
            }
            let path = PathBuf::from(string(&row["path"])?);
            let hash = string(&row["sha256"])?;
            if verified.insert(path, hash.to_owned()).is_some_and(|old| old != hash) {
                return Err("inconsistent external input hashes".into());
            }
        }
        Ok(Self {
            mode,
            directories: Object::new(),
            sources: BTreeSet::new(),
            urls: BTreeMap::new(),
            attachments: BTreeMap::new(),
            inventory: vec![],
            index: vec![],
            remaining: WORKSPACE,
            written,
            verified,
        })
    }

    fn reserve(&mut self, path: &str, length: usize) -> Result<()> {
        self.remaining = self.remaining.checked_sub(length).ok_or("workspace exceeds 8 MiB")?;
        if self.index.len() >= 512 {
            return Err("workspace exceeds 512 files".into());
        }
        self.index.push(json!({"path":path,"length":length}));
        Ok(())
    }

    fn envelope(&mut self, config: &Value) -> Result<Value> {
        let text = serde_json::to_string(config).map_err(|e| e.to_string())?;
        if text.len() > FRAME {
            return Err("virtual eval-config exceeds 64 KiB".into());
        }
        self.reserve(CONFIG, text.len())?;
        let frame = json!({"eval_config":CONFIG,"op":"record","revision":"18446744073709551615","files":self.index});
        if frame.to_string().len() > FRAME {
            return Err("Wasm file index exceeds 64 KiB".into());
        }
        let envelope = json!({"schema":"laylark.workspace_envelope","schema_version":"0.1","eval_config":text,
            "directories":std::mem::take(&mut self.directories)});
        if self.mode == "embed" && envelope.to_string().len() > CONTROL {
            return Err("embed control exceeds 4 MiB".into());
        }
        Ok(envelope)
    }
}

pub(super) fn run(out: &mut Out, p: &Parsed) -> Result<()> {
    let [dir] = p.pos.as_slice() else { return Err("export requires one local layout run directory".into()) };
    let mode = spec::once(p, "mode")?.ok_or("specify --mode web, mixed or embed")?;
    let map = spec::once(p, "map")?;
    let dest = spec::once(p, "out")?;
    let dry = p.has("dry-run");
    match mode.as_str() {
        "embed" if dest.is_some() || map.is_some() || !(dry || p.has("json")) => {
            return Err("embed writes to stdout with --json; omit -o and --map".into())
        }
        "web" | "mixed" if !dry && dest.is_none() => return Err("specify -o FILE".into()),
        "web" | "mixed" | "embed" => {}
        _ => return Err("expected --mode web, mixed or embed".into()),
    }
    let (run, export, envelope) = project(dir, mode, map, dry)?;
    if dry {
        let summary = json!({"mode":export.mode,"files":export.inventory,"workspace_bytes":WORKSPACE-export.remaining});
        out.line("preview", summary.clone(), format!("{summary:#}"));
    } else if let Some(path) = dest {
        let out_path = std::path::absolute(path).map_err(|e| e.to_string())?;
        let path = destination(out_path.parent().ok_or("missing output directory")?)?
            .join(out_path.file_name().ok_or("missing output filename")?);
        if export.sources.contains(&path) || path == run.join(CONFIG) || path == run.join("toa-run.json") {
            return Err("output would overwrite an input".into());
        }
        crate::global::writing();
        paths::write(&path, envelope.to_string().as_bytes()).map_err(|e| format!("writing envelope: {e}"))?;
        out.line("export", json!({"file":path}), format!("{}: {} preview", path.display(), export.mode));
    } else {
        let attachments: BTreeMap<_, _> =
            export.attachments.into_iter().map(|(id, b)| (id, STANDARD.encode(b))).collect();
        out.record("embed", json!({"envelope":envelope,"attachments_base64":attachments}));
    }
    Ok(())
}

fn project(dir: &str, mode: String, map: Option<String>, dry: bool) -> Result<(PathBuf, Export, Value)> {
    let run = physical(Path::new(dir))?;
    let (report, _) = json_file(&run.join("toa-run.json"))?;
    let (mut config, hash) = json_file(&run.join(CONFIG))?;
    let mut export = Export::new(mode, &report, &hash)?;
    for (path, hash) in &export.written {
        export.verified.insert(run.join(path), hash.clone());
    }
    let overrides = if let Some(path) = map {
        let file = physical(Path::new(&path))?;
        let (value, _) = json_file(&file)?;
        export.sources.insert(file);
        value
    } else {
        json!({})
    };
    export.project(&run, &mut config, &report, object(&overrides)?, dry)?;
    let envelope = export.envelope(&config)?;
    Ok((run, export, envelope))
}

pub(super) fn handoff(dir: &str, mode: &str) -> Result<Value> {
    if !matches!(mode, "mixed" | "embed" | "web") {
        return Err("invalid export mode".into());
    }
    let (_, export, envelope) = project(dir, mode.to_owned(), None, false)?;
    if mode != "embed" {
        return Ok(envelope);
    }
    let attachments: BTreeMap<_, _> = export.attachments.into_iter().map(|(id, b)| (id, STANDARD.encode(b))).collect();
    Ok(json!({"envelope":envelope,"attachments_base64":attachments}))
}
