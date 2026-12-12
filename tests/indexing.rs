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
    assert_eq!(o1["newer"][0]["dependencies_changed"], false);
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
    assert_eq!(o1["newer"][0]["name"], v2);
    assert_eq!(o1["newer"][0].get("dependencies_changed"), Some(&Value::Null));
    // a first index sees only the record: nothing confirms it, so the lineage through it is
    // declared (4.2, 8.3)
    let fresh = out.with_file_name(format!("{}-fresh", out.file_name().unwrap().to_string_lossy()));
    let _ = std::fs::remove_dir_all(&fresh);
    index::build(&g, &options(&ws, &fresh, T3), None).unwrap();
    assert_eq!(object(&fresh, &v1)["newer"], json!([]));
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

#[test]
fn upgrading_an_index_with_an_unreadable_copy() {
    let home = temp("upgrade-home");
    let ws = temp("upgrade-ws");
    let g = support::system_git(&home);
    let lib = ws.join("a");
    std::fs::create_dir(&lib).unwrap();
    library(&home, &lib);
    support::ifc_draft(&lib.join("ifc_draft-x"), "x");
    seal::seal(&g, &lib, &SealOptions::default()).unwrap();
    let interface = dir_named(&lib, "ifc_");
    support::ckt_draft(&lib.join("ckt_draft-y"), &interface, None);
    seal::seal(&g, &lib, &SealOptions::default()).unwrap();
    let name = dir_named(&lib, "ckt_");
    let other = ws.join("b");
    std::fs::create_dir(&other).unwrap();
    library(&home, &other);
    for object in [&interface, &name] {
        copy_tree(&lib.join(object), &other.join(object));
    }
    let line = |key: &str| {
        json!({"include":"library.source.jsonl","group":key,
        "sources":[{"local":key},{"git":format!("https://example.org/{key}.git")}]})
        .to_string()
    };
    for keys in [vec!["a", "b"], vec!["b", "a"], vec!["a"]] {
        let list = keys.iter().map(|k| line(k)).collect::<Vec<_>>().join("\n");
        write(&ws.join("workspace.source.jsonl"), format!("{{\"toa\":\"source/2\"}}\n{list}\n").as_bytes());
        for full in [false, true] {
            let out = ws.join(format!("index-{}-{full}", keys.join("")));
            index::build(&g, &options(&ws, &out, T1), None).unwrap();
            let expected = object(&out, &name);
            let state = out.join("state.json");
            let mut old = read_json(&state);
            old["kept"] = 12.into();
            write(&state, old.to_string().as_bytes());
            std::fs::rename(&lib, ws.join("away")).unwrap();
            let r = index::build(&g, &Options { full, ..options(&ws, &out, T2) }, None).unwrap();
            assert_eq!(r.unreadable().len(), 1);
            let now = object(&out, &name);
            assert_eq!(now["first_seen"], at(T1));
            if keys.len() == 2 {
                assert_eq!(now["valid"], true);
                assert_eq!(now["references"][0]["name"], interface);
                for field in ["title", "manifest", "type_file", "files", "references"] {
                    assert_eq!(now[field], expected[field], "{keys:?}, full={full}, {field}");
                }
            } else {
                assert_eq!(now["present"], true);
                assert_eq!(now["valid"], false);
                assert_eq!(now["problems"][0]["code"], "E_INDEX_ANALYSIS");
            }
            std::fs::rename(ws.join("away"), &lib).unwrap();
            if keys.len() == 1 {
                index::build(&g, &options(&ws, &out, T3), None).unwrap();
                let restored = object(&out, &name);
                assert_eq!(restored["valid"], true);
                assert_eq!(restored["references"], expected["references"]);
                assert_eq!(restored["first_seen"], at(T1));
            }
        }
    }
}

