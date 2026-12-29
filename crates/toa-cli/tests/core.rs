//! The core commands of the fifth draft (docs/toa-commands.md 2, 3.1 to 3.4), run as a user runs
//! them: `toa new`, `draft`, `seal`, `verify`, and the type tools through the core.

use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

/// A standard output whose reader is gone before the command starts: every write to it fails
/// (EPIPE; on Windows 232 or 109), however soon the command writes, so it must end with 141.
/// (A pipe whose reading end is dropped after the start may take what was written before.)
fn reader_gone() -> std::process::Stdio {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    writer.into()
}

#[path = "../../../tests/scratch.rs"]
mod scratch;

fn temp(label: &str) -> scratch::Scratch {
    scratch::Scratch::new("toa-cli-core", label)
}

fn write(p: &Path, t: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, t).unwrap();
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn toa(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_toa"))
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap()
}

/// The JSON Lines of `--json`, and the last line.
fn records(o: &Output) -> (Vec<Value>, Value) {
    let lines: Vec<Value> = String::from_utf8_lossy(&o.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("not JSON: {l}: {e}")))
        .collect();
    let last = lines.last().cloned().unwrap_or(Value::Null);
    assert_eq!(last["kind"], "result", "the last line is the result: {lines:?}");
    (lines, last)
}

/// The first JSON line: the version, before the last line `result`.
fn first_record(o: &Output) -> Value {
    let (lines, _) = records(o);
    lines[0].clone()
}

fn of_kind<'a>(lines: &'a [Value], kind: &str) -> Vec<&'a Value> {
    lines.iter().filter(|l| l["kind"] == kind).collect()
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.org")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.org")
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", text(&o));
}

/// A git repository with `* -text`, as a library has (6.1).
fn repository(label: &str) -> scratch::Scratch {
    let d = temp(label);
    git(&d, &["init", "--quiet", "--object-format=sha1"]);
    write(&d.join(".gitattributes"), "* -text\n");
    d
}

fn one(dir: &Path, prefix: &str) -> String {
    let v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with(prefix) && !n.contains('.') && !n.contains("_draft-"))
        .collect();
    assert_eq!(v.len(), 1, "{v:?} in {}", dir.display());
    v[0].clone()
}

/// A module definition and a circuit netlist, written with `toa new` and filled in.
fn a_design(dir: &Path) {
    assert!(toa(dir, &["new", "ifc"]).status.success());
    write(&dir.join("ifc_draft-new/toa.yaml"), "toa: 1\ntype: ifc\ntitle: A buffer\nlicense: MIT\n");
    write(&dir.join("ifc_draft-new/ifc.yaml"), "module: buf\npins:\n- {name: a}\n- {name: z}\n");
    let o = toa(dir, &["--json", "new", "ckt", "ifc_draft-new"]);
    let (lines, last) = records(&o);
    assert_eq!(last["status"], "done", "{lines:?}");
    let w = of_kind(&lines, "written");
    assert_eq!(w[0]["what"], "draft");
    // the single place of ckt.yaml that names an ifc is filled, and the manifest lists it (3.1)
    let ckt = read(&dir.join("ckt_draft-new/ckt.yaml"));
    assert!(ckt.starts_with("ifc: ifc_draft-new\n"), "{ckt}");
    assert!(read(&dir.join("ckt_draft-new/toa.yaml")).ends_with("dependencies:\n  toa:\n  - ifc_draft-new\n"));
    let fill: Vec<&str> = w[0]["fill"].as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect();
    assert!(fill.contains(&"toa.yaml:title") && fill.contains(&"ckt.yaml:subckt"), "{fill:?}");
    write(
        &dir.join("ckt_draft-new/toa.yaml"),
        "toa: 1\ntype: ckt\ntitle: A buffer circuit\nlicense: MIT\ndependencies:\n  toa:\n  - ifc_draft-new\n",
    );
    write(
        &dir.join("ckt_draft-new/ckt.yaml"),
        "ifc: ifc_draft-new\nsubckt: buf\nform: ideal\nfiles:\n  netlist: [buf.scs]\n",
    );
    write(&dir.join("ckt_draft-new/buf.scs"), "subckt buf a z\nends buf\n");
}

#[test]
fn seal_updates_a_sibling_draft_through_a_linked_parent() {
    let root = temp("seal-linked-parent");
    let library = root.join("library");
    std::fs::create_dir(&library).unwrap();
    a_design(&library);
    let alias = root.join("library-alias");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&library, &alias).unwrap();
    #[cfg(windows)]
    assert!(Command::new("cmd.exe").args(["/C", "mklink", "/J"]).arg(&alias).arg(&library).status().unwrap().success());

    let o = toa(&root, &["seal", "library-alias/ifc_draft-new"]);
    assert!(o.status.success(), "{}", text(&o));
    let ifc = one(&library, "ifc_");
    assert!(read(&library.join("ckt_draft-new/ckt.yaml")).starts_with(&format!("ifc: {ifc}\n")));
}

