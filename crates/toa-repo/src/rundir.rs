//! Run directories (docs/toa-commands.md 4.2, 4.3): where they go by default, and how they are
//! written. An official run (`kind: run`) only ever goes into a new or empty directory, so that it
//! owns it while the simulation runs; a directory assembled only for debugging may be assembled
//! again, its own files cleared first, never the results.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// The handoff file of a run directory (4.3).
pub const HANDOFF: &str = "toa-run.json";

/// The version of its format.
pub const FORMAT: &str = "run/1";

/// The SHA-256 of some bytes, in hexadecimal.
pub fn sha256(b: &[u8]) -> String {
    toa_core::hash::hex(&toa_core::hash::digest(toa_core::hash::Algorithm::Sha256, b).unwrap_or_default())
}

/// A directory name for each of `names` (test names, the short title of a plan): only
/// `A-Za-z0-9._-`, others become `-`; no name Windows keeps for devices; none an object or draft
/// name; and no two that differ only in case, the later ones getting `-2`, `-3`… (4.2).
pub fn dir_names(names: &[String]) -> Vec<String> {
    let mut taken: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for n in names {
        let mut d: String = n
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '-' })
            .collect();
        d = d.trim_matches(|c| c == '.' || c == ' ').to_string();
        if d.is_empty() {
            d = "test".into();
        }
        // a device name of Windows is what comes before the first dot: changed there, so that
        // `nul.txt` becomes `nul_.txt` (3.1)
        let stem_len = d.find('.').unwrap_or(d.len());
        // one rule with the names of objects: com0 and lpt0 too (Gemini R7-57)
        if toa_core::tree::is_windows_device(&d[..stem_len].to_ascii_lowercase()) {
            d.insert(stem_len, '_');
        }
        if toa_core::name::is_object_name(&d) || toa_core::name::is_draft_name(&d) || toa_core::name::is_reserved(&d) {
            d.push('_');
        }
        let mut pick = d.clone();
        let mut k = 2;
        while taken.contains(&pick.to_ascii_lowercase()) {
            pick = format!("{d}-{k}");
            k += 1;
        }
        taken.push(pick.to_ascii_lowercase());
        out.push(pick);
    }
    out
}

/// `run-<n>` under `dir`, n the next number not used.
pub fn next_run(dir: &Path) -> PathBuf {
    let mut max = 0u64;
    if let Ok(r) = std::fs::read_dir(dir) {
        for e in r.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if let Some(k) = n.strip_prefix("run-").and_then(|k| k.parse::<u64>().ok()) {
                max = max.max(k);
            }
        }
    }
    dir.join(format!("run-{}", max + 1))
}

/// How the directory is to be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prepared {
    /// Not there, or empty: written new.
    New,
    /// Assembled before for debugging (or as a circuit): these files of the last time, which it
    /// lists, are removed first.
    Again { written: Vec<(String, String)>, handoff: Vec<u8> },
}

fn is_empty_dir(p: &Path) -> bool {
    std::fs::read_dir(p).map(|mut r| r.next().is_none()).unwrap_or(false)
}

/// Render a file path with forward slashes for Windows separators only.
pub fn shown(p: &Path) -> String {
    let path = p.to_string_lossy();
    #[cfg(windows)]
    return path.replace('\\', "/");
    #[cfg(not(windows))]
    path.into_owned()
}

/// Check the run root and each existing directory inside it on the way to `dir`.
fn directory_chain(out: &Path, dir: &Path) -> Result<(), String> {
    let relative = dir.strip_prefix(out).expect("the directory is inside the run root");
    let mut path = out.to_path_buf();
    for component in std::iter::once(None).chain(relative.iter().map(Some)) {
        if let Some(component) = component {
            path.push(component);
        }
        match crate::fs::check_real_dir(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => return Err(format!("{e}; nothing was changed")),
        }
    }
    Ok(())
}

fn plain_at(out: &Path, rel: &str) -> Result<Vec<u8>, String> {
    let path = out.join(rel);
    directory_chain(out, path.parent().expect("a run file has a directory"))?;
    crate::fs::read_plain(&path, u64::MAX).map_err(|e| format!("{}: {e}", shown(&path)))
}

