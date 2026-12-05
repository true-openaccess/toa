//! Guards against a quadratic step coming back (code review A7, P2, P5): inputs large enough that
//! a look at everything taken so far, for each new entry, would take minutes even in an optimized
//! build, and that the current reading takes about a second in a debug build. The limit is wide, so
//! that a slow machine never fails it; only a step that is quadratic again does.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use toa_core::{manifest, source};

/// Far above what a debug build needs now, far below what a quadratic step needs.
const LIMIT: Duration = Duration::from_secs(60);

fn within<T>(what: &str, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let r = f();
    let took = t.elapsed();
    assert!(took < LIMIT, "{what} took {took:?}: a step that looks through all so far for each entry?");
    r
}

/// A source list of 100,000 objects, each named twice: merged, each object once, in order.
#[test]
fn a_long_source_list_merges_in_time() {
    let n = 100_000;
    let name = |k: usize| format!("ckt_{k:040x}");
    let mut text = String::from("{\"toa\": \"source/2\"}\n");
    for round in 0..2 {
        for k in 0..n {
            let _ = writeln!(
                text,
                "{{\"object\": \"{}\", \"sources\": [{{\"git\": \"https://example.org/l{round}.git\"}}]}}",
                name(k)
            );
        }
    }
    let r = source::read(text.as_bytes(), true, source::Kind::Other, source::MAX_VOLUME, "big.source.jsonl");
    assert!(r.problems.is_empty(), "{:?}", r.problems.first());
    let merged = within("merging 200,000 object lines", || source::merged_objects(&r.lines));
    assert_eq!(merged.len(), n);
    assert_eq!(merged[n - 1].object, name(n - 1));
    assert_eq!(merged[0].sources.len(), 2);
}

/// A manifest whose mapping has 100,000 keys, block and flow: each key once; the key written twice
/// is found, at its line.
#[test]
fn a_wide_mapping_reads_in_time() {
    let n = 100_000;
    let head = "toa: 1\ntype: doc\ntitle: D\nlicense: MIT\n";
    let block: String = (0..n).map(|k| format!("  k{k:06}: v\n")).collect();
    let text = format!("{head}extra:\n{block}");
    let m = within("a block mapping of 100,000 keys", || manifest::parse(text.as_bytes()));
    assert!(m.is_ok());
    let flow: Vec<String> = (0..n).map(|k| format!("k{k:06}: v")).collect();
    let text = format!("{head}extra: {{{}}}\n", flow.join(", "));
    let m = within("a flow mapping of 100,000 keys", || manifest::parse(text.as_bytes()));
    assert!(m.is_ok());
    let text = format!("{head}extra:\n{block}  k{:06}: w\n", n / 2);
    let e = within("a block mapping with a key twice", || manifest::parse(text.as_bytes())).unwrap_err();
    assert!(e[0].message.contains(&format!("the key 'k{:06}' appears twice", n / 2)), "{e:?}");
}
