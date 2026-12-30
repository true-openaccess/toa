use std::fs;
use toa_viewer_core::Match;
use toa_viewer_serve::Viewer;

#[test]
fn only_personal_lists_supply_file_matches() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let object = root.join("doc_draft-demo");
    fs::create_dir(&object).unwrap();
    fs::write(object.join("toa.yaml"), "toa: 1\ntype: doc\ntitle: Demo\ndependencies:\n  file: [model.inc]\n").unwrap();
    fs::write(root.join("model.inc"), "hello").unwrap();
    let list = r#"{"toa":"source/2"}
{"file":"model.inc","path":"model.inc","object":["doc_draft-demo"]}
"#;
    let a = Viewer::load(root).unwrap();
    let row = &a.snapshot.objects[0].external[0];
    assert_eq!(row.status, Match::Unpinned);
    assert_eq!(row.tier, None);
    fs::write(root.join("workspace.source.jsonl"), list).unwrap();
    let b = Viewer::load(root).unwrap();
    assert_eq!(b.snapshot.objects[0].external[0].tier, Some(1));
    fs::rename(root.join("workspace.source.jsonl"), root.join("library.source.jsonl")).unwrap();
    let c = Viewer::load(root).unwrap();
    assert_eq!(c.snapshot.objects[0].external[0].tier, None);
}

#[test]
fn native_save_rebases_rnl_and_never_writes_into_a_draft() {
    let d = tempfile::Builder::new().prefix("viewer-save-").tempdir().unwrap();
    let root = d.path().join("library");
    let id = "ckt_draft-inverter";
    let object = root.join(id);
    fs::create_dir_all(&object).unwrap();
    fs::write(object.join("toa.yaml"), "toa: 1\ntype: ckt\ntitle: Example\n").unwrap();
    fs::write(object.join("ckt.yaml"), "subckt: inv\nform: ideal\nfiles: {netlist: [inv.sp]}\n").unwrap();
    let src = object.join("inv.sp");
    fs::write(&src, "* example\n.subckt inv a y\nR1 a y 1k\n.ends inv\n").unwrap();
    let viewer = Viewer::load(&root).unwrap();
    let query = toa_viewer_serve::Query {
        action: "export".into(),
        id: id.into(),
        file: String::new(),
        mode: "rnl".into(),
        entry: None,
    };
    let output = d.path().join("Saved exports");
    fs::create_dir(&output).unwrap();
    let file = output.join(query.export_name());
    fs::write(&file, "old").unwrap();
    viewer.save_export(&query, &file).unwrap();
    let data: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(data["format"], 3);
    let entry = data["entries"][0].as_str().unwrap();
    let rel = data["files"][entry]["src"].as_str().unwrap();
    assert!(!std::path::Path::new(rel).is_absolute());
    assert_eq!(output.join(rel).canonicalize().unwrap(), src.canonicalize().unwrap());
    let forbidden = object.join("bad.json");
    assert!(viewer.save_export(&query, &forbidden).is_err());
    assert!(!forbidden.exists());
    assert!(viewer.save_export(&query, &output.join("missing/test.json")).is_err());
}

#[test]
fn native_save_writes_the_selected_laylark_envelope() {
    let dir = tempfile::Builder::new().prefix("viewer-layout-").tempdir().unwrap();
    let id = "lay_draft-example";
    let object = dir.path().join(id);
    fs::create_dir_all(object.join("src")).unwrap();
    fs::write(object.join("toa.yaml"), "toa: 1\ntype: lay\ntitle: Example\nlicense: MIT\n").unwrap();
    fs::write(
        object.join("lay.yaml"),
        "kind: laylark
language: laylark_0_2
classes:
  tech.lyk:Tech: {tech: Tech}
techmap:
  Tech: {abstract: false, source: {self: tech.lyk}, bases: [BaseTech]}
entries:
  main.lyk:main: {tech: Tech}
",
    )
    .unwrap();
    fs::write(object.join("src/tech.lyk"), "from __future__ import laylark_0_2\nclass Tech(BaseTech):\n    pass\n")
        .unwrap();
    fs::write(object.join("src/main.lyk"), "from __future__ import laylark_0_2\n@entry\ndef main():\n    pass\n")
        .unwrap();
    let viewer = Viewer::load(&object).unwrap();
    let query = toa_viewer_serve::Query {
        action: "export".into(),
        id: id.into(),
        file: String::new(),
        mode: "web".into(),
        entry: Some("main.lyk:main".into()),
    };
    let file = viewer.export_directory().join(query.export_name());
    viewer.save_export(&query, &file).unwrap();
    let envelope: serde_json::Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    assert_eq!(envelope["schema"], "laylark.workspace_envelope");
    assert_eq!(envelope["schema_version"], "0.1");
}
