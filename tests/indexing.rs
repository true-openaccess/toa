//! `toa index` (docs/toa-commands.md 3.8, doc/index-format.md) on libraries made for the test:
//! objects, lineage, reverse lookups, newer versions, notes, removal records, the time each was
//! first seen, runs again, and a library that cannot be read. No commit is read.

#[path = "support.rs"]
mod support;

use std::path::Path;

use serde_json::{json, Value};
use support::{library, temp, write};
use toa_repo::index::{self, Options};
use toa_repo::seal::{self, SealOptions};

fn dir_named(parent: &Path, prefix: &str) -> String {
    std::fs::read_dir(parent)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .find(|n| n.starts_with(prefix) && !n.contains('.'))
        .unwrap()
}

fn read_json(p: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).unwrap()
}

fn object(out: &Path, name: &str) -> Value {
    let (_, h) = name.split_once('_').unwrap();
    read_json(&out.join("objects").join(&h[..2]).join(format!("{name}.json")))
}

const T1: i64 = 1_795_000_000;
const T2: i64 = T1 + 3600;
const T3: i64 = T2 + 3600;

/// The time a run started, as the index writes it.
fn at(t: i64) -> String {
    format!("2026-11-18T{:02}:06:40Z", 11 + (t - T1) / 3600)
}

fn options(ws: &Path, out: &Path, now: i64) -> Options {
    Options {
        lists: vec![ws.join("workspace.source.jsonl")],
        out: out.to_path_buf(),
        offline: true,
        tool: "toa test".into(),
        store_in: ws.join("tmp"),
        now: Some(now),
        ..Default::default()
    }
}

