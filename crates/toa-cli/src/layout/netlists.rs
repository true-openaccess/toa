use super::*;
use toa_repo::assemble::{assemble_circuit_relative, RelativeFormat};
use toa_types::{netlist::Lang, places};

// Keep the original parent as the authorization boundary. In particular,
// never copy just the first file of a netlist with relative includes.
// LL G.6/H.6: section declarations partition the file, while an
// include with a selector opens a section in another file.
#[derive(PartialEq, Eq)]
struct Edge {
    target: String,
    section: Option<String>,
    lang: Lang,
    cdl: bool,
}

fn edges(text: &str, initial: Lang, cdl: bool, section: Option<&str>) -> Result<Vec<Edge>, String> {
    let mut result = vec![];
    let mut block = None;
    let mut names = BTreeSet::new();
    let mut selected = false;
    let mut matched = false;
    let mut active_cdl = cdl;
    for stmt in places::portable_stmts(text, initial, cdl) {
        // G.2.6: switching back to SPICE never restores CDL within this file.
        if matches!(places::portable_language_switch(&stmt), Some("spice" | "spectre")) {
            active_cdl = false;
            continue;
        }
        let words = &stmt.words;
        let Some(head) = words.first() else { continue };
        let key = if stmt.lang == Lang::Spice || head.text.starts_with('.') {
            head.text.to_ascii_lowercase()
        } else {
            head.text.clone()
        };
        let fold =
            |s: &str| if stmt.lang == Lang::Spice && !active_cdl { s.to_ascii_lowercase() } else { s.to_owned() };
        if key == "section" || key == ".lib" && words.len() == 2 {
            let name = &words.get(1).ok_or("missing section name")?.text;
            if block.is_some() || name.starts_with(['"', '\'']) || !names.insert(fold(name)) {
                return Err(format!("invalid or duplicate section {name}"));
            }
            selected = section.is_some_and(|s| fold(s) == fold(name));
            matched |= selected;
            block = Some(name.clone());
            continue;
        }
        if key == "endsection" || key == ".endl" {
            let name = block.take().ok_or("unexpected section end")?;
            if words.get(1).is_some_and(|w| fold(&w.text) != fold(&name)) {
                return Err("mismatched section end".into());
            }
            selected = false;
            continue;
        }
        if section.is_some() != selected || block.is_some() && !selected {
            continue;
        }
        let Some(inc) = places::include_place(&stmt) else { continue };
        let selector = if key == ".lib" {
            Some(words.get(2).ok_or("missing .lib section")?.text.clone())
        } else if key == "include" && words.len() > 2 {
            let rest = words[2..].iter().map(|w| w.text.as_str()).collect::<String>();
            Some(rest.strip_prefix("section=").filter(|s| !s.is_empty()).ok_or("invalid include section")?.to_owned())
        } else {
            None
        };
        result.push(Edge { target: inc.text, section: selector, lang: stmt.lang, cdl: active_cdl });
    }
    if block.is_some() || section.is_some() && !matched || section.is_none() && !names.is_empty() {
        return Err("missing or unterminated netlist section".into());
    }
    Ok(result)
}
fn infer<T: PartialEq>(mut scan: impl FnMut(Lang, bool) -> Result<T, String>) -> Result<T, String> {
    let mut failures = Vec::new();
    let mut accepted = None;
    for (name, lang, cdl) in
        [("spice", Lang::Spice, false), ("cdl", Lang::Spice, true), ("spectre", Lang::Spectre, false)]
    {
        match scan(lang, cdl) {
            Err(why) => failures.push(format!("{name}: {why}")),
            Ok(result) => {
                if accepted.as_ref().is_some_and(|previous| previous != &result) {
                    return Err("ambiguous external includes; specify format".into());
                }
                accepted = Some(result);
            }
        }
    }
    accepted.ok_or_else(|| failures.join("; "))
}

fn resolve_include(root: &Path, file: &Path, target: &str) -> Result<(PathBuf, PathBuf), String> {
    if Path::new(target).is_absolute()
        || target.contains(['\\', ':'])
        || target.split('/').any(|s| s.eq_ignore_ascii_case(".git"))
    {
        return Err(format!("unsafe include {target}"));
    }
    for dir in [file.parent().unwrap(), root] {
        let req = dir.join(target);
        let rel = req.strip_prefix(root).map_err(|_| "outside netlist root")?;
        let mut depth = 0usize;
        for c in rel.components() {
            match c {
                std::path::Component::Normal(_) => depth += 1,
                std::path::Component::CurDir => (),
                std::path::Component::ParentDir if depth > 0 => depth -= 1,
                _ => return Err(format!("unsafe include {target}")),
            }
        }
        if let Some(actual) = modules::paths::candidate(root, &rundir::shown(rel))? {
            return Ok((req, actual));
        }
    }
    Err(format!("missing include {target}"))
}

#[derive(PartialEq, Eq)]
struct Include {
    requested: PathBuf,
    actual: PathBuf,
    section: Option<String>,
}