#[test]
fn new_seal_and_verify() {
    let d = repository("new-seal");
    a_design(&d);
    // a template is not sealed until it is filled in, -f or not (3.1)
    write(&d.join("doc_draft-x/toa.yaml"), "toa: 1\ntype: doc\ntitle: TOA-FILL-IN\n");
    write(&d.join("doc_draft-x/README.md"), "TOA-FILL-IN in a README does not count\n");
    let o = toa(&d, &["--json", "seal", "-f", "./"]);
    let (lines, last) = records(&o);
    assert_eq!((last["status"].as_str(), o.status.code()), (Some("problems"), Some(1)));
    let diag = of_kind(&lines, "diag");
    assert!(diag
        .iter()
        .any(|x| x["code"] == "E_FILL_IN" && x["path"].as_str().unwrap().ends_with("toa.yaml") && x["key"] == "title"));
    assert!(!diag.iter().any(|x| x["path"].as_str().unwrap().contains("README")), "{diag:?}");
    assert!(d.join("ifc_draft-new").is_dir(), "nothing changed");
    std::fs::remove_dir_all(d.join("doc_draft-x")).unwrap();

    // -n: what it would do, and nothing changed
    let o = toa(&d, &["--json", "seal", "-n", "./"]);
    let (lines, last) = records(&o);
    assert_eq!(last["status"], "done", "{lines:?}");
    let would: Vec<String> =
        of_kind(&lines, "sealed").iter().map(|x| x["object"].as_str().unwrap().to_string()).collect();
    assert_eq!(would.len(), 2);
    assert!(d.join("ckt_draft-new").is_dir());

    let o = toa(&d, &["--json", "seal", "./"]);
    let (lines, last) = records(&o);
    assert_eq!(last["status"], "done", "{}", text(&o));
    let sealed = of_kind(&lines, "sealed");
    assert_eq!(sealed.iter().map(|x| x["object"].as_str().unwrap().to_string()).collect::<Vec<_>>(), would);
    assert!(sealed.iter().all(|x| x["how"] == "new"));
    let ifc = one(&d, "ifc_");
    let ckt = one(&d, "ckt_");
    assert_eq!(
        read(&d.join(&ckt).join("ckt.yaml")),
        format!("ifc: {ifc}\nsubckt: buf\nform: ideal\nfiles:\n  netlist: [buf.scs]\n")
    );
    assert!(!std::fs::read_dir(&d).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().starts_with(".toa-tmp-")));

    // verify: every object, and which nothing here names
    let o = toa(&d, &["--json", "verify", ".", "--sha256"]);
    let (lines, last) = records(&o);
    assert_eq!(last["status"], "done", "{lines:?}");
    let objects = of_kind(&lines, "object");
    assert_eq!(objects.len(), 2);
    let top = objects.iter().find(|x| x["name"] == ckt.as_str()).unwrap();
    assert_eq!(top["referenced"], false, "nothing names the circuit: the top of a tree");
    assert_eq!(top["sha256"].as_str().unwrap().len(), 64);
    let leaf = objects.iter().find(|x| x["name"] == ifc.as_str()).unwrap();
    assert_eq!(leaf["referenced"], true);
    // by name, found as 2.4 says
    let o = toa(&d, &["verify", &ckt]);
    assert!(o.status.success(), "{}", text(&o));
}

#[test]
fn a_tree_copied_and_sealed_back() {
    let d = repository("tree");
    a_design(&d);
    assert!(toa(&d, &["seal", "./"]).status.success());
    let ifc = one(&d, "ifc_");
    let ckt = one(&d, "ckt_");
    git(&d, &["add", "--all"]);
    git(&d, &["commit", "--quiet", "-m", "first"]);

    // the tree as drafts in one directory, naming each other; the next generation by default
    let o = toa(&d, &["--json", "draft", "-r", &ckt, "-o", "mine"]);
    let (lines, last) = records(&o);
    assert_eq!(last["status"], "done", "{}", text(&o));
    let drafts = of_kind(&lines, "draft");
    assert_eq!(drafts.len(), 2);
    let ckt_draft = drafts.iter().find(|x| x["from"] == ckt.as_str()).unwrap()["draft"].as_str().unwrap().to_string();
    let ifc_draft = drafts.iter().find(|x| x["from"] == ifc.as_str()).unwrap()["draft"].as_str().unwrap().to_string();
    // the tag: the short form of the title and 8 hex digits of the hash (3.2)
    assert_eq!(ckt_draft, format!("ckt_draft-a-buffer-circuit-{}", &ckt[4..12]));
    let m = read(&d.join("mine").join(&ckt_draft).join("toa.yaml"));
    assert!(m.starts_with(&format!("toa: 1\nbase: {ckt}\n")) && m.contains(&ifc_draft), "{m}");

    // nothing changed: both go back to their objects
    let o = toa(&d, &["--json", "seal", "mine"]);
    let (lines, last) = records(&o);
    assert_eq!(last["status"], "done", "{}", text(&o));
    let back = of_kind(&lines, "sealed");
    assert!(back.iter().all(|x| x["how"] == "unchanged"), "{back:?}");
    assert_eq!(std::fs::read_dir(d.join("mine")).unwrap().count(), 0, "the drafts are gone");

    // the leaf changed: it and the level above get new generations
    assert!(toa(&d, &["draft", "-r", &ckt, "-o", "mine"]).status.success());
    write(
        &d.join("mine").join(&ifc_draft).join("ifc.yaml"),
        "module: buf\npins:\n- {name: a, description: the input}\n- {name: z}\n",
    );
    let o = toa(&d, &["--json", "seal", "mine"]);
    let (lines, last) = records(&o);
    assert_eq!(last["status"], "done", "{}", text(&o));
    let s = of_kind(&lines, "sealed");
    assert!(s.len() == 2 && s.iter().all(|x| x["how"] == "new"), "{s:?}");
    let new_ckt = one(&d.join("mine"), "ckt_");
    assert_eq!(
        read(&d.join("mine").join(&new_ckt).join("history.json")),
        format!("{{\n  \"history\": [\n    \"{ckt}\"\n  ]\n}}\n")
    );
}