#[test]
fn an_index_of_one_library() {
    let home = temp("index-home");
    let lib = temp("index-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    let opts = SealOptions { lookup: vec![lib.to_path_buf()], ..SealOptions::default() };

    write(&lib.join("ifc/x/ifc_draft-a/toa.yaml"), b"toa: 1\ntype: ifc\ntitle: X\nlicense: MIT\n");
    write(&lib.join("ifc/x/ifc_draft-a/ifc.yaml"), b"module: x\npins:\n- {name: a}\n");
    seal::seal(&g, &lib.join("ifc/x"), &opts).unwrap();
    let ip = dir_named(&lib.join("ifc/x"), "ifc_");
    support::ckt_draft(&lib.join("ckt/x/s.v1/ckt_draft-b"), &ip, None);
    write(&lib.join("doc/x/titled/doc_draft-d/toa.yaml"), b"toa: 1\ntype: doc\ntitle: Written title\nlicense: MIT\n");
    write(&lib.join("doc/x/titled/doc_draft-d/README.md"), b"# Not this\n");
    write(
        &lib.join("doc/x/untitled/doc_draft-e/toa.yaml"),
        format!("toa: 1\ntype: doc\ntitle: Kickback notes\nlicense: MIT\nreferences:\n  toa: [{ip}]\n").as_bytes(),
    );
    write(&lib.join("doc/x/untitled/doc_draft-e/README.md"), b"## Kickback notes ##\n\nText.\n");
    for d in ["ckt/x/s.v1", "doc/x/titled", "doc/x/untitled"] {
        seal::seal(&g, &lib.join(d), &opts).unwrap();
    }
    let v1 = dir_named(&lib.join("ckt/x/s.v1"), "ckt_");
    let titled = dir_named(&lib.join("doc/x/titled"), "doc_");
    let untitled = dir_named(&lib.join("doc/x/untitled"), "doc_");

    let ws = temp("index-ws");
    let list = format!(
        "{{\"toa\": \"source/2\"}}\n{{\"include\": \"library.source.jsonl\", \"group\": \"mine\", \"sources\": [{{\"local\": \"{}\"}}]}}\n",
        lib.to_string_lossy().replace('\\', "/")
    );
    write(&ws.join("workspace.source.jsonl"), list.as_bytes());
    let out = ws.join("index");

    // the first run: everything is new, first seen now
    let r = index::build(&g, &options(&ws, &out, T1), None).unwrap();
    assert_eq!((r.objects, r.valid), (4, 4));
    assert_eq!(r.libraries.len(), 1);
    assert_eq!((r.libraries[0].ok, r.libraries[0].objects, r.libraries[0].new, r.libraries[0].gone), (true, 4, 4, 0));
    let root = read_json(&out.join("index.json"));
    assert_eq!(root["toa-index"], 4);
    assert_eq!(root["standard"], "0.2");
    assert_eq!(root["built"], at(T1));
    assert_eq!(root["libraries"][0]["address"], Value::Null, "no local paths in an index");
    assert!(root["libraries"][0].get("commit").is_none(), "no commits are read");
    assert_eq!(object(&out, &v1)["first_seen"], at(T1));
    assert_eq!(object(&out, &v1)["locations"][0]["first_seen"], at(T1));

    // the second generation, with sidecar files
    support::ckt_draft(&lib.join("ckt/x/s.v2/ckt_draft-c"), &ip, Some(&v1));
    write(&lib.join("ckt/x/s.v2/ckt_draft-c/n.scs"), b"subckt x a\n* two\nends x\n");
    seal::seal(&g, &lib.join("ckt/x/s.v2"), &opts).unwrap();
    let v2 = dir_named(&lib.join("ckt/x/s.v2"), "ckt_");
    write(&lib.join(format!("ckt/x/s.v1/{v1}.notes/20261123-hello.md")), b"hello\n");
    write(&lib.join(format!("ckt/x/s.v1/{v1}.stamps/20261124-btc.ots")), b"not checked");
    write(&lib.join(format!("ckt/x/s.v1/{v1}.stamps/chain/1.OTS")), b"a proof in a directory");
    write(&lib.join(format!("ckt/x/s.v1/{v1}.stamps/README")), b"how these were made\n");
    let listed = format!(
        "{{\"toa\": \"source/2\"}}\n{{\"object\": \"{v2}\", \"label\": \"x/s.v2 from the list\", \"latest\": true, \"sources\": [{{\"local\": \"ckt/x/s.v2/{v2}\"}}]}}\n"
    );
    write(&lib.join("library.source.jsonl"), listed.as_bytes());
    write(
        &lib.join(format!("ckt/x/s.v1/{v1}.source.jsonl")),
        format!("{{\"toa\": \"source/2\"}}\n{{\"object\": \"{v1}\", \"label\": \"x/s.v1 beside\"}}\n").as_bytes(),
    );
    // A previously verified name is not evidence the local bytes are unchanged.
    let net = lib.join(format!("ckt/x/s.v1/{v1}/n.scs"));
    let kept = std::fs::read(&net).unwrap();
    write(&net, b"changed\n");
    let r = index::build(&g, &options(&ws, &out, T2), None).unwrap();
    assert_eq!((r.objects, r.valid), (5, 4));
    assert_eq!((r.libraries[0].new, r.libraries[0].gone), (1, 0));
    let bad = object(&out, &v1);
    assert_eq!(bad["valid"], false);
    assert_eq!(bad["first_seen"], at(T1));
    assert_eq!(bad["locations"][0]["first_seen"], at(T1));
    let full = Options { full: true, ..options(&ws, &out, T2) };
    let r = index::build(&g, &full, None).unwrap();
    assert_eq!(r.valid, 4, "--full and incremental checks agree");
    assert_eq!(object(&out, &v1)["first_seen"], at(T1), "--full keeps the first time seen");
    write(&net, &kept);
    let r = index::build(&g, &options(&ws, &out, T2), None).unwrap();
    assert_eq!(r.valid, 5);
    let o1 = object(&out, &v1);
    let o2 = object(&out, &v2);
    let oip = object(&out, &ip);
    assert_eq!(o1["first_seen"], at(T1), "kept from the first run");
    assert_eq!(o1["locations"][0]["first_seen"], at(T1));
    assert_eq!(o2["first_seen"], at(T2));

    // the manifest and the type file as JSON (3.5); the titles
    assert_eq!(o2["manifest"]["base"], v1.as_str());
    assert_eq!(o2["type_file"]["ifc"], ip.as_str());
    assert_eq!(oip["title"], "X");
    assert_eq!(object(&out, &titled)["title"], "Written title");
    assert_eq!(object(&out, &untitled)["title"], "Kickback notes");
    // lineage: verified, and the reverse lookups use it
    assert_eq!(o2["history"]["state"], "verified");
    assert_eq!(o2["history"]["verified"], json!([v1]));
    assert_eq!(o2["history"]["generation"], 2);
    assert_eq!(o1["base_by"], json!([v2]));
    // a newer version: v2 is marked latest and holds v1 in its history (7.5)
    assert_eq!(o2["locations"][0]["latest"], true);
    assert_eq!(o1["newer"][0]["name"], v2.as_str());
    assert_eq!(o1["newer"][0]["marked_by"], json!(["mine"]));
    // who depends on it, and who refers to it (8.2)
    let names = |v: &Value| -> Vec<String> {
        v.as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap().to_string()).collect()
    };
    assert_eq!(names(&oip["depended_by"]).len(), 2, "the two circuit netlists");
    assert_eq!(names(&oip["referenced_by"]), std::slice::from_ref(&untitled));
    // notes and timestamp proofs, without commits
    let loc = &o1["locations"][0];
    assert_eq!(loc["notes"], json!([{"file": "20261123-hello.md", "size": 6, "text": "hello\n"}]));
    assert_eq!(
        loc["stamps"],
        json!([
            {"file": "20261124-btc.ots", "kind": "opentimestamps", "size": 11},
            {"file": "README", "kind": "other", "size": 20},
            {"file": "chain/1.OTS", "kind": "opentimestamps", "size": 22},
        ])
    );
    for k in ["first_commit", "first_date", "first_signature"] {
        assert!(loc.get(k).is_none(), "{k}");
    }
    assert!(o1.get("first").is_none());
    assert_eq!(o2["locations"][0]["label"], "x/s.v2 from the list");
    assert_eq!(loc["label"], "x/s.v1 beside", "else the line beside the object");
    assert_eq!(o1["files"][2]["path"], "toa.yaml", "sorted: ckt.yaml and n.scs first");
    assert_eq!(o1["files"][2]["sha256"].as_str().unwrap().len(), 64);

    // remove v1 and leave a removal record; the lineage of v2 still checks through it (4.2, 8.3)
    // with its license, as the object has one (4.2): a record without it is not confirmed
    let rec = json!({"toa": "removed/2", "object": v1, "path": format!("ckt/x/s.v1/{v1}"), "license": "MIT"});
    std::fs::remove_dir_all(lib.join("ckt/x/s.v1").join(&v1)).unwrap();
    for s in [".notes", ".stamps"] {
        std::fs::remove_dir_all(lib.join(format!("ckt/x/s.v1/{v1}{s}"))).unwrap();
    }
    std::fs::remove_file(lib.join(format!("ckt/x/s.v1/{v1}.source.jsonl"))).unwrap();
    write(&lib.join(format!("ckt/x/s.v1/{v1}.removed.json")), format!("{rec}\n").as_bytes());
    let r = index::build(&g, &options(&ws, &out, T3), None).unwrap();
    assert_eq!(r.objects, 4);
    assert_eq!((r.libraries[0].new, r.libraries[0].gone), (0, 1));
    let o1 = object(&out, &v1);
    assert_eq!(o1["present"], false);
    assert_eq!(o1["first_seen"], at(T1), "a name once seen keeps its time");
    assert_eq!(o1["removals"][0]["valid"], true, "{o1}");
    assert_eq!(o1["removals"][0]["confirmed"], true, "said whether it was confirmed (8.3): {o1}");
    assert_eq!(o1["removals"][0]["first_seen"], at(T3));
    assert_eq!(object(&out, &v2)["history"]["state"], "verified", "the index saw v1: the record is confirmed");
    // a first index sees only the record: nothing confirms it, so the lineage through it is
    // declared (4.2, 8.3)
    let fresh = out.with_file_name(format!("{}-fresh", out.file_name().unwrap().to_string_lossy()));
    let _ = std::fs::remove_dir_all(&fresh);
    index::build(&g, &options(&ws, &fresh, T3), None).unwrap();
    let h = object(&fresh, &v2)["history"].clone();
    assert_eq!((h["state"].as_str(), h["verified"].as_array().map(Vec::len)), (Some("gap"), Some(0)), "{h}");
    let libjson = read_json(&out.join("libraries/mine.json"));
    assert_eq!(libjson["removed"], json!([v1]));
    assert_eq!(libjson["gone"], json!([{"name": v1, "removal": format!("ckt/x/s.v1/{v1}.removed.json")}]));
    // nothing of this machine in what is published (8.3): no absolute path of the library
    let abs = std::path::absolute(&lib).unwrap().to_string_lossy().replace('\\', "/");
    for e in walk(&out) {
        let t = std::fs::read_to_string(&e).unwrap_or_default().replace("\\\\", "/").replace('\\', "/");
        let shown = e.display().to_string();
        assert!(e.ends_with("state.json") || !t.contains(&abs), "{shown} holds {abs}");
    }
    // state.json that cannot be read: said, and the times start again
    write(&out.join("state.json"), b"{not json");
    let r = index::build(&g, &options(&ws, &out, T3), None).unwrap();
    assert!(r.dates_lost.as_deref().is_some_and(|w| w.contains("state.json")), "{:?}", r.dates_lost);
}