/// Whether `out` may be written for a run of `kind` (`circuit`, `debug` or `run`), and how.
pub fn prepare(out: &Path, kind: &str) -> Result<Prepared, String> {
    let leaf = out.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if toa_core::name::is_object_name(leaf) || toa_core::name::is_draft_name(leaf) || toa_core::name::is_reserved(leaf)
    {
        return Err(format!("the run directory {leaf} is named like an object or a draft (7.6)"));
    }
    directory_chain(out, out)?;
    if !out.exists() || is_empty_dir(out) {
        return Ok(Prepared::New);
    }
    if !out.is_dir() {
        return Err(format!("{} is there and is not a directory", shown(out)));
    }
    if kind == "run" {
        return Err(format!(
            "{} is there and not empty: an official run is only assembled into a new directory, so that it owns it \
             while it runs (give another -o, or none for the next run-<n>)",
            shown(out)
        ));
    }
    let not_a_run = || format!("{} is there and is not a run directory of toa: it is not replaced", shown(out));
    let handoff = plain_at(out, HANDOFF).map_err(|e| format!("{} ({e})", not_a_run()))?;
    let old: Value = serde_json::from_slice(&handoff).map_err(|_| not_a_run())?;
    let old_kind = old.get("kind").and_then(Value::as_str).unwrap_or("");
    if old_kind != kind {
        return Err(format!(
            "{} holds a run of the kind {old_kind}: only one assembled for debugging is assembled again",
            shown(out)
        ));
    }
    // the results: under the directory of the results, of the run or of each sample
    // every path the old handoff gives is one inside the run directory, or it is not toa's own
    let tampered = |what: &str, p: &str| {
        format!(
            "{}: its {} names {p:?}, no path inside the run directory: it is not as toa wrote it, and is not assembled again",
            shown(&out.join(HANDOFF)),
            what
        )
    };
    let results = old.pointer("/simulator/results").and_then(Value::as_str).unwrap_or("results").to_string();
    if !safe(&results) {
        return Err(tampered("simulator.results", &results));
    }
    let mut dirs = vec![out.join(&results)];
    for s in old.pointer("/mc/samples").and_then(Value::as_array).into_iter().flatten() {
        if let Some(d) = s.get("dir").and_then(Value::as_str) {
            if !safe(d) {
                return Err(tampered("mc.samples", d));
            }
            dirs.push(out.join(d).join(&results));
        }
    }
    for d in dirs {
        directory_chain(out, &d)?;
        if d.is_dir() && !is_empty_dir(&d) {
            return Err(format!("{} holds results: move them away first, or give another -o", shown(&d)));
        }
    }
    let list = old["written"].as_array().filter(|w| !w.is_empty()).ok_or_else(not_a_run)?;
    let mut paths = std::collections::BTreeSet::new();
    let mut written = Vec::new();
    for w in list {
        let path = w["path"].as_str().ok_or_else(not_a_run)?;
        let hash = w["sha256"].as_str().ok_or_else(not_a_run)?;
        if !safe(path) || path.eq_ignore_ascii_case(HANDOFF) || !paths.insert(path.to_ascii_lowercase()) {
            return Err(tampered("written", path));
        }
        written.push((path.to_owned(), hash.to_owned()));
    }
    Ok(Prepared::Again { written, handoff })
}

/// A path inside a run directory: every level a name of 3.1 (no `..`, drive, device name or
/// control character), so that nothing is read, written or removed outside it (chapter 11).
fn safe(rel: &str) -> bool {
    toa_core::tree::rel_path_problem(rel).is_none()
}

/// How to take back what [`write`] did, when a later step of the same call fails
/// (docs/toa-commands.md 2.8).
#[derive(Debug)]
pub enum Undo {
    /// The directory was made: it is removed (and left empty when it was there empty).
    New { out: PathBuf, was_empty: bool },
    /// Assembled again: what was done, taken back in the reverse order.
    Again { out: PathBuf, done: Vec<Done> },
}

/// One thing re-assembling did in the run directory, so that taking it back touches only that.
#[derive(Debug, Clone)]
pub enum Done {
    /// A file of the last time removed: its bytes, to put back.
    Removed(String, Vec<u8>),
    /// A directory made.
    Made(String),
    /// An empty directory of the previous assembly removed.
    RemovedDir(String),
    /// A file written where there was none.
    Wrote(String),
}

/// Write a file whole: a temporary file in its directory, renamed to it. Never through a link:
/// the target is checked before.
fn write_whole(p: &Path, b: &[u8]) -> std::io::Result<()> {
    let dir = p.parent().unwrap_or(Path::new("."));
    let tmp = crate::tmp::name_in(dir)?;
    let r = std::fs::write(&tmp, b).and_then(|_| std::fs::rename(&tmp, p));
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    crate::tmp::done(dir);
    r
}

