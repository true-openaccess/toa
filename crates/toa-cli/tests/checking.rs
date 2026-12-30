//! `toa check` (docs/toa-commands.md 3.7, 6): the library check on a checkout, against a checkout
//! of the base, with rules tables and type checks; and the CI of a library of 7, item 11, run on a
//! sample repository with git.

use std::path::{Path, PathBuf};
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
    scratch::Scratch::new("toa-cli-check", label)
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

fn codes(lines: &[Value]) -> Vec<String> {
    lines
        .iter()
        .filter(|l| l["kind"] == "diag")
        .map(|l| format!("{} {}", l["level"].as_str().unwrap(), l["code"].as_str().unwrap()))
        .collect()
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

/// Copy a directory, `.git` left out.
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        if e.file_name() == ".git" {
            continue;
        }
        if e.file_type().unwrap().is_dir() {
            copy(&e.path(), &to.join(e.file_name()));
        } else {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
}

/// A small library, published: a module definition and a circuit, sealed and tidied.
fn library(dir: &Path) -> (String, String) {
    write(&dir.join(".gitattributes"), "* -text\n");
    write(&dir.join("ifc_draft-a/toa.yaml"), "toa: 1\ntype: ifc\ntitle: A buffer\nlicense: MIT\n");
    write(&dir.join("ifc_draft-a/ifc.yaml"), "module: buf\npins:\n- {name: a}\n");
    write(
        &dir.join("ckt_draft-b/toa.yaml"),
        "toa: 1\ntype: ckt\ntitle: B\nlicense: MIT\ndependencies:\n  toa:\n  - ifc_draft-a\n",
    );
    write(
        &dir.join("ckt_draft-b/ckt.yaml"),
        "ifc: ifc_draft-a\nsubckt: buf\nform: ideal\nfiles:\n  netlist: [buf.scs]\n",
    );
    write(&dir.join("ckt_draft-b/buf.scs"), "subckt buf a\nends buf\n");
    let o = toa(dir, &["seal", "./"]);
    assert!(o.status.success(), "{}", text(&o));
    write(&dir.join("library.source.jsonl"), "{\"toa\": \"source/2\"}\n");
    let o = toa(dir, &["source", ".", "--publish", "--to", "https://example.org/lib.git"]);
    assert!(o.status.success(), "{}", text(&o));
    (one(dir, "ifc_"), one(dir, "ckt_"))
}

#[test]
fn the_directory_by_6_4() {
    let lib = temp("lib");
    let (ifc, ckt) = library(&lib);
    let o = toa(&lib, &["--json", "check", "."]);
    let (lines, last) = records(&o);
    assert_eq!(last["status"], "done", "{}", text(&o));
    let unchecked: Vec<&str> =
        last["unchecked"].as_array().unwrap().iter().map(|u| u["what"].as_str().unwrap()).collect();
    assert!(unchecked.iter().any(|u| u.contains("descendant")), "the part of git is said: {unchecked:?}");
    assert!(codes(&lines).is_empty(), "{lines:?}");

    // a draft; an object whose content does not match its name; an empty directory
    write(&lib.join("doc_draft-x/toa.yaml"), "toa: 1\ntype: doc\ntitle: X\n");
    write(&lib.join(&ifc).join("extra.txt"), "x\n");
    std::fs::create_dir_all(lib.join("sub/empty")).unwrap();
    let o = toa(&lib, &["--json", "check", "."]);
    let (lines, last) = records(&o);
    assert_eq!((last["status"].as_str(), o.status.code()), (Some("problems"), Some(1)));
    let c = codes(&lines);
    for want in ["error E_LIB_DRAFT", "error E_LIB_TREE_HASH", "error E_LIB_EMPTY_DIR"] {
        assert!(c.iter().any(|x| x == want), "{want}: {c:?}");
    }

    // only the library list and its volumes have local sources (6.4 item 6); a removal record's
    // reason has no length limit (4.2)
    std::fs::remove_dir_all(lib.join("doc_draft-x")).unwrap();
    std::fs::remove_file(lib.join(&ifc).join("extra.txt")).unwrap();
    std::fs::remove_dir_all(lib.join("sub")).unwrap();
    write(
        &lib.join("more.source.jsonl"),
        "{\"toa\": \"source/2\"}\n{\"include\": \"x.source.jsonl\", \"sources\": [{\"local\": \"/home/me\"}]}\n",
    );
    let long = "r".repeat(2000);
    let o = toa(&lib, &["new", "removal", &ckt, "--reason", &long, "--to", "https://example.org/lib.git"]);
    assert!(o.status.success(), "{}", text(&o));
    std::fs::remove_dir_all(lib.join(&ckt)).unwrap();
    std::fs::remove_file(lib.join(format!("{ckt}.source.jsonl"))).unwrap();
    let o = toa(&lib, &["--json", "check", "."]);
    let (lines, _) = records(&o);
    let at = |code: &str| -> Vec<String> {
        lines.iter().filter(|l| l["code"] == code).map(|l| l["path"].as_str().unwrap_or("").to_string()).collect()
    };
    assert!(at("E_SOURCE_LIST").iter().any(|p| p == "more.source.jsonl"), "{lines:?}");
    assert!(!lines.iter().any(|l| l["message"].as_str().is_some_and(|m| m.contains("reason"))), "{lines:?}");
}

#[test]
fn against_the_base() {
    let lib = temp("against");
    let (ifc, ckt) = library(&lib);
    write(&lib.join(format!("{ifc}.notes/20261129-a.md")), "a note\n");
    let base = temp("against-base");
    copy(&lib, &base);
    let b = base.to_string_lossy().to_string();
    let o = toa(&lib, &["--json", "check", ".", "--base", &b]);
    let (_, last) = records(&o);
    assert_eq!(last["status"], "done", "{}", text(&o));

    // a note changed; the circuit removed with a true record; an untrue record
    write(&lib.join(format!("{ifc}.notes/20261129-a.md")), "another note\n");
    let o = toa(&lib, &["new", "removal", &ckt, "--reason", "gone"]);
    assert!(o.status.success(), "{}", text(&o));
    std::fs::remove_dir_all(lib.join(&ckt)).unwrap();
    std::fs::remove_file(lib.join(format!("{ckt}.source.jsonl"))).unwrap();
    let fake = "doc_0123456789abcdef0123456789abcdef01234567";
    write(
        &lib.join(format!("{fake}.removed.json")),
        &format!("{{\n  \"toa\": \"removed/2\",\n  \"object\": \"{fake}\",\n  \"path\": \"{fake}\"\n}}\n"),
    );
    let o = toa(&lib, &["--json", "check", ".", "--base", &b]);
    let (lines, _) = records(&o);
    let c = codes(&lines);
    assert!(c.contains(&"error E_LIB_NOTE_CHANGED".to_string()), "{c:?}");
    assert!(c.contains(&"warning W_REMOVAL_UNVERIFIED".to_string()), "nothing in the base to confirm it: {c:?}");
    assert!(!c.iter().any(|x| x.contains("E_REMOVAL")), "the record of the circuit is true: {c:?}");
    // a record that does not say what the object said
    let rec = lib.join(format!("{ckt}.removed.json"));
    let t = std::fs::read_to_string(&rec).unwrap().replace("\"license\": \"MIT\"", "\"license\": \"CC0-1.0\"");
    std::fs::write(&rec, t).unwrap();
    let o = toa(&lib, &["--json", "check", ".", "--base", &b]);
    let (lines, _) = records(&o);
    assert!(codes(&lines).contains(&"error E_REMOVAL".to_string()), "{lines:?}");
    // two records of the fake object, of two copies, that disagree in license (4.2)
    write(
        &lib.join(format!("old/{fake}.removed.json")),
        &format!(
            "{{\"toa\": \"removed/2\", \"object\": \"{fake}\", \"path\": \"old/{fake}\", \"license\": \"MIT\"}}\n"
        ),
    );
    let o = toa(&lib, &["--json", "check", "."]);
    let (lines, _) = records(&o);
    let d: Vec<&Value> = lines.iter().filter(|x| x["kind"] == "diag" && x["code"] == "E_REMOVAL").collect();
    assert!(d.iter().any(|x| x["message"].as_str().unwrap().contains("in license")), "{lines:?}");
}

#[test]
fn rules_tables() {
    let lib = temp("rules");
    let (_, ckt) = library(&lib);
    let rules_dir = temp("rules-table");
    let rules = rules_dir.join("p.rules.jsonl");
    write(
        &rules,
        "{\"toa\": \"rules/1\", \"title\": \"A platform\", \"version\": \"2026-11-29\"}\n\
         {\"rule\": \"license-allowed\", \"message\": \"only these licences\", \"file\": \"toa.yaml\", \"key\": \"license\", \"match\": \"^(Apache-2\\\\.0|CC0-1\\\\.0)$\"}\n\
         {\"rule\": \"readme\", \"level\": \"warning\", \"message\": \"a README\", \"prefix\": [\"ckt\"], \"file\": \"README.md\", \"require\": true}\n\
         {\"rule\": \"no-local\", \"message\": \"no local paths\", \"prefix\": [\"ckt\"], \"file\": \"**/*.scs\", \"forbid\": \"/home/\"}\n\
         {\"rule\": \"no-host\", \"in\": \"library\", \"message\": \"no internal host\", \"file\": \"**/*.source.jsonl\", \"forbid\": \"example\\\\.org\"}\n\
         {\"rule\": \"no-external\", \"raise\": \"I_EXTERNAL_DEP\", \"level\": \"error\", \"message\": \"no outside objects\"}\n",
    );
    let r = rules.to_string_lossy().to_string();
    let o = toa(&lib, &["--json", "check", ".", "--rules", &r]);
    let (lines, last) = records(&o);
    let diags: Vec<&Value> = lines.iter().filter(|l| l["kind"] == "diag").collect();
    let by = |rule: &str| diags.iter().filter(|d| d["rule"] == rule).count();
    assert_eq!(by("license-allowed"), 2, "MIT is not allowed: {diags:?}");
    assert_eq!(by("readme"), 1);
    assert_eq!(by("no-local"), 0);
    assert!(by("no-host") >= 2, "both lists name example.org: {diags:?}");
    assert!(diags.iter().all(|d| d["rules"] == "p.rules.jsonl"));
    assert_eq!(last["rules"][0]["title"], "A platform");
    assert_eq!(last["rules"][0]["rules"], 5);
    assert_eq!(o.status.code(), Some(1));
    let _ = ckt;

    // with a base, a rule that requires a key looks at the library as it is, changed or not; a
    // file too large to read is said in unchecked, not passed over
    write(&lib.join("platform.yaml"), "owner: someone\n");
    let base = temp("rules-base");
    copy(&lib, &base);
    let b = base.to_string_lossy().to_string();
    let big = lib.join("big.yaml");
    std::fs::File::create(&big).unwrap().set_len(toa_repo::rules::MAX_FILE + 1).unwrap();
    let owner_dir = temp("rules-owner");
    let owner = owner_dir.join("p.rules.jsonl");
    write(
        &owner,
        "{\"toa\": \"rules/1\", \"title\": \"T\", \"version\": \"1\"}\n\
         {\"rule\": \"owner\", \"in\": \"library\", \"message\": \"an owner\", \"file\": \"platform.yaml\", \"key\": \"owner\", \"require\": true}\n\
         {\"rule\": \"big\", \"in\": \"library\", \"message\": \"m\", \"file\": \"big.yaml\", \"key\": \"x\", \"forbid\": \"y\"}\n",
    );
    let o = toa(&lib, &["--json", "check", ".", "--base", &b, "--rules", &owner.to_string_lossy()]);
    std::fs::remove_file(&big).unwrap();
    let (lines, last) = records(&o);
    assert!(!lines.iter().any(|l| l["rule"] == "owner"), "{lines:?}");
    let unchecked = last["unchecked"].as_array().unwrap();
    assert!(unchecked.iter().any(|u| u["what"].as_str().unwrap().starts_with("big.yaml")), "{unchecked:?}");
    std::fs::remove_file(lib.join("platform.yaml")).unwrap();

    // a table that cannot be read: nothing is checked, exit code 2
    let bad_dir = temp("rules-bad");
    let bad = bad_dir.join("p.rules.jsonl");
    write(&bad, "{\"toa\": \"rules/1\", \"title\": \"T\", \"version\": \"1\"}\n{\"rule\": \"x\", \"message\": \"m\", \"raise\": \"E_LIB_DRAFT\", \"level\": \"error\"}\n");
    let o = toa(&lib, &["--json", "check", ".", "--rules", &bad.to_string_lossy()]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    // for machines the last line all the same, why in it (2.6)
    let (lines, last) = records(&o);
    assert_eq!(lines.len(), 1, "nothing but the last line: {lines:?}");
    assert_eq!(last["status"], "usage");
    assert!(last["why"][0].as_str().unwrap().contains("cannot be read"), "{last}");
}

#[test]
fn raising_only_what_is_new() {
    // a library whose circuit depends on an object of another library
    let lib = temp("raise");
    let (ifc, _) = library(&lib);
    let other = "ifc_0123456789abcdef0123456789abcdef01234567";
    write(
        &lib.join("ckt_draft-c/toa.yaml"),
        &format!("toa: 1\ntype: ckt\ntitle: C\nlicense: MIT\ndependencies:\n  toa:\n  - {ifc}\n"),
    );
    write(
        &lib.join("ckt_draft-c/ckt.yaml"),
        &format!("ifc: {ifc}\nsubckt: buf\nform: ideal\nfiles:\n  netlist: [buf.scs]\n"),
    );
    write(&lib.join("ckt_draft-c/buf.scs"), "subckt buf a\nends buf\n");
    let rules_dir = temp("raise-table");
    let rules = rules_dir.join("p.rules.jsonl");
    write(
        &rules,
        "{\"toa\": \"rules/1\", \"title\": \"T\", \"version\": \"1\"}\n\
         {\"rule\": \"no-external\", \"raise\": \"I_EXTERNAL_DEP\", \"level\": \"error\", \"message\": \"no outside objects\"}\n",
    );
    let r = rules.to_string_lossy().to_string();
    // a document that refers outside is no dependency; one that depends outside is
    write(
        &lib.join("doc_draft-d/toa.yaml"),
        &format!("toa: 1\ntype: doc\ntitle: D\nlicense: MIT\ndependencies:\n  toa:\n  - {other}\n"),
    );
    write(&lib.join("doc_draft-d/README.md"), "d\n");
    assert!(toa(&lib, &["seal", "./"]).status.success());
    let base = temp("raise-base");
    copy(&lib, &base);
    let b = base.to_string_lossy().to_string();
    // the outside dependency was there before: not raised against the base, raised without one
    let o = toa(&lib, &["--json", "check", ".", "--base", &b, "--rules", &r]);
    let (lines, _) = records(&o);
    assert!(codes(&lines).contains(&"info I_EXTERNAL_DEP".to_string()), "{lines:?}");
    let o = toa(&lib, &["--json", "check", ".", "--rules", &r]);
    let (lines, _) = records(&o);
    assert!(codes(&lines).contains(&"error I_EXTERNAL_DEP".to_string()), "{lines:?}");

    // a new object that depends on the same outside object: one hint for each object and
    // dependency, so the new one is raised and the old one is not
    write(
        &lib.join("doc_draft-e/toa.yaml"),
        &format!("toa: 1\ntype: doc\ntitle: E\nlicense: MIT\ndependencies:\n  toa:\n  - {other}\n"),
    );
    write(&lib.join("doc_draft-e/README.md"), "e\n");
    assert!(toa(&lib, &["seal", "./"]).status.success());
    let o = toa(&lib, &["--json", "check", ".", "--base", &b, "--rules", &r]);
    let (lines, _) = records(&o);
    let hints: Vec<(String, String)> = lines
        .iter()
        .filter(|l| l["code"] == "I_EXTERNAL_DEP")
        .map(|l| (l["object"].as_str().unwrap_or("").to_string(), l["level"].as_str().unwrap().to_string()))
        .collect();
    assert_eq!(hints.len(), 2, "{hints:?}");
    let new = hints.iter().find(|(o, _)| o.as_str() != one(&base, "doc_")).unwrap();
    assert_eq!(new.1, "error", "{hints:?}");
    assert!(hints.iter().any(|(_, l)| l == "info"), "{hints:?}");
}

#[test]
fn types_only_when_asked() {
    let lib = temp("types");
    library(&lib);
    // an object made by hand, as another tool might: a pin twice (a hard rule of the text of 12.4,
    // which only toa-ifc checks) and a file the type does not have (a check of content); its name
    // is its hash, so 6.4 alone finds nothing
    let files: Vec<(&str, &[u8])> = vec![
        (
            "ifc.yaml",
            b"module: z
pins:
- {name: a}
- {name: a}\n",
        ),
        ("notes.txt", b"x\n"),
        (
            "toa.yaml",
            b"toa: 1
type: ifc
title: Z
license: MIT\n",
        ),
    ];
    let h = toa_core::hash::hash_files(toa_core::hash::Algorithm::Sha1, &files).unwrap();
    for (p, b) in &files {
        write(&lib.join(format!("ifc_{h}")).join(p), std::str::from_utf8(b).unwrap());
    }
    let o = toa(&lib, &["--json", "check", "."]);
    let (_, last) = records(&o);
    assert_eq!(last["status"], "done", "no type check unless asked: {}", text(&o));
    let o = toa(&lib, &["--json", "check", ".", "--types"]);
    let (lines, last) = records(&o);
    assert_eq!(last["status"], "problems", "{}", text(&o));
    let c = codes(&lines);
    assert!(c.contains(&"error E_PIN_TWICE".to_string()), "a hard rule: an error: {c:?}");
    assert!(c.contains(&"warning E_FILES_EXTRA".to_string()), "a check of content: a warning (3.7): {c:?}");

    // a platform raises it back to an error with a rules table (the code table marks it raisable)
    let rules_dir = temp("types-raise");
    let rules = rules_dir.join("p.rules.jsonl");
    write(
        &rules,
        "{\"toa\": \"rules/1\", \"title\": \"T\", \"version\": \"1\"}\n\
         {\"rule\": \"no-extra\", \"raise\": \"E_FILES_EXTRA\", \"level\": \"error\", \"message\": \"no extra files\"}\n",
    );
    let r = rules.to_string_lossy().to_string();
    let o = toa(&lib, &["--json", "check", ".", "--types", "--rules", &r]);
    let (lines, _) = records(&o);
    let raised: Vec<&Value> = lines.iter().filter(|l| l["code"] == "E_FILES_EXTRA").collect();
    assert!(raised.len() == 1 && raised[0]["level"] == "error" && raised[0]["rule"] == "no-extra", "{raised:?}");
    // against a base that had it, the base is checked the same way: an old problem, not raised
    let base = temp("types-base");
    copy(&lib, &base);
    let b = base.to_string_lossy().to_string();
    let o = toa(&lib, &["--json", "check", ".", "--types", "--rules", &r, "--base", &b]);
    let (lines, _) = records(&o);
    assert!(codes(&lines).contains(&"warning E_FILES_EXTRA".to_string()), "{lines:?}");
}

fn git(dir: &Path, args: &[&str]) -> String {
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
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

/// The CI of 7, item 11, on a sample repository: a good commit passes; an executable file, an
/// object directory whose stored tree is not its name, and a commit that is not a descendant of
/// the base do not; a plain directory named like `archive2026_<40 hex>` is no object.
#[test]
fn the_ci_of_a_library() {
    // on Windows the bash of Git for Windows (the one on PATH may be WSL's, which takes other
    // paths), found from git's exec path
    let bash: PathBuf = if cfg!(windows) {
        let exec = git(Path::new("."), &["--exec-path"]);
        let found = Path::new(&exec).ancestors().map(|d| d.join("bin/bash.exe")).find(|p| p.is_file());
        match found {
            Some(b) => b,
            None => {
                eprintln!("skipped: no bash of Git for Windows");
                return;
            }
        }
    } else {
        PathBuf::from("bash")
    };
    if Command::new(&bash).arg("-c").arg("true").output().is_err() {
        eprintln!("skipped: no bash");
        return;
    }
    // bash takes paths with `/` between levels, on Windows too
    let slashed = |p: &Path| p.to_string_lossy().replace('\\', "/");
    let script = slashed(
        &std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/ci/library-ci.sh")).unwrap(),
    );
    let script = script.strip_prefix("//?/").unwrap_or(&script).to_string();
    let toa_exe = slashed(Path::new(env!("CARGO_BIN_EXE_toa")));
    let root = temp("ci");
    let repo = root.join("lib");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main", "--object-format=sha1"]);
    git(&repo, &["config", "core.autocrlf", "false"]);
    library(&repo);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "first"]);
    let base = git(&repo, &["rev-parse", "HEAD"]);
    let run = |head: &str| -> Output {
        Command::new(&bash)
            .arg(&script)
            .current_dir(&repo)
            .env("BASE", &base)
            .env("HEAD", head)
            .env("TOA", &toa_exe)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap()
    };
    // good: a document added, and a plain directory that only looks like an object
    write(&repo.join("doc_draft-n/toa.yaml"), "toa: 1\ntype: doc\ntitle: Notes\nlicense: MIT\n");
    write(&repo.join("doc_draft-n/README.md"), "n\n");
    assert!(toa(&repo, &["seal", "./"]).status.success());
    assert!(toa(&repo, &["source", ".", "--publish", "--to", "https://example.org/lib.git"]).status.success());
    write(&repo.join("old/archive2026_0123456789abcdef0123456789abcdef01234567/notes.txt"), "kept\n");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "good"]);
    let good = git(&repo, &["rev-parse", "HEAD"]);
    let o = run(&good);
    assert!(o.status.success(), "the good commit: {}", text(&o));

    // a git too old: said so before anything else (Virtuoso line 19.8 item 6)
    let old = root.join("old-git");
    scratch::write_exe(&old.join("git"), b"#!/bin/sh\necho 'git version 2.17.1'\n");
    // put first on PATH inside bash: the bash.exe of Git for Windows puts its own first
    let first = "p=$1; if command -v cygpath >/dev/null; then p=$(cygpath -u \"$p\"); fi; \
                 export PATH=\"$p:$PATH\"; exec bash \"$2\"";
    let o = Command::new(&bash)
        .args(["-c", first, "_", &slashed(&old), &script])
        .current_dir(&repo)
        .env("BASE", &base)
        .env("HEAD", &good)
        .env("TOA", &toa_exe)
        .output()
        .unwrap();
    assert!(!o.status.success() && text(&o).contains("git 2.17.1 is too old"), "{}", text(&o));

    // an executable file
    let doc = one(&repo, "doc_");
    git(&repo, &["update-index", "--chmod=+x", &format!("{doc}/README.md")]);
    git(&repo, &["commit", "-qm", "exec"]);
    let o = run(&git(&repo, &["rev-parse", "HEAD"]));
    assert!(!o.status.success() && text(&o).contains("mode 100755"), "{}", text(&o));
    git(&repo, &["reset", "-q", "--hard", &good]);

    // a directory named as an object whose tree is not that object
    let wrong = "doc_0123456789abcdef0123456789abcdef01234567";
    write(&repo.join(wrong).join("toa.yaml"), "toa: 1\ntype: doc\ntitle: W\n");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "wrong"]);
    let o = run(&git(&repo, &["rev-parse", "HEAD"]));
    assert!(!o.status.success() && text(&o).contains("tree differs from its name"), "{}", text(&o));
    git(&repo, &["reset", "-q", "--hard", &good]);

    let run_from = |from: &str, head: &str| -> Output {
        Command::new(&bash)
            .arg(&script)
            .current_dir(&repo)
            .env("BASE", from)
            .env("HEAD", head)
            .env("TOA", &toa_exe)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap()
    };
    // an object removed in one commit and put back with another note in the next: each commit
    // passes against the one before it, the new head against the base does not (6.4)
    write(&repo.join(format!("{doc}.notes/20261129-a.md")), "a note\n");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "noted"]);
    let noted = git(&repo, &["rev-parse", "HEAD"]);
    let o = toa(&repo, &["new", "removal", &doc, "--reason", "gone", "--to", "https://example.org/lib.git"]);
    assert!(o.status.success(), "{}", text(&o));
    for p in [doc.clone(), format!("{doc}.notes"), format!("{doc}.source.jsonl")] {
        git(&repo, &["rm", "-rq", &p]);
    }
    assert!(toa(&repo, &["source", ".", "--publish", "--to", "https://example.org/lib.git"]).status.success());
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "removed"]);
    git(&repo, &["checkout", "-q", &noted, "--", &doc, &format!("{doc}.source.jsonl")]);
    std::fs::remove_file(repo.join(format!("{doc}.removed.json"))).unwrap();
    write(&repo.join(format!("{doc}.notes/20261129-a.md")), "another note\n");
    assert!(toa(&repo, &["source", ".", "--publish", "--to", "https://example.org/lib.git"]).status.success());
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "back"]);
    let back = git(&repo, &["rev-parse", "HEAD"]);
    let o = run_from(&noted, &back);
    assert!(!o.status.success() && text(&o).contains("E_LIB_NOTE_CHANGED"), "{}", text(&o));
    git(&repo, &["reset", "-q", "--hard", &good]);

    // the base only a second parent of the new head: not on its first-parent chain (1.6)
    git(&repo, &["checkout", "-q", "-b", "side", &base]);
    write(&repo.join("side.txt"), "side\n");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "side"]);
    git(&repo, &["merge", "-q", "--no-ff", "-m", "merge", &good]);
    let merged = git(&repo, &["rev-parse", "HEAD"]);
    let o = run_from(&good, &merged);
    assert!(!o.status.success() && text(&o).contains("first-parent chain"), "{}", text(&o));
    git(&repo, &["checkout", "-q", "main"]);

    // not a descendant of the base: history rewritten
    git(&repo, &["checkout", "-q", "--orphan", "other"]);
    git(&repo, &["commit", "-qm", "rewritten"]);
    let o = run(&git(&repo, &["rev-parse", "HEAD"]));
    assert!(!o.status.success(), "{}", text(&o));
    git(&repo, &["checkout", "-q", "-f", "main"]);
    git(&repo, &["reset", "-q", "--hard", &good]);

    // review 8, S13: the first push of the publication branch, BASE all zeros as a push event
    // gives it: every commit from the first is checked, the first against the empty tree (6.4)
    for zeros in ["0000000000000000000000000000000000000000", ""] {
        let o = run_from(zeros, &good);
        assert!(o.status.success(), "BASE {zeros:?}: {}", text(&o));
    }
    // a type tool not installed: the check is not whole, which is no pass
    let alone = root.join("toa-alone");
    std::fs::create_dir_all(&alone).unwrap();
    let lone = alone.join(format!("toa{}", std::env::consts::EXE_SUFFIX));
    scratch::copy_exe(Path::new(env!("CARGO_BIN_EXE_toa")), &lone);
    // cargo puts its target directory on PATH, where the type tools are: not for this run
    let target = Path::new(env!("CARGO_BIN_EXE_toa")).parent().unwrap().to_path_buf();
    let no_tools = std::env::join_paths(
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).filter(|d| !d.starts_with(&target)),
    )
    .unwrap();
    let o = Command::new(&bash)
        .arg(&script)
        .current_dir(&repo)
        .env("BASE", &base)
        .env("HEAD", &good)
        .env("TOA", slashed(&lone))
        .env("PATH", &no_tools)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(!o.status.success() && text(&o).contains("the check is not whole"), "{}", text(&o));

    // A symbolic link in a real Unix checkout does not pass.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("README.md", repo.join(&doc).join("link.md")).unwrap();
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-qm", "a link"]);
        let o = run(&git(&repo, &["rev-parse", "HEAD"]));
        assert!(!o.status.success() && text(&o).contains("mode 120000"), "{}", text(&o));
        git(&repo, &["reset", "-q", "--hard", &good]);
    }
    // APFS rejects non-UTF-8 file names with EILSEQ before they can be added to Git.
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::os::unix::ffi::OsStrExt;
        let odd = repo.join("old").join(std::ffi::OsStr::from_bytes(b"latin1-\xe9.txt"));
        std::fs::write(&odd, b"x\n").unwrap();
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-qm", "a name not in UTF-8"]);
        let o = run(&git(&repo, &["rev-parse", "HEAD"]));
        assert!(!o.status.success(), "{}", text(&o));
        git(&repo, &["reset", "-q", "--hard", &good]);
    }
    std::fs::remove_dir_all(&root).unwrap();
}

