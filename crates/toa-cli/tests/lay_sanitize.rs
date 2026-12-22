//! Sanitize through the normal type-tool entry point.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use toa_core::manifest::{self, Node};
use toa_core::object;
use toa_repo::fs as repo_fs;

#[path = "../../../tests/scratch.rs"]
mod scratch;

const INPUT: &str = "lay_draft-private";
const OUTPUT: &str = "lay_draft-public";
const TYPE: &str = "kind: laylark\nlanguage: laylark_0_2\n";
const MAIN: &str = "# SPDX-License-Identifier: MIT\nfrom __future__ import laylark_0_2\n";
const MANIFEST: &str = "toa: 1\ntype: lay\ntitle: A layout\nlicense: MIT\n";
const PRIVATE: &str = "lay_1111111111111111111111111111111111111111";
const PUBLIC: &str = "lay_2222222222222222222222222222222222222222";
const CIRCUIT: &str = "ckt_3333333333333333333333333333333333333333";

fn fixture(label: &str, manifest: &str, layout: &str, main: &str) -> scratch::Scratch {
    let root = scratch::Scratch::new("toa-cli-sanitize", label);
    let input = root.join(INPUT);
    write(input.join("toa.yaml"), manifest);
    write(input.join("lay.yaml"), layout);
    write(input.join("src/main.lyk"), main);
    root
}

