//! `toa fetch`, `toa source` and `toa source --publish` (docs/toa-commands.md 3.5, 3.6), run as a
//! user runs them, on libraries on this machine.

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
    scratch::Scratch::new("toa-cli-sources", label)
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

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn records(o: &Output) -> (Vec<Value>, Value) {
    let lines: Vec<Value> = String::from_utf8_lossy(&o.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("not JSON: {l}: {e}")))
        .collect();
    let last = lines.last().cloned().unwrap_or(Value::Null);
    assert_eq!(last["kind"], "result", "{lines:?}");
    (lines, last)
}

fn of_kind<'a>(lines: &'a [Value], kind: &str) -> Vec<&'a Value> {
    lines.iter().filter(|l| l["kind"] == kind).collect()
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

const SHA: &str = "ab0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcd";

/// A module definition and a circuit that needs a device definition file, sealed in `dir`
/// (outside any git repository: only the files are hashed). The names of the two.
fn sealed_pair(dir: &Path) -> (String, String) {
    write(&dir.join("ifc_draft-a/toa.yaml"), "toa: 1\ntype: ifc\ntitle: A buffer\nlicense: MIT\n");
    write(&dir.join("ifc_draft-a/ifc.yaml"), "module: buf\npins:\n- {name: a}\n");
    write(
        &dir.join("ckt_draft-b/toa.yaml"),
        &format!(
            "toa: 1\ntype: ckt\ntitle: B\nlicense: MIT\ndependencies:\n  toa:\n  - ifc_draft-a\n  file:\n  - {{file: devices.cdl, sha256: {SHA}}}\n"
        ),
    );
    write(
        &dir.join("ckt_draft-b/ckt.yaml"),
        "ifc: ifc_draft-a\nsubckt: buf\nform: ideal\nfiles:\n  netlist: [buf.scs]\n",
    );
    write(&dir.join("ckt_draft-b/buf.scs"), "subckt buf a\nends buf\n");
    let o = toa(dir, &["seal", "./"]);
    assert!(o.status.success(), "{}", text(&o));
    (one(dir, "ifc_"), one(dir, "ckt_"))
}

#[test]
fn fetch_expands_the_users_own_lists() {
    let root = temp("nested-fetch");
    let lib = root.join("lib");
    let (_, ckt) = sealed_pair(&lib);
    let work = root.join("work");
    write(
        &lib.join("library.source.jsonl"),
        &format!("{{\"toa\":\"source/2\"}}\n{{\"object\":\"{ckt}\",\"sources\":[{{\"local\":\"{ckt}\"}}]}}\n"),
    );
    write(&work.join("workspace.source.jsonl"), "{\"toa\":\"source/2\"}\n{\"include\":\"team/shared.source.jsonl\"}\n");
    write(&work.join("team/shared.source.jsonl"),
          "{\"toa\":\"source/2\"}\n{\"include\":\"library.source.jsonl\",\"sources\":[{\"git\":\"https://example.org/lib.git\"},{\"local\":\"../../lib\"}]}\n");
    let o = toa(&work, &["--offline", "verify", "workspace.source.jsonl", "--json"]);
    let (lines, result) = records(&o);
    assert_eq!(result["unchecked"], serde_json::json!([]), "{}", text(&o));
    assert!(of_kind(&lines, "object").iter().any(|r| r["name"] == ckt && r["ok"] == true));
    let o = toa(&work, &["--offline", "fetch", "-p", "buf.scs", &ckt]);
    assert!(o.status.success(), "{}", text(&o));
    assert_eq!(String::from_utf8_lossy(&o.stdout), "subckt buf a\nends buf\n", "{}", text(&o));
    let o = toa(&work, &["--offline", "index", "--follow-includes", "-o", "idx"]);
    assert!(o.status.success(), "{}", text(&o));
    let index: Value = serde_json::from_str(&read(&work.join("idx/index.json"))).unwrap();
    assert_eq!(index["libraries"], serde_json::json!([]));
}

