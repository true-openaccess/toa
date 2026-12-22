//! The original assemble command is the only producer of these runs.
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};
#[path = "../../../tests/scratch.rs"]
mod scratch;
const NAME: &str = "lay_draft-demo";
const GDS: &[u8] = &[0, 6, 0, 2, 2, 88];

fn fixture() -> (scratch::Scratch, Value) {
    let d = scratch::Scratch::new("toa-lay", "preview");
    let lay = d.join(NAME);
    fs::create_dir_all(lay.join("src")).unwrap();
    fs::write(lay.join("toa.yaml"), "toa: 1\ntype: lay\ntitle: Demo\nlicense: MIT\n").unwrap();
    fs::write(lay.join("lay.yaml"),"kind: laylark\nlanguage: laylark_0_2\nclasses:\n  tech.lyk:Tech: {tech: Tech}\ntechmap:\n  Tech: {abstract: false, source: {self: tech.lyk}, bases: [BaseTech]}\nentries:\n  main.lyk:main: {tech: Tech}\n").unwrap();
    fs::write(lay.join("src/tech.lyk"), "from __future__ import laylark_0_2\nclass Tech(BaseTech):\n    pass\n")
        .unwrap();
    fs::write(lay.join("src/main.lyk"),"from __future__ import laylark_0_2\nload('./tech.lyk', 'Tech')\n@entry(tech=Tech, dbu=0.001, grid=0.005, netlists={'sch':'input.sp'})\ndef main():\n    pass\n").unwrap();
    fs::write(d.join("top.sp"), "* example\r\n").unwrap();
    fs::write(d.join("pad.gds"), GDS).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_toa-lay"))
        .current_dir(&d)
        .args([
            "assemble",
            NAME,
            "--offline",
            "--no-workspace",
            "-o",
            "run",
            "--copy-netlists",
            "--netlist",
            "sch=top.sp",
            "--gds-file",
            "ip/pad.gds=pad.gds",
        ])
        .output()
        .unwrap();
    assert!(o.status.success(), "{o:?}");
    let cfg: Value = serde_json::from_slice(&fs::read(d.join("run/eval-config.json")).unwrap()).unwrap();
    (d, cfg)
}

fn invoke(d: &Path, mode: &str, flags: &[&str], error: &str) -> Value {
    let o = Command::new(env!("CARGO_BIN_EXE_toa-lay"))
        .current_dir(d)
        .args(["export", "run", "--mode", mode, "--json"])
        .args(flags)
        .output()
        .unwrap();
    let stdout = String::from_utf8(o.stdout).unwrap();
    assert_eq!(o.status.success(), error.is_empty(), "{stdout} {:?}", o.stderr);
    assert!(stdout.contains(error), "{error} missing in {stdout}");
    serde_json::from_str(stdout.lines().next().unwrap()).unwrap()
}