fn write(path: PathBuf, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn run(root: &Path, input: &str, output: &str, flags: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_toa-lay"))
        .current_dir(root)
        .args(["sanitize", input, "-o", output, "--no-workspace", "--offline"])
        .args(flags)
        .output()
        .unwrap()
}

fn text(output: &Output) -> String {
    format!("{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

fn read_yaml(root: &Path, file: &str) -> Node {
    manifest::parse_as(&fs::read(root.join(file)).unwrap(), file).unwrap()
}

fn reject(root: &Path, output: &str, flags: &[&str], why: &str) {
    let result = run(root, INPUT, output, flags);
    let msg = text(&result);
    assert!(!result.status.success(), "{msg}");
    assert!(msg.contains(why), "{msg}");
    assert!(!root.join(output).exists());
    assert!(fs::read_dir(root).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with(".toa-tmp-")));
}

#[test]
fn redacts_a_sealed_layout_and_keeps_secondary_dependencies() {
    let m = format!(
        "{MANIFEST}base: {PRIVATE}\ndescription: |\n  First line.\n  Another line.\n\
         dependencies:\n  toa: [{PRIVATE}, {PUBLIC}]\n  file:\n\
         \x20 - {{file: private.lyk, match: [a frozen PDK]}}\n\
         \x20 - {{file: second.lyk, match: [an extra file], note: used indirectly}}\n\
         \x20 - {{file: manual.txt, match: [local only]}}\n\
         references:\n  file:\n  - {{file: notes.txt, note: explains private.lyk}}\n"
    );
    let layout = format!(
        "{TYPE}uses: {{pdk: {{file: private.lyk}}, helper: {PRIVATE}}}\n\
         techmap:\n\
         \x20 Target: {{abstract: false, source: {{file: private.lyk, symbol: VendorTech}}, bases: [Hidden]}}\n\
         \x20 Hidden: {{abstract: true, source: {{object: {PRIVATE}, path: vendor.lyk}}, bases: [Public]}}\n\
         \x20 Public: {{abstract: true, source: {{object: {PUBLIC}, path: public.lyk}}, bases: [BaseTech]}}\n"
    );
    let main = format!("{MAIN}load('@pdk/private.lyk', Target = 'VendorTech')\n");
    let root = fixture("redact", &m, &layout, &main);
    let draft = root.join(INPUT);
    let history = toa_core::history::write(&toa_core::history::of(PRIVATE, None));
    fs::write(draft.join("history.json"), history).unwrap();
    write(draft.join("README.md"), "Review this layout.\n");
    write(draft.join("src/style.json"), "{\"theme\": \"light\"}\n");
    let original = repo_fs::read_dir(&draft).unwrap();
    let verified = repo_fs::verify_contents(&draft, &original);
    assert!(!toa_core::problem::has_errors(&verified.problems), "{:?}", verified.problems);
    let sealed = format!("lay_{}", verified.hash.unwrap());
    fs::rename(&draft, root.join(&sealed)).unwrap();

    let output = "releases/public/lay_draft-public";
    let result = run(
        &root,
        &sealed,
        output,
        &["--redact-tech", "Target", "--redact-tech", "Hidden", "--drop-file", "manual.txt", "--json"],
    );
    let msg = text(&result);
    assert!(result.status.success(), "{msg}");
    for message in ["second.lyk", "secondary dependency", "notes.txt", "@pdk/private.lyk", "layer(L, D)"] {
        assert!(msg.contains(message), "{msg}");
    }

    let public = root.join(output);
    let manifest = read_yaml(&public, "toa.yaml");
    assert!(manifest.get("base").is_none());
    assert_eq!(manifest.get("description").and_then(Node::as_str), Some("First line.\nAnother line.\n"));
    assert!(!public.join("history.json").exists());
    let deps = object::dependencies(&manifest);
    assert_eq!(deps.objects(), [PUBLIC]);
    assert_eq!(deps.file.len(), 2);
    assert_eq!(deps.file[0].file, "private.lyk");
    assert_eq!(deps.file[1].file, "second.lyk");
    assert_eq!(deps.file[1].matches, ["an extra file"]);
    assert_eq!(deps.file[1].note.as_deref(), Some("used indirectly"));
    assert_eq!(object::references(&manifest).file[0].file, "notes.txt");

    let layout = read_yaml(&public, "lay.yaml");
    for key in ["pdk", "helper"] {
        assert_eq!(layout.get("uses").and_then(|n| n.get(key)).and_then(Node::as_str), Some("external"));
    }
    let tech = layout.get("techmap").unwrap();
    let target = tech.get("Target").unwrap().get("source").unwrap();
    assert_eq!(target.get("slot").and_then(Node::as_str), Some("pdk"));
    assert_eq!(target.get("path").and_then(Node::as_str), Some("private.lyk"));
    assert_eq!(target.get("symbol").and_then(Node::as_str), Some("VendorTech"));
    let hidden = tech.get("Hidden").unwrap();
    assert_eq!(hidden.get("source").and_then(Node::as_str), Some("anonymous"));
    assert_eq!(hidden.get("bases").unwrap().as_seq().unwrap()[0].as_str(), Some("Public"));
    for file in ["src/main.lyk", "src/style.json", "README.md"] {
        let original = root.join(&sealed).join(file);
        assert_eq!(fs::read(public.join(file)).unwrap(), fs::read(original).unwrap());
    }
    assert_eq!(repo_fs::read_dir(&root.join(&sealed)).unwrap().files, original.files);
}

#[test]
fn strips_metadata_and_keeps_dependencies_shared_by_retained_entries() {
    let m = format!(
        "{MANIFEST}dependencies:\n  toa: [{CIRCUIT}]\n  file:\n\
         \x20 - {{file: shared.scs, match: [shared]}}\n\
         \x20 - {{file: macro.gds, match: [hard macro]}}\n\
         references:\n  file:\n  - {{file: report.txt, note: mentions internal/unused.lyk}}\n"
    );
    let layout = format!(
        "{TYPE}cells:\n  internal/unused.lyk:old: {{tech: Old, ckt: {CIRCUIT}}}\n\
         classes:\n  internal/unused.lyk:Old: {{tech: Old}}\n\
         entries:\n  internal/unused.lyk:run: {{tech: Old, netlists: {{fixture: {{file: shared.scs}}}}}}\n\
         \x20 main.lyk:run: {{tech: Main, netlists: {{circuit: {CIRCUIT}, fixture: {{file: shared.scs}}}}}}\n\
         gds: {{macro.gds: {{file: macro.gds, size: 6}}}}\n\
         techmap:\n  Old: {{abstract: false, source: {{self: internal/unused.lyk}}, bases: [BaseTech]}}\n\
         \x20 Main: {{abstract: false, source: {{self: tech.lyk}}, bases: [BaseTech]}}\n"
    );
    let main = format!(
        "{MAIN}# load('./internal/unused.lyk', 'Old')\n\
         text = \"load('./internal/unused.lyk', 'Old')\"\n\
         load('./tech.lyk', 'Main')\n\
         @entry(tech=Main)\ndef run():\n    pass\n"
    );
    let root = fixture("strip", &m, &layout, &main);
    let source = root.join(INPUT).join("src");
    write(source.join("tech.lyk"), &format!("{MAIN}class Main(BaseTech):\n    pass\n"));
    write(source.join("internal/unused.lyk"), MAIN);
    write(source.join("macro.gds"), "a local resource\n");

    reject(&root, OUTPUT, &["--drop-file", "shared.scs"], "still referenced");
    let result =
        run(&root, INPUT, OUTPUT, &["--strip-entries", "internal/unused.lyk", "--strip-entries", "src/macro.gds"]);
    let msg = text(&result);
    assert!(result.status.success(), "{msg}");
    assert!(msg.contains(&format!("dependencies.toa {CIRCUIT}")), "{msg}");
    assert!(msg.contains("dependencies.file shared.scs"), "{msg}");
    assert!(msg.contains("references.file report.txt"), "{msg}");
    let public = root.join(OUTPUT);
    assert!(!public.join("src/internal").exists());
    assert!(!public.join("src/macro.gds").exists());
    let layout = read_yaml(&public, "lay.yaml");
    for field in ["cells", "classes", "gds"] {
        assert!(layout.get(field).is_none(), "{field}: {layout:?}");
    }
    assert!(layout.get("techmap").unwrap().get("Old").is_none());
    assert_eq!(layout.get("entries").unwrap().as_map().unwrap().len(), 1);
    let deps = object::dependencies(&read_yaml(&public, "toa.yaml"));
    assert_eq!(deps.objects(), [CIRCUIT]);
    assert_eq!(deps.file.iter().map(|f| f.file.as_str()).collect::<Vec<_>>(), ["shared.scs", "macro.gds"]);
    assert!(source.join("internal/unused.lyk").is_file());
}

#[test]
fn rejects_a_retained_load_of_a_stripped_relative_target() {
    let root = fixture("retained-load", MANIFEST, TYPE, MAIN);
    let source = root.join(INPUT).join("src");
    write(source.join("private.lyk"), MAIN);
    write(
        source.join("sub/consumer.lyk"),
        &format!("{MAIN}x = 1; load(\r    '../pr\\x69vate.lyk',\n    Local='Private', # an alias\n)\n"),
    );
    reject(&root, OUTPUT, &["--strip-entries", "private.lyk"], "src/sub/consumer.lyk: retained load");
    assert!(source.join("private.lyk").is_file());
}

#[test]
fn rejects_invalid_output_and_never_replaces_an_existing_directory() {
    let layout = format!(
        "{TYPE}techmap:\n  Old: {{abstract: true, source: {{self: old.lyk}}, bases: [BaseTech]}}\n\
         \x20 New: {{abstract: true, source: {{self: main.lyk}}, bases: [Old]}}\n"
    );
    let root = fixture("hard-check", MANIFEST, &layout, MAIN);
    write(root.join(INPUT).join("src/old.lyk"), MAIN);
    reject(&root, "lay_public", &[], "lay_draft-<tag>");
    reject(&root, OUTPUT, &["--redact-tech", "Missing"], "techmap node");
    reject(&root, OUTPUT, &["--strip-entries", "old.lyk"], "failed its hard checks");
    fs::create_dir(root.join(OUTPUT)).unwrap();
    let result = run(&root, INPUT, OUTPUT, &[]);
    assert!(!result.status.success(), "{}", text(&result));
    assert!(text(&result).contains("already exists"), "{}", text(&result));
    assert_eq!(fs::read_dir(root.join(OUTPUT)).unwrap().count(), 0);
}