#[test]
fn fetch_from_the_workspace() {
    let root = temp("fetch");
    let lib = root.join("lib");
    let (ifc, ckt) = sealed_pair(&lib);
    let work = root.join("work");
    write(
        &work.join("workspace.source.jsonl"),
        "{\"toa\": \"source/2\"}\n{\"include\": \"library.source.jsonl\", \"sources\": [{\"local\": \"../lib\"}]}\n",
    );
    write(&lib.join("library.source.jsonl"), "{\"toa\": \"source/2\"}\n");
    // found in the workspace: used where it is, not copied (3.6)
    let o = toa(&work, &["--json", "fetch", &ckt]);
    let (lines, last) = records(&o);
    assert_eq!(last["status"], "done", "{}", text(&o));
    assert!(of_kind(&lines, "fetched")[0]["path"].as_str().unwrap().contains("/lib/"));
    assert!(!work.join(&ckt).exists());
    // with -o, copied into DIR with its tree, so that DIR is whole
    let o = toa(&work, &["--json", "fetch", "-r", &ckt, "-o", "objs"]);
    let (lines, last) = records(&o);
    assert_eq!(last["status"], "done", "{}", text(&o));
    assert_eq!(of_kind(&lines, "fetched").len(), 2);
    assert!(work.join("objs").join(&ckt).is_dir() && work.join("objs").join(&ifc).is_dir());
    assert!(work.join("objs").join(format!("{ckt}.source.jsonl")).is_file(), "the list beside it too");
    assert!(!std::fs::read_dir(work.join("objs")).unwrap().any(|e| e
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".toa-tmp")));
    // one file to standard output
    let o = toa(&work, &["fetch", "-p", "buf.scs", &ckt]);
    assert_eq!(String::from_utf8_lossy(&o.stdout), "subckt buf a\nends buf\n");
    assert_eq!(toa(&work, &["--json", "fetch", "-p", "buf.scs", &ckt]).status.code(), Some(2), "not with --json");
    // not there: incomplete; a directory: a usage error (2.3)
    let o = toa(&work, &["--json", "--no-workspace", "--offline", "fetch", &ckt]);
    let (_, last) = records(&o);
    assert_eq!((last["status"].as_str(), o.status.code()), (Some("incomplete"), Some(1)));
    assert_eq!(toa(&work, &["fetch", "objs"]).status.code(), Some(2));
    // an object directory already here: the copy here is verified (3.6), no usage error
    let o = toa(&work.join("objs"), &["--json", "--no-workspace", "--offline", "fetch", "-n", &ckt]);
    let (_, last) = records(&o);
    assert_eq!(last["status"], "done", "{}", text(&o));
    // -p of a list that names two objects: one object only
    write(
        &work.join("two.source.jsonl"),
        &format!("{{\"toa\": \"source/2\"}}\n{{\"object\": \"{ckt}\"}}\n{{\"object\": \"{ifc}\"}}\n"),
    );
    assert_eq!(toa(&work, &["fetch", "-p", "buf.scs", "two.source.jsonl"]).status.code(), Some(2));
    // a list given that cannot be read is said, not taken for an empty one; a -w that names
    // nothing is a usage error whatever the command (2.1, 2.3)
    write(&work.join("broken.source.jsonl"), "{\"object\": \"x\"}\n");
    assert_eq!(toa(&work, &["fetch", "-n", "broken.source.jsonl"]).status.code(), Some(2));
    assert_eq!(toa(&work, &["-w", "missing.source.jsonl", "new", "doc"]).status.code(), Some(2));
}

#[test]
fn where_things_are() {
    let root = temp("source");
    let lib = root.join("lib");
    let (ifc, ckt) = sealed_pair(&lib);
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let cdl = root.join("pdk/devices.cdl");
    write(&cdl, "* devices\n");
    let ws =
        "{\"toa\": \"source/2\"}\n{\"include\": \"library.source.jsonl\", \"sources\": [{\"local\": \"../lib\"}]}\n\
         {\"file\": \"devices.cdl\", \"path\": \"../pdk/devices.cdl\"}\n";
    write(&work.join("workspace.source.jsonl"), ws);
    write(&lib.join("library.source.jsonl"), "{\"toa\": \"source/2\"}\n");
    // the file does not have the SHA-256 the circuit asks for: not matched, and -c says so
    let o = toa(&work, &["--json", "source", "-drc", &ckt]);
    let (lines, last) = records(&o);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert_eq!(last["status"], "incomplete");
    let objects = of_kind(&lines, "object");
    assert_eq!(objects.len(), 2);
    assert!(objects.iter().all(|x| x["state"] == "here"));
    let files = of_kind(&lines, "file");
    assert_eq!(files[0]["file"], "devices.cdl");
    assert_eq!(files[0]["state"], "missing");
    assert_eq!(files[0]["for"], serde_json::json!([ckt]));
    // -o writes a list of this machine; never a library list
    let o = toa(&work, &["source", "-dr", &ckt, "-o", "mine.source.jsonl"]);
    assert!(o.status.success(), "{}", text(&o));
    let mine = read(&work.join("mine.source.jsonl"));
    assert!(mine.contains(&ifc) && mine.contains("\"file\": \"devices.cdl\""), "{mine}");
    assert_eq!(toa(&work, &["source", &ckt, "-o", "library.source.jsonl"]).status.code(), Some(2));
    // without the workspace: missing
    let o = toa(&work, &["--json", "--no-workspace", "--offline", "source", &ckt]);
    let (lines, _) = records(&o);
    assert_eq!(of_kind(&lines, "object")[0]["state"], "missing");
}

