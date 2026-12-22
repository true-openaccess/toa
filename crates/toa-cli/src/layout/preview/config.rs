use super::*;

// This accepts the common subset of TOA's assembly arguments and E.5.
// In particular, ordinary dictionaries may mean byte strings in E.5.
fn argument(v: &Value, depth: u8) -> bool {
    match v {
        Value::Null | Value::Bool(_) | Value::String(_) => true,
        Value::Array(items) => depth < 50 && items.iter().all(|x| argument(x, depth + 1)),
        Value::Object(m) if depth == 0 && m.len() == 2 => match v["kind"].as_str() {
            Some("int") => v["value"]
                .as_number()
                .is_some_and(|n| n.as_str().parse::<num_bigint::BigInt>().is_ok_and(|i| i.bits() <= 333)),
            Some("num") => v["value"].as_str().is_some_and(spec::preview_num),
            _ => false,
        },
        _ => false,
    }
}

fn require(config: &Value, root: &Value, file: &Value, dirs: &BTreeMap<String, Directory>) -> Result<()> {
    let dir = string(&config["roots"][string(root)?]["path"])?;
    let name = modules::paths::file(string(file)?).ok_or("invalid module path")?;
    if !dirs.get(dir).is_some_and(|d| d.names.contains(&name)) {
        return Err(format!("missing module {name}"));
    }
    Ok(())
}

pub(super) fn selection(config: &Value, report: &Value, dirs: &BTreeMap<String, Directory>) -> Result<()> {
    if config["schema"] != "laylark.eval_config"
        || config["schema_version"] != "0.2"
        || config["roots"] != report["roots"]
        || config["load_overrides"] != report["load_overrides"]
        || config["single_cell"] != report["single_cell"]
    {
        return Err("inconsistent run or unsupported eval config".into());
    }
    let cell = &config["single_cell"];
    if cell.is_null() {
        if config["entry_root"] != report["target"]
            || report["entry"] != format!("{}:{}", string(&config["entry_file"])?, string(&config["entry_name"])?)
        {
            return Err("entry differs from run".into());
        }
        require(config, &config["entry_root"], &config["entry_file"], dirs)?;
    } else {
        if cell["root"] != report["target"]
            || ["entry_root", "entry_file", "entry_name"].iter().any(|k| config.get(k).is_some())
        {
            return Err("expected one single_cell entry".into());
        }
        require(config, &cell["root"], &cell["file"], dirs)?;
        require(config, &cell["tech"]["root"], &cell["tech"]["file"], dirs)?;
        if let Some(pos) = cell.get("pos_args") {
            if !pos.as_array().ok_or("invalid pos_args")?.iter().all(|x| argument(x, 0)) {
                return Err("unsupported preview positional argument".into());
            }
        }
        if let Some(args) = cell.get("args") {
            if !object(args)?.values().all(|x| argument(x, 0)) {
                return Err("unsupported preview keyword argument".into());
            }
        }
    }
    Ok(())
}

fn search(v: &Value, netlist: bool) -> Result<Vec<&str>> {
    let paths = v.as_array().ok_or("expected a search list")?;
    if paths.len() > 64 || (netlist && paths.is_empty()) {
        return Err("invalid search list length".into());
    }
    paths.iter().map(string).collect()
}

impl Export {
    pub(super) fn project(
        &mut self,
        run: &Path,
        config: &mut Value,
        report: &Value,
        overrides: &Object,
        dry: bool,
    ) -> Result<()> {
        let mut dirs = BTreeMap::new();
        for root in object(&config["roots"])?.values() {
            let alias = string(&root["path"])?;
            dirs.entry(alias.to_owned()).or_insert_with(Directory::default).tree = true;
        }
        if let Some(gds) = config.get("gds_search_paths") {
            for alias in search(gds, false)? {
                dirs.entry(alias.to_owned()).or_default().gds = true;
            }
        }
        if let Some(nets) = config.get("netlist_map") {
            for net in object(nets)?.values() {
                // An omitted or null list retains the original entry-root default.
                if let Some(list) = net.get("roots").filter(|v| !v.is_null()) {
                    for alias in search(list, true)? {
                        dirs.entry(alias.to_owned()).or_default().netlists.push(net.clone());
                    }
                }
            }
        }
        for (i, (alias, dir)) in dirs.iter_mut().enumerate() {
            dir.id = format!("d{:04}", i + 1);
            dir.collect(run, alias, &self.written)?;
        }
        selection(config, report, &dirs)?;
        self.capture(&dirs, overrides, dry)?;
        // Only these three directory fields change. The parser preserves numeric lexemes.
        let replace = |path: &mut Value| *path = json!(dirs[path.as_str().unwrap()].id);
        for root in config["roots"].as_object_mut().unwrap().values_mut() {
            replace(&mut root["path"]);
        }
        if let Some(list) = config.get_mut("gds_search_paths").and_then(Value::as_array_mut) {
            list.iter_mut().for_each(replace);
        }
        if let Some(nets) = config.get_mut("netlist_map").and_then(Value::as_object_mut) {
            for net in nets.values_mut() {
                if let Some(list) = net.get_mut("roots").and_then(Value::as_array_mut) {
                    list.iter_mut().for_each(replace);
                }
            }
        }
        Ok(())
    }
}