/// The files under a directory.
fn walk(d: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(d).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}

/// A library that cannot be read keeps what was read last time, marked; the rest is written.
/// The index goes into a directory that holds other files too, and leaves them.
#[test]
fn a_library_not_read_this_time() {
    let home = temp("index3-home");
    let a = temp("index3-a");
    let b = temp("index3-b");
    let g = support::system_git(&home);
    for (d, m) in [(&a, "a"), (&b, "b")] {
        library(&home, d);
        support::ifc_draft(&d.join(format!("ifc/{m}/ifc_draft-x")), m);
        seal::seal(&g, &d.join(format!("ifc/{m}")), &SealOptions::default()).unwrap();
    }
    let ws = temp("index3-ws");
    let line = |g: &str, d: &Path| {
        format!(
            "{{\"include\": \"library.source.jsonl\", \"group\": \"{g}\", \"sources\": [{{\"local\": \"{}\"}}, {{\"git\": \"https://example.org/{g}.git\"}}]}}\n",
            d.to_string_lossy().replace('\\', "/")
        )
    };
    write(
        &ws.join("workspace.source.jsonl"),
        format!("{{\"toa\": \"source/2\"}}\n{}{}", line("a", &a), line("b", &b)).as_bytes(),
    );
    write(&ws.join("notes.txt"), b"mine\n");
    let r = index::build(&g, &options(&ws, &ws, T1), None).unwrap();
    assert_eq!(r.objects, 2);
    assert!(r.unreadable().is_empty());
    // b's checkout is gone; offline, its address cannot be fetched either
    let away = temp("index3-away");
    std::fs::rename(&b, away.join("library")).unwrap();
    let r = index::build(&g, &options(&ws, &ws, T2), None).unwrap();
    let un: Vec<&str> = r.unreadable().iter().map(|l| l.key.as_str()).collect();
    assert_eq!(un, ["b"]);
    assert_eq!(r.objects, 2, "what was read of b last time is kept");
    let bj = read_json(&ws.join("libraries/b.json"));
    assert_eq!(bj["readable"], false);
    assert_eq!(bj["problems"][0]["code"], "E_INDEX_LIBRARY");
    assert_eq!(bj["objects"].as_array().unwrap().len(), 1);
    assert_eq!(std::fs::read(ws.join("notes.txt")).unwrap(), b"mine\n");
    // a directory that holds what an index holds, without index.json, is not written into
    let other = temp("index3-other");
    write(&other.join("objects/x"), b"not an index\n");
    assert!(index::build(&g, &options(&ws, &other, T2), None).unwrap_err().contains("no index.json"));
}