#[test]
fn publish_tidies_the_library() {
    let lib = temp("publish");
    let (ifc, ckt) = sealed_pair(&lib);
    write(&lib.join("library.source.jsonl"), "{\"toa\": \"source/2\"}\n");
    let before = temp("publish-base");
    for e in std::fs::read_dir(&lib).unwrap() {
        let e = e.unwrap();
        let to = before.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            std::fs::create_dir_all(&to).unwrap();
            for f in std::fs::read_dir(e.path()).unwrap() {
                let f = f.unwrap();
                std::fs::copy(f.path(), to.join(f.file_name())).unwrap();
            }
        } else {
            std::fs::copy(e.path(), &to).unwrap();
        }
    }
    let to = "https://Example.org/lib.git";
    // --to is needed; an address that is no address is a usage error
    assert_eq!(toa(&lib, &["source", ".", "--publish"]).status.code(), Some(2));
    assert_eq!(toa(&lib, &["source", ".", "--publish", "--to", "../x"]).status.code(), Some(2));
    // -n: nothing changed
    let list = lib.join(format!("{ckt}.source.jsonl"));
    let old = read(&list);
    let o = toa(&lib, &["--json", "source", ".", "--publish", "--to", to, "-n"]);
    assert!(o.status.success(), "{}", text(&o));
    assert_eq!(read(&list), old);

    let o =
        toa(&lib, &["--json", "source", ".", "--publish", "--to", to, "--latest", "--base", &before.to_string_lossy()]);
    let (lines, last) = records(&o);
    assert_eq!(last["status"], "done", "{}", text(&o));
    assert_eq!(of_kind(&lines, "tidied").len(), 2);
    // the address as 5.3 writes it, the path, no commit, no local source
    let first = read(&list).lines().nth(1).unwrap().to_string();
    assert!(first.contains(&format!("{{\"git\": \"https://example.org/lib.git\", \"path\": \"{ckt}\"}}")), "{first}");
    assert!(!read(&list).contains("\"local\""));
    let public = of_kind(&lines, "public");
    let what = |w: &str| public.iter().filter(|x| x["what"] == w).count();
    assert_eq!(what("object"), 2);
    assert_eq!(what("file_dep"), 1, "the device definition file the circuit names");
    assert!(public.iter().any(|x| x["what"] == "address" && x["address"] == "https://example.org/lib.git"));
    assert!(public.iter().any(|x| x["what"] == "changed" && x["path"].as_str().unwrap().ends_with(".source.jsonl")));
    // the library list: each object, with its latest mark
    let l = read(&lib.join("library.source.jsonl"));
    assert!(l.contains(&ifc) && l.contains(&ckt) && l.contains("\"latest\": true"), "{l}");

    // again: nothing to tidy
    let o = toa(&lib, &["--json", "source", ".", "--publish", "--to", to]);
    let (lines, last) = records(&o);
    assert_eq!(last["status"], "done");
    assert!(of_kind(&lines, "tidied").is_empty());
    assert!(last["unchecked"]
        .as_array()
        .unwrap()
        .iter()
        .any(|u| u["what"].as_str().unwrap().contains("new or changed")));

    // an object moved: its list is tidied again, the new path in place of the old
    std::fs::create_dir_all(lib.join("sub")).unwrap();
    std::fs::rename(lib.join(&ckt), lib.join("sub").join(&ckt)).unwrap();
    std::fs::rename(&list, lib.join("sub").join(format!("{ckt}.source.jsonl"))).unwrap();
    let o = toa(&lib, &["--json", "source", ".", "--publish", "--to", to]);
    let (lines, _) = records(&o);
    assert_eq!(of_kind(&lines, "tidied").len(), 1, "{}", text(&o));
    let moved = read(&lib.join("sub").join(format!("{ckt}.source.jsonl")));
    assert!(
        moved.contains(&format!("\"path\": \"sub/{ckt}\"")) && !moved.contains(&format!("\"path\": \"{ckt}\"")),
        "{moved}"
    );

    // another address for a library tidied for this one: stopped, unless it moved
    let o = toa(&lib, &["--json", "source", ".", "--publish", "--to", "https://example.org/other.git"]);
    let (lines, _) = records(&o);
    assert_eq!(o.status.code(), Some(1));
    assert!(of_kind(&lines, "diag").iter().any(|x| x["code"] == "E_PUBLISH_ADDRESS"), "{lines:?}");
    let o =
        toa(&lib, &["--json", "source", ".", "--publish", "--to", "https://example.org/other.git", "--new-address"]);
    assert!(o.status.success(), "{}", text(&o));
    let both = read(&lib.join(format!("{ifc}.source.jsonl")));
    assert!(both.contains("other.git") && both.contains("example.org/lib.git"), "{both}");

    // a file line in a list of the library stops it
    write(&lib.join(format!("{ifc}.source.jsonl")), "{\"toa\": \"source/2\"}\n{\"file\": \"x\", \"path\": \"/x\"}\n");
    let o = toa(&lib, &["--json", "source", ".", "--publish", "--to", to, "--new-address"]);
    let (lines, _) = records(&o);
    assert!(of_kind(&lines, "diag").iter().any(|x| x["code"] == "E_PUBLISH_FILE_LINE"), "{lines:?}");
}

