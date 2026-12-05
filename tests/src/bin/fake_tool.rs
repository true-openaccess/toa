//! A type tool that does not keep its protocol (docs/toa-commands.md 4.4, 5.2), for the tests:
//! copied under the name of a real one (`toa-ckt`), it answers `-V --json` as a tool does, and
//! does what the file `mode` beside it says when it is asked to `check`:
//!
//! - `nolast`: writes nothing and exits 0;
//! - `exit2`: a usage error;
//! - `crash`: panics;
//! - `hang`: sleeps for a minute, so that a timeout ends it;
//! - `badlast`: a last line without its counts;
//! - `edit`: appends a line to the file the file `edit` beside it names, as a user saving in an
//!   editor while the check runs, then answers as a tool that found nothing.
//! - `rnl-0.6.4` / `rnl-no-dump-request`: when copied as `rnl`, simulates an older `rnl` (< 0.6.5)
//!   and records a `called` marker if `preview` (or `dump` for `rnl-0.6.4`) is unexpectedly run.
//!
//! Asked for its `schema`, it reads `schema.json` beside the executable, defaulting to null;
//! asked for its `template`, it gives one file. With the mode `half`, both write their answer and
//! then exit 3 without the last line, as a tool that fails on the way (code review E7).

use std::io::Write;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let exe = std::env::current_exe().unwrap_or_default();
    let name = exe.file_stem().and_then(|s| s.to_str()).unwrap_or("toa-fake").to_string();
    let mut out = std::io::stdout();
    let mode = exe.parent().and_then(|d| std::fs::read_to_string(d.join("mode")).ok()).unwrap_or_default();
    if matches!(mode.trim(), "rnl-0.6.4" | "rnl-no-dump-request") {
        let dir = exe.parent().unwrap();
        let first = args.first().map(String::as_str).unwrap_or("");
        if mode.trim() == "rnl-0.6.4" {
            if first == "--version" {
                let _ = writeln!(out, "rnl 0.6.4 (5f68174)");
                return;
            }
            let _ = std::fs::write(dir.join("called"), format!("{args:?}\n"));
            std::process::exit(99);
        }
        // rnl-no-dump-request: --version gives no version; dump --request returns RNL8011.
        if first == "--version" {
            std::process::exit(1);
        }
        if first == "dump" && args.iter().any(|a| a == "--request") {
            let _ = writeln!(
                std::io::stderr(),
                "error: RNL8011 cli-option-wrong-command: --request is not an option of dump; accepted by preview"
            );
            std::process::exit(2);
        }
        let _ = std::fs::write(dir.join("called"), format!("{args:?}\n"));
        std::process::exit(99);
    }
    if args.first().map(String::as_str) == Some("-V") {
        match mode.trim() {
            "noversion" => return,
            "oldversion" => {
                let _ = out.write_all(b"{\"kind\":\"version\",\"toa\":\"0.1\"}\n");
                return;
            }
            "hangversion" => std::thread::sleep(std::time::Duration::from_secs(60)),
            _ => {}
        }
        let _ = writeln!(out, "{{\"kind\": \"version\", \"name\": \"{name}\", \"version\": \"0\", \"toa\": \"0.2\"}}");
        let _ = writeln!(out, "{{\"kind\": \"result\", \"status\": \"done\", \"ok\": true, \"errors\": 0, \"warnings\": 0, \"unchecked\": []}}");
        return;
    }
    let done =
        "{\"kind\": \"result\", \"status\": \"done\", \"ok\": true, \"errors\": 0, \"warnings\": 0, \"unchecked\": []}";
    if args.first().map(String::as_str) == Some("schema") {
        let prefix = name.strip_prefix("toa-").unwrap_or(&name);
        let schema = exe
            .parent()
            .and_then(|d| std::fs::read_to_string(d.join("schema.json")).ok())
            .unwrap_or_else(|| "null".into());
        let schema = schema.trim();
        let _ = writeln!(out, "{{\"kind\": \"schema\", \"prefix\": \"{prefix}\", \"schema\": {schema}}}");
        if mode.trim() == "half" {
            std::process::exit(3);
        }
        let _ = writeln!(out, "{done}");
        return;
    }
    if args.first().map(String::as_str) == Some("template") {
        let prefix = name.strip_prefix("toa-").unwrap_or(&name);
        let _ = writeln!(
            out,
            "{{\"kind\": \"file\", \"path\": \"toa.yaml\", \"content\": \"toa: 1\\ntype: {prefix}\\ntitle: TOA-FILL-IN\\n\"}}"
        );
        if mode.trim() == "half" {
            std::process::exit(3);
        }
        let _ = writeln!(out, "{done}");
        return;
    }
    if args.first().map(String::as_str) != Some("check") {
        let _ = writeln!(out, "{done}");
        return;
    }
    match mode.trim() {
        "nolast" => {}
        "exit2" => {
            let _ = writeln!(out, "{{\"kind\": \"result\", \"status\": \"usage\", \"ok\": false, \"errors\": 0, \"warnings\": 0, \"unchecked\": []}}");
            std::process::exit(2);
        }
        "crash" => panic!("a type tool that crashes"),
        "hang" => std::thread::sleep(std::time::Duration::from_secs(60)),
        "edit" => {
            if let Some(f) = exe.parent().and_then(|d| std::fs::read_to_string(d.join("edit")).ok()) {
                let f = f.trim();
                let mut b = std::fs::read(f).unwrap_or_default();
                b.extend_from_slice(b"# saved while sealing\n");
                let _ = std::fs::write(f, b);
            }
            let _ = writeln!(out, "{done}");
        }
        "badlast" => {
            let _ = writeln!(out, "{{\"kind\": \"result\", \"status\": \"done\"}}");
        }
        _ => {
            let _ = writeln!(out, "{done}");
        }
    }
}
