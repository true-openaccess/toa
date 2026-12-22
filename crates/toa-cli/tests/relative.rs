//! Portability and binding regressions for the Laylark assembly mode.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use toa_repo::assemble::{assemble_circuit_relative, read_found, Found, Objects, RelativeCircuit, RelativeFormat};

struct Library {
    dir: PathBuf,
    objects: BTreeMap<String, Found>,
}

impl Library {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("toa-relative-{}-{id}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        Self { dir, objects: BTreeMap::new() }
    }

    fn ckt(
        &mut self,
        name: &str,
        hash: &str,
        subckt: &str,
        roots: &str,
        uses: &[(&str, &str)],
        files: &[(&str, &str)],
    ) {
        let dir = self.dir.join(name);
        let deps = uses.iter().map(|(_, n)| *n).collect::<Vec<_>>();
        let manifest =
            format!("toa: 1\ntype: ckt\nlicense: MIT\ntitle: Portable {name}\ndependencies:\n  toa: {deps:?}\n");
        write(&dir.join("toa.yaml"), &manifest);
        let uses = if uses.is_empty() {
            String::new()
        } else {
            format!("uses:\n{}", uses.iter().map(|(key, value)| format!("  {key}: {value}\n")).collect::<String>())
        };
        write(&dir.join("ckt.yaml"), &format!("subckt: {subckt}\nfiles:\n  netlist: {roots}\n{uses}"));
        for (p, t) in files {
            write(&dir.join(p), t);
        }
        self.objects.insert(name.to_owned(), read_found(name, &format!("ckt_{hash}"), &dir).unwrap());
    }

    fn assemble(&mut self, format: Option<RelativeFormat>) -> RelativeCircuit {
        assemble_circuit_relative("ckt_draft-top", self, format).unwrap_or_else(|errors| panic!("{errors:#?}"))
    }

    fn rejected(&mut self, format: Option<RelativeFormat>, why: &str) {
        let errors = assemble_circuit_relative("ckt_draft-top", self, format).unwrap_err();
        assert!(errors.iter().any(|p| p.message.contains(why)), "expected {why:?}, got {errors:#?}");
    }
}

impl Objects for Library {
    fn find(&mut self, name: &str) -> Result<Found, String> {
        self.objects.get(name).cloned().ok_or_else(|| format!("no object {name}"))
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn contents<'a>(plan: &'a RelativeCircuit, name: &str) -> &'a str {
    &plan.circuit.written.iter().find(|(path, _)| path == name).unwrap_or_else(|| panic!("{name}")).1
}

fn src(hash_letter: &str, member: &str) -> String {
    format!("src/ckt-{}/{member}", hash_letter.repeat(40))
}

#[test]
fn calls_cross_both_ways_and_includes_are_relative_to_the_including_file() {
    let mut lib = Library::new();
    lib.ckt(
        "ckt_draft-top",
        &"1".repeat(40),
        "root",
        "[top.cir, helper.scs]",
        &[("stage_alias", "ckt_draft-stage")],
        &[
            ("top.cir", ".include './nested/one.inc'\n.subckt ROOT a b\nX1 a b STAGE_ALIAS\n.ends ROOT\n"),
            ("nested/one.inc", ".include ./two\n"),
            ("nested/two", ".param sample=1\n"),
            ("helper.scs", "subckt helper (a b)\nends helper\n"),
        ],
    );
    lib.ckt(
        "ckt_draft-stage",
        &"2".repeat(40),
        "stage",
        "[stage.scs]",
        &[("input_alias", "ckt_draft-amp")],
        &[("stage.scs", "subckt Stage (a b)\nI1 (a b) input_alias\nends Stage\n")],
    );
    lib.ckt("ckt_draft-amp", &"3".repeat(40), "amp", "[amp.net]", &[], &[("amp.net", ".subckt AMP a b\n.ends AMP\n")]);
    let plan = lib.assemble(None);
    assert_eq!(plan.format, RelativeFormat::Spectre);
    assert_eq!(&plan.circuit.subckt, "root");
    let top = contents(&plan, "input.scs");
    let want = [
        "simulator lang=spice".to_owned(),
        format!(".include \"{}\"", src("1", "top.cir")),
        "simulator lang=spectre".to_owned(),
        format!("include \"{}\"", src("1", "helper.scs")),
        format!("include \"{}\"", src("2", "stage.scs")),
        "simulator lang=spice".to_owned(),
        format!(".include \"{}\"", src("3", "amp.net")),
    ];
    assert_eq!(top.lines().skip(1).collect::<Vec<_>>(), want);
    assert_eq!(
        contents(&plan, &src("1", "top.cir")),
        ".include \"nested/one.inc\"\n.subckt ROOT a b\nX1 a b stage__22222222\n.ends ROOT\n"
    );
    assert_eq!(contents(&plan, &src("1", "nested/one.inc")), ".include \"two\"\n");
    assert_eq!(contents(&plan, &src("1", "nested/two")), ".param sample=1\n");
    assert_eq!(
        contents(&plan, &src("2", "stage.scs")),
        "subckt stage__22222222 (a b)\nI1 (a b) amp\nends stage__22222222\n"
    );
    assert_eq!(contents(&plan, &src("3", "amp.net")), ".subckt AMP a b\n.ends AMP\n");
    assert_eq!(plan.circuit.written.len(), 7);
}