/// Take back what re-assembling did, last first: files written removed, directories made removed
/// when empty, the files of the last time put back whole. What could not be, said.
fn undo_done(out: &Path, done: &[Done]) -> Result<(), String> {
    let mut failed = Vec::new();
    for d in done.iter().rev() {
        let r = match d {
            Done::Wrote(rel) => match std::fs::remove_file(out.join(rel)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            },
            Done::Made(rel) => {
                let _ = std::fs::remove_dir(out.join(rel));
                Ok(())
            }
            Done::RemovedDir(rel) => std::fs::create_dir(out.join(rel)),
            Done::Removed(rel, b) => write_whole(&out.join(rel), b),
        };
        if let Err(e) = r {
            let rel = match d {
                Done::Wrote(r) | Done::Made(r) | Done::RemovedDir(r) | Done::Removed(r, _) => r,
            };
            failed.push(format!("{}: {e}", shown(&out.join(rel))));
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("; "))
    }
}

/// Take back a [`write`]: `Err` with what could not be put back.
pub fn undo(u: Undo) -> Result<(), String> {
    match u {
        Undo::New { out, was_empty } => {
            std::fs::remove_dir_all(&out).map_err(|e| format!("{}: {e}", shown(&out)))?;
            if was_empty {
                std::fs::create_dir(&out).map_err(|e| format!("{}: {e}", shown(&out)))?;
            }
            Ok(())
        }
        Undo::Again { out, done } => undo_done(&out, &done),
    }
}

/// Validate every path in the old and new file lists without changing the directory.
pub fn preflight(out: &Path, prepared: &Prepared, files: &[(String, Vec<u8>)]) -> Result<(), String> {
    snapshot(out, prepared, files).map(|_| ())
}

fn snapshot(out: &Path, prepared: &Prepared, files: &[(String, Vec<u8>)]) -> Result<Vec<(String, Vec<u8>)>, String> {
    directory_chain(out, out)?;
    let mut kept = Vec::new();
    let mut owned = std::collections::BTreeSet::new();
    match prepared {
        Prepared::New => {
            if out.exists() && !is_empty_dir(out) {
                return Err(format!("{} is no longer empty; nothing was changed", shown(out)));
            }
        }
        Prepared::Again { written, handoff } => {
            if plain_at(out, HANDOFF)? != *handoff {
                return Err(format!("{} changed since it was read; nothing was changed", shown(&out.join(HANDOFF))));
            }
            for (path, hash) in written {
                let bytes = plain_at(out, path)?;
                if sha256(&bytes) != *hash {
                    return Err(format!(
                        "{} changed since it was assembled; nothing was changed",
                        shown(&out.join(path))
                    ));
                }
                owned.insert(path.as_str());
                kept.push((path.clone(), bytes));
            }
            kept.push((HANDOFF.to_owned(), handoff.clone()));
        }
    }
    for (rel, _) in files {
        if !safe(rel) || rel.eq_ignore_ascii_case(HANDOFF) {
            return Err(format!("{rel:?} is no path inside the run directory: nothing was written"));
        }
        let target = out.join(rel);
        directory_chain(out, target.parent().expect("a run file has a directory"))?;
        match std::fs::symlink_metadata(&target) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", shown(&target))),
            Ok(_) if owned.contains(rel.as_str()) && crate::fs::is_real_file(&target) => {}
            Ok(_) => {
                return Err(format!(
                    "{}: there is something here that toa did not write the last time; nothing was changed",
                    shown(&target)
                ))
            }
        }
    }
    Ok(kept)
}

/// A layout evaluator searches whole directories. Unmanaged inputs there
/// could silently change its result, even if none of our outputs collide.
fn layout_searches(out: &Path, prepared: &Prepared, files: &[(String, Vec<u8>)]) -> Result<(), String> {
    let Prepared::Again { written, .. } = prepared else { return Ok(()) };
    let managed: std::collections::BTreeSet<_> = written.iter().map(|(p, _)| p.as_str()).collect();
    let mut todo = vec![out.join("gds"), out.join("netlists")];
    let domains: std::collections::BTreeSet<_> = written
        .iter()
        .map(|(p, _)| p)
        .chain(files.iter().map(|(p, _)| p))
        .filter_map(|p| p.strip_prefix("netlists/")?.split_once('/').map(|(d, _)| d.to_ascii_lowercase()))
        .collect();
    while let Some(dir) = todo.pop() {
        match crate::fs::check_real_dir(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{}: {e}", shown(&dir))),
        }
        for child in std::fs::read_dir(&dir).map_err(|e| e.to_string())? {
            let path = child.map_err(|e| e.to_string())?.path();
            if dir == out.join("netlists")
                && !domains.contains(&path.file_name().unwrap().to_string_lossy().to_ascii_lowercase())
            {
                continue;
            }
            if crate::fs::is_real_dir(&path) {
                todo.push(path);
                continue;
            }
            let rel = shown(path.strip_prefix(out).unwrap());
            if !crate::fs::is_real_file(&path) || !managed.contains(rel.as_str()) {
                return Err(format!("unmanaged layout search input {rel}; nothing was changed"));
            }
        }
    }
    Ok(())
}