#[test]
fn latest_marks() {
    let lib = temp("marks");
    let (_, ckt) = sealed_pair(&lib);
    write(&lib.join("library.source.jsonl"), "{\"toa\": \"source/2\"}\n");
    let to = "https://example.org/lib.git";
    assert!(toa(&lib, &["source", ".", "--publish", "--to", to, "--latest"]).status.success());
    // the next generation, sealed: --latest moves the mark of the series to it
    assert!(toa(&lib, &["draft", &ckt, "--name", "two"]).status.success());
    write(&lib.join("ckt_draft-two/buf.scs"), "subckt buf a\n* two\nends buf\n");
    assert!(toa(&lib, &["seal", "./"]).status.success());
    let all: Vec<String> = std::fs::read_dir(&lib)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with("ckt_") && !n.contains('.'))
        .collect();
    let two = all.iter().find(|n| **n != ckt).unwrap().clone();
    let o = toa(&lib, &["--json", "source", ".", "--publish", "--to", to, "--latest"]);
    assert!(o.status.success(), "{}", text(&o));
    let marked = |n: &str| {
        let own = format!("{{\"object\": \"{n}\"");
        read(&lib.join("library.source.jsonl")).lines().any(|l| l.starts_with(&own) && l.contains("\"latest\": true"))
    };
    assert!(marked(&two) && !marked(&ckt));
    // two branches after the marked one: side (its third generation) and three, then four (the
    // fourth). Each is an end of the series; neither is newer than the other, so no mark moves
    // though four has the higher generation (5.2)
    let sealed_from = |from: &str, name: &str, body: &str| -> String {
        assert!(toa(&lib, &["draft", from, "--name", name]).status.success());
        write(&lib.join(format!("ckt_draft-{name}/buf.scs")), body);
        let before: Vec<String> =
            std::fs::read_dir(&lib).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
        assert!(toa(&lib, &["seal", "./"]).status.success());
        std::fs::read_dir(&lib)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .find(|n| n.starts_with("ckt_") && !n.contains('.') && !before.contains(n))
            .unwrap()
    };
    let side = sealed_from(&two, "side", "subckt buf a\n* side\nends buf\n");
    let three = sealed_from(&two, "three", "subckt buf a\n* three\nends buf\n");
    let four = sealed_from(&three, "four", "subckt buf a\n* four\nends buf\n");
    let o = toa(&lib, &["--json", "source", ".", "--publish", "--to", to, "--latest"]);
    let (lines, _) = records(&o);
    let w: Vec<&Value> = of_kind(&lines, "diag").into_iter().filter(|x| x["code"] == "W_LATEST_CANDIDATES").collect();
    assert!(w.len() == 1 && w[0].to_string().contains(&side) && w[0].to_string().contains(&four), "{lines:?}");
    assert!(marked(&two), "the mark stays where it was");
    // marked back by hand: the other of the branch loses it
    assert!(toa(&lib, &["source", ".", "--publish", "--to", to, "--mark", &ckt]).status.success());
    assert!(marked(&ckt) && !marked(&two));
    assert!(toa(&lib, &["source", ".", "--publish", "--to", to, "--unmark", &ckt]).status.success());
    assert!(!marked(&ckt));
    // a mark that cannot be given stops it before anything is written (2.8)
    let list = lib.join(format!("{two}.source.jsonl"));
    std::fs::remove_file(&list).unwrap();
    let before = read(&lib.join("library.source.jsonl"));
    let gone = "ckt_0123456789abcdef0123456789abcdef01234567";
    let o = toa(&lib, &["--json", "source", ".", "--publish", "--to", to, "--mark", gone]);
    let (lines, _) = records(&o);
    assert!(of_kind(&lines, "diag").iter().any(|x| x["code"] == "E_PUBLISH_MARK"), "{lines:?}");
    assert!(!list.exists(), "its list is not written");
    assert_eq!(read(&lib.join("library.source.jsonl")), before);
}

