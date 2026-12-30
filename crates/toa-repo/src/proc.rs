//! Ending processes through the system's own interfaces, for a timeout (7.3): no program such as
//! `taskkill`, `kill`, `pkill` or PowerShell is started for it, which may be missing, slow, or
//! blocked by a policy. Windows: a ToolHelp snapshot of the processes and `TerminateProcess`;
//! Unix: `kill(2)`, and the children read from `/proc` on Linux or `proc_listchildpids` on macOS.

/// Observe the descendants of one call, including children that change process group.
pub(crate) struct ProcessTree {
    root: u32,
    started: Option<u64>,
    known: std::collections::BTreeMap<u32, u64>,
    #[cfg(target_os = "linux")]
    output_pipes: Vec<std::os::fd::OwnedFd>,
}

impl ProcessTree {
    pub(crate) fn new(root: u32) -> Self {
        Self {
            root,
            started: started(root),
            known: Default::default(),
            #[cfg(target_os = "linux")]
            output_pipes: Vec::new(),
        }
    }

    pub(crate) fn for_child(child: &std::process::Child) -> Self {
        let tree = Self::new(child.id());
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::AsFd;
            // Keep the anonymous pipes alive so their kernel identities cannot be reused.
            let output_pipes = child
                .stdout
                .as_ref()
                .map(AsFd::as_fd)
                .into_iter()
                .chain(child.stderr.as_ref().map(AsFd::as_fd))
                .filter_map(|fd| fd.try_clone_to_owned().ok())
                .collect();
            Self { output_pipes, ..tree }
        }
        #[cfg(not(target_os = "linux"))]
        {
            tree
        }
    }

    pub(crate) fn observe(&mut self) {
        self.known.retain(|pid, time| started(*pid) == Some(*time));
        let roots: Vec<_> = (self.started.is_some() && self.started == started(self.root))
            .then_some(self.root)
            .into_iter()
            .chain(self.known.keys().copied())
            .collect();
        for root in roots {
            for child in descendants(root) {
                if let Some(time) = started(child) {
                    self.known.insert(child, time);
                }
            }
        }
    }

    pub(crate) fn end(&mut self) {
        if self.root <= 1 {
            return;
        }
        self.observe();
        // A detached process can be reparented before the first ancestry observation. On Linux
        // it still belongs to this call if it holds a writer for one of our private output pipes.
        #[cfg(target_os = "linux")]
        self.known.extend(pipe_writers(&self.output_pipes));
        if self.started.is_some() && self.started == started(self.root) {
            #[cfg(unix)]
            if let Ok(root) = libc::pid_t::try_from(self.root) {
                // Commands started by TOA lead their own group. A nested tool may lead another.
                unsafe { libc::kill(-root, libc::SIGKILL) };
            }
            terminate(self.root);
        }
        for (&pid, &time) in &self.known {
            if started(pid) == Some(time) {
                terminate(pid);
            }
        }
    }
}

pub(crate) fn kill_tree(pid: u32) {
    ProcessTree::new(pid).end();
}

// A WASI preview has no child processes.
#[cfg(target_os = "wasi")]
fn terminate(_: u32) {}

#[cfg(unix)]
fn terminate(pid: u32) {
    if pid > 1 {
        if let Ok(pid) = libc::pid_t::try_from(pid) {
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
    }
}

#[cfg(target_os = "linux")]
fn started(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()
}

#[cfg(target_os = "macos")]
fn started(pid: u32) -> Option<u64> {
    let pid = libc::pid_t::try_from(pid).ok()?;
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let len = libc::c_int::try_from(std::mem::size_of::<libc::proc_bsdinfo>()).ok()?;
    // SAFETY: on success exactly len bytes of the structure were initialized.
    let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, info.as_mut_ptr().cast(), len) };
    if read != len {
        return None;
    }
    let info = unsafe { info.assume_init() };
    Some(info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec)
}

#[cfg(target_os = "wasi")]
fn started(_: u32) -> Option<u64> {
    None
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
fn started(pid: u32) -> Option<u64> {
    let pid = libc::pid_t::try_from(pid).ok()?;
    (unsafe { libc::kill(pid, 0) } == 0).then_some(0)
}

/// The processes started by `pid`, by those, and so on; not `pid` itself.
fn descendants(pid: u32) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    let mut todo = vec![pid];
    while let Some(p) = todo.pop() {
        for c in children(p) {
            if c != pid && !out.contains(&c) {
                out.push(c);
                todo.push(c);
            }
        }
    }
    out
}