/// `toa index` (3.8): the libraries of the workspace, into the current directory; run again, only
/// what changed is new; a library that cannot be read keeps what was read and makes it exit 1.
#[test]
fn an_index_of_the_workspace() {
    let ws = temp("index");
    let lib = ws.join("lib");
    let (ifc, _) = library(&lib);
    write(
        &ws.join("workspace.source.jsonl"),
        "{\"toa\": \"source/2\"}\n{\"include\": \"library.source.jsonl\", \"group\": \"mine\", \"sources\": [{\"local\": \"lib\"}]}\n\
         {\"include\": \"library.source.jsonl\", \"group\": \"gone\", \"sources\": [{\"local\": \"nowhere\"}]}\n",
    );
    let o = toa(&ws, &["index", "--json", "--offline"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    let (lines, last) = records(&o);
    assert_eq!(last["status"], "incomplete");
    let libs: Vec<&Value> = lines.iter().filter(|l| l["kind"] == "library").collect();
    assert_eq!(libs[0]["key"], "mine");
    assert_eq!(
        (libs[0]["ok"].as_bool(), libs[0]["objects"].as_u64(), libs[0]["new"].as_u64()),
        (Some(true), Some(2), Some(2))
    );
    assert_eq!(libs[1]["ok"], false);
    assert!(codes(&lines).contains(&"error E_INDEX_LIBRARY".to_string()));
    assert!(ws.join("index.json").is_file() && ws.join("objects").is_dir());
    let (_, h) = ifc.split_once('_').unwrap();
    let o: Value =
        serde_json::from_slice(&std::fs::read(ws.join("objects").join(&h[..2]).join(format!("{ifc}.json"))).unwrap())
            .unwrap();
    assert!(o["first_seen"].as_str().unwrap().ends_with('Z'));
    // only the library that is there, into another directory: done; run again, nothing new
    write(
        &ws.join("workspace.source.jsonl"),
        "{\"toa\": \"source/2\"}\n{\"include\": \"library.source.jsonl\", \"group\": \"mine\", \"sources\": [{\"local\": \"lib\"}]}\n",
    );
    for new in [2, 0] {
        let o = toa(&ws, &["index", "-o", "idx", "--json"]);
        assert!(o.status.success(), "{}", text(&o));
        let (lines, _) = records(&o);
        let l = lines.iter().find(|l| l["kind"] == "library").unwrap();
        assert_eq!(l["new"], new);
    }
    let other = ws.join("other");
    library(&other);
    for (args, expected) in [
        (vec!["--no-workspace", "-w", "lib/library.source.jsonl", "index", "-o", "one", "--json"], 1),
        (
            vec![
                "--no-workspace",
                "-w",
                "lib/library.source.jsonl",
                "-w",
                "other/library.source.jsonl",
                "index",
                "-o",
                "both",
                "--json",
            ],
            2,
        ),
    ] {
        let o = toa(&ws, &args);
        assert!(o.status.success(), "{}", text(&o));
        let (lines, _) = records(&o);
        assert_eq!(lines.iter().filter(|l| l["kind"] == "library").count(), expected);
    }
    let o = toa(&ws, &["index", "x"]);
    assert_eq!(o.status.code(), Some(2));
    // a reader that goes before the first library is said (review 8, S18; 2.7): the index is
    // still written whole, and the command ends with 141
    let c = std::process::Command::new(env!("CARGO_BIN_EXE_toa"))
        .args(["index", "-o", "piped", "--json"])
        .current_dir(&ws)
        .stdout(reader_gone())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let o = c.wait_with_output().unwrap();
    assert_eq!(o.status.code(), Some(141), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(ws.join("piped/index.json").is_file() && ws.join("piped/objects").is_dir());
    let names: Vec<String> =
        std::fs::read_dir(&ws).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    assert!(!names.iter().any(|n| n.starts_with(".toa-tmp")), "{names:?}");
}

/// A git that seals but does not download as toa asks (review 8, S12): 2.25, as on Ubuntu 20.04.
/// Sealing in a repository needs 2.24, by the commands of the second computation, so it seals;
/// downloading needs 2.29: `--git=system` stops and says why, and auto downloads with the built-in
/// git. Here the installed git answers `--version` as 2.25.1 and does the rest itself.
#[cfg(unix)]
#[test]
fn a_git_that_seals_and_does_not_download() {
    let root = temp("git-2-25");
    let real = String::from_utf8(Command::new("sh").args(["-c", "command -v git"]).output().unwrap().stdout).unwrap();
    let bin = root.join("bin");
    scratch::write_exe(
        &bin.join("git"),
        format!(
            "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'git version 2.25.1'; exit 0; fi\nexec {} \"$@\"\n",
            real.trim()
        )
        .as_bytes(),
    );
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
    let repo = root.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    write(&repo.join(".gitattributes"), "* -text\n");
    git(&repo, &["add", "-A"]);
    git(&repo, &["-c", "user.name=T", "-c", "user.email=t@example.org", "commit", "-qm", "one"]);
    write(&repo.join("doc_draft-x/toa.yaml"), "toa: 1\ntype: doc\ntitle: X\nlicense: MIT\n");
    write(&repo.join("doc_draft-x/README.md"), "x\n");
    let run = |dir: &Path, args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_toa"))
            .args(args)
            .current_dir(dir)
            .env("PATH", &path)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap()
    };
    let o = run(&repo, &["--no-workspace", "seal", "./"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(!repo.join("doc_draft-x").exists(), "{}", text(&o));
    let n = format!("doc_{}", "0123456789abcdef".repeat(3).get(..40).unwrap());
    write(
        &root.join("ws.source.jsonl"),
        &format!(
            "{{\"toa\": \"source/2\"}}\n{{\"object\": \"{n}\", \"sources\": [{{\"git\": \"https://127.0.0.1:9/none.git\", \"path\": \"doc/{n}\"}}]}}\n"
        ),
    );
    let o = run(&root, &["--no-workspace", "--git=system", "fetch", &n, "-w", "ws.source.jsonl", "-o", "out"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("too old: downloading needs git 2.29"), "{}", text(&o));
    let o = run(&root, &["--no-workspace", "fetch", &n, "-w", "ws.source.jsonl", "-o", "out"]);
    assert!(text(&o).contains("using the built-in git"), "{}", text(&o));
}

/// What representative commands say keeps the table of codes (code review A7, codex-17): each code
/// is in the table, with a section, at the table's level, except an error a user forced or that
/// `check --types` gives as a warning (its `forceable` says so), and a code a rules table raised
/// (its `rule` says so, and the table marks the code raisable).
#[test]
fn what_commands_say_keeps_the_table() {
    let lib = temp("table");
    library(&lib);
    let files: Vec<(&str, &[u8])> = vec![
        ("ifc.yaml", b"module: z\npins:\n- {name: a}\n- {name: a}\n"),
        ("notes.txt", b"x\n"),
        ("toa.yaml", b"toa: 1\ntype: ifc\ntitle: Z\nlicense: MIT\n"),
    ];
    let h = toa_core::hash::hash_files(toa_core::hash::Algorithm::Sha1, &files).unwrap();
    for (p, b) in &files {
        write(&lib.join(format!("ifc_{h}")).join(p), std::str::from_utf8(b).unwrap());
    }
    let rules_dir = temp("table-rules");
    let rules = rules_dir.join("p.rules.jsonl");
    write(
        &rules,
        "{\"toa\": \"rules/1\", \"title\": \"T\", \"version\": \"1\"}\n\
         {\"rule\": \"no-extra\", \"raise\": \"E_FILES_EXTRA\", \"level\": \"error\", \"message\": \"no extra files\"}\n\
         {\"rule\": \"apache\", \"message\": \"Apache only\", \"file\": \"toa.yaml\", \"key\": \"license\", \"match\": \"^Apache-2\\\\.0$\"}\n",
    );
    let r = rules.to_string_lossy().to_string();
    let drafts = temp("table-drafts");
    write(&drafts.join("ifc_draft-a/toa.yaml"), "toa: 1\ntype: ifc\ntitle: A\nlicense: MIT\n");
    write(&drafts.join("ifc_draft-a/ifc.yaml"), "module: \"a b\"\npins:\n- {name: a, dir: sideways}\n");
    write(&drafts.join("tbn_draft-a/toa.yaml"), "toa: 1\ntype: tbn\ntitle: A\nlicense: MIT\n");
    write(&drafts.join("tbn_draft-a/tbn.yaml"), "tolerance: 1\n");
    let mut said: Vec<Value> = Vec::new();
    for (dir, args) in [
        (&lib, vec!["--json", "check", ".", "--types"]),
        (&lib, vec!["--json", "check", ".", "--types", "--rules", &r]),
        (&drafts, vec!["--no-workspace", "--json", "verify", "--types", "ifc_draft-a", "tbn_draft-a"]),
    ] {
        let (lines, _) = records(&toa(dir, &args));
        said.extend(lines.into_iter().filter(|l| l["kind"] == "diag"));
    }
    for (exe, draft) in [(env!("CARGO_BIN_EXE_toa-ifc"), "ifc_draft-a"), (env!("CARGO_BIN_EXE_toa-tbn"), "tbn_draft-a")]
    {
        let o = Command::new(exe).args(["--json", "check", draft]).current_dir(&*drafts).output().unwrap();
        let (lines, _) = records(&o);
        said.extend(lines.into_iter().filter(|l| l["kind"] == "diag"));
    }
    assert!(said.len() > 20, "{said:?}");
    assert!(said.iter().any(|d| d["rule"] == "no-extra") && said.iter().any(|d| d["rule"] == "apache"), "{said:?}");
    assert!(said.iter().any(|d| d["forceable"] == true && d["level"] == "warning"), "{said:?}");
    // what these samples say, each code with the section it is said under, by who says it (codex-17):
    // the core says a field it does not know by 3.2.4, a type tool by its own chapter
    let expected: &[(&str, &str, &str)] = &[
        ("E_PIN_TWICE", "toa-ifc", "12.4"),
        ("E_FILES_EXTRA", "toa-ifc", "12.4"),
        ("E_RULE", "toa", "6"),
        ("E_FIELD_UNKNOWN", "toa", "3.2.4"),
        ("E_FIELD", "toa-ifc", "12.2"),
        ("E_FIELD_UNKNOWN", "toa-ifc", "12.2"),
        ("E_FIELD_MISSING", "toa-tbn", "14.2"),
        ("E_FIELD_UNKNOWN", "toa-tbn", "14.2"),
    ];
    let by = |d: &Value| d["tool"].as_str().unwrap_or("toa").to_string();
    for d in &said {
        let (code, who) = (d["code"].as_str().unwrap(), by(d));
        let want =
            expected.iter().find(|(c, t, _)| *c == code && *t == who).unwrap_or_else(|| panic!("not expected: {d}"));
        assert_eq!(d["spec"], want.2, "{code} by {who}: {d}");
    }
    for (c, t, _) in expected {
        assert!(said.iter().any(|d| d["code"] == *c && by(d) == *t), "{c} by {t} is said");
    }
    let section = regex_free_section;
    for d in &said {
        let code = d["code"].as_str().unwrap();
        let c = toa_core::codes::get(code).unwrap_or_else(|| panic!("{code} is not in the table: {d}"));
        let level = d["level"].as_str().unwrap();
        if d.get("rule").is_some() {
            // a screening rule's own code, at the rule's level; or a code of the table raised
            assert!(code.ends_with("_RULE") || c.raise, "raised, so raisable: {d}");
            continue;
        }
        assert!(section(d["spec"].as_str().unwrap_or("")), "a section: {d}");
        if level != c.level {
            assert!(
                c.level == "error" && d["forceable"] == true && level != "error",
                "{code} at {level}, the table says {}: {d}",
                c.level
            );
        }
    }
}

/// A numbered section or annex reference such as `3.2.4`, `9` or `D.3`.
fn regex_free_section(s: &str) -> bool {
    !s.is_empty()
        && s.split_once('.')
            .filter(|(annex, _)| matches!(*annex, "A" | "B" | "C" | "D"))
            .map_or(s, |(_, section)| section)
            .split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// `toa-tbn check` of a testbench whose first netlist includes a Verilog-A module that
/// instantiates the socket, with attributes before it and its parameters written right after its
/// name or after a space (codex-t1): not at the top level of the first netlist, an error.
#[test]
fn a_socket_in_an_included_module_with_attributes() {
    let drafts = temp("socket-attributes");
    write(&drafts.join("ifc_draft-s/toa.yaml"), "toa: 1\ntype: ifc\ntitle: S\nlicense: MIT\n");
    write(&drafts.join("ifc_draft-s/ifc.yaml"), "module: stage\npins:\n- {name: a}\n- {name: b}\n");
    let t = drafts.join("tbn_draft-t");
    write(&t.join("toa.yaml"), "toa: 1\ntype: tbn\ntitle: T\nlicense: MIT\ndependencies:\n  toa: [ifc_draft-s]\n");
    write(
        &t.join("tbn.yaml"),
        "ifc: ifc_draft-s\nsocket: stage\nfiles:\n  netlist: [tb.scs, wrap.va]\n\
         analyze: {entry: analyze.py, python: '>=3.6', results: psfascii}\n\
         metrics:\n- {id: gain, unit: '1', better: higher, tolerance: {rel: 1.0e-2}}\n",
    );
    write(&t.join("tb.scs"), "simulator lang=spectre\nahdl_include \"wrap.va\"\nI0 (a b) stage\n");
    write(&t.join("analyze.py"), "print(1)\n");
    for inst in ["(* keep *) stage#(.k(1)) x0(a,b);", "(* keep *) stage #(.k(1)) x0(a,b);"] {
        write(
            &t.join("wrap.va"),
            &format!("`include \"disciplines.vams\"\nmodule wrap(a, b);\nelectrical a, b;\n{inst}\nendmodule\n"),
        );
        let o = Command::new(env!("CARGO_BIN_EXE_toa-tbn"))
            .args(["--json", "check", "tbn_draft-t"])
            .current_dir(&*drafts)
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(1), "{inst}: {}", text(&o));
        let (lines, _) = records(&o);
        let socket: Vec<&Value> = lines.iter().filter(|l| l["code"] == "E_SOCKET").collect();
        assert_eq!(socket.len(), 1, "{inst}: {lines:?}");
        assert!(socket[0]["message"].as_str().unwrap().contains("the instance x0 of stage"), "{inst}: {lines:?}");
    }
}