#[test]
fn moving_a_directory_keeps_same_file_order() {
    let ws = temp("same-order");
    let home = temp("same-home");
    let lib = temp("same-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    let out = ws.join("index");
    let build = |now| {
        let opts = Options { dirs: vec![lib.to_path_buf()], lists: vec![], full: true, ..options(&ws, &out, now) };
        index::build(&g, &opts, None).unwrap();
    };
    let add = |author: &str| {
        let dir = lib.join(author);
        write(
            &dir.join("doc_draft-x/toa.yaml"),
            format!("toa: 1\ntype: doc\ntitle: Notes\nauthor: {author}\nlicense: MIT\n").as_bytes(),
        );
        write(&dir.join("doc_draft-x/README.md"), &[b'x'; 438]);
        seal::seal(&g, &dir, &SealOptions::default()).unwrap();
        dir_named(&dir, "doc_")
    };
    let ada = add("Ada");
    build(T1);
    let ben = add("Ben");
    build(T2);
    assert_eq!(object(&out, &ben)["same_files"]["earlier"][0]["object"], ada);
    std::fs::rename(lib.join("Ada"), lib.join("moved")).unwrap();
    build(T3);
    let moved = object(&out, &ada);
    assert_eq!(moved["first_seen"], at(T1));
    assert_eq!(moved["locations"][0]["first_seen"], at(T3));
    assert_eq!(object(&out, &ben)["same_files"]["earlier"][0]["object"], ada);
    assert_eq!(moved["same_files"]["earlier"], json!([]));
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
    let alpha = temp("index2-alpha");
    let beta = temp("index2-beta");
    for (d, m) in [(&alpha, "p"), (&beta, "r")] {
        library(&home, d);
        write(
            &d.join(format!("doc/{m}/doc_draft-b/toa.yaml")),
            format!("toa: 1\ntype: doc\ntitle: About {m}\nlicense: MIT\n").as_bytes(),
        );
        write(&d.join(format!("doc/{m}/doc_draft-b/README.md")), b"# x\n");
        seal::seal(&g, &d.join(format!("doc/{m}")), &SealOptions::default()).unwrap();
    }
    let only_r = dir_named(&beta.join("doc/r"), "doc_");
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
    let remote = format!(
        "{}\n",
        json!({"include":"library.source.jsonl", "group":"remote", "branch":"alpha",
                                         "sources":[{"git":a}]})
    );
    let local = line(Some("here"), "alpha", &alpha, "https://EXAMPLE.org/two.git/");
    for (first, second, key) in [(&remote, &local, "remote"), (&local, &remote, "here")] {
        let (r, _) = run(format!("{first}{second}"), key);
        assert_eq!((r.libraries.len(), r.valid), (1, 1));
        assert!(r.unreadable().is_empty());
        let merged = read_json(&ws.join(key).join(format!("libraries/{key}.json")));
        assert_eq!(merged["groups"].as_array().unwrap().len(), 2);
    }
    let list = line(Some("alpha"), "alpha", &alpha, a)
        + &line(Some("beta"), "beta", &beta, a)
        + &line(Some("again"), "alpha", &alpha, "https://EXAMPLE.org/two.git/");
    for _ in 0..2 {
        let (r, root) = run(list.clone(), "index");
        assert_eq!((r.libraries.len(), r.objects, r.valid), (2, 2, 2), "{root}");
        let libs: Vec<(&str, &str)> = root["libraries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| (l["key"].as_str().unwrap(), l["branch"].as_str().unwrap()))
            .collect();
        assert_eq!(libs, [("alpha", "alpha"), ("beta", "beta")]);
        let p = read_json(&ws.join("index/libraries/alpha.json"));
        assert_eq!(p["groups"], json!(["alpha", "again"]));
    }
    let o = object(&ws.join("index"), &only_r);
    assert_eq!(o["locations"][0]["library"], "beta", "{o}");
    let (r, root) = run(line(None, "alpha", &alpha, a) + &line(None, "beta", &beta, a), "index-keys");
    assert_eq!(r.libraries.len(), 2);
    let keys: Vec<&str> = root["libraries"].as_array().unwrap().iter().map(|l| l["key"].as_str().unwrap()).collect();
    assert_eq!(keys, ["example-org-two-git", "example-org-two-git-beta"]);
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

/// A run killed while it put its new index in place, after the first of its entries (code review
/// E2, codex-2): the next run finishes putting that index in place, whole, never its entries with
/// the old `state.json`; so an object the killed run saw first keeps the time it saw it, and one
/// seen before keeps its own. Killed before any entry was placed, the same.
#[test]
fn an_index_put_in_place_after_its_first_entries() {
    let home = temp("placed-home");
    let lib = temp("placed-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    let draft = |group: &str| {
        write(
            &lib.join(format!("doc/{group}/doc_draft-{group}/toa.yaml")),
            b"toa: 1\ntype: doc\ntitle: D\nlicense: MIT\n",
        );
        write(&lib.join(format!("doc/{group}/doc_draft-{group}/README.md")), group.as_bytes());
        seal::seal(&g, &lib.join(format!("doc/{group}")), &SealOptions::default()).unwrap();
        dir_named(&lib.join(format!("doc/{group}")), "doc_")
    };
    let first = draft("a");
    let ws = temp("placed-ws");
    let list = format!(
        "{{\"toa\": \"source/2\"}}\n{{\"include\": \"library.source.jsonl\", \"sources\": [{{\"local\": \"{}\"}}]}}\n",
        lib.to_string_lossy().replace('\\', "/")
    );
    write(&ws.join("workspace.source.jsonl"), list.as_bytes());
    let old = ws.join("index-old");
    index::build(&g, &options(&ws, &old, T1), None).unwrap();
    // the index of the run that is killed: one more object, seen first at T2
    let second = draft("b");
    let new = ws.join("index-new");
    copy_tree(&old, &new);
    index::build(&g, &options(&ws, &new, T2), None).unwrap();
    assert_eq!(object(&new, &second)["first_seen"], at(T2));
    let entries = ["index.json", "libraries", "objects", "problems.jsonl", "state.json"];
    for placed in [0, 2, 4] {
        let out = ws.join(format!("index-{placed}"));
        copy_tree(&old, &out);
        let from = ws.join(format!("index-new-{placed}"));
        copy_tree(&new, &from);
        // as the killed run left it: every old entry set aside, the first new ones in place, the
        // others still in its temporary directory, which says its new index is whole there
        let tmp = out.join(".toa-tmp-1-dead-0");
        std::fs::create_dir_all(tmp.join(".old")).unwrap();
        for (i, e) in entries.iter().enumerate() {
            std::fs::rename(out.join(e), tmp.join(".old").join(e)).unwrap();
            std::fs::rename(from.join(e), if i < placed { out.join(e) } else { tmp.join(e) }).unwrap();
        }
        write(&tmp.join(".ready"), b"");
        index::build(&g, &options(&ws, &out, T3), None).unwrap();
        assert_eq!(object(&out, &second)["first_seen"], at(T2), "{placed} placed: the new index finished");
        assert_eq!(object(&out, &first)["first_seen"], at(T1), "{placed} placed");
        let left: Vec<String> = std::fs::read_dir(&out)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.starts_with(".toa-tmp"))
            .collect();
        assert!(left.is_empty(), "{placed} placed: {left:?}");
    }
}

/// Two copies of one name in one library, each with its own cross-check hash, read from its files
/// every run (code review E3, codex-3): a hash the last run kept is never taken for the files of a
/// place, which may have changed in place with their SHA-1 kept. Two different hashes cannot be
/// made without a collision of SHA-1, so the hash of one copy is changed in the state the next run
/// reads, as a run that read another file there would have kept it: the next run reads it again,
/// and finds one hash. (The alarm of two hashes of one name, in one library as in two, is
/// `index::tests::two_hashes_of_one_name_by_place`.)
#[test]
fn two_copies_in_one_library_hashed_each() {
    let home = temp("copies-home");
    let lib = temp("copies-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    write(&lib.join("doc/d/doc_draft-d/toa.yaml"), b"toa: 1\ntype: doc\ntitle: D\nlicense: MIT\n");
    write(&lib.join("doc/d/doc_draft-d/README.md"), b"d\n");
    seal::seal(&g, &lib.join("doc/d"), &SealOptions::default()).unwrap();
    let d = dir_named(&lib.join("doc/d"), "doc_");
    copy_tree(&lib.join(format!("doc/d/{d}")), &lib.join(format!("again/{d}")));
    let ws = temp("copies-ws");
    let list = format!(
        "{{\"toa\": \"source/2\"}}\n{{\"include\": \"library.source.jsonl\", \"sources\": [{{\"local\": \"{}\"}}]}}\n",
        lib.to_string_lossy().replace('\\', "/")
    );
    write(&ws.join("workspace.source.jsonl"), list.as_bytes());
    let out = ws.join("index");
    let alarms = |out: &Path| read_json(&out.join("index.json"))["alarms"].clone();
    index::build(&g, &options(&ws, &out, T1), None).unwrap();
    assert_eq!(alarms(&out), json!([]));
    let sha = object(&out, &d)["sha256"].clone();
    assert!(sha.is_string(), "{sha}");
    // the copy under again/ hashed otherwise
    let state = out.join("state.json");
    let mut v = read_json(&state);
    let mut changed = 0;
    for l in v["libraries"].as_object_mut().unwrap().values_mut() {
        for loc in l["locations"].as_array_mut().unwrap() {
            if loc["path"].as_str().unwrap().starts_with("again/") {
                loc["sha256"] = "0".repeat(64).into();
                changed += 1;
            }
        }
    }
    assert_eq!(changed, 1, "{v}");
    write(&state, (v.to_string() + "\n").as_bytes());
    index::build(&g, &options(&ws, &out, T2), None).unwrap();
    assert_eq!(alarms(&out), json!([]), "the hash kept is not taken: the files are read again");
    let v = read_json(&state);
    let hashes: Vec<&Value> = v["libraries"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|l| l["locations"].as_array().unwrap())
        .map(|l| &l["sha256"])
        .collect();
    assert_eq!(hashes, vec![&sha, &sha], "each copy, read again");
    assert_eq!(object(&out, &d)["valid"], true);
}

/// A `state.json` whose names are not object names (code review E9, codex-7): a library not read
/// this time is kept from it, and a name that is no object name is left out of it and said, never
/// a panic where the index is written.
#[test]
fn a_state_with_names_that_are_not_names() {
    let home = temp("badstate-home");
    let lib = temp("badstate-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    support::ifc_draft(&lib.join("ifc/a/ifc_draft-x"), "a");
    seal::seal(&g, &lib.join("ifc/a"), &SealOptions::default()).unwrap();
    let ws = temp("badstate-ws");
    let list = format!(
        "{{\"toa\": \"source/2\"}}\n{{\"include\": \"library.source.jsonl\", \"sources\": [{{\"local\": \"{}\"}}]}}\n",
        lib.to_string_lossy().replace('\\', "/")
    );
    write(&ws.join("workspace.source.jsonl"), list.as_bytes());
    let out = ws.join("index");
    let r = index::build(&g, &options(&ws, &out, T1), None).unwrap();
    assert_eq!(r.objects, 1);
    let state = out.join("state.json");
    let mut v = read_json(&state);
    for l in v["libraries"].as_object_mut().unwrap().values_mut() {
        let mut bad = l["locations"][0].clone();
        bad["name"] = "ifc_".into();
        l["locations"].as_array_mut().unwrap().push(bad);
    }
    v["seen"]["x"] = "2026-11-18T11:06:40Z".into();
    write(&state, (v.to_string() + "\n").as_bytes());
    // the library is not there this time: what was read of it last time is kept
    let away = temp("badstate-away");
    std::fs::rename(&lib, away.join("library")).unwrap();
    let r = index::build(&g, &options(&ws, &out, T2), None).unwrap();
    assert_eq!(r.objects, 1, "the good name kept, the bad one left out");
    assert!(
        r.dates_lost.as_deref().is_some_and(|w| w.contains("ifc_") && w.contains("state.json")),
        "{:?}",
        r.dates_lost
    );
}

/// The git of [`a_listing_that_fails_once_is_not_read`]: fetching from the library's address goes
/// to a repository on this machine, and the first listing of a tree fails.
struct FirstListingFails {
    inner: Box<dyn toa_repo::git::Git>,
    to: String,
    fail: std::cell::Cell<bool>,
}

impl toa_repo::git::Git for FirstListingFails {
    fn toplevel(&self, dir: &Path) -> toa_repo::git::Result<Option<std::path::PathBuf>> {
        self.inner.toplevel(dir)
    }
    fn git_dir(&self, dir: &Path) -> toa_repo::git::Result<std::path::PathBuf> {
        self.inner.git_dir(dir)
    }
    fn object_format(&self, repo: &Path) -> toa_repo::git::Result<String> {
        self.inner.object_format(repo)
    }
    fn resolve_commit(&self, repo: &Path, rev: &str) -> toa_repo::git::Result<Option<String>> {
        self.inner.resolve_commit(repo, rev)
    }
    fn object_at(&self, repo: &Path, commit: &str, path: &str) -> toa_repo::git::Result<Option<String>> {
        self.inner.object_at(repo, commit, path)
    }
    fn is_ancestor(&self, repo: &Path, ancestor: &str, descendant: &str) -> toa_repo::git::Result<bool> {
        self.inner.is_ancestor(repo, ancestor, descendant)
    }
    fn list_tree(
        &self,
        repo: &Path,
        tree_ish: &str,
        max: usize,
    ) -> toa_repo::git::Result<Vec<toa_repo::git::ListEntry>> {
        if self.fail.replace(false) {
            return Err(toa_repo::git::GitError::Unreadable("the listing, this once".into()));
        }
        self.inner.list_tree(repo, tree_ish, max)
    }
    fn object_size(&self, repo: &Path, id: &str) -> toa_repo::git::Result<Option<u64>> {
        self.inner.object_size(repo, id)
    }
    fn read_blob(&self, repo: &Path, id: &str, max: u64) -> toa_repo::git::Result<Vec<u8>> {
        self.inner.read_blob(repo, id, max)
    }
    fn close_repository(&self, repo: &Path) {
        self.inner.close_repository(repo);
    }
    fn tree_of_dir(&self, root: &Path, rel: &str) -> toa_repo::git::Result<toa_repo::git::DirTree> {
        self.inner.tree_of_dir(root, rel)
    }
    fn init_bare(&self, dir: &Path) -> toa_repo::git::Result<()> {
        self.inner.init_bare(dir)
    }
    fn fetch(
        &self,
        repo: &Path,
        address: &str,
        wants: &[&str],
        depth: toa_repo::git::Depth,
    ) -> toa_repo::git::Result<()> {
        assert_eq!(address, "https://example.org/lib.git");
        self.inner.fetch(repo, &self.to, wants, depth)
    }
}

/// A library given by address whose listing fails the first time it is read (codex-s1): it is
/// not read this time, as when every listing fails, and never counted better than a run where
/// the listing is read: an object whose files do not hash to its name is never valid.
#[test]
fn a_listing_that_fails_once_is_not_read() {
    let home = temp("index9-home");
    let lib = temp("index9-lib");
    library(&home, &lib);
    let g = support::system_git(&home);
    for m in ["p", "q"] {
        support::ifc_draft(&lib.join(format!("ifc/{m}/ifc_draft-a")), m);
        seal::seal(&g, &lib.join(format!("ifc/{m}")), &SealOptions::default()).unwrap();
    }
    let good = dir_named(&lib.join("ifc/p"), "ifc_");
    let bad = dir_named(&lib.join("ifc/q"), "ifc_");
    // its files changed after it was sealed: its name is not their hash
    write(&lib.join(format!("ifc/q/{bad}/ifc.yaml")), b"module: q\npins:\n- {name: b}\n");
    support::commit_all(&home, &lib, "lib");
    let ws = temp("index9-ws");
    write(
        &ws.join("workspace.source.jsonl"),
        b"{\"toa\": \"source/2\"}\n{\"include\": \"library.source.jsonl\", \"group\": \"lib\", \"sources\": [{\"git\": \"https://example.org/lib.git\"}]}\n",
    );
    let run = |fail: bool, out: &str| {
        let git = FirstListingFails {
            inner: support::reader(&home),
            to: lib.to_string_lossy().replace('\\', "/"),
            fail: std::cell::Cell::new(fail),
        };
        let mut o = options(&ws, &ws.join(out), T1);
        o.offline = false;
        o.allowed.insert("example.org".into());
        index::build(&git, &o, None).unwrap()
    };
    let r = run(false, "read");
    assert_eq!((r.objects, r.valid), (2, 1), "{:?}", r.problems);
    assert_eq!(object(&ws.join("read"), &good)["valid"], true);
    assert_eq!(object(&ws.join("read"), &bad)["valid"], false);
    let r = run(true, "failed");
    assert!(r.valid <= 1, "never better than a run that reads the listing: {} valid", r.valid);
    let un: Vec<&str> = r.unreadable().iter().map(|l| l.key.as_str()).collect();
    assert_eq!(un, ["lib"], "{:?}", r.problems);
    assert_eq!((r.objects, r.valid), (0, 0), "nothing was read of it before");
    let lj = read_json(&ws.join("failed/libraries/lib.json"));
    assert_eq!(lj["readable"], false, "{lj}");
    assert_eq!(lj["problems"][0]["code"], "E_LIB_LISTING", "{lj}");
}

/// The directory of the index cannot be read (codex-s9): a run killed while it put its index in
/// place may have left an index there, so the run stops and says so, and leaves it. Root reads
/// any directory, so where the directory can still be read the test has nothing to show.
#[cfg(unix)]
#[test]
fn an_index_directory_that_cannot_be_read() {
    use std::os::unix::fs::PermissionsExt;
    let ws = temp("index10-ws");
    write(&ws.join("workspace.source.jsonl"), b"{\"toa\": \"source/2\"}\n");
    let out = ws.join("index");
    index::build(&support::system_git(&ws), &options(&ws, &out, T1), None).unwrap();
    write(&out.join(".toa-tmp-1-dead-0/.old/state.json"), b"older\n");
    std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o300)).unwrap();
    let readable = std::fs::read_dir(&out).is_ok();
    let r = (!readable).then(|| index::build(&support::system_git(&ws), &options(&ws, &out, T2), None));
    std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o755)).unwrap();
    let Some(r) = r else { return };
    let said = r.expect_err("a directory not read is not one without leftovers");
    assert!(said.contains("cannot be looked for"), "{said}");
    assert_eq!(std::fs::read(out.join(".toa-tmp-1-dead-0/.old/state.json")).unwrap(), b"older\n");
}
