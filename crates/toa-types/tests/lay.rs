use std::collections::BTreeMap;
use toa_core::draft;
use toa_core::manifest::{parse, Node};
use toa_core::{Level, Problem};
use toa_types::{check, definition, lay, lay_unchecked, readable, templates, Checked, Lookup, Nothing, Object, LAY};

const MANIFEST: &str = "toa: 1\ntype: lay\nlicense: MIT\ntitle: Layout\n";
const MARKER: &str = "from __future__ import laylark_0_2\n";
const LL: &str = "kind: laylark\nlanguage: laylark_0_2\n";
const IFC: &str = "ifc_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER_IFC: &str = "ifc_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const CKT: &str = "ckt_cccccccccccccccccccccccccccccccccccccccc";
const UPSTREAM: &str = "lay_dddddddddddddddddddddddddddddddddddddddd";

fn yaml(s: &str) -> Node {
    parse(s.as_bytes()).unwrap_or_else(|p| panic!("{p:?}\n{s}"))
}

fn files(sources: &[(&str, &str)]) -> Vec<(String, Vec<u8>)> {
    sources.iter().map(|(p, s)| (format!("src/{p}"), format!("{MARKER}{s}").into_bytes())).collect()
}

fn validate(
    m: &str,
    t: &str,
    files: &[(String, Vec<u8>)],
    lookup: &dyn Lookup,
) -> (Vec<Problem>, Vec<(String, String)>) {
    let manifest = yaml(m);
    let type_file = yaml(t);
    let o = Object { manifest: &manifest, type_file: Some(&type_file), files };
    (check(LAY, &o, lookup, Checked::Draft), lay_unchecked(&o, lookup))
}

fn says(ps: &[Problem], text: &str, level: Level, forceable: bool) {
    assert!(
        ps.iter().any(|p| p.level == level && p.forceable == forceable && p.message.contains(text)),
        "{text}: {ps:?}"
    );
}

#[derive(Default)]
struct Local {
    shared_root: Option<String>,
    objects: BTreeMap<String, Node>,
    files: BTreeMap<(String, String), Vec<u8>>,
    external: BTreeMap<(String, Option<String>), (String, Vec<u8>)>,
    missing_source: Option<(String, String)>,
}

impl Lookup for Local {
    fn manifest(&self, _: &str) -> Option<Node> {
        None
    }

    fn type_file(&self, n: &str) -> Option<Node> {
        self.objects.get(n).cloned()
    }

    fn file(&self, n: &str, path: &str) -> Option<Vec<u8>> {
        self.files.get(&(n.into(), path.into())).cloned()
    }

    fn lay_source_file(&self, name: &str, path: &str) -> Result<Option<Vec<u8>>, String> {
        if self.missing_source.as_ref().is_some_and(|(n, p)| n == name && p == path) {
            return Err(format!("{name}/{path} is missing"));
        }
        Ok(self.file(name, path))
    }

    fn lay_source_root(&self, name: Option<&str>) -> Option<String> {
        self.shared_root.as_deref().filter(|s| Some(*s) == name).map(|_| "private".into())
    }

    fn lay_external_file(
        &self,
        _: Option<&str>,
        dep: &str,
        path: Option<&str>,
    ) -> Result<Option<toa_types::lay::ExternalFile>, String> {
        Ok(self
            .external
            .get(&(dep.into(), path.map(str::to_owned)))
            .cloned()
            .map(|(path, bytes)| toa_types::lay::ExternalFile { root: Some("private".into()), path, bytes }))
    }
}

