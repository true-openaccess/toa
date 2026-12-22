use super::*;

fn https(url: &str) -> bool {
    // Deliberately narrow URL subset. The consumer must separately approve
    // origins and check resolved addresses. TOA never resolves a hostname.
    let Some((host, path)) = url.strip_prefix("https://").and_then(|s| s.split_once('/')) else { return false };
    let labels: Vec<_> = host.split('.').collect();
    host.len() <= 253
        && !host.bytes().any(|b| b.is_ascii_uppercase())
        && labels.len() >= 2
        && labels.iter().all(|s| {
            !s.is_empty()
                && s.len() <= 63
                && !s.starts_with('-')
                && !s.ends_with('-')
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && labels.last().is_some_and(|s| {
            s.len() >= 2
                && s.bytes().all(|b| b.is_ascii_alphabetic())
                && !matches!(
                    s.to_ascii_lowercase().as_str(),
                    "local" | "localhost" | "internal" | "lan" | "home" | "arpa" | "invalid" | "test" | "onion"
                )
        })
        && path.split('/').all(|p| {
            !matches!(p, "" | "." | "..") && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
        })
}

#[derive(Default)]
pub(super) struct Directory {
    pub id: String,
    pub tree: bool,
    pub gds: bool,
    pub netlists: Vec<Value>,
    pub names: BTreeSet<String>,
    pub root: PathBuf,
}

impl Directory {
    pub(super) fn collect(&mut self, run: &Path, alias: &str, written: &BTreeMap<String, String>) -> Result<()> {
        let path = Path::new(alias);
        if !path.is_absolute() {
            safe(alias.strip_prefix("./").unwrap_or(alias))?
        }
        self.root = physical(&run.join(path))?;
        if self.tree {
            // A module mount is a source tree. Include nested data files and
            // caller-local GDS, but never follow links outside the tree.
            let mut pending = vec![String::new()];
            while let Some(prefix) = pending.pop() {
                for item in fs::read_dir(self.root.join(&prefix)).map_err(|e| e.to_string())? {
                    let item = item.map_err(|e| e.to_string())?;
                    let leaf = item.file_name().into_string().map_err(|_| "invalid filename")?;
                    if leaf.starts_with('.') {
                        continue;
                    }
                    let name = format!("{prefix}{leaf}");
                    safe_name(&name)?;
                    if files::is_real_dir(&item.path()) {
                        pending.push(format!("{name}/"));
                    } else {
                        self.names.insert(name);
                        if self.names.len() >= 512 {
                            return Err("workspace exceeds 512 files".into());
                        }
                    }
                }
            }
        } else if self.gds || !path.is_absolute() {
            // Only staged products belong to this project, not the report
            // or other files the user has placed beside the run.
            let rel = self.root.strip_prefix(run).map_err(|_| "staged directory outside run")?;
            let prefix = format!("{}/", rundir::shown(rel));
            self.names.extend(written.keys().filter_map(|key| key.strip_prefix(&prefix).map(str::to_owned)));
        } else {
            // An in-place netlist often shares a parent with unrelated files.
            for net in &self.netlists {
                self.names.extend(netlists::preview_files(&self.root, net, WORKSPACE)?);
            }
        }
        if self.names.is_empty() {
            return Err(format!("empty or unsupported preview directory {alias}"));
        }
        let mut parts = BTreeMap::new();
        for name in &self.names {
            safe_name(name)?;
            for end in name.match_indices('/').map(|(i, _)| i).chain([name.len()]) {
                let part = &name[..end];
                let shape = (part, end == name.len());
                if parts.insert(part.to_ascii_lowercase(), shape).is_some_and(|old| old != shape) {
                    return Err("case or file/directory conflict".into());
                }
            }
        }
        Ok(())
    }
}

fn safe_name(name: &str) -> Result<()> {
    if tree::rel_path_problem(name).is_some() || name.len() + 6 > 1024 || name.split('/').count() >= 64 {
        return Err(format!("invalid virtual filename {name:?}"));
    }
    Ok(())
}

impl Export {
    pub(super) fn capture(&mut self, dirs: &BTreeMap<String, Directory>, overrides: &Object, dry: bool) -> Result<()> {
        // A short key must identify exactly one member. -n prints the fully qualified keys.
        let mut targets = BTreeMap::new();
        for (key, value) in overrides {
            let target = string(value)?;
            if target != "text" && !https(target) {
                return Err(format!("{key}: expected text or a public HTTPS URL"));
            }
            let mut matches = dirs.values().flat_map(|d| {
                d.names.iter().filter_map(move |name| {
                    let path = format!("{}/{name}", d.id);
                    (key == name || key == &path).then_some(path)
                })
            });
            let path = matches.next().ok_or_else(|| format!("unknown mapped file {key}"))?;
            if matches.next().is_some() || targets.insert(path, target).is_some() {
                return Err(format!("ambiguous or duplicate map key {key}; use the paths from -n"));
            }
        }
        // Leave space for configuration and directory metadata in the
        // embed message. Larger text can use the same attachments as GDS.
        let mut inline_left = CONTROL * 3 / 4;
        for d in dirs.values() {
            let local = self.mode == "mixed" && !d.names.iter().any(|n| targets.contains_key(&format!("{}/{n}", d.id)));
            let mut table = Object::new();
            for name in &d.names {
                let path = format!("{}/{name}", d.id);
                let file = d.root.join(name);
                let data = files::read_member(&d.root, name, self.remaining as u64)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| format!("missing {path}"))?;
                self.reserve(&path, data.len())?;
                let digest = rundir::sha256(&data);
                if self.verified.get(&file).is_some_and(|expected| expected != &digest) {
                    return Err(format!("changed input {path}; assemble again"));
                }
                self.sources.insert(file);
                let binary = d.gds
                    || name.to_ascii_lowercase().ends_with(".gds")
                    || data.starts_with(&[0, 6, 0, 2])
                    || std::str::from_utf8(&data).is_err();
                let source = if local {
                    "local"
                } else if let Some(url) = targets.get(&path) {
                    *url
                } else if self.mode == "embed" && (binary || data.len() > inline_left) {
                    "blob"
                } else if binary && dry {
                    "needs-url"
                } else {
                    "text"
                };
                let mut entry = json!({"sha256":digest,"size":data.len()});
                self.inventory.push(json!({"path":path,"source":source,"size":data.len()}));
                match source {
                    "local" | "needs-url" => {}
                    "text" if binary => return Err(format!("{path}: binary file needs an HTTPS URL in --map")),
                    "text" => {
                        inline_left = inline_left.saturating_sub(data.len());
                        entry["text"] = Value::String(String::from_utf8(data).map_err(|e| e.to_string())?);
                    }
                    "blob" => {
                        let key = format!("b{:04}", self.attachments.len() + 1);
                        entry["blob"] = json!(key);
                        self.attachments.insert(key, data);
                    }
                    url => {
                        if self.urls.insert(url.to_owned(), digest.clone()).is_some_and(|old| old != digest) {
                            return Err("one HTTPS resource maps to different input bytes".into());
                        }
                        entry["src"] = json!(url);
                    }
                }
                table.insert(name.clone(), entry);
            }
            let item = if local { json!({"path":json_path(&d.root)?,"allow":table}) } else { json!({"files":table}) };
            self.directories.insert(d.id.clone(), item);
        }
        Ok(())
    }
}
