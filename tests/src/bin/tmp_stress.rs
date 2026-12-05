//! `toa-tmp-stress DIR N`: makes, writes and removes N temporary directories in DIR one after
//! another, as the tools do, and exits 1 when one of them is removed while it is in use: many of
//! these at once test the locks of `toa_repo::tmp` across processes (code review E6, A7). A
//! program of its own, so that the fake type tool, copied and started by many tests, stays small.

fn tmp_stress(dir: &std::path::Path, n: usize) -> i32 {
    for i in 0..n {
        let t = match toa_repo::tmp::TempDir::new_in(dir) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("cannot make a temporary directory: {e}");
                return 1;
            }
        };
        let f = t.path().join("in-use");
        let text = format!("{} {i}", std::process::id());
        if let Err(e) = std::fs::write(&f, &text) {
            eprintln!("{}: {e}", f.display());
            return 1;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
        if std::fs::read_to_string(&f).ok().as_deref() != Some(text.as_str()) {
            eprintln!("{} was removed while in use", t.path().display());
            return 1;
        }
    }
    toa_repo::tmp::release_all();
    0
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 2 {
        eprintln!("usage: toa-tmp-stress DIR N");
        std::process::exit(2);
    }
    std::process::exit(tmp_stress(std::path::Path::new(&args[0]), args[1].parse().unwrap_or(1)));
}
