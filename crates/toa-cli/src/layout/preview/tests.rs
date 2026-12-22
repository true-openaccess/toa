use super::*;

fn blank() -> Export {
    Export::new(
        "embed".into(),
        &json!({"toa":"run/1","kind":"layout","eval_config":CONFIG,
        "written":[{"path":CONFIG,"sha256":"config"}]}),
        "config",
    )
    .unwrap()
}
#[test]
fn control_and_workspace_limits() {
    let mut export = blank();
    export.reserve("file", WORKSPACE).unwrap();
    assert!(export.reserve("file2", 1).is_err());
    let mut export = blank();
    for _ in 0..512 {
        export.reserve("file", 0).unwrap()
    }
    assert!(export.reserve("file", 0).is_err());
    let mut export = blank();
    for _ in 0..500 {
        export.reserve(&"a".repeat(120), 0).unwrap()
    }
    assert!(export.envelope(&json!({})).unwrap_err().contains("index"));
    assert!(blank().envelope(&json!("x".repeat(FRAME - 2))).is_ok());
    assert!(blank().envelope(&json!("x".repeat(FRAME - 1))).is_err());
    let mut export = blank();
    export.directories.insert("d".into(), json!("x".repeat(CONTROL)));
    assert!(export.envelope(&json!({})).unwrap_err().contains("4 MiB"));
}

#[test]
fn exact_numbers_and_common_arguments() {
    for s in ["1e100", "1e-100", "2"] {
        assert!(spec::preview_num(s));
    }
    for s in ["1e101", "1e-101", "-1/3"] {
        assert!(!spec::preview_num(s));
    }
    let raw = br#"{"schema":"laylark.eval_config","schema_version":"0.2","roots":{"r":{"path":"src"}},
    "single_cell":{"root":"r","file":"./main.lyk","cell":"C","tech":{"root":"r","file":"tech.lyk","class":"T"},
    "pos_args":[{"kind":"int","value":9007199254740993123456789}],"args":{"x":{"kind":"num","value":"2"}}}}"#;
    let mut c = toa_core::source::read_json(raw).unwrap();
    let report = json!({"target":"r","roots":c["roots"],"single_cell":c["single_cell"]});
    let dirs = BTreeMap::from([(
        "src".to_owned(),
        Directory { names: BTreeSet::from(["main.lyk".into(), "tech.lyk".into()]), ..Default::default() },
    )]);
    config::selection(&c, &report, &dirs).unwrap();
    assert!(blank().envelope(&c).unwrap()["eval_config"].as_str().unwrap().contains("9007199254740993123456789"));
    for v in [
        json!({"kind":"num","value":"-1/3"}),
        json!({"utf8":"x"}),
        json!({"kind":"tuple","items":[]}),
        json!({"kind":"dict","entries":[]}),
        json!({"kind":"bytes","base64":"AP8="}),
        json!([{"kind":"int","value":1}]),
    ] {
        c["single_cell"]["args"]["x"] = v;
        let report = json!({"target":"r","roots":c["roots"],"single_cell":c["single_cell"]});
        assert!(config::selection(&c, &report, &dirs).unwrap_err().contains("keyword"));
    }
    assert!(toa_core::source::read_json(br#"{"path":"a","p\u0061th":"b"}"#).is_err());
}

#[test]
fn directory_identity_and_search_order() {
    let temp = std::env::temp_dir().join(format!("toa-preview-{}", std::process::id()));
    fs::create_dir(&temp).unwrap();
    let run = physical(&temp).unwrap();
    for dir in ["a", "b"] {
        fs::create_dir(run.join(dir)).unwrap();
        fs::write(run.join(dir).join("main.lyk"), b"identical").unwrap();
    }
    let mut export = blank();
    for path in ["a/main.lyk", "b/main.lyk"] {
        export.written.insert(path.into(), rundir::sha256(b"identical"));
    }
    let mut cfg = json!({"schema":"laylark.eval_config","schema_version":"0.2",
        "roots":{"r":{"path":"a"},"second":{"path":"a"},"t":{"path":"b"}},
        "entry_root":"r","entry_file":"main.lyk","entry_name":"main",
        "netlist_map":{"a":{"path":"in.sp","roots":null},"b":{"path":"in.sp"},"c":{"path":"in.sp","roots":["b","a","b"]}},
        "gds_search_paths":["b","a","b"]});
    let report = json!({"target":"r","roots":cfg["roots"],"entry":"main.lyk:main"});
    for bad in [json!([]), json!(vec!["a"; 65])] {
        let mut input = cfg.clone();
        input["netlist_map"]["c"]["roots"] = bad;
        assert!(blank().project(&run, &mut input, &report, &Object::new(), false).is_err());
    }
    export.project(&run, &mut cfg, &report, &Object::new(), false).unwrap();
    assert_eq!(cfg["roots"]["r"]["path"], cfg["roots"]["second"]["path"]);
    assert_ne!(cfg["roots"]["r"]["path"], cfg["roots"]["t"]["path"]);
    assert_eq!(cfg["gds_search_paths"], json!(["d0002", "d0001", "d0002"]));
    assert_eq!(cfg["netlist_map"]["c"]["roots"], cfg["gds_search_paths"]);
    assert!(cfg["netlist_map"]["a"]["roots"].is_null());
    assert!(cfg["netlist_map"]["b"].get("roots").is_none());
    assert_eq!(export.attachments.len(), 2);
    fs::remove_dir_all(temp).unwrap();
}