#[test]
fn what_is_missing_is_incomplete() {
    let d = temp("missing");
    let name = "ckt_0123456789abcdef0123456789abcdef01234567";
    let o = toa(&d, &["--json", "draft", name]);
    let (lines, last) = records(&o);
    assert_eq!((last["status"].as_str(), o.status.code()), (Some("incomplete"), Some(1)), "{lines:?}");
    // usage errors are 2 (2.7)
    assert_eq!(toa(&d, &["seal"]).status.code(), Some(2));
    assert_eq!(toa(&d, &["draft", "."]).status.code(), Some(2), "draft takes no other directory (2.3)");
    assert_eq!(toa(&d, &["seal", "-x", "./"]).status.code(), Some(2));
    // old commands are gone
    assert_eq!(toa(&d, &["publish"]).status.code(), Some(2));
    // why it was not done, in the last line (2.6)
    assert!(last["why"][0].as_str().unwrap().contains(name), "{last}");
    // whatever the exit code, --json ends with the last line: a usage error is the status usage
    let o = toa(&d, &["--json", "seal"]);
    let (_, last) = records(&o);
    assert_eq!((last["status"].as_str(), o.status.code()), (Some("usage"), Some(2)), "{}", text(&o));
    // options and no command: an option not known is a usage error, not the help (2.7)
    assert_eq!(toa(&d, &["--bogus"]).status.code(), Some(2));
    assert_eq!(toa(&d, &["-w"]).status.code(), Some(2));
    assert_eq!(toa(&d, &[]).status.code(), Some(0));
    // global letters together, the last one taking a value
    write(&d.join("ws.source.jsonl"), "{\"toa\": \"source/2\"}\n");
    let o = toa(&d, &["--json", "-yw", "ws.source.jsonl", "draft", name]);
    let (_, last) = records(&o);
    assert_eq!(last["status"], "incomplete", "{}", text(&o));
    // for people, a control character read from a file is written as an escape
    let bad = temp("escapes");
    write(&bad.join("doc_draft-x/toa.yaml"), "toa: 1\ntype: doc\ntitle: \"x\\e[2Jy\"\nlicense: Nope-1\n");
    let o = toa(&bad, &["verify", "doc_draft-x"]);
    let err = String::from_utf8_lossy(&o.stderr).to_string();
    assert!(!err.contains('\u{1b}'), "{err:?}");
}

#[test]
fn removal_records_from_the_object() {
    let d = repository("removal");
    a_design(&d);
    assert!(toa(&d, &["seal", "./"]).status.success());
    let ifc = one(&d, "ifc_");
    // not in a library: a copy of the object somewhere else, refused
    let away = temp("removal-away");
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap() {
            let e = e.unwrap();
            if e.path().is_dir() {
                copy(&e.path(), &to.join(e.file_name()));
            } else {
                std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
            }
        }
    }
    copy(&d.join(&ifc), &away.join(&ifc));
    let o = toa(&away, &["--json", "new", "removal", &ifc]);
    let (lines, _) = records(&o);
    assert!(of_kind(&lines, "diag").iter().any(|x| x["code"] == "E_REMOVAL_LIBRARY"), "{lines:?}");
    // a library without its list yet: its root is where .gitattributes and .git are (6.1)
    assert!(!d.join("library.source.jsonl").exists());
    let o =
        toa(&d, &["--json", "new", "removal", &ifc, "--reason", "superseded", "--to", "https://example.org/lib.git"]);
    let (lines, last) = records(&o);
    assert_eq!(last["status"], "done", "{lines:?}");
    let rec: Value = serde_json::from_str(&read(&d.join(format!("{ifc}.removed.json")))).unwrap();
    assert_eq!(rec["toa"], "removed/2");
    assert_eq!(rec["object"], ifc.as_str());
    assert_eq!(rec["path"], ifc.as_str());
    assert_eq!(rec["license"], "MIT");
    assert_eq!(rec["reason"], "superseded");
    assert!(rec.get("commit").is_none(), "only when given");
    // once there, it is not overwritten
    assert_eq!(toa(&d, &["new", "removal", &ifc]).status.code(), Some(1));
    // one of several not found: none is written (docs/toa-commands.md 2.8)
    let ckt = one(&d, "ckt_");
    let gone = "ckt_0123456789abcdef0123456789abcdef01234567";
    let o = toa(&d, &["--json", "new", "removal", &ckt, gone]);
    let (_, last) = records(&o);
    assert_eq!(last["status"], "incomplete", "{}", text(&o));
    assert!(!d.join(format!("{ckt}.removed.json")).exists());
}

/// Standard output closed by its reader (`toa -V | head -1`): the tool ends quietly, 141, no
/// panic said; the core and the type tools alike (Virtuoso line 19.8 item 5).
#[test]
fn a_reader_that_goes() {
    let d = temp("closed-pipe");
    for exe in [env!("CARGO_BIN_EXE_toa"), env!("CARGO_BIN_EXE_toa-ckt")] {
        let c = Command::new(exe)
            .args(["-V"])
            .current_dir(&d)
            .stdout(reader_gone())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let o = c.wait_with_output().unwrap();
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(!err.contains("panicked"), "{exe}: {err}");
        assert_eq!(o.status.code(), Some(141), "{exe}: {err}");
    }
}