/// With `--base`, the public list holds every object new against it, those tidied before and not
/// pushed yet too: looked at again with `-n` before committing, it lists them all (3.5).
#[test]
fn publish_lists_what_is_new_against_the_base() {
    let lib = temp("publish-again");
    let (_, ckt) = sealed_pair(&lib);
    write(&lib.join("library.source.jsonl"), "{\"toa\": \"source/2\"}\n");
    let empty = temp("publish-again-base");
    let to = "https://example.org/lib.git";
    let base = empty.to_string_lossy().to_string();
    let o = toa(&lib, &["source", ".", "--publish", "--to", to, "--base", &base]);
    assert!(o.status.success(), "{}", text(&o));
    for args in [&["-n"][..], &[][..]] {
        let mut a = vec!["--json", "source", ".", "--publish", "--to", to, "--base", &base];
        a.extend(args);
        let o = toa(&lib, &a);
        let (lines, last) = records(&o);
        assert_eq!(last["status"], "done", "{}", text(&o));
        assert!(of_kind(&lines, "tidied").is_empty(), "tidied before");
        let public = of_kind(&lines, "public");
        let what = |w: &str| public.iter().filter(|x| x["what"] == w).count();
        assert_eq!(what("object"), 2, "{args:?}: {public:?}");
        assert!(public.iter().any(|x| x["what"] == "file_dep" && x["object"] == ckt.as_str()), "{public:?}");
        // the addresses their lists hold, though nothing is tidied now
        assert!(what("address") >= 1, "{args:?}: {public:?}");
    }
    // without --base: only what is tidied now, and said so
    let o = toa(&lib, &["--json", "source", ".", "--publish", "--to", to, "-n"]);
    let (lines, _) = records(&o);
    assert!(of_kind(&lines, "public").iter().all(|x| x["what"] != "object"));
}

