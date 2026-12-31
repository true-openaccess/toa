//! End-to-end local layout handoff and physical input checks.
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};
#[path = "../../../tests/scratch.rs"]
mod scratch;
const NAME: &str = "lay_draft-test";
const START: &str = "# SPDX-License-Identifier: MIT\nfrom __future__ import laylark_0_2\n";
const HEADER: &[u8] = &[0, 6, 0, 2, 2, 88];
fn put(p: impl AsRef<Path>, b: impl AsRef<[u8]>) {
    fs::create_dir_all(p.as_ref().parent().unwrap()).unwrap();
    fs::write(p, b).unwrap()
}
fn fixture(extra: &str, deps: &str, body: &str) -> scratch::Scratch {
    let r = scratch::Scratch::new("toa-lay", "assembly");
    let d = r.join(NAME);
    put(d.join("toa.yaml"), format!("toa: 1\ntype: lay\ntitle: Design\nlicense: MIT\n{deps}"));
    put(
        d.join("lay.yaml"),
        format!(
            "kind: laylark
language: laylark_0_2
classes:
  tech.lyk:Tech: {{tech: Tech}}
techmap:
  Tech: {{abstract: false, source: {{self: tech.lyk}}, bases: [BaseTech]}}
entries:
  main.lyk:main: {{tech: Tech}}
{extra}"
        ),
    );
    put(d.join("src/tech.lyk"), format!("{START}class Tech(BaseTech):\n    pass\n"));
    put(
        d.join("src/main.lyk"),
        format!(
            "{START}load('./tech.lyk', 'Tech')\n{body}\n@entry(tech=Tech, dbu=0.001, grid=0.005, netlists={{'sch':'input.sp'}})\ndef main():\n    pass\n"
        ),
    );
    r
}
fn run(r: &Path, args: &[&str], error: &str) {
    let o = Command::new(env!("CARGO_BIN_EXE_toa-lay"))
        .current_dir(r)
        .args(["assemble", NAME, "-o", "run", "--offline", "--json"])
        .args(args)
        .output()
        .unwrap();
    let msg = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert_eq!(o.status.success(), error.is_empty(), "{msg}");
    assert!(msg.contains(error), "{error} not in {msg}")
}
fn json_file(r: &Path, name: &str) -> Value {
    serde_json::from_slice(&fs::read(r.join("run").join(name)).unwrap()).unwrap()
}
fn lines(r: &Path, files: &[(&str, &str)]) {
    let mut text = String::from("{\"toa\":\"source/2\"}\n");
    for (name, path) in files {
        use std::fmt::Write as _;
        writeln!(text, "{}", json!({"file":name,"path":path})).unwrap();
    }
    put(r.join("workspace.source.jsonl"), text)
}

#[test]
fn layout_handoff_dry_run_reassembly_and_user_files() {
    let r = fixture("", "", "");
    put(r.join("macro.gds"), HEADER);
    let args = ["--gds-file", "sub/macro.gds=macro.gds"];
    run(&r, &["-n"], "");
    assert!(!r.join("run").exists());
    run(&r, &args, "");
    let h = json_file(&r, "toa-run.json");
    assert_eq!(h["kind"], "layout");
    assert_eq!(h["draft"], true);
    assert_eq!(h["target"], NAME);
    let written = h["written"].as_array().unwrap();
    assert_eq!(written.len(), 2);
    for w in written {
        let name = w["path"].as_str().unwrap();
        assert_ne!(name, "toa-run.json");
        assert_eq!(w["sha256"], toa_repo::rundir::sha256(&fs::read(r.join("run").join(name)).unwrap()))
    }
    let c = json_file(&r, "eval-config.json");
    assert!(c.get("netlist_map").is_none() && c.get("load_overrides").is_none());
    assert!(Path::new(c["gds_search_paths"][0].as_str().unwrap()).is_absolute());
    run(&r, &args, "");
    put(r.join("top.sp"), "* standalone\n");
    let args = ["--gds-file", "sub/macro.gds=macro.gds", "--copy-netlists", "--netlist", "sch=top.sp"];
    for rel in ["gds/stale", "netlists/NL-0001/stale"] {
        let p = r.join("run").join(rel);
        put(&p, "mine");
        run(&r, &args, "unmanaged");
        assert_eq!(fs::read(&p).unwrap(), b"mine");
        fs::remove_file(p).unwrap()
    }
    put(r.join("run/eval-config.json"), "modified");
    run(&r, &args, "changed");
    assert_eq!(fs::read(r.join("run/eval-config.json")).unwrap(), b"modified");
}

#[test]
fn inactive_private_gds_and_dynamic_fallback() {
    let meta = "gds:\n  secret.gds: {file: secret.gds, size: 6}\n";
    let deps = "dependencies:\n  file:\n  - {file: secret.gds, note: private}\n";
    let r = fixture(meta, deps, "");
    put(r.join(NAME).join("src/private.lyk"), format!("{START}x = gds_file('secret.gds')\n"));
    run(&r, &[], "");
    for body in [
        "alias = gds_file\nx = alias('secret.gds')",
        "x = gds_file(path)",
        "x = gds_file(*paths)",
        "x = read(gds_file)",
    ] {
        let r = fixture(meta, deps, body);
        run(&r, &[], "secret.gds");
        assert!(!r.join("run").exists());
    }
}
#[test]
fn single_source_gds_is_checked_and_paths_cannot_collide() {
    let r = fixture(
        "gds:\n  macro.gds: {file: local.gds, size: 6}\n",
        "dependencies:\n  file:\n  - {file: local.gds, note: unlocked}\n",
        "x = gds_file('macro.gds')",
    );
    lines(&r, &[("local.gds", "local.gds")]);
    put(r.join("local.gds"), [HEADER, b"changed"].concat());
    run(&r, &[], "size");
    put(r.join("local.gds"), HEADER);
    run(&r, &[], "");
    assert_eq!(json_file(&r, "toa-run.json")["unlocked"].as_array().unwrap().len(), 1);
    for rel in ["Macro.gds", "macro.gds/foo", "CON.gds", "lay_draft-a/foo"] {
        run(
            &r,
            &["--gds-file", &format!("{rel}=local.gds")],
            if rel.starts_with(['M', 'm']) { "conflict" } else { rel },
        )
    }
    put(r.join(NAME).join("src/macro.gds"), HEADER);
    run(&r, &[], "shadow");
}
#[test]
fn external_includes_use_both_fingerprints_and_mapped_bytes() {
    let r = fixture("", "dependencies:\n  file:\n  - {file: layers.sp, match: [expected]}\n", "");
    put(r.join("pdk/top.sp"), ".include \"layers.sp\"\n");
    put(r.join("pdk/layers.sp"), "* wrong\n");
    put(r.join("other/layers.sp"), "* expected\n");
    lines(&r, &[("layers.sp", "other/layers.sp")]);
    let args = ["--netlist", "sch=pdk/top.sp"];
    run(&r, &args, "layers.sp");
    put(r.join("pdk/layers.sp"), "* expected but different\n");
    run(&r, &args, "differs");
    put(r.join("pdk/layers.sp"), "* expected\n");
    run(&r, &args, "");
    let c = json_file(&r, "eval-config.json");
    let net = &c["netlist_map"]["sch"];
    assert!(net.get("format").is_none());
    assert_eq!(net["path"], "top.sp");
    assert!(Path::new(net["roots"][0].as_str().unwrap()).is_absolute());
}
#[test]
fn private_modules_do_not_trust_an_unrelated_file_line() {
    let r = fixture(
        "uses: {pdk: {file: pdk.lyk}}\n",
        "dependencies:\n  file:\n  - {file: pdk.lyk, match: [layers]}\n  - {file: layers.lyk, match: [expected]}\n",
        "load('@pdk/pdk.lyk', 'Layer')",
    );
    put(r.join("pdk/pdk.lyk"), format!("{START}load('./layers.lyk', 'L')\nLayer = L\n"));
    put(r.join("pdk/layers.lyk"), format!("{START}L = 'wrong'\n"));
    put(r.join("other/layers.lyk"), format!("{START}L = 'expected'\n"));
    lines(&r, &[("pdk.lyk", "pdk/pdk.lyk"), ("layers.lyk", "other/layers.lyk")]);
    run(&r, &[], "layers.lyk");
    fs::copy(r.join("other/layers.lyk"), r.join("pdk/layers.lyk")).unwrap();
    run(&r, &[], "");
    let config = json_file(&r, "eval-config.json");
    let path = config["roots"]["file_01"]["path"].as_str().unwrap();
    #[cfg(windows)]
    assert!(!path.starts_with("//?/"), "{path}");
    assert!(Path::new(path).is_dir(), "{path}");
    assert_eq!(fs::canonicalize(path).unwrap(), fs::canonicalize(r.join("pdk")).unwrap());
}