// Share only immutable file contents between attempts. The visited sections,
// active stack and include sequence belong to one initial dialect.
fn traverse(
    path: &Path,
    files: &mut BTreeMap<PathBuf, Vec<u8>>,
    section: Option<&str>,
    initial: Lang,
    cdl: bool,
    load: &mut impl FnMut(&Path) -> Result<Vec<u8>, String>,
) -> Result<Vec<Include>, String> {
    let root = path.parent().ok_or("missing netlist parent")?;
    let mut result = Vec::new();
    let mut stack = vec![(path.to_owned(), true, initial, cdl, section.map(str::to_owned))];
    let mut active = BTreeSet::new();
    let mut done = BTreeSet::new();
    while let Some((file, entering, lang, cdl, section)) = stack.pop() {
        let key = (file.clone(), lang as u8, cdl, section.clone());
        if !entering {
            active.remove(&key);
            done.insert(key);
            continue;
        };
        if done.contains(&key) {
            continue;
        }
        if !active.insert(key) {
            return Err(format!("netlist include cycle: {}", file.display()));
        }
        let text = std::str::from_utf8(&files[&file]).map_err(|_| format!("{}: not UTF-8", file.display()))?;
        let list = edges(text, lang, cdl, section.as_deref())?;
        stack.push((file.clone(), false, lang, cdl, section));
        for inc in list {
            let (requested, actual) = resolve_include(root, &file, &inc.target)?;
            if let std::collections::btree_map::Entry::Vacant(entry) = files.entry(actual.clone()) {
                entry.insert(load(&actual)?);
            }
            stack.push((actual.clone(), true, inc.lang, inc.cdl, inc.section.clone()));
            result.push(Include { requested, actual, section: inc.section });
        }
    }
    Ok(result)
}

// Assembly and preview must follow the same dialect, section and include rules.
fn includes(
    path: &Path,
    files: &mut BTreeMap<PathBuf, Vec<u8>>,
    binding: &Value,
    mut load: impl FnMut(&Path) -> Result<Vec<u8>, String>,
) -> Result<Vec<Include>, String> {
    let mut scan = |lang, cdl| traverse(path, files, binding["section"].as_str(), lang, cdl, &mut load);
    match binding["format"].as_str() {
        Some("spectre") => scan(Lang::Spectre, false),
        Some(format) => scan(Lang::Spice, format == "cdl"),
        None => infer(scan),
    }
}

pub(super) fn preview_files(root: &Path, binding: &Value, mut budget: usize) -> Result<BTreeSet<String>, String> {
    let top = string(&binding["path"])?;
    safe(top)?;
    let path = root.join(top);
    let mut load = |p: &Path| {
        let data = toa_repo::fs::read_plain(p, budget as u64).map_err(|e| e.to_string())?;
        budget -= data.len();
        Ok::<_, String>(data)
    };
    let mut files = BTreeMap::from([(path.clone(), load(&path)?)]);
    let mut names = BTreeSet::from([top.to_owned()]);
    for inc in includes(&path, &mut files, binding, load)? {
        let rel = inc.actual.strip_prefix(root).map_err(|_| "include outside netlist root")?;
        names.insert(rundir::shown(rel));
    }
    Ok(names)
}

fn external(
    inputs: &mut Inputs,
    owner: &str,
    logical: &str,
    path: &Path,
    bytes: Vec<u8>,
    binding: &Value,
    copy: bool,
) -> Result<Value, String> {
    let root = path.parent().ok_or("missing netlist parent")?;
    let mut files = BTreeMap::from([(path.to_owned(), bytes)]);
    let selected = includes(path, &mut files, binding, read);
    if copy && !matches!(&selected, Ok(list) if list.is_empty()) {
        let detail = selected.err().map_or(String::new(), |e| format!(": {e}"));
        return Err(format!("--copy-netlists requires a self-contained netlist{detail}"));
    }
    let mut locks = BTreeMap::new();
    for inc in selected? {
        let lock = inputs.reverse(owner, &inc.requested, &inc.actual, &files[&inc.actual], true)?;
        let current = locks.entry(inc.actual).or_insert(None);
        *current = (*current).max(lock);
    }
    for (actual, lock) in locks {
        let rel = actual.strip_prefix(root).map_err(|_| "include outside netlist root")?;
        inputs.coverage.add(
            "netlist",
            &actual,
            &files[&actual],
            Origin::external(lock),
            json!({"owner":owner,"logical":logical,"rel":rundir::shown(rel)}),
        )?;
    }
    Ok(
        json!({"path":path.file_name().and_then(|s|s.to_str()).ok_or("invalid netlist file name")?,"roots":[json_path(root)?]}),
    )
}