#[test]
fn schema_marks_are_disjoint_and_work_when_reading_and_sealing() {
    let text = concat!(
        "kind: laylark\nlanguage: laylark_0_2\n",
        "uses: {public: lay_draft-up, private: {file: dep.lyk}, pdk: external}\n",
        "gds:\n  m.gds: {object: lay_draft-gds}\n  x.gds: {file: x.gds, size: 9}\n",
        "cells: {a.lyk:A: {tech: BaseTech, ifc: ifc_draft-test, ckt: ckt_draft-circuit}}\n",
        "entries:\n  _main.lyk:_main:\n    tech: Impl\n    netlists:\n",
        "      'a=b': ckt_draft-circuit\n      other: {ckt: ckt_draft-circuit, format: cdl}\n",
        "      '/a~b': {file: pdk.scs, section: typical}\n",
        "techmap:\n  Up: {abstract: true, source: {object: lay_draft-up, path: a.lyk}, bases: [BaseTech]}\n",
        "  Impl: {abstract: false, source: {file: dep.lyk, symbol: Pdk}, bases: [Up]}\n",
        "  Missing: {abstract: true, source: {slot: pdk, path: a.lyk}, bases: [BaseTech]}\n",
        "  Anon: {abstract: true, source: anonymous, bases: [Up]}\n",
    );
    let schema = definition(LAY).unwrap();
    let n = yaml(text);
    assert!(schema.validate(&n).is_empty(), "{:?}", schema.validate(&n));
    let marks = schema.marks(&n);
    assert!(marks.conflicts.is_empty(), "{marks:?}");
    assert_eq!(marks.places.len(), 7);
    assert!(marks.places.iter().all(|mark| mark.mark.dependency));
    assert_eq!(
        marks.disclose,
        [
            "/entries/_main.lyk:_main/netlists/~1a~0b/file",
            "/entries/_main.lyk:_main/netlists/~1a~0b/section",
            "/gds/x.gds/file",
            "/techmap/Impl/source/file",
            "/uses/private/file",
        ],
    );
    let replace = BTreeMap::from([
        ("lay_draft-up".into(), UPSTREAM.into()),
        ("ckt_draft-circuit".into(), CKT.into()),
        ("ifc_draft-test".into(), IFC.into()),
        ("lay_draft-gds".into(), "lay_eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee".into()),
    ]);
    let sealed =
        draft::replace_at(text.as_bytes(), &draft::named_places(&marks.places), &replace, "lay.yaml").unwrap().unwrap();
    let sealed = String::from_utf8(sealed).unwrap().replace("format: cdl", "format: cdl, future: true");
    let read = yaml(&sealed);
    assert!(!schema.validate(&read).is_empty());
    assert!(schema.validate_reading(&read).is_empty(), "{:?}", schema.validate_reading(&read));
    let read_marks = schema.marks(&read);
    assert_eq!(read_marks.disclose, marks.disclose);
    assert_eq!(read_marks.places.len(), marks.places.len());
    assert!(read_marks.places.iter().all(|p| !p.text.contains("_draft-")));

    let (ps, _) = validate(MANIFEST, text, &files(&[("a.lyk", "")]), &Nothing);
    for name in replace.keys() {
        assert!(ps.iter().any(|p| p.code == "E_TYPE_DEPENDENCY" && p.message.contains(name)), "{name}: {ps:?}");
    }
}

#[test]
fn unknown_kind_keeps_extensions_but_common_draft_names_still_apply() {
    let unknown = "kind: future-layout\nuses: [6, null]\nnew: {abc: 42}\n";
    let (ps, skipped) = validate(MANIFEST, unknown, &[("extra.bin".into(), vec![0xff])], &Nothing);
    assert!(ps.is_empty() && skipped.is_empty(), "{ps:?} {skipped:?}");
    let (ps, _) = validate(MANIFEST, "kind: future\nextra: lay_draft-hidden\n", &[], &Nothing);
    assert!(ps.iter().any(|p| p.code == "E_DRAFT_NAME"), "{ps:?}");
    let (ps, _) = validate(MANIFEST, "kind: Bad\n", &[], &Nothing);
    assert!(ps.iter().any(|p| p.code == "E_TYPE_FIELD"), "{ps:?}");
    assert!(toa_types::is_known(LAY));
    assert_eq!(toa_types::type_file_kind(LAY), Some(toa_types::TypeFile::Required));
    let template = templates::files(LAY).unwrap();
    assert!(template.iter().any(|(f, s)| *f == "lay.yaml" && s.contains("kind: TOA-FILL-IN")));
}

