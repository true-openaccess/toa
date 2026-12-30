//! The type tools that assemble and write records (docs/toa-commands.md 4.2 to 4.4), on a small
//! library of drafts: `toa-tpl tests` and `assemble` (only for debugging, and official with `-k`),
//! `toa-ckt assemble`, `toa-evd new`, `assemble` and `compare`. No simulator runs (4.5): where a
//! run's results are needed, the test writes what a run would. No material of any process is
//! used: the devices and models are made up.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

const IFC: &str = "toa: 1
type: ifc
license: MIT
title: A buffer\n";
const IFC_YAML: &str = "module: buf
pins:
- {name: a, direction: in}
- {name: z, direction: out}
- {name: vdd, kind: supply}
- {name: vss, kind: ground}\n";

/// A stage the buffer uses twice, whose subcircuit `inv` clashes with one of the buffer's; it
/// lists a device definition file.
const CORE: &str = "toa: 1
type: ckt
license: MIT
title: An ideal stage
dependencies:
  toa:
  - ifc_draft-buf
  file:
  - {file: devices.scs, match: [made-up devices]}\n";
const CORE_YAML: &str = "ifc: ifc_draft-buf
subckt: inv
form: ideal
files:
  netlist: [core.scs]\n";
const CORE_SCS: &str = "subckt inv (a z vdd vss)
  e0 (z vss a vss) vcvs gain=1
ends inv\n";

const BUF: &str = "toa: 1
type: ckt
license: MIT
title: A buffer of two stages
dependencies:
  toa:
  - ifc_draft-buf
  - ckt_draft-core\n";
const BUF_YAML: &str = "ifc: ifc_draft-buf
subckt: buf
form: composition
uses:
  stage: ckt_draft-core
files:
  netlist: [buf.scs]\n";
const BUF_SCS: &str = "include \"parts/inv.scs\"
subckt buf (a z vdd vss)
  x1 (a m vdd vss) stage
  x2 (m z vdd vss) stage
  xk (m) inv
ends buf\n";
const BUF_INV: &str = "subckt inv (q)
  r0 (q 0) resistor r=1
ends inv\n";

const TBN: &str = "toa: 1
type: tbn
license: MIT
title: Gain of a buffer
dependencies:
  toa:
  - ifc_draft-buf\n";
const TBN_YAML: &str = "ifc: ifc_draft-buf
socket: dut_block
probes:
- {name: mid, description: The node between the stages}
files:
  netlist: [tb.scs]
simulators:
- {name: spectre, flags: ['+aps']}
analyze: {entry: analyze.py, python: '>=3.6', results: psfascii}
metrics:
- {id: gain, unit: '1', better: higher, tolerance: {rel: 1.0e-2}}
parameters:
  vdd: {unit: V, description: Supply, default: 1.8}
  vin: {unit: V, description: Input}
options:
  temp: {description: Temperature, default: 27}\n";
const TB_SCS: &str = "simulator lang=spectre
v0 (vdd 0) vsource dc=vdd
v1 (in 0) vsource dc=vin
I0 (in out vdd 0) dut_block
dc1 dc
save out I0.mid\n";
const ANALYZE: &str = "import sys\nprint(sys.argv)\n";

const TPL: &str = "toa: 1
type: tpl
license: MIT
title: Buffer gain
dependencies:
  toa:
  - tbn_draft-gain
  - ckt_draft-buf
  file:
  - {file: models.scs, match: [fake models]}\n";
const TPL_YAML: &str = "configs:
  gain:
    tbn: tbn_draft-gain
    dut: ckt_draft-buf
    probes: {mid: m}
    parameters: {vin: 9.0e-1}
  tt: {models: [{file: models.scs, section: tt}]}
  hot: {options: {temp: 125}}
  mc3: {statistics: {method: mismatch, sampling: lds, points: 3, seed: 7}}
tests:
- [gain, tt, hot]
- [gain, tt, mc3]\n";

fn write(p: &Path, t: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, t.as_bytes()).unwrap();
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

#[path = "../../../tests/scratch.rs"]
mod scratch;

fn temp(label: &str) -> scratch::Scratch {
    scratch::Scratch::new("toa-cli-runs", label)
}

fn link_dir(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    assert!(Command::new("cmd.exe").args(["/C", "mklink", "/J"]).arg(link).arg(target).status().unwrap().success());
}

fn text(o: &Output) -> String {
    format!("{}\n{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

struct Lib {
    root: scratch::Scratch,
    lib: PathBuf,
}

/// The drafts in one directory, as a designer keeps them before sealing; the models and the
/// workspace list of "this machine", with its file lines.
fn library(label: &str) -> Lib {
    let root = temp(label);
    let lib = root.join("lib");
    let d = |n: &str| lib.join(n);
    write(&d("ifc_draft-buf/toa.yaml"), IFC);
    write(&d("ifc_draft-buf/ifc.yaml"), IFC_YAML);
    write(&d("ckt_draft-core/toa.yaml"), CORE);
    write(&d("ckt_draft-core/ckt.yaml"), CORE_YAML);
    write(&d("ckt_draft-core/core.scs"), CORE_SCS);
    write(&d("ckt_draft-buf/toa.yaml"), BUF);
    write(&d("ckt_draft-buf/ckt.yaml"), BUF_YAML);
    write(&d("ckt_draft-buf/buf.scs"), BUF_SCS);
    write(&d("ckt_draft-buf/parts/inv.scs"), BUF_INV);
    write(&d("tbn_draft-gain/toa.yaml"), TBN);
    write(&d("tbn_draft-gain/tbn.yaml"), TBN_YAML);
    write(&d("tbn_draft-gain/tb.scs"), TB_SCS);
    write(&d("tbn_draft-gain/analyze.py"), ANALYZE);
    write(&d("tpl_draft-plan/toa.yaml"), TPL);
    write(&d("tpl_draft-plan/tpl.yaml"), TPL_YAML);
    let machine = root.join("machine");
    write(&machine.join("models.scs"), "// fake models\nlibrary fake\nsection tt\nendsection tt\nendlibrary fake\n");
    write(&machine.join("devices.scs"), "// made-up devices\n");
    write(&lib.join("library.source.jsonl"), "{\"toa\": \"source/2\"}\n");
    write(
        &root.join("workspace.source.jsonl"),
        "{\"toa\": \"source/2\"}\n{\"include\": \"library.source.jsonl\", \"sources\": [{\"local\": \"lib\"}]}\n\
         {\"file\": \"models.scs\", \"path\": \"machine/models.scs\"}\n{\"file\": \"devices.scs\", \"path\": \"machine/devices.scs\"}\n",
    );
    Lib { root, lib }
}

fn tool(lib: &Lib, exe: &str, args: &[&str]) -> Output {
    Command::new(exe).args(args).current_dir(&lib.root).env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap()
}

fn tpl(lib: &Lib, args: &[&str]) -> Output {
    tool(lib, env!("CARGO_BIN_EXE_toa-tpl"), args)
}

fn evd(lib: &Lib, args: &[&str]) -> Output {
    tool(lib, env!("CARGO_BIN_EXE_toa-evd"), args)
}

fn toa(lib: &Lib, args: &[&str]) -> Output {
    tool(lib, env!("CARGO_BIN_EXE_toa"), args)
}

/// The JSON Lines of `--json`.
fn records(o: &Output) -> Vec<Value> {
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("not JSON: {l}: {e}")))
        .collect()
}

fn of_kind(lines: &[Value], kind: &str) -> Vec<Value> {
    lines.iter().filter(|l| l["kind"] == kind).cloned().collect()
}

fn handoff(dir: &Path) -> Value {
    serde_json::from_str(&read(&dir.join("toa-run.json"))).unwrap()
}

/// The one directory under `dir` whose name starts with `prefix`.
fn one(dir: &Path, prefix: &str) -> PathBuf {
    let v: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().unwrap().to_string_lossy().to_string();
            p.is_dir() && n.starts_with(prefix) && (prefix.contains("draft") || !n.contains("_draft-"))
        })
        .collect();
    assert_eq!(v.len(), 1, "{prefix} in {}: {v:?}", dir.display());
    v[0].clone()
}

#[test]
fn appending_plans_keeps_their_distinct_model_paths() {
    let lib = library("append-models");
    write(&lib.lib.join("tpl_draft-other/toa.yaml"), &TPL.replace("Buffer gain", "Other gain"));
    write(&lib.lib.join("tpl_draft-other/tpl.yaml"), TPL_YAML);
    let run = |args: &[&str]| {
        let o = toa(&lib, args);
        assert!(o.status.success(), "{args:?}: {}", text(&o));
    };
    run(&["seal", "lib"]);
    let mut plans = Vec::new();
    let mut original = read(&lib.root.join("workspace.source.jsonl")).lines().take(2).collect::<Vec<_>>().join("\n");
    for entry in std::fs::read_dir(&lib.lib).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() && path.file_name().unwrap().to_string_lossy().starts_with("tpl_") {
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            let model = if read(&path.join("toa.yaml")).contains("Other gain") { "b.scs" } else { "a.scs" };
            write(&lib.root.join(model), &format!("// fake models {model}\n"));
            write!(original, "\n{}", serde_json::json!({"file":"models.scs","object":[name],"path":model})).unwrap();
            plans.push((format!("lib/{name}"), model));
        }
    }
    plans.sort_by_key(|p| p.1);
    assert_eq!(plans.len(), 2);
    write(&lib.root.join("original.source.jsonl"), &original);
    let append = |args: &[&str]| {
        let mut cmd = vec!["--offline", "--no-workspace", "-w", "original.source.jsonl", "source", "-dc"];
        cmd.extend_from_slice(args);
        run(&cmd);
    };
    let (a, b) = (&plans[0].0, &plans[1].0);
    append(&[a, b, "-o", "both.source.jsonl"]);
    let step = lib.root.join("step.source.jsonl");
    append(&[a, "-o", "step.source.jsonl"]);
    let first = read(&step);
    append(&[b, "-o", "step.source.jsonl"]);
    let second = read(&step);
    assert!(second.starts_with(&first));
    for list in ["original", "both", "step"] {
        for (plan, model) in plans.iter().rev() {
            let out = format!("{list}-{model}");
            run(&[
                "--offline",
                "--no-workspace",
                "-w",
                &format!("{list}.source.jsonl"),
                "tpl",
                "assemble",
                plan,
                "-t",
                "gain/tt/hot",
                "-o",
                &out,
            ]);
            let input = read(&lib.root.join(out).join("input.scs"));
            assert!(input.contains(&format!("/{model}\" section=tt")), "{list}: {input}");
        }
    }
    append(&[b, "-o", "step.source.jsonl"]);
    append(&[a, b, "-o", "step.source.jsonl"]);
    assert_eq!(read(&step), second);
}