/// The processes whose parent is `pid`. On Windows a process keeps the number of its parent
/// after the parent ends, and numbers are used again: a process counts as a child only when it
/// was started after `pid`.
#[cfg(windows)]
fn children(pid: u32) -> Vec<u32> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    let mut found = Vec::new();
    // SAFETY: the snapshot handle is checked and closed; the entry is sized as the call needs
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return found;
        }
        let mut e = PROCESSENTRY32W {
            dwSize: u32::try_from(std::mem::size_of::<PROCESSENTRY32W>()).expect("a small struct"),
            ..Default::default()
        };
        if Process32FirstW(snap, &raw mut e) != 0 {
            loop {
                if e.th32ParentProcessID == pid && e.th32ProcessID != pid {
                    found.push(e.th32ProcessID);
                }
                if Process32NextW(snap, &raw mut e) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    let Some(born) = started(pid) else { return Vec::new() };
    found.into_iter().filter(|c| started(*c).is_some_and(|t| t >= born)).collect()
}

/// When a process started, in the units of Windows; `None` when it cannot be asked.
#[cfg(windows)]
fn started(pid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: the handle is checked and closed; the times are written by the call
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let z = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut created, mut exited, mut kernel, mut user) = (z, z, z, z);
        let ok = GetProcessTimes(h, &raw mut created, &raw mut exited, &raw mut kernel, &raw mut user) != 0;
        CloseHandle(h);
        ok.then(|| (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
    }
}

#[cfg(windows)]
fn terminate(pid: u32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    // SAFETY: the handle is checked and closed
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if !h.is_null() {
            TerminateProcess(h, 1);
            CloseHandle(h);
        }
    }
}

#[cfg(target_os = "linux")]
fn linux_process_ids() -> impl Iterator<Item = u32> {
    std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.parse().ok()))
}

#[cfg(target_os = "linux")]
fn fdinfo(path: &std::path::Path) -> Option<((u64, u64), u32)> {
    let info = std::fs::read_to_string(path).ok()?;
    let field = |name| info.lines().find_map(|line| line.strip_prefix(name)).map(str::trim);
    let id = (field("mnt_id:")?.parse().ok()?, field("ino:")?.parse().ok()?);
    let flags = u32::from_str_radix(field("flags:")?, 8).ok()?;
    Some((id, flags))
}

#[cfg(target_os = "linux")]
fn pipe_writers(readers: &[std::os::fd::OwnedFd]) -> Vec<(u32, u64)> {
    use std::os::fd::AsRawFd;
    use std::path::Path;

    let pipes: Vec<_> = readers
        .iter()
        .filter_map(|fd| {
            let fd = fd.as_raw_fd();
            let link = std::fs::read_link(format!("/proc/self/fd/{fd}")).ok()?;
            if !link.as_os_str().to_str()?.starts_with("pipe:[") {
                return None;
            }
            let (id, _) = fdinfo(Path::new(&format!("/proc/self/fdinfo/{fd}")))?;
            Some((link, id))
        })
        .collect();
    if pipes.is_empty() {
        return Vec::new();
    }
    linux_process_ids()
        .filter(|&pid| pid > 1 && pid != std::process::id())
        .filter_map(|pid| {
            let born = started(pid)?;
            let fds = std::fs::read_dir(format!("/proc/{pid}/fd")).ok()?;
            fds.flatten()
                .any(|fd| {
                    let Ok(link) = std::fs::read_link(fd.path()) else { return false };
                    let Some((_, pipe)) = pipes.iter().find(|(name, _)| *name == link) else { return false };
                    let path = format!("/proc/{pid}/fdinfo/{}", fd.file_name().to_string_lossy());
                    // Read the identity and access mode together: the descriptor can be replaced
                    // between read_link and fdinfo, and a reader must never be taken for a writer.
                    fdinfo(Path::new(&path)).is_some_and(|(id, flags)| {
                        id == *pipe && flags & libc::O_ACCMODE as u32 != libc::O_RDONLY as u32
                    })
                })
                .then_some((pid, born))
        })
        .collect()
}