#[test]
fn known_kind_schema_enforces_closed_branches_and_portable_names() {
    let s = definition(LAY).unwrap();
    for text in [
        "kind: gds\n",
        "kind: gds\npath: x.gds\nfile: x.gds\nsize: 1\n",
        "kind: gds\nfile: x.gds\n",
        "kind: gds\npath: x.gds\nsize: -1\n",
        "kind: gds\npath: x.gds\nmd5: ABC\n",
        "kind: gds\npath: '../x.gds'\n",
        "kind: laylark\nlanguage: laylark_0_1\n",
        "kind: laylark\nlanguage: laylark_0_2\nuses: {foundry: 3}\n",
        "kind: laylark\nlanguage: laylark_0_2\ncells: {_x.lyk:A: {tech: BaseTech}}\n",
        "kind: laylark\nlanguage: laylark_0_2\ncells: {x.lyk:A: {tech: [BaseTech, BaseTech]}}\n",
        "kind: laylark\nlanguage: laylark_0_2\nentries: {x.lyk:A: {tech: BaseTech}}\n",
        "kind: laylark\nlanguage: laylark_0_2\ntechmap: {BaseTech: {abstract: false, source: anonymous, bases: [BaseTech]}}\n",
        "kind: laylark\nlanguage: laylark_0_2\nentries: {x.lyk:A: {tech: A, ifc: ifc_draft-a}}\n",
        "kind: laylark\nlanguage: laylark_0_2\nentries: {x.lyk:A: {tech: A, netlists: {sch: {ckt: ckt_draft-a, section: x}}}}\n",
    ] {
        assert!(!s.validate(&yaml(text)).is_empty(), "{text}");
    }
    let gds =
        yaml("kind: gds\nfile: data.gds\nsize: 0\nprocess: sky130\ntops: {'$EXT-LONG.TOP?': {ifc: ifc_draft-a}}\n");
    assert!(s.validate(&gds).is_empty(), "{:?}", s.validate(&gds));
    assert_eq!(s.marks(&gds).disclose, ["/file", "/process"]);
}

#[test]
fn structural_checks_run_without_source_evaluation() {
    let t = format!(
        "{LL}uses: {{fab: {{file: pdk.lyk}}}}\n\
         gds:\n  CON.gds: {{file: absent.gds, size: 1}}\n  lay_draft-a/x.gds: {{object: {UPSTREAM}}}\n\
         \x20 Chip/x.gds: {{object: {UPSTREAM}}}\n  chip/y.gds: {{object: {UPSTREAM}}}\n\
         cells: {{Part.lyk:pass: {{tech: Missing}}}}\n\
         entries: {{main.lyk:run: {{tech: A}}}}\n\
         techmap:\n  A: {{abstract: true, source: {{slot: fab, path: p.lyk}}, bases: [B]}}\n\
         \x20 B: {{abstract: false, source: {{self: Absent.lyk}}, bases: [A]}}\n"
    );
    let deps = format!("{MANIFEST}dependencies:\n  toa: [{UPSTREAM}]\n");
    let local = Local { objects: BTreeMap::from([(UPSTREAM.into(), yaml(LL))]), ..Local::default() };
    let (ps, _) = validate(&deps, &t, &files(&[("part.lyk", ""), ("main.lyk", "")]), &local);
    for message in [
        "reserved name",
        "nested object name",
        "differ only in case",
        "exact spelling",
        "reserved Laylark",
        "must be defined in techmap",
        "must be a concrete",
        "declared as external",
        "contain a cycle",
        "must have kind 'gds'",
        "the file pdk.lyk",
        "the file absent.gds",
    ] {
        says(&ps, message, Level::Error, false);
    }
}

#[test]
fn docstrings_expect_one_plain_literal_and_ignore_comments_and_string_contents() {
    let good = concat!(
        "# SPDX-License-Identifier: MIT\r\n",
        "r'''another load(\"@notdeclared/a.lyk\", \"A\")\r\nk'''\r\n",
        "# extra comment\r\n\r\n",
        "from  __future__ import laylark_0_2 # trailing comment\r\n",
        "note = '''class Fake(BaseTech):\r\n    pass\r\n'''\r\n",
    );
    let (ps, skipped) = validate(MANIFEST, LL, &[("src/main.lyk".into(), good.as_bytes().to_vec())], &Nothing);
    assert!(ps.is_empty() && skipped.is_empty(), "{ps:?} {skipped:?}");
    for header in ["b'bytes'\n", "f'format'\n", "('parenthesized')\n", "'one'\n'second'\n"] {
        let data = format!("{header}{MARKER}").into_bytes();
        let (ps, _) = validate(MANIFEST, LL, &[("src/main.lyk".into(), data)], &Nothing);
        says(&ps, "first non-docstring", Level::Error, true);
    }
    let (ps, _) = validate(MANIFEST, LL, &[("src/main.lyk".into(), vec![0xff]), ("extra".into(), vec![])], &Nothing);
    says(&ps, "must be UTF-8", Level::Error, true);
    says(&ps, "does not have", Level::Error, true);
}