#[test]
fn type_tools_through_the_core() {
    let d = temp("tools");
    let o = toa(&d, &["--json", "-V"]);
    let v = first_record(&o);
    assert_eq!(
        (v["kind"].as_str(), v["version"].as_str(), v["toa"].as_str()),
        (Some("version"), Some(env!("CARGO_PKG_VERSION")), Some("0.3"))
    );
    let tools = v["tools"].as_array().unwrap();
    let prefixes: Vec<&str> = tools.iter().filter_map(|t| t["prefix"].as_str()).collect();
    for p in ["ifc", "ckt", "tbn", "tpl", "evd", "adp", "doc", "lib"] {
        assert!(prefixes.contains(&p), "{prefixes:?}");
        let entry = tools.iter().find(|t| t["prefix"].as_str() == Some(p)).unwrap();
        assert_eq!(entry["version"].as_str(), Some(env!("CARGO_PKG_VERSION")), "{entry:?}");
        assert_eq!(entry["toa"].as_str(), Some("0.3"), "{entry:?}");
    }
    // toa ckt schema is toa-ckt schema (4.1)
    let o = toa(&d, &["ckt", "schema", "--json"]);
    let (lines, _) = records(&o);
    let v = lines[0].clone();
    assert_eq!(v["kind"], "schema");
    assert_eq!(v["schema"]["properties"]["ifc"]["toaPrefix"], "ckt".replace("ckt", "ifc"));
    // a script in the current directory is never run as a type tool (5.2)
    write(&d.join("toa-xyz.cmd"), "@echo off\r\necho ran> ran.txt\r\n");
    write(&d.join("toa-xyz"), "#!/bin/sh\necho ran > ran.txt\n");
    let o = toa(&d, &["xyz", "check", "x"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert!(!d.join("ran.txt").exists());
}

#[test]
fn leftovers_of_a_killed_run() {
    let d = repository("leftovers");
    a_design(&d);
    assert!(toa(&d, &["seal", "./"]).status.success());
    // a temporary directory whose run holds no lock any more (1.2)
    write(&d.join("sub/.toa-tmp-1-dead-0/x"), "half written\n");
    let o = toa(&d, &["--json", "verify", "."]);
    let (lines, _) = records(&o);
    assert_eq!(of_kind(&lines, "leftover").len(), 1, "{lines:?}");
    // the next command that writes in that directory removes it
    std::fs::create_dir_all(d.join("sub/ifc_draft-z")).unwrap();
    write(&d.join("sub/ifc_draft-z/toa.yaml"), "toa: 1\ntype: ifc\ntitle: Z\n");
    write(&d.join("sub/ifc_draft-z/ifc.yaml"), "module: z\npins:\n- {name: a}\n");
    let o = toa(&d, &["seal", "sub"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(!d.join("sub/.toa-tmp-1-dead-0").exists());
}

/// A program named `toa-…` that does not answer `-V --json` is no type tool: `-V` names it only
/// as a hint, and does not fail (2.1).
#[test]
fn not_every_toa_program_is_a_type_tool() {
    let d = temp("not-a-tool");
    let exe = format!("toa-zzz{}", std::env::consts::EXE_SUFFIX);
    scratch::copy_exe(&std::env::current_exe().unwrap(), &d.join(&exe));
    let o = Command::new(env!("CARGO_BIN_EXE_toa")).args(["-V", "--json"]).env("PATH", d.as_os_str()).output().unwrap();
    assert!(o.status.success(), "{}", text(&o));
    let v = first_record(&o);
    assert!(v["tools"].as_array().unwrap().iter().all(|t| t["prefix"] != "zzz"), "{v}");
    assert!(v["not_tools"].as_array().unwrap().iter().any(|t| t["name"] == "toa-zzz"), "{v}");
    let o = Command::new(env!("CARGO_BIN_EXE_toa")).arg("-V").env("PATH", d.as_os_str()).output().unwrap();
    assert!(o.status.success());
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("note:") && !String::from_utf8_lossy(&o.stdout).contains("toa-zzz")
    );
}

#[test]
fn a_forced_seal_stays_valid() {
    // a check of content (a license named without its text) stops sealing unless forced; the
    // object sealed with -f is valid for verifying and for the check of the library (3.5)
    let d = repository("forced");
    write(&d.join("doc_draft-x/toa.yaml"), "toa: 1\ntype: doc\ntitle: X\nlicense: LicenseRef-mine\n");
    write(&d.join("doc_draft-x/README.md"), "x\n");
    let o = toa(&d, &["--json", "seal", "./"]);
    let (lines, last) = records(&o);
    assert_eq!((last["status"].as_str(), o.status.code()), (Some("problems"), Some(1)), "{lines:?}");
    assert!(of_kind(&lines, "diag").iter().any(|x| x["level"] == "error" && x["forceable"] == true), "{lines:?}");
    let o = toa(&d, &["--json", "seal", "-f", "./"]);
    let (_, last) = records(&o);
    assert_eq!(last["status"], "done", "{}", text(&o));
    let doc = one(&d, "doc_");
    for args in [&["--json", "verify", "."][..], &["--json", "verify", &doc][..], &["--json", "check", "."][..]] {
        let o = toa(&d, args);
        let (lines, last) = records(&o);
        assert_eq!((last["status"].as_str(), o.status.code()), (Some("done"), Some(0)), "{args:?}: {lines:?}");
        let diag = of_kind(&lines, "diag");
        assert!(diag.iter().all(|x| x["level"] != "error"), "{args:?}: {diag:?}");
    }
    let o = toa(&d, &["--json", "verify", "."]);
    let (lines, _) = records(&o);
    assert!(of_kind(&lines, "diag").iter().any(|x| x["level"] == "warning"), "said, as a warning: {lines:?}");
}

#[test]
fn a_forced_object_copied_unchanged_goes_back() {
    // an unchanged copy of an object sealed with -f goes back to it before anything is checked
    // (7.1 step 3): the check of content that object was let through with is not met again
    let d = repository("forced-back");
    write(&d.join("doc_draft-x/toa.yaml"), "toa: 1\ntype: doc\ntitle: X\nlicense: LicenseRef-mine\n");
    write(&d.join("doc_draft-x/README.md"), "x\n");
    assert!(toa(&d, &["seal", "-f", "./"]).status.success());
    let doc = one(&d, "doc_");
    assert!(toa(&d, &["draft", "-r", &doc, "-o", "mine"]).status.success());
    let o = toa(&d, &["--json", "seal", "mine"]);
    let (lines, last) = records(&o);
    assert_eq!(last["status"], "done", "{}", text(&o));
    assert!(of_kind(&lines, "sealed").iter().all(|x| x["how"] == "unchanged"), "{lines:?}");
}

/// The names of the entries of a directory.
fn entries(d: &Path) -> Vec<String> {
    let mut v: Vec<String> =
        std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
    v.sort();
    v
}

#[test]
fn one_sealing_of_several_directories() {
    let d = repository("several");
    let doc = |dir: &str, title: &str| {
        write(&d.join(dir).join("doc_draft-x/toa.yaml"), &format!("toa: 1\ntype: doc\ntitle: {title}\nlicense: MIT\n"));
        write(&d.join(dir).join("doc_draft-x/README.md"), "x\n");
    };
    doc("a", "A");
    doc("b", "TOA-FILL-IN");
    // a problem in the second directory: the first is not sealed either (7.1)
    let o = toa(&d, &["--json", "seal", "a", "b"]);
    let (lines, last) = records(&o);
    assert_eq!(last["status"], "problems", "{lines:?}");
    assert_eq!(entries(&d.join("a")), ["doc_draft-x"]);
    // a failure while writing the second (git leaves out a file of it): the first is restored
    doc("b", "B");
    write(&d.join("b/.gitignore"), "README.md\n");
    let before = read(&d.join("a/doc_draft-x/toa.yaml"));
    let o = toa(&d, &["--json", "seal", "a", "b"]);
    let (lines, last) = records(&o);
    assert_eq!(last["status"], "problems", "{lines:?}");
    assert!(of_kind(&lines, "diag").iter().any(|x| x["code"] == "E_SEAL_GIT_HASH"), "{lines:?}");
    assert_eq!(entries(&d.join("a")), ["doc_draft-x"], "restored");
    assert_eq!(read(&d.join("a/doc_draft-x/toa.yaml")), before);
    assert_eq!(entries(&d.join("b")), [".gitignore", "doc_draft-x"]);
    // -n makes the second computation as well, and finds it without writing
    let o = toa(&d, &["--json", "seal", "-n", "b"]);
    let (lines, last) = records(&o);
    assert_eq!(last["status"], "problems", "{lines:?}");
    assert!(of_kind(&lines, "diag").iter().any(|x| x["code"] == "E_SEAL_GIT_HASH"), "{lines:?}");
    assert!(last["unchecked"].as_array().unwrap().is_empty(), "{last:?}");
    assert_eq!(entries(&d.join("b")), [".gitignore", "doc_draft-x"]);
    // drafts ignored by git, as many keep them: the computation is made where the object goes
    write(&d.join("b/.gitignore"), "*_draft-*\n");
    let o = toa(&d, &["--json", "seal", "-n", "a", "b"]);
    let (_, last) = records(&o);
    assert_eq!(last["status"], "done", "{}", text(&o));
    assert!(last["unchecked"].as_array().unwrap().is_empty(), "{last:?}");
    // --git chooses the git for fetching; sealing uses the one installed (2.1)
    let o = toa(&d, &["--json", "--git=builtin", "seal", "a", "b"]);
    let (lines, last) = records(&o);
    assert_eq!(last["status"], "done", "{}", text(&o));
    assert_eq!(of_kind(&lines, "sealed").len(), 2);
}

#[test]
fn twin_drafts_in_one_sealing() {
    // two drafts of the same content: one object; the second draft is removed as "existing"
    let d = repository("twins");
    for t in ["a", "b"] {
        write(&d.join(format!("doc_draft-{t}/toa.yaml")), "toa: 1\ntype: doc\ntitle: T\nlicense: MIT\n");
        write(&d.join(format!("doc_draft-{t}/README.md")), "t\n");
    }
    for args in [&["--json", "seal", "-k", "./"][..], &["--json", "seal", "./"][..]] {
        let o = toa(&d, args);
        let (lines, last) = records(&o);
        assert_eq!(last["status"], "done", "{args:?}: {}", text(&o));
        let s: Vec<&str> =
            lines.iter().filter(|l| l["draft"].is_string()).map(|l| l["how"].as_str().unwrap()).collect();
        assert_eq!(s.len(), 2, "{lines:?}");
        assert!(s.contains(&"existing"), "{args:?}: {s:?}");
    }
    assert_eq!(
        entries(&d).iter().filter(|n| n.starts_with("doc_") && !n.contains('.')).count(),
        1,
        "{:?}",
        entries(&d)
    );
}

#[test]
fn verify_drafts_and_lists() {
    let d = repository("verify-more");
    a_design(&d);
    // a draft with --types: its type tool is called (3.4)
    write(&d.join("ifc_draft-new/ifc.yaml"), "module: buf\npins:\n- {name: a}\n- {name: a}\n");
    let o = toa(&d, &["--json", "verify", "ifc_draft-new", "--types"]);
    let (lines, last) = records(&o);
    assert_eq!(last["status"], "problems", "{lines:?}");
    assert!(of_kind(&lines, "diag").iter().any(|x| x["code"] == "E_PIN_TWICE"), "{lines:?}");
    // a draft that names a draft is read as sealing reads it
    let o = toa(&d, &["--json", "verify", "ckt_draft-new"]);
    let (lines, last) = records(&o);
    assert_eq!(last["status"], "done", "{lines:?}");
    write(&d.join("ifc_draft-new/ifc.yaml"), "module: buf\npins:\n- {name: a}\n- {name: z}\n");
    assert!(toa(&d, &["seal", "./"]).status.success());
    let ifc = one(&d, "ifc_");
    let ckt = one(&d, "ckt_");
    // a list whose objects are in a list it includes on this machine; a line whose local
    // source holds another object
    write(&d.join("w/top.source.jsonl"), "{\"toa\": \"source/2\"}\n{\"include\": \"more.source.jsonl\"}\n");
    write(
        &d.join("w/more.source.jsonl"),
        &format!(
            "{{\"toa\": \"source/2\"}}\n{{\"object\": \"{ifc}\", \"sources\": [{{\"local\": \"../{ifc}\"}}]}}\n\
             {{\"object\": \"{ckt}\", \"sources\": [{{\"local\": \"../{ifc}\"}}]}}\n"
        ),
    );
    let o = toa(&d, &["--json", "verify", "w/top.source.jsonl"]);
    let (lines, _) = records(&o);
    let objects: Vec<&str> = of_kind(&lines, "object").iter().map(|x| x["name"].as_str().unwrap()).collect();
    assert!(objects.contains(&ifc.as_str()), "{lines:?}");
    assert!(of_kind(&lines, "diag").iter().any(|x| x["code"] == "E_SOURCE_NAME"), "{lines:?}");
}

/// One object named twice in a list (review 8, M31; Codex r7-15): the lines are merged before
/// the object is taken, so the second line's local source, the only one that holds it, is tried;
/// a list it includes that cannot be read is said.
#[test]
fn a_list_that_names_an_object_twice() {
    let d = repository("named-twice");
    a_design(&d);
    assert!(toa(&d, &["seal", "./"]).status.success());
    let ifc = one(&d, "ifc_");
    let w = temp("named-twice-list");
    let at = d.to_string_lossy().replace('\\', "/");
    write(
        &w.join("w.source.jsonl"),
        &format!(
            "{{\"toa\": \"source/2\"}}\n{{\"object\": \"{ifc}\", \"sources\": [{{\"local\": \"nowhere/{ifc}\"}}]}}\n\
             {{\"object\": \"{ifc}\", \"sources\": [{{\"local\": \"{at}/{ifc}\"}}]}}\n{{\"include\": \"gone.source.jsonl\"}}\n"
        ),
    );
    let o = toa(&w, &["--no-workspace", "--json", "verify", "w.source.jsonl"]);
    let (lines, last) = records(&o);
    let found = of_kind(&lines, "object").iter().any(|l| l["name"] == ifc.as_str() && l["ok"] == true);
    assert!(found, "{lines:?}");
    assert!(last["unchecked"].to_string().contains("cannot be read"), "{last}");
}

/// `toa draft` names a draft by the readable name of its object, as `toa-evd new` names a record's
/// draft by the plan's (Virtuoso line 20): the short name, without its generation, and the first 8
/// hex digits of the hash; by the title when the object has no readable name.
#[test]
fn a_draft_named_by_the_readable_name() {
    let d = temp("draft-label");
    write(
        &d.join("doc_draft-a/toa.yaml"),
        "toa: 1\ntype: doc\ntitle: Tests of L1 ADC core, FV from the plan\nlicense: MIT\n",
    );
    write(&d.join("doc_draft-a/README.md"), "a\n");
    let o = toa(&d, &["--no-workspace", "seal", "./"]);
    assert!(o.status.success(), "{}", text(&o));
    let doc = std::fs::read_dir(&d)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .find(|n| n.starts_with("doc_") && !n.contains('.'))
        .unwrap();
    let h8 = &doc[4..12];
    write(
        &d.join(format!("{doc}.source.jsonl")),
        &format!("{{\"toa\": \"source/2\"}}\n{{\"object\": \"{doc}\", \"label\": \"adc/l1-core-fv.g3\"}}\n"),
    );
    let o = toa(&d, &["--no-workspace", "--json", "draft", &doc, "-o", "by-label"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(d.join(format!("by-label/doc_draft-l1-core-fv-{h8}")).is_dir(), "{}", text(&o));
    // without a readable name: the title, as before
    std::fs::remove_file(d.join(format!("{doc}.source.jsonl"))).unwrap();
    let o = toa(&d, &["--no-workspace", "--json", "draft", &doc, "-o", "by-title"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(d.join(format!("by-title/doc_draft-tests-of-l1-adc-core-fv-from-the-{h8}")).is_dir(), "{}", text(&o));
}

#[test]
fn source_file_names_follow_the_manifest_file_name_rules() {
    let tmp = toa_repo::tmp::TempDir::new_in(&std::env::temp_dir()).unwrap();
    let dir = tmp.path();
    let file = dir.join("workspace.source.jsonl");
    let verify = || toa(dir, &["--json", "--no-workspace", "verify", "workspace.source.jsonl"]);

    write(&file, "{\"toa\":\"source/2\"}\n{\"file\":\"model\\uFEFF.scs\",\"path\":\"\"}\n");
    let o = verify();
    let (lines, last) = records(&o);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert_eq!(last["status"], "problems");
    assert!(of_kind(&lines, "diag").iter().any(|line| line["code"] == "E_SOURCE_LIST"), "{}", text(&o));

    write(&file, "{\"toa\":\"source/2\"}\n{\"file\":\"model.scs\",\"path\":\"\"}\n");
    let o = verify();
    assert!(o.status.success(), "{}", text(&o));
}

#[test]
fn verify_types_accepts_a_five_level_frozen_library_group() {
    let tmp = toa_repo::tmp::TempDir::new_in(&std::env::temp_dir()).unwrap();
    let dir = tmp.path();
    write(&dir.join("doc_draft-member/toa.yaml"), "toa: 1\ntype: doc\ntitle: Library member\nlicense: MIT\n");
    write(&dir.join("doc_draft-member/README.md"), "a member of the frozen library\n");
    let o = toa(dir, &["seal", "doc_draft-member"]);
    assert!(o.status.success(), "{}", text(&o));
    let member = one(dir, "doc_");
    let manifest = format!(
        "toa: 1\ntype: lib\ntitle: Frozen library with a deep group\nlicense: MIT\ndependencies:\n  toa: [{member}]\n"
    );
    let lib = format!("members:\n  {member}:\n    group: analog/adc/sar/checks/offset\n");
    let files = [("toa.yaml", manifest.as_bytes()), ("lib.yaml", lib.as_bytes())];
    let hash = toa_core::hash::hash_files(toa_core::hash::Algorithm::Sha1, &files).unwrap();
    let object = format!("lib_{hash}");
    write(&dir.join(&object).join("toa.yaml"), &manifest);
    write(&dir.join(&object).join("lib.yaml"), &lib);
    let o = toa(dir, &["--json", "--no-workspace", "verify", "--types", &object]);
    let (_, last) = records(&o);
    assert!(o.status.success(), "{}", text(&o));
    assert!(last["unchecked"].as_array().unwrap().is_empty(), "{}", text(&o));
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let (f, t) = (e.path(), to.join(e.file_name()));
        if e.file_type().unwrap().is_dir() {
            copy_tree(&f, &t);
        } else {
            std::fs::copy(&f, &t).unwrap();
        }
    }
}

/// The lists of a library: `include` and `local` are relative to the root of the library, in its
/// volumes too (5.1; code review E1, codex-1). Verified from outside the library, the objects its
/// volumes give are found where they are, by the library list, by a volume named directly and by
/// a volume a volume includes; an object no list leads to is still said.
#[test]
fn the_volumes_of_a_library_from_outside() {
    let lib = temp("volumes-lib");
    copy_tree(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/lee"), &lib);
    let w = temp("volumes-elsewhere");
    let at = |p: &str| format!("{}/{p}", lib.to_string_lossy().replace('\\', "/"));
    let ckt = "ckt_32f0677da570d11605bfc8af17b78ef37775b955";
    let ifc = "ifc_afe8e160fd6d950d8b1523099bab2640b4526e25";
    let checked = |list: &str| {
        let o = toa(&w, &["--no-workspace", "--offline", "--json", "verify", &at(list)]);
        let (lines, last) = records(&o);
        let ok: Vec<String> = of_kind(&lines, "object")
            .iter()
            .filter(|l| l["ok"] == true)
            .map(|l| l["name"].as_str().unwrap().to_string())
            .collect();
        (ok, last)
    };
    let (ok, last) = checked("library.source.jsonl");
    assert!(ok.contains(&ckt.to_string()) && ok.contains(&ifc.to_string()), "{ok:?} {last}");
    assert_eq!(last["unchecked"], serde_json::json!([]), "{last}");
    assert_eq!(last["ok"], true, "{last}");
    // a volume named itself: its local paths are still from the root of the library
    let (ok, last) = checked("library.source/af.source.jsonl");
    assert_eq!(ok, vec![ifc.to_string()], "{last}");
    assert_eq!(last["unchecked"], serde_json::json!([]), "{last}");
    // a volume that includes another volume, by its path from the root of the library
    write(
        &lib.join("library.source/32.source.jsonl"),
        &format!(
            "{{\"toa\": \"source/2\"}}\n{{\"include\": \"library.source/af.source.jsonl\"}}\n\
             {{\"object\": \"{ckt}\", \"sources\": [{{\"local\": \"{ckt}\"}}]}}\n"
        ),
    );
    let (ok, last) = checked("library.source/32.source.jsonl");
    assert!(ok.contains(&ckt.to_string()) && ok.contains(&ifc.to_string()), "{ok:?} {last}");
    assert_eq!(last["unchecked"], serde_json::json!([]), "{last}");
    // an object that is not there is said, as before
    write(
        &lib.join("library.source/af.source.jsonl"),
        "{\"toa\": \"source/2\"}\n{\"object\": \"ifc_0000000000000000000000000000000000000000\", \"sources\": [{\"local\": \"ifc_0000000000000000000000000000000000000000\"}]}\n",
    );
    let (_, last) = checked("library.source/af.source.jsonl");
    assert!(last["unchecked"].to_string().contains("not on this machine"), "{last}");
}

/// A file of a draft that a draft names, read for the type check (code review E8, codex-6): a link
/// is not followed, and is said as not read; a file that is not there is said otherwise.
#[cfg(unix)]
#[test]
fn a_linked_file_of_a_draft_it_names() {
    let d = repository("linked-ref");
    a_design(&d);
    let outside = temp("linked-ref-outside");
    std::fs::rename(d.join("ifc_draft-new/ifc.yaml"), outside.join("ifc.yaml")).unwrap();
    std::os::unix::fs::symlink(outside.join("ifc.yaml"), d.join("ifc_draft-new/ifc.yaml")).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_toa-ckt"))
        .args(["--json", "check", "ckt_draft-new"])
        .current_dir(&d)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    let (lines, last) = records(&o);
    assert!(last["unchecked"].to_string().contains("is a link"), "{lines:?}");
}

/// A type tool checking a draft on its own runs its own checks and the field definition: one
/// error per field, not one of each (code review E11, gemini-2): a value of the wrong form, a
/// field not known, fields missing.
#[test]
fn a_type_tool_says_a_field_once() {
    let d = temp("field-once");
    write(&d.join("ifc_draft-a/toa.yaml"), "toa: 1\ntype: ifc\ntitle: A\nlicense: MIT\n");
    write(&d.join("ifc_draft-a/ifc.yaml"), "module: \"a b\"\npins:\n- {name: a, dir: sideways}\n");
    write(&d.join("tbn_draft-a/toa.yaml"), "toa: 1\ntype: tbn\ntitle: A\nlicense: MIT\n");
    write(&d.join("tbn_draft-a/tbn.yaml"), "tolerance: 1\n");
    for (exe, draft, fields) in [
        (env!("CARGO_BIN_EXE_toa-ifc"), "ifc_draft-a", vec!["module", "pins/0/dir"]),
        (
            env!("CARGO_BIN_EXE_toa-tbn"),
            "tbn_draft-a",
            vec!["tolerance", "ifc", "socket", "files", "analyze", "metrics"],
        ),
    ] {
        let o = Command::new(exe).args(["--json", "check", draft]).current_dir(&d).output().unwrap();
        let (lines, last) = records(&o);
        let errors = of_kind(&lines, "diag").into_iter().filter(|l| l["level"] == "error").count();
        assert_eq!(errors, fields.len(), "{draft}: one error per field: {lines:?}");
        assert_eq!(last["errors"], fields.len(), "{last}");
    }
}

#[test]
fn changed_sibling_reports_python_cache_even_when_git_status_is_clean() {
    for tracked in [false, true] {
        let d = if tracked { repository("ignored-cache") } else { temp("plain-cache") };
        let draft = d.join("tbn_draft-analysis");
        write(&draft.join("toa.yaml"), "toa: 1\ntype: tbn\ntitle: Analysis\nlicense: MIT\n");
        write(&draft.join("tbn.yaml"), "name: analysis\n");
        write(&draft.join("analyze.py"), "print(1)\n");
        let hash = toa_repo::fs::verify_dir(&draft).unwrap().hash.unwrap();
        let name = format!("tbn_{hash}");
        let obj = d.join(&name);
        std::fs::rename(draft, &obj).unwrap();
        write(&d.join("lay_draft-next/toa.yaml"), "toa: 1\ntype: lay\ntitle: Next\nlicense: MIT\n");
        write(&d.join("lay_draft-next/lay.yaml"), "kind: laylark\nlanguage: laylark_0_2\n");
        write(
            &d.join("lay_draft-next/src/a.lyk"),
            "# SPDX-License-Identifier: MIT\nfrom __future__ import laylark_0_2\nx = 1\n",
        );
        if tracked {
            write(&d.join(".gitignore"), "__pycache__/\n*.generated\n");
            git(&d, &["add", "--all"]);
            git(&d, &["commit", "--quiet", "-m", "baseline"]);
            write(&obj.join("other.generated"), "ignored\n");
        }
        let cache = "__pycache__/analyze.cpython-312.pyc";
        write(&obj.join(cache), "bytecode");
        if tracked {
            let status = Command::new("git").current_dir(&d).args(["status", "--porcelain"]).output().unwrap();
            assert!(status.status.success() && status.stdout.is_empty(), "{status:?}");
        }
        for (cmd, arg, code) in
            [("verify", name.as_str(), "E_NAME_MISMATCH"), ("seal", "lay_draft-next", "E_SEAL_CHANGED")]
        {
            let o = toa(&d, &["--json", "--offline", cmd, arg]);
            assert!(!o.status.success());
            let (rows, _) = records(&o);
            let diag = rows.iter().find(|v| v["code"] == code).unwrap_or_else(|| panic!("{rows:?}"));
            let msg = diag["message"].as_str().unwrap();
            assert!(msg.contains(cache) && msg.contains("python -B"), "{msg}");
            if tracked {
                assert!(msg.contains("other.generated") && msg.contains(".gitignore"), "{msg}");
            }
        }
        assert!(obj.join(cache).is_file() && d.join("lay_draft-next").is_dir());
    }
}