#[test]
fn cell_uses_exact_rationals_and_both_netlist_declarations() {
    let r = fixture("cells:\n  cell.lyk:Block: {tech: Tech}\n", "", "");
    put(
        r.join(NAME).join("src/cell.lyk"),
        format!("{START}load('./tech.lyk', 'Tech')\n@cell(tech=Tech)\ndef Block():\n    pass\n"),
    );
    put(r.join("top.sp"), ".subckt A a b\n.ends\n");
    run(
        &r,
        &[
            "--cell",
            "cell.lyk:Block",
            "--tech",
            "Tech",
            "--dbu",
            "0.001",
            "--grid",
            "0.005",
            "--netlist",
            "sch=top.sp",
            "--bind-netlist",
            "sch:A",
        ],
        "",
    );
    let c = json_file(&r, "eval-config.json");
    for k in ["entry_name", "entry_file", "entry_root"] {
        assert!(c.get(k).is_none())
    }
    let cell = &c["single_cell"];
    assert!(cell.get("name").is_none());
    assert_eq!(cell["grid"]["den"], "200");
    assert_eq!(cell["netlists"]["sch"], json!({"path":"top.sp"}));
    assert_eq!(c["netlist_map"]["sch"]["path"], "top.sp");
    assert_eq!(cell["netlist_binding"]["subckt"], "A");
}

#[test]
fn undeclared_gds_must_not_fall_through_to_a_sibling() {
    let r = fixture(
        "uses: {helper: lay_draft-helper}\n",
        "dependencies:\n  toa: [lay_draft-helper]\n",
        "load('@helper/lib.lyk', 'Macro')\nx = gds_file('macro.gds')",
    );
    let helper = r.join("lay_draft-helper");
    put(
        helper.join("toa.yaml"),
        "toa: 1\ntype: lay\ntitle: Helper\nlicense: MIT\ndependencies:\n  file:\n  - {file: macro.gds, note: unlocked}\n",
    );
    put(
        helper.join("lay.yaml"),
        "kind: laylark\nlanguage: laylark_0_2\ngds:\n  macro.gds: {file: macro.gds, size: 6}\n",
    );
    put(helper.join("src/lib.lyk"), format!("{START}Macro = gds_file('macro.gds')\n"));
    put(r.join("macro.gds"), HEADER);
    lines(&r, &[("macro.gds", "macro.gds")]);
    run(&r, &[], "undeclared GDS");
    run(&r, &["--gds-file", "macro.gds=macro.gds"], "");
}
#[cfg(any(unix, windows))]
#[test]
fn renamed_symlinks_check_requested_and_real_names() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_file as symlink;
    for ext in ["sp", "lyk"] {
        for suffix in ["", "-v2"] {
            let dep = format!("layers{suffix}.{ext}");
            let (uses, body, main, include, args) = if ext == "lyk" {
                (
                    "uses: {pdk: {file: pdk.lyk}}\n",
                    "load('@pdk/pdk.lyk', 'Layer')",
                    "pdk.lyk",
                    "load('./layers.lyk', 'L')\nLayer = L\n",
                    vec![],
                )
            } else {
                ("", "", "top.sp", ".include \"layers.sp\"\n", vec!["--netlist", "sch=pdk/top.sp"])
            };
            let owner = if ext == "lyk" { "  - {file: pdk.lyk, match: [layers]}\n" } else { "" };
            let r = fixture(
                uses,
                &format!("dependencies:\n  file:\n{owner}  - {{file: {dep}, match: [expected]}}\n"),
                body,
            );
            put(r.join("pdk").join(main), format!("{START}{include}"));
            let real = format!("layers-v2.{ext}");
            put(r.join("pdk").join(&real), format!("{START}L = 'wrong'\n"));
            if let Err(e) = symlink(&real, r.join("pdk").join(format!("layers.{ext}"))) {
                if cfg!(windows) && e.raw_os_error() == Some(1314) {
                    eprintln!("no Windows symlink privilege");
                    return;
                }
                panic!("{e}")
            }
            lines(&r, &[("pdk.lyk", "pdk/pdk.lyk")]);
            run(&r, &args, &dep);
            put(r.join("pdk").join(&real), format!("{START}L = 'expected'\n"));
            run(&r, &args, "");
        }
    }
}

