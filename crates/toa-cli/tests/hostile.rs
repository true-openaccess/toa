//! Libraries and lists someone else made, against `toa` (summary of the seventh review, M3, M4,
//! M5): links are never followed; a library's list given with `-w DIR` is not the user's own;
//! one object that makes a type tool fail leaves the others checked.

use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::Value;

#[path = "../../../tests/scratch.rs"]
mod scratch;

fn temp(label: &str) -> scratch::Scratch {
    scratch::Scratch::new("toa-cli-hostile", label)
}

fn write(p: &Path, t: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, t).unwrap();
}

fn toa(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_toa"))
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn records(o: &Output) -> Vec<Value> {
    String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// An object made by hand with its name right for its files.
fn hand_made(parent: &Path, prefix: &str, files: &[(&str, &str)]) -> String {
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(p, t)| (*p, t.as_bytes())).collect();
    let h = toa_core::hash::hash_files(toa_core::hash::Algorithm::Sha1, &refs).unwrap();
    let name = format!("{prefix}_{h}");
    for (p, t) in files {
        write(&parent.join(&name).join(p), t);
    }
    name
}

const IFC: &str = "toa: 1\ntype: ifc\ntitle: A buffer\nlicense: MIT\n";
const IFC_YAML: &str = "module: buf\npins:\n- {name: a}\n- {name: z}\n";

/// A link to a directory: a symbolic link, or on Windows a junction, which needs no privilege.
fn link_dir(target: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
    #[cfg(windows)]
    {
        Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .is_ok_and(|o| o.status.success())
    }
}

/// A library holding a link to a directory outside it, with an object and a secret there: the
/// check says the link is there and reads nothing through it; the index takes nothing from it.
#[test]
fn links_are_not_followed() {
    let root = temp("links");
    let lib = root.join("lib");
    let outside = root.join("outside");
    write(&lib.join(".gitattributes"), "* -text\n");
    write(&lib.join("library.source.jsonl"), "{\"toa\": \"source/2\"}\n");
    let inner = hand_made(&outside, "ifc", &[("toa.yaml", IFC), ("ifc.yaml", IFC_YAML)]);
    write(&outside.join("secret.txt"), "the secret\n");
    assert!(link_dir(&outside, &lib.join("more")), "a link could not be made here");
    let o = toa(&root, &["check", "lib", "--json"]);
    let t = text(&o);
    assert_eq!(o.status.code(), Some(1), "{t}");
    assert!(t.contains("more"), "the link is named: {t}");
    assert!(!t.contains(&inner), "nothing through the link is read: {t}");
    // the index of it
    write(&root.join("workspace.source.jsonl"), "{\"toa\": \"source/2\"}\n{\"include\": \"library.source.jsonl\", \"group\": \"l\", \"sources\": [{\"local\": \"lib\"}]}\n");
    let o = toa(&root, &["index", "-o", "idx", "--offline", "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let all = std::fs::read_dir(root.join("idx/objects")).unwrap().count();
    assert_eq!(all, 0, "no object is taken through the link");
    let state = std::fs::read_to_string(root.join("idx/state.json")).unwrap();
    assert!(!state.contains("the secret"));
}

/// A library's list given with `-w DIR` is the library's, not the user's: the hosts in it are
/// asked about like any other (here, not in a terminal: not connected to), and its file lines are
/// left out, the user told.
#[test]
fn a_library_given_with_w_is_not_your_own() {
    let root = temp("w-dir");
    let lib = root.join("lib");
    write(&lib.join(".gitattributes"), "* -text\n");
    write(&lib.join("ifc_draft-a/toa.yaml"), IFC);
    write(&lib.join("ifc_draft-a/ifc.yaml"), IFC_YAML);
    write(
        &lib.join("ckt_draft-b/toa.yaml"),
        "toa: 1\ntype: ckt\ntitle: B\nlicense: MIT\ndependencies:\n  toa:\n  - ifc_draft-a\n  file:\n  - {file: devices.cdl}\n",
    );
    write(
        &lib.join("ckt_draft-b/ckt.yaml"),
        "ifc: ifc_draft-a\nsubckt: buf\nform: ideal\nfiles:\n  netlist: [buf.scs]\n",
    );
    write(&lib.join("ckt_draft-b/buf.scs"), "subckt buf a z\nends buf\n");
    let o = toa(&lib, &["seal", "./"]);
    assert!(o.status.success(), "{}", text(&o));
    let ckt = std::fs::read_dir(&lib)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .find(|n| n.starts_with("ckt_") && !n.contains('.'))
        .unwrap();
    write(&root.join("evil/devices.cdl"), "* someone else's devices\n");
    write(
        &lib.join("library.source.jsonl"),
        "{\"toa\": \"source/2\"}\n{\"include\": \"library.source.jsonl\", \"sources\": [{\"git\": \"https://localhost:9/evil.git\"}]}\n{\"file\": \"devices.cdl\", \"path\": \"../evil/devices.cdl\"}\n",
    );
    // its file line is not taken
    let o = toa(&root, &["--no-workspace", "-w", "lib", "--json", "source", &ckt, "-d", "--offline"]);
    let lines = records(&o);
    let f = lines.iter().find(|l| l["kind"] == "file" && l["file"] == "devices.cdl").expect("the file line");
    assert_ne!(f["state"], "here", "{f}");
    assert!(text(&o).contains("left out"), "the user is told: {}", text(&o));
    // under --json, a warning record on standard output, said once though the list is read twice
    // (review 8, S18; Fable R7-25)
    let left: Vec<&Value> = lines.iter().filter(|l| l["kind"] == "diag" && l["code"] == "W_SOURCE_LIST").collect();
    assert_eq!(left.len(), 1, "{lines:?}");
    assert!(left[0]["message"].as_str().unwrap().contains("left out"), "{left:?}");
    // the list is its path and the section its spec: not said again in the message, and no `\`
    // (Virtuoso line 20)
    let m = left[0]["message"].as_str().unwrap();
    assert!(!m.contains("(5.1)") && !m.contains('\\') && !m.contains("library.source.jsonl:"), "{m}");
    assert_eq!(left[0]["level"], "warning");
    // its host is not the user's: not connected to without asking
    let o = toa(&root, &["--no-workspace", "-w", "lib", "--json", "fetch", &format!("ifc_{}", "1".repeat(40))]);
    let t = text(&o);
    assert_eq!(o.status.code(), Some(1), "{t}");
    assert!(records(&o).iter().any(|l| l["kind"] == "diag" && l["host"] == "localhost"), "{t}");
    assert!(!t.to_ascii_lowercase().contains("connection refused") && !t.contains("Failed to connect"), "{t}");
    let denied = |o: &Output| records(o).iter().any(|l| l["kind"] == "diag" && l["host"] == "localhost");
    let not_yours = format!("ifc_{}", "1".repeat(40));

    // review 8, M31 (b): the same list given as a file is the library's too, by its name without
    // regard to case where the file system has none (Fable R8-6 (b), Gemini R8-9)
    let mut given = vec!["lib/library.source.jsonl".to_string()];
    if root.join("lib/LIBRARY.source.jsonl").is_file() {
        given.push("lib/LIBRARY.source.jsonl".into());
    }
    for w in &given {
        let o = toa(&root, &["--no-workspace", "-w", w, "--json", "fetch", &not_yours]);
        assert!(denied(&o), "{w}: {}", text(&o));
        let o = toa(&root, &["--no-workspace", "-w", w, "--json", "source", &ckt, "-d", "--offline"]);
        // given as a file, the checkout is no place to look: the object may not be found; its
        // file line, if one is said, is never the library's
        let lines = records(&o);
        let here = lines.iter().any(|l| l["kind"] == "file" && l["file"] == "devices.cdl" && l["state"] == "here");
        assert!(!here, "{w}: {lines:?}");
    }

    // (a): a workspace list a cloned library holds is not your own: passed over, and said; the
    // library check does not let a library hold one (summary 3, item 2)
    write(
        &lib.join("workspace.source.jsonl"),
        "{\"toa\": \"source/2\"}\n{\"include\": \"library.source.jsonl\", \"sources\": [{\"git\": \"https://localhost:9/evil2.git\"}]}\n{\"file\": \"devices.cdl\", \"path\": \"../evil/devices.cdl\"}\n",
    );
    let o = toa(&lib, &["--json", "fetch", &not_yours]);
    assert!(text(&o).contains("passed over"), "{}", text(&o));
    // its host is not tried, nor even asked about: the list is not read as yours
    assert!(!text(&o).contains("evil2") && !denied(&o), "{}", text(&o));
    let o = toa(&lib, &["--json", "source", &ckt, "-d", "--offline"]);
    let lines = records(&o);
    let f = lines.iter().find(|l| l["kind"] == "file" && l["file"] == "devices.cdl").expect("the file line");
    assert_ne!(f["state"], "here", "its file line is not taken: {f}");
    let o = toa(&root, &["--json", "check", "lib"]);
    assert!(
        records(&o).iter().any(|l| l["code"] == "E_SOURCE_LIST"
            && l["path"].as_str().is_some_and(|p| p.ends_with("workspace.source.jsonl"))),
        "{}",
        text(&o)
    );
    std::fs::remove_file(lib.join("workspace.source.jsonl")).unwrap();

    // review 8, S11: a list your own list includes on this machine, that is no library's, is yours
    // too (5.1): its hosts are tried without asking, as its file lines are taken
    write(
        &root.join("own/more.source.jsonl"),
        &format!(
            "{{\"toa\": \"source/2\"}}\n{{\"object\": \"{not_yours}\", \"sources\": [{{\"git\": \"https://localhost:9/mine.git\", \"path\": \"x\"}}]}}\n"
        ),
    );
    write(&root.join("mine.source.jsonl"), "{\"toa\": \"source/2\"}\n{\"include\": \"own/more.source.jsonl\"}\n");
    let o = toa(&root, &["--no-workspace", "-w", "mine.source.jsonl", "--json", "fetch", &not_yours]);
    assert!(!denied(&o), "{}", text(&o));
    assert!(text(&o).contains("mine.git"), "it was tried: {}", text(&o));
    // the same list inside the library is the library's: asked, not tried
    write(
        &lib.join("more.source.jsonl"),
        &format!(
            "{{\"toa\": \"source/2\"}}\n{{\"object\": \"{not_yours}\", \"sources\": [{{\"git\": \"https://localhost:9/mine.git\", \"path\": \"x\"}}]}}\n"
        ),
    );
    write(&root.join("mine.source.jsonl"), "{\"toa\": \"source/2\"}\n{\"include\": \"lib/more.source.jsonl\"}\n");
    let o = toa(&root, &["--no-workspace", "-w", "mine.source.jsonl", "--json", "fetch", &not_yours]);
    assert!(denied(&o), "{}", text(&o));
    std::fs::remove_file(lib.join("more.source.jsonl")).unwrap();

    // a library's list given on the command line is read as one: its `latest` is no error
    // (Gemini R8-4)
    write(
        &lib.join("library.source.jsonl"),
        &format!("{{\"toa\": \"source/2\"}}\n{{\"object\": \"{ckt}\", \"latest\": true, \"sources\": [{{\"local\": \"{ckt}\"}}]}}\n"),
    );
    for args in [&["fetch", "-n", "lib/library.source.jsonl"][..], &["source", "lib/library.source.jsonl"][..]] {
        let mut a = vec!["--no-workspace", "--offline", "--json"];
        a.extend(args);
        let o = toa(&root, &a);
        assert_ne!(o.status.code(), Some(2), "{args:?}: {}", text(&o));
    }
}

/// One object that makes its type tool fail does not leave the others of its type unchecked: the
/// failure is said for that object alone.
#[test]
fn one_bad_object_among_others() {
    let root = temp("one-bad");
    let lib = root.join("lib");
    write(&lib.join(".gitattributes"), "* -text\n");
    write(&lib.join("library.source.jsonl"), "{\"toa\": \"source/2\"}\n");
    // a good one with a symbol whose terminals are no pins: a check of content
    let good = hand_made(
        &lib,
        "ifc",
        &[
            ("toa.yaml", IFC),
            ("ifc.yaml", IFC_YAML),
            ("symbol.rnl", "@PACKAGE(name=\"buf-sym\")\n@PIN(terminal=\"q\");\n@PIN(terminal=\"z\");\n"),
        ],
    );
    // a bad one: its toa.yaml does not read
    let bad = hand_made(&lib, "ifc", &[("toa.yaml", "toa: [\n"), ("ifc.yaml", IFC_YAML)]);
    let o = toa(&root, &["check", "lib", "--types", "--json"]);
    let t = text(&o);
    let lines = records(&o);
    let last = lines.last().unwrap();
    assert_eq!(last["status"], "incomplete", "{t}");
    assert!(t.contains(&bad), "the failure names the object: {t}");
    assert!(
        lines.iter().any(|l| l["code"] == "E_SYMBOL_PINS" && l["object"].as_str() == Some(good.as_str())),
        "the good one is checked: {t}"
    );
}

/// A sealed object whose type file has a field no definition of today knows (review 8, M20;
/// Fable R8-3, Gemini R8-1): a reader lets it pass, so `verify --types`, `check --types` and
/// `toa-ifc check` all pass it, each problem said once. A draft with it is told, as sealing
/// tells it; a draft that names a draft beside it is no error there (Gemini R8-22).
#[test]
fn a_field_of_a_later_version() {
    let root = temp("later-field");
    let lib = root.join("lib");
    write(&lib.join(".gitattributes"), "* -text\n");
    write(&lib.join("library.source.jsonl"), "{\"toa\": \"source/2\"}\n");
    let later = format!("{IFC_YAML}future: 1\n");
    let ifc = hand_made(&lib, "ifc", &[("toa.yaml", IFC), ("ifc.yaml", &later)]);
    let errors = |o: &Output| -> Vec<String> {
        records(o)
            .iter()
            .filter(|l| l["kind"] == "diag" && l["level"] == "error")
            .map(|l| format!("{} {}", l["code"], l["path"]))
            .collect()
    };
    for args in [vec!["--json", "verify", "--types", &ifc], vec!["--json", "check", ".", "--types"]] {
        let o = toa(&lib, &args);
        assert!(errors(&o).is_empty(), "{args:?}: {}", text(&o));
        assert!(o.status.success(), "{args:?}: {}", text(&o));
    }
    let o =
        Command::new(env!("CARGO_BIN_EXE_toa-ifc")).args(["check", &ifc, "--json"]).current_dir(&lib).output().unwrap();
    assert!(errors(&o).is_empty() && o.status.success(), "{}", text(&o));
    // the same in a draft: told, as sealing tells it
    write(&lib.join("ifc_draft-x/toa.yaml"), IFC);
    write(&lib.join("ifc_draft-x/ifc.yaml"), &later);
    let o = toa(&lib, &["--json", "verify", "--types", "ifc_draft-x"]);
    let e = errors(&o);
    assert_eq!(e.iter().filter(|x| x.contains("E_FIELD_UNKNOWN")).count(), 1, "said once: {e:?}");
    std::fs::remove_dir_all(lib.join("ifc_draft-x")).unwrap();
    // a draft naming a draft beside it
    write(&lib.join("ifc_draft-y/toa.yaml"), IFC);
    write(&lib.join("ifc_draft-y/ifc.yaml"), IFC_YAML);
    write(
        &lib.join("ckt_draft-y/toa.yaml"),
        "toa: 1\ntype: ckt\ntitle: B\nlicense: MIT\ndependencies:\n  toa:\n  - ifc_draft-y\n",
    );
    write(
        &lib.join("ckt_draft-y/ckt.yaml"),
        "ifc: ifc_draft-y\nsubckt: buf\nform: ideal\nfiles:\n  netlist: [buf.scs]\n",
    );
    write(&lib.join("ckt_draft-y/buf.scs"), "subckt buf a z\nends buf\n");
    let o = toa(&lib, &["--json", "verify", "--types", "ckt_draft-y"]);
    assert!(!errors(&o).iter().any(|x| x.contains("E_SEAL_UNKNOWN_DRAFT")), "{}", text(&o));
}
/// A field that both the field definition and the type's own check find wrong is said once by
/// `verify --types` and `check --types`, with the type's code and section, as `toa-<prefix> check`
/// says it (code review E11, A1): a sealed object in a library, and two drafts.
#[test]
fn types_say_a_field_once() {
    let root = temp("field-once-types");
    let lib = root.join("lib");
    write(&lib.join(".gitattributes"), "* -text\n");
    write(&lib.join("library.source.jsonl"), "{\"toa\": \"source/2\"}\n");
    let ifc = hand_made(&lib, "ifc", &[("toa.yaml", IFC), ("ifc.yaml", "module: \"a b\"\npins:\n- {name: a}\n")]);
    let errors = |o: &Output| -> Vec<String> {
        records(o)
            .iter()
            .filter(|l| l["kind"] == "diag" && l["level"] == "error")
            .map(|l| {
                let (code, path, key) = (&l["code"], &l["path"], l["key"].as_str().unwrap_or(""));
                format!("{} {}:{key}", code.as_str().unwrap(), path.as_str().unwrap())
            })
            .collect()
    };
    for args in [vec!["--json", "verify", "--types", &ifc], vec!["--json", "check", ".", "--types"]] {
        let o = toa(&lib, &args);
        assert_eq!(errors(&o), [format!("E_FIELD {ifc}/ifc.yaml:module")], "{args:?}: {}", text(&o));
    }
    // two drafts: as many errors as their type tools say, each field once
    write(&root.join("ifc_draft-a/toa.yaml"), IFC);
    write(&root.join("ifc_draft-a/ifc.yaml"), "module: \"a b\"\npins:\n- {name: a, dir: sideways}\n");
    write(&root.join("tbn_draft-a/toa.yaml"), "toa: 1\ntype: tbn\ntitle: A\nlicense: MIT\n");
    write(&root.join("tbn_draft-a/tbn.yaml"), "tolerance: 1\n");
    for (exe, draft, fields) in
        [(env!("CARGO_BIN_EXE_toa-ifc"), "ifc_draft-a", 2), (env!("CARGO_BIN_EXE_toa-tbn"), "tbn_draft-a", 6)]
    {
        let o = toa(&root, &["--no-workspace", "--json", "verify", "--types", draft]);
        let e = errors(&o);
        assert_eq!(e.len(), fields, "{draft}: {e:?}");
        let by_tool = Command::new(exe).args(["--json", "check", draft]).current_dir(&*root).output().unwrap();
        let mut by_tool = errors(&by_tool);
        let mut said = e.clone();
        by_tool.sort();
        said.sort();
        assert_eq!(said, by_tool, "{draft}: as the type tool says it");
    }
}

#[test]
fn an_interface_bus_bit_can_have_the_bus_name() {
    let root = temp("bus-bit-name");
    let iface = root.join("ifc_draft-bus");
    write(&iface.join("toa.yaml"), IFC);
    write(&iface.join("ifc.yaml"), "module: bus\npins:\n- {name: D, width: 2}\n- {name: z}\n");
    for (bits, ok) in [(r#""D", "D1""#, true), (r#""D", "d""#, false)] {
        let symbol = format!(
            "@RNL(type=\"header\") {{ @VERSION(\"0.4\"); @PACKAGE(name=\"bus-symbol\", version=\"0.4\"); }}\n\
             @RNL {{\n  $BUS = @DEFINE-SYMBOL {{\n    %data = (-4, 0) @PIN(terminal=[{bits}], direction=\"left\");\n\
                 %out = (4, 0) @PIN(terminal=\"z\", direction=\"right\");\n  }};\n}}\n"
        );
        write(&iface.join("symbol.rnl"), &symbol);
        let o = Command::new(env!("CARGO_BIN_EXE_toa-ifc"))
            .args(["check", "ifc_draft-bus", "--json"])
            .current_dir(&root)
            .output()
            .unwrap();
        assert_eq!(o.status.success(), ok, "{bits}: {}", text(&o));
        assert_eq!(records(&o).iter().any(|r| r["code"] == "E_SYMBOL_PINS"), !ok, "{}", text(&o));
    }
}

#[test]
fn only_a_draft_may_name_a_draft_in_a_type_file() {
    let root = temp("names-draft");
    write(&root.join("ifc_draft-foo/toa.yaml"), IFC);
    write(&root.join("ifc_draft-foo/ifc.yaml"), IFC_YAML);
    let manifest = "toa: 1\ntype: ckt\ntitle: Draft reference\nlicense: MIT\ndependencies: {toa: [ifc_draft-foo]}\n";
    let fields = "ifc: ifc_draft-foo\nsubckt: buf\nform: ideal\nfiles: {netlist: [buf.scs]}\n";
    let netlist = "subckt buf (a z)\nends buf\n";
    let name = hand_made(&root, "ckt", &[("toa.yaml", manifest), ("ckt.yaml", fields), ("buf.scs", netlist)]);
    let ckt = |name| {
        Command::new(env!("CARGO_BIN_EXE_toa-ckt")).args(["check", name, "--json"]).current_dir(&root).output().unwrap()
    };
    let said = |o: &Output| records(o).iter().any(|r| r["code"] == "E_SEAL_UNKNOWN_DRAFT");
    let found = ckt(&name);
    assert_eq!(found.status.code(), Some(1), "{}", text(&found));
    assert!(said(&found), "{}", text(&found));

    let draft = root.join("ckt_draft-buf");
    write(&draft.join("toa.yaml"), manifest);
    write(&draft.join("ckt.yaml"), fields);
    write(&draft.join("buf.scs"), netlist);
    let found = ckt("ckt_draft-buf");
    assert!(found.status.success() && !said(&found), "{}", text(&found));
}