#[test]
fn the_tests_of_a_plan() {
    let lib = library("tests");
    let o = tpl(&lib, &["tests", "lib/tpl_draft-plan", "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let ts = of_kind(&records(&o), "test");
    assert_eq!(ts.len(), 2);
    assert_eq!(ts[0]["name"], "gain/tt/hot");
    assert_eq!(ts[0]["inputs"]["dut"], serde_json::json!({"value": "ckt_draft-buf", "from": "gain"}));
    assert_eq!(ts[0]["inputs"]["options"]["temp"], serde_json::json!({"value": 125, "from": "hot"}));
    assert_eq!(ts[0]["inputs"]["models"]["from"], "tt");
    assert_eq!(ts[1]["inputs"]["statistics"]["seed"]["from"], "mc3");
}

/// A hash-correct object can come from a tool that knows more fields than this one (3.2.4).
#[test]
fn assembly_reads_sealed_fields_like_verify() {
    fn sealed(lib: &Lib, prefix: &str, files: &[(&str, &str)]) -> String {
        let bytes: Vec<_> = files.iter().map(|(path, text)| (*path, text.as_bytes())).collect();
        let hash = toa_core::hash::hash_files(toa_core::hash::Algorithm::Sha1, &bytes).unwrap();
        let name = format!("{prefix}_{hash}");
        for (path, text) in files {
            write(&lib.lib.join(&name).join(path), text);
        }
        name
    }

    let lib = library("future-fields");
    for invalid in [false, true] {
        let ifc_yaml =
            if invalid { IFC_YAML.replace("direction: in", "direction: 1") } else { format!("{IFC_YAML}future: 1\n") };
        let ifc = sealed(&lib, "ifc", &[("toa.yaml", IFC), ("ifc.yaml", &ifc_yaml)]);
        let replace_ifc = |s: &str| s.replace("ifc_draft-buf", &ifc);
        for (path, s) in [
            ("ckt_draft-buf/toa.yaml", BUF),
            ("ckt_draft-buf/ckt.yaml", BUF_YAML),
            ("ckt_draft-core/toa.yaml", CORE),
            ("ckt_draft-core/ckt.yaml", CORE_YAML),
        ] {
            write(&lib.lib.join(path), &replace_ifc(s));
        }
        let tbn_manifest = replace_ifc(TBN);
        let tbn_yaml = format!("{}future: 1\n", replace_ifc(TBN_YAML));
        let tbn = sealed(
            &lib,
            "tbn",
            &[("toa.yaml", &tbn_manifest), ("tbn.yaml", &tbn_yaml), ("tb.scs", TB_SCS), ("analyze.py", ANALYZE)],
        );
        for (path, s) in [("toa.yaml", TPL), ("tpl.yaml", TPL_YAML)] {
            write(&lib.lib.join("tpl_draft-plan").join(path), &s.replace("tbn_draft-gain", &tbn));
        }
        let verified = toa(&lib, &["verify", "--types", &format!("lib/{ifc}"), &format!("lib/{tbn}")]);
        assert_eq!(verified.status.code(), Some(i32::from(invalid)), "{}", text(&verified));
        for o in [
            tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-n"]),
            tool(&lib, env!("CARGO_BIN_EXE_toa-ckt"), &["assemble", "lib/ckt_draft-buf", "-n"]),
        ] {
            assert_eq!(o.status.code(), Some(i32::from(invalid)), "{}", text(&o));
            if invalid {
                assert!(text(&o).contains("E_RUN_FIELD") && text(&o).contains("direction"), "{}", text(&o));
            }
        }
    }
}

#[test]
fn a_parameter_declaration_can_end_in_a_backslash() {
    let lib = library("trailing-parameter-backslash");
    for decl in [".param extra=1 \\", ".params extra=1 \\"] {
        let tb = format!("{TB_SCS}\nsimulator lang=spice\n{decl}\n");
        write(&lib.lib.join("tbn_draft-gain/tb.scs"), &tb);
        let o = tool(&lib, env!("CARGO_BIN_EXE_toa-tbn"), &["check", "lib/tbn_draft-gain"]);
        assert!(matches!(o.status.code(), Some(0 | 1)), "{}", text(&o));
    }
    let tb = format!("{TB_SCS}\nparameters extra=1 \\\\\n");
    write(&lib.lib.join("tbn_draft-gain/tb.scs"), &tb);
    let o = tool(&lib, env!("CARGO_BIN_EXE_toa-tbn"), &["check", "lib/tbn_draft-gain"]);
    assert!(matches!(o.status.code(), Some(0 | 1)), "{}", text(&o));
}

#[test]
fn options_must_keep_a_single_value() {
    let lib = library("netlist-option-value");
    for value in ["1 // extra", "1 2", "1//extra", "x/*y", "x\u{2003}y"] {
        write(&lib.lib.join("tpl_draft-plan/tpl.yaml"), &TPL_YAML.replace("temp: 125", &format!("temp: '{value}'")));
        let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-n"]);
        assert_eq!(o.status.code(), Some(1), "{value}: {}", text(&o));
        let said = text(&o);
        assert!(said.contains("E_RUN_INPUT") || said.contains("E_TYPE_FIELD"), "{said}");
    }
}

#[test]
fn mc_analyses_are_consecutive_and_at_the_entry_top_level() {
    let lib = library("mc-analyses");
    let at = lib.lib.join("tbn_draft-gain/tb.scs");
    let no_analysis = TB_SCS.replace("dc1 dc", "// dc1 dc");
    for tb in [
        format!("{TB_SCS}ac1 ac start=1 stop=2\n"),
        format!("include \"extra.scs\"\n{TB_SCS}"),
        no_analysis.clone(),
        format!("{TB_SCS}subckt child (a b)\nac1 ac start=1 stop=2\nends child\n"),
    ] {
        write(&lib.lib.join("tbn_draft-gain/extra.scs"), "ac1 ac start=1 stop=2\n");
        write(&at, &tb);
        let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/mc3", "--mode", "batch", "-n"]);
        assert_eq!(o.status.code(), Some(1), "{}", text(&o));
        assert!(text(&o).contains("analys"), "{}", text(&o));
    }
    let refused = |out: &str| {
        let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/mc3", "--mode", "batch", "-o", out]);
        assert_eq!(o.status.code(), Some(1), "{out}: {}", text(&o));
        assert!(text(&o).contains("analys"), "{out}: {}", text(&o));
        assert!(!lib.root.join(out).exists());
    };
    // A top-level sweep may contain analyses, but an altergroup inside it may not.
    write(&at, &format!("{no_analysis}sw1 sweep param=vin values=[0 1] {{\n  settings altergroup {{\n    ac1 ac start=1 stop=2\n  }}\n}}\n"));
    refused("altergroup");

    // Check includes recursively, even when they are not listed in files.netlist.
    write(&at, &format!("include \"extra.scs\"\n{TB_SCS}"));
    write(&lib.lib.join("tbn_draft-gain/extra.scs"), "include \"deep.scs\"\n");
    let deep = lib.lib.join("tbn_draft-gain/deep.scs");
    write(&deep, "ac1 ac start=1 stop=2\n");
    refused("deep-include");

    write(&at, &format!("include \"extra.sp\"\n{TB_SCS}"));
    write(&lib.lib.join("tbn_draft-gain/extra.sp"), "* an included netlist\n.ac dec 1 1 2\n");
    refused("spice-include");

    // The circuit files are netlists of this run too, including their own includes.
    write(&at, TB_SCS);
    let dut_include = lib.lib.join("ckt_draft-buf/parts/inv.scs");
    write(&dut_include, &format!("{BUF_INV}\nac1 ac start=1 stop=2\n"));
    refused("circuit-include");
    write(&dut_include, BUF_INV);
    let sweep = "sw1 sweep param=vin values=[0 1] {\n  ac1 ac start=1 stop=2\n}\n";
    write(&at, &format!("{no_analysis}\n{sweep}// comments and blank lines may separate analyses\n\ndc2 dc\n"));
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/mc3", "--mode", "batch", "-o", "sweep-run"]);
    assert!(o.status.success(), "{}", text(&o));
}

#[cfg(unix)]
#[test]
fn assembly_preserves_a_backslash_in_a_directory_name() {
    let mut lib = library("path-with-backslash");
    let named = r"lib\literal";
    let moved = lib.root.join(named);
    std::fs::rename(&lib.lib, &moved).unwrap();
    lib.lib = moved;
    let workspace = lib.root.join("workspace.source.jsonl");
    write(
        &workspace,
        &read(&workspace).replace(r#""local": "lib""#, &format!(r#""local": {}"#, serde_json::json!(named))),
    );
    let plan = format!("{named}/tpl_draft-plan");
    let out = r"out\literal";
    let o = tpl(&lib, &["assemble", &plan, "-t", "gain/tt/hot", "-o", out]);
    assert!(o.status.success(), "{}", text(&o));
    let input = read(&lib.root.join(out).join("input.scs"));
    assert!(input.contains(r"out\literal/src/"), "{input}");
    assert!(handoff(&lib.root.join(out))["objects"]
        .as_array()
        .unwrap()
        .iter()
        .all(|o| o["path"].as_str().unwrap().contains(r"lib\literal/")));
}

#[test]
fn a_declared_probe_need_not_appear_in_a_netlist() {
    let lib = library("declared-probe");
    write(&lib.lib.join("tbn_draft-gain/tb.scs"), &TB_SCS.replace(" I0.mid", ""));
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-k", "-o", "run"]);
    assert!(o.status.success(), "{}", text(&o));
    let run = lib.root.join("run");
    let h = handoff(&run);
    assert_eq!(h["conditions"]["probe_nets"], serde_json::json!({"mid": "m"}));
    assert_eq!(h["conditions"]["probes"], serde_json::json!([]));
    let o = evd(&lib, &["new", "run"]);
    assert!(o.status.success(), "{}", text(&o));
}

#[test]
fn reassembly_validates_all_directories_before_changing_any() {
    let lib = library("reassembly-batch");
    let run = || tpl(&lib, &["assemble", "lib/tpl_draft-plan", "--mode", "batch"]);
    let o = run();
    assert!(o.status.success(), "{}", text(&o));
    let a = lib.root.join("toa-runs/buffer-gain/gain-tt-hot/debug");
    let b = lib.root.join("toa-runs/buffer-gain/gain-tt-mc3/debug");
    let saved = read(&a.join("toa-run.json"));
    let src = one(&a.join("src"), "tbn-").join("tb.scs");
    let prior = read(&src);
    write(&b.join("input.scs"), "the user's version\n");
    let o = run();
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("changed since it was assembled"), "{}", text(&o));
    assert_eq!(read(&b.join("input.scs")), "the user's version\n");
    assert_eq!(read(&a.join("toa-run.json")), saved);
    assert_eq!(read(&src), prior);
}

#[test]
fn old_run_paths_cannot_follow_directory_links() {
    let lib = library("old-run-link");
    let assemble = || tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-o", "out"]);
    let first = assemble();
    assert!(first.status.success(), "{}", text(&first));
    let run = lib.root.join("out");
    let outside = lib.root.join("other");
    let bytes = "a file next to the run\n";
    write(&outside.join("owned.txt"), bytes);
    let linked = run.join("linked");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &linked).unwrap();
    #[cfg(windows)]
    {
        let o = Command::new("cmd.exe").args(["/C", "mklink", "/J"]).arg(&linked).arg(&outside).output().unwrap();
        assert!(o.status.success(), "{}", text(&o));
    }
    let mut h = handoff(&run);
    h["written"].as_array_mut().unwrap().push(serde_json::json!({
        "path": "linked/owned.txt", "sha256": toa_repo::rundir::sha256(bytes.as_bytes()),
    }));
    write(&run.join("toa-run.json"), &h.to_string());
    let o = assemble();
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("not a real directory"), "{}", text(&o));
    assert_eq!(read(&outside.join("owned.txt")), bytes);
}

#[test]
fn rnl_cannot_read_host_files_from_an_object_request() {
    if toa_repo::tools::Tools::from_env().rnl_available().is_err() {
        return;
    }
    let lib = library("rnl-memory");
    let symbol = lib.lib.join("ifc_draft-buf/symbol.rnl");
    let marker = "outside_content_marker";
    write(&lib.lib.join("outside.rnl"), &format!("@RNL(type=\"header\") {{ @VERSION(\"0.4\"); @PACKAGE(name=\"outside\", version=\"0.4\"); @{marker}(); }}\n"));
    let header = r#"@VERSION("0.4"); @PACKAGE(name="buf-sym", version="0.4");"#;
    let outside_abs = lib.lib.join("outside.rnl").to_string_lossy().replace('\\', "/");
    for import in [
        r#"@USE-PACKAGE(name="outside", version="0.4", path="../outside.rnl");"#.to_owned(),
        format!(r#"@USE-PACKAGE(name="outside", version="0.4", path="{outside_abs}");"#),
        r#"@USE-PACKAGE(name="outside", /* package comment */ path="../outside.rnl");"#.to_owned(),
        "@USE-PACKAGE(name=\"outside\",\npath=\"../outside.rnl\");".to_owned(),
        r#"@USE-PACKAGE(name="bad\"name", path="../outside.rnl");"#.to_owned(),
        r#"@USE-PACKAGE(name=("outside"), path="../outside.rnl");"#.to_owned(),
        r#"@USE-PACKAGE(name="inner", path="inner.rnl");"#.to_owned(),
    ] {
        write(&symbol, &format!("@RNL(type=\"header\") {{ {header} {import} }}\n"));
        write(&lib.lib.join("ifc_draft-buf/inner.rnl"), "@RNL(type=\"header\") { @VERSION(\"0.4\"); @PACKAGE(name=\"inner\", version=\"0.4\"); @USE-PACKAGE(name=\"outside\", path=\"../outside.rnl\"); }\n");
        let o = tool(&lib, env!("CARGO_BIN_EXE_toa-ifc"), &["check", "lib/ifc_draft-buf", "--json"]);
        assert_eq!(o.status.code(), Some(1), "{import}: {}", text(&o));
        assert!(text(&o).contains("E_IFC_RNL"), "{import}: {}", text(&o));
        assert!(!text(&o).contains(marker), "{import}: {}", text(&o));
    }
}

#[test]
fn drafts_are_assembled_for_debugging() {
    let lib = library("debug");
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let lines = records(&o);
    let a = &of_kind(&lines, "assembled")[0];
    assert_eq!(a["dir"], "toa-runs/buffer-gain/gain-tt-hot/debug");
    let out = lib.root.join("toa-runs/buffer-gain/gain-tt-hot/debug");
    let top = read(&out.join("input.scs"));
    let l: Vec<&str> = top.lines().collect();
    assert_eq!(l[0], "simulator lang=spectre");
    assert!(l[1].starts_with("include \"") && l[1].ends_with("/machine/models.scs\" section=tt"), "{top}");
    // a rewritten copy by its full path in the run directory, as the vectors of 7.6 write it
    assert!(
        l[2].starts_with("include \"") && l[2].contains("/debug/src/ckt-") && l[2].ends_with("/buf.scs\""),
        "{top}"
    );
    assert_eq!(l[4], "subckt dut_block (p1 p2 p3 p4)");
    assert_eq!(l[5], "toa_dut (p1 p2 p3 p4) buf");
    assert!(l[7].starts_with("include \"") && l[7].contains("/debug/src/tbn-") && l[7].ends_with("/tb.scs\""), "{top}");
    assert_eq!(l[8], "parameters vdd=1.8 vin=9.0e-1");
    assert_eq!(l[9], "toaConditions options temp=125");
    let tb = read(&one(&out.join("src"), "tbn-").join("tb.scs"));
    assert!(tb.contains("save out I0.toa_dut.m\n"), "{tb}");
    // the handoff (4.3)
    let h = handoff(&out);
    assert_eq!(h, a["run"], "one record, the handoff in run (4.4)");
    assert!(of_kind(&lines, "run").is_empty());
    assert_eq!(h["toa"], "run/1");
    assert_eq!(h["kind"], "debug");
    assert_eq!(h["test"], "gain/tt/hot");
    assert!(h["plan"].as_str().unwrap().starts_with("tpl_") && !h["plan"].as_str().unwrap().contains("draft"));
    assert!(h["inputs"]["dut"].as_str().unwrap().starts_with("ckt_"), "the names sealing them now would give");
    assert_eq!(h["simulator"]["name"], "spectre");
    assert_eq!(h["simulator"]["flags"][0], "+aps");
    assert_eq!(h["conditions"]["probes"][0], serde_json::json!({"name": "mid", "net": "m", "path": "I0.toa_dut.m"}));
    // conditions.json as 14.3 writes it, to copy as it is: the probes a map, no paths of this machine
    let cj = &h["conditions_json"];
    assert_eq!(cj["probes"], serde_json::json!({"I0.mid": "I0.toa_dut.m"}));
    assert_eq!(cj["conditions"]["models"], serde_json::json!([{"file": "models.scs", "section": "tt"}]));
    assert_eq!(cj["conditions"]["options"]["temp"], 125);
    assert!(cj.get("sample").is_none());
    assert_eq!(h["conditions"]["models"][0]["section"], "tt");
    assert_eq!(h["conditions"]["models"][0]["sha256"].as_str().unwrap().len(), 64);
    assert_eq!(h["declared_files"][0]["file"], "models.scs");
    assert!(h["analysis"]["entry"].as_str().unwrap().ends_with("tbn_draft-gain/analyze.py"));
    // the device definition file is only listed, matched to this machine; never included
    let co = h["check_only"].as_array().unwrap();
    assert!(co.iter().any(|c| c["what"] == "device" && c["path"].as_str().unwrap().ends_with("machine/devices.scs")));
    assert!(!top.contains("devices.scs"), "{top}");
    let files = h["files"].as_array().unwrap();
    assert!(files.iter().any(|f| f["file"] == "parts/inv.scs" && f["rewritten"] == true), "{files:?}");
    let written: Vec<&str> = h["written"].as_array().unwrap().iter().map(|w| w["path"].as_str().unwrap()).collect();
    assert_eq!(written[0], "input.scs");
    assert_eq!(written.len(), 5, "the top, buf.scs and parts/inv.scs, core.scs, tb.scs: {written:?}");
    // assembled again: the files of the last time cleared; not with results there
    write(&out.join("src/stale.txt"), "x");
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("assembled again"), "{}", text(&o));
    assert!(out.join("src/stale.txt").is_file(), "only its own files are cleared");
    write(&out.join("results/dc.dc"), "1.0\n");
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("holds results"), "{}", text(&o));
    // no record of a debugging run
    let o = evd(&lib, &["new", "toa-runs/buffer-gain/gain-tt-hot/debug"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o).contains("toa-tpl assemble -k"), "{}", text(&o));
    // the drafts are not changed, and no object was made
    assert_eq!(read(&lib.lib.join("ckt_draft-buf/buf.scs")), BUF_SCS);
    assert!(!lib.lib.read_dir().unwrap().flatten().any(|e| {
        let n = e.file_name().to_string_lossy().to_string();
        n.starts_with("ckt_") && !n.contains("draft")
    }));
    // -n: nothing written
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-o", "elsewhere", "-n"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("would assemble"), "{}", text(&o));
    assert!(!lib.root.join("elsewhere").exists());
}

