//! Native layout opens use a run configuration or an existing GDS file.
use super::{err, member_path, Query, Viewer};
use std::path::{Path, PathBuf};
use toa_core::{object::FileItem, source};
use toa_repo::{
    assemble::{self, Hashes, LocalFiles},
    fetch, fs,
};
use toa_viewer_core::Object;

impl Viewer {
    pub(super) fn layout_path(&self, path: &Path, obj: &Object, q: &Query) -> Result<PathBuf, String> {
        // Older callers may still send the selected envelope format on open.
        if !matches!(q.mode.as_str(), "config" | "mixed" | "embed" | "web") {
            return Err("invalid layout mode".into());
        }
        let def = &obj.definition;
        match def["kind"].as_str() {
            Some("laylark") => {
                let tmp = tempfile::Builder::new().prefix("toa-viewer-").tempdir().map_err(err)?;
                let run = tmp.path().join("run");
                toa_cli::handoff(path, &run, self.list.as_deref(), "config", q.entry.as_deref())?;
                let _ = tmp.keep();
                Ok(run.join("eval-config.json"))
            }
            Some("gds") => match (def["path"].as_str(), def["file"].as_str()) {
                (Some(member), None) => member_path(path, obj, member),
                (None, Some(file)) => self.external_gds(obj, file),
                _ => Err("Expected either path or file in the GDS layout".into()),
            },
            _ => Err("Unknown layout kind".into()),
        }
    }

    fn external_gds(&self, obj: &Object, file: &str) -> Result<PathBuf, String> {
        let dep = obj
            .external
            .iter()
            .find(|d| d.file == file)
            .ok_or_else(|| format!("GDS file {file} is missing from dependencies.file"))?;
        let item =
            FileItem { file: dep.file.clone(), matches: dep.matches.clone(), sha256: dep.sha256.clone(), note: None };
        let hint = || format!("Map external GDS file {file} in workspace.source.jsonl");
        let list = self.list.as_deref().filter(|p| fetch::list_kind_of(p).0 == source::Kind::Local).ok_or_else(hint)?;
        let map = LocalFiles::of_workspace(&fetch::read_workspace(list).map_err(err)?);
        let matched =
            assemble::match_file(&map, &obj.id, &item, &mut Hashes::new()).map_err(|e| format!("{}: {e}", hint()))?;
        if !fs::is_real_file(&matched.path) {
            return Err(format!("Expected a regular GDS file for {file}"));
        }
        Ok(matched.path)
    }
}

#[cfg(test)]
mod tests;