#[test]
fn portable_circuit_and_gds_are_verified_but_never_registered_as_source_roots() {
    let r = fixture("", "", "");
    put(r.join("ifc_draft-mini/toa.yaml"), "toa: 1\ntype: ifc\nlicense: MIT\ntitle: Miniature interface\n");
    put(
        r.join("ifc_draft-mini/ifc.yaml"),
        "module: mini\npins:\n- {name: a, direction: in}\n- {name: b, direction: out}\n",
    );
    let ckt = r.join("ckt_draft-mini");
    put(
        ckt.join("toa.yaml"),
        "toa: 1\ntype: ckt\nlicense: MIT\ntitle: Miniature circuit\ndependencies:\n  toa: [ifc_draft-mini]\n",
    );
    put(ckt.join("ckt.yaml"), "ifc: ifc_draft-mini\nsubckt: Mini\nform: ideal\nfiles:\n  netlist: [entry.cdl]\n");
    put(ckt.join("entry.cdl"), ".subckt Mini a b\nr1 a b 1k\n.ends Mini\n");
    let gds = r.join("lay_draft-gds");
    put(gds.join("toa.yaml"), "toa: 1\ntype: lay\nlicense: MIT\ntitle: GDS\n");
    put(gds.join("lay.yaml"), "kind: gds\npath: data/small.gds\nsize: 6\n");
    put(gds.join("data/small.gds"), HEADER);
    put(
        r.join("binding.json"),
        r#"{"netlists":{"sch":{"ckt":"ckt_draft-mini","format":"cdl"}},"gds_files":{"small.gds":"lay_draft-gds"}}"#,
    );
    let args = ["--spec", "binding.json"];
    run(&r, &args, "");
    let c = json_file(&r, "eval-config.json");
    assert_eq!(c["roots"].as_object().unwrap().len(), 1);
    let report = json_file(&r, "toa-run.json");
    assert_eq!(input(&report, "entry.cdl")["status"], "draft");
    assert_eq!(input(&report, "small.gds")["status"], "draft");
    run(&r, &["--spec", "binding.json", STRICT], "draft");
    assert_eq!(c["netlist_map"]["sch"], json!({"path":"input.cdl","format":"cdl","roots":["./netlists/nl-0001"]}));
    assert!(r.join("run/netlists/nl-0001/input.cdl").is_file());
    put(r.join("run/netlists/nl-0001/stale"), "my file");
    run(&r, &args, "unmanaged");
    assert_eq!(fs::read(r.join("run/netlists/nl-0001/stale")).unwrap(), b"my file");
    put(gds.join("toa.yaml"), "toa: 1\ntype: lay\nlicense: MIT\ntitle: GDS\ndependencies:\n  future: [x]\n");
    run(&r, &args, "future");
}
#[test]
fn copy_only_flat_netlists_and_replace_the_whole_entry_binding() {
    let r = fixture("", "dependencies:\n  file:\n  - {file: private.sp, note: inactive}\n", "");
    let yaml = r.join(NAME).join("lay.yaml");
    let text = fs::read_to_string(&yaml).unwrap().replace(
        "main.lyk:main: {tech: Tech}",
        "main.lyk:main: {tech: Tech, netlists: {sch: {file: private.sp, format: spice, section: tt}}}",
    );
    put(yaml, text);
    put(r.join("plain.sp"), ".subckt A a b\n.ends\n");
    let args = ["--netlist", "sch=plain.sp", "--copy-netlists"];
    run(&r, &args, "");
    let c = json_file(&r, "eval-config.json");
    assert_eq!(c["netlist_map"]["sch"], json!({"path":"plain.sp","roots":["./netlists/nl-0001"]}));
    let h = json_file(&r, "toa-run.json");
    assert_eq!(h["netlists"]["original"]["sch"]["section"], "tt");
    assert_eq!(h["netlists"]["effective"]["sch"], json!({"file":"plain.sp"}));
    put(r.join("plain.sp"), ".include \"other.inc\"\n");
    run(&r, &args, "self-contained");
}

#[test]
fn seal_replaces_marked_drafts_and_publish_discloses_private_inputs() {
    let r = scratch::Scratch::new("toa-lay", "seal");
    for name in ["lay_draft-base", "lay_draft-design"] {
        let base = name == "lay_draft-base";
        let d = r.join(name);
        let deps = if base {
            ""
        } else {
            "dependencies:\n  toa: [lay_draft-base]\n  file:\n  - {file: private.lyk, match: [hello]}\n"
        };
        put(d.join("toa.yaml"), format!("toa: 1\ntype: lay\ntitle: Design\nlicense: MIT\n{deps}"));
        let uses = if base { "" } else { "uses: {base: lay_draft-base, other: {file: private.lyk}}\n" };
        put(d.join("lay.yaml"), format!("kind: laylark\nlanguage: laylark_0_2\n{uses}"));
        put(d.join("src/main.lyk"), format!("{START}x = 1\n"));
    }
    put(r.join("library.source.jsonl"), "{\"toa\":\"source/2\"}\n");
    let toa = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_toa"))
            .current_dir(&r)
            .args(["--no-workspace", "--json"])
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "{o:?}");
        String::from_utf8(o.stdout)
            .unwrap()
            .lines()
            .map(|s| serde_json::from_str::<Value>(s).unwrap())
            .collect::<Vec<_>>()
    };
    let sealed = toa(&["seal", "lay_draft-design"]);
    let id = |draft: &str| sealed.iter().find(|v| v["draft"] == draft).unwrap()["object"].as_str().unwrap();
    let design = r.join(id("lay_draft-design"));
    let yaml = fs::read_to_string(design.join("lay.yaml")).unwrap();
    assert!(yaml.contains(id("lay_draft-base")) && !yaml.contains("_draft-"));
    let public = toa(&["source", ".", "--publish", "--to", "https://example.org/layout.git", "-n"]);
    assert!(public.iter().any(|row| row["what"] == "disclose" && row["value"] == "private.lyk"), "{public:?}");
}

#[cfg(any(unix, windows))]
#[test]
fn reassembly_must_not_follow_unmanaged_links() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_file as symlink;
    let r = fixture("", "", "");
    put(r.join("x.gds"), HEADER);
    put(r.join("top.sp"), "* standalone\n");
    let args = ["--gds-file", "x.gds=x.gds", "--copy-netlists", "--netlist", "sch=top.sp"];
    run(&r, &args, "");
    let user = r.join("user.txt");
    put(&user, "preserve this");
    for subdir in ["gds", "netlists/nl-0001"] {
        let link = r.join("run").join(subdir).join("old");
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        if let Err(e) = symlink(&user, &link) {
            if cfg!(windows) && e.raw_os_error() == Some(1314) {
                eprintln!("no Windows symlink privilege");
                return;
            }
            panic!("{e}")
        }
        run(&r, &args, "unmanaged");
        assert!(link.is_symlink());
        assert_eq!(fs::read(&user).unwrap(), b"preserve this");
        fs::remove_file(link).unwrap();
    }
}

