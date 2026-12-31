use super::{Path, PathBuf, Query, Viewer};
use std::fs;

const ID: &str = "lay_draft-sample";

fn fixture(layout: &str, dependencies: &str) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let obj = root.path().join(ID);
    fs::create_dir_all(obj.join("src")).unwrap();
    fs::write(obj.join("toa.yaml"), format!("toa: 1\ntype: lay\ntitle: Sample\nlicense: MIT\n{dependencies}")).unwrap();
    fs::write(obj.join("lay.yaml"), layout).unwrap();
    root
}

// Exercise the exact path passed to the launcher without starting an installed application.
fn resolve(viewer: &Viewer) -> Result<PathBuf, String> {
    let q = Query { id: ID.into(), action: "open".into(), file: String::new(), mode: "config".into(), entry: None };
    viewer.layout_path(viewer.directory(ID)?, &viewer.snapshot.objects[0], &q)
}

#[test]
fn native_open_retains_the_config_for_a_large_partial_run() {
    let root = fixture(
        "kind: laylark
language: laylark_0_2
uses: {pdk: external}
techmap:
  Tech: {abstract: false, source: {slot: pdk, path: tech.lyk}, bases: [BaseTech]}
entries:
  main.lyk:main: {tech: Tech}
",
        "",
    );
    let src = root.path().join(ID).join("src");
    fs::write(src.join("main.lyk"), "from __future__ import laylark_0_2\nload('@pdk/tech.lyk', 'Tech')\n@entry(tech=Tech, dbu=0.001, grid=0.005)\ndef main():\n    pass\n").unwrap();
    fs::write(src.join("large.gds"), vec![0; 8 * 1024 * 1024 + 1]).unwrap();
    let file = resolve(&Viewer::load_without_git(root.path()).unwrap()).unwrap();
    assert!(file.ends_with(Path::new("run/eval-config.json")));
    let config: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert!(config["roots"][ID].is_object());
    assert!(config["roots"][ID]["mounts"].get("pdk").is_none());
    assert!(file.with_file_name("toa-run.json").is_file());
    fs::remove_dir_all(file.parent().unwrap().parent().unwrap()).unwrap();
}

#[test]
fn inline_gds_is_the_registered_member_and_must_still_exist() {
    let root = fixture("kind: gds\npath: src/chip.gds\n", "");
    let path = root.path().join(ID).join("src/chip.gds");
    fs::write(&path, b"sample").unwrap();
    let viewer = Viewer::load_without_git(root.path()).unwrap();
    assert_eq!(resolve(&viewer).unwrap(), path);
    fs::remove_file(path).unwrap();
    assert!(resolve(&viewer).is_err());
}

#[test]
fn external_gds_requires_a_live_verified_workspace_mapping() {
    let sha = toa_repo::rundir::sha256(b"sample");
    let root = fixture(
        "kind: gds\nfile: chip.gds\n",
        &format!("dependencies:\n  file: [{{file: chip.gds, match: [sample], sha256: '{sha}'}}]\n"),
    );
    let path = root.path().join("mapped.gds");
    fs::write(&path, b"sample").unwrap();
    let load = || Viewer::load_without_git(root.path()).unwrap();
    assert!(resolve(&load()).unwrap_err().contains("workspace.source.jsonl"));
    fs::write(
        root.path().join("workspace.source.jsonl"),
        "{\"toa\":\"source/2\"}\n{\"file\":\"chip.gds\",\"path\":\"mapped.gds\"}\n",
    )
    .unwrap();
    let viewer = load();
    assert_eq!(resolve(&viewer).unwrap().canonicalize().unwrap(), path.canonicalize().unwrap());
    fs::write(path, b"sample modified").unwrap();
    assert!(resolve(&viewer).unwrap_err().contains("SHA-256"));
}