#[test]
fn ordinary_run_and_optional_urls() {
    let (d, c) = fixture();
    let original = fs::read(d.join("run/eval-config.json")).unwrap();
    let info = invoke(&d, "web", &["-n"], "");
    assert!(info["files"].as_array().unwrap().iter().any(|v| v["source"] == "needs-url"));
    invoke(&d, "web", &["-o", "bad.json"], "needs an HTTPS URL");
    assert!(!d.join("bad.json").exists());
    fs::write(d.join("urls.json"), r#"{"ip/pad.gds":"https://example.org/ip/pad.gds"}"#).unwrap();
    for mode in ["mixed", "web"] {
        let file = format!("{mode}.json");
        let mut args = vec!["-o", &file];
        if mode == "web" {
            args.extend(["--map", "urls.json"])
        }
        invoke(&d, mode, &args, "");
        let data = fs::read_to_string(d.join(&file)).unwrap();
        let e: Value = serde_json::from_str(&data).unwrap();
        assert_eq!(e["schema"], "laylark.workspace_envelope");
        assert_eq!(e["schema_version"], "0.1");
        let cfg: Value = serde_json::from_str(e["eval_config"].as_str().unwrap()).unwrap();
        let dir = |v: &Value| &e["directories"][v.as_str().unwrap()];
        let root = dir(&cfg["roots"][NAME]["path"]);
        let net = dir(&cfg["netlist_map"]["sch"]["roots"][0]);
        let gds = dir(&cfg["gds_search_paths"][0]);
        if mode == "mixed" {
            assert_eq!(gds["allow"]["ip/pad.gds"]["size"], 6);
            assert_eq!(gds["path"], c["gds_search_paths"][0]);
            assert!(root["allow"]["main.lyk"].is_object() && net["allow"]["top.sp"].is_object());
        } else {
            assert!(!data.contains("toa-lay"));
            assert!(e["directories"].as_object().unwrap().values().all(|v| v.get("path").is_none()));
            assert!(root["files"]["tech.lyk"]["text"].is_string());
            assert_eq!(net["files"]["top.sp"]["text"], "* example\r\n");
            assert_eq!(gds["files"]["ip/pad.gds"]["src"], "https://example.org/ip/pad.gds");
            assert_eq!(gds["files"]["ip/pad.gds"]["sha256"], toa_repo::rundir::sha256(GDS));
        }
        // Re-export over a previous result.
        invoke(&d, mode, &args, "");
        assert_eq!(fs::read_to_string(d.join(file)).unwrap(), data);
    }
    invoke(&d, "mixed", &["-o", "run/eval-config.json"], "overwrite an input");
    assert_eq!(fs::read(d.join("run/eval-config.json")).unwrap(), original);
}

#[test]
fn embed_to_file_or_pipe() {
    let (d, _) = fixture();
    let pipe = invoke(&d, "embed", &[], "");
    assert_eq!(pipe["kind"], "embed");
    assert_eq!(pipe["attachments_base64"], json!({"b0001":"AAYAAgJY"}));
    assert!(pipe["envelope"].to_string().contains("b0001"));
    assert!(pipe["envelope"]["directories"].as_object().unwrap().values().all(|v| v.get("path").is_none()));
    let file = d.join("debug.jsonl");
    let status = Command::new(env!("CARGO_BIN_EXE_toa-lay"))
        .arg("-C")
        .arg(d.as_os_str())
        .args(["export", "run", "--mode", "embed", "--json"])
        .stdout(fs::File::create(&file).unwrap())
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(serde_json::from_str::<Value>(fs::read_to_string(file).unwrap().lines().next().unwrap()).unwrap(), pipe);
}

#[test]
fn in_place_netlists_only_include_referenced_files() {
    let (d, _) = fixture();
    fs::write(d.join("top.sp"), ".include \"child.sp\"\n").unwrap();
    fs::write(d.join("child.sp"), "* child\n").unwrap();
    fs::write(d.join("private.sp"), "* unrelated\n").unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_toa-lay"))
        .current_dir(&d)
        .args(["assemble", NAME, "--no-workspace", "--netlist", "sch=top.sp", "-o", "run"])
        .output()
        .unwrap();
    assert!(o.status.success(), "{o:?}");
    invoke(&d, "web", &["-o", "plain.json"], "");
    let data = fs::read_to_string(d.join("plain.json")).unwrap();
    assert!(data.contains("* child") && !data.contains("unrelated"));
    invoke(&d, "mixed", &["-o", "child.sp"], "overwrite an input");
    fs::remove_file(d.join("child.sp")).unwrap();
    invoke(&d, "embed", &[], "missing include");
}

#[test]
fn partial_mapping_and_bad_keys() {
    let (d, c) = fixture();
    let root = Path::new(c["roots"][NAME]["path"].as_str().unwrap());
    fs::write(root.join("top.sp"), "* local\n").unwrap();
    for bad in [
        "local",
        "http://example.org/x",
        "https://127.0.0.1/x",
        "https://u@example.org/x",
        "https://example.org/x#y",
        "https://example.org/../x",
    ] {
        fs::write(d.join("map.json"), json!({"tech.lyk":bad}).to_string()).unwrap();
        invoke(&d, "mixed", &["--map", "map.json", "-n"], "HTTPS");
    }
    for (key, error) in [("../other", "unknown"), ("top.sp", "ambiguous")] {
        fs::write(d.join("map.json"), json!({(key):"text"}).to_string()).unwrap();
        invoke(&d, "mixed", &["--map", "map.json", "-n"], error);
    }
    let info = invoke(&d, "mixed", &["-n"], "");
    let path = info["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["path"].as_str().unwrap().ends_with("/top.sp"))
        .unwrap()["path"]
        .as_str()
        .unwrap();
    fs::write(d.join("map.json"), json!({(path):"https://example.org/input.sp"}).to_string()).unwrap();
    invoke(&d, "mixed", &["--map", "map.json", "-o", "result.json"], "");
    assert!(fs::read_to_string(d.join("result.json")).unwrap().contains("https://example.org/input.sp"));
    fs::write(d.join("run/netlists/nl-0001/top.sp"), "changed").unwrap();
    invoke(&d, "embed", &[], "changed input");
}