#[test]
fn only_an_explicit_cli_netlist_can_use_a_local_relative_path() {
    let r = fixture("", "", "");
    put(r.join("local.sp"), "* local\n");
    put(r.join("local.json"), r#"{"netlists":{"sch":{"file":"local.sp"}}}"#);
    run(&r, &["--spec", "local.json"], "undeclared dependency local.sp");
    put(r.join("local.json"), json!({"netlists":{"sch":{"file":r.join("local.sp")}}}).to_string());
    run(&r, &["--spec", "local.json"], "undeclared dependency");
    run(&r, &["--netlist", "sch=local.sp"], "");
}

#[test]
fn selected_sections_and_root_fallback_respect_registered_bytes() {
    let r = fixture("", "dependencies:\n  file:\n  - {file: library.sp, match: [registered]}\n", "");
    put(r.join("library.sp"), "wrong");
    let args = ["--spec", "spec.json"];
    let spec = |fmt: &str, section: &str| {
        put(
            r.join("spec.json"),
            json!({"netlists":{"sch":{"file":"library.sp","format":fmt,"section":section}}}).to_string(),
        )
    };
    spec("spice", "tt");
    run(&r, &args, "library.sp");
    lines(&r, &[("library.sp", "pdk/library.sp")]);
    put(
        r.join("pdk/library.sp"),
        "* registered\n.lib TT\n.lib \"sub/inner.sp\" ss\n.endl TT\n.lib FF\n.include \"missing.sp\"\n.endl\n",
    );
    put(r.join("pdk/sub/inner.sp"), ".lib ss\n.include \"common.sp\"\n.endl\n");
    put(r.join("pdk/common.sp"), ".param a=1\n");
    run(&r, &args, "");
    spec("spice", "FF");
    run(&r, &args, "missing.sp");
    put(r.join("pdk/library.sp"), "* registered\n.LIB TT\n.INCLUDE \"common.sp\"\n.ENDL TT\n");
    spec("cdl", "TT");
    run(&r, &args, "");
    spec("cdl", "tt");
    run(&r, &args, "section");
    spec("cdl", "TT");
    put(r.join("pdk/library.sp"), "* registered\n.LIB TT\nsimulator lang=spectre\n.ENDL TT\n");
    run(&r, &args, "");
    spec("cdl", "tt");
    put(r.join("pdk/library.sp"), "* registered\nsimulator lang=spice\n.LIB TT\n.LIB \"child.lib\" tt\n.ENDL TT\n");
    put(r.join("pdk/child.lib"), ".LIB TT\n.ENDL TT\n");
    run(&r, &args, "");
    put(r.join("pdk/library.sp"), "* registered\nsimulator lang=spectre\nsection TT\nendsection TT\n");
    run(&r, &args, "section");
    put(r.join("pdk/library.sp"), "* registered\nsimulator lang=spectre\nsimulator lang=spice\n.LIB TT\n.ENDL TT\n");
    run(&r, &args, "");
    // A switch inside the first child does not change its sibling's CDL case rules.
    put(r.join("pdk/library.sp"), "* registered\n.LIB tt\n.include \"switch.sp\"\n.LIB \"child.lib\" tt\n.ENDL tt\n");
    put(r.join("pdk/switch.sp"), "simulator lang=spice\n");
    run(&r, &args, "section");
    // The same child and selector must be checked separately in CDL and SPICE.
    put(
        r.join("pdk/library.sp"),
        "* registered\n.LIB tt\n.LIB \"child.lib\" tt\nsimulator lang=spice\n.LIB \"child.lib\" tt\n.ENDL tt\n",
    );
    run(&r, &args, "section");
    put(r.join("spec.json"), r#"{"netlists":{"sch":{"file":"library.sp","section":"tt"}}}"#);
    put(r.join("pdk/library.sp"), "* registered\n.LIB TT\n.LIB \"child.lib\" tt\n.ENDL TT\n");
    put(r.join("pdk/child.lib"), ".LIB TT\n.ENDL TT\n.LIB tt\n.ENDL tt\n");
    run(&r, &args, "spice:");
    put(r.join("pdk/child.lib"), ".LIB TT\n.ENDL TT\n");
    run(&r, &args, "");
    spec("spectre", "tt");
    put(
        r.join("pdk/library.sp"),
        "// registered\nsection tt\ninclude \"common.sp\"\nendsection tt\nsection ff\ninclude \"missing.sp\"\nendsection ff\n",
    );
    run(&r, &args, "");
    for bad in ["", "two words", "a//b", "a/*", "a\\", "a\"b"] {
        spec("spice", bad);
        run(&r, &args, "section")
    }
    put(r.join("pdk/library.sp"), "* registered\n.lib tt\n.include \".git/config\"\n.endl\n");
    spec("spice", "tt");
    run(&r, &args, "unsafe");
    run(&r, &["--gds-file", "a.gds=f", "--gds-file", "./a.gds=f"], "duplicate");
}

#[test]
fn private_identity_checks_only_the_effective_import() {
    let r = fixture(
        "uses: {pdk: {file: pdk.lyk}}\n",
        "dependencies:\n  file:\n  - {file: pdk.lyk, match: [Private]}\n",
        "load('@pdk/old.lyk','Private')",
    );
    let p = r.join(NAME).join("lay.yaml");
    let text = fs::read_to_string(&p)
        .unwrap()
        .replace("techmap:\n", "techmap:\n  Private: {abstract: false, source: {file: pdk.lyk}, bases: [BaseTech]}\n");
    put(&p, &text);
    for name in ["old.lyk", "new.lyk"] {
        put(r.join("pdk").join(name), format!("{START}class Private(BaseTech):\n    pass\n"))
    }
    lines(&r, &[("pdk.lyk", "pdk/new.lyk")]);
    run(&r, &[], "private technology");
    let main = r.join(NAME).join("src/main.lyk");
    put(&main, fs::read_to_string(&main).unwrap().replace("'Private'", "'Renamed'"));
    put(r.join("pdk/old.lyk"), format!("{START}class Private(BaseTech):\n    pass\nRenamed = Private\n"));
    run(&r, &[], "private technology");
    let original = fs::read_to_string(&main).unwrap();
    put(
        &main,
        original
            .replace("load('@pdk/old.lyk','Renamed')", "load('@pdk/new.lyk','Private')\nload('@pdk/old.lyk','Helper')"),
    );
    put(r.join("pdk/old.lyk"), format!("{START}class Private:\n    pass\nHelper = Private\n"));
    run(&r, &[], "");
    put(&main, original);
    put(r.join("pdk/old.lyk"), format!("{START}class Private(BaseTech):\n    pass\nRenamed = Private\n"));
    put(&p, text.replace("techmap:\n", "techmap:\n  Old: {abstract: false, source: {file: pdk.lyk, path: old.lyk, symbol: Private}, bases: [BaseTech]}\n"));
    put(&main, fs::read_to_string(&main).unwrap().replace("'Renamed'", "'Private'"));
    run(&r, &[], "");
    put(&p, text.replace("source: {file: pdk.lyk}", "source: {file: pdk.lyk, path: old.lyk}"));
    run(&r, &[], "");
}

#[test]
fn imported_gds_alias_requires_both_owners_bytes() {
    let r = fixture(
        "uses: {u: lay_draft-util, c: lay_draft-tech}\ngds: {macro.gds: {file: a.gds, size: 6}}\n",
        "dependencies:\n  toa: [lay_draft-util, lay_draft-tech]\n  file:\n  - {file: a.gds, note: a}\n",
        "load('@u/api.lyk', read='read_macro')\nx=read('macro.gds')",
    );
    let c = r.join("lay_draft-tech");
    put(c.join("toa.yaml"), "toa: 1\ntype: lay\ntitle: Tech\nlicense: MIT\n");
    put(c.join("lay.yaml"), "kind: laylark\nlanguage: laylark_0_2\n");
    put(c.join("src/tech.lyk"), format!("{START}class Tech(BaseTech):\n    pass\n"));
    let u = r.join("lay_draft-util");
    put(
        u.join("toa.yaml"),
        "toa: 1\ntype: lay\ntitle: Utility\nlicense: MIT\ndependencies:\n  file:\n  - {file: u.gds, note: u}\n",
    );
    put(u.join("lay.yaml"), "kind: laylark\nlanguage: laylark_0_2\ngds: {macro.gds: {file: u.gds, size: 6}}\n");
    put(u.join("src/api.lyk"), format!("{START}read_macro = gds_file\n"));
    lines(&r, &[("a.gds", "a.gds"), ("u.gds", "u.gds")]);
    put(r.join("a.gds"), HEADER);
    put(r.join("u.gds"), [0, 6, 0, 2, 0, 3]);
    run(&r, &[], "conflicting GDS");
    put(u.join("src/api.lyk"), format!("{START}def read_macro(reader):\n    return reader('macro.gds')\n"));
    let main = r.join(NAME).join("src/main.lyk");
    put(
        &main,
        fs::read_to_string(&main)
            .unwrap()
            .replace("x=read('macro.gds')", "load('@c/tech.lyk', Other='Tech')\nplace(read(gds_file))"),
    );
    run(&r, &[], "conflicting GDS");
    put(r.join("u.gds"), HEADER);
    run(&r, &[], "");
    let higher = fs::read_to_string(&main)
        .unwrap()
        .replace("place(read(gds_file))", "def identity(x): return x\nfn = identity(read)\nplace(fn(gds_file))");
    put(&main, higher);
    run(&r, &[], "");
    put(r.join("u.gds"), [0, 6, 0, 2, 0, 3]);
    run(&r, &[], "conflicting GDS");
    put(r.join("u.gds"), HEADER);
    put(u.join("lay.yaml"), "kind: laylark\nlanguage: laylark_0_2\n");
    run(&r, &[], "dynamic GDS");
}

#[cfg(any(unix, windows))]
#[test]
fn directory_alias_cannot_claim_a_sealed_identity() {
    let r = fixture("", "", "");
    let fake = "lay_1111111111111111111111111111111111111111";
    #[cfg(unix)]
    std::os::unix::fs::symlink(r.join(NAME), r.join(fake)).unwrap();
    #[cfg(windows)]
    assert!(Command::new("cmd").args(["/c", "mklink", "/J", fake, NAME]).current_dir(&r).status().unwrap().success());
    let out = Command::new(env!("CARGO_BIN_EXE_toa-lay"))
        .current_dir(&r)
        .args(["assemble", fake, "-o", "run"])
        .output()
        .unwrap();
    assert!(!out.status.success() && !r.join("run").exists(), "{out:?}");
    fs::remove_dir(r.join(fake)).or_else(|_| fs::remove_file(r.join(fake))).unwrap();
}

#[cfg(unix)]
#[test]
fn netlist_links_cannot_leave_then_reenter_an_authorized_root() {
    use std::os::unix::fs::symlink;
    let r = fixture("", "", "");
    put(r.join("pdk/main.sp"), ".include \"outside/return/models.sp\"\n");
    put(r.join("pdk/models.sp"), "* models\n");
    fs::create_dir(r.join("outside")).unwrap();
    symlink("../outside", r.join("pdk/outside")).unwrap();
    symlink("../pdk", r.join("outside/return")).unwrap();
    run(&r, &["--netlist", "sch=pdk/main.sp"], "escapes");
}

#[cfg(unix)]
#[test]
fn dangling_link_prevents_netlist_root_fallback() {
    let r = fixture("", "", "");
    put(r.join("pdk/main.sp"), ".include \"sub/inner.sp\"\n");
    put(r.join("pdk/sub/inner.sp"), ".include \"common.sp\"\n");
    put(r.join("pdk/common.sp"), "* fallback\n");
    std::os::unix::fs::symlink("missing.sp", r.join("pdk/sub/common.sp")).unwrap();
    run(&r, &["--netlist", "sch=pdk/main.sp"], "dangling symbolic link");
}

const STRICT: &str = "--require-locked-inputs";

fn input<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["input_coverage"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| Path::new(v["path"].as_str().unwrap()).ends_with(name))
        .unwrap_or_else(|| panic!("missing {name} in {report}"))
}

fn assemble_json(root: &Path, target: &str, args: &[&str], success: bool) -> Vec<Value> {
    let o = Command::new(env!("CARGO_BIN_EXE_toa-lay"))
        .current_dir(root)
        .args(["assemble", target, "-o", "run", "--offline", "--json"])
        .args(args)
        .output()
        .unwrap();
    let text = String::from_utf8(o.stdout).unwrap();
    assert_eq!(o.status.code(), Some(if success { 0 } else { 1 }), "{text} {:?}", o.stderr);
    let rows: Vec<Value> = text.lines().map(|s| serde_json::from_str(s).unwrap()).collect();
    let result = rows.last().unwrap();
    assert_eq!(result["ok"], success, "{text}");
    if !success {
        assert_eq!(result["status"], "problems");
        assert!(!rows.iter().any(|v| v["kind"] == "layout"));
        assert!(rows.iter().any(|v| v["code"] == "E_LAYOUT"), "{text}");
    }
    rows
}

fn seal_fixture(root: &Path, draft: &str) -> String {
    let dir = root.join(draft);
    let contents = toa_repo::fs::read_dir(&dir).unwrap();
    let id = format!("lay_{}", toa_repo::fs::verify_contents(&dir, &contents).hash.unwrap());
    fs::rename(dir, root.join(&id)).unwrap();
    id
}

#[test]
fn private_secondary_requires_its_own_lock_before_any_writes() {
    let public = format!("{START}load('./width.lyk','W')\nWidth = W\n");
    let width = format!("{START}W = 3\n");
    for locked in [false, true] {
        let mut deps = format!(
            "dependencies:\n  file:\n  - {{file: public.lyk, sha256: '{}'}}\n",
            toa_repo::rundir::sha256(public.as_bytes())
        );
        if locked {
            use std::fmt::Write as _;
            writeln!(deps, "  - {{file: width.lyk, sha256: '{}'}}", toa_repo::rundir::sha256(width.as_bytes()))
                .unwrap();
        }
        let r = fixture("uses: {pdk: {file: public.lyk}}\n", &deps, "load('@pdk/public.lyk','Width')");
        put(r.join("kit/public.lyk"), &public);
        put(r.join("kit/width.lyk"), &width);
        lines(&r, &[("public.lyk", "kit/public.lyk")]);
        let id = seal_fixture(&r, NAME);
        let rows = assemble_json(&r, &id, &["-n"], true);
        let preview = &rows.iter().find(|v| v["kind"] == "layout").unwrap()["run"];
        assert_eq!(input(preview, "main.lyk")["status"], "sealed");
        assert_eq!(input(preview, "public.lyk")["status"], "locked");
        let secondary = input(preview, "width.lyk");
        assert_eq!(secondary["sha256"], toa_repo::rundir::sha256(width.as_bytes()));
        assert_eq!(preview["unlocked"], json!([]));
        if locked {
            assert_eq!(secondary["status"], "locked");
            assemble_json(&r, &id, &[STRICT], true);
            let path = r.join("run/toa-run.json");
            let old = fs::read(&path).unwrap();
            put(r.join("kit/width.lyk"), format!("{START}W = 4\n"));
            let errors = assemble_json(&r, &id, &[STRICT], false);
            assert!(errors.iter().any(|v| v.to_string().contains("width.lyk")));
            assert_eq!(old, fs::read(path).unwrap());
        } else {
            assert_eq!(secondary["reason"], "undeclared_secondary");
            assemble_json(&r, &id, &[STRICT], false);
            assemble_json(&r, &id, &["-n", STRICT], false);
            assert!(!r.join("run").exists());
            assemble_json(&r, &id, &[], true);
            assert_eq!(preview["input_coverage"], json_file(&r, "toa-run.json")["input_coverage"]);
        }
    }
}

#[test]
fn dynamic_calls_and_unlocked_rows_all_reported() {
    let r = fixture("", "", "read = gds_file\nwaive = waiver\n");
    let normal = assemble_json(&r, NAME, &["-n"], true);
    let strict = assemble_json(&r, NAME, &["-n", STRICT], false);
    let skipped = &strict.last().unwrap()["unchecked"];
    assert_eq!(*skipped, normal.last().unwrap()["unchecked"]);
    assert!(skipped.to_string().contains("dynamic waiver") && skipped.to_string().contains("dynamic gds_file"));
    assert_eq!(strict.iter().filter(|v| v["code"] == "E_LAYOUT").count(), 4);
    assert!(!r.join("run").exists());
    let id = seal_fixture(&r, NAME);
    assemble_json(&r, &id, &[STRICT], false);
    assert!(!r.join("run").exists());
}

#[test]
fn local_roots_and_inline_gds_follow_the_effective_root() {
    let r = fixture("uses: {kit: external}\n", "", "load('@kit/lib.lyk','Macro')\nx=gds_file('own.gds')");
    put(r.join(NAME).join("src/own.gds"), HEADER);
    put(r.join("kit/lib.lyk"), format!("{START}Macro=gds_file('macro.gds')\n"));
    put(r.join("kit/macro.gds"), HEADER);
    run(&r, &["--mount", "kit=kit"], "");
    let report = json_file(&r, "toa-run.json");
    assert_eq!(input(&report, "own.gds")["status"], "draft");
    for file in ["lib.lyk", "macro.gds"] {
        assert_eq!(input(&report, file)["reason"], "local_dir");
    }
    assert_eq!(report["unlocked"], json!([]));
    let id = seal_fixture(&r, NAME);
    assemble_json(&r, &id, &["--mount", "kit=kit", STRICT], false);
    let r = fixture("cells:\n  block.lyk:Block: {tech: Tech}\n", "", "");
    put(
        r.join(NAME).join("src/block.lyk"),
        format!("{START}load('./tech.lyk','Tech')\n@cell(tech=Tech)\ndef Block():\n    pass\n"),
    );
    put(r.join("kit/other.lyk"), format!("{START}class Other(BaseTech):\n    pass\n"));
    run(&r, &["--cell", "block.lyk:Block", "--tech", "kit:other.lyk:Other", "--dbu", "0.001", "--grid", "0.005"], "");
    assert_eq!(input(&json_file(&r, "toa-run.json"), "other.lyk")["reason"], "local_dir");
}

#[test]
fn external_gds_keeps_its_own_lock_status_after_sealing() {
    for locked in [false, true] {
        let r = fixture("", "", "");
        let id = seal_fixture(&r, NAME);
        let gds = "lay_draft-pad";
        let lock =
            if locked { format!("sha256: '{}'", toa_repo::rundir::sha256(HEADER)) } else { "note: private".into() };
        put(
            r.join(gds).join("toa.yaml"),
            format!(
                "toa: 1\ntype: lay\nlicense: MIT\ntitle: Pad\ndependencies:\n  file:\n  - {{file: pad.gds, {lock}}}\n"
            ),
        );
        put(r.join(gds).join("lay.yaml"), "kind: gds\nfile: pad.gds\nsize: 6\n");
        put(r.join("kit/pad.gds"), HEADER);
        lines(&r, &[("pad.gds", "kit/pad.gds")]);
        let binding = format!("pad.gds={}", seal_fixture(&r, gds));
        assemble_json(&r, &id, &["--gds-file", &binding], true);
        let report = json_file(&r, "toa-run.json");
        let row = input(&report, "pad.gds");
        assert_eq!(row["status"], if locked { "locked" } else { "unlocked" });
        if !locked {
            assert_eq!(row["reason"], "no_sha256");
        }
        assemble_json(&r, &id, &["--gds-file", &binding, STRICT], locked);
    }
}

#[test]
fn external_netlist_coverage_tracks_original_bytes() {
    let r = fixture("", "", "");
    put(r.join("kit/top.sp"), ".include \"inner.sp\"\n");
    put(r.join("kit/inner.sp"), "* nested\n");
    run(&r, &["--netlist", "sch=kit/top.sp"], "");
    let report = json_file(&r, "toa-run.json");
    assert_eq!(input(&report, "top.sp")["reason"], "cli_file");
    assert_eq!(input(&report, "inner.sp")["reason"], "undeclared_secondary");
    assert_eq!(report["unlocked"].as_array().unwrap().len(), 1);
    put(r.join("kit/top.sp"), "* flat\n");
    run(&r, &["--netlist", "sch=kit/top.sp", "--copy-netlists"], "");
    assert_eq!(input(&json_file(&r, "toa-run.json"), "top.sp")["reason"], "cli_file");
}

#[test]
fn private_local_gds_and_unused_declarations_have_distinct_ledgers() {
    let public = format!("{START}load('./sub/read.lyk', 'Pad')\nExport = Pad\n");
    let helper = format!("{START}Pad=gds_file('../pad.gds')\n");
    let sha = toa_repo::rundir::sha256;
    let deps=format!("dependencies:\n  file:\n  - {{file: public.lyk, sha256: '{}'}}\n  - {{file: read.lyk, sha256: '{}'}}\n  - {{file: unused.txt, note: unused}}\n",sha(public.as_bytes()),sha(helper.as_bytes()));
    let r = fixture("uses: {kit: {file: public.lyk}}\n", &deps, "load('@kit/public.lyk','Export')");
    put(r.join("kit/public.lyk"), public);
    put(r.join("kit/sub/read.lyk"), helper);
    put(r.join("kit/pad.gds"), HEADER);
    put(r.join("kit/unused.txt"), "notes");
    lines(&r, &[("public.lyk", "kit/public.lyk"), ("unused.txt", "kit/unused.txt")]);
    run(&r, &[], "");
    let report = json_file(&r, "toa-run.json");
    assert_eq!(input(&report, "pad.gds")["reason"], "undeclared_secondary");
    assert_eq!(report["unlocked"][0]["file"], "unused.txt");
    assert!(!report["input_coverage"].to_string().contains("unused.txt"));
    let manifest = r.join(NAME).join("toa.yaml");
    put(
        &manifest,
        format!("{}  - {{file: pad.gds, sha256: '{}'}}\n", fs::read_to_string(&manifest).unwrap(), sha(HEADER)),
    );
    lines(&r, &[("public.lyk", "kit/public.lyk"), ("unused.txt", "kit/unused.txt"), ("pad.gds", "kit/pad.gds")]);
    let id = seal_fixture(&r, NAME);
    assemble_json(&r, &id, &[STRICT], true);
    assert_eq!(input(&json_file(&r, "toa-run.json"), "pad.gds")["status"], "locked");
}

#[test]
fn copied_declared_netlist_keeps_lock_and_policy_is_cli_only() {
    let bytes = "* locked\n";
    let deps = format!(
        "dependencies:\n  file:\n  - {{file: flat.sp, sha256: '{}'}}\n",
        toa_repo::rundir::sha256(bytes.as_bytes())
    );
    let r = fixture("", &deps, "");
    put(r.join("kit/flat.sp"), bytes);
    lines(&r, &[("flat.sp", "kit/flat.sp")]);
    put(r.join("bad.json"), r#"{"require_locked_inputs":true}"#);
    run(&r, &["--spec", "bad.json"], "require_locked_inputs");
    let id = seal_fixture(&r, NAME);
    assemble_json(&r, &id, &[STRICT, "--netlist", "sch=flat.sp", "--copy-netlists"], true);
    let report = json_file(&r, "toa-run.json");
    assert_eq!(input(&report, "flat.sp")["status"], "locked");
}

fn check_with_mounts(r: &Path, args: &[&str], code: i32) -> Vec<Value> {
    let o = Command::new(env!("CARGO_BIN_EXE_toa"))
        .current_dir(r)
        .args(["--json", "--offline", "--no-workspace"])
        .args(args)
        .output()
        .unwrap();
    let text = String::from_utf8(o.stdout).unwrap();
    assert_eq!(o.status.code(), Some(code), "{args:?}: {text} {:?}", o.stderr);
    let rows: Vec<Value> = text.lines().map(|s| serde_json::from_str(s).unwrap()).collect();
    if code == 0 {
        for skipped in rows.last().unwrap()["unchecked"].as_array().unwrap() {
            assert!(skipped.to_string().contains("laylark is not installed"), "{args:?}: {text}");
        }
        assert!(!rows.iter().any(|v| v["code"] == "E_LAYOUT"), "{text}");
    }
    rows
}

#[test]
fn external_mount_is_for_both_checkers_and_only_for_layouts() {
    let r = scratch::Scratch::new("toa-lay", "mount");
    let design = r.join(NAME);
    let manifest = "toa: 1\ntype: lay\ntitle: Design\nlicense: MIT\n";
    let header = "kind: laylark\nlanguage: laylark_0_2\n";
    let body = "uses: {tech: external}\ntechmap:\n  Impl: {abstract: false, source: {slot: tech, path: api.lyk}, bases: [BaseTech]}\nentries:\n  main.lyk:main: {tech: Impl}\n";
    put(design.join("toa.yaml"), manifest);
    put(design.join("lay.yaml"), format!("{header}{body}"));
    put(
        design.join("src/main.lyk"),
        format!("{START}load('@tech/api.lyk','Impl')\n@entry(tech=Impl, dbu=nm, grid=nm)\ndef main():\n    pass\n"),
    );
    let implementation = format!("{START}class Impl(BaseTech):\n    dbu=nm\n    grid=nm\n");
    put(r.join("kit/api.lyk"), &implementation);
    let top = seal_fixture(&r, NAME);
    let known = r.join("lay_draft-known");
    put(known.join("toa.yaml"), manifest);
    put(known.join("lay.yaml"), header);
    put(known.join("src/api.lyk"), &implementation);
    let kit = seal_fixture(&r, "lay_draft-known");
    check_with_mounts(&r, &["lay", "check", &top, "--mount", "tech=kit", "--mount", "unused=kit"], 0);
    check_with_mounts(&r, &["lay", "check", &top, "--mount", &format!("tech={kit}")], 0);
    let other = r.join("ifc_draft-port");
    put(other.join("toa.yaml"), "toa: 1\ntype: ifc\ntitle: Port\nlicense: MIT\n");
    put(other.join("ifc.yaml"), "module: port\npins:\n- {name: a, direction: in}\n");
    let hash = toa_repo::fs::verify_dir(&other).unwrap().hash.unwrap();
    let ifc = format!("ifc_{hash}");
    fs::rename(other, r.join(&ifc)).unwrap();
    check_with_mounts(&r, &["verify", "--types", "--mount", "tech=kit", &top, &ifc, &kit], 0);
    check_with_mounts(&r, &["verify", "--types", "--mount", "tech=kit", "."], 0);
    let facade = r.join("lay_draft-facade");
    put(facade.join("toa.yaml"), format!("{manifest}dependencies:\n  toa: [{kit}]\n"));
    put(facade.join("lay.yaml"), format!("{header}uses: {{base: {kit}}}\n"));
    put(facade.join("src/api.lyk"), format!("{START}load('@base/api.lyk', _impl='Impl')\nImpl = _impl\n"));
    let facade = seal_fixture(&r, "lay_draft-facade");
    check_with_mounts(&r, &["lay", "check", &top, "--mount", &format!("tech=./{facade}")], 0);
    check_with_mounts(&r, &["verify", "--mount", "tech=kit", &top], 2);
    for bad in ["bad", "=kit", "tech=", "workspace=kit", "tech=absent", "tech=kit=kit", "bad.slot=kit"] {
        check_with_mounts(&r, &["lay", "check", &top, "--mount", bad], 2);
        check_with_mounts(&r, &["verify", "--types", &top, "--mount", bad], 2);
    }
    check_with_mounts(&r, &["lay", "check", &top, "--mount", "tech=kit", "--mount", "tech=kit"], 2);
    put(r.join("kit/api.lyk"), format!("{START}class Impl:\n    pass\n"));
    check_with_mounts(&r, &["lay", "check", &top, "--mount", "tech=kit"], 1);
    put(design.join("toa.yaml"), format!("{manifest}dependencies:\n  toa: [{kit}]\n"));
    put(
        design.join("lay.yaml"),
        format!(
            "{header}{}",
            body.replace("tech: external", &format!("tech: {kit}")).replace("slot: tech", &format!("object: {kit}"))
        ),
    );
    let source = r.join(&top).join("src/main.lyk");
    put(design.join("src/main.lyk"), fs::read(source).unwrap());
    check_with_mounts(&r, &["lay", "check", NAME, "--mount", "tech=kit"], 0);
    put(r.join("bound/api.lyk"), &implementation);
    lines(&r, &[("api.lyk", "bound/api.lyk")]);
    put(design.join("toa.yaml"), format!("{manifest}dependencies:\n  file: [{{file: api.lyk}}]\n"));
    let private = body.replace("tech: external", "tech: {file: api.lyk}").replace("slot: tech, path:", "file:");
    put(design.join("lay.yaml"), format!("{header}{private}"));
    check_with_mounts(&r, &["lay", "check", NAME, "-w", "workspace.source.jsonl", "--mount", "tech=kit"], 0);
}

fn sealed_mini(r: &Path) -> String {
    let seal = |prefix: &str| {
        let dir = r.join(format!("{prefix}_draft-mini"));
        let id = format!("{prefix}_{}", toa_repo::fs::verify_dir(&dir).unwrap().hash.unwrap());
        fs::rename(dir, r.join(&id)).unwrap();
        id
    };
    put(r.join("ifc_draft-mini/toa.yaml"), "toa: 1\ntype: ifc\nlicense: MIT\ntitle: Mini\n");
    put(
        r.join("ifc_draft-mini/ifc.yaml"),
        "module: mini\npins:\n- {name: a, direction: in}\n- {name: b, direction: out}\n",
    );
    let ifc = seal("ifc");
    let ckt = r.join("ckt_draft-mini");
    put(ckt.join("toa.yaml"), format!("toa: 1\ntype: ckt\nlicense: MIT\ntitle: Mini\ndependencies:\n  toa: [{ifc}]\n"));
    put(ckt.join("ckt.yaml"), format!("ifc: {ifc}\nsubckt: mini\nform: ideal\nfiles:\n  netlist: [mini.sp]\n"));
    put(ckt.join("mini.sp"), "* mini\n.subckt mini a b\nr1 a b 1k\n.ends mini\n");
    seal("ckt")
}

#[test]
fn viewer_keeps_the_circuit_when_a_slot_or_file_is_unavailable() {
    for slot in [true, false] {
        let r = fixture("", "", "");
        let ckt = sealed_mini(&r);
        let d = r.join(NAME);
        let data = "* external\n";
        let lock = toa_repo::rundir::sha256(data.as_bytes());
        let (extra, uses, source, import, ext) = if slot {
            (String::new(), "uses: {pdk: external}\n", "slot: pdk, path: tech.lyk", "@pdk/tech.lyk", "")
        } else {
            (
                format!("  file: [{{file: ext.sp, sha256: '{lock}'}}]\n"),
                "",
                "self: tech.lyk",
                "./tech.lyk",
                ", aux: {file: ext.sp, format: spice}",
            )
        };
        put(
            d.join("toa.yaml"),
            format!("toa: 1\ntype: lay\ntitle: Design\nlicense: MIT\ndependencies:\n  toa: [{ckt}]\n{extra}"),
        );
        put(
            d.join("lay.yaml"),
            format!(
                "kind: laylark
language: laylark_0_2
{uses}techmap:
  Tech: {{abstract: false, source: {{{source}}}, bases: [BaseTech]}}
entries:
  main.lyk:main: {{tech: Tech, netlists: {{sch: {ckt}{ext}}}}}
"
            ),
        );
        put(
            d.join("src/main.lyk"),
            format!(
                "{START}load('{import}', 'Tech')
@entry(tech=Tech, dbu=0.001, grid=0.005, netlists={{'sch':'input.sp','aux':'extra.sp'}})
def main():
    pass
"
            ),
        );
        run(&r, &[], if slot { "E4-9" } else { "no file line" });
        let id = seal_fixture(&r, NAME);
        let target = r.join(&id);
        let handoff = |mode: &str, dir: &str, workspace: Option<&Path>| {
            toa_cli::handoff(&target, &r.join(dir), workspace, mode, None)
        };
        let result = handoff("config", "run", None).unwrap();
        assert_eq!(Path::new(result["run_dir"].as_str().unwrap()), r.join("run"));
        assert_eq!(Path::new(result["eval_config"].as_str().unwrap()), r.join("run/eval-config.json"));
        let cfg = json_file(&r, "eval-config.json");
        assert!(r.join("run/toa-run.json").is_file());
        assert!(cfg["roots"][&id]["mounts"].get("pdk").is_none());
        assert_eq!(cfg["netlist_map"]["sch"]["roots"], json!(["./netlists/nl-0001"]));
        assert!(cfg["netlist_map"].get("aux").is_none());
        let bytes = fs::read_to_string(r.join("run/netlists/nl-0001/input.sp")).unwrap();
        let include = bytes.split('"').nth(1).unwrap();
        let child = fs::read_to_string(r.join("run/netlists/nl-0001").join(include)).unwrap();
        assert!(child.contains("r1 a b 1k"));
        for mode in ["embed", "web", "mixed"] {
            let result = handoff(mode, mode, None).unwrap();
            let e = if mode == "embed" { &result["envelope"] } else { &result };
            assert_eq!(e["schema"], "laylark.workspace_envelope");
            assert_eq!(e["schema_version"], "0.1");
            let config: Value = serde_json::from_str(e["eval_config"].as_str().unwrap()).unwrap();
            assert!(config["roots"][&id]["mounts"].get("pdk").is_none());
            assert!(config["netlist_map"].get("aux").is_none());
            let dir = |key: &Value| &e["directories"][key.as_str().unwrap()];
            let root = dir(&config["roots"][&id]["path"]);
            let net = dir(&config["netlist_map"]["sch"]["roots"][0]);
            if mode == "mixed" {
                assert!(net["allow"]["input.sp"].is_object());
            } else {
                assert!(root["files"]["main.lyk"]["text"].as_str().unwrap().contains(import));
                assert_eq!(net["files"]["input.sp"]["text"], bytes);
                assert_eq!(net["files"][include]["text"], child);
            }
        }
        if !slot {
            let workspace = r.join("workspace.source.jsonl");
            put(&workspace, "{\"toa\":\"source/2\"}\n{\"file\":\"ext.sp\",\"path\":\"\"}\n");
            let empty = handoff("embed", "empty", Some(&workspace)).unwrap();
            let cfg: Value = serde_json::from_str(empty["envelope"]["eval_config"].as_str().unwrap()).unwrap();
            assert!(cfg["netlist_map"].get("aux").is_none());
            assert!(cfg["netlist_map"]["sch"].is_object());
            lines(&r, &[("ext.sp", "private/ext.sp")]);
            put(r.join("private/ext.sp"), "* wrong\n");
            for mode in ["config", "embed"] {
                let err = handoff(mode, &format!("wrong-{mode}"), Some(&workspace)).unwrap_err();
                assert!(err.contains("SHA-256"), "{err}");
            }
            put(r.join("private/ext.sp"), data);
            handoff("config", "mapped", Some(&workspace)).unwrap();
            let cfg: Value = serde_json::from_slice(&fs::read(r.join("mapped/eval-config.json")).unwrap()).unwrap();
            assert_eq!(cfg["netlist_map"]["aux"]["path"], "ext.sp");
        }
    }
}

#[test]
fn viewer_rejects_undeclared_slots() {
    let r = fixture("uses: {pdk: external}\n", "", "load('@undeclared/x.lyk','X')");
    for mode in ["config", "embed"] {
        let err = toa_cli::handoff(&r.join(NAME), &r.join(mode), None, mode, None).unwrap_err();
        assert!(err.contains("E4-9") && err.contains("undeclared"), "{err}");
    }
}

#[test]
fn viewer_config_skips_envelope_limits_but_cli_export_does_not() {
    let r = fixture("", "", "");
    put(r.join(NAME).join("src/large.gds"), vec![0; 8 * 1024 * 1024 + 1]);
    toa_cli::handoff(&r.join(NAME), &r.join("run"), None, "config", None).unwrap();
    assert!(r.join("run/eval-config.json").is_file());
    let o = Command::new(env!("CARGO_BIN_EXE_toa-lay"))
        .current_dir(&r)
        .args(["export", "run", "--mode", "embed", "--json"])
        .output()
        .unwrap();
    let msg = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert!(!o.status.success() && msg.contains("large.gds") && msg.contains("at most"), "{msg}");
}
