use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Fixture {
    dir: PathBuf,
    config: Value,
    data: BTreeMap<String, Value>,
}

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "toa-layout-modules-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self {
            dir,
            config: json!({"entry_root":"design","entry_file":"main.lyk","entry_name":"main","roots":{}}),
            data: BTreeMap::new(),
        }
    }

    fn root(&mut self, name: &str, data: Value) {
        let path = self.dir.join(name);
        fs::create_dir_all(&path).unwrap();
        self.config["roots"][name] = json!({"path":path,"label":name,"mounts":{}});
        self.data.insert(name.to_owned(), data);
    }

    fn write(&self, path: &str, source: &str) -> PathBuf {
        let path = self.dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, source).unwrap();
        path
    }

    fn run(&mut self, spec: Value) -> Result<Vec<Loaded>, String> {
        resolve(Assembly::Strict, &mut self.config, &spec, "design", &self.data, &mut |owner, dep| {
            panic!("unexpected private file {owner}:{dep}")
        })
    }

    fn rules(&self) -> &[Value] {
        self.config["load_overrides"].as_array().unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

const ENTRY: &str = "@entry(tech=BaseImpl)\ndef main():\n    pass\nclass BaseImpl(BaseTech):\n    pass\n";
const BASE: &str = "class BaseImpl(BaseTech):\n    pass\n@entry(tech=BaseImpl)\ndef main():\n    pass\n";
const INTERFACE: &str = "@abstract\nclass I(BaseTech):\n    pass\n";

#[test]
fn original_tree_aliases_facades_priority_and_new_target_dependencies() {
    let mut f = Fixture::new();
    f.root(
        "design",
        json!({
            "uses":{"base":"iface","dep":"dep","alias":"iface"},
            "techmap":{
                "Global":{"source":{"object":"iface","path":"facade.lyk","symbol":"Public"}},
                "Same":{"source":{"object":"iface","path":"i.lyk","symbol":"I"}}
            }
        }),
    );
    f.root(
        "dep",
        json!({
            "uses":{"p":"iface"},
            "techmap":{"Local":{"source":{"object":"iface","path":"i.lyk","symbol":"I"}}}
        }),
    );
    f.root("iface", json!({}));
    f.root("replacement", json!({"uses":{"p":"iface","new_dep":"new_dep"}}));
    f.root("new_dep", json!({"uses":{"p":"iface"}}));
    f.root("scoped", json!({}));
    f.write("iface/i.lyk", INTERFACE);
    f.write("iface/facade.lyk", "load('./i.lyk', _Imported='I')\nPublic = _Imported\n");
    f.write(
        "design/main.lyk",
        &format!(
            "load('@base/facade.lyk', A='Public')\nload('@alias/i.lyk', B='I')\nload('@dep/sub.lyk', 'Sub')\n{BASE}"
        ),
    );
    f.write("design/duplicate.lyk", "load('@base/facade.lyk', Other='Public')\n");
    f.write("dep/sub.lyk", "load('@p/i.lyk', 'I')\nSub = I\n");
    f.write("replacement/r.lyk", "load('@p/i.lyk', 'I')\nload('@new_dep/n.lyk', 'N')\nclass R(I):\n    pass\n");
    f.write("new_dep/n.lyk", "load('@p/i.lyk', 'I')\nN = I\n");
    f.write("scoped/s.lyk", "class S(BaseTech):\n    pass\n");
    let global = json!({"tech_key":"Global","target":"replacement","file":"r.lyk","class":"R"});
    let local = json!({"caller_root":"dep","tech_key":"Local","target":"scoped","file":"s.lyk","class":"S"});
    let loaded = f.run(json!({"overrides":[global, local]})).unwrap();
    assert!(loaded.iter().any(|l| l.root == "new_dep"));
    assert!(loaded.iter().any(|l| l.root == "iface" && l.file == "i.lyk"));
    assert_eq!(f.rules().iter().filter(|row| row["from_path"] == "@base/facade.lyk").count(), 1);
    assert!(f.rules().iter().any(|row| row["from_path"] == "@alias/i.lyk" && row["from_symbol"] == "I"));
    assert!(f.rules().iter().any(|row| row["caller_root"] == "dep" && row["to_root"] == "scoped"));
    assert!(!f.rules().iter().any(|row| matches!(row["caller_root"].as_str(), Some("replacement" | "new_dep"))));
    let same = json!({"tech_key":"Same","target":"scoped","file":"s.lyk","class":"S"});
    assert!(f.run(json!({"overrides":[global, same]})).unwrap_err().contains("conflicting whole-tree"));
    let mut same = same;
    same["caller_root"] = "design".into();
    let mut global = global;
    global["caller_root"] = "design".into();
    assert!(f.run(json!({"overrides":[global, same]})).unwrap_err().contains("conflicting load overrides"));
}

fn raw(path: &str, target: &str) -> Value {
    json!({"caller_root":"design","from_path":path,"from_symbol":"I","to_root":"design","to_path":target,"to_symbol":"I"})
}

#[test]
fn raw_is_single_hop_with_valid_file_exemption_and_conflicts() {
    let mut f = Fixture::new();
    f.root("design", json!({"techmap":{"I":{"source":{"self":"i.lyk"}}}}));
    f.write("design/main.lyk", &format!("load('./keep.lyk', 'A')\nload('./change.lyk', 'B')\n{BASE}"));
    f.write("design/i.lyk", INTERFACE);
    f.write("design/new.lyk", "class I(BaseTech):\n    pass\n");
    f.write("design/keep.lyk", "load('./i.lyk', 'I')\nA = I\n");
    f.write("design/change.lyk", "load('./i.lyk', 'I')\nB = I\n");
    let mut exempt = raw("./i.lyk", "i.lyk");
    exempt["caller_file"] = "./keep.lyk".into();
    let redirect = raw("i.lyk", "./new.lyk");
    let chain = raw("./new.lyk", "i.lyk");
    let loaded = f.run(json!({"raw_overrides":[exempt,redirect,chain]})).unwrap();
    assert!(loaded.iter().any(|l| l.file == "i.lyk"));
    assert!(loaded.iter().any(|l| l.file == "new.lyk"));
    assert!(f.rules().iter().any(|row| row["caller_file"] == "keep.lyk"));
    let duplicate = raw("././i.lyk", "i.lyk");
    assert!(f.run(json!({"raw_overrides":[redirect,duplicate]})).unwrap_err().contains("conflicting load overrides"));
    let shorthand = json!({"tech_key":"I","target":"design","file":"new.lyk","class":"I"});
    assert!(f
        .run(json!({"raw_overrides":[redirect],"overrides":[shorthand]}))
        .unwrap_err()
        .contains("conflicting load overrides"));
    f.write("design/new.lyk", "load('./i.lyk', _Recur='I')\nI = _Recur\n");
    assert!(f.run(json!({"raw_overrides":[redirect]})).unwrap_err().contains("E4-5"));
}

#[test]
fn statically_waived_missing_slot_and_multisymbol_residual() {
    let mut f = Fixture::new();
    f.root("design", json!({"uses":{"pdk":"external"},"techmap":{"I":{"source":{"slot":"pdk","path":"_hidden.lyk"}}}}));
    f.root("replacement", json!({}));
    f.write("replacement/r.lyk", INTERFACE);
    f.write(
        "design/main.lyk",
        &format!("{BASE}\ndef work():\n    waiver(target='@pdk/_hidden.lyk:I.Method:assertion')\n"),
    );
    let mut rule = raw("@pdk/_hidden.lyk", "r.lyk");
    rule["to_root"] = "replacement".into();
    let loaded = f.run(json!({"raw_overrides":[rule]})).unwrap();
    assert_eq!(loaded.len(), 1);
    assert!(!f.config["roots"]["design"]["mounts"].as_object().unwrap().contains_key("pdk"));

    f.write("design/main.lyk", &format!("load('@pdk/_hidden.lyk', 'I', helper_alias='helper')\n{BASE}"));
    let error = f.run(json!({"raw_overrides":[rule]})).unwrap_err();
    assert!(error.contains("E4-9") && error.contains("helper"));
}

#[test]
fn unmounted_techmap_slot_shorthand_and_dynamic_waivers() {
    let mut f = Fixture::new();
    f.root("design", json!({"uses":{"pdk":"external","left":{"file":"z.lyk"},"right":{"file":"a.lyk"},"same":{"file":"b.lyk"}},"techmap":{"I":{"source":{"slot":"pdk","path":"i.lyk"}}}}));
    f.root("replacement", json!({}));
    f.write("replacement/r.lyk", INTERFACE);
    f.write("design/main.lyk", &format!("{BASE}\ndef work():\n    waiver(target='@pdk/i.lyk:I.M:check')\n"));
    let spec = json!({"overrides":[{"tech_key":"I","target":"replacement","file":"r.lyk","class":"I"}]});
    assert_eq!(f.run(spec.clone()).unwrap().len(), 1);
    assert_eq!(f.rules()[0]["from_path"], "@pdk/i.lyk");
    f.write("design/main.lyk", &format!("{BASE}\ndef work():\n    alias = waiver\n    alias(target=name)\n"));
    let z = f.write("z-private/z.lyk", "");
    let a = f.write("a-private/a.lyk", "");
    let b = f.write("a-private/b.lyk", "");
    let mut verified = BTreeSet::new();
    let mut private = |owner: &str, dep: &str| {
        assert_eq!(owner, "design");
        verified.insert(dep.to_owned());
        Ok(match dep {
            "z.lyk" => z.clone(),
            "a.lyk" => a.clone(),
            "b.lyk" => b.clone(),
            _ => panic!("{dep}"),
        })
    };
    let original = f.config.clone();
    let err = resolve(Assembly::Strict, &mut f.config, &spec, "design", &f.data, &mut private).unwrap_err();
    assert!(err.contains("dynamic waiver") && err.contains("pdk"));
    assert_eq!(f.config, original);
    f.config["roots"]["design"]["mounts"]["pdk"] = "replacement".into();
    let loaded = resolve(Assembly::Strict, &mut f.config, &json!({}), "design", &f.data, &mut private).unwrap();
    assert_eq!(loaded.len(), 1);
    assert_eq!(verified, BTreeSet::from(["a.lyk".to_owned(), "b.lyk".to_owned(), "z.lyk".to_owned()]));
    let mounts = &f.config["roots"]["design"]["mounts"];
    assert_eq!(mounts["right"], "file_01");
    assert_eq!(mounts["same"], "file_01");
    assert_eq!(mounts["left"], "file_02");
}

#[test]
fn checks_unused_raw_rules_and_loaded_but_unselected_entry() {
    let mut f = Fixture::new();
    f.root("design", json!({}));
    f.write("design/main.lyk", &format!("load('./optional.lyk', 'helper')\n{BASE}"));
    f.write("design/optional.lyk", "load('./concrete.lyk', T='I')\nAlias = T\n@entry(tech=(Alias))\ndef secondary():\n    pass\ndef helper():\n    pass\n");
    f.write("design/concrete.lyk", "class I(BaseTech):\n    pass\n");
    f.write("design/i.lyk", INTERFACE);
    let bad = raw("./unused.lyk", "missing.lyk");
    assert!(f.run(json!({"raw_overrides":[bad]})).unwrap_err().contains("E4-10"));
    let mut bad = raw("./unused.lyk", "i.lyk");
    bad["from_symbol"] = "class".into();
    assert!(f.run(json!({"raw_overrides":[bad]})).unwrap_err().contains("E4-10"));
    let error = f.run(json!({"raw_overrides":[raw("./concrete.lyk","i.lyk")]})).unwrap_err();
    assert!(error.contains("E18-11") && error.contains("optional.lyk:secondary"));
}

#[test]
fn single_cell_tech_sources_and_direct_cell() {
    let mut f = Fixture::new();
    f.root("design", json!({"techmap":{"P":{"source":{"object":"pdk","path":"facade.lyk","symbol":"Public"}}}}));
    f.root("pdk", json!({}));
    f.write("design/_cell.lyk", "@cell(tech=BaseTech)\ndef C():\n    pass\n");
    f.write("pdk/_hidden.lyk", "class I(BaseTech):\n    pass\n");
    f.write("pdk/facade.lyk", "load('./_hidden.lyk', _I='I')\nPublic = _I\n");
    for key in ["entry_root", "entry_file", "entry_name"] {
        f.config.as_object_mut().unwrap().remove(key);
    }
    f.config["single_cell"] = json!({"root":"design","file":"_cell.lyk","cell":"C","tech":"P"});
    let loaded = f.run(json!({})).unwrap();
    assert_eq!(loaded.len(), 3);
    assert_eq!(f.config["single_cell"]["tech"], json!({"root":"pdk","file":"facade.lyk","class":"Public"}));
    f.config["single_cell"]["tech"]["file"] = "_hidden.lyk".into();
    assert!(f.run(json!({})).unwrap_err().contains("E4-10"));
    f.config["single_cell"]["tech"]["file"] = "facade.lyk".into();
    f.write("design/_cell.lyk", "load('./c.lyk', 'C')\n");
    f.write("design/c.lyk", "@cell(tech=BaseTech)\ndef C():\n    pass\n");
    assert!(f.run(json!({})).unwrap_err().contains("E5-5"));
}

#[test]
fn source_facts_handle_multiline_decorators_comments_aliases_and_dynamic_gds() {
    let mut f = Fixture::new();
    f.root("design", json!({}));
    let program = r#"
"""Examples like gds_file("ignore.gds") and load("./ignore.lyk", "Ignore")."""
# waiver(target="@missing/i.lyk:I:x")
class BaseImpl(BaseTech):
    pass
NETS = {"sch=v2": factory({"nested": [1, 2]})}
@entry(
    tech=BaseImpl,
    netlists=NETS,
)
def main():
    a = gds_file(r"./real.gds", options={"key": (2, 3)})
    b = f"{gds_file('./inside.gds')}"
    c = gds_file("known.gds", **opts)
    fn = gds_file
    fn(filename)
"#;
    f.write("design/main.lyk", program);
    f.write("design/unloaded.lyk", "gds_file('secret.gds')\n");
    f.config["netlist_map"] = json!({"sch=v2":{}});
    let loaded = f.run(json!({})).unwrap();
    assert_eq!(loaded[0].gds, ["inside.gds", "real.gds"]);
    assert!(loaded[0].dynamic_gds);
    f.config["netlist_map"]["unknown"] = json!({});
    assert!(f.run(json!({})).unwrap_err().contains("unknown"));
    assert_eq!(
        load_requests("load('../i.lyk', I='Original')\nload('@p/./sub.lyk', 'Foo')", "sub/x.lyk").unwrap(),
        [("./i.lyk".into(), "Original".into()), ("@p/sub.lyk".into(), "Foo".into())]
    );
    assert!(load_requests("load('../../i.lyk', 'I')", "sub/x.lyk").is_err());
    assert!(source::scan(ENTRY).is_ok());
}

#[cfg(unix)]
#[test]
fn symlink_keeps_requested_filename_and_rejects_escaping_links() {
    use std::os::unix::fs::symlink;

    let mut f = Fixture::new();
    f.root("design", json!({"uses":{"p":{"file":"original.lyk"}}}));
    let actual = f.write("private/physical.lyk", "class I(BaseTech):\n    pass\n");
    symlink("physical.lyk", f.dir.join("private/load.lyk")).unwrap();
    f.write("design/main.lyk", &format!("load('@p/load.lyk', 'I')\n{BASE}"));
    let mut private = |_: &str, _: &str| Ok(actual.clone());
    let edges = resolve(Assembly::Strict, &mut f.config, &json!({}), "design", &f.data, &mut private).unwrap();
    assert!(edges.iter().any(|l| l.file == "load.lyk"));
    f.config["roots"]["design"]["mounts"] = json!({});
    let other = f.write("outside/elsewhere.lyk", INTERFACE);
    symlink(other, f.dir.join("private/escape.lyk")).unwrap();
    f.write("design/main.lyk", &format!("load('@p/escape.lyk', 'I')\n{BASE}"));
    assert!(resolve(Assembly::Strict, &mut f.config, &json!({}), "design", &f.data, &mut private)
        .unwrap_err()
        .contains("E4-1"));
}

#[test]
fn private_identity_matches_different_representatives_without_a_final_mount() {
    let mut f = Fixture::new();
    f.root(
        "design",
        json!({
            "uses":{"left":{"file":"left.lyk"},"right":{"file":"right.lyk"},"unused":{"file":"missing.lyk"}},
            "techmap":{"I":{"source":{"file":"left.lyk","path":"iface.lyk"}}}
        }),
    );
    f.root("replacement", json!({}));
    f.write("private/iface.lyk", INTERFACE);
    let left = f.write("private/left.lyk", "");
    let right = f.write("private/right.lyk", "");
    f.write("replacement/r.lyk", "class I(BaseTech):\n    pass\n");
    f.write("design/main.lyk", &format!("load('@right/iface.lyk', Renamed='I')\n{BASE}"));
    f.write("design/unused.lyk", "load('@unused/no-file.lyk', 'Helper')\n");
    let spec = json!({"overrides":[{"tech_key":"I","target":"replacement","file":"r.lyk","class":"I"}]});
    let loaded = resolve(Assembly::Strict, &mut f.config, &spec, "design", &f.data, &mut |_, dep| match dep {
        "left.lyk" => Ok(left.clone()),
        "right.lyk" => Ok(right.clone()),
        _ => Err("missing workspace file row".into()),
    })
    .unwrap();
    assert!(loaded.iter().any(|l| l.root == "replacement"));
    assert_eq!(f.rules()[0]["from_path"], "@right/iface.lyk");
    assert_eq!(f.config["roots"]["design"]["mounts"], json!({}));
    assert!(f.config["roots"].get("file_01").is_none());
}

#[test]
fn parent_relative_bundled_gds_and_escaped_paths() {
    let mut f = Fixture::new();
    f.root("design", json!({}));
    f.config["entry_file"] = "sub/main.lyk".into();
    f.write("design/sub/main.lyk", &format!("{BASE}\ndef cell_with_gds():\n    gds_file('../macro.gds')\n"));
    f.write("design/macro.gds", "");
    let loaded = f.run(json!({})).unwrap();
    assert!(loaded[0].gds.is_empty() && !loaded[0].dynamic_gds);
    f.write("design/sub/main.lyk", &format!("{BASE}\ndef cell_with_gds():\n    gds_file('../../outside.gds')\n"));
    assert!(f.run(json!({})).unwrap_err().contains("E12-1"));
}

#[test]
fn builtin_values_cross_facades_and_positional_waivers_bind() {
    let mut f = Fixture::new();
    f.root("design", json!({"uses":{"u":"util","pdk":"external"}}));
    f.root("util", json!({}));
    f.write("util/api.lyk", "read_macro = gds_file\r");
    f.write("util/export.lyk", "load('./api.lyk', _read='read_macro'); Public = _read\r\n");
    f.write("design/main.lyk", &format!("load('@u/export.lyk', read='Public')\rx=read('x.gds')\r{BASE}"));
    assert!(f.run(json!({})).unwrap().iter().any(|l| l.root == "design" && l.dynamic_gds));
    f.write("util/api.lyk", "read_macro = waiver\n");
    assert!(f.run(json!({})).unwrap_err().contains("dynamic waiver"));
    f.write("design/main.lyk", &format!("{BASE}\nwaiver('why','@pdk/tech.lyk:I.Method:assertion')\n"));
    assert!(f.run(json!({})).unwrap_err().contains("E4-9"));
}

#[test]
fn opaque_entry_after_override_is_not_proof_of_concreteness() {
    let mut f = Fixture::new();
    f.root("design", json!({}));
    f.write("design/main.lyk", "load('./i.lyk','I')\n@entry(tech=(I,)[0])\ndef main():\n    pass\n");
    f.write("design/i.lyk", BASE);
    f.write("design/new.lyk", INTERFACE);
    assert!(f.run(json!({"raw_overrides":[raw("./i.lyk","new.lyk")]})).unwrap_err().contains("E18-11"));
}

#[test]
fn callbacks_follow_containers_and_forwarders_but_not_unrelated_calls() {
    let mut f = Fixture::new();
    f.root("design", json!({"uses":{"u":"util","v":"other"}}));
    f.root("util", json!({"uses":{"b":"backend"}}));
    f.root("backend", json!({}));
    f.root("other", json!({}));
    f.write("backend/io.lyk", "def read(reader):\n    return reader('macro.gds')\n");
    f.write("util/api.lyk", "load('@b/io.lyk', 'read')\ndef forward(box):\n    fn = box[0]\n    return read(fn)\n");
    f.write("other/api.lyk", "def unrelated(x):\n    return x\n");
    f.write("design/main.lyk", &format!("load('@u/api.lyk', send='forward')\nload('@v/api.lyk', 'unrelated')\n{BASE}    box = [gds_file]\n    send(box)\n    unrelated(1)\n"));
    let loaded = f.run(json!({})).unwrap();
    for root in ["util", "backend", "other"] {
        assert_eq!(loaded.iter().find(|l| l.root == root).unwrap().dynamic_gds, root != "other");
    }
}

#[test]
fn returned_callback_resolves_before_falling_back_to_other_imports() {
    let mut f = Fixture::new();
    f.root("design", json!({"uses":{"u":"util","v":"other","t":"tech"}}));
    for root in ["util", "other", "tech"] {
        f.root(root, json!({}));
    }
    f.write("util/api.lyk", "def read_macro(reader):\n    return reader('macro.gds')\n");
    f.write("other/api.lyk", "def unrelated(x):\n    return x\n");
    f.write("tech/api.lyk", "class Tech(BaseTech):\n    pass\n");
    let imports = "load('@u/api.lyk', 'read_macro')\nload('@v/api.lyk', 'unrelated')\nload('@t/api.lyk', 'Tech')\n";
    f.write("design/main.lyk", &format!("{imports}def apply(fn):\n    fn(gds_file)\ndef identity(x):\n    return x\nfn = identity(read_macro)\napply(fn)\n{BASE}"));
    let loaded = f.run(json!({})).unwrap();
    for root in ["util", "other", "tech"] {
        assert_eq!(loaded.iter().find(|l| l.root == root).unwrap().dynamic_gds, root == "util", "{root}");
    }
    f.write("design/main.lyk", &format!("{imports}fn = unknown()\nfn(gds_file)\n{BASE}"));
    let loaded = f.run(json!({})).unwrap();
    for root in ["util", "other", "tech"] {
        assert_eq!(loaded.iter().find(|l| l.root == root).unwrap().dynamic_gds, root != "tech", "{root}");
    }
}

#[test]
fn native_root_paths_round_trip_without_separator_changes() {
    for raw in [r"\\?\D:\private pdk\src", r"\\?\UNC\server\share\private"] {
        let encoded = json!({"path": super::super::json_path(Path::new(raw)).unwrap()});
        assert_eq!(encoded["path"], raw);
    }
}

#[cfg(unix)]
#[test]
fn non_utf8_root_is_a_diagnostic() {
    use std::os::unix::ffi::OsStrExt;
    let path = Path::new(std::ffi::OsStr::from_bytes(b"/pdk/\xff"));
    assert!(super::super::json_path(path).unwrap_err().contains("UTF-8"));
}
