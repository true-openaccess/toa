//! Verifying from the files (7.4) with each file hashed as it is read gives what reading every
//! file into memory gives: the same hash and the same problems, for the objects of the examples
//! and for trees made for the test.

#[path = "support.rs"]
mod support;

use std::path::Path;

use support::{temp, write};
use toa_repo::fs::{verify_dir, verify_dir_in_memory};

fn same(dir: &Path) {
    let a = verify_dir(dir).unwrap();
    let b = verify_dir_in_memory(dir).unwrap();
    assert_eq!(a.hash, b.hash, "{}", dir.display());
    let codes = |v: &toa_core::object::Verified| {
        v.problems.iter().map(|p| (p.code.clone(), p.path.clone())).collect::<Vec<_>>()
    };
    assert_eq!(codes(&a), codes(&b), "{}", dir.display());
    assert_eq!(a.manifest, b.manifest);
}

#[test]
fn the_examples() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples");
    let objects = toa_repo::seal::scan(&root).unwrap().objects;
    assert!(objects.len() >= 12, "{objects:?}");
    for o in &objects {
        same(o);
        assert!(verify_dir(o).unwrap().problems.is_empty(), "{}", o.display());
    }
}

#[test]
fn trees_made_for_the_test() {
    let d = temp("streaming");
    let o = d.join("ckt_0123456789abcdef0123456789abcdef01234567");
    write(&o.join("toa.yaml"), b"toa: 1\ntype: ckt\ntitle: x\n");
    write(&o.join("ckt.yaml"), b"ifc: ifc_0123456789abcdef0123456789abcdef01234567\n");
    // larger than one piece read, with bytes of every value
    let big: Vec<u8> = (0..(3u32 << 20) + 17).map(|i| (i.wrapping_mul(2654435761) >> 13).to_le_bytes()[0]).collect();
    write(&o.join("data/big.bin"), &big);
    write(&o.join("data/crlf.scs"), b"a\r\nb\r\n");
    write(&o.join("empty.txt"), b"");
    same(&o);
    // the hash is the files' own, so the name does not match: the same problem both ways
    assert!(verify_dir(&o).unwrap().problems.iter().any(|p| p.code == "E_NAME_MISMATCH"));
    // an empty directory: no hash
    std::fs::create_dir_all(o.join("nothing")).unwrap();
    same(&o);
    assert!(verify_dir(&o).unwrap().hash.is_none());
    std::fs::remove_dir(o.join("nothing")).unwrap();
    // a manifest that does not read
    write(&o.join("toa.yaml"), b"toa: 1\ntype: ckt\ntitle: on\nx: [\n");
    same(&o);
    // the name in the directory then matches
    write(&o.join("toa.yaml"), b"toa: 1\ntype: ckt\ntitle: x\n");
    let h = verify_dir(&o).unwrap().hash.unwrap();
    let named = d.join(format!("ckt_{h}"));
    std::fs::rename(&o, &named).unwrap();
    same(&named);
    assert!(verify_dir(&named).unwrap().problems.is_empty(), "{:?}", verify_dir(&named).unwrap().problems);
}
