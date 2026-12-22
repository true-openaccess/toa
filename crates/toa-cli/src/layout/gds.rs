//! Build one unambiguous search tree for all reachable callers.
use super::*;

fn normalized(s: &str) -> Result<&str, String> {
    let rel = s.trim_start_matches("./");
    safe(rel)?;
    Ok(rel)
}
fn check(b: &[u8], v: &Value, source: &str) -> Result<(), String> {
    if !matches!(b, [0, 6, 0, 2, 0, 3..=5, ..] | [0, 6, 0, 2, 2, 88, ..]) {
        return Err(format!("{source}: invalid GDSII HEADER"));
    }
    if v["size"].as_u64().is_some_and(|size| size != b.len() as u64)
        || v["md5"].as_str().is_some_and(|s| !s.eq_ignore_ascii_case(&toa_types::lay::md5_hex(b)))
    {
        return Err(format!("{source}: GDS size or md5 mismatch"));
    }
    Ok(())
}
fn object(db: &Registry, data: &Data, inputs: &mut Inputs, n: &str) -> Result<Vec<u8>, String> {
    let d = data.get(n).filter(|v| v["kind"] == "gds").ok_or_else(|| format!("expected a GDS object: {n}"))?;
    let b = if let Some(rel) = d["path"].as_str() {
        read(&db.0[n].dir.join(rel))?
    } else {
        inputs.mapped(n, string(&d["file"])?)?.1
    };
    check(&b, d, n)?;
    Ok(b)
}
#[derive(Default)]
struct Search {
    files: BTreeMap<String, (Vec<u8>, Vec<String>)>,
    parts: BTreeMap<String, (String, bool)>,
}
impl Search {
    fn add(&mut self, key: &str, b: Vec<u8>, source: &str) -> Result<(), String> {
        let mut path = String::new();
        for part in key.split('/') {
            if !path.is_empty() {
                path.push('/')
            }
            path.push_str(part);
            let entry = (path.clone(), path == key);
            if self.parts.insert(path.to_lowercase(), entry.clone()).is_some_and(|p| p != entry) {
                return Err(format!("GDS case or directory conflict at {key}"));
            }
        }
        if let Some((old, names)) = self.files.get_mut(key) {
            names.push(source.into());
            if *old != b {
                return Err(format!("conflicting GDS bytes for {key}: {}", names.join(", ")));
            }
        } else {
            self.files.insert(key.into(), (b, vec![source.into()]));
        }
        Ok(())
    }
}
pub(super) fn prepare(
    plan: &mut Plan,
    loaded: &[modules::Loaded],
    explicit: &Value,
    db: &Registry,
    data: &Data,
    inputs: &mut Inputs,
) -> Result<(), String> {
    let mut search = Search::default();
    let mut bound = BTreeSet::new();
    for (rel, v) in pairs(explicit) {
        let key = normalized(rel)?;
        let target = string(v)?;
        let b = if db.0.contains_key(target) {
            object(db, data, inputs, target)?
        } else {
            let b = read(Path::new(target))?;
            check(&b, &Value::Null, target)?;
            inputs.unlocked.push(json!({"gds":key,"path":target,"sha256":rundir::sha256(&b)}));
            b
        };
        search.add(key, b, target)?;
        bound.insert(key);
    }
    let mut dynamic = BTreeSet::new();
    let mut referenced = BTreeSet::new();
    let mut roots = BTreeSet::new();
    for l in loaded {
        roots.insert(&l.root);
        if l.dynamic_gds {
            dynamic.insert(&l.root);
        }
        for key in &l.gds {
            referenced.insert((&l.root, normalized(key)?));
        }
    }
    let mut declared = BTreeSet::new();
    for root in roots {
        let Some(d) = data.get(root) else { continue };
        for (rel, v) in pairs(&d["gds"]) {
            let key = normalized(rel)?;
            declared.insert((root, key));
            if !dynamic.contains(root) && !referenced.contains(&(root, key)) {
                continue;
            }
            let (b, source) = if let Some(n) = v["object"].as_str() {
                (object(db, data, inputs, n)?, format!("{root}/{n}"))
            } else {
                let dep = string(&v["file"])?;
                let b = inputs.mapped(root, dep)?.1;
                check(&b, v, dep)?;
                (b, format!("{root}/{dep}"))
            };
            search.add(key, b, &source)?;
        }
    }
    for l in loaded {
        let root = physical(Path::new(string(&plan.config["roots"][&l.root]["path"])?))?;
        let caller = inputs::inside(&root, &l.file)?;
        let dir = caller.parent().unwrap();
        for raw in &l.gds {
            let key = normalized(raw)?;
            if dir.join(key).try_exists().map_err(|e| e.to_string())? {
                inputs::inside(&root, &rundir::shown(dir.join(key).strip_prefix(&root).unwrap()))?;
                if search.files.contains_key(key) {
                    return Err(format!("{}: local {key} shadows staged GDS", l.file));
                }
            } else if !declared.contains(&(&l.root, key)) && !bound.contains(key) {
                return Err(format!("{}: undeclared GDS {key}; bind with --gds-file", l.root));
            }
        }
        if dynamic.contains(&l.root) {
            for key in search.files.keys() {
                if !declared.contains(&(&l.root, key.as_str())) && !bound.contains(key.as_str()) {
                    return Err(format!("{}: dynamic GDS may select undeclared {key}", l.root));
                }
                if dir.join(key).try_exists().map_err(|e| e.to_string())? {
                    return Err(format!("{}: local {key} could shadow staged GDS", l.file));
                }
            }
        }
    }
    if !search.files.is_empty() {
        plan.config["gds_search_paths"] = json!([json_path(&plan.dir.join("gds"))?]);
        for (key, (b, sources)) in search.files {
            plan.report["gds"][&key] = json!(sources);
            plan.files.push((format!("gds/{key}"), b));
        }
    }
    Ok(())
}