#[test]
fn direct_cells_entries_and_class_facades_use_the_actual_definitions() {
    let inputs = files(&[
        ("_private.lyk", "class Helper:\n    pass\n@abstract\nclass Iface(BaseTech, Helper):\n    @cell\n    def custom(self):\n        pass\n"),
        ("api.lyk", "load('./_private.lyk', _I='Iface'); Public = _I\rclass Ordinary:\n    pass\n"),
        ("impl.lyk", "load('./api.lyk', 'Public')\nclass Impl(Public):\n    pass\n"),
        ("cell.lyk", "load('./api.lyk', Design='Public')\nCELL_TECH = (Design, BaseTech)\n@cell(tech=CELL_TECH)\ndef Direct():\n    pass\nFacade = Direct\n"),
        ("_entry.lyk", "load('./impl.lyk', 'Impl')\n@entry(tech=Impl, dbu=0.001, grid=0.001, netlists={'a=b': 'x.sp'})\ndef _run():\n    pass\nAlias = _run\n"),
    ]);
    let m = format!("{MANIFEST}dependencies:\n  toa: [{CKT}]\n");
    let t = format!(
        "{LL}classes: {{api.lyk:Public: {{tech: Iface}}, api.lyk:Ordinary: {{}}}}\n\
         cells: {{cell.lyk:Direct: {{tech: [BaseTech, Iface]}}}}\n\
         entries: {{_entry.lyk:_run: {{tech: Impl, netlists: {{'a=b': {CKT}}}}}}}\n\
         techmap:\n  Iface: {{abstract: true, source: {{self: _private.lyk}}, bases: [BaseTech]}}\n\
         \x20 Impl: {{abstract: false, source: {{self: impl.lyk}}, bases: [Iface]}}\n"
    );
    let (ps, skipped) = validate(&m, &t, &inputs, &Nothing);
    assert!(ps.is_empty() && skipped.is_empty(), "{ps:?} {skipped:?}");

    let broken = t
        .replace("tech: [BaseTech, Iface]", "tech: [BaseTech, Impl]")
        .replace("api.lyk:Public: {tech: Iface}", "api.lyk:Public: {}")
        .replace("api.lyk:Ordinary: {}", "api.lyk:Ordinary: {tech: Iface}")
        .replace("abstract: true", "abstract: false")
        .replace("'a=b': ckt", "missing: ckt");
    let (ps, _) = validate(&m, &broken, &inputs, &Nothing);
    for message in [
        "must declare tech",
        "cannot declare tech",
        "source tech binding does not match",
        "disagrees with the source @abstract",
        "not declared in @entry netlists",
    ] {
        says(&ps, message, Level::Error, true);
    }

    let alias = t.replace("cell.lyk:Direct", "cell.lyk:Facade").replace("_entry.lyk:_run", "_entry.lyk:Alias");
    let (ps, _) = validate(&m, &alias, &inputs, &Nothing);
    says(&ps, "directly at module level as @cell", Level::Error, true);
    says(&ps, "directly at module level as @entry", Level::Error, true);
}

#[test]
fn crossing_roots_resolves_the_facade_and_checks_upstream_projection() {
    let m = format!("{MANIFEST}dependencies:\n  toa: [{UPSTREAM}]\n");
    let t = format!(
        "{LL}uses: {{up: {UPSTREAM}}}\n\
         techmap:\n  Parent: {{abstract: true, source: {{object: {UPSTREAM}, path: public.lyk, symbol: Public}}, bases: [BaseTech]}}\n\
         \x20 Child: {{abstract: false, source: {{self: main.lyk}}, bases: [Parent]}}\n"
    );
    let inputs = files(&[("main.lyk", "load('@up/public.lyk', Alias='Public')\nclass Child(Alias):\n    pass\n")]);
    let upstream = yaml(&format!(
        "{LL}classes: {{public.lyk:Public: {{tech: Iface}}}}\n\
         techmap: {{Iface: {{abstract: true, source: {{self: _tech.lyk}}, bases: [BaseTech]}}}}\n"
    ));
    let mut local = Local { objects: BTreeMap::from([(UPSTREAM.into(), upstream)]), ..Local::default() };
    let (ps, skipped) = validate(&m, &t, &inputs, &local);
    assert!(ps.is_empty() && skipped.iter().any(|(_, why)| why.contains("C3")), "{ps:?} {skipped:?}");

    local.missing_source = Some((UPSTREAM.into(), "src/public.lyk".into()));
    let (ps, _) = validate(&m, &t, &inputs, &local);
    says(&ps, "src/public.lyk is missing", Level::Error, true);
    local.missing_source = None;

    for (file, bytes) in files(&[
        ("public.lyk", "load('./_tech.lyk', _I='Iface')\nPublic = _I\n"),
        ("_tech.lyk", "@abstract\nclass Iface(BaseTech):\n    pass\n"),
    ]) {
        local.files.insert((UPSTREAM.into(), file), bytes);
    }
    let (ps, skipped) = validate(&m, &t, &inputs, &local);
    assert!(ps.is_empty() && skipped.is_empty(), "{ps:?} {skipped:?}");

    let wrong = t.replace("abstract: true", "abstract: false");
    let (ps, _) = validate(&m, &wrong, &inputs, &local);
    says(&ps, "abstract disagrees with", Level::Error, true);

    let duplicate = t.replace("  Child:", &format!(
        "  Same: {{abstract: true, source: {{object: {UPSTREAM}, path: public.lyk, symbol: Public}}, bases: [BaseTech]}}\n  Child:"
    )).replace("bases: [Parent]", "bases: [Parent, Same]");
    let (ps, _) = validate(&m, &duplicate, &inputs, &local);
    says(&ps, "same class definition more than once", Level::Error, false);
}