pub fn layout_preflight(out: &Path, prepared: &Prepared, files: &[(String, Vec<u8>)]) -> Result<(), String> {
    preflight(out, prepared, files)?;
    layout_searches(out, prepared, files)
}

/// Write `files` (relative paths) and the handoff into `out`: a new directory is made beside it
/// and renamed into place; one assembled again has the files of the last time removed first, and
/// put back when writing fails. What to call to take it back.
pub fn write(out: &Path, prepared: &Prepared, files: &[(String, Vec<u8>)], handoff: &Value) -> Result<Undo, String> {
    let kept = snapshot(out, prepared, files)?;
    if handoff["kind"] == "layout" {
        layout_searches(out, prepared, files)?
    }
    // the files as given, then the handoff: borrowed, never copied whole again (codex-15)
    let handoff_bytes = (serde_json::to_string_pretty(handoff).unwrap_or_default() + "\n").into_bytes();
    let all = || {
        files
            .iter()
            .map(|(rel, b)| (rel.as_str(), b.as_slice()))
            .chain(std::iter::once((HANDOFF, handoff_bytes.as_slice())))
    };
    let w = |base: &Path, rel: &str, b: &[u8]| -> Result<(), String> {
        let p = base.join(rel);
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", shown(d)))?;
        }
        std::fs::write(&p, b).map_err(|e| format!("{}: {e}", shown(&p)))
    };
    match prepared {
        Prepared::New => {
            let parent = out.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", shown(parent)))?;
            let tmp = crate::tmp::name_in(parent).map_err(|e| format!("{}: {e}", shown(parent)))?;
            let was_empty = out.is_dir();
            let r = (|| {
                for (rel, b) in all() {
                    w(&tmp, rel, b)?;
                }
                if was_empty {
                    std::fs::remove_dir(out).map_err(|e| format!("{}: {e}", shown(out)))?;
                }
                let r = std::fs::rename(&tmp, out).map_err(|e| format!("{}: {e}", shown(out)));
                if r.is_err() && was_empty {
                    let _ = std::fs::create_dir(out);
                }
                r
            })();
            if r.is_err() {
                let _ = std::fs::remove_dir_all(&tmp);
            }
            crate::tmp::done(parent);
            r.map(|_| Undo::New { out: out.to_path_buf(), was_empty })
        }
        Prepared::Again { written, .. } => {
            let mut done: Vec<Done> = Vec::new();
            let fail = |done: &[Done], m: String| -> String {
                match undo_done(out, done) {
                    Ok(()) => format!("{m}; the files of the last time were put back"),
                    Err(f) => format!("{m}; PUTTING BACK FAILED: {f}"),
                }
            };
            for (rel, b) in kept {
                match plain_at(out, &rel) {
                    Ok(current) if current == b => {}
                    Ok(_) => return Err(fail(&done, format!("{} changed during assembly", shown(&out.join(&rel))))),
                    Err(e) => return Err(fail(&done, e)),
                }
                if let Err(e) = std::fs::remove_file(out.join(&rel)) {
                    return Err(fail(&done, format!("{}: {e}", shown(&out.join(&rel)))));
                }
                done.push(Done::Removed(rel, b));
            }
            // the directories the old files leave empty
            let mut dirs: Vec<&Path> = written
                .iter()
                .flat_map(|(rel, _)| Path::new(rel).ancestors().skip(1).filter(|a| !a.as_os_str().is_empty()))
                .collect();
            dirs.sort_by_key(|d| (std::cmp::Reverse(d.components().count()), *d));
            dirs.dedup();
            for rel in dirs {
                let d = out.join(rel);
                if crate::fs::is_real_dir(&d) && is_empty_dir(&d) && std::fs::remove_dir(&d).is_ok() {
                    done.push(Done::RemovedDir(rel.to_string_lossy().into_owned()));
                }
            }
            for (rel, b) in all() {
                // each directory on its way made one by one, and recorded when it was made now
                let parts: Vec<&str> = rel.split('/').collect();
                for k in 1..parts.len() {
                    let sub = parts[..k].join("/");
                    match std::fs::create_dir(out.join(&sub)) {
                        Ok(()) => done.push(Done::Made(sub)),
                        Err(e)
                            if e.kind() == std::io::ErrorKind::AlreadyExists
                                && crate::fs::is_real_dir(&out.join(&sub)) => {}
                        Err(e) => return Err(fail(&done, format!("{}: {e}", shown(&out.join(&sub))))),
                    }
                }
                if let Err(e) = write_whole(&out.join(rel), b) {
                    return Err(fail(&done, format!("{}: {e}", shown(&out.join(rel)))));
                }
                done.push(Done::Wrote(rel.to_string()));
            }
            Ok(Undo::Again { out: out.to_path_buf(), done })
        }
    }
}