#[test]
fn inherited_spectre_keeps_black_boxes_and_models_when_names_are_allocated() {
    let mut lib = Library::new();
    lib.ckt(
        "ckt_draft-top",
        &"1".repeat(40),
        "Top",
        "[top.scs]",
        &[("viaA", "ckt_draft-amp")],
        &[
            ("top.scs", "include \"nested/defs.inc\"\nsubckt Top (a b)\nI1 (a b) viaA\nI2 (a b) helper\nends Top\n"),
            (
                "nested/defs.inc",
                "include \"switch.inc\"\nmodel device resistor\nsubckt helper (a b)\nI3 (a b) amp\nI4 (a b) amp__aaaaaaaa\nI5 (a b) device\nends helper\n",
            ),
            ("nested/switch.inc", "simulator lang=spice\n.param test=1\n"),
        ],
    );
    lib.ckt(
        "ckt_draft-amp",
        &"a".repeat(40),
        "AMP",
        "[amp.sp]",
        &[],
        &[("amp.sp", ".subckt AMP a b\nX1 a b DEVICE\n.ends AMP\n.subckt DEVICE a b\n.ends DEVICE\n")],
    );
    let plan = lib.assemble(None);
    let final_amp = format!("amp__{}", "a".repeat(40));
    let top = contents(&plan, &src("1", "top.scs"));
    assert!(top.contains(&format!("I1 (a b) {final_amp}\n")));
    assert!(top.contains("I2 (a b) helper\n"));
    let included = contents(&plan, &src("1", "nested/defs.inc"));
    assert!(included.contains("I3 (a b) amp\nI4 (a b) amp__aaaaaaaa\nI5 (a b) device\n"));
    let dep = contents(&plan, &src("a", "amp.sp"));
    assert!(dep.contains(&format!(".subckt {final_amp} a b\n")));
    assert!(dep.contains("X1 a b device__aaaaaaaa\n"));
    assert!(dep.contains(".subckt device__aaaaaaaa a b\n"));
}

#[test]
fn only_the_designated_top_subcircuit_is_protected() {
    let mut lib = Library::new();
    lib.ckt(
        "ckt_draft-top",
        &"1".repeat(40),
        "Top",
        "[top.scs]",
        &[("viaA", "ckt_draft-amp")],
        &[("top.scs", "subckt Top (a b)\nI0 (a b) Aux\nI1 (a b) viaA\nends Top\nsubckt Aux (a b)\nends Aux\n")],
    );
    lib.ckt(
        "ckt_draft-amp",
        &"2".repeat(40),
        "Aux",
        "[amp.scs]",
        &[],
        &[("amp.scs", "subckt Aux (a b)\nI0 (a b) TOP\nends Aux\nsubckt Top (a b)\nends Top\n")],
    );
    let plan = lib.assemble(None);
    let top = contents(&plan, &src("1", "top.scs"));
    assert!(top.starts_with("subckt Top (a b)\n"));
    assert!(top.contains("I0 (a b) aux__11111111\nI1 (a b) aux__22222222\nends Top\n"));
    assert!(top.contains("subckt aux__11111111 (a b)\nends aux__11111111\n"));
    let child = contents(&plan, &src("2", "amp.scs"));
    assert!(child.contains("I0 (a b) TOP\n"));
    assert!(child.contains("subckt top__22222222 (a b)\n"));
    let mut lib2 = Library::new();
    lib2.ckt(
        "ckt_draft-top",
        &"3".repeat(40),
        "Aux",
        "[only.scs]",
        &[],
        &[("only.scs", "subckt Aux (a b)\nends Aux\n")],
    );
    assert_eq!(lib2.assemble(None).circuit.subckt, "Aux");
}

