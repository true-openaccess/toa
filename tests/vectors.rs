//! The test vectors of TOA 0.2 (`spec/0.2/vectors/`) and TOA 0.3 (`spec/0.3/vectors/`),
//! run against the reference tool's library.
//!
//! The vectors give only whether an input is valid and which section it tests, never a problem
//! code (see `spec/0.2/vectors/README.md`), so these tests check results, not messages.

mod scratch;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::Value;
use toa_core::hash::{self, Algorithm};
use toa_core::name::{self, Form};
use toa_core::object;

fn vectors_dir_v(version: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../spec/{version}/vectors"))
}

fn vectors_dir() -> PathBuf {
    vectors_dir_v("0.2")
}

fn load_v(version: &str, file: &str) -> Value {
    let path = vectors_dir_v(version).join(file);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_slice(&bytes).unwrap()
}

fn load(file: &str) -> Value {
    load_v("0.2", file)
}

fn check_names_doc(doc: &Value) {
    let vectors = doc["vectors"].as_array().unwrap();
    assert!(!vectors.is_empty());
    let mut failed = Vec::new();
    for v in vectors {
        let s = v["value"].as_str().unwrap();
        let want =
            (v["object_name"].as_bool().unwrap(), v["reserved"].as_bool().unwrap(), v["draft_name"].as_bool().unwrap());
        let got = (name::is_object_name(s), name::is_reserved(s), name::is_draft_name(s));
        let form_agrees = match name::form(s) {
            Form::Object => want.0,
            Form::Reserved => want.1,
            Form::Draft => want.2,
            Form::Other => !want.0 && !want.1 && !want.2,
        };
        if got != want || !form_agrees {
            failed.push(format!("{s:?} ({}): expected {want:?}, got {got:?}", v["section"]));
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
fn names() {
    check_names_doc(&load("names.json"));
}

#[test]
fn names_03() {
    check_names_doc(&load_v("0.3", "names.json"));
}

#[test]
fn hashes_from_json_and_from_files() {
    let doc = load("hash.json");
    for v in doc["vectors"].as_array().unwrap() {
        let id = v["id"].as_str().unwrap();
        let want = v["hash"].as_str().unwrap();
        let want256 = v["sha256"].as_str().unwrap();
        // the files as written in the JSON
        let owned: Vec<(String, Vec<u8>)> = v["files"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(p, c)| (p.clone(), c.as_str().unwrap().as_bytes().to_vec()))
            .collect();
        let files: Vec<(&str, &[u8])> = owned.iter().map(|(p, b)| (p.as_str(), b.as_slice())).collect();
        assert_eq!(hash::hash_files(Algorithm::Sha1, &files).unwrap(), want, "{id}: hash");
        assert_eq!(hash::hash_files(Algorithm::Sha256, &files).unwrap(), want256, "{id}: sha256");

        // the same files as stored in spec/vectors/hash/<id>/, read byte for byte
        let dir = vectors_dir().join(v["dir"].as_str().unwrap());
        let read = toa_repo::fs::read_dir(&dir).unwrap();
        assert!(read.problems.is_empty(), "{id}: {:?}", read.problems);
        let on_disk: Vec<(&str, &[u8])> = read.files.iter().map(|(p, b)| (p.as_str(), b.as_slice())).collect();
        assert_eq!(
            hash::hash_files(Algorithm::Sha1, &on_disk).unwrap(),
            want,
            "{id}: the files on disk differ from the JSON; were line ends converted at checkout?"
        );

        // valid_object: only a set of files with a manifest is an object (2.3)
        let named = format!("doc_{want}");
        let verified = object::verify_files(&named, &files, &[], &[]);
        assert_eq!(
            verified.problems.is_empty(),
            v["valid_object"].as_bool().unwrap(),
            "{id}: valid_object; problems {:?}",
            verified.problems
        );
    }
}

/// Manifests, valid or not when an object is sealed (3.2, 3.3), each part on its own (review 8,
/// M19): whether the syntax of 3.2.3 holds (`syntax`); the value read, as JSON (`value`); a
/// failure of syntax said as one (`E_MANIFEST_*`), a failure of the fields as one of the fields;
/// valid when sealing (`valid`, the checks of content errors, as without `-f`) and when reading
/// (`reading`).
fn check_manifests_doc(doc: &Value) {
    let vectors = doc["vectors"].as_array().unwrap();
    assert!(!vectors.is_empty());
    let mut failed = Vec::new();
    for v in vectors {
        let id = v["id"].as_str().unwrap();
        let prefix = v["type"].as_str().unwrap();
        let text = v["text"].as_str().unwrap();
        let syntax = v["syntax"].as_bool().unwrap_or_else(|| panic!("{id}: no syntax"));
        let codes = |ps: &[toa_core::problem::Problem]| -> Vec<String> {
            ps.iter().filter(|p| p.is_error()).map(|p| p.code.to_string()).collect()
        };
        match toa_core::manifest::parse(text.as_bytes()) {
            Err(ps) => {
                if syntax {
                    failed.push(format!("{id}: the syntax holds, and it was refused: {ps:?}"));
                } else if !codes(&ps).iter().all(|c| c.starts_with("E_MANIFEST")) {
                    failed.push(format!("{id}: a failure of syntax said otherwise: {ps:?}"));
                }
                for (field, want) in [("valid", &v["valid"]), ("reading", &v["reading"])] {
                    if want.as_bool() != Some(false) {
                        failed.push(format!("{id}: {field} {want}, and the syntax fails"));
                    }
                }
            }
            Ok(root) => {
                if !syntax {
                    failed.push(format!("{id}: the syntax fails, and it was read"));
                    continue;
                }
                if let Some(want) = v.get("typed_value") {
                    let got = canon(&root);
                    if &got != want {
                        failed.push(format!("{id}: read as {got}, expected {want}"));
                    }
                } else if let Some(want) = v.get("value") {
                    let got = toa_core::manifest::to_json(&root);
                    if !toa_core::manifest::same_json(&got, want) {
                        failed.push(format!("{id}: read as {got}, expected {want}"));
                    }
                }
                let sealing = object::check_manifest(prefix, &root, &["toa.yaml"], object::Strictness::Sealing);
                let reading = object::check_manifest(prefix, &root, &["toa.yaml"], object::Strictness::Reading);
                for (field, ps) in [("valid", &sealing), ("reading", &reading)] {
                    let ok = !toa_core::problem::has_errors(ps);
                    if Some(ok) != v[field].as_bool() {
                        failed.push(format!("{id} ({}): expected {field} {}, problems {ps:?}", v["section"], v[field]));
                    }
                }
                if codes(&sealing).iter().any(|c| c.starts_with("E_MANIFEST")) {
                    failed.push(format!("{id}: read, and said as a failure of syntax: {sealing:?}"));
                }
            }
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
fn manifests() {
    check_manifests_doc(&load("manifests.json"));
}

#[test]
fn manifests_03() {
    check_manifests_doc(&load_v("0.3", "manifests.json"));
}

#[test]
fn noncanonical_trees() {
    let doc = load("hash.json");
    for t in doc["noncanonical_trees"].as_array().unwrap() {
        let id = t["id"].as_str().unwrap();
        let body = hash::from_hex(t["tree_body_hex"].as_str().unwrap()).unwrap();
        let tree_id = hash::hex(&hash::tree_id_of_body(Algorithm::Sha1, &body).unwrap());
        assert_eq!(tree_id, t["git_tree_id"].as_str().unwrap(), "{id}: git_tree_id");
        let valid = t["valid"].as_bool().unwrap();
        assert_eq!(hash::is_canonical_tree_body(Algorithm::Sha1, &body), valid, "{id}: canonical");

        // rebuilding the canonical tree from the listed files gives the hash of the files (7.4),
        // whatever form the stored tree has
        let mut rebuilt = hash::Dir::new();
        for e in hash::parse_tree_body(Algorithm::Sha1, &body).unwrap() {
            rebuilt.insert_file(std::str::from_utf8(&e.name).unwrap(), e.id).unwrap();
        }
        let canonical = hash::hex(&rebuilt.id(Algorithm::Sha1).unwrap());
        assert_eq!(canonical, t["hash"].as_str().unwrap(), "{id}: rebuilt");
        assert_eq!(canonical == tree_id, valid, "{id}: a tree is valid exactly when its id is the rebuilt hash");
    }
}

/// Places that name objects, conflicts and values to disclose, by the marks of the field
/// definitions (chapter 9).
fn check_places_doc(doc: &Value) {
    use toa_core::schema::{At, NameMark, Schema};
    let vectors = doc["vectors"].as_array().unwrap();
    assert!(!vectors.is_empty());
    let mut failed = Vec::new();
    for v in vectors {
        let id = v["id"].as_str().unwrap();
        let own;
        let schema: &Schema = match v.get("schema") {
            Some(s) => {
                own = Schema::parse(s).unwrap();
                &own
            }
            None => toa_types::definition(v["type"].as_str().unwrap()).unwrap(),
        };
        let root = toa_core::manifest::parse(v["text"].as_str().unwrap().as_bytes()).unwrap();
        let valid = schema.validate(&root).is_empty();
        if valid != v["valid"].as_bool().unwrap() {
            failed.push(format!("{id}: valid {valid}: {:?}", schema.validate(&root)));
        }
        let m = schema.marks(&root);
        let got: Vec<Value> = m
            .places
            .iter()
            .map(|p| {
                let mut o = serde_json::json!({
                    "pointer": p.pointer,
                    "at": p.at.as_str(),
                    "toaName": match p.mark.name { NameMark::Object => "object", NameMark::Sealed => "sealed" },
                });
                if p.mark.dependency {
                    o["toaDependency"] = true.into();
                }
                if let Some(ps) = &p.mark.prefix {
                    o["toaPrefix"] = if ps.len() == 1 {
                        ps.iter().next().unwrap().clone().into()
                    } else {
                        ps.iter().cloned().collect::<Vec<_>>().into()
                    };
                }
                o
            })
            .collect();
        if Value::Array(got.clone()) != v["places"] {
            failed.push(format!("{id}: places {got:?}"));
        }
        let conflicts: Vec<Value> = m
            .conflicts
            .iter()
            .map(|(p, at)| serde_json::json!({"pointer": p, "at": if *at == At::Key { "key" } else { "value" }}))
            .collect();
        if Value::Array(conflicts.clone()) != v["conflicts"] {
            failed.push(format!("{id}: conflicts {conflicts:?}"));
        }
        if serde_json::json!(m.disclose) != v["disclose"] {
            failed.push(format!("{id}: disclose {:?}", m.disclose));
        }
        if schema.sealed_manifest != v["sealed_manifest"].as_bool().unwrap() {
            failed.push(format!("{id}: sealed_manifest"));
        }
        if let (Some(text), Some(want)) = (v.get("manifest"), v.get("manifest_drafts")) {
            let man = toa_core::manifest::parse(text.as_str().unwrap().as_bytes()).unwrap();
            let drafts: Vec<String> = object::naming(&man)
                .into_iter()
                .filter(|n| n.path != "base" && name::is_draft_name(&n.text))
                .map(|n| format!("/{}", n.path))
                .collect();
            if serde_json::json!(drafts) != *want {
                failed.push(format!("{id}: manifest drafts {drafts:?}"));
            }
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
fn places() {
    check_places_doc(&load("places.json"));
}

#[test]
fn places_03() {
    check_places_doc(&load_v("0.3", "places.json"));
}

#[test]
fn lay_schema_lenient_reading_rejects_ckt_with_section() {
    let schema = toa_types::definition("lay").expect("built-in lay schema");
    let text = "\
kind: laylark
language: laylark_0_2
entries:
  main:
    module: src/main.lyk
    entry: top
    netlists:
      sch:
        ckt: ckt_0123456789abcdef0123456789abcdef01234567
        section: tt
";
    let root = toa_core::manifest::parse_as(text.as_bytes(), "lay.yaml").unwrap();
    assert!(!schema.validate(&root).is_empty(), "strict validate must reject ckt + section");
    assert!(!schema.validate_reading(&root).is_empty(), "lenient validate_reading must reject ckt + section");
}

#[test]
fn lay_relative_assembly_03() {
    use toa_repo::assemble::{self, Found, Objects, RelativeFormat};
    struct Dir(PathBuf);
    impl Objects for Dir {
        fn find(&mut self, name: &str) -> Result<Found, String> {
            assemble::read_found(name, name, &self.0.join(name))
        }
    }
    let doc = load_v("0.3", "lay.json");
    let vectors = doc["relative_assembly"].as_array().unwrap();
    assert!(!vectors.is_empty());
    let mut failed = Vec::new();
    let mut scratch = Vec::new();
    for v in vectors {
        let id = v["id"].as_str().unwrap();
        scratch.push(scratch::Scratch::new("toa-vectors-lay-rel", id));
        let objects = scratch.last().unwrap().join("objects");
        for (name, files) in v["objects"].as_object().unwrap() {
            for (path, text) in files.as_object().unwrap() {
                let p = objects.join(name).join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(&p, text.as_str().unwrap()).unwrap();
            }
        }
        let target = v["target"].as_str().unwrap();
        let format = match v["format"].as_str() {
            Some("spice") => Some(RelativeFormat::Spice),
            Some("spectre") => Some(RelativeFormat::Spectre),
            Some("cdl") => Some(RelativeFormat::Cdl),
            None => None,
            Some(other) => panic!("{id}: unknown format {other}"),
        };
        let valid = v["valid"].as_bool().unwrap();
        let result = assemble::assemble_circuit_relative(target, &mut Dir(objects), format);
        match (result, valid) {
            (Ok(r), true) => {
                if let Some(want_name) = v.get("entry_name").and_then(Value::as_str) {
                    if r.circuit.top != want_name {
                        failed.push(format!("{id}: top {} != {want_name}", r.circuit.top));
                    }
                }
                if let Some(want_rewritten) = v.get("rewritten").and_then(Value::as_object) {
                    let got: std::collections::BTreeMap<String, String> =
                        r.circuit.written.iter().filter(|(p, _)| *p != r.circuit.top).cloned().collect();
                    let want: std::collections::BTreeMap<String, String> =
                        want_rewritten.iter().map(|(p, t)| (p.clone(), t.as_str().unwrap().to_string())).collect();
                    if got != want {
                        failed.push(format!("{id}: rewritten\n--- got\n{got:#?}\n--- want\n{want:#?}"));
                    }
                }
            }
            (Err(_), false) => {}
            (Ok(_), false) => failed.push(format!("{id}: assembled, though valid is false")),
            (Err(ps), true) => failed.push(format!("{id}: failed, though valid is true: {ps:?}")),
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// `plans.json` (15.2, 15.4): each plan combined and expanded into its tests, the testbench's
/// defaults at the bottom; a plan that breaks the rules of a row, or whose tests lack tbn or dut,
/// is refused by the type check of tpl.
#[test]
fn plans() {
    let doc = load("plans.json");
    let mut failed = Vec::new();
    for v in doc["vectors"].as_array().unwrap() {
        let id = v["id"].as_str().unwrap();
        let tf = match toa_core::manifest::parse_as(v["text"].as_str().unwrap().as_bytes(), "tpl.yaml") {
            Ok(t) => t,
            Err(e) => {
                failed.push(format!("{id}: not read: {e:?}"));
                continue;
            }
        };
        let m = toa_core::manifest::parse(b"toa: 1\ntype: tpl\ntitle: p\n").unwrap();
        let files = vec![("toa.yaml".to_string(), Vec::new()), ("tpl.yaml".to_string(), Vec::new())];
        let o = toa_types::Object { manifest: &m, type_file: Some(&tf), files: &files };
        let refused: Vec<String> = toa_types::check_type(toa_types::TPL, &o, &toa_types::Nothing)
            .into_iter()
            .filter(|p| p.is_error() && p.code == "E_TPL")
            .map(|p| p.message)
            .collect();
        let valid = v["valid"].as_bool().unwrap();
        if valid == !refused.is_empty() {
            failed.push(format!("{id}: valid {valid}, the check says {refused:?}"));
            continue;
        }
        if !valid {
            continue;
        }
        let (tests, _) = toa_types::expand(&tf);
        let got: Vec<Value> = tests
            .iter()
            .map(|t| {
                let mut input = toa_core::manifest::to_json(&t.input);
                // the testbench's defaults lie at the bottom (15.2): what the test does not write
                for k in ["parameters", "options"] {
                    let mut merged = v["defaults"][k].as_object().cloned().unwrap_or_default();
                    for (n, x) in input[k].as_object().cloned().unwrap_or_default() {
                        merged.insert(n, x);
                    }
                    input[k] = Value::Object(merged);
                }
                serde_json::json!({"name": t.name, "input": input})
            })
            .collect();
        let want = v["tests"].as_array().unwrap();
        if got.as_slice() != want.as_slice() {
            failed.push(format!("{id}:\n got  {}\n want {}", Value::Array(got), Value::Array(want.clone())));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// `samples.json` (16.3): `samples.csv` read and checked against the range and the metrics, and
/// the statistics computed from it, the same binary64 numbers.
#[test]
fn samples() {
    let doc = load("samples.json");
    let mut failed = Vec::new();
    for v in doc["vectors"].as_array().unwrap() {
        let id = v["id"].as_str().unwrap();
        let metrics: Vec<String> =
            v["metrics"].as_array().unwrap().iter().map(|m| m.as_str().unwrap().to_string()).collect();
        let (first, last) = (v["first"].as_i64().unwrap(), v["last"].as_i64().unwrap());
        let r = toa_types::mc::check_samples(v["text"].as_str().unwrap().as_bytes(), Some(&metrics), first, last);
        let valid = v["valid"].as_bool().unwrap();
        match (r, valid) {
            (Ok(s), true) => {
                for m in &metrics {
                    let st = toa_types::mc::stats(&s.column(m).unwrap()).unwrap();
                    let mut got = serde_json::json!({"n": st.n, "failed": st.failed});
                    for (k, x) in [("mean", st.mean), ("sigma", st.sigma), ("min", st.min), ("max", st.max)] {
                        if let Some(x) = x {
                            got[k] = serde_json::json!(x);
                        }
                    }
                    let want = &v["statistics"][m];
                    // the same binary64 numbers: JSON numbers read back exactly
                    if !toa_core::manifest::same_json(&got, want) {
                        failed.push(format!("{id}/{m}: got {got}, want {want}"));
                    }
                }
            }
            (Err(_), false) => {}
            (r, _) => failed.push(format!("{id}: valid {valid}, got {:?}", r.map(|_| ()))),
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// `assembly.json` (7.6, Annex D.2): the objects written out, the input assembled for Spectre with
/// a file line for each file of `models`; the entry file, its local paths put back as the
/// placeholders, and the files rewritten, are those of the vector.
#[test]
fn assembly() {
    use toa_repo::assemble::{self, Found, Hashes, LocalEntry, LocalFiles, Objects, Owner};
    struct Dir(PathBuf);
    impl Objects for Dir {
        fn find(&mut self, name: &str) -> Result<Found, String> {
            assemble::read_found(name, name, &self.0.join(name))
        }
    }
    let doc = load("assembly.json");
    let mut failed = Vec::new();
    let mut scratch = Vec::new();
    for v in doc["vectors"].as_array().unwrap() {
        let id = v["id"].as_str().unwrap();
        scratch.push(scratch::Scratch::new("toa-vectors-assembly", id));
        let root = scratch.last().unwrap();
        let objects = root.join("objects");
        for (name, files) in v["objects"].as_object().unwrap() {
            for (path, text) in files.as_object().unwrap() {
                let p = objects.join(name).join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(&p, text.as_str().unwrap()).unwrap();
            }
        }
        let input_text = v["input"].as_str().unwrap();
        let input_node = toa_core::manifest::parse_as(input_text.as_bytes(), "evd.yaml").unwrap();
        let input = assemble::Input::of_record(&input_node, input_text.as_bytes()).unwrap();
        // a file line for each file of models, and the owner that lists them
        let files_dir = root.join("files");
        std::fs::create_dir_all(&files_dir).unwrap();
        let mut entries = Vec::new();
        let mut items = String::new();
        let mut paths: Vec<(String, String)> = Vec::new();
        let mut skipped = false;
        for m in &input.models {
            // the local path the case gives, when it gives one: made below the case's own
            // directory, as it is written, so that what the assembler is to judge is the path and
            // not a file that is not there. Windows makes no name with `"`: such a case runs on
            // Unix only, and is said skipped here
            let given = v["file_lines"].get(&m.file).and_then(Value::as_str);
            let p = match given {
                Some(g) => {
                    let p = root.join("given").join(g.trim_start_matches('/'));
                    let made =
                        std::fs::create_dir_all(p.parent().unwrap()).and_then(|()| std::fs::write(&p, "* models\n"));
                    if made.is_err() {
                        eprintln!("{id}: skipped here: the local path {g:?} cannot be made on this system");
                        skipped = true;
                        break;
                    }
                    p
                }
                None => {
                    let p = files_dir.join(&m.file);
                    std::fs::write(&p, "* models\n").unwrap();
                    p
                }
            };
            entries.push(LocalEntry {
                file: m.file.clone(),
                path: Some(p.clone()),
                object: None,
                sha256: None,
                list: root.join("workspace.source.jsonl"),
            });
            let _ = writeln!(items, "  - {{file: {}}}", m.file);
            paths.push((p.to_string_lossy().to_string(), format!("<file:{}>", m.file)));
        }
        if skipped {
            continue;
        }
        let manifest = toa_core::manifest::parse(
            format!("toa: 1\ntype: evd\ntitle: v\ndependencies:\n  file:\n{items}").as_bytes(),
        )
        .unwrap();
        let owner = Owner { name: "evd_draft-v".into(), manifest, extras: Vec::new() };
        let map = LocalFiles { file: root.join("workspace.source.jsonl"), entries };
        let run = root.join("run");
        let opts = assemble::Options { out: run.clone(), ..Default::default() };
        let result =
            assemble::assemble(&input, &owner, &mut Dir(objects.clone()), Some(&map), &mut Hashes::default(), &opts);
        // a case that stops: stopped, and nothing written, not even the run directory. Why is
        // what the case is about; the tool need not name it (README.md)
        if let Some(why) = v["stops"].as_str() {
            // the code this tool gives for each reason (a tool need not name it; this one does)
            let code = match why {
                "probe" => "E_RUN_PROBE",
                "value" | "path" => "E_RUN_INPUT",
                "names" => "E_RUN_NAMES",
                "simulator" => "E_RUN",
                "language" => "E_RUN_LANGUAGE",
                other => panic!("{id}: a reason to stop the README does not name: {other}"),
            };
            match result {
                Ok(_) => failed.push(format!("{id}: assembled, though it stops ({why})")),
                Err(_) if run.exists() => failed.push(format!("{id}: stopped ({why}), and wrote {}", run.display())),
                Err(ps) if !ps.iter().any(|p| p.code == code) => {
                    failed.push(format!("{id}: stopped, but not for its reason ({why}, {code}): {ps:?}"))
                }
                Err(_) => {}
            }
            continue;
        }
        let a = match result {
            Ok(a) => a,
            Err(ps) => {
                failed.push(format!("{id}: not assembled: {ps:?}"));
                continue;
            }
        };
        for name in v["objects"].as_object().unwrap().keys() {
            paths.push((objects.join(name).to_string_lossy().to_string(), format!("<object:{name}>")));
        }
        paths.push((run.to_string_lossy().to_string(), "<run>".into()));
        let placeholders = |t: &str| -> String {
            let mut t = t.to_string();
            for (p, ph) in &paths {
                t = t.replace(&p.replace('\\', "/"), ph).replace(p.as_str(), ph);
            }
            t
        };
        let mut written: std::collections::BTreeMap<String, String> =
            a.written.iter().map(|(p, t)| (p.clone(), placeholders(t))).collect();
        let mut entry = written.remove(&a.top).unwrap_or_default();
        // the first line of a SPICE entry file is its title: a comment of any text (README.md)
        if v["entry"].as_str().unwrap().starts_with("<title>\n") {
            entry = match entry.split_once('\n') {
                Some((_, rest)) => format!("<title>\n{rest}"),
                None => entry,
            };
        }
        if entry != v["entry"].as_str().unwrap() {
            failed.push(format!("{id}: the entry file\n--- got\n{entry}--- want\n{}", v["entry"].as_str().unwrap()));
        }
        let want: std::collections::BTreeMap<String, String> = v["rewritten"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(p, t)| (p.clone(), t.as_str().unwrap().to_string()))
            .collect();
        if written != want {
            failed.push(format!("{id}: the files rewritten\n--- got\n{written:#?}\n--- want\n{want:#?}"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn field_definition_numbers_and_patterns() {
    use toa_core::{manifest, schema::Schema};
    let mut errors = Vec::new();
    for v in load("schema.json")["vectors"].as_array().unwrap() {
        let id = v["id"].as_str().unwrap();
        let definition = Schema::parse_text(v["schema"].as_str().unwrap());
        if let Some(expected) = v["valid_definition"].as_bool() {
            if definition.is_ok() != expected {
                errors.push(format!("{id}: {definition:?}"));
            }
            continue;
        }
        let input = manifest::parse_as(v["input"].as_str().unwrap().as_bytes(), "type.yaml").unwrap();
        let problems = definition.unwrap().validate(&input);
        if problems.is_empty() != v["valid"].as_bool().unwrap() {
            errors.push(format!("{id}: {problems:?}"));
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn unique_json_member_names() {
    use toa_core::source::{self, Kind};
    let mut errors = Vec::new();
    for v in load("sources.json")["vectors"].as_array().unwrap() {
        let id = v["id"].as_str().unwrap();
        let input = v["input"].as_str().unwrap().as_bytes();
        let valid = v["valid"].as_bool().unwrap();
        if v["kind"] == "removal" {
            let result = toa_repo::library::read_removal(input, v["object"].as_str().unwrap());
            if result.is_ok() != valid {
                errors.push(format!("{id}: {result:?}"));
            }
            continue;
        }
        let strict = source::read(input, true, Kind::Local, source::MAX_VOLUME, "");
        let lenient = source::read(input, false, Kind::Local, source::MAX_VOLUME, "");
        let objects: Vec<_> = source::merged_objects(&lenient.lines).into_iter().map(|o| o.object).collect();
        let expected: Vec<_> = v["objects"].as_array().unwrap().iter().map(|o| o.as_str().unwrap()).collect();
        if strict.problems.is_empty() != valid || objects != expected || lenient.warnings.is_empty() != valid {
            errors.push(format!(
                "{id}: strict {:?}, lenient {:?}, objects {objects:?}",
                strict.problems, lenient.warnings
            ));
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

/// The reader of the subset against `scripts/spec/yamlsub.py` (review 8, section 6): the texts of
/// `manifests.json` and texts made from them by small changes are read by both, and both must agree
/// on whether the syntax holds and on the value read. Which rule is named is not compared: a tool
/// need not name the same one. Python 3.10 or later is needed; without it the test is skipped,
/// except under CI (`CI` set), where it fails.
#[test]
fn the_subset_as_yamlsub_reads_it() {
    let Some(python) = python() else {
        assert!(std::env::var_os("CI").is_none(), "no Python 3.10 or later to run yamlsub.py");
        eprintln!("skipped: no Python 3.10 or later to run yamlsub.py");
        return;
    };
    let doc = load("manifests.json");
    let mut texts: Vec<Vec<u8>> = Vec::new();
    for v in doc["vectors"].as_array().unwrap() {
        texts.push(v["text"].as_str().unwrap().as_bytes().to_vec());
    }
    // small changes, the same every run
    const PIECES: &[&str] = &[
        " ", "  ", "\n", "- ", "-", ":", ": ", "#", " #", "'", "\"", "[", "]", "{", "}", ",", ", ", "|", "|-", "|+",
        "a", "x: ", "1", "1.0", "1.0e+9", ".inf", "\\", "\\n", "\t", "~", "null", "true", "007", "1e-9", "? ", "&a",
        "\u{85}", "\u{2028}", "é",
    ];
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = |n: usize| -> usize {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        usize::try_from(seed % n.max(1) as u64).unwrap()
    };
    let base = texts.clone();
    for t in &base {
        for _ in 0..40 {
            let mut m = t.clone();
            for _ in 0..1 + next(3) {
                let at = next(m.len() + 1);
                match next(4) {
                    0 | 1 => {
                        let piece = PIECES[next(PIECES.len())].as_bytes();
                        m.splice(at..at, piece.iter().copied());
                    }
                    2 => {
                        let end = (at + 1 + next(4)).min(m.len());
                        if at < end {
                            m.drain(at..end);
                        }
                    }
                    _ => {
                        // a line said twice
                        let s = m[..at].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
                        let e = m[at..].iter().position(|&b| b == b'\n').map_or(m.len(), |i| at + i + 1);
                        let line = m[s..e].to_vec();
                        m.splice(e..e, line);
                    }
                }
            }
            // what yamlsub.py takes is UTF-8: a change inside a character makes no useful case
            if std::str::from_utf8(&m).is_ok() {
                texts.push(m);
            }
        }
    }
    texts.sort();
    texts.dedup();

    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut child = std::process::Command::new(&python)
        .arg("-I")
        .arg(dir.join("ci/yamlsub-diff.py"))
        .arg(dir.join("../scripts/spec"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let input: String = texts.iter().map(|t| t.iter().map(|b| format!("{b:02x}")).collect::<String>() + "\n").collect();
    let mut stdin = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || {
        use std::io::Write;
        stdin.write_all(input.as_bytes()).unwrap();
    });
    let out = child.wait_with_output().unwrap();
    writer.join().unwrap();
    assert!(out.status.success(), "yamlsub-diff.py failed");
    let readings: Vec<Value> =
        String::from_utf8(out.stdout).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(readings.len(), texts.len());

    let mut failed = Vec::new();
    for (t, r) in texts.iter().zip(&readings) {
        let shown = String::from_utf8_lossy(t);
        if r.get("fault").is_some() {
            failed.push(format!("{shown:?}: {}", r["why"]));
            continue;
        }
        match (toa_core::manifest::parse(t), r["ok"].as_bool().unwrap()) {
            (Ok(n), true) => {
                if canon(&n) != r["v"] {
                    failed.push(format!("{shown:?}: read as {} here, as {} by yamlsub.py", canon(&n), r["v"]));
                }
            }
            (Err(_), false) => {}
            (Ok(_), false) => failed.push(format!("{shown:?}: read here, refused by yamlsub.py: {}", r["why"])),
            (Err(ps), true) => failed.push(format!("{shown:?}: read by yamlsub.py, refused here: {}", ps[0])),
        }
    }
    assert!(failed.is_empty(), "{} of {} texts read differently:\n{}", failed.len(), texts.len(), failed.join("\n"));
}

/// A value as `tests/ci/yamlsub-diff.py` writes it.
fn canon(n: &toa_core::manifest::Node) -> Value {
    use toa_core::manifest::Value as V;
    match &n.value {
        V::Null => Value::Null,
        V::Bool(b) => Value::Bool(*b),
        V::Int(i) => serde_json::json!({"i": i.to_string()}),
        V::Float(f) if f.is_nan() => serde_json::json!({"f": "nan"}),
        V::Float(f) => serde_json::json!({"f": f.to_bits().to_string()}),
        V::Str(s) => serde_json::json!({"s": s}),
        V::Seq(items) => Value::Array(items.iter().map(canon).collect()),
        V::Map(entries) => {
            serde_json::json!({"m": entries.iter().map(|(k, v)| serde_json::json!([k.text, canon(v)])).collect::<Vec<_>>()})
        }
    }
}

/// A Python of 3.10 or later: `TOA_TEST_PYTHON`, or `python3`, or `python`.
fn python() -> Option<String> {
    let names: Vec<String> = match std::env::var("TOA_TEST_PYTHON") {
        Ok(p) => vec![p],
        Err(_) => vec!["python3".into(), "python".into()],
    };
    names.into_iter().find(|p| {
        std::process::Command::new(p)
            .args(["-c", "import sys; sys.exit(0 if sys.version_info >= (3, 10) else 1)"])
            .output()
            .is_ok_and(|o| o.status.success())
    })
}