/// `fetch -p` (review 8, M36): an object given as its directory, from anywhere, is read there
/// (Codex r7-36, Gemini R8-48); a reader that goes ends it with 141, not 0 (Codex R8-11); a
/// broken list given with `-w` is a usage error, 2.
#[test]
fn print_a_file_of_an_object() {
    let lib = temp("print-file");
    let (_, ckt) = sealed_pair(&lib);
    let away = temp("print-file-away");
    let at = lib.join(&ckt).to_string_lossy().to_string();
    let o = toa(&away, &["--no-workspace", "--offline", "fetch", &at, "-p", "toa.yaml"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(String::from_utf8_lossy(&o.stdout).starts_with("toa: 1"), "{}", text(&o));
    // the reading end closed before it writes
    let c = Command::new(env!("CARGO_BIN_EXE_toa"))
        .args(["--no-workspace", "--offline", "fetch", &at, "-p", "toa.yaml"])
        .current_dir(&away)
        .stdout(reader_gone())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let o = c.wait_with_output().unwrap();
    assert_eq!(o.status.code(), Some(141), "{}", String::from_utf8_lossy(&o.stderr));
    // a broken list given by name
    write(&away.join("broken.source.jsonl"), "{\"toa\": \"source/2\"}\nnot a line\n");
    let o = toa(&away, &["--no-workspace", "-w", "broken.source.jsonl", "fetch", &ckt, "-n"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
}

/// A reader that goes (review 8, S18; 2.7): the command still does its work, cleans what it
/// made for the time being, and ends with 141. Here a sealing whose results are read by no one:
/// the objects are sealed, no temporary directory is left.
#[test]
fn a_reader_that_goes() {
    let lib = temp("reader-goes");
    write(&lib.join("ifc_draft-a/toa.yaml"), "toa: 1\ntype: ifc\ntitle: A buffer\nlicense: MIT\n");
    write(&lib.join("ifc_draft-a/ifc.yaml"), "module: buf\npins:\n- {name: a}\n");
    let c = Command::new(env!("CARGO_BIN_EXE_toa"))
        .args(["--no-workspace", "--offline", "--json", "seal", "./"])
        .current_dir(&lib)
        .stdout(reader_gone())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let o = c.wait_with_output().unwrap();
    assert_eq!(o.status.code(), Some(141), "{}", String::from_utf8_lossy(&o.stderr));
    let names: Vec<String> =
        std::fs::read_dir(&lib).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    assert!(names.iter().any(|n| n.starts_with("ifc_") && !n.contains('.')), "sealed: {names:?}");
    assert!(!names.iter().any(|n| n.contains("_draft-")), "{names:?}");
    assert!(!names.iter().any(|n| n.starts_with(".toa-tmp")), "nothing left for the time being: {names:?}");
}

/// `fetch -r` says each object as it comes, then goes on to what it depends on: a reader that goes
/// after the first does not cut the fetching short (review 8, S18).
#[test]
fn a_reader_that_goes_before_the_dependencies() {
    let root = temp("reader-goes-deps");
    let lib = root.join("lib");
    let (ifc, ckt) = sealed_pair(&lib);
    write(&lib.join("library.source.jsonl"), "{\"toa\": \"source/2\"}\n");
    let work = root.join("work");
    write(
        &work.join("workspace.source.jsonl"),
        "{\"toa\": \"source/2\"}\n{\"include\": \"library.source.jsonl\", \"sources\": [{\"local\": \"../lib\"}]}\n",
    );
    let c = Command::new(env!("CARGO_BIN_EXE_toa"))
        .args(["--offline", "--json", "fetch", "-r", &ckt, "-o", "out"])
        .current_dir(&work)
        .stdout(reader_gone())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let o = c.wait_with_output().unwrap();
    assert_eq!(o.status.code(), Some(141), "{}", String::from_utf8_lossy(&o.stderr));
    for n in [&ckt, &ifc] {
        assert!(work.join("out").join(n).is_dir(), "{n} fetched: {}", String::from_utf8_lossy(&o.stderr));
    }
}

/// Downloading (review 8, S14): an address that cannot be reached is tried once in a run, and said
/// for every object it was the way to (7.3; Fable R8-16); an object a library's list on this
/// machine marks removed is not listed from it (5.2; Gemini R8-33).
#[test]
fn an_address_not_reached_and_a_removed_line() {
    let root = temp("dead-address");
    let a = format!("ifc_{}", "3".repeat(40));
    let b = format!("ifc_{}", "4".repeat(40));
    write(
        &root.join("dead.source.jsonl"),
        &format!(
            "{{\"toa\": \"source/2\"}}\n{{\"object\": \"{a}\", \"sources\": [{{\"git\": \"https://127.0.0.1:9/a.git\", \"path\": \"a\"}}]}}\n\
             {{\"object\": \"{b}\", \"sources\": [{{\"git\": \"https://127.0.0.1:9/a.git\", \"path\": \"b\"}}]}}\n"
        ),
    );
    let o = toa(&root, &["--no-workspace", "-w", "dead.source.jsonl", "fetch", &a, &b, "-o", "out"]);
    let t = text(&o);
    assert_eq!(o.status.code(), Some(1), "{t}");
    assert_eq!(t.matches("a.git by name").count(), 1, "one attempt for both: {t}");
    assert!(t.contains("not reached earlier in this run"), "{t}");

    let lib = root.join("lib");
    let (ifc, _) = sealed_pair(&lib);
    let gone = format!("ifc_{}", "2".repeat(40));
    write(
        &lib.join("library.source.jsonl"),
        &format!(
            "{{\"toa\": \"source/2\"}}\n{{\"object\": \"{ifc}\", \"sources\": [{{\"local\": \"{ifc}\"}}]}}\n{{\"object\": \"{gone}\", \"removed\": true}}\n"
        ),
    );
    let o = toa(&root, &["--no-workspace", "--json", "fetch", "-n", "lib/library.source.jsonl"]);
    let t = text(&o);
    assert!(t.contains(&ifc) && !t.contains(&gone), "{t}");
}

#[test]
fn publication_refuses_duplicate_json_members() {
    let lib = temp("publish-duplicate-member");
    let (ifc, _) = sealed_pair(&lib);
    let path = lib.join("library.source.jsonl");
    let bad = format!(
        "{{\"toa\":\"source/2\"}}\n{{\"object\":\"{ifc}\",\"sources\":[{{\"local\":\"a\",\"l\\u006fcal\":\"b\"}}]}}\n"
    );
    write(&path, &bad);
    let o = toa(&lib, &["source", ".", "--publish", "--to", "https://example.org/lib.git"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("duplicate JSON member"), "{}", text(&o));
    assert_eq!(read(&path), bad);

    write(&path, "{\"toa\":\"source/2\"}\n");
    let gone = "doc_1234567890123456789012345678901234567890";
    let record = lib.join(format!("{gone}.removed.json"));
    write(
        &record,
        &format!("{{\"toa\":\"removed/2\",\"object\":\"{gone}\",\"path\":\"{gone}\",\"p\\u0061th\":\"{gone}\"}}\n"),
    );
    for args in [&["check", "."][..], &["source", ".", "--publish", "--to", "https://example.org/lib.git"][..]] {
        let o = toa(&lib, args);
        assert_eq!(o.status.code(), Some(1), "{}", text(&o));
        assert!(text(&o).contains("duplicate JSON member"), "{}", text(&o));
    }
}

/// `--publish` (review 8, S15): an include line of the library list whose sources are local to
/// this machine does not stay in it (Fable r7-34), so the library check after it passes.
#[test]
fn publish_leaves_no_local_include() {
    let lib = temp("publish-local-include");
    sealed_pair(&lib);
    write(
        &lib.join("library.source.jsonl"),
        "{\"toa\": \"source/2\"}\n{\"include\": \"more.source.jsonl\", \"sources\": [{\"local\": \"../elsewhere\"}]}\n",
    );
    let o = toa(&lib, &["source", ".", "--publish", "--to", "https://example.org/lib.git"]);
    assert!(o.status.success(), "{}", text(&o));
    let list = read(&lib.join("library.source.jsonl"));
    assert!(!list.contains("elsewhere") && !list.contains("more.source.jsonl"), "{list}");
    let o = toa(&lib, &["--json", "check", "."]);
    assert!(!text(&o).contains("E_SOURCE_LIST"), "{}", text(&o));
}

#[test]
fn an_explicit_directory_is_verified_before_any_output() {
    let root = temp("given-directory");
    let lib = root.join("lib");
    let (_, ckt) = sealed_pair(&lib);
    let other = root.join("other").join(&ckt);
    std::fs::create_dir_all(&other).unwrap();
    for entry in std::fs::read_dir(lib.join(&ckt)).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), other.join(entry.file_name())).unwrap();
    }
    write(&other.join("buf.scs"), "damaged copy\n");
    let given = other.to_str().unwrap();
    for args in [
        vec!["--offline", "-w", "lib", "fetch", "-n", given],
        vec!["--offline", "-w", "lib", "fetch", "-p", "buf.scs", given],
        vec!["--offline", "-w", "lib", "fetch", "-o", "out", given],
    ] {
        let result = toa(&root, &args);
        assert_eq!(result.status.code(), Some(1), "{}", text(&result));
        if args.contains(&"-p") {
            assert!(result.stdout.is_empty(), "{}", text(&result));
        }
    }
    assert!(!root.join("out").join(&ckt).exists());

    let link_dir = |target: &Path, link: &Path| {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        assert!(Command::new("cmd.exe").args(["/C", "mklink", "/J"]).arg(link).arg(target).status().unwrap().success());
    };
    let result = |object: &Path| toa(&root, &["fetch", "-p", "buf.scs", object.to_str().unwrap()]);
    let link = root.join("linked");
    link_dir(&lib, &link);
    let object = lib.join(&ckt);
    let fetched = result(&link.join(&ckt));
    assert!(fetched.status.success(), "{}", text(&fetched));
    assert_eq!(fetched.stdout, std::fs::read(object.join("buf.scs")).unwrap());

    let linked_object = other.with_file_name("linked-object").join(&ckt);
    std::fs::create_dir_all(linked_object.parent().unwrap()).unwrap();
    link_dir(&object, &linked_object);
    for object in [linked_object.clone(), linked_object.join(".")] {
        let fetched = result(&object);
        assert_eq!(fetched.status.code(), Some(1), "{}", text(&fetched));
        assert!(text(&fetched).contains("not a real directory"), "{}", text(&fetched));
        assert!(fetched.stdout.is_empty());
    }

    link_dir(&other, &object.join("linked-member"));
    let fetched = result(&link.join(&ckt));
    assert_eq!(fetched.status.code(), Some(1), "{}", text(&fetched));
    assert!(text(&fetched).contains("E_TREE_KIND"), "{}", text(&fetched));
    assert!(fetched.stdout.is_empty());
}

#[test]
fn default_workspace_list_is_only_in_the_current_directory() {
    let root = temp("default-workspace");
    let lib = root.join("lib");
    let (_, ckt) = sealed_pair(&lib);
    write(
        &root.join("workspace.source.jsonl"),
        "{\"toa\": \"source/2\"}\n{\"include\": \"library.source.jsonl\", \"sources\": [{\"local\": \"lib\"}]}\n",
    );
    write(&lib.join("library.source.jsonl"), "{\"toa\": \"source/2\"}\n");
    let sub = root.join("sub");
    std::fs::create_dir(&sub).unwrap();
    assert_eq!(toa(&root, &["--offline", "fetch", "-n", &ckt]).status.code(), Some(0));
    assert_eq!(toa(&sub, &["--offline", "fetch", "-n", &ckt]).status.code(), Some(1));
    assert_eq!(
        toa(&sub, &["--offline", "-w", "../workspace.source.jsonl", "fetch", "-n", &ckt]).status.code(),
        Some(0)
    );
}

#[test]
fn changing_only_a_file_dependency_is_an_update() {
    let root = temp("file-update");
    let lib = root.join("lib");
    let (_, old) = sealed_pair(&lib);
    write(&lib.join("library.source.jsonl"), "{\"toa\":\"source/2\"}\n");
    let run = |args: &[&str]| {
        let o = toa(&lib, args);
        assert!(o.status.success(), "{args:?}: {}", text(&o));
    };
    run(&["draft", &old, "--name", "two"]);
    let manifest = lib.join("ckt_draft-two/toa.yaml");
    write(&manifest, &read(&manifest).replace("devices.cdl", "other.cdl"));
    run(&["seal", "./"]);
    run(&["source", ".", "--publish", "--to", "https://example.org/test.git", "--latest"]);
    let o = toa(&root, &["--offline", "-w", "lib", "source", "-u", &old, "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let (lines, _) = records(&o);
    let updates = of_kind(&lines, "update");
    assert_eq!(updates.len(), 1, "{}", text(&o));
    let o = toa(&root, &["--offline", "-w", "lib", "index", "-o", "idx"]);
    assert!(o.status.success(), "{}", text(&o));
    let file = root.join(format!("idx/objects/{}/{old}.json", &old[4..6]));
    let indexed: Value = serde_json::from_str(&read(&file)).unwrap();
    assert_eq!(indexed["newer"][0]["name"], updates[0]["newer"]);
    assert_eq!(
        (&updates[0]["deps_changed"], &indexed["newer"][0]["dependencies_changed"]),
        (&Value::Bool(true), &Value::Bool(true))
    );
    let o = toa(&root, &["--offline", "-w", "lib", "source", "-u", &old]);
    assert!(text(&o).contains("dependencies changed"), "{}", text(&o));
}

#[test]
fn updates_read_explicit_library_and_its_volumes() {
    let root = temp("implicit-updates");
    let lib = root.join("lib");
    let (_, old) = sealed_pair(&lib);
    assert!(toa(&lib, &["draft", &old, "--name", "two"]).status.success());
    write(&lib.join("ckt_draft-two/buf.scs"), "subckt buf a\n* next\nends buf\n");
    let o = toa(&lib, &["seal", "./"]);
    assert!(o.status.success(), "{}", text(&o));
    let new = std::fs::read_dir(&lib)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().into_string().unwrap())
        .find(|n| toa_core::name::is_object_name(n) && n.starts_with("ckt_") && n != &old)
        .unwrap();
    write(
        &lib.join("library.source.jsonl"),
        "{\"toa\": \"source/2\"}\n{\"include\": \"library.source/objects.source.jsonl\"}\n",
    );
    write(
        &lib.join("library.source/objects.source.jsonl"),
        &format!("{{\"toa\": \"source/2\"}}\n{{\"object\": \"{new}\", \"latest\": true}}\n"),
    );
    for arg in ["lib", "lib/library.source.jsonl"] {
        let o = toa(&root, &["--json", "--offline", "-w", arg, "source", "-u", &old]);
        let (lines, _) = records(&o);
        assert_eq!(
            of_kind(&lines, "update").first().map(|x| &x["newer"]),
            Some(&Value::String(new.clone())),
            "{}",
            text(&o)
        );
    }
}

#[test]
fn file_templates_keep_distinct_hashes_and_the_unhashed_request() {
    let root = temp("source-hashes");
    let no_hash = "";
    let first = format!(", sha256: {}", "a".repeat(64));
    let second = format!(", sha256: {}", "b".repeat(64));
    for (index, hash) in [no_hash, first.as_str(), second.as_str()].into_iter().enumerate() {
        let d = root.join(format!("doc_draft-template-{index}"));
        write(&d.join("toa.yaml"), &format!("toa: 1\ntype: doc\ntitle: Template {index}\nlicense: MIT\ndependencies:\n  file: [{{file: settings.txt{hash}}}]\n"));
        write(&d.join("README.md"), &format!("template {index}\n"));
    }
    let o = toa(&root, &["seal", "./"]);
    assert!(o.status.success(), "{}", text(&o));
    let names: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok().filter(|n| toa_core::name::is_object_name(n)))
        .collect();
    let mut args = vec!["source", "-d", "-o", "template.source.jsonl"];
    args.extend(names.iter().map(String::as_str));
    let o = toa(&root, &args);
    assert!(root.join("template.source.jsonl").exists(), "{}", text(&o));
    let file = read(&root.join("template.source.jsonl"));
    let rows: Vec<Value> = file
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .filter(|r: &Value| r["file"] == "settings.txt")
        .collect();
    assert_eq!(rows.len(), 3, "{file}");
    for expected in [Value::Null, Value::String("a".repeat(64)), Value::String("b".repeat(64))] {
        assert!(rows.iter().any(|l| l["sha256"] == expected), "{file}");
    }
}
