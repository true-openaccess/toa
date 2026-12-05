//! The small examples in `toa/examples/` (see its README), built with the tool from drafts of TOA
//! 0.2: four libraries, one of them a fork; notes; a removal with its record; `latest` marks, which
//! `toa publish` gives to the first of a series and moves from one generation to the next; a test
//! plan; an evidence record; a frozen library; a library list in volumes and one that includes
//! other lists by address; and a workspace list. Every commit passes the library check (6.4), and
//! `toa index` over the workspace list finds no errors.
//!
//! The files of the libraries built must equal those kept in `toa/examples/`. Set
//! `TOA_EXAMPLES_WRITE=1` to write them again, and `TOA_EXAMPLES_OUT=<dir>` to keep the built
//! repositories, with their history, and their index in `<dir>`.
//!
//! The devices and models are made up: no process design kit is named.

#[path = "support.rs"]
mod support;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::Value;
use support::write;
use toa_repo::git::SystemGit;
use toa_repo::{index, library, seal, tidy};

/// The libraries, in the order of the workspace list.
const LIBS: [&str; 4] = ["official", "lee", "alice", "official-chen"];

fn address(lib: &str) -> String {
    format!("https://example.org/toa-examples/{lib}.git")
}

struct Build {
    root: PathBuf,
    home: PathBuf,
    date: String,
    /// Draft name (or another key) -> object name, of every draft sealed so far.
    names: BTreeMap<String, String>,
    /// Problems other than errors the library check reported, to be shown.
    notes: Vec<String>,
}

impl Build {
    fn env(&self) -> Vec<(String, String)> {
        let mut e: Vec<(String, String)> =
            support::env(&self.home).into_iter().filter(|(k, _)| !k.ends_with("_DATE")).collect();
        e.push(("GIT_AUTHOR_DATE".into(), self.date.clone()));
        e.push(("GIT_COMMITTER_DATE".into(), self.date.clone()));
        e
    }

    fn sg(&self) -> SystemGit {
        let mut g = SystemGit::new();
        g.env = self.env().into_iter().map(|(k, v)| (k.into(), v.into())).collect();
        g
    }