#[test]
fn an_immutable_top_name_rejects_capture_and_loss_of_a_known_binding() {
    for model in ["", "model amp resistor\n"] {
        let mut lib = Library::new();
        lib.ckt(
            "ckt_draft-top",
            &"1".repeat(40),
            "AMP",
            "[top.sp]",
            &[("child", "ckt_draft-child")],
            &[("top.sp", ".subckt AMP a b\nX1 a b child\n.ends AMP\n")],
        );
        let dep = format!("{model}subckt child (a b)\nI0 (a b) amp\nends child\n");
        lib.ckt("ckt_draft-child", &"2".repeat(40), "child", "[child.scs]", &[], &[("child.scs", &dep)]);
        lib.rejected(None, "instance I0 (master \"amp\"): portable assembly cannot preserve its original binding");
    }

    let mut lib = Library::new();
    lib.ckt(
        "ckt_draft-top",
        &"1".repeat(40),
        "Top",
        "[top.scs, helper.sp]",
        &[],
        &[("top.scs", "subckt Top (a b)\nends Top\n"), ("helper.sp", ".subckt helper a b\nX1 a b TOP\n.ends helper\n")],
    );
    lib.rejected(None, "instance X1 (master \"TOP\"): portable assembly cannot preserve its original binding");
}

#[test]
fn spectre_and_cdl_check_the_designated_name_exactly() {
    for (format, file, text) in [
        (RelativeFormat::Spectre, "top.scs", "subckt OTA (a b)\nends OTA\n"),
        (RelativeFormat::Cdl, "top.cdl", ".subckt OTA a b\n.ends OTA\n"),
    ] {
        let mut lib = Library::new();
        lib.ckt("ckt_draft-top", &"1".repeat(40), "ota", &format!("[{file}]"), &[], &[(file, text)]);
        lib.rejected(Some(format), "Spectre and CDL require exact case");
    }
}

#[test]
fn indirect_extensions_switches_and_escape_paths_are_checked() {
    for ext in ["va", "VAMS", "v", "SV"] {
        let mut lib = Library::new();
        let leaf = format!("child.{ext}");
        let include = format!("include \"{leaf}\"\n");
        lib.ckt(
            "ckt_draft-top",
            &"1".repeat(40),
            "Top",
            "[top.scs]",
            &[],
            &[
                ("top.scs", "include \"nested/extra.inc\"\nsubckt Top (a b)\nends Top\n"),
                ("nested/extra.inc", &include),
                (&format!("nested/{leaf}"), ""),
            ],
        );
        lib.rejected(None, "Laylark 0.2 does not provide Verilog-A or Verilog netlist adapters");
    }
    for (file, body, diagnostic) in [
        ("bottom.scs", "", "does not allow Spectre"),
        ("bottom.inc", "simulator lang=spectre\n", "does not allow simulator lang switches"),
        ("bottom.inc", "simulator lang = spice\n", "does not allow simulator lang switches"),
        ("../bottom.inc", "", "'..' is not used"),
    ] {
        let mut lib = Library::new();
        let include = format!(".include \"{file}\"\n");
        lib.ckt(
            "ckt_draft-top",
            &"1".repeat(40),
            "Top",
            "[top.cdl]",
            &[],
            &[
                ("top.cdl", ".include \"nested/extra.inc\"\n.subckt Top a b\n.ends Top\n"),
                ("nested/extra.inc", &include),
                ("nested/bottom.inc", body),
                ("nested/bottom.scs", ""),
                ("bottom.inc", "actual member, but the path must not use dot-dot\n"),
            ],
        );
        lib.rejected(Some(RelativeFormat::Cdl), diagnostic);
    }
}

#[test]
fn default_format_sees_an_indirect_scs_but_the_include_keeps_spice() {
    let mut lib = Library::new();
    lib.ckt(
        "ckt_draft-top",
        &"1".repeat(40),
        "top",
        "[top.sp]",
        &[],
        &[
            ("top.sp", ".include path/first.inc\n"),
            ("path/first.inc", ".include second.scs\n"),
            ("path/second.scs", "\u{feff}.SUBCKT Top a b\rX1 a b leaf\r\n.ENDS Top\r\n"),
        ],
    );
    let plan = lib.assemble(None);
    assert_eq!(plan.format, RelativeFormat::Spectre);
    assert!(contents(&plan, "input.scs").contains("simulator lang=spice\n.include "));
    assert_eq!(plan.circuit.subckt, "top");
    assert_eq!(contents(&plan, &src("1", "path/second.scs")), "\u{feff}.SUBCKT Top a b\rX1 a b leaf\r\n.ENDS Top\r\n");
}