/// The files `written` lists that are not as written (4.3, `toa-evd new`): each path, and why.
pub fn changed(dir: &Path, handoff: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    // the list whole: none, empty, or an entry without its path and SHA-256, is not as toa wrote it
    let written = handoff.get("written").and_then(Value::as_array).filter(|w| !w.is_empty());
    let Some(written) = written else {
        return vec![(HANDOFF.into(), "written lists no file: not as toa wrote it".into())];
    };
    for w in written {
        let (Some(p), Some(want)) = (w.get("path").and_then(Value::as_str), w.get("sha256").and_then(Value::as_str))
        else {
            out.push((HANDOFF.into(), format!("an entry of written without its path and sha256: {w}")));
            continue;
        };
        if !safe(p) {
            out.push((p.to_string(), "not a path in the run directory".into()));
            continue;
        }
        match plain_at(dir, p) {
            Ok(b) if sha256(&b) == want => {}
            Ok(_) => out.push((p.to_string(), "changed since it was assembled".into())),
            Err(e) => out.push((p.to_string(), e.to_string())),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_names() {
        let n = |v: &[&str]| dir_names(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(n(&["gain/tt/hot", "CON", "Gain/TT/hot", "a b"]), ["gain-tt-hot", "CON_", "Gain-TT-hot-2", "a-b"]);
        assert_eq!(n(&["nul.txt", "..", "x", "COM1.a.b"]), ["nul_.txt", "test", "x", "COM1_.a.b"]);
        // made and read back, on this system
        let d = std::env::temp_dir().join(format!("toa-dirnames-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for name in n(&["nul.txt", "CON", "aux.x", "lpt9", "com0", "LPT0.log"]) {
            std::fs::create_dir_all(d.join(&name)).unwrap();
            std::fs::write(d.join(&name).join("f"), b"x").unwrap();
            assert_eq!(std::fs::read(d.join(&name).join("f")).unwrap(), b"x", "{name}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn assembled_again_or_put_back() {
        // a file of the user's stands where a directory goes: found before anything is touched
        // (review 8, M25; on Linux, the old way failed to put back, ENOTDIR), nothing changed
        let d = std::env::temp_dir().join(format!("toa-again-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let h = serde_json::json!({"kind": "debug", "written": [{"path": "input.scs", "sha256": sha256(b"old\n")}]});
        let old_h = format!("{h}\n").into_bytes();
        std::fs::write(d.join(HANDOFF), &old_h).unwrap();
        std::fs::write(d.join("input.scs"), b"old\n").unwrap();
        std::fs::write(d.join("sub"), b"mine\n").unwrap();
        let p = prepare(&d, "debug").unwrap();
        let files = [("input.scs".to_string(), b"new\n".to_vec()), ("sub/x.scs".to_string(), b"x\n".to_vec())];
        let e = write(&d, &p, &files, &h).unwrap_err();
        assert!(e.contains("nothing was changed"), "{e}");
        assert_eq!(std::fs::read(d.join(HANDOFF)).unwrap(), old_h);
        assert_eq!(std::fs::read(d.join("input.scs")).unwrap(), b"old\n");
        assert_eq!(std::fs::read(d.join("sub")).unwrap(), b"mine\n");
        // a file of the user's of the same name as a new output (Codex R8-2): never overwritten,
        // and never removed by a taking back
        std::fs::remove_file(d.join("sub")).unwrap();
        std::fs::create_dir(d.join("sub")).unwrap();
        std::fs::write(d.join("sub/x.scs"), b"mine too\n").unwrap();
        let e = write(&d, &p, &files, &h).unwrap_err();
        assert!(e.contains("did not write"), "{e}");
        assert_eq!(std::fs::read(d.join("sub/x.scs")).unwrap(), b"mine too\n");
        assert_eq!(std::fs::read(d.join("input.scs")).unwrap(), b"old\n");
        std::fs::remove_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("sub"), b"mine\n").unwrap();
        // done, then taken back as a later directory of the same call fails
        std::fs::remove_file(d.join("sub")).unwrap();
        let u = write(&d, &p, &files, &h).unwrap();
        assert_eq!(std::fs::read(d.join("input.scs")).unwrap(), b"new\n");
        undo(u).unwrap();
        assert_eq!(std::fs::read(d.join(HANDOFF)).unwrap(), old_h);
        assert_eq!(std::fs::read(d.join("input.scs")).unwrap(), b"old\n");
        assert!(!d.join("sub/x.scs").exists());
        // a new one, taken back: as it was, an empty directory
        let n = d.join("new");
        std::fs::create_dir(&n).unwrap();
        let u = write(&n, &Prepared::New, &files[..1], &h).unwrap();
        undo(u).unwrap();
        assert!(n.is_dir() && std::fs::read_dir(&n).unwrap().next().is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn undo_restores_the_removed_directories_of_the_first_assembly() {
        let home = crate::tmp::TempDir::new_in(&std::env::temp_dir()).unwrap();
        let run = home.path().join("run");
        let old = [("src/tbn-example/tb.scs".to_owned(), b"old\n".to_vec())];
        let h = serde_json::json!({"kind": "debug",
            "written": [{"path": old[0].0, "sha256": sha256(&old[0].1)}]});
        write(&run, &Prepared::New, &old, &h).unwrap();
        let prepared = prepare(&run, "debug").unwrap();
        let input = [("input.scs".to_owned(), b"new\n".to_vec())];
        let written = write(&run, &prepared, &input, &h).unwrap();
        assert!(!run.join("src").exists());
        undo(written).unwrap();
        assert_eq!(std::fs::read(run.join(&old[0].0)).unwrap(), old[0].1);
        assert!(!run.join("input.scs").exists());
    }

    #[test]
    fn official_only_new() {
        let d = std::env::temp_dir().join(format!("toa-rundir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(next_run(&d), d.join("run-1"));
        let run = d.join("run-1");
        assert_eq!(prepare(&run, "run").unwrap(), Prepared::New);
        let h = serde_json::json!({"kind": "run", "written": [{"path": "input.scs", "sha256": sha256(b"x\n")}]});
        write(&run, &Prepared::New, &[("input.scs".into(), b"x\n".to_vec())], &h).unwrap();
        assert!(changed(&run, &h).is_empty());
        assert!(prepare(&run, "run").unwrap_err().contains("new directory"));
        assert!(prepare(&run, "debug").unwrap_err().contains("kind run"));
        assert_eq!(next_run(&d), d.join("run-2"));
        std::fs::write(run.join("input.scs"), "y\n").unwrap();
        assert_eq!(changed(&run, &h)[0].0, "input.scs");
        // debugging: again, the old files gone; not with results there
        let dbg = d.join("debug");
        let h = serde_json::json!({"kind": "debug", "written": [{"path": "src/a/x.scs", "sha256": sha256(b"x\n")}]});
        write(&dbg, &Prepared::New, &[("src/a/x.scs".into(), b"x\n".to_vec())], &h).unwrap();
        let p = prepare(&dbg, "debug").unwrap();
        assert!(matches!(p, Prepared::Again { .. }));
        write(&dbg, &p, &[("input.scs".into(), b"y\n".to_vec())], &serde_json::json!({"kind": "debug"})).unwrap();
        assert!(!dbg.join("src").exists());
        std::fs::create_dir_all(dbg.join("results")).unwrap();
        std::fs::write(dbg.join("results/x"), "").unwrap();
        assert!(prepare(&dbg, "debug").unwrap_err().contains("results"));
        std::fs::create_dir_all(d.join("other")).unwrap();
        std::fs::write(d.join("other/f"), "").unwrap();
        assert!(prepare(&d.join("other"), "debug").unwrap_err().contains("not a run directory"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