#[test]
fn projection_c3_can_pass_while_the_full_class_graph_fails() {
    let input = files(&[(
        "t.lyk",
        "load('@pdk/base.lyk', 'Unavailable')\nclass Mix:\n    pass\nclass Left(Mix, BaseTech):\n    pass\n\
         class Right(BaseTech, Mix):\n    pass\nclass Diamond(Left, Right):\n    pass\nclass Incomplete(Diamond, Unavailable):\n    pass\n",
    )]);
    let t = format!(
        "{LL}uses: {{pdk: external}}\ntechmap:\n  Left: {{abstract: false, source: {{self: t.lyk}}, bases: [BaseTech]}}\n\
         \x20 Right: {{abstract: false, source: {{self: t.lyk}}, bases: [BaseTech]}}\n\
         \x20 Diamond: {{abstract: false, source: {{self: t.lyk}}, bases: [Left, Right]}}\n"
    );
    let (ps, skipped) = validate(MANIFEST, &t, &input, &Nothing);
    says(&ps, "Diamond' has no consistent full C3 order", Level::Error, true);
    assert!(!ps.iter().any(|p| !p.forceable), "{ps:?}");
    assert!(!ps.iter().any(|p| p.message.contains("Incomplete")), "{ps:?}");
    assert!(skipped.iter().any(|(_, why)| why.contains("C3 for 'Incomplete'")), "{skipped:?}");
}

#[test]
fn projection_c3_can_fail_while_the_full_class_graph_passes() {
    let input = files(&[("t.lyk", concat!(
        "class Mix:\n    pass\nclass A(BaseTech):\n    pass\nclass B(Mix):\n    pass\nclass C(BaseTech):\n    pass\n",
        "class D(B, A):\n    pass\nclass E(C, A):\n    pass\nclass F(D, C, B):\n    pass\nclass G(F, D, E):\n    pass\n",
    ))]);
    let t = format!(
        "{LL}techmap:\n  A: {{abstract: false, source: {{self: t.lyk}}, bases: [BaseTech]}}\n\
         \x20 C: {{abstract: false, source: {{self: t.lyk}}, bases: [BaseTech]}}\n\
         \x20 D: {{abstract: false, source: {{self: t.lyk}}, bases: [A]}}\n\
         \x20 E: {{abstract: false, source: {{self: t.lyk}}, bases: [C, A]}}\n\
         \x20 F: {{abstract: false, source: {{self: t.lyk}}, bases: [D, C]}}\n\
         \x20 G: {{abstract: false, source: {{self: t.lyk}}, bases: [F, D, E]}}\n"
    );
    let (ps, skipped) = validate(MANIFEST, &t, &input, &Nothing);
    assert!(ps.is_empty() && skipped.is_empty(), "{ps:?} {skipped:?}");

    let projection_only = format!("{LL}{}", t[LL.len()..].replace("{self: t.lyk}", "anonymous"));
    let (ps, skipped) = validate(MANIFEST, &projection_only, &files(&[("empty.lyk", "")]), &Nothing);
    assert!(ps.is_empty(), "{ps:?}");
    assert!(skipped.iter().any(|(key, why)| key.ends_with("/G") && why.contains("C3")), "{skipped:?}");
}

