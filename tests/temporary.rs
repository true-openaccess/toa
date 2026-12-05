//! The temporary entries of `toa_repo::tmp` across processes (code review E6, A7), in a test
//! binary of their own: the processes it starts would slow the timed tests beside them.

#[path = "scratch.rs"]
mod scratch;

/// Many processes making temporary directories in one directory at once (code review E6, A7;
/// Gemini saw `a_forced_seal_stays_valid` fail once when a cleaner removed a live one): none of
/// them finds one of its own removed while in use.
#[test]
fn temporary_directories_of_many_processes_at_once() {
    let dir = scratch::Scratch::new("toa-tests", "tmp-stress");
    let runs: Vec<std::process::Child> = (0..8)
        .map(|_| {
            std::process::Command::new(env!("CARGO_BIN_EXE_toa-tmp-stress"))
                .arg(&*dir)
                .arg("40")
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for r in runs {
        let o = r.wait_with_output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
    let left: Vec<String> =
        std::fs::read_dir(&*dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    assert!(left.is_empty(), "nothing left once all are done: {left:?}");
}