pub(super) fn prepare(
    plan: &mut Plan,
    owner: &str,
    original: &Value,
    overrides: &Value,
    cli_netlists: &[String],
    db: &mut Registry,
    inputs: &mut Inputs,
) -> Result<(), String> {
    let mut dirs = json!({});
    let mut map = json!({});
    let effective: BTreeMap<_, _> = pairs(original).chain(pairs(overrides)).collect();
    let mut number = 0;
    for (logical, binding) in &effective {
        let mut value = if let Some(ckt) = binding.as_str().or_else(|| binding["ckt"].as_str()) {
            let format = match binding["format"].as_str() {
                Some("spice") => Some(RelativeFormat::Spice),
                Some("spectre") => Some(RelativeFormat::Spectre),
                Some("cdl") => Some(RelativeFormat::Cdl),
                None => None,
                _ => return Err("invalid netlist format".into()),
            };
            let relative = assemble_circuit_relative(ckt, db, format)
                .map_err(|ps| ps.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "))?;
            number += 1;
            let dir = format!("netlists/nl-{number:04}");
            dirs[*logical] = json!(dir);
            let top =
                json!({"path":relative.circuit.top,"format":relative.format.as_str(),"roots":[format!("./{dir}")]});
            // UsedFile.object is the computed hash even for a draft. Recover
            // the original owner and hash the input before circuit rewriting.
            for (id, hash) in &relative.circuit.circuits {
                for file in relative.circuit.files.iter().filter(|f| &f.object == hash) {
                    let path = physical(&db.0[id].dir.join(&file.file))?;
                    inputs.coverage.add(
                        "netlist",
                        &path,
                        &read(&path)?,
                        Origin::object(id),
                        json!({"owner":id,"logical":logical,"rel":file.file}),
                    )?;
                }
            }
            for (rel, text) in relative.circuit.written {
                plan.files.push((format!("{dir}/{rel}"), text.into_bytes()))
            }
            top
        } else {
            let dep = string(&binding["file"])?;
            let (p, b) = if overrides.get(*logical).is_some()
                && cli_netlists.iter().any(|arg| arg.split_once('=').is_some_and(|(key, _)| key == *logical))
                && !inputs.declared(owner, dep)
                && Path::new(dep).is_file()
            {
                let p = physical(Path::new(dep))?;
                let b = read(&p)?;
                inputs.unlocked.push(json!({"netlist":logical,"path":json_path(&p)?,"sha256":rundir::sha256(&b)}));
                inputs.coverage.add("netlist", &p, &b, Origin::Unlocked("cli_file"), json!({"logical":logical}))?;
                (p, b)
            } else {
                let Some((p, b)) = inputs.lookup_file(owner, dep, plan.assembly)? else { continue };
                let lock = inputs.reverse(owner, Path::new(dep), &p, &b, false)?;
                inputs.coverage.add(
                    "netlist",
                    &p,
                    &b,
                    Origin::external(lock),
                    json!({"owner":owner,"logical":logical,"file":dep}),
                )?;
                (p, b)
            };
            let mut v = external(inputs, owner, logical, &p, b.clone(), binding, plan.copy_netlists)?;
            if plan.copy_netlists {
                number += 1;
                let dir = format!("netlists/nl-{number:04}");
                dirs[*logical] = json!(dir);
                let leaf = p.file_name().and_then(|s| s.to_str()).ok_or("invalid netlist file name")?;
                plan.files.push((format!("{dir}/{leaf}"), b));
                v = json!({"path":leaf,"roots":[format!("./{dir}")]});
            }
            for k in ["section", "format"] {
                if let Some(x) = binding.get(k) {
                    v[k] = x.clone()
                }
            }
            v
        };
        map[*logical] = value.clone();
        if plan.config.get("single_cell").is_some() {
            value.as_object_mut().unwrap().remove("roots");
            plan.config["single_cell"]["netlists"][*logical] = value;
        }
    }
    if !effective.is_empty() {
        plan.config["netlist_map"] = map
    }
    plan.report["netlist_dirs"] = dirs;
    plan.report["netlists"] = json!({"original":pairs(original).collect::<BTreeMap<_,_>>(),"effective":effective});
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inferred_edges(text: &str, section: Option<&str>) -> Result<Vec<(String, Option<String>)>, String> {
        infer(|lang, cdl| Ok(edges(text, lang, cdl, section)?.into_iter().map(|e| (e.target, e.section)).collect()))
    }

    #[test]
    fn infer_from_successful_dialects_only() {
        let text = ".LIB TT\n.include \"a.sp\"\n.ENDL TT\n";
        assert_eq!(inferred_edges(text, Some("tt")).unwrap()[0].0, "a.sp");
        let err = inferred_edges(text, Some("missing")).err().unwrap();
        for name in ["spice:", "cdl:", "spectre:"] {
            assert!(err.contains(name), "{err}");
        }
        let text = ".LIB TT\n.include \"a.sp\"\n.ENDL TT\n.LIB tt\n.include \"b.sp\"\n.ENDL tt\n";
        assert_eq!(inferred_edges(text, Some("tt")).unwrap()[0].0, "b.sp");
        // Only CDL preserves the dollar parameter and treats // as part of a path.
        let mixed = ".include $model=x\n.include a//b\n";
        assert!(inferred_edges(mixed, None).err().unwrap().contains("specify format"));
        assert!(inferred_edges(".INCLUDE \"a.sp\" ; comment\n", None).is_ok());
    }
}