/// The same address and branch written twice is one library with both groups; two branches of
/// one repository are two libraries, the second key with the branch added.
#[test]
fn one_library_by_address_and_branch() {
    let home = temp("index2-home");
    let g = support::system_git(&home);
    let pll = temp("index2-pll");
    let risca = temp("index2-risca");
    for (d, m) in [(&pll, "p"), (&risca, "r")] {
        library(&home, d);
        write(
            &d.join(format!("doc/{m}/doc_draft-b/toa.yaml")),
            format!("toa: 1\ntype: doc\ntitle: About {m}\nlicense: MIT\n").as_bytes(),
        );
        write(&d.join(format!("doc/{m}/doc_draft-b/README.md")), b"# x\n");
        seal::seal(&g, &d.join(format!("doc/{m}")), &SealOptions::default()).unwrap();
    }
    let only_r = dir_named(&risca.join("doc/r"), "doc_");
    let ws = temp("index2-ws");
    let line = |group: Option<&str>, branch: &str, dir: &Path, address: &str| {
        let g = group.map(|g| format!("\"group\": \"{g}\", ")).unwrap_or_default();
        let here = dir.to_string_lossy().replace('\\', "/");
        format!("{{\"include\": \"library.source.jsonl\", {g}\"branch\": \"{branch}\", \"sources\": [{{\"local\": \"{here}\"}}, {{\"git\": \"{address}\"}}]}}\n")
    };
    let run = |list: String, out: &str| {
        write(&ws.join("workspace.source.jsonl"), format!("{{\"toa\": \"source/2\"}}\n{list}").as_bytes());
        let r = index::build(&g, &options(&ws, &ws.join(out), T1), None).unwrap();
        (r, read_json(&ws.join(out).join("index.json")))
    };
    let a = "https://example.org/two.git";
    let list = line(Some("pll"), "pll", &pll, a)
        + &line(Some("risca"), "risca", &risca, a)
        + &line(Some("again"), "pll", &pll, "https://EXAMPLE.org/two.git/");
    for _ in 0..2 {
        let (r, root) = run(list.clone(), "index");
        assert_eq!((r.libraries.len(), r.objects, r.valid), (2, 2, 2), "{root}");
        let libs: Vec<(&str, &str)> = root["libraries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| (l["key"].as_str().unwrap(), l["branch"].as_str().unwrap()))
            .collect();
        assert_eq!(libs, [("pll", "pll"), ("risca", "risca")]);
        let p = read_json(&ws.join("index/libraries/pll.json"));
        assert_eq!(p["groups"], json!(["pll", "again"]));
    }
    let o = object(&ws.join("index"), &only_r);
    assert_eq!(o["locations"][0]["library"], "risca", "{o}");
    let (r, root) = run(line(None, "pll", &pll, a) + &line(None, "risca", &risca, a), "index-keys");
    assert_eq!(r.libraries.len(), 2);
    let keys: Vec<&str> = root["libraries"].as_array().unwrap().iter().map(|l| l["key"].as_str().unwrap()).collect();
    assert_eq!(keys, ["example-org-two-git", "example-org-two-git-risca"]);
}

/// Two copies of a name, the first broken: the index reads the copy that verifies (8.3).
#[test]
fn the_copy_that_verifies() {
    let home = temp("index4-home");
    let lib = temp("index4-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    write(&lib.join("ifc/x/ifc_draft-a/toa.yaml"), b"toa: 1\ntype: ifc\ntitle: X\nlicense: MIT\n");
    write(&lib.join("ifc/x/ifc_draft-a/ifc.yaml"), b"module: x\npins:\n- {name: a}\n");
    seal::seal(&g, &lib.join("ifc/x"), &SealOptions::default()).unwrap();
    let ip = dir_named(&lib.join("ifc/x"), "ifc_");
    // a copy sorted before it, changed
    write(&lib.join(format!("a/{ip}/toa.yaml")), b"toa: 1\ntype: ifc\ntitle: Broken\nlicense: MIT\n");
    write(&lib.join(format!("a/{ip}/ifc.yaml")), b"module: y\npins:\n- {name: b}\n");
    let ws = temp("index4-ws");
    let list = format!(
        "{{\"toa\": \"source/2\"}}\n{{\"include\": \"library.source.jsonl\", \"group\": \"mine\", \"sources\": [{{\"local\": \"{}\"}}]}}\n",
        lib.to_string_lossy().replace('\\', "/")
    );
    write(&ws.join("workspace.source.jsonl"), list.as_bytes());
    let out = ws.join("index");
    index::build(&g, &options(&ws, &out, T1), None).unwrap();
    let o = object(&out, &ip);
    assert_eq!(o["valid"], true, "{o}");
    assert_eq!(o["title"], "X", "{o}");
    assert_eq!(o["type_file"]["module"], "x", "{o}");
}

/// A copy broken, indexed, mended (review 8, M33; Fable R8-5, Codex R8-7, Gemini R8-27): the
/// next run reads it again, so an index built step by step is the one `--full` builds; a removal
/// record says whether it was confirmed, its license compared too.
#[test]
fn a_copy_broken_and_mended() {
    let home = temp("mended-home");
    let lib = temp("mended-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    write(&lib.join("doc/d/doc_draft-d/toa.yaml"), b"toa: 1\ntype: doc\ntitle: D\nlicense: MIT\n");
    write(&lib.join("doc/d/doc_draft-d/README.md"), b"d\n");
    seal::seal(&g, &lib.join("doc/d"), &SealOptions::default()).unwrap();
    let d = dir_named(&lib.join("doc/d"), "doc_");
    let ws = temp("mended-ws");
    let list = format!(
        "{{\"toa\": \"source/2\"}}\n{{\"include\": \"library.source.jsonl\", \"group\": \"mine\", \"sources\": [{{\"local\": \"{}\"}}]}}\n",
        lib.to_string_lossy().replace('\\', "/")
    );
    write(&ws.join("workspace.source.jsonl"), list.as_bytes());
    let out = ws.join("index");
    // broken when the index first reads it; mended before the next run (an object read whole
    // and valid is not read again: its name fixes its files, 3.8)
    let readme = lib.join("doc/d").join(&d).join("README.md");
    write(&readme, b"broken\n");
    let r = index::build(&g, &options(&ws, &out, T1), None).unwrap();
    assert_eq!(r.valid, 0, "the broken copy");
    write(&readme, b"d\n");
    let r = index::build(&g, &options(&ws, &out, T2), None).unwrap();
    assert_eq!(r.valid, 1, "mended");
    let step = object(&out, &d);
    assert!(step["sha256"].is_string() && step["manifest"].is_object(), "read again: {step}");
    let full_out = ws.join("index-full");
    index::build(&g, &Options { full: true, ..options(&ws, &full_out, T2) }, None).unwrap();
    let full = object(&full_out, &d);
    for k in ["sha256", "manifest", "title", "files"] {
        assert_eq!(step[k], full[k], "{k}: step by step as --full");
    }
}

/// A run killed while it put its output in place (review 8, S15; Fable R8-18): the old entries it
/// had set aside are put back by the next run, so the times first seen are kept.
#[test]
fn an_index_put_in_place_half() {
    let home = temp("half-home");
    let lib = temp("half-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    write(&lib.join("doc/d/doc_draft-d/toa.yaml"), b"toa: 1\ntype: doc\ntitle: D\nlicense: MIT\n");
    write(&lib.join("doc/d/doc_draft-d/README.md"), b"d\n");
    seal::seal(&g, &lib.join("doc/d"), &SealOptions::default()).unwrap();
    let d = dir_named(&lib.join("doc/d"), "doc_");
    let ws = temp("half-ws");
    let list = format!(
        "{{\"toa\": \"source/2\"}}\n{{\"include\": \"library.source.jsonl\", \"group\": \"mine\", \"sources\": [{{\"local\": \"{}\"}}]}}\n",
        lib.to_string_lossy().replace('\\', "/")
    );
    write(&ws.join("workspace.source.jsonl"), list.as_bytes());
    let out = ws.join("index");
    index::build(&g, &options(&ws, &out, T1), None).unwrap();
    let first = object(&out, &d)["first_seen"].clone();
    assert_eq!(first, at(T1));
    // killed after setting the old entries aside, before the new ones were in place
    let aside = out.join(".toa-tmp-1-dead-0/.old");
    std::fs::create_dir_all(&aside).unwrap();
    for e in ["index.json", "libraries", "objects", "problems.jsonl", "state.json"] {
        if std::fs::symlink_metadata(out.join(e)).is_ok() {
            std::fs::rename(out.join(e), aside.join(e)).unwrap();
        }
    }
    index::build(&g, &options(&ws, &out, T2), None).unwrap();
    assert_eq!(object(&out, &d)["first_seen"], first, "the time first seen is kept");
    // a run that succeeds leaves no temporary directory, the old index set aside in it neither
    // (the Gazettoa line)
    let left: Vec<String> = std::fs::read_dir(&out)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with(".toa-tmp"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
    // a state kept otherwise, by an older tool: the libraries are read again, the times first
    // seen are not reset (Fable r7-33)
    let state = out.join("state.json");
    let mut v = read_json(&state);
    v["kept"] = 0.into();
    write(&state, (v.to_string() + "\n").as_bytes());
    index::build(&g, &options(&ws, &out, T2 + 3600), None).unwrap();
    assert_eq!(object(&out, &d)["first_seen"], first, "kept, though the state was another's");
}
