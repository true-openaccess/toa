//! Launch only on an explicit user action. Never use a command interpreter.
use serde_json::{json, Value};
use std::{
    env,
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    process::Command,
};

struct Application {
    path: PathBuf,
    args: Vec<String>,
}

fn executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(windows)]
    {
        path.is_file() && path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    }
}

fn find(program: OsString) -> Option<PathBuf> {
    let program = PathBuf::from(program);
    #[cfg(windows)]
    let program = if program.extension().is_none() { program.with_extension("exe") } else { program };
    if program.components().count() > 1 {
        return executable(&program).then_some(program);
    }
    env::split_paths(&env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(&program))
        .find(|path| executable(path))
}

fn app(path: PathBuf) -> Application {
    Application { path, args: vec![] }
}

pub(super) fn handoff(rnl: bool, file: &Path) -> Value {
    let (variable, ext, program) =
        if rnl { ("TOA_RNL_VIEWER", ".rnl", "rnl-viewer") } else { ("TOA_LAYLARK_VIEWER", ".lyk", "laylark-viewer") };
    let mut choices = vec![];
    if let Some(path) = env::var_os(variable).and_then(find) {
        choices.push(app(path))
    }
    if let Some(default) = associated(ext) {
        choices.push(default)
    }
    if let Some(path) = find(program.into()) {
        choices.push(app(path))
    }
    #[cfg(windows)]
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        let title = if rnl { "RNL Viewer" } else { "Laylark Viewer" };
        for root in ["Programs", ""] {
            for folder in [title, program] {
                let dir = Path::new(&local).join(root).join(folder);
                for name in [program, title] {
                    for sub in ["", "bin"] {
                        let path = dir.join(sub).join(format!("{name}.exe"));
                        if executable(&path) {
                            choices.push(app(path))
                        }
                    }
                }
            }
        }
    }
    let mut error = None;
    for choice in choices {
        let mut command = Command::new(&choice.path);
        #[cfg(target_os = "macos")]
        if choice.path.extension().is_some_and(|e| e == "app") {
            command = Command::new("/usr/bin/open");
            command.arg("-a").arg(&choice.path);
        }
        match command.args(choice.args).arg(file).spawn() {
            Ok(_) => return json!({"path":file,"launched":true,"program":choice.path,"extension":ext}),
            Err(e) => error = Some(format!("{}: {e}", choice.path.display())),
        }
    }
    json!({"path":file,"launched":false,"program":null,"extension":ext,"error":error})
}

#[cfg(windows)]
fn associated(ext: &str) -> Option<Application> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Shell::{AssocQueryStringW, ASSOCF_NONE, ASSOCSTR_EXECUTABLE};
    let suffix: Vec<u16> = ext.encode_utf16().chain([0]).collect();
    let verb = windows_sys::core::w!("open");
    let mut len = 0;
    // SAFETY: both input strings are terminated. The first call queries the
    // required length, the second uses a buffer of exactly that many WCHARs.
    unsafe {
        AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_EXECUTABLE, suffix.as_ptr(), verb, std::ptr::null_mut(), &raw mut len);
        if len == 0 {
            return None;
        }
        let mut buf = vec![0; len as usize];
        if AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_EXECUTABLE, suffix.as_ptr(), verb, buf.as_mut_ptr(), &raw mut len)
            != 0
        {
            return None;
        }
        let end = buf.iter().position(|&x| x == 0)?;
        find(OsString::from_wide(&buf[..end])).map(app)
    }
}

#[cfg(windows)]
pub(super) fn open(path: &Path) -> io::Result<()> {
    use std::{os::windows::ffi::OsStrExt, ptr::null};
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: the file argument is a live, NUL-terminated absolute path.
    // It is never part of a command line. The remaining pointers are optional.
    let code = unsafe {
        ShellExecuteW(std::ptr::null_mut(), windows_sys::core::w!("open"), wide.as_ptr(), null(), null(), SW_SHOWNORMAL)
    } as isize;
    if code > 32 {
        Ok(())
    } else {
        Err(io::Error::other(format!("ShellExecuteW: {code}")))
    }
}

#[cfg(not(windows))]
pub(super) fn open(path: &Path) -> io::Result<()> {
    let opener = if cfg!(target_os = "macos") { "/usr/bin/open" } else { "xdg-open" };
    let status = Command::new(opener).arg(path).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("{opener}: {status}")))
    }
}

#[cfg(target_os = "macos")]
fn associated(ext: &str) -> Option<Application> {
    let probe = tempfile::Builder::new().suffix(ext).tempfile().ok()?;
    let js = r#"
        function run(argv) {
            ObjC.import('AppKit');
            const url = $.NSURL.fileURLWithPath(argv[0]);
            const app = $.NSWorkspace.sharedWorkspace.URLForApplicationToOpenURL(url);
            return ObjC.unwrap(app.path);
        }"#;
    let out =
        Command::new("/usr/bin/osascript").args(["-l", "JavaScript", "-e", js]).arg(probe.path()).output().ok()?;
    let path = PathBuf::from(String::from_utf8(out.stdout).ok()?.trim());
    (out.status.success() && path.is_absolute() && path.is_dir()).then(|| app(path))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn associated(ext: &str) -> Option<Application> {
    let home = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
    let dirs = env::var_os("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let roots: Vec<_> = home.into_iter().chain(env::split_paths(&dirs)).collect();
    // Empty probe files are classified as application/x-zerosize on some
    // desktops. Read the registered extension mapping directly instead.
    let pattern = format!("*{ext}");
    let mime = roots.iter().find_map(|root| {
        let table = std::fs::read_to_string(root.join("mime/globs2")).ok()?;
        table.lines().find_map(|line| {
            let mut fields = line.split(':');
            fields.next()?;
            let mime = fields.next()?;
            (fields.next()? == pattern).then(|| mime.to_owned())
        })
    })?;
    let default = Command::new("xdg-mime").args(["query", "default", &mime]).output().ok()?;
    let name = String::from_utf8(default.stdout).ok()?;
    let name = name.trim();
    if !default.status.success() || name.contains('/') || !name.ends_with(".desktop") {
        return None;
    }
    let text = roots.iter().find_map(|dir| std::fs::read_to_string(dir.join("applications").join(name)).ok())?;
    let mut lines = text.lines().skip_while(|s| *s != "[Desktop Entry]").skip(1).take_while(|s| !s.starts_with('['));
    let exec = lines.find_map(|s| s.strip_prefix("Exec="))?;
    let mut words = shlex::split(exec)?.into_iter();
    let path = find(words.next()?.into())?;
    let args = words.filter(|s| !s.starts_with('%')).collect();
    Some(Application { path, args })
}

#[cfg(all(windows, test))]
#[test]
#[ignore = "inspect the current user's Windows file associations without launching anything"]
fn windows_associations() {
    for ext in [".rnl", ".lyk"] {
        println!("{ext} => {:?}", associated(ext).map(|app| app.path))
    }
}
