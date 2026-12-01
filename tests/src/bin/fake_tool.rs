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
//!
//! Asked for its `schema`, it reads `schema.json` beside the executable, defaulting to null.

use std::io::Write;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let exe = std::env::current_exe().unwrap_or_default();
    let name = exe.file_stem().and_then(|s| s.to_str()).unwrap_or("toa-fake").to_string();
    let mut out = std::io::stdout();
    let mode = exe.parent().and_then(|d| std::fs::read_to_string(d.join("mode")).ok()).unwrap_or_default();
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