#[test]
fn class_placement_paths_license_and_dynamic_inputs_have_distinct_diagnostics() {
    let m = MANIFEST;
    let t = format!("{LL}uses: {{sealed: external}}\n");
    let input = vec![
        (
            "src/main.lyk".into(),
            format!(
                concat!(
            "# SPDX-License-Identifier: GPL-3.0-only\n{}",
            "load('@sealed/api.lyk', 'HiddenBase')\n",
            "class Ordinary:\n    pass\nclass Foundry(BaseTech):\n    pass\nclass Unknown(HiddenBase):\n    pass\n",
            "@cell(tech=BaseTech)\ndef C():\n",
            "    waiver('reason', '@missing/a.lyk:Cell:flag')\n",
            "    waiver(target=r'@sealed/_api.lyk:Cell:flag')\n",
            "    waiver(target=f'@sealed/{{name}}.lyk:Cell:flag')\n",
            "    waiver(cls='assert_width', reason='test')\n",
            "    gds_file(path='unlisted.gds')\n    gds_file(path='small.gds')\n",
        ),
                MARKER
            )
            .into_bytes(),
        ),
        ("src/small.gds".into(), vec![0]),
    ];
    let (ps, skipped) = validate(m, &t, &input, &Nothing);
    for message in ["technology class 'Foundry'", "slot 'missing'", "private '_' component", "license header"] {
        says(&ps, message, Level::Error, true);
    }
    says(&ps, "ordinary class 'Ordinary'", Level::Warning, false);
    says(&ps, "unlisted.gds", Level::Warning, false);
    assert!(
        !ps.iter().any(|p| p.message.contains("small.gds") || p.message.contains("ordinary class 'Unknown'")),
        "{ps:?}"
    );
    assert_eq!(skipped.iter().filter(|(_, s)| s.contains("waiver target")).count(), 1, "{skipped:?}");
    assert!(skipped.iter().any(|(_, s)| s.contains("cannot classify 'Unknown'")), "{skipped:?}");
}

#[test]
fn mapped_private_module_uses_its_actual_path_for_class_identity() {
    let m = format!("{MANIFEST}dependencies:\n  file: [{{file: pdk.lyk}}]\n");
    let t = format!(
        "{LL}uses: {{fab: {{file: pdk.lyk}}}}\nentries: {{run.lyk:run: {{tech: Impl}}}}\n\
         techmap: {{Impl: {{abstract: false, source: {{file: pdk.lyk}}, bases: [BaseTech]}}}}\n"
    );
    let input = files(&[("run.lyk", "load('@fab/live.lyk', 'Impl')\n@entry(tech=Impl)\ndef run():\n    pass\n")]);
    let bytes = format!("{MARKER}class Impl(BaseTech):\n    pass\n").into_bytes();
    let mut local = Local::default();
    local.external.insert(("pdk.lyk".into(), None), ("live.lyk".into(), bytes.clone()));
    local.external.insert(("pdk.lyk".into(), Some("live.lyk".into())), ("live.lyk".into(), bytes.clone()));
    let (ps, skipped) = validate(&m, &t, &input, &local);
    assert!(ps.is_empty() && skipped.is_empty(), "{ps:?} {skipped:?}");

    let shared = m.replace("dependencies:\n", "dependencies:\n  toa: [lay_draft-fab]\n");
    let shared_t = t.replace("fab: {file: pdk.lyk}", "fab: lay_draft-fab");
    local.shared_root = Some("lay_draft-fab".into());
    local.files.insert(("lay_draft-fab".into(), "src/live.lyk".into()), bytes.clone());
    let (ps, skipped) = validate(&shared, &shared_t, &input, &local);
    assert!(ps.is_empty() && skipped.is_empty(), "{ps:?} {skipped:?}");
    let both = m.replace("[{file: pdk.lyk}]", "[{file: pdk.lyk}, {file: second.lyk}]");
    let other = t.replace("fab: {file: pdk.lyk}", "fab: {file: second.lyk}");
    local.external.insert(("second.lyk".into(), Some("live.lyk".into())), ("live.lyk".into(), bytes.clone()));
    let (ps, skipped) = validate(&both, &other, &input, &local);
    assert!(ps.is_empty() && skipped.is_empty(), "{ps:?} {skipped:?}");
    let t = t.replace("source: {file: pdk.lyk}", "source: {file: pdk.lyk, path: api.lyk}");
    local.external.insert(("pdk.lyk".into(), Some("api.lyk".into())), ("live.lyk".into(), bytes));
    let (ps, _) = validate(&m, &t, &input, &local);
    says(&ps, "inconsistent with the declared portable module path", Level::Error, true);
}