/// Linux: each `/proc/<pid>/stat` gives the parent, the fourth field, after the name in brackets.
#[cfg(target_os = "linux")]
fn children(pid: u32) -> Vec<u32> {
    linux_process_ids()
        .filter(|p| {
            std::fs::read_to_string(format!("/proc/{p}/stat")).ok().is_some_and(|s| {
                s.rsplit_once(')')
                    .and_then(|(_, rest)| rest.split_whitespace().nth(1).and_then(|x| x.parse::<u32>().ok()))
                    == Some(pid)
            })
        })
        .collect()
}

#[cfg(target_os = "macos")]
fn children(pid: u32) -> Vec<u32> {
    let Ok(id) = libc::pid_t::try_from(pid) else { return Vec::new() };
    // SAFETY: with no buffer the call only says how many children there are
    let count = unsafe { libc::proc_listchildpids(id, std::ptr::null_mut(), 0) };
    let Ok(mut room) = usize::try_from(count) else { return Vec::new() };
    if room == 0 {
        return Vec::new();
    }
    // Children started between the calls would not fit: a buffer the list fills is made twice as
    // large and asked again, until the list leaves room to spare (code review gemini-5).
    loop {
        room = room.saturating_add(16);
        let mut buf = vec![0 as libc::pid_t; room];
        let Ok(bytes) = libc::c_int::try_from(std::mem::size_of_val(buf.as_slice())) else { return Vec::new() };
        // SAFETY: the buffer holds `bytes` bytes, which is what the call may write
        let found = unsafe { libc::proc_listchildpids(id, buf.as_mut_ptr().cast(), bytes) };
        let Ok(found) = usize::try_from(found) else { return Vec::new() };
        if found < room || room >= 1 << 20 {
            buf.truncate(found);
            return buf.into_iter().filter(|p| *p > 1).filter_map(|p| u32::try_from(p).ok()).collect();
        }
        room *= 2;
    }
}

/// Other systems: no interface this tool reads; only what leads a process group is ended, by
/// `kill_tree`.
#[cfg(any(target_os = "wasi", all(unix, not(any(target_os = "linux", target_os = "macos")))))]
fn children(_pid: u32) -> Vec<u32> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A process that starts one of its own, both ended with it, and no external program needed
    /// to do it (the lead, on review 8, 3.07 item 7).
    #[test]
    fn a_tree_ended() {
        #[cfg(windows)]
        let (exe, args): (&str, Vec<&str>) =
            ("cmd", vec!["/c", "ping -n 60 127.0.0.1 >NUL & ping -n 60 127.0.0.1 >NUL"]);
        #[cfg(unix)]
        let (exe, args): (&str, Vec<&str>) = ("sh", vec!["-c", "sleep 60 & sleep 60; wait"]);
        let mut c = std::process::Command::new(exe).args(&args).spawn().unwrap();
        let pid = c.id();
        // wait for the grandchild to show
        let mut kids = Vec::new();
        for _ in 0..100 {
            kids = descendants(pid);
            if !kids.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(!kids.is_empty(), "the child started nothing that can be seen");
        let start = std::time::Instant::now();
        kill_tree(pid);
        let status = c.wait().unwrap();
        assert!(!status.success());
        assert!(start.elapsed() < std::time::Duration::from_secs(20));
        // the grandchildren are gone too
        for _ in 0..100 {
            if kids.iter().all(|k| !alive(*k)) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(kids.iter().all(|k| !alive(*k)), "{kids:?} still run");
    }

    fn alive(pid: u32) -> bool {
        #[cfg(windows)]
        {
            started(pid).is_some() && {
                use windows_sys::Win32::Foundation::CloseHandle;
                use windows_sys::Win32::System::Threading::{
                    GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
                };
                // STILL_ACTIVE
                unsafe {
                    let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                    if h.is_null() {
                        return false;
                    }
                    let mut code = 0u32;
                    let ok = GetExitCodeProcess(h, &raw mut code) != 0;
                    CloseHandle(h);
                    ok && code == 259
                }
            }
        }
        #[cfg(unix)]
        {
            // a zombie is ended: its state is Z
            #[cfg(target_os = "linux")]
            if let Ok(s) = std::fs::read_to_string(format!("/proc/{pid}/stat")) {
                return !s.rsplit_once(')').is_some_and(|(_, r)| r.trim_start().starts_with('Z'));
            }
            libc::pid_t::try_from(pid).is_ok_and(|p| unsafe { libc::kill(p, 0) } == 0)
        }
    }
}