#[test]
fn cdl_has_no_switches_and_uses_exact_model_and_subcircuit_names() {
    let mut lib = Library::new();
    lib.ckt(
        "ckt_draft-top",
        &"1".repeat(40),
        "Top",
        "[top.cdl]",
        &[("viaA", "ckt_draft-leaf")],
        &[
            ("top.cdl", ".INCLUDE parts/models.inc\n.SUBCKT Top a b\nX1 a b / viaA $W=2\nX2 a b / Model\n.ENDS Top\n"),
            ("parts/models.inc", "*.GLOBAL GND\n.MODEL Model RES\n"),
        ],
    );
    lib.ckt("ckt_draft-leaf", &"2".repeat(40), "Leaf", "[leaf]", &[], &[("leaf", ".SUBCKT Leaf a b\n.ENDS Leaf\n")]);
    let plan = lib.assemble(Some(RelativeFormat::Cdl));
    assert_eq!(plan.format, RelativeFormat::Cdl);
    assert_eq!(plan.circuit.subckt, "Top");
    let top = contents(&plan, "input.cdl");
    assert!(top.contains(&format!(".include \"{}\"", src("1", "top.cdl"))));
    assert!(top.contains(&format!(".include \"{}\"", src("2", "leaf"))));
    assert!(!top.contains("simulator lang"));
    assert!(contents(&plan, &src("1", "top.cdl")).contains("X1 a b / Leaf $W=2\nX2 a b / Model\n"));
    assert!(contents(&plan, &src("2", "leaf")).contains(".SUBCKT Leaf"));
    write(
        &lib.dir.join("ckt_draft-top/top.cdl"),
        ".include parts/models.inc\n.SUBCKT Top a b\nX1 a b viaA\nX2 a b model\n.ENDS Top\n",
    );
    lib.rejected(Some(RelativeFormat::Cdl), "instance X2 (master \"model\")");
}

#[test]
fn cli_writes_a_relocatable_bundle_and_accepts_explicit_cdl() {
    let lib = Library::new();
    write(&lib.dir.join("ifc_draft-mini/toa.yaml"), "toa: 1\ntype: ifc\nlicense: MIT\ntitle: Miniature interface\n");
    write(
        &lib.dir.join("ifc_draft-mini/ifc.yaml"),
        "module: mini\npins:\n- {name: a, direction: in}\n- {name: b, direction: out}\n",
    );
    let ckt = lib.dir.join("ckt_draft-mini");
    write(
        &ckt.join("toa.yaml"),
        "toa: 1\ntype: ckt\nlicense: MIT\ntitle: Miniature circuit\ndependencies:\n  toa: [ifc_draft-mini]\n",
    );
    write(&ckt.join("ckt.yaml"), "ifc: ifc_draft-mini\nsubckt: Mini\nform: ideal\nfiles:\n  netlist: [entry.cdl]\n");
    write(&ckt.join("entry.cdl"), ".include \"parts/values.inc\"\n.subckt Mini a b\nr1 a b 1k\n.ends Mini\n");
    write(&ckt.join("parts/values.inc"), ".param test=1\n");

    let tool = |options: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_toa-ckt"))
            .current_dir(&lib.dir)
            .args(["assemble", "ckt_draft-mini", "-o", "bundle"])
            .args(options)
            .output()
            .unwrap()
    };
    let dry = tool(&["--relative", "--dry-run"]);
    assert!(dry.status.success(), "{dry:?}");
    assert!(!lib.dir.join("bundle").exists());
    let result = tool(&["--relative"]);
    assert!(result.status.success(), "{result:?}");
    assert!(lib.dir.join("bundle/input.sp").is_file());
    for _ in 0..2 {
        let result = tool(&["--relative", "--format", "cdl"]);
        assert!(result.status.success(), "{result:?}");
    }
    assert!(!lib.dir.join("bundle/input.sp").exists());
    std::fs::rename(&ckt, lib.dir.join("source-away")).unwrap();
    std::fs::rename(lib.dir.join("bundle"), lib.dir.join("moved")).unwrap();
    let dir = lib.dir.join("moved");
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("toa-run.json")).unwrap()).unwrap();
    assert_eq!(json["format"], "cdl");
    assert_eq!(json["subckt"], "Mini");
    assert_eq!(json["top"], "input.cdl");
    for file in json["written"].as_array().unwrap() {
        let rel = file["path"].as_str().unwrap();
        assert!(toa_core::tree::rel_path_problem(rel).is_none());
        let bytes = std::fs::read(dir.join(rel)).unwrap();
        assert_eq!(file["sha256"], toa_repo::rundir::sha256(&bytes));
    }
    let text = std::fs::read_to_string(dir.join("input.cdl")).unwrap();
    let source = text.lines().find_map(|line| line.strip_prefix(".include \"")).unwrap().trim_end_matches('"');
    let ckt_copy = dir.join(source);
    assert!(std::fs::read_to_string(&ckt_copy).unwrap().contains(".include \"parts/values.inc\""));
    assert!(ckt_copy.with_file_name("parts").join("values.inc").is_file());
    let result = tool(&["--format", "cdl"]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("--format requires --relative"), "{result:?}");
}