fn gds(names: &[&[u8]]) -> Vec<u8> {
    let mut bytes = vec![0, 6, 0, 2, 0x02, 0x58];
    for name in names {
        bytes.extend([0, 28, 5, 2]);
        bytes.extend([0; 24]);
        let size = name.len() + name.len() % 2;
        bytes.extend(u16::try_from(size + 4).unwrap().to_be_bytes());
        bytes.extend([6, 6]);
        bytes.extend_from_slice(name);
        if name.len() % 2 != 0 {
            bytes.push(0);
        }
        bytes.extend([0, 4, 7, 0]);
    }
    bytes.extend([0, 4, 4, 0]);
    bytes
}

#[test]
fn gds_size_digest_and_real_structure_names_are_checked() {
    assert_eq!(lay::md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
    let top = "$A.VERY-LONG-STRUCTURE-NAME-WITH?A-LABEL";
    let bytes = gds(&[top.as_bytes(), b"\xff"]);
    let path = "data/top.gds";
    let t = format!(
        "kind: gds\npath: {path}\nsize: {}\nmd5: '{}'\ntops: {{'{top}': {{}}}}\n",
        bytes.len(),
        lay::md5_hex(&bytes),
    );
    let (ps, skipped) = validate(MANIFEST, &t, &[(path.into(), bytes.clone())], &Nothing);
    assert_eq!(ps.len(), 1, "{ps:?} {skipped:?}");
    says(&ps, "cannot be represented", Level::Warning, false);
    assert!(skipped.is_empty());

    let t = t
        .replace(&format!("size: {}", bytes.len()), "size: 0")
        .replace(top, "ABSENT")
        .replace(&lay::md5_hex(&bytes), "00000000000000000000000000000000");
    let (ps, _) = validate(MANIFEST, &t, &[(path.into(), bytes)], &Nothing);
    for message in ["expected 0", "do not match md5", "does not exist"] {
        says(&ps, message, Level::Error, true);
    }

    let short = [0, 6, 0, 2, 0];
    let (ps, _) = validate(MANIFEST, &t, &[(path.into(), short.to_vec())], &Nothing);
    says(&ps, "six-byte HEADER", Level::Error, true);
}

#[test]
fn external_gds_absence_is_unchecked_and_an_unlocked_input_warns() {
    let bytes = gds(&[]);
    let m = format!("{MANIFEST}dependencies:\n  file: [{{file: ext.gds}}]\n");
    let t = format!("kind: gds\nfile: ext.gds\nsize: {}\n", bytes.len());
    let (ps, skipped) = validate(&m, &t, &[], &Nothing);
    says(&ps, "unlocked external GDS", Level::Warning, false);
    assert!(skipped.iter().any(|(_, s)| s.contains("unavailable")), "{skipped:?}");
    let mut local = Local::default();
    local.external.insert(("ext.gds".into(), None), ("mapped.gds".into(), bytes.clone()));
    let locked = m.replace(
        "file: ext.gds",
        "file: ext.gds, sha256: 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'",
    );
    let (ps, skipped) = validate(&locked, &t, &[], &local);
    assert!(ps.is_empty() && skipped.is_empty(), "{ps:?} {skipped:?}");
    let inline = format!("{LL}gds: {{use.gds: {{file: ext.gds, size: 1}}}}\n");
    let (ps, _) = validate(&locked, &inline, &files(&[("a.lyk", "")]), &local);
    says(&ps, "expected 1", Level::Error, true);
}

#[test]
fn layout_labels_and_circuit_interface_checks_use_declared_dependencies() {
    let m = format!("{MANIFEST}dependencies:\n  toa: [{IFC}, {CKT}]\n");
    let t = format!("kind: gds\nfile: chip.gds\nsize: 4\ntops: {{A: {{ifc: {IFC}, ckt: {CKT}}}, B: {{ifc: {IFC}}}}}\n");
    let local = Local {
        objects: BTreeMap::from([
            (IFC.into(), yaml("module: chip\n")),
            (CKT.into(), yaml(&format!("ifc: {OTHER_IFC}\n"))),
        ]),
        ..Local::default()
    };
    let (ps, _) = validate(&m, &t, &[], &local);
    says(&ps, "does not agree with the interface", Level::Error, false);
    let label = |lookup: &dyn Lookup, type_yaml: &str| {
        readable::label(LAY, &yaml(&m), Some(&yaml(type_yaml)), Some("unit"), 2, None, lookup).unwrap()
    };
    assert_eq!(label(&local, &t), "chip/unit.g2");
    let mut implicit = Local::default();
    implicit.objects.insert(IFC.into(), yaml("module: chip\n"));
    implicit.objects.insert(CKT.into(), yaml(&format!("ifc: {IFC}\n")));
    assert_eq!(label(&implicit, &format!("kind: gds\ntops: {{A: {{ckt: {CKT}}}}}\n")), "chip/unit.g2");
    assert_eq!(label(&Nothing, &t), "unit.g2");
    let many = t.replace(&format!("B: {{ifc: {IFC}}}"), &format!("B: {{ifc: {OTHER_IFC}}}"));
    assert_eq!(label(&local, &many), "unit.g2");
}

#[test]
fn gds_paths_follow_the_calling_module_and_the_search_root() {
    let t = format!("{LL}gds: {{mapped.gds: {{object: {UPSTREAM}}}}}\n");
    let m = format!("{MANIFEST}dependencies:\n  toa: [{UPSTREAM}]\n");
    let mut input = files(&[(
        "inner/a.lyk",
        "MAPPED = './mapped.gds'\ndef ex():\n    gds_file('../data.gds')\n    gds_file(MAPPED)\n    gds_file('../missing.gds')\n",
    )]);
    input.push(("src/data.gds".into(), vec![]));
    let (ps, _) = validate(&m, &t, &input, &Nothing);
    assert_eq!(ps.len(), 1, "{ps:?}");
    says(&ps, "missing.gds", Level::Warning, false);
}

#[test]
fn imported_waiver_calls_follow_facades() {
    let input = files(&[
        (
            "caller.lyk",
            "load('./api.lyk', w='Public')\nw(reason='why', target='@undeclared/a.lyk:C:flag')\nw('why', dynamic)\n",
        ),
        ("api.lyk", "load('./helpers.lyk', _w='W')\nPublic = _w\n"),
        ("helpers.lyk", "W = waiver\n"),
    ]);
    let (ps, skipped) = validate(MANIFEST, LL, &input, &Nothing);
    says(&ps, "slot 'undeclared'", Level::Error, true);
    assert!(skipped.iter().any(|(_, s)| s.contains("waiver target")), "{skipped:?}");
}

#[test]
fn local_names_shadow_imported_waivers_only_inside_the_function() {
    let input = files(&[
        ("caller.lyk", "load('./helpers.lyk', w='W')\ndef f(w):\n    w('x', '@param/a.lyk:C:flag')\ndef g():\n    w = other\n    w('x', '@local/a.lyk:C:flag')\ndef h():\n    w('x', '@real/a.lyk:C:flag')\n"),
        ("helpers.lyk", "W = waiver\n"),
    ]);
    let (ps, _) = validate(MANIFEST, LL, &input, &Nothing);
    says(&ps, "slot 'real'", Level::Error, true);
    assert!(!ps.iter().any(|p| p.message.contains("slot 'param'") || p.message.contains("slot 'local'")), "{ps:?}");
}

#[test]
fn unpacking_and_loop_targets_shadow_waivers_throughout_the_function() {
    for assignment in [
        "w, n = (other, 0)",
        "(w, n) = pair",
        "[n, (w, m)] = pair",
        "for w in items:\n        pass",
        "if True: w = other",
        "if False:\n        pass\n    else: w = other",
        "for i in items: w = other",
    ] {
        let caller = format!("load('./helpers.lyk', w='W')\ndef f():\n    w('x', '@before/a.lyk:C:flag')\n    {assignment}\n    w('x', '@after/a.lyk:C:flag')\ndef g():\n    w[0] = other\n    w('x', '@real/a.lyk:C:flag')\n");
        let input = files(&[("caller.lyk", &caller), ("helpers.lyk", "W = waiver\n")]);
        let (ps, _) = validate(MANIFEST, LL, &input, &Nothing);
        says(&ps, "slot 'real'", Level::Error, true);
        assert!(
            !ps.iter().any(|p| p.message.contains("slot 'before'") || p.message.contains("slot 'after'")),
            "{assignment}: {ps:?}"
        );
    }
}
