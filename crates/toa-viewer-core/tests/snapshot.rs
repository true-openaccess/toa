use toa_viewer_core::{preview, External, Library, Status, Tree, PREVIEW_LIMIT};

#[test]
fn independent_checks_and_reference_roles() {
    let mut lib = Library::default();
    let plan = format!("tpl_{}", "1".repeat(40));
    let id = format!("evd_{}", "2".repeat(40));
    let manifest = format!("toa: 1\ntype: evd\ntitle: Result\nreferences:\n  toa: [{plan}]\n");
    let tree = Tree {
        files: vec![("toa.yaml".into(), manifest.into_bytes()), ("evd.yaml".into(), b"kind: sim\n".to_vec())],
        ..Tree::default()
    };
    lib.trees.insert(id, tree);
    let s = lib.snapshot(|_, f| External::unchecked(f));
    let o = &s.objects[0];
    assert_eq!(o.checks.tree_hash, Status::Fail);
    assert_eq!(o.checks.structure, Status::Pass);
    assert_eq!(o.checks.manifest, Status::Pass);
    assert_eq!(o.checks.type_check, Status::Fail);
    assert_eq!(o.references, [plan]);
    assert!(o.dependencies.is_empty());
    assert!(o.git.is_none() && o.mtime.is_none());
}
#[test]
fn bounded_preview() {
    assert!(preview(&[0, 6, 0, 2]).text.is_none());
    let p = preview(&vec![b'a'; PREVIEW_LIMIT + 8]);
    assert!(p.truncated);
    assert_eq!(p.text.unwrap().len(), PREVIEW_LIMIT);
}