    fn git(&self, lib: &str, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(self.root.join(lib))
            .args(args)
            .envs(self.env())
            .stdin(std::process::Stdio::null())
            .output()
            .expect("git runs");
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// The object name of a draft sealed earlier.
    fn n(&self, draft: &str) -> String {
        self.names.get(draft).unwrap_or_else(|| panic!("{draft} is not sealed yet")).clone()
    }

    /// `$(key)` in a text: the object name sealed under that key.
    fn fill(&self, text: &str) -> String {
        let mut s = text.to_string();
        while let Some(i) = s.find("$(") {
            let j = s[i..].find(')').unwrap() + i;
            let v = self.n(&s[i + 2..j]);
            s.replace_range(i..=j, &v);
        }
        s
    }

    /// Write a file of a library; `$(key)` stands for the name sealed under that key.
    fn put(&self, lib: &str, rel: &str, text: &str) {
        write(&self.root.join(lib).join(self.fill(rel)), self.fill(text).as_bytes());
    }

    fn new_library(&self, lib: &str) {
        let d = self.root.join(lib);
        std::fs::create_dir_all(&d).unwrap();
        self.git(lib, &["init", "--quiet", "--object-format=sha1"]);
        self.git(lib, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        write(&d.join(".gitattributes"), b"* -text\n");
    }

    /// Seal the drafts, tidy by `toa source --publish --latest` (7.2) and commit: one commit,
    /// checked by 6.4 against the one before. `how` holds `volumes` (the library list in volumes:
    /// the maintainer starts them), `no-latest` (no marks moved or given) and `new-address` (the
    /// first publication of a fork).
    fn step(&mut self, lib: &str, date: &str, msg: &str, how: &[&str]) -> String {
        self.date = date.to_string();
        let g = self.sg();
        let dir = self.root.join(lib);
        let ws = self.root.join("workspace.source.jsonl");
        let tools = support::tools();
        let sealed = seal::seal(
            &g,
            &dir,
            &seal::SealOptions { lists: vec![ws.clone()], tools: Some(tools.clone()), ..Default::default() },
        )
        .unwrap_or_else(|e| panic!("{lib}: sealing: {e:?}"));
        // the time sealing suggests in the label of an evidence record is the time it ran (16.7):
        // here the time of the step, so that the examples are written the same each time
        let stamp = regex::Regex::new(r"\b\d{8}T\d{4}Z\b").unwrap();
        for (_, o, at) in &sealed.objects {
            let list = at.with_file_name(format!("{o}.source.jsonl"));
            if let Ok(t) = std::fs::read_to_string(&list) {
                std::fs::write(&list, stamp.replace_all(&t, utc_stamp(epoch(date)).as_str()).as_bytes()).unwrap();
            }
        }
        for (d, o, _) in sealed.objects {
            self.names.insert(d, o);
        }
        if how.contains(&"volumes") && !dir.join("library.source").is_dir() {
            write(&dir.join("library.source/00.source.jsonl"), b"{\"toa\": \"source/2\"}\n");
        }
        let o = tidy::Options {
            to: address(lib),
            new_address: how.contains(&"new-address"),
            latest: !how.contains(&"no-latest"),
            lists: vec![ws],
            ..Default::default()
        };
        let p = tidy::publish(&dir, &o, &tools).unwrap_or_else(|e| panic!("{lib}: publishing: {e:?}"));
        self.groups(lib);
        let lost: Vec<_> = p
            .public
            .iter()
            .filter(|x| matches!(x, tidy::Public::NameOnly(_) | tidy::Public::Ancestor { .. }))
            .collect();
        assert!(lost.is_empty(), "{lib}: names others cannot find: {lost:?}");
        let parent = std::process::Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["rev-parse", "--verify", "--quiet", "HEAD"])
            .envs(self.env())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
        self.git(lib, &["add", "--all"]);
        self.git(lib, &["commit", "--quiet", "-m", msg]);
        let commit = self.git(lib, &["rev-parse", "HEAD"]);
        self.check(lib, &commit, parent.as_deref());
        commit
    }

    /// The groups of the library list, as its maintainer writes them (5.2): module definitions,
    /// circuit netlists and testbenches by the module of their readable name. `toa` keeps them
    /// when it writes the list again; it does not make them, as it knows no type.
    fn groups(&self, lib: &str) {
        let dir = self.root.join(lib);
        let mut files = vec![dir.join("library.source.jsonl")];
        if let Ok(rd) = std::fs::read_dir(dir.join("library.source")) {
            files.extend(rd.flatten().map(|e| e.path()));
        }
        for f in files {
            let Ok(b) = std::fs::read(&f) else { continue };
            let r =
                toa_core::source::read(&b, false, toa_core::source::Kind::Library, toa_core::source::MAX_VOLUME, "");
            let mut changed = false;
            let lines: Vec<toa_core::source::Line> = r
                .lines
                .into_iter()
                .map(|l| match l {
                    toa_core::source::Line::Object(mut o)
                        if o.group.is_none()
                            && matches!(toa_core::name::prefix_of(&o.object), Some("ifc" | "ckt" | "tbn")) =>
                    {
                        if let Some(g) = o.label.as_deref().and_then(|x| x.split('/').next()).map(str::to_string) {
                            o.group = Some(g);
                            changed = true;
                        }
                        toa_core::source::Line::Object(o)
                    }
                    other => other,
                })
                .collect();
            if changed {
                write(&f, toa_core::source::write(&lines).as_bytes());
            }
        }
    }

    /// A commit of what is in the working tree as it is, such as notes or a removal.
    fn commit(&mut self, lib: &str, date: &str, msg: &str) -> String {
        self.date = date.to_string();
        let parent = self.git(lib, &["rev-parse", "HEAD"]);
        self.git(lib, &["add", "--all"]);
        self.git(lib, &["commit", "--quiet", "-m", msg]);
        let commit = self.git(lib, &["rev-parse", "HEAD"]);
        self.check(lib, &commit, Some(&parent));
        commit
    }

    /// The library check as a library's CI makes it (docs/toa-commands.md 7, item 11): the part on
    /// the directory by `toa check` on a clean checkout of the commit, against one of the base;
    /// the part on the repository is git's, and the steps are made one by one.
    fn check(&mut self, lib: &str, commit: &str, base: Option<&str>) {
        let dir = self.root.join(lib);
        let out = support::temp(&format!("examples-check-{lib}"));
        let head = out.join("head");
        let then = out.join("base");
        let add = |at: &Path, c: &str| {
            self.git(
                lib,
                &["-c", "core.autocrlf=false", "worktree", "add", "-q", "--detach", &at.to_string_lossy(), c],
            );
        };
        add(&head, commit);
        if let Some(b) = base {
            add(&then, b);
            // the new commit is a descendant of the base (6.4 item 1)
            self.git(lib, &["merge-base", "--is-ancestor", b, commit]);
        }
        let r = library::check_dir(&head, base.map(|_| then.as_path()), &Default::default()).unwrap();
        self.git(lib, &["worktree", "remove", "--force", &head.to_string_lossy()]);
        if base.is_some() {
            self.git(lib, &["worktree", "remove", "--force", &then.to_string_lossy()]);
        }
        let _ = dir;
        let errors: Vec<_> = r.problems.iter().filter(|p| p.is_error()).collect();
        assert!(errors.is_empty(), "{lib} {commit}: the library check: {errors:#?}");
        for p in r.problems {
            self.notes.push(format!("{lib} {}: {} {} {}", &commit[..12], p.code, p.path, p.message));
        }
    }
}

/// Seconds since 1970 of the dates written here (`YYYY-MM-DDTHH:MM:SS` and `Z` or `+08:00`).
/// The time as the label of a record writes it, `YYYYMMDDTHHMMZ` (16.7).
fn utc_stamp(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // civil from days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}T{:02}{:02}Z", rem / 3600, rem % 3600 / 60)
}

fn epoch(d: &str) -> i64 {
    let n = |s: &str| s.parse::<i64>().unwrap();
    let (date, time) = d.split_once('T').unwrap();
    let mut ymd = date.split('-');
    let (y, m, day) = (n(ymd.next().unwrap()), n(ymd.next().unwrap()), n(ymd.next().unwrap()));
    let (clock, offset) = match time.strip_suffix('Z') {
        Some(c) => (c, 0),
        None => {
            let (c, o) = time.split_at(time.rfind(['+', '-']).unwrap());
            let (h, mm) = o[1..].split_once(':').unwrap();
            (c, (if o.starts_with('-') { -1 } else { 1 }) * (n(h) * 3600 + n(mm) * 60))
        }
    };
    let mut hms = clock.split(':');
    let (h, mi, s) = (n(hms.next().unwrap()), n(hms.next().unwrap()), n(hms.next().unwrap()));
    // days from civil (Howard Hinnant)
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    days * 86_400 + h * 3600 + mi * 60 + s - offset
}

// ------------------------------------------------------------------ the content

/// The pins of both module definitions.
const PINS: &str = "pins:
- {name: inp, kind: analog, direction: in}
- {name: inn, kind: analog, direction: in}
- {name: clk, kind: digital, direction: in}
- {name: outp, kind: digital, direction: out}
- {name: outn, kind: digital, direction: out}
- {name: vdd, kind: supply}
- {name: vss, kind: ground}
";

/// The device definition file the transistor circuits depend on: made up, for the examples.
const DEVICES: &str = "  file:\n  - {file: devices.cdl, match: ['example devices 1.0']}\n";

const RAZAVI: &str = "// StrongARM latched comparator, after Razavi; made-up devices nfet and pfet
subckt strongarm_comp inp inn clk outp outn vdd vss
  m0 (tail clk vss vss) nfet w=4u l=0.15u
  m1 (x1 inp tail vss) nfet w=2u l=0.15u
  m2 (x2 inn tail vss) nfet w=2u l=0.15u
  m3 (outn outp x1 vss) nfet w=1u l=0.15u
  m4 (outp outn x2 vss) nfet w=1u l=0.15u
  m5 (outn outp vdd vdd) pfet w=1u l=0.15u
  m6 (outp outn vdd vdd) pfet w=1u l=0.15u
  m7 (outn clk vdd vdd) pfet w=0.5u l=0.15u
  m8 (outp clk vdd vdd) pfet w=0.5u l=0.15u
ends strongarm_comp
";

const LOWKICK: &str = "// StrongARM latched comparator with less kickback: the input pair is isolated from the
// latch while it regenerates; made-up devices nfet and pfet
subckt strongarm_comp inp inn clk outp outn vdd vss
  m0 (tail clk vss vss) nfet w=4u l=0.15u
  m1 (x1 inp tail vss) nfet w=2u l=0.15u
  m2 (x2 inn tail vss) nfet w=2u l=0.15u
  s1 (x1 y1 clkb vss) nfet w=1u l=0.15u
  s2 (x2 y2 clkb vss) nfet w=1u l=0.15u
  m3 (outn outp y1 vss) nfet w=1u l=0.15u
  m4 (outp outn y2 vss) nfet w=1u l=0.15u
  m5 (outn outp vdd vdd) pfet w=1u l=0.15u
  m6 (outp outn vdd vdd) pfet w=1u l=0.15u
  m7 (outn clk vdd vdd) pfet w=0.5u l=0.15u
  m8 (outp clk vdd vdd) pfet w=0.5u l=0.15u
  i0 (clk clkb vdd vss) inv_core
ends strongarm_comp
subckt inv_core a y vdd vss
  mp (y a vdd vdd) pfet w=1u l=0.15u
  mn (y a vss vss) nfet w=0.5u l=0.15u
ends inv_core
";

fn latch(width: &str) -> String {
    format!(
        "// Dynamic latch comparator by Lee; made-up devices nfet and pfet
subckt dyn_latch_cmp inp inn clk outp outn vdd vss
  m0 (tail clk vss vss) nfet w=4u l=0.15u
  m1 (x1 inp tail vss) nfet w={width} l=0.15u
  m2 (x2 inn tail vss) nfet w={width} l=0.15u
  m3 (outn outp x1 vss) nfet w=1u l=0.15u
  m4 (outp outn x2 vss) nfet w=1u l=0.15u
  m5 (outn outp vdd vdd) pfet w=1u l=0.15u
  m6 (outp outn vdd vdd) pfet w=1u l=0.15u
  m7 (outn clk vdd vdd) pfet w=0.5u l=0.15u
  m8 (outp clk vdd vdd) pfet w=0.5u l=0.15u
ends dyn_latch_cmp
"
    )
}

const WRAP: &str = "// A StrongARM comparator made of Lee's dynamic latch comparator
subckt strongarm_comp inp inn clk outp outn vdd vss
  xlatch (inp inn clk outp outn vdd vss) dyn_latch_cmp
ends strongarm_comp
";

const WRAP2: &str = "// A StrongARM comparator made of Lee's dynamic latch comparator, with the
// inputs swapped so that outp rises when inp is the higher
subckt strongarm_comp inp inn clk outp outn vdd vss
  xlatch (inn inp clk outn outp vdd vss) dyn_latch_cmp
ends strongarm_comp
";

/// The testbench's netlist: a slow differential ramp, the comparator clocked at 100 MHz. It does
/// not declare vdd nor set temp: the tool writes them with the conditions (14.3).
const TB: &str = "// Input-referred offset: a slow differential ramp, the comparator clocked at 100 MHz
simulator lang=spectre
vsup (vdd 0) vsource dc=vdd
vclk (clk 0) vsource type=pulse val0=0 val1=vdd period=10n width=5n rise=50p fall=50p
vcm (cm 0) vsource dc=vdd/2
vip (inp cm) vsource type=pwl wave=[0 -5m 1u 5m]
vin (inn cm) vsource dc=0
I0 (inp inn clk outp outn vdd 0) strongarm_comp
accuracy options reltol=1.0e-4
tran tran stop=1u
save outp outn inp inn
";

const ANALYZE: &str = "\"\"\"The offset: the input at which the decisions turn over.\"\"\"
import json, os, sys
results, output = sys.argv[1], sys.argv[2]
os.makedirs(os.path.join(output, \"evidence\"), exist_ok=True)
with open(os.path.join(output, \"metrics.json\"), \"w\") as f:
    json.dump({\"offset\": 0.0}, f)
";

fn build(root: &Path, home: &Path) -> Build {
    let mut b = Build {
        root: root.to_path_buf(),
        home: home.to_path_buf(),
        date: String::new(),
        names: BTreeMap::new(),
        notes: Vec::new(),
    };

    // the workspace list: the four libraries, each by its address and by a local checkout
    let mut ws = String::from("{\"toa\": \"source/2\"}\n");
    for l in LIBS {
        let _ = writeln!(ws, "{{\"include\": \"library.source.jsonl\", \"group\": \"{l}\", \"branch\": \"main\", \"sources\": [{{\"git\": \"{}\"}}, {{\"local\": \"{l}\"}}]}}",
            address(l)
        );
    }
    write(&root.join("workspace.source.jsonl"), ws.as_bytes());

    // official, 1: a module definition, a circuit netlist, a testbench and a test plan, sealed
    // together while naming each other by draft names
    b.new_library("official");
    b.put(
        "official",
        "ifc_draft-strongarm-comp/toa.yaml",
        "toa: 1\ntype: ifc\ntitle: StrongARM latched comparator\nlicense: CC0-1.0\n\
         description: Clocked comparator with a regenerative latch; the outputs are valid while clk is high.\n",
    );
    b.put("official", "ifc_draft-strongarm-comp/ifc.yaml", &format!("module: strongarm-comp\n{PINS}"));
    b.put("official", "ifc_draft-strongarm-comp/README.md",
        "# strongarm-comp\n\nA clocked comparator. While `clk` is low both outputs are reset high; when `clk` rises, the\nlatch regenerates and one output falls.\n");
    b.put(
        "official",
        "ckt_draft-razavi/toa.yaml",
        &format!(
            "toa: 1\ntype: ckt\ntitle: The classic StrongARM latch\nlicense: CC0-1.0\n\
         dependencies:\n  toa:\n  - ifc_draft-strongarm-comp\n{DEVICES}"
        ),
    );
    b.put("official", "ckt_draft-razavi/ckt.yaml",
        "ifc: ifc_draft-strongarm-comp\nsubckt: strongarm_comp\nform: transistor\nprocess: example\nfiles:\n  netlist: [strongarm_comp.scs]\n");
    b.put("official", "ckt_draft-razavi/strongarm_comp.scs", RAZAVI);
    b.put(
        "official",
        "tbn_draft-offset/toa.yaml",
        "toa: 1\ntype: tbn\ntitle: Input-referred offset by a slow ramp\nlicense: CC0-1.0\n\
         dependencies:\n  toa:\n  - ifc_draft-strongarm-comp\n",
    );
    b.put(
        "official",
        "tbn_draft-offset/tbn.yaml",
        "ifc: ifc_draft-strongarm-comp\nsocket: strongarm_comp\nfiles:\n  netlist: [tb.scs]\n\
         analyze: {entry: analyze.py, python: '>=3.10', results: psfascii}\n\
         metrics:\n- {id: offset, unit: V, better: lower, tolerance: {abs: 2.0e-4}}\n\
         parameters:\n  vdd: {unit: V, description: Supply voltage, default: 1.8}\n\
         options:\n  temp: {description: Temperature in degrees Celsius, default: 27}\n\
         simulators:\n- {name: spectre, flags: ['+aps']}\n",
    );
    b.put("official", "tbn_draft-offset/tb.scs", TB);
    b.put("official", "tbn_draft-offset/analyze.py", ANALYZE);
    b.put("official", "tpl_draft-signoff/toa.yaml",
        "toa: 1\ntype: tpl\ntitle: StrongARM comparator offset over corners\nlicense: CC0-1.0\n\
         dependencies:\n  toa:\n  - tbn_draft-offset\n  - ckt_draft-razavi\n  file:\n  - {file: models.lib, match: ['example models 1.0']}\n");
    b.put("official", "tpl_draft-signoff/tpl.yaml",
        "configs:\n  offset:\n    tbn: tbn_draft-offset\n    dut: ckt_draft-razavi\n    requirements: {offset: {max: 2.0e-3}}\n\
         \x20 tt: {models: [{file: models.lib, section: tt}]}\n  ss: {models: [{file: models.lib, section: ss}]}\n\
         \x20 cold: {options: {temp: -40}}\n  hot: {options: {temp: 125}}\n\
         tests:\n- [offset, [tt, ss], [cold, hot]]\n");
    let first =
        b.step("official", "2026-11-01T09:00:00+08:00", "Publish strongarm-comp, razavi, offset and signoff", &[]);

    // official, 2: a note beside the published module definition
    b.put("official", "$(ifc_draft-strongarm-comp).notes/20261103-clock.md",
        "The outputs are reset high while `clk` is low, so a following stage should sample them only\nwhile `clk` is high.\n");
    b.commit("official", "2026-11-03T10:00:00+08:00", "Add a note on the clock of strongarm-comp");

    // official, 3: its first release frozen as an object, its members in dependencies.toa
    b.put("official", "lib_draft-official/toa.yaml",
        "toa: 1\ntype: lib\ntitle: The official sample library, November 2026\nlicense: CC0-1.0\n\
         dependencies:\n  toa:\n  - $(ifc_draft-strongarm-comp)\n  - $(ckt_draft-razavi)\n  - $(tbn_draft-offset)\n  - $(tpl_draft-signoff)\n");
    b.put(
        "official",
        "lib_draft-official/lib.yaml",
        "members:\n  $(ifc_draft-strongarm-comp): {label: strongarm-comp, group: strongarm-comp}\n\
         \x20 $(ckt_draft-razavi): {label: strongarm-comp/razavi.g1, group: strongarm-comp}\n\
         \x20 $(tbn_draft-offset): {label: strongarm-comp/offset.g1, group: strongarm-comp}\n\
         \x20 $(tpl_draft-signoff): {label: strongarm-comp/signoff.g1, group: strongarm-comp}\n",
    );
    b.put("official", "lib_draft-official/README.md",
        "# The official sample library, November 2026\n\nThe module definition strongarm-comp, the circuit netlist razavi.g1, the testbench offset.g1\nand the test plan signoff.g1.\n");
    b.step("official", "2026-11-04T09:00:00+08:00", "Freeze the first release as official.g1", &[]);
    let _ = first;

    // lee, 1: another module definition with its circuit netlist; the library list in volumes
    b.new_library("lee");
    b.put("lee", "ifc_draft-dyn-latch-cmp/toa.yaml",
        "toa: 1\ntype: ifc\ntitle: Dynamic latch comparator\nlicense: CC0-1.0\ndescription: A comparator of one dynamic latch stage.\n");
    b.put("lee", "ifc_draft-dyn-latch-cmp/ifc.yaml", &format!("module: dyn-latch-cmp\n{PINS}"));
    b.put(
        "lee",
        "ckt_draft-lee/toa.yaml",
        &format!(
            "toa: 1\ntype: ckt\ntitle: A dynamic latch comparator\nlicense: CC0-1.0\nauthor: Lee\n\
         dependencies:\n  toa:\n  - ifc_draft-dyn-latch-cmp\n{DEVICES}"
        ),
    );
    b.put("lee", "ckt_draft-lee/ckt.yaml",
        "ifc: ifc_draft-dyn-latch-cmp\nsubckt: dyn_latch_cmp\nform: transistor\nprocess: example\nfiles:\n  netlist: [dyn_latch_cmp.scs]\n");
    b.put("lee", "ckt_draft-lee/dyn_latch_cmp.scs", &latch("2u"));
    b.step("lee", "2026-11-05T14:00:00Z", "Publish dyn-latch-cmp and lee.g1", &["volumes"]);
    let lee1 = b.n("ckt_draft-lee");
    b.names.insert("lee1".into(), lee1.clone());

    // lee, 2: the next generation, copied out of the first with its base pointing back
    let d = toa_repo::derive::derive(
        &b.root.join("lee").join(&lee1),
        &toa_repo::derive::Options { into: b.root.join("lee"), tag: Some("lee".into()), ..Default::default() },
        &toa_repo::tools::Tools::in_dirs(Vec::new()),
    )
    .unwrap_or_else(|e| panic!("lee: copying out: {e}"));
    b.put("lee", &format!("{}/toa.yaml", d.draft), &format!(
        "toa: 1\ntype: ckt\ntitle: A dynamic latch comparator with a wider input pair for less offset\nlicense: CC0-1.0\nauthor: Lee\n\
         base: $(lee1)\ndependencies:\n  toa:\n  - $(ifc_draft-dyn-latch-cmp)\n{DEVICES}"));
    b.put("lee", &format!("{}/dyn_latch_cmp.scs", d.draft), &latch("4u"));
    b.step("lee", "2026-11-08T14:00:00Z", "Publish lee.g2", &[]);
    b.names.insert("lee2".into(), b.n("ckt_draft-lee"));

    // official-chen, a fork of official: a new circuit netlist that follows official's and refers
    // to it, a series of its own from generation 1; a document, and a note of its own
    b.new_library("official-chen");
    let official = b.root.join("official").to_string_lossy().replace('\\', "/");
    b.git("official-chen", &["fetch", "--quiet", "--update-head-ok", &official, "main:main"]);
    b.git("official-chen", &["reset", "--quiet", "--hard", "main"]);
    b.put("official-chen", "ckt_draft-lowkick/toa.yaml", &format!(
        "toa: 1\ntype: ckt\ntitle: The StrongARM latch with switches that cut kickback to the inputs\nlicense: CC0-1.0\nauthor: Chen Wei\n\
         dependencies:\n  toa:\n  - $(ifc_draft-strongarm-comp)\n{DEVICES}\
         references:\n  toa:\n  - {{object: $(ckt_draft-razavi), note: the latch this one changes}}\n"));
    b.put("official-chen", "ckt_draft-lowkick/ckt.yaml",
        "ifc: $(ifc_draft-strongarm-comp)\nsubckt: strongarm_comp\nform: transistor\nprocess: example\nfiles:\n  netlist: [strongarm_comp.scs]\n");
    b.put("official-chen", "ckt_draft-lowkick/strongarm_comp.scs", LOWKICK);
    b.put("official-chen", "doc_draft-kickback/toa.yaml",
        "toa: 1\ntype: doc\ntitle: Less kickback in a StrongARM comparator\nlicense: CC0-1.0\nauthor: Chen Wei\ntags: [design-note]\n\
         references:\n  toa:\n  - $(ifc_draft-strongarm-comp)\n  - $(ckt_draft-razavi)\n");
    b.put("official-chen", "doc_draft-kickback/README.md",
        "# Less kickback in a StrongARM comparator\n\nWhen the latch regenerates, its swing couples back to the inputs through the input pair.\nTwo switches between the pair and the latch, open while it regenerates, cut that path.\n");
    b.put(
        "official-chen",
        "$(ifc_draft-strongarm-comp).notes/20261109-fork.md",
        "This fork adds lowkick.g1 and a note on kickback.\n",
    );
    b.step(
        "official-chen",
        "2026-11-09T08:30:00+08:00",
        "Publish lowkick.g1 and the note on kickback",
        &["new-address"],
    );

    // alice, 1: a circuit netlist of official's module definition made of lee's; the library list
    // includes the other two lists by address
    b.new_library("alice");
    b.put("alice", "library.source.jsonl", &format!(
        "{{\"toa\": \"source/2\"}}\n{{\"include\": \"library.source.jsonl\", \"group\": \"official\", \"sources\": [{{\"git\": \"{}\"}}]}}\n\
         {{\"include\": \"library.source.jsonl\", \"group\": \"lee\", \"sources\": [{{\"git\": \"{}\"}}]}}\n",
        address("official"), address("lee")));
    let wrap = |title: &str, base: &str| {
        format!(
            "toa: 1\ntype: ckt\ntitle: {title}\nlicense: CC0-1.0\nauthor: Alice Zhang\n{base}\
         dependencies:\n  toa:\n  - $(ifc_draft-strongarm-comp)\n  - $(lee2)\n"
        )
    };
    let wrap_tf = "ifc: $(ifc_draft-strongarm-comp)\nsubckt: strongarm_comp\nform: composition\n\
                   uses:\n  dyn_latch_cmp: $(lee2)\nfiles:\n  netlist: [strongarm_comp.scs]\n";
    b.put("alice", "ckt_draft-wrap-lee/toa.yaml", &wrap("StrongARM comparator built from Lee's dynamic latch", ""));
    b.put("alice", "ckt_draft-wrap-lee/ckt.yaml", wrap_tf);
    b.put("alice", "ckt_draft-wrap-lee/strongarm_comp.scs", WRAP);
    b.step("alice", "2026-11-10T11:00:00Z", "Publish wrap-lee.g1", &[]);
    b.names.insert("wrap1".into(), b.n("ckt_draft-wrap-lee"));

    // alice, 2: an evidence record of g1 with official's testbench, under the conditions of one test
    // of its plan; not that test, whose dut is another (16.6 item 5), so it writes no test
    b.put("alice", "evd_draft-wrap-off/toa.yaml",
        "toa: 1\ntype: evd\ntitle: StrongARM comparator offset over corners, offset/tt/cold\nlicense: CC0-1.0\nauthor: Alice Zhang\n\
         dependencies:\n  toa:\n  - $(wrap1)\n  - $(tbn_draft-offset)\n  file:\n  - {file: models.lib, match: ['example models 1.0']}\n\
         references:\n  toa:\n  - $(tpl_draft-signoff)\n");
    b.put("alice", "evd_draft-wrap-off/evd.yaml",
        "kind: sim\ndut: $(wrap1)\ntbn: $(tbn_draft-offset)\n\
         conditions:\n  parameters: {vdd: 1.8}\n  options: {temp: -40}\n  models:\n  - {file: models.lib, section: tt}\n\
         environment:\n  simulator: {name: spectre, version: '23.1.0', command: spectre input.scs +aps -format psfascii -raw results}\n  analysis: {python: '3.11.9'}\n\
         metrics:\n  offset: 1.7e-3\n");
    b.step("alice", "2026-11-10T12:00:00Z", "Publish an offset record of wrap-lee.g1", &["no-latest"]);

    // alice, 3: the next generation
    b.put(
        "alice",
        "ckt_draft-wrap-lee/toa.yaml",
        &wrap("StrongARM comparator built from Lee's dynamic latch, with the inputs swapped", "base: $(wrap1)\n"),
    );
    b.put("alice", "ckt_draft-wrap-lee/ckt.yaml", wrap_tf);
    b.put("alice", "ckt_draft-wrap-lee/strongarm_comp.scs", WRAP2);
    b.step("alice", "2026-11-12T12:00:00Z", "Publish wrap-lee.g2", &[]);
    b.names.insert("wrap2".into(), b.n("ckt_draft-wrap-lee"));

    // lee, 3: the first generation removed, with a removal record left where it was (4.2): the
    // record by toa new removal, then the directory and the list beside it removed, as git rm
    // does
    let opts = toa_repo::removal::Options {
        reason: Some("Superseded by lee.g2.".into()),
        to: Some(address("lee")),
        ..Default::default()
    };
    let at = b.root.join("lee").join(&lee1);
    let (path, bytes) = toa_repo::removal::record(&at, &opts).unwrap_or_else(|e| panic!("lee: the record: {e:?}"));
    assert_eq!(path, b.root.join("lee").join(format!("{lee1}.removed.json")));
    write(&path, &bytes);
    std::fs::remove_dir_all(&at).unwrap();
    std::fs::remove_file(b.root.join("lee").join(format!("{lee1}.source.jsonl"))).unwrap();
    b.step("lee", "2026-11-14T14:00:00Z", "Remove lee.g1, leaving a removal record", &[]);
    b
}

/// The files of a directory, `.git` left out: path relative to it -> bytes.
fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(d: &Path, rel: &str, out: &mut BTreeMap<String, Vec<u8>>) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd {
            let e = e.unwrap();
            let n = e.file_name().to_string_lossy().to_string();
            let r = if rel.is_empty() { n.clone() } else { format!("{rel}/{n}") };
            if e.file_type().unwrap().is_dir() {
                if n != ".git" {
                    walk(&e.path(), &r, out);
                }
            } else {
                out.insert(r, std::fs::read(e.path()).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, "", &mut out);
    out
}

#[test]
fn the_examples() {
    let home = support::temp("examples-home");
    let explicit = std::env::var_os("TOA_EXAMPLES_OUT").map(PathBuf::from);
    let scratch = explicit.is_none().then(|| support::temp("examples"));
    let root = match explicit.as_deref() {
        Some(d) => {
            assert!(!d.exists() || std::fs::read_dir(d).unwrap().next().is_none(), "TOA_EXAMPLES_OUT must be empty");
            std::fs::create_dir_all(d).unwrap();
            d
        }
        None => scratch.as_deref().unwrap(),
    };
    let b = build(root, &home);
    for n in &b.notes {
        eprintln!("library check: {n}");
    }

    // the index over the workspace list: every object valid, no errors
    let out = if explicit.is_some() { root.join("index") } else { home.join("index") };
    let g = support::reader(&home);
    let o = index::Options {
        lists: vec![root.join("workspace.source.jsonl")],
        out: out.clone(),
        offline: true,
        tool: "toa examples".into(),
        store_in: home.join("tmp"),
        ..Default::default()
    };
    let r = index::build(g.as_ref(), &o, None).unwrap();
    assert!(r.unreadable().is_empty(), "{:?}", r.libraries);
    assert_eq!((r.libraries.len(), r.objects, r.valid), (4, 12, 12));
    let problems = std::fs::read_to_string(out.join("problems.jsonl")).unwrap_or_default();
    let errors: Vec<&str> = problems.lines().filter(|l| l.contains("\"level\":\"error\"")).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let object = |n: &str| -> Value {
        let p = out.join("objects").join(&n[n.find('_').unwrap() + 1..][..2]).join(format!("{n}.json"));
        serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap()
    };
    // lineage through a removal record the index has nothing to compare with (a first index):
    // declared, not verified (4.2, 8.3); a circuit netlist of a fork, a series of its own;
    // labels suggested at sealing from the drafts' tags
    let lee2 = object(&b.n("lee2"));
    assert_eq!(lee2["history"]["state"], "gap", "{lee2}");
    assert_eq!(lee2["history"]["declared"].as_array().map(Vec::len), Some(1), "{lee2}");
    assert_eq!(lee2["history"]["generation"], 2);
    assert_eq!(lee2["locations"][0]["label"], "dyn-latch-cmp/lee.g2");
    let lowkick = object(&b.n("ckt_draft-lowkick"));
    assert_eq!(lowkick["history"]["generation"], 1, "no base: a series of its own");
    assert_eq!(lowkick["locations"][0]["label"], "strongarm-comp/lowkick.g1");
    let wrap1 = object(&b.n("wrap1"));
    assert_eq!(wrap1["locations"][0]["label"], "strongarm-comp/wrap-lee.g1");
    // the marks toa publish gave and moved (5.2), and the newer version alice marks (7.5)
    assert_eq!(wrap1["locations"][0]["latest"], false);
    assert_eq!(object(&b.n("wrap2"))["locations"][0]["latest"], true);
    assert_eq!(lee2["locations"][0]["latest"], true);
    assert_eq!(lowkick["locations"][0]["latest"], true);
    let evd = object(&b.n("evd_draft-wrap-off"));
    assert_eq!(evd["locations"][0]["latest"], false, "an evidence record has no series");
    assert_eq!(evd["locations"][0]["label"], "strongarm-comp/20261110T1200Z-wrap-off");
    assert_eq!(wrap1["newer"][0]["name"], b.n("wrap2").as_str());
    assert_eq!(wrap1["newer"][0]["marked_by"], serde_json::json!(["alice"]));
    assert!(object(&b.n("ckt_draft-razavi"))["newer"].as_array().unwrap().is_empty());
    // who depends on, and who refers to, official's circuit netlist (8.2)
    let razavi = object(&b.n("ckt_draft-razavi"));
    assert_eq!(razavi["locations"].as_array().unwrap().len(), 2, "in official and in its fork");
    let by = |v: &Value| -> Vec<String> {
        v.as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap().to_string()).collect()
    };
    let mut deps = by(&razavi["depended_by"]);
    deps.sort();
    let mut want = vec![b.n("lib_draft-official"), b.n("tpl_draft-signoff")];
    want.sort();
    assert_eq!(deps, want);
    let mut refs = by(&razavi["referenced_by"]);
    refs.sort();
    let mut want = vec![b.n("ckt_draft-lowkick"), b.n("doc_draft-kickback")];
    want.sort();
    assert_eq!(refs, want);
    // the frozen library: its members are its dependencies, and its label <short name>.g1
    let release = object(&b.n("lib_draft-official"));
    assert_eq!(release["locations"][0]["label"], "official.g1");
    assert_eq!(release["references"].as_array().unwrap().len(), 4);
    assert_eq!(release["references"][0]["kind"], "dependency");

    // the files kept in toa/examples/
    let kept = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples");
    let writing = std::env::var_os("TOA_EXAMPLES_WRITE").is_some();
    let mut differ = Vec::new();
    for l in LIBS {
        let built = files(&root.join(l));
        let have = files(&kept.join(l));
        if built != have {
            differ.push(l.to_string());
            if writing {
                let _ = std::fs::remove_dir_all(kept.join(l));
                for (p, bytes) in &built {
                    write(&kept.join(l).join(p), bytes);
                }
            }
        }
    }
    let ws = std::fs::read(root.join("workspace.source.jsonl")).unwrap();
    if std::fs::read(kept.join("workspace.source.jsonl")).ok().as_deref() != Some(ws.as_slice()) {
        differ.push("workspace.source.jsonl".into());
        if writing {
            write(&kept.join("workspace.source.jsonl"), &ws);
        }
    }
    assert!(
        writing || differ.is_empty(),
        "toa/examples/ differs from what the tool builds now in {differ:?}; check the change, then run \
         the test with TOA_EXAMPLES_WRITE=1 to write them again"
    );
}