#[test]
fn an_official_run_and_its_record() {
    let lib = library("official");
    let runs = lib.root.join("toa-runs");
    std::fs::create_dir(&runs).unwrap();
    link_dir(&runs, &lib.root.join("runs-alias"));
    let via_alias = "runs-alias/buffer-gain/gain-tt-hot/run-1";
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-k", "-o", via_alias, "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let lines = records(&o);
    let frozen = of_kind(&lines, "frozen");
    assert!(frozen.iter().any(|f| f["draft"] == "tpl_draft-plan"), "{lines:?}");
    let run = runs.join("buffer-gain").join("gain-tt-hot").join("run-1");
    let h = handoff(&run);
    assert_eq!(h["kind"], "run");
    let tpl_obj = one(&lib.lib, "tpl_");
    assert_eq!(h["plan"], tpl_obj.file_name().unwrap().to_string_lossy().as_ref());
    assert_eq!(h["frozen"]["ckt_draft-buf"], h["inputs"]["dut"]);
    // freezing writes the readable name the type tool suggests, as sealing does (5.2)
    let tpl_list = read(&lib.lib.join(format!("{}.source.jsonl", tpl_obj.file_name().unwrap().to_string_lossy())));
    assert!(tpl_list.contains("\"label\": \"buf/plan.g1\""), "{tpl_list}");
    // a second official run goes into the next directory; an official run never into one in use
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-k"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(lib.root.join("toa-runs/buffer-gain/gain-tt-hot/run-2").is_dir());
    let o = tpl(
        &lib,
        &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-k", "-o", "toa-runs/buffer-gain/gain-tt-hot/run-1"],
    );
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o).contains("only assembled into a new directory"), "{}", text(&o));
    // The run itself must be real even though its parent can be reached through an alias.
    link_dir(&run, &lib.root.join("run-alias"));
    let o = evd(&lib, &["new", "run-alias", "--json"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("not a real directory"), "{}", text(&o));
    // The record's draft is outside the run directory.
    let o = evd(&lib, &["new", via_alias, "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let r = &of_kind(&records(&o), "record")[0];
    assert_eq!(r["draft"], "evd_draft-plan-gain-tt-hot");
    // the plan is not among the objects of the handoff: found as 2.4 finds it, so the draft is
    // checked against its test (Virtuoso line 19.8 item 2)
    let diags = of_kind(&records(&o), "diag");
    assert!(diags.iter().all(|d| d["code"] != "W_EVD_TEST"), "{diags:?}");
    let fill: Vec<&str> = r["fill"].as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect();
    assert!(fill.contains(&"environment/simulator/version") && fill.contains(&"environment/simulator/command"));
    assert!(fill.contains(&"metrics/gain"), "{fill:?}");
    let rec = lib.root.join("evd_draft-plan-gain-tt-hot");
    let y = read(&rec.join("evd.yaml"));
    assert!(y.contains("test: gain/tt/hot") && y.contains("probes: {mid: m}"), "{y}");
    assert!(y.contains("  parameters: {vdd: 1.8, vin: 9.0e-1}") && y.contains("  options: {temp: 125}"), "{y}");
    assert!(!y.contains("_draft-"), "the record names objects only: {y}");
    let m = read(&rec.join("toa.yaml"));
    assert!(m.contains("- {file: models.scs, match: [fake models]}"), "{m}");
    assert!(m.contains(&format!("references:\n  toa:\n  - {}", h["plan"].as_str().unwrap())), "{m}");
    // a second draft of the same run gets a name of its own
    let o = evd(&lib, &["new", "toa-runs/buffer-gain/gain-tt-hot/run-1"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(lib.root.join("evd_draft-plan-gain-tt-hot-2").is_dir());
    // a file of the run changed after assembling: refused
    let top = lib.root.join("toa-runs/buffer-gain/gain-tt-hot/run-2/input.scs");
    write(&top, &(read(&top) + "// changed\n"));
    let o = evd(&lib, &["new", "toa-runs/buffer-gain/gain-tt-hot/run-2"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o).contains("changed since it was assembled"), "{}", text(&o));
    // filled in as the run gave it, with its evidence: it seals
    let filled = y
        .replace("version: TOA-FILL-IN", "version: '99.1'")
        .replace("command: TOA-FILL-IN", "command: spectre input.scs +aps -format psfascii -raw results")
        .replace("gain: TOA-FILL-IN", "gain: 1.0")
        .replace("- {path: TOA-FILL-IN, format: TOA-FILL-IN}", "- {path: evidence/point.csv, format: table}");
    write(&rec.join("evd.yaml"), &filled);
    write(&rec.join("evidence/point.csv"), "vin,out\n0.9,0.9\n");
    // A normal simulation may retain evidence named samples.csv.
    write(&rec.join("evidence/samples.csv"), "an incidental simulation artifact\n");
    let o = toa(&lib, &["seal", "evd_draft-plan-gain-tt-hot"]);
    assert!(o.status.success(), "{}", text(&o));
    let first = one(&lib.root, "evd_");
    // run again from the record: its inputs as written, an official run
    let o = evd(&lib, &["assemble", &first.to_string_lossy(), "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let a = &of_kind(&records(&o), "assembled")[0];
    let again = lib.root.join(a["dir"].as_str().unwrap());
    let h2 = handoff(&again);
    assert_eq!(h2["kind"], "run");
    assert_eq!(h2["record"], first.file_name().unwrap().to_string_lossy().as_ref());
    assert_eq!(h2["inputs"], h["inputs"]);
    // the same, but for where each run directory is
    let in_run = |d: &Path| {
        let abs = std::path::absolute(d).unwrap().to_string_lossy().replace('\\', "/");
        read(&d.join("input.scs")).replace(&abs, "<run>")
    };
    assert_eq!(in_run(&again), in_run(&lib.root.join(via_alias)));
    // a second record with another gain: compared, they differ
    let o = evd(&lib, &["new", &again.to_string_lossy(), "-o", "second"]);
    assert!(o.status.success(), "{}", text(&o));
    let rec2 = one(&lib.root.join("second"), "evd_draft-");
    write(&rec2.join("evd.yaml"), &filled.replace("gain: 1.0", "gain: -1.4585171105638173e-5"));
    write(&rec2.join("evidence/point.csv"), "vin,out\n0.9,1.35\n");
    let o = toa(&lib, &["seal", &rec2.to_string_lossy()]);
    assert!(o.status.success(), "{}", text(&o));
    let second = one(&lib.root.join("second"), "evd_");
    let o = evd(&lib, &["compare", &first.to_string_lossy(), &second.to_string_lossy(), "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let c = &of_kind(&records(&o), "compare")[0];
    assert_eq!(c["result"], "different", "{c}");
    assert_eq!(c["metrics"][0]["outcome"], "differs");
    // shown in the shortest form that reads back, as rule 9 writes it, never a long decimal
    // (Virtuoso line 20)
    let o = evd(&lib, &["compare", &first.to_string_lossy(), &second.to_string_lossy()]);
    assert!(text(&o).contains("1.0 | -1.4585171105638173e-5"), "{}", text(&o));
    assert!(!text(&o).contains("0.0000145"), "{}", text(&o));
    let o = evd(&lib, &["compare", &first.to_string_lossy(), &first.to_string_lossy()]);
    assert!(text(&o).contains("result: same"), "{}", text(&o));
}

#[test]
fn only_the_inputs_frozen() {
    let lib = library("no-plan");
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-k", "--no-plan", "-o", "r"]);
    assert!(o.status.success(), "{}", text(&o));
    let h = handoff(&lib.root.join("r"));
    assert_eq!(h["kind"], "run");
    assert!(h.get("plan").is_none() && h.get("test").is_none(), "{h}");
    assert!(!lib.lib.read_dir().unwrap().flatten().any(|e| {
        let n = e.file_name().to_string_lossy().to_string();
        n.starts_with("tpl_") && !n.contains("draft")
    }));
    let o = evd(&lib, &["new", "r"]);
    assert!(o.status.success(), "{}", text(&o));
    let y = read(&one(&lib.root, "evd_draft-").join("evd.yaml"));
    assert!(!y.contains("test:"), "{y}");
    // the options that go with -k only
    for args in [&["--no-plan"][..], &["-f"][..]] {
        let mut a = vec!["assemble", "lib/tpl_draft-plan"];
        a.extend(args);
        let o = tpl(&lib, &a);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", text(&o));
    }
}

/// An object here that does not verify from its files is said to be found and not verifying,
/// with why: not "not on this machine".
#[test]
fn found_but_not_verifying() {
    let lib = library("not-verifying");
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-k", "-o", "r"]);
    assert!(o.status.success(), "{}", text(&o));
    let tbn = one(&lib.lib, "tbn_");
    write(&tbn.join("analyze.py"), "print('changed')\n");
    let plan = one(&lib.lib, "tpl_");
    let o = tpl(&lib, &["assemble", &plan.to_string_lossy(), "-t", "gain/tt/hot", "-o", "again"]);
    assert_eq!(o.status.code(), Some(1));
    let t = text(&o);
    assert!(
        t.contains("was found, but does not verify") && t.contains("E_NAME_MISMATCH") && t.contains("toa verify"),
        "{t}"
    );
    assert!(!t.contains("fetch it first"), "{t}");
    let name = tbn.file_name().unwrap().to_string_lossy().to_string();
    let o = toa(&lib, &["source", &name, "--offline"]);
    assert!(text(&o).contains("is here but does not verify"), "{}", text(&o));
}

/// For people, the same problem of several tests is one line, saying how many; --json gives each.
#[test]
fn the_same_problem_once() {
    let lib = library("once");
    write(
        &lib.root.join("workspace.source.jsonl"),
        "{\"toa\": \"source/2\"}
{\"include\": \"library.source.jsonl\", \"sources\": [{\"local\": \"lib\"}]}\n",
    );
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "--mode", "each", "-n"]);
    assert_eq!(o.status.code(), Some(1));
    let t = String::from_utf8_lossy(&o.stderr).to_string();
    let lines: Vec<&str> = t.lines().filter(|l| l.contains("E_RUN_MODEL")).collect();
    assert_eq!(lines.len(), 1, "{t}");
    assert!(lines[0].contains("[2 tests: gain/tt/hot, gain/tt/mc3]"), "{t}");
    // the summary says how many lines it said them in (pilot 18.2)
    assert!(t.lines().last().is_some_and(|l| l.contains("different)")), "{t}");
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "--mode", "each", "-n", "--json"]);
    let d: Vec<Value> = records(&o).into_iter().filter(|l| l["code"] == "E_RUN_MODEL").collect();
    assert_eq!(d.len(), 2);
    assert_eq!(d[0]["test"], "gain/tt/hot");
}

#[test]
fn the_tool_stops() {
    let lib = library("stops");
    write(&lib.lib.join("tpl_draft-plan/tpl.yaml"), &TPL_YAML.replace("probes: {mid: m}", "probes: {mid: x9.q}"));
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-o", "x"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o).contains("E_RUN_PROBE") && text(&o).contains("no instance x9"), "{}", text(&o));
    assert!(!lib.root.join("x").exists(), "nothing is written");
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "nope"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    // a directory that is not a run directory of toa is never replaced
    write(&lib.root.join("mine/notes.txt"), "mine");
    write(&lib.lib.join("tpl_draft-plan/tpl.yaml"), TPL_YAML);
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-o", "mine"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o).contains("not a run directory of toa"), "{}", text(&o));
    // the tests of a call are written all, or none: the second cannot be assembled as asked
    // (a Monte Carlo test without --mode), so the first is not written either (2.8)
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-o", "all"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert!(!lib.root.join("all").exists(), "{}", text(&o));
}

#[test]
fn monte_carlo_each_and_batch() {
    let lib = library("mc");
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/mc3"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert!(text(&o).contains("--mode each"), "{}", text(&o));
    // only showing: no --mode needed, each and batch need the same files
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/mc3", "-n"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("leaves how to run the samples open"), "{}", text(&o));
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/mc3", "--mode", "each", "-o", "each"]);
    assert!(o.status.success(), "{}", text(&o));
    let h = handoff(&lib.root.join("each"));
    assert_eq!(h["mc"]["mode"], "each");
    assert_eq!(h["mc"]["samples"].as_array().unwrap().len(), 3);
    assert_eq!(h["mc"]["samples"][1]["conditions"]["sample"], 2);
    // each sample's own conditions.json, as 14.3 writes it, sample and all (Virtuoso line 20)
    let cj = &h["mc"]["samples"][1]["conditions_json"];
    assert_eq!(cj["sample"], 2, "{cj}");
    assert!(cj["probes"].is_object() && cj["conditions"]["statistics"].is_object(), "{cj}");
    assert_eq!(cj["conditions"], h["conditions_json"]["conditions"], "the record's conditions");
    assert!(h["top"].is_null());
    // each sample's entry file names files that are there (review 8, M24; Codex R8-1,
    // Gemini R8-2): its own copies in sample-<k>/src/, every one opened
    for k in 1..=3 {
        let entry = read(&lib.root.join(format!("each/sample-{k}/input.scs")));
        let paths: Vec<&str> = entry
            .lines()
            .filter(|l| l.starts_with("include ") || l.starts_with("ahdl_include "))
            .filter_map(|l| l.split('"').nth(1))
            .collect();
        assert!(!paths.is_empty(), "{entry}");
        for p in paths {
            assert!(Path::new(p).is_file(), "sample {k}: {p} is not there:\n{entry}");
            if p.contains("/src/") {
                assert!(p.contains(&format!("sample-{k}/src/")), "sample {k}: {p}");
            }
        }
    }
    let tb = read(&one(&lib.root.join("each/sample-2/src"), "tbn-").join("tb.scs"));
    assert!(tb.contains("toaMonteCarlo montecarlo variations=mismatch sampling=lds seed=7 firstrun=2 numruns=1 donominal=no savefamilyplots=yes dut=[I0] {\ndc1 dc\n}"), "{tb}");
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/mc3", "--mode", "batch", "-o", "batch"]);
    assert!(o.status.success(), "{}", text(&o));
    let tb = read(&one(&lib.root.join("batch/src"), "tbn-").join("tb.scs"));
    assert!(tb.contains("firstrun=1 numruns=3"), "{tb}");
    assert_eq!(handoff(&lib.root.join("batch"))["statistics"]["mode"], "batch");
    let o = tpl(
        &lib,
        &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/mc3", "--mode", "each", "--sample", "3", "-o", "three"],
    );
    assert!(o.status.success(), "{}", text(&o));
    assert!(lib.root.join("three/sample-3").is_dir() && !lib.root.join("three/sample-1").exists());
    // the range of --sample, the same in the netlist, the handoff and the record's draft (16.3)
    assert_eq!(
        (
            handoff(&lib.root.join("three"))["mc"]["first"].as_i64(),
            handoff(&lib.root.join("three"))["mc"]["last"].as_i64()
        ),
        (Some(3), Some(3))
    );
    // the statistics of the handoff are that sample's too, its conditions_json given as it is
    let h3 = handoff(&lib.root.join("three"));
    // `last` left out where it is `points`, as 16.3 writes the defaults
    let last = h3["statistics"]["last"].as_i64().or(h3["statistics"]["points"].as_i64());
    assert_eq!((h3["statistics"]["first"].as_i64(), last), (Some(3), Some(3)), "{h3}");
    let o = tpl(
        &lib,
        &[
            "assemble",
            "-k",
            "lib/tpl_draft-plan",
            "-t",
            "gain/tt/mc3",
            "--mode",
            "batch",
            "--sample",
            "2",
            "-o",
            "run2",
        ],
    );
    assert!(o.status.success(), "{}", text(&o));
    let h = handoff(&lib.root.join("run2"));
    assert_eq!((h["mc"]["first"].as_i64(), h["mc"]["last"].as_i64()), (Some(2), Some(2)));
    let draft = h["record_draft"]["evd.yaml"].as_str().unwrap();
    assert!(draft.contains("first: 2") && draft.contains("last: 2"), "{draft}");
    // conditions written whole, empty items too (16.2)
    assert!(
        draft.contains("  parameters: ") && draft.contains("  options: ") && draft.contains("  models:"),
        "{draft}"
    );
    // a sample out of the range, for batch too; --sample for a test that is no Monte Carlo
    let o =
        tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/mc3", "--mode", "batch", "--sample", "4", "-n"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "--sample", "1", "-n"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
}

/// `toa-evd check` says the statistics of a Monte Carlo record as they are to be written (review 8,
/// M28): while they are not filled in, and when they are wrong; under `--json` in `statistics`,
/// passed on by `toa check --types` too; written as said, the record passes.
#[test]
fn the_statistics_said_to_write() {
    let lib = library("mc-stats");
    let o = tpl(&lib, &["assemble", "-k", "lib/tpl_draft-plan", "-t", "gain/tt/mc3", "--mode", "batch", "-o", "mc"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = evd(&lib, &["new", "mc", "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let draft = of_kind(&records(&o), "record")[0]["draft"].as_str().unwrap().to_string();
    let drafts = lib.root.join("drafts");
    std::fs::create_dir(&drafts).unwrap();
    let rec = drafts.join(&draft);
    std::fs::rename(lib.root.join(&draft), &rec).unwrap();
    let alias = lib.root.join("drafts-alias");
    link_dir(&drafts, &alias);
    let via_alias = alias.join(&draft);
    let y = read(&rec.join("evd.yaml"));
    assert!(y.contains("gain: TOA-FILL-IN"), "{y}");
    let filled = y
        .replace("version: TOA-FILL-IN", "version: '99.1'")
        .replace("command: TOA-FILL-IN", "command: spectre input.scs +aps -format psfascii -raw results")
        .replace("- {path: TOA-FILL-IN, format: TOA-FILL-IN}", "- {path: evidence/samples.csv, format: table}");
    write(&rec.join("evd.yaml"), &filled);
    write(&rec.join("evidence/samples.csv"), "sample,gain\n1,0.1\n2,\n3,0.3\n");
    let want = serde_json::json!({
        "n": "2", "failed": "1", "mean": "0.2", "sigma": "0.1414213562373095", "min": "0.1", "max": "0.3"
    });
    let said = |o: &Output| -> Vec<Value> {
        of_kind(&records(o), "diag").into_iter().filter(|d| d["code"] == "E_MC_SAMPLES").collect()
    };
    let at = rec.to_string_lossy().to_string();
    let o = evd(&lib, &["check", &at, "--json"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    let d = said(&o);
    assert_eq!(d.len(), 1, "{}", text(&o));
    assert_eq!(d[0]["statistics"], want, "{}", text(&o));
    // not filled in: one report for the metric, the one that says what to write (Virtuoso line 20)
    let errors = of_kind(&records(&o), "diag").into_iter().filter(|x| x["level"] == "error").count();
    assert_eq!(errors, 1, "{}", text(&o));
    assert!(
        d[0]["message"].as_str().unwrap().contains("write under metrics:  gain: {'n': 2, failed: 1, mean: 0.2,"),
        "{}",
        text(&o)
    );
    // the core passes it on as the type tool wrote it (verify --types)
    let o = toa(&lib, &["--json", "verify", "--types", &at]);
    let d = said(&o);
    assert!(d.len() == 1 && d[0]["statistics"] == want, "{}", text(&o));
    // written as said: no problem of the statistics left
    let stats = "{'n': 2, failed: 1, mean: 0.2, sigma: 0.1414213562373095, min: 0.1, max: 0.3}";
    write(&rec.join("evd.yaml"), &filled.replace("gain: TOA-FILL-IN", &format!("gain: {stats}")));
    let o = evd(&lib, &["check", &at, "--json"]);
    assert!(said(&o).is_empty(), "{}", text(&o));
    // --fix (B55): not filled in, it writes the six values, nothing else, and the check after it
    // finds nothing; a comment stays
    let with_comment = filled.replace("metrics:", "# the metrics, by toa-evd check --fix\nmetrics:");
    write(&rec.join("evd.yaml"), &with_comment);
    let o = evd(&lib, &["check", "--fix", &via_alias.to_string_lossy(), &at, "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let fixes = of_kind(&records(&o), "fixed");
    assert_eq!(fixes.len(), 1, "{fixes:?}");
    let f = &fixes[0];
    assert_eq!(f["changes"].as_array().unwrap().len(), 6, "{f}");
    let y = read(&rec.join("evd.yaml"));
    assert_eq!(y, with_comment.replace("gain: TOA-FILL-IN", &format!("gain: {stats}")), "only the six values");
    // already right: nothing to fix, nothing written
    let o = evd(&lib, &["check", "--fix", &at]);
    assert!(o.status.success() && text(&o).contains("nothing to fix"), "{}", text(&o));
    assert_eq!(read(&rec.join("evd.yaml")), y);
    // one wrong: that one changed
    write(&rec.join("evd.yaml"), &y.replace("sigma: 0.1414213562373095", "sigma: 0.1"));
    let o = evd(&lib, &["check", "--fix", &at, "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let f = &of_kind(&records(&o), "fixed")[0];
    assert_eq!(
        f["changes"],
        serde_json::json!([{"metric": "gain", "field": "sigma", "from": "0.1", "to": "0.1414213562373095"}]),
        "{f}"
    );
    assert_eq!(read(&rec.join("evd.yaml")), y);
    let empty = y.replace(&format!("gain: {stats}"), "gain:");
    write(&rec.join("evd.yaml"), &empty);
    let o = evd(&lib, &["check", "--fix", &at]);
    assert!(o.status.success(), "{}", text(&o));
    assert_eq!(read(&rec.join("evd.yaml")), y);
    write(&rec.join("evd.yaml"), &empty);
    let other = rec.with_file_name("evd_draft-no-stats");
    write(&other.join("toa.yaml"), &read(&rec.join("toa.yaml")));
    write(&other.join("evd.yaml"), &empty.replace("  statistics:", "  other:"));
    write(&other.join("evidence/samples.csv"), "sample,gain\n1,0.1\n2,\n3,0.3\n");
    let o = evd(&lib, &["check", "--fix", &at, &other.to_string_lossy()]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert_eq!(read(&rec.join("evd.yaml")), empty);
    let linked = rec.with_file_name("evd_draft-linked");
    link_dir(&rec, &linked);
    let o = evd(&lib, &["check", "--fix", &linked.to_string_lossy()]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert_eq!(read(&rec.join("evd.yaml")), empty);

    let evidence = rec.join("evidence");
    let outside = lib.root.join("outside-evidence");
    std::fs::rename(&evidence, &outside).unwrap();
    link_dir(&outside, &evidence);
    let o = evd(&lib, &["check", "--fix", &via_alias.to_string_lossy()]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("not a real directory"), "{}", text(&o));
    assert_eq!(read(&rec.join("evd.yaml")), empty);
    std::fs::remove_dir(&evidence).or_else(|_| std::fs::remove_file(&evidence)).unwrap();
    std::fs::rename(&outside, &evidence).unwrap();

    write(&rec.join("evd.yaml"), &y);
    // statistics that overflow: nothing written, and the check says why
    write(&rec.join("evidence/samples.csv"), "sample,gain\n1,1.0e+308\n2,\n3,1.0e+308\n");
    let o = evd(&lib, &["check", "--fix", &at]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("not fixed, nothing written"), "{}", text(&o));
    assert_eq!(read(&rec.join("evd.yaml")), y);
    write(&rec.join("evidence/samples.csv"), "sample,gain\n1,0.1\n2,\n3,0.3\n");
    // The manifest read limit does not apply to an evidence file.
    let mut oversized = vec![b'x'; toa_core::manifest::MAX_BYTES + 1];
    oversized.push(b'\n');
    std::fs::write(rec.join("evidence/samples.csv"), oversized).unwrap();
    let o = evd(&lib, &["check", "--fix", &at]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("first line starts with sample"), "{}", text(&o));
    assert_eq!(read(&rec.join("evd.yaml")), y);
    write(&rec.join("evidence/samples.csv"), "sample,gain\n1,0.1\n2,\n3,0.3\n");
    // an object is never changed: a usage error
    let o = evd(&lib, &["check", "--fix", &format!("evd_{}", "0".repeat(40))]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    write(&rec.join("evd.yaml"), &filled.replace("gain: TOA-FILL-IN", &format!("gain: {stats}")));
    // a sigma of another algorithm (divided by n): said again, all six
    let wrong = stats.replace("sigma: 0.1414213562373095", "sigma: 0.1");
    write(&rec.join("evd.yaml"), &filled.replace("gain: TOA-FILL-IN", &format!("gain: {wrong}")));
    let o = evd(&lib, &["check", &at, "--json"]);
    let d = said(&o);
    assert!(d.len() == 1 && d[0]["statistics"] == want, "{}", text(&o));
}

#[test]
fn monte_carlo_statistics_write_zero_without_a_sign() {
    let lib = library("mc-signed-zero");
    let o = tpl(&lib, &["assemble", "-k", "lib/tpl_draft-plan", "-t", "gain/tt/mc3", "--mode", "batch", "-o", "mc"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = evd(&lib, &["new", "mc", "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let rows = of_kind(&records(&o), "record");
    let draft = rows[0]["draft"].as_str().unwrap();
    let dir = lib.root.join(draft);
    let yaml = dir.join("evd.yaml");
    let filled = read(&yaml)
        .replace("version: TOA-FILL-IN", "version: '99.1'")
        .replace("command: TOA-FILL-IN", "command: spectre input.scs")
        .replace("- {path: TOA-FILL-IN, format: TOA-FILL-IN}", "- {path: evidence/samples.csv, format: table}");
    write(&yaml, &filled);
    write(&dir.join("evidence/samples.csv"), "sample,gain\n1,-0.0\n2,\n3,\n");
    let check = evd(&lib, &["check", draft, "--json"]);
    let diags = of_kind(&records(&check), "diag");
    let stats = &diags.iter().find(|d| d["code"] == "E_MC_SAMPLES").unwrap()["statistics"];
    for key in ["mean", "min", "max"] {
        assert_eq!(stats[key], "0.0", "{}", text(&check));
    }
    let fix = evd(&lib, &["check", "--fix", draft]);
    assert!(fix.status.success(), "{}", text(&fix));
    assert!(read(&yaml).contains("mean: 0.0, min: 0.0, max: 0.0"));
}

#[test]
fn circuit_uses_compare_in_the_language_at_the_instance() {
    let lib = library("uses-language");
    let file = lib.lib.join("ckt_draft-buf/buf.scs");
    let check = || tool(&lib, env!("CARGO_BIN_EXE_toa-ckt"), &["check", "lib/ckt_draft-buf"]);

    let upper = BUF_SCS.replace(") stage", ") STAGE");
    write(&file, &upper);
    let spectre = check();
    assert_eq!(spectre.status.code(), Some(1), "{}", text(&spectre));
    assert!(text(&spectre).contains("E_USES"), "{}", text(&spectre));

    let mixed = BUF_SCS.replace(
        "  x1 (a m vdd vss) stage\n  x2 (m z vdd vss) stage\n",
        "  simulator lang=spice\n  X1 a m vdd vss STAGE\n  X2 m z vdd vss STAGE\n  simulator lang=spectre\n",
    );
    write(&file, &mixed);
    let spice = check();
    assert!(spice.status.success(), "{}", text(&spice));
}

#[test]
fn the_tree_of_a_circuit() {
    let lib = library("circuit");
    let o = tool(&lib, env!("CARGO_BIN_EXE_toa-ckt"), &["assemble", "lib/ckt_draft-buf", "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let out = lib.root.join("toa-runs/a-buffer-of-two-stages/circuit");
    let h = handoff(&out);
    assert_eq!(h["kind"], "circuit");
    assert_eq!(h["subckt"], "buf");
    let top = read(&out.join("circuit.scs"));
    let incs: Vec<&str> = top.lines().filter(|l| l.starts_with("include")).collect();
    assert_eq!(incs.len(), 2, "{top}");
    assert!(incs[0].contains("src/ckt-") && incs[0].ends_with("/buf.scs\""), "the circuit first: {top}");
    assert!(!top.contains("devices.scs"), "{top}");
    let co = h["check_only"].as_array().unwrap();
    assert!(co
        .iter()
        .any(|c| c["file"] == "devices.scs" && c["path"].as_str().unwrap().ends_with("machine/devices.scs")));
    // both inv renamed, not the subckt tested
    let renamed = h["renamed"].as_array().unwrap();
    assert_eq!(renamed.iter().filter(|r| r["name"] == "inv").count(), 2, "{renamed:?}");
    // again into the same directory: it was assembled by toa as a circuit
    let o = tool(&lib, env!("CARGO_BIN_EXE_toa-ckt"), &["assemble", "lib/ckt_draft-buf"]);
    assert!(o.status.success(), "{}", text(&o));
}

/// 13.4 item 8: a netlist with RNL records is read by `rnl`; without `rnl`, that is unchecked.
#[test]
fn netlists_read_by_rnl() {
    let lib = library("rnl");
    write(
        &lib.lib.join("ckt_draft-core/core.scs"),
        "subckt inv (a z vdd vss)\n// @RNL @NOPE(x=1)\n  e0 (z vss a vss) vcvs gain=1\nends inv\n",
    );
    let ckt = env!("CARGO_BIN_EXE_toa-ckt");
    let o = Command::new(ckt)
        .args(["check", "lib/ckt_draft-core", "--json"])
        .current_dir(&lib.root)
        .env("PATH", "")
        .output()
        .unwrap();
    let last = records(&o).pop().unwrap();
    assert!(last["unchecked"].to_string().contains("rnl is not installed"), "{last}");
    if toa_repo::tools::Tools::from_env().rnl_available().is_err() {
        eprintln!("no rnl >= 0.6.5 on this machine: the reading itself is not tested");
        return;
    }
    let o = tool(&lib, ckt, &["check", "lib/ckt_draft-core", "--json"]);
    let lines = records(&o);
    let d: Vec<&Value> = lines.iter().filter(|l| l["code"] == "E_CKT_RNL").collect();
    assert_eq!(d.len(), 1, "{lines:?}");
    assert_eq!(d[0]["forceable"], true);
    assert_eq!(d[0]["line"], 2);
}

/// Read-only `rnl dump --request` never runs the layout solver, so a large cell with thousands of
/// unplaced instances finishes promptly without hanging.
#[test]
fn large_rnl_netlist_does_not_hang() {
    let tools = toa_repo::tools::Tools::from_env();
    if tools.rnl_available().is_err() {
        eprintln!("no rnl >= 0.6.5 on this machine: large RNL netlist check is skipped");
        return;
    }
    let lib = library("rnl-large");
    let mut net = String::from(
        "simulator lang=spectre\n// @RNL(type=\"header\") { @VERSION(\"0.4\"); }\nsubckt inv (a z vdd vss)\n",
    );
    for i in 0..3000 {
        let _ = writeln!(net, "  e{i} (z vss a vss) vcvs gain=1");
    }
    net.push_str("ends inv\n");
    write(&lib.lib.join("ckt_draft-core/core.scs"), &net);
    let started = std::time::Instant::now();
    let o = tool(&lib, env!("CARGO_BIN_EXE_toa-ckt"), &["check", "lib/ckt_draft-core", "--json"]);
    let last = records(&o).pop().unwrap();
    assert!(o.status.success(), "{last}");
    assert_eq!(last["status"], "done", "{last}");
    assert!(last["unchecked"].as_array().is_some_and(Vec::is_empty), "{last}");
    assert!(started.elapsed() < std::time::Duration::from_secs(15), "took {:?}", started.elapsed());
}

/// A netlist not in UTF-8 is not read: the checks that need it are said in `unchecked`, not
/// passed over (review 7, S2).
#[test]
fn a_netlist_not_in_utf8() {
    let lib = library("not-utf8");
    std::fs::write(lib.lib.join("ckt_draft-core/core.scs"), b"subckt inv (a z vdd vss)\n// \xff\nends inv\n").unwrap();
    let o = tool(&lib, env!("CARGO_BIN_EXE_toa-ckt"), &["check", "lib/ckt_draft-core", "--json"]);
    let last = records(&o).pop().unwrap();
    assert!(last["unchecked"].to_string().contains("core.scs is not UTF-8"), "{last}");
}

/// An object made by hand with its name right for its files: someone else's, as fetched.
fn hand_made(parent: &Path, prefix: &str, files: &[(&str, String)]) -> String {
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(p, t)| (*p, t.as_bytes())).collect();
    let h = toa_core::hash::hash_files(toa_core::hash::Algorithm::Sha1, &refs).unwrap();
    let name = format!("{prefix}_{h}");
    for (p, t) in files {
        write(&parent.join(&name).join(p), t);
    }
    name
}

/// A circuit someone else made, its name right for its files, whose `files.netlist` leads out of
/// it: assembling checks it by its field definition first and stops; nothing outside is read or
/// written (chapter 11).
#[test]
fn an_object_that_leads_out() {
    let lib = library("leads-out");
    let victim = lib.root.join("victim/target.txt");
    write(&victim, "mine\n");
    let ifc = hand_made(&lib.lib, "ifc", &[("toa.yaml", IFC.into()), ("ifc.yaml", IFC_YAML.into())]);
    let bad = hand_made(
        &lib.lib,
        "ckt",
        &[
            ("toa.yaml", format!("toa: 1\ntype: ckt\nlicense: MIT\ntitle: Out\ndependencies:\n  toa:\n  - {ifc}\n")),
            (
                "ckt.yaml",
                format!(
                    "ifc: {ifc}\nsubckt: inv\nform: ideal\nfiles:\n  netlist: [core.scs, '../../victim/target.txt']\n"
                ),
            ),
            ("core.scs", CORE_SCS.into()),
        ],
    );
    let o = toa(&lib, &["verify", &format!("lib/{bad}")]);
    assert!(o.status.success(), "its name is right: {}", text(&o));
    write(&lib.lib.join("tpl_draft-plan/tpl.yaml"), &TPL_YAML.replace("dut: ckt_draft-buf", &format!("dut: {bad}")));
    write(&lib.lib.join("tpl_draft-plan/toa.yaml"), &TPL.replace("ckt_draft-buf", &bad));
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-o", "runs/x", "--json"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    let diagnostics = of_kind(&records(&o), "diag");
    let field: Vec<&Value> = diagnostics.iter().filter(|d| d["code"] == "E_RUN_FIELD").collect();
    assert_eq!(field.len(), 1, "{}", text(&o));
    assert_eq!(field[0]["path"], bad, "{}", text(&o));
    assert_eq!(field[0]["key"], "ckt.yaml:files/netlist/1", "{}", text(&o));
    assert_eq!(read(&victim), "mine\n");
    assert!(!lib.root.join("runs").exists());
}

/// A handoff changed by hand: its `written` naming files outside the run directory, or its draft
/// name a path. Nothing outside is removed or written.
#[test]
fn a_handoff_changed_by_hand() {
    let lib = library("handoff-changed");
    let victim = lib.root.join("victim.txt");
    write(&victim, "mine\n");
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-o", "dbg"]);
    assert!(o.status.success(), "{}", text(&o));
    let at = lib.root.join("dbg/toa-run.json");
    let mut h: Value = serde_json::from_str(&read(&at)).unwrap();
    let abs = victim.to_string_lossy().replace('\\', "/");
    for bad in [abs.as_str(), "../victim.txt", "src/../../victim.txt"] {
        h["written"] = serde_json::json!([{"path": bad, "sha256": ""}]);
        write(&at, &serde_json::to_string(&h).unwrap());
        let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-o", "dbg"]);
        assert_eq!(o.status.code(), Some(1), "{bad}: {}", text(&o));
        assert!(text(&o).contains("not as toa wrote it"), "{bad}: {}", text(&o));
        assert_eq!(read(&victim), "mine\n", "{bad}");
    }
    // an official run whose draft name is a path
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-k", "-o", "run"]);
    assert!(o.status.success(), "{}", text(&o));
    let at = lib.root.join("run/toa-run.json");
    let mut h: Value = serde_json::from_str(&read(&at)).unwrap();
    h["record_draft"]["draft"] = "../../pwn".into();
    write(&at, &serde_json::to_string(&h).unwrap());
    let o = evd(&lib, &["new", "run", "-o", "out"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("not the name of a draft of a record"), "{}", text(&o));
    assert!(!lib.root.parent().unwrap().join("pwn").exists());
    // a draft whose conditions are not those the run ran: not written (16.6)
    let good = h["record_draft"]["evd.yaml"].as_str().unwrap().to_string();
    h["record_draft"]["draft"] = "evd_draft-x".into();
    h["record_draft"]["evd.yaml"] = good.replace("temp: 125", "temp: 27").into();
    assert_ne!(h["record_draft"]["evd.yaml"].as_str().unwrap(), good, "the test changes a condition");
    write(&at, &serde_json::to_string(&h).unwrap());
    let o = evd(&lib, &["new", "run", "-o", "out"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("are not the run's"), "{}", text(&o));
    // an entry of objects twice
    h["record_draft"]["evd.yaml"] = good.into();
    let first = h["objects"][0].clone();
    h["objects"].as_array_mut().unwrap().push(first);
    write(&at, &serde_json::to_string(&h).unwrap());
    let o = evd(&lib, &["new", "run", "-o", "out"]);
    assert!(text(&o).contains("listed twice"), "{}", text(&o));
}

/// What goes into a netlist is one line: a section, a parameter or a net with a line break would
/// start a statement of its own (`.control` in SPICE runs commands). Stopped.
#[test]
fn no_statement_slips_into_a_netlist() {
    let lib = library("injection");
    for (from, to) in [
        ("section: tt}", "section: \"tt\\n.control\"}"),
        ("parameters: {vin: 9.0e-1}", "parameters: {vin: \"1\\nahdl_include x\"}"),
        ("probes: {mid: m}", "probes: {mid: \"m\\nsave all\"}"),
    ] {
        write(&lib.lib.join("tpl_draft-plan/tpl.yaml"), &TPL_YAML.replace(from, to));
        let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-o", "x"]);
        assert_eq!(o.status.code(), Some(1), "{to}: {}", text(&o));
        // stopped by the field definition of a draft (one line, 9), or, for an object of
        // someone else's, when assembling
        assert!(text(&o).contains("E_RUN_INPUT") || text(&o).contains("E_TYPE_FIELD"), "{to}: {}", text(&o));
        assert!(!lib.root.join("x").exists());
    }
    // an include whose quoted path holds a space and climbs out: what it brings is not known
    write(&lib.lib.join("tpl_draft-plan/tpl.yaml"), TPL_YAML);
    write(&lib.lib.join("ckt_draft-core/core.scs"), &format!("include \"core.scs /../../../secret.scs\"\n{CORE_SCS}"));
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-o", "y"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("E_RUN_READ"), "{}", text(&o));
}

/// Values someone else wrote that would make a tool lay out more than any machine holds: a width
/// of a pin, the tests of a plan. Said, never a crash.
#[test]
fn values_too_large_to_lay_out() {
    let lib = library("too-large");
    write(
        &lib.lib.join("ifc_draft-buf/ifc.yaml"),
        &IFC_YAML.replace("- {name: a, direction: in}", "- {name: a, direction: in, width: 999999999999999999}"),
    );
    write(
        &lib.lib.join("ifc_draft-buf/symbol.rnl"),
        "@PACKAGE(name=\"buf-sym\")\n@PIN(label=\"a\\Ω\", terminal=\"9\");\n",
    );
    let o = tool(&lib, env!("CARGO_BIN_EXE_toa-ifc"), &["check", "lib/ifc_draft-buf"]);
    assert!(matches!(o.status.code(), Some(0 | 1)), "no crash: {}", text(&o));
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-o", "x"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    // a plan whose rows count more tests than a number holds
    let configs: String = (0..25).map(|i| format!("  c{i}a: {{}}\n  c{i}b: {{}}\n  c{i}c: {{}}\n  c{i}d: {{}}\n  c{i}e: {{}}\n  c{i}f: {{}}\n  c{i}g: {{}}\n  c{i}h: {{}}\n  c{i}i: {{}}\n")).collect();
    let row: Vec<String> =
        (0..25).map(|i| format!("[c{i}a, c{i}b, c{i}c, c{i}d, c{i}e, c{i}f, c{i}g, c{i}h, c{i}i]")).collect();
    write(
        &lib.lib.join("tpl_draft-plan/tpl.yaml"),
        &format!("{}{configs}tests:\n- [gain, {}]\n", TPL_YAML.split("tests:").next().unwrap(), row.join(", ")),
    );
    let o = tpl(&lib, &["check", "lib/tpl_draft-plan", "--json"]);
    assert!(text(&o).contains("more tests than can be counted"), "{}", text(&o));
}

/// Probes and the instances of socket only at the top level of the first netlist, and no socket
/// defined by the testbench (7.6, 14.2): otherwise assembling stops.
#[test]
fn probes_and_the_socket_at_the_top() {
    let lib = library("top-level");
    let tb = lib.lib.join("tbn_draft-gain/tb.scs");
    let run = || tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-n"]);
    // the socket inside a subcircuit
    write(
        &tb,
        &TB_SCS.replace(
            "I0 (in out vdd 0) dut_block",
            "subckt wrap (a b c d)\nI0 (a b c d) dut_block\nends wrap\nX1 (in out vdd 0) wrap",
        ),
    );
    let o = run();
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("not at the top level"), "{}", text(&o));
    // the testbench defines the socket itself
    write(&tb, &format!("{TB_SCS}subckt dut_block (a b c d)\nends dut_block\n"));
    let o = run();
    assert!(text(&o).contains("defines a subcircuit dut_block itself"), "{}", text(&o));
    // a probe in a file the first netlist includes
    write(&tb, &TB_SCS.replace("save out I0.mid\n", "include \"more.scs\"\n"));
    write(&lib.lib.join("tbn_draft-gain/more.scs"), "save out I0.mid\n");
    write(
        &lib.lib.join("tbn_draft-gain/tbn.yaml"),
        &TBN_YAML.replace("netlist: [tb.scs]", "netlist: [tb.scs, more.scs]"),
    );
    let o = run();
    assert!(text(&o).contains("E_RUN_PROBE") && text(&o).contains("not at the top level"), "{}", text(&o));
}

/// A SPICE model file in a Spectre run with --lang-switch: between the switches it is written as
/// SPICE writes it, a section by `.lib` (Annex D.3).
#[test]
fn a_spice_model_between_switches() {
    let lib = library("lang-switch");
    write(&lib.root.join("machine/models.sp"), "* fake models\n.lib tt\n.endl tt\n");
    let ws = lib.root.join("workspace.source.jsonl");
    let w = read(&ws) + "{\"file\": \"models.sp\", \"path\": \"machine/models.sp\"}\n";
    write(&ws, &w);
    write(&lib.lib.join("tpl_draft-plan/toa.yaml"), &TPL.replace("models.scs", "models.sp"));
    write(&lib.lib.join("tpl_draft-plan/tpl.yaml"), &TPL_YAML.replace("models.scs", "models.sp"));
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "--lang-switch", "-o", "sw"]);
    assert!(o.status.success(), "{}", text(&o));
    let top = read(&lib.root.join("sw/input.scs"));
    let l: Vec<&str> = top.lines().collect();
    assert_eq!(l[1], "simulator lang=spice", "{top}");
    assert!(l[2].starts_with(".lib \"") && l[2].ends_with("/machine/models.sp\" tt"), "{top}");
    assert_eq!(l[3], "simulator lang=spectre", "{top}");
}

/// What goes into a netlist of the run, checked as it will be written (review 8, M21): a value
/// left empty, a default of the testbench with a line break, after they are merged; nothing of
/// the run is written.
#[test]
fn values_that_cannot_be_written() {
    let lib = library("unwritable");
    let plan = lib.lib.join("tpl_draft-plan/tpl.yaml");
    write(&plan, &TPL_YAML.replace("parameters: {vin: 9.0e-1}", "parameters: {vin: ''}"));
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "--json"]);
    let lines = records(&o);
    assert_eq!(o.status.code(), Some(1), "{lines:?}");
    // stopped by the field definition of the plan (7.6 writes it there too), or after the merge
    let empty = |d: &Value| {
        (d["code"] == "E_RUN_INPUT" && d["path"] == "parameters/vin")
            || (d["code"] == "E_TYPE_FIELD" && d["key"] == "configs/gain/parameters/vin")
    };
    assert!(of_kind(&lines, "diag").iter().any(empty), "{lines:?}");
    assert!(!lib.root.join("toa-runs").exists(), "nothing written");
    // the default of the testbench, merged in, with a line break and a statement after it
    write(&plan, TPL_YAML);
    write(
        &lib.lib.join("tbn_draft-gain/tbn.yaml"),
        &TBN_YAML.replace("default: 1.8}", "default: \"1.8\\nsimulator lang=spice\"}"),
    );
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "--json"]);
    let lines = records(&o);
    assert_eq!(o.status.code(), Some(1), "{lines:?}");
    // stopped by the field definition of the draft, or after the merge: never written
    let said = |d: &Value| {
        (d["code"] == "E_RUN_INPUT" && d["path"] == "parameters/vdd")
            || (d["code"] == "E_TYPE_FIELD" && d["key"] == "parameters/vdd/default")
    };
    assert!(of_kind(&lines, "diag").iter().any(said), "{lines:?}");
    assert!(!lib.root.join("toa-runs").exists(), "nothing written");
    // a value ending with a backslash: in some SPICE it joins the next line to its own, in quotes
    // it may keep them from closing (7.6; the lead, on review 8, M21).
    write(&lib.lib.join("tbn_draft-gain/tbn.yaml"), TBN_YAML);
    write(&plan, &TPL_YAML.replace("parameters: {vin: 9.0e-1}", "parameters: {vin: '0.9\\'}"));
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "--json"]);
    let lines = records(&o);
    assert_eq!(o.status.code(), Some(1), "{lines:?}");
    let diags = of_kind(&lines, "diag");
    assert!(diags.iter().any(empty), "{lines:?}");
    assert!(!lib.root.join("toa-runs").exists(), "nothing written");
}

/// The directories above an object are in no hash: one named with a quote, a line break and a
/// statement (Fable R8-2) is no path a netlist can hold. Assembling stops, nothing is written.
/// Such a name cannot be made on Windows.
#[cfg(unix)]
#[test]
fn a_directory_named_to_write_a_statement() {
    let lib = library("a\"\nsimulator lang=spice\n.include \"x");
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "--json"]);
    let lines = records(&o);
    assert_eq!(o.status.code(), Some(1), "{lines:?}");
    assert!(of_kind(&lines, "diag").iter().any(|d| d["code"] == "E_RUN_INPUT"), "{lines:?}");
    assert!(!lib.root.join("toa-runs").exists(), "nothing written");
}

/// `rnl` here and failing (review 8, M23): the reading was not made, so the result is
/// `incomplete`, not `unchecked`; only an `rnl` not installed is `unchecked`. A file that names a
/// package is read through the same isolated request (M22).
#[test]
fn an_rnl_that_fails() {
    let lib = library("rnl-fails");
    // an rnl that answers `rnl dump` with a usage error and exit 2: one of toa's own programs
    let bin = lib.root.join("fake-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let rnl = bin.join(if cfg!(windows) { "rnl.exe" } else { "rnl" });
    scratch::copy_exe(Path::new(env!("CARGO_BIN_EXE_toa-doc")), &rnl);
    let ckt = env!("CARGO_BIN_EXE_toa-ckt");
    let run = |lib: &Lib| {
        Command::new(ckt)
            .args(["check", "lib/ckt_draft-core", "--json"])
            .current_dir(&lib.root)
            .env("PATH", &bin)
            .output()
            .unwrap()
    };
    write(
        &lib.lib.join("ckt_draft-core/core.scs"),
        "subckt inv (a z vdd vss)\n// @RNL @NOPE(x=1)\n  e0 (z vss a vss) vcvs gain=1\nends inv\n",
    );
    let o = run(&lib);
    let last = records(&o).pop().unwrap();
    assert_eq!(o.status.code(), Some(1), "{last}");
    assert_eq!(last["status"], "incomplete", "{last}");
    assert!(!last["unchecked"].to_string().contains("core.scs"), "{last}");
    // The unavailable parser cannot validate a package reference either.
    write(
        &lib.lib.join("ckt_draft-core/core.scs"),
        "// @RNL(type=\"header\") { @USE-PACKAGE(name=\"x\", version=\"0.1\", path=\"../../x.rnl\"); }\nsubckt inv (a z vdd vss)\n  e0 (z vss a vss) vcvs gain=1\nends inv\n",
    );
    let o = run(&lib);
    let last = records(&o).pop().unwrap();
    assert_eq!(last["status"], "incomplete", "{last}");
    assert!(!last["unchecked"].to_string().contains("core.scs"), "{last}");
}

/// A handoff changed after assembling (review 8, M24; Gemini R8-21): `written` emptied, or the
/// draft of the record saying other files than the run declared. `toa-evd new` writes no draft.
#[test]
fn a_handoff_changed_after_assembling() {
    let lib = library("handoff-by-hand");
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-k"]);
    assert!(o.status.success(), "{}", text(&o));
    let run = lib.root.join("toa-runs/buffer-gain/gain-tt-hot/run-1");
    let path = run.join("toa-run.json");
    let original = read(&path);
    let edited = |f: &dyn Fn(&mut Value)| {
        let mut h: Value = serde_json::from_str(&original).unwrap();
        f(&mut h);
        write(&path, &serde_json::to_string_pretty(&h).unwrap());
    };
    let refused = |what: &str| {
        let o = evd(&lib, &["new", "toa-runs/buffer-gain/gain-tt-hot/run-1", "--json"]);
        assert_eq!(o.status.code(), Some(1), "{what}: {}", text(&o));
        assert!(of_kind(&records(&o), "record").is_empty(), "{what}: no draft");
    };
    edited(&|h| h["written"] = serde_json::json!([]));
    refused("written emptied");
    edited(&|h| {
        let m =
            h["record_draft"]["toa.yaml"].as_str().unwrap().replace("match: [fake models]", "match: [other models]");
        h["record_draft"]["toa.yaml"] = Value::String(m);
    });
    refused("the files depended on");
    write(&path, &original);
    let o = evd(&lib, &["new", "toa-runs/buffer-gain/gain-tt-hot/run-1", "--json"]);
    assert!(o.status.success(), "as written, it is taken: {}", text(&o));
}

/// A plan whose file item has a `note` (review 8, M27; Fable R8-9, Gemini R8-5): no tool reads
/// it, so the draft of the record toa writes passes its own checks, and the official run goes
/// through to the record.
#[test]
fn a_plan_with_a_note_on_a_file() {
    let lib = library("note-on-a-file");
    write(
        &lib.lib.join("tpl_draft-plan/toa.yaml"),
        &TPL.replace(
            "{file: models.scs, match: [fake models]}",
            "{file: models.scs, match: [fake models], note: the fake models}",
        ),
    );
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-k"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = evd(&lib, &["new", "toa-runs/buffer-gain/gain-tt-hot/run-1", "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    assert_eq!(of_kind(&records(&o), "record").len(), 1);
}

#[test]
fn type_checks_resolve_drafts_next_to_the_given_path() {
    let lib = library("sibling-draft");
    let circuit = "lib/ckt_draft-core";
    write(&lib.root.join(circuit).join("core.scs"), &CORE_SCS.replace("(a z vdd vss)", "(a z vdd)"));
    let o = tool(&lib, env!("CARGO_BIN_EXE_toa-ckt"), &["--json", "check", circuit]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(of_kind(&records(&o), "diag").iter().any(|p| p["code"] == "E_SUBCKT_PORTS"), "{}", text(&o));
    let o = toa(&lib, &["--json", "verify", "--types", circuit]);
    assert!(of_kind(&records(&o), "diag").iter().any(|p| p["code"] == "E_SUBCKT_PORTS"), "{}", text(&o));

    let plan = "lib/tpl_draft-plan";
    write(&lib.root.join(plan).join("tpl.yaml"), &TPL_YAML.replace("vin: 9.0e-1", "typo: 9.0e-1"));
    let o = tpl(&lib, &["--json", "check", plan]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("typo"), "{}", text(&o));
}

#[test]
fn sealed_plans_keep_unknown_statistics_but_reject_known_errors() {
    let lib = library("r10-plan-statistics");
    let run = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-k", "-o", "initial"]);
    assert!(run.status.success(), "{}", text(&run));
    let plan = one(&lib.lib, "tpl_");
    let original = read(&plan.join("tpl.yaml"));
    for (label, config, status) in [("future", "seed: 7, future: 1", 0), ("bad-seed", "seed: wrong", 1)] {
        let name = hand_made(
            &lib.lib,
            "tpl",
            &[("toa.yaml", read(&plan.join("toa.yaml"))), ("tpl.yaml", original.replace("seed: 7", config))],
        );
        let at = format!("lib/{name}");
        for result in [
            toa(&lib, &["verify", "--types", &at]),
            tpl(&lib, &["check", &at]),
            tpl(&lib, &["assemble", &at, "-t", "gain/tt/mc3", "--mode", "batch", "-o", label]),
        ] {
            assert_eq!(result.status.code(), Some(status), "{label}: {}", text(&result));
        }
        assert_eq!(lib.root.join(label).join("input.scs").exists(), status == 0);
    }
}

#[test]
fn model_inputs_ignore_extensions_but_keep_sections() {
    let lib = library("r11-models");
    let run = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-k", "-o", "initial"]);
    assert!(run.status.success(), "{}", text(&run));
    let created = evd(&lib, &["new", "initial", "--json"]);
    assert!(created.status.success(), "{}", text(&created));
    let draft = lib.root.join(of_kind(&records(&created), "record")[0]["draft"].as_str().unwrap());
    let filled = read(&draft.join("evd.yaml"))
        .replace("version: TOA-FILL-IN", "version: '99.1'")
        .replace("command: TOA-FILL-IN", "command: spectre input.scs")
        .replace("gain: TOA-FILL-IN", "gain: 1.0")
        .replace("- {path: TOA-FILL-IN, format: TOA-FILL-IN}", "- {path: evidence/point.csv, format: table}");
    assert!(filled.contains("section: tt"), "{filled}");
    let object = |yaml| {
        hand_made(
            &lib.root,
            "evd",
            &[
                ("toa.yaml", read(&draft.join("toa.yaml"))),
                ("evd.yaml", yaml),
                ("evidence/point.csv", "gain\n1.0\n".into()),
            ],
        )
    };
    let original = object(filled.clone());
    let mut failures = Vec::new();
    for (label, section, status) in [("extension", "section: tt, future: 1", 0), ("wrong-section", "section: ss", 1)] {
        let name = object(filled.replace("section: tt", section));
        for result in [toa(&lib, &["verify", "--types", &name]), evd(&lib, &["assemble", &name, "-o", label])] {
            if result.status.code() != Some(status) || status == 1 && !text(&result).contains("E_EVD_TEST") {
                failures.push(format!("{label}: {}", text(&result)));
            }
        }
        let wrote_netlist = lib.root.join(label).join("input.scs").exists();
        assert_eq!(wrote_netlist, lib.root.join(label).exists());
        if wrote_netlist != (status == 0) {
            failures.push(format!("{label}: wrong output-directory state"));
        }
        let compare = evd(&lib, &["compare", &original, &name, "--json"]);
        assert!(compare.status.success(), "{}", text(&compare));
        let records = records(&compare);
        let got = &of_kind(&records, "compare")[0];
        let differences = got["differences"].as_array().unwrap();
        if usize::try_from(status).ok() != Some(differences.len())
            || status == 1 && differences[0]["field"] != "conditions.models"
        {
            failures.push(format!("{label}: {got}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn plan_models_merge_by_file_and_section() {
    let lib = library("r12-models");
    let initial = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-k", "-o", "initial"]);
    assert!(initial.status.success(), "{}", text(&initial));
    let plan = one(&lib.lib, "tpl_");
    let yaml = read(&plan.join("tpl.yaml"));
    let manifest = read(&plan.join("toa.yaml"));
    let make_plan = |extra: &str| {
        let yaml = yaml.replace(
            "hot: {options: {temp: 125}}",
            &format!("hot: {{options: {{temp: 125}}, models: [{{file: models.scs, section: tt{extra}}}]}}"),
        );
        hand_made(&lib.lib, "tpl", &[("toa.yaml", manifest.clone()), ("tpl.yaml", yaml)])
    };
    let extended = make_plan(", future: 1");
    for (label, name) in [("control", make_plan("")), ("extension", extended.clone())] {
        let run = tpl(&lib, &["assemble", &format!("lib/{name}"), "-t", "gain/tt/hot", "-o", label]);
        assert!(run.status.success(), "{label}: {}", text(&run));
        let top = read(&lib.root.join(label).join("input.scs"));
        assert_eq!(
            top.lines().filter(|l| l.ends_with("/machine/models.scs\" section=tt")).count(),
            1,
            "{label}: {top}"
        );
    }

    let created = evd(&lib, &["new", "initial", "--json"]);
    assert!(created.status.success(), "{}", text(&created));
    let draft = lib.root.join(of_kind(&records(&created), "record")[0]["draft"].as_str().unwrap());
    let original = plan.file_name().unwrap().to_str().unwrap();
    let filled = read(&draft.join("evd.yaml"))
        .replace(original, &extended)
        .replace("version: TOA-FILL-IN", "version: '99.1'")
        .replace("command: TOA-FILL-IN", "command: spectre input.scs")
        .replace("gain: TOA-FILL-IN", "gain: 1.0")
        .replace("- {path: TOA-FILL-IN, format: TOA-FILL-IN}", "- {path: evidence/point.csv, format: table}");
    let record = hand_made(
        &lib.root,
        "evd",
        &[
            ("toa.yaml", read(&draft.join("toa.yaml")).replace(original, &extended)),
            ("evd.yaml", filled),
            ("evidence/point.csv", "gain\n1.0\n".into()),
        ],
    );
    for result in [toa(&lib, &["verify", "--types", &record]), evd(&lib, &["assemble", &record, "-o", "rerun"])] {
        assert!(result.status.success(), "{}", text(&result));
    }
    assert!(lib.root.join("rerun/input.scs").is_file());
}

#[test]
fn sealed_run_owners_are_checked_before_writing() {
    let lib = library("r10-owner");
    let run = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-k", "-o", "initial"]);
    assert!(run.status.success(), "{}", text(&run));
    let plan = one(&lib.lib, "tpl_");
    let plan_yaml = read(&plan.join("tpl.yaml"));
    let (label, args, good) = ("plan-bad", "gain/tt/hot", plan.file_name().unwrap().to_str().unwrap());
    let bad = hand_made(
        &lib.lib,
        "tpl",
        &[
            ("toa.yaml", read(&plan.join("toa.yaml"))),
            ("tpl.yaml", plan_yaml.replace("    probes:", "    requirements: {gain: {max: wrong}}\n    probes:")),
        ],
    );
    let good = tpl(&lib, &["assemble", &format!("lib/{good}"), "-t", args, "-o", "plan-good"]);
    assert!(good.status.success(), "{}", text(&good));
    let result = tpl(&lib, &["assemble", &format!("lib/{bad}"), "-t", args, "-o", label]);
    assert_eq!(result.status.code(), Some(1), "{}", text(&result));
    assert!(text(&result).contains("E_RUN_FIELD"), "{}", text(&result));
    assert!(!lib.root.join(label).exists());

    let created = evd(&lib, &["new", "initial", "--json"]);
    assert!(created.status.success(), "{}", text(&created));
    let draft = lib.root.join(of_kind(&records(&created), "record")[0]["draft"].as_str().unwrap());
    let y = read(&draft.join("evd.yaml"))
        .replace("version: TOA-FILL-IN", "version: '99.1'")
        .replace("command: TOA-FILL-IN", "command: spectre input.scs")
        .replace("gain: TOA-FILL-IN", "gain: 1.0")
        .replace("- {path: TOA-FILL-IN, format: TOA-FILL-IN}", "- {path: evidence/point.csv, format: table}");
    let (before, env_and_metrics) = y.split_once("environment:\n").unwrap();
    let (_, after) = env_and_metrics.split_once("metrics:\n").unwrap();
    let without = format!("{before}metrics:\n{after}");
    for (label, yaml, ok) in [("evd-good", y, true), ("evd-bad", without, false)] {
        let name = hand_made(
            &lib.root,
            "evd",
            &[
                ("toa.yaml", read(&draft.join("toa.yaml"))),
                ("evd.yaml", yaml),
                ("evidence/point.csv", "gain\n1.0\n".into()),
            ],
        );
        let result = evd(&lib, &["assemble", &name, "-o", label]);
        assert_eq!(result.status.code(), Some(i32::from(!ok)), "{}", text(&result));
        assert_eq!(lib.root.join(label).join("input.scs").exists(), ok);
        if !ok {
            // said once, though the field definition and the type's check both miss it (code
            // review E11)
            let t = text(&result);
            let said = t.lines().filter(|l| l.contains("E_RUN_FIELD") && l.contains("environment")).count();
            assert_eq!(said, 1, "{t}");
        }
    }
}

#[test]
fn probes_compare_in_the_language_at_the_reference() {
    let lib = library("r10-probes");
    let tbn = lib.lib.join("tbn_draft-gain");
    write(
        &tbn.join("tbn.yaml"),
        &TBN_YAML.replace(
            "- {name: mid, description: The node between the stages}",
            "- {name: mid, description: The node between the stages}\n- {name: MID, description: Output}",
        ),
    );
    write(&lib.lib.join("tpl_draft-plan/tpl.yaml"), &TPL_YAML.replace("probes: {mid: m}", "probes: {mid: m, MID: z}"));
    let args = |out| ["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-o", out];
    write(&tbn.join("tb.scs"), &TB_SCS.replace("save out I0.mid", "save out I0.mid I0.MID"));
    let ok = tpl(&lib, &args("spectre"));
    assert!(ok.status.success(), "{}", text(&ok));
    let t = read(&one(&lib.root.join("spectre/src"), "tbn-").join("tb.scs"));
    assert!(t.contains("I0.toa_dut.m I0.toa_dut.z"), "{t}");
    write(
        &tbn.join("tb.scs"),
        &TB_SCS.replace("save out I0.mid", "simulator lang=spice\n.save v(I0.Mid)\nsimulator lang=spectre"),
    );
    let bad = tpl(&lib, &args("mixed"));
    assert_eq!(bad.status.code(), Some(1), "{}", text(&bad));
    assert!(text(&bad).contains("E_RUN_PROBE") && text(&bad).contains("ambiguous"), "{}", text(&bad));
    assert!(!lib.root.join("mixed").exists());
}

/// A probe through an instance of a Verilog-A module whose parameters are written right after
/// its name, `inner#(.k(2)) x1 (…)`, reaches the nets of `inner`, as it does with a space before
/// the `#` (codex-t1): the module of the instance is `inner`, not `inner#`.
#[test]
fn a_probe_through_an_instance_with_its_parameters_written_close() {
    let lib = library("probe-close");
    let buf = lib.lib.join("ckt_draft-buf");
    write(&buf.join("toa.yaml"), &BUF.replace("  - ckt_draft-core\n", ""));
    let _ = std::fs::remove_file(buf.join("buf.scs"));
    let _ = std::fs::remove_dir_all(buf.join("parts"));
    write(&buf.join("ckt.yaml"), "ifc: ifc_draft-buf\nsubckt: buf\nform: ideal\nfiles:\n  netlist: [buf.va]\n");
    write(&lib.lib.join("tpl_draft-plan/tpl.yaml"), &TPL_YAML.replace("probes: {mid: m}", "probes: {mid: x1.n}"));
    for (label, written) in [("close", "inner#(.k(2)) x1 (a, z);"), ("apart", "inner #(.k(2)) x1 (a, z);")] {
        write(
            &buf.join("buf.va"),
            &format!(
                "`include \"disciplines.vams\"\nmodule inner(p, q);\n  inout p, q;\n  electrical p, q, n;\n  \
                 parameter real k = 1;\n  resistor #(.r(k)) r0 (p, n);\n  resistor #(.r(k)) r1 (n, q);\nendmodule\n\
                 module buf(a, z, vdd, vss);\n  inout a, z, vdd, vss;\n  electrical a, z, vdd, vss;\n  {written}\nendmodule\n"
            ),
        );
        let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-o", label]);
        assert!(o.status.success(), "{label}: {}", text(&o));
        let t = read(&one(&lib.root.join(format!("{label}/src")), "tbn-").join("tb.scs"));
        assert!(t.contains("I0.toa_dut.x1.n"), "{label}: {t}");
    }
}

/// An instance of the socket in a Verilog-A module the testbench includes is never run, however
/// it is written (codex-t1): `dut_block#(.k(1))` is of `dut_block`, with attributes before it or
/// not.
#[test]
fn a_socket_in_an_included_module_is_not_run() {
    let lib = library("socket-close");
    let tbn = lib.lib.join("tbn_draft-gain");
    write(&tbn.join("tbn.yaml"), &TBN_YAML.replace("netlist: [tb.scs]", "netlist: [tb.scs, wrap.va]"));
    write(&tbn.join("tb.scs"), &TB_SCS.replace("dc1 dc", "ahdl_include \"wrap.va\"\nw0 (in out2 vdd 0) wrap\ndc1 dc"));
    for (label, written) in [
        ("close", "dut_block#(.k(1)) x0 (a, z, vdd, vss);"),
        ("attributes-close", "(* keep *) dut_block#(.k(1)) x0 (a, z, vdd, vss);"),
        ("attributes-apart", "(* keep *) dut_block #(.k(1)) x0 (a, z, vdd, vss);"),
    ] {
        write(
            &tbn.join("wrap.va"),
            &format!(
                "`include \"disciplines.vams\"\nmodule wrap(a, z, vdd, vss);\n  inout a, z, vdd, vss;\n  \
                 electrical a, z, vdd, vss;\n  {written}\nendmodule\n"
            ),
        );
        let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-o", label]);
        assert_eq!(o.status.code(), Some(1), "{label}: {}", text(&o));
        assert!(
            text(&o).contains("E_RUN_TBN") && text(&o).contains("the instance x0 of dut_block"),
            "{label}: {}",
            text(&o)
        );
        assert!(!lib.root.join(label).exists(), "{label}");
    }
}

#[test]
fn mixed_language_probe_references_need_a_unique_instance() {
    let lib = library("r11-instances");
    let tb = lib.lib.join("tbn_draft-gain/tb.scs");
    let args = |out| ["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-o", out];
    let upper = "I0 (in out vdd 0) dut_block";
    let lower = "i0 (in other vdd 0) dut_block";
    let bad = TB_SCS.replace("save out I0.mid", "simulator lang=spice\n.save v(i0.mid)\nsimulator lang=spectre");
    let mut failures = Vec::new();
    for (label, instances) in [("upper-first", [upper, lower]), ("lower-first", [lower, upper])] {
        write(&tb, &bad.replace(upper, &instances.join("\n")));
        let result = tpl(&lib, &args(label));
        let diagnostic = text(&result);
        if result.status.code() != Some(1)
            || !diagnostic.contains("E_RUN_PROBE")
            || !diagnostic.contains("socket instances: I0, i0")
            || lib.root.join(label).exists()
        {
            failures.push(format!("{label}: {diagnostic}"));
        }
    }
    write(&tb, &bad);
    let result = tpl(&lib, &args("single-instance"));
    assert!(result.status.success(), "{}", text(&result));
    let t = read(&one(&lib.root.join("single-instance/src"), "tbn-").join("tb.scs"));
    assert!(t.contains("v(I0.toa_dut.m)"), "{t}");

    let spectre = TB_SCS.replace(upper, &format!("{upper}\n{lower}")).replace("I0.mid", "I0.mid i0.mid");
    write(&tb, &spectre);
    let result = tpl(&lib, &args("case-sensitive"));
    assert!(result.status.success(), "{}", text(&result));
    let t = read(&one(&lib.root.join("case-sensitive/src"), "tbn-").join("tb.scs"));
    assert!(t.contains("I0.toa_dut.m i0.toa_dut.m"), "{t}");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn monte_carlo_analysis_may_be_in_a_top_level_sweep() {
    let lib = library("r11-analysis");
    let tb = lib.lib.join("tbn_draft-gain/tb.scs");
    for (block, status) in [("sweep", 0), ("altergroup", 1), ("montecarlo", 1)] {
        write(&tb, &TB_SCS.replace("dc1 dc", &format!("outer {block} {{\ntr tran\n}}\ndc1 dc")));
        let result =
            tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/mc3", "--mode", "batch", "-o", block]);
        assert_eq!(result.status.code(), Some(status), "{block}: {}", text(&result));
        let output = lib.root.join(block);
        if status == 0 {
            let t = read(&one(&output.join("src"), "tbn-").join("tb.scs"));
            assert!(t.contains("{\nouter sweep {\ntr tran\n}\ndc1 dc\n}"), "{t}");
        } else {
            assert!(text(&result).contains("E_RUN"), "{}", text(&result));
            assert!(!output.exists());
        }
    }
}

/// Freezing that fails after it froze a draft gives up the names it held (codex-r9, gemini-r2):
/// no lock file is left beside the drafts, and `toa verify` finds nothing left over. Here the
/// library is a git repository that ignores a file of the bench, so git's check of its object
/// fails once the objects are written (7.1 step 3.4).
#[test]
fn a_failed_freeze_leaves_no_lock() {
    let lib = library("freeze-lock");
    let git = |args: &[&str]| {
        let o = Command::new("git").args(args).current_dir(&lib.root).env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
        assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    };
    git(&["init", "--quiet"]);
    write(&lib.root.join(".gitattributes"), "* -text\n");
    write(&lib.root.join(".gitignore"), "analyze.py\n");
    let o = tpl(&lib, &["assemble", "lib/tpl_draft-plan", "-t", "gain/tt/hot", "-k", "-o", "r"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("E_SEAL_GIT_HASH"), "{}", text(&o));
    let left: Vec<String> = std::fs::read_dir(&lib.lib)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with(".toa-tmp-"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
    let o = toa(&lib, &["verify", "lib"]);
    assert!(!text(&o).contains("W_LEFTOVER"), "{}", text(&o));
}

/// The testbench of two records compared is on this machine and cannot be used (code review E8,
/// gemini; codex-s5): `compare` says so, never that it is not here and is to be fetched. A draft
/// whose type file is not a file is there and not read; an object whose files are not its name
/// is found and does not verify. Both stop the command as before.
#[test]
fn a_testbench_here_and_not_used_is_said_so() {
    let root = temp("compare-here");
    let lib = Lib { lib: root.join("lib"), root };
    let object = format!("tbn_{}", "1".repeat(40));
    for (tbn, broken) in [
        ("tbn_draft-t", "is here, but tbn_draft-t/tbn.yaml is not read"),
        (object.as_str(), "was found, but does not verify"),
    ] {
        let d = lib.root.join(tbn);
        let _ = std::fs::remove_dir_all(lib.root.join("evd_draft-a"));
        let _ = std::fs::remove_dir_all(lib.root.join("evd_draft-b"));
        write(&d.join("toa.yaml"), TBN);
        if tbn.contains("_draft-") {
            std::fs::create_dir_all(d.join("tbn.yaml")).unwrap();
        } else {
            write(&d.join("tbn.yaml"), TBN_YAML);
        }
        for r in ["a", "b"] {
            write(
                &lib.root.join(format!("evd_draft-{r}/toa.yaml")),
                "toa: 1\ntype: evd\nlicense: MIT\ntitle: A record\n",
            );
            write(&lib.root.join(format!("evd_draft-{r}/evd.yaml")), &format!("tbn: {tbn}\n"));
        }
        let o = evd(&lib, &["compare", "evd_draft-a", "evd_draft-b"]);
        assert_eq!(o.status.code(), Some(1), "{tbn}: {}", text(&o));
        assert!(text(&o).contains(&format!("the testbench {tbn} {broken}")), "{tbn}: {}", text(&o));
        assert!(!text(&o).contains("fetch it first"), "{tbn}: {}", text(&o));
        // both records find the same copy: its reason is said once (codex-t7)
        if !tbn.contains("_draft-") {
            assert_eq!(text(&o).matches("is here but does not verify").count(), 1, "{}", text(&o));
        }
    }
}

#[test]
fn package_path_usage() {
    let lib = library("path-usage");
    for args in [
        ["verify", "lib", "--rnl-path", "machine"],
        ["check", "lib", "--rnl-path", "machine"],
        ["seal", "lib", "--rnl-path", "absent"],
        ["seal", "lib", "--rnl-path", "machine/models.scs"],
    ] {
        let o = toa(&lib, &args);
        assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("machine", lib.root.join("link")).unwrap();
        assert_eq!(toa(&lib, &["seal", "lib", "--rnl-path", "link"]).status.code(), Some(2));
    }
}

#[test]
fn package_paths_across_commands() {
    if toa_repo::tools::Tools::from_env().rnl_available().is_err() {
        return;
    }
    let lib = library("path-checks");
    let import = r#"@USE-PACKAGE(name="demo", version="1.0")"#;
    let header =
        |use_: &str| format!("// circuit\n// @RNL(type=\"header\") {{ @VERSION(\"0.4\"); {use_} }}\n{CORE_SCS}");
    let net = lib.lib.join("ckt_draft-core/core.scs");
    write(&net, &header(import));
    let symbol = lib.lib.join("ifc_draft-buf/symbol.rnl");
    write(
        &symbol,
        r#"@RNL(type="header") { @VERSION("0.4"); @PACKAGE(name="buf-sym", version="0.4"); @USE-PACKAGE(name="extra", version="1.0") }
@RNL { $BUF = @DEFINE-SYMBOL {
(-2,0) @PIN(terminal=1, direction="left");
(2,0) @PIN(terminal=2, direction="right");
(0,2) @PIN(terminal=3, direction="up");
(0,-2) @PIN(terminal=4, direction="down")
} }
"#,
    );
    let pkg = r#"@RNL(type="header") { @VERSION("0.4"); @PACKAGE(name="demo", version="1.0") }
@RNL { $SYM = @DEFINE-SYMBOL { (0, 0) @PIN(terminal=1, direction="up") } }
"#;
    write(&lib.root.join("first/ext.rnl"), pkg);
    write(&lib.root.join("second/1.0/extra.rnl"), &pkg.replace("demo", "extra"));
    let check = ["ckt", "check", "lib/ckt_draft-core"];
    let o = toa(&lib, &check);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("E_CKT_RNL") && text(&o).contains("RNL2205"), "{}", text(&o));
    let run = |args: &[&str]| toa(&lib, &[args, &["--json", "--rnl-path", "first", "--rnl-path", "second"]].concat());
    for path in ["../ext.rnl", "../rnl-path-0/ext.rnl"] {
        write(&net, &header(&format!(r#"@USE-PACKAGE(name="demo", version="1.0", path="{path}")"#)));
        let o = run(&check);
        assert!(o.status.code() == Some(1) && text(&o).contains("RNL2207"), "{}", text(&o));
    }
    write(&net, &header(import));
    let expected = toa_repo::fs::verify_dir(symbol.parent().unwrap()).unwrap().hash.unwrap();
    for args in [
        &check[..],
        &["ifc", "check", "lib/ifc_draft-buf"],
        &["seal", "lib"],
        &["verify", "--types", "lib"],
        &["check", "--types", "lib"],
    ] {
        if args[0] == "check" {
            write(&lib.lib.join(".gitattributes"), "* -text\n");
            let published = toa(&lib, &["source", "lib", "--publish", "--to", "https://example.org/lib.git"]);
            assert!(published.status.success(), "{}", text(&published));
        }
        let o = run(args);
        assert!(
            o.status.success() && !text(&o).contains("E_CKT_RNL") && !text(&o).contains("E_IFC_RNL"),
            "{args:?}: {}",
            text(&o)
        );
    }
    assert!(lib.lib.join(format!("ifc_{expected}")).is_dir());
}

#[test]
fn spice_mc_warns_but_seals() {
    let lib = library("mc-warning");
    let check = || tpl(&lib, &["check", "lib/tpl_draft-plan", "--json"]);
    let count = |o: Output| {
        assert!(o.status.success(), "{}", text(&o));
        records(&o)
            .iter()
            .filter(|r| r["code"] == "W_TPL_MC_SPICE")
            .inspect(|r| {
                assert_eq!(r["level"], "warning");
                assert_eq!(r["spec"], "D.3");
            })
            .count()
    };
    assert_eq!(count(check()), 0);
    let tb = lib.lib.join("tbn_draft-gain");
    write(&tb.join("tbn.yaml"), &TBN_YAML.replace("tb.scs", "tb.sp"));
    std::fs::rename(tb.join("tb.scs"), tb.join("tb.sp")).unwrap();
    write(&tb.join("tb.sp"), "* gain\nX0 in out vdd 0 dut_block\n");
    let plan = lib.lib.join("tpl_draft-plan/tpl.yaml");
    write(&plan, &TPL_YAML.replace("- [gain, tt, mc3]\n", ""));
    assert_eq!(count(check()), 0);
    write(&plan, TPL_YAML);
    assert_eq!(count(check()), 1);
    assert_eq!(count(toa(&lib, &["seal", "lib", "--json"])), 1);
}
