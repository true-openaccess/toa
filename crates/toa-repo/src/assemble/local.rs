//! The local file map (7.6): the file lines of the workspace lists, and the files of this machine
//! matched to the file items of an object.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Read;
use std::path::{Path, PathBuf};

use toa_core::object::FileItem;

use super::shown;

/// One file line of the workspace list or of a list it includes from this machine (7.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalEntry {
    pub file: String,
    /// The file of this machine; `None` while the line's path is empty, to be filled in.
    pub path: Option<PathBuf>,
    /// Only for these objects (object or draft names), when written.
    pub object: Option<Vec<String>>,
    pub sha256: Option<String>,
    /// The list that holds the line.
    pub list: PathBuf,
}

/// The file lines of this machine, in the order the includes of the workspace list expand
/// (7.6): what matches file dependencies to files here. Never in a library.
#[derive(Debug, Clone, Default)]
pub struct LocalFiles {
    /// The workspace list.
    pub file: PathBuf,
    pub entries: Vec<LocalEntry>,
}

impl LocalFiles {
    /// The file lines of a workspace list and the lists it includes from this machine.
    pub fn of_workspace(w: &crate::fetch::Workspace) -> LocalFiles {
        let entries = w
            .files
            .iter()
            .map(|f| LocalEntry {
                file: f.line.file.clone(),
                path: f.path(),
                object: f.line.object.clone(),
                sha256: f.line.sha256.clone(),
                list: f.list.clone(),
            })
            .collect();
        LocalFiles { file: w.file.clone(), entries }
    }
}

/// The SHA-256 of files of this machine, read as a stream, kept by path, size and time of last
/// change so that a file not changed is not read again (7.6).
#[derive(Debug, Default)]
pub struct Hashes {
    known: BTreeMap<String, (u64, u128, String)>,
}

impl Hashes {
    /// Hashes kept for this run only: the tool keeps nothing of its own on the machine
    /// (docs/toa-commands.md 1.2).
    pub fn new() -> Hashes {
        Hashes::default()
    }

    /// The SHA-256 of a file, as 64 hexadecimal digits.
    pub fn sha256(&mut self, p: &Path) -> std::io::Result<String> {
        let meta = std::fs::metadata(p)?;
        let time = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let key = std::path::absolute(p).map(|a| shown(&a)).unwrap_or_else(|_| shown(p));
        if let Some((s, t, h)) = self.known.get(&key) {
            if *s == meta.len() && *t == time && time != 0 {
                return Ok(h.clone());
            }
        }
        let mut f = std::fs::File::open(p)?;
        let mut h = toa_core::hash::Hasher::new(toa_core::hash::Algorithm::Sha256);
        let mut buf = vec![0u8; crate::fs::READ_BUFFER];
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
        }
        let hex = toa_core::hash::hex(&h.finish().map_err(|e| std::io::Error::other(format!("{e:?}")))?);
        self.known.insert(key, (meta.len(), time, hex.clone()));
        Ok(hex)
    }
}

/// The strings of `needles` a file does not hold, read as a stream.
pub(crate) fn missing_strings(p: &Path, needles: &[String]) -> std::io::Result<Vec<String>> {
    let longest = needles.iter().map(String::len).max().unwrap_or(0);
    let mut left: Vec<&String> = needles.iter().filter(|n| !n.is_empty()).collect();
    let mut f = std::fs::File::open(p)?;
    let mut buf = vec![0u8; crate::fs::READ_BUFFER];
    let mut window: Vec<u8> = Vec::new();
    while !left.is_empty() {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        window.extend_from_slice(&buf[..n]);
        left.retain(|x| !window.windows(x.len()).any(|w| w == x.as_bytes()));
        if window.len() > longest {
            window.drain(..window.len() - longest.saturating_sub(1));
        }
    }
    Ok(left.into_iter().cloned().collect())
}

/// Why a file dependency is not matched to a file of this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unmatched {
    /// No file line of any tier: one is to be written.
    NoLine(String),
    /// The file line chosen has an empty path: it is to be filled in.
    Empty(String),
    /// Lines that cannot be told apart, a file not there, or one whose `match` or `sha256` fails.
    Wrong(String),
}

impl std::fmt::Display for Unmatched {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unmatched::NoLine(m) | Unmatched::Empty(m) | Unmatched::Wrong(m) => f.write_str(m),
        }
    }
}

/// A file dependency matched to a file of this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Matched {
    pub file: String,
    pub path: PathBuf,
    /// 1, 2 or 3 (7.6).
    pub tier: u8,
}

/// Match the file dependency `item` of the object `owner` (by the name it is named by) to a file
/// of this machine, in three tiers (7.6), and check it by the item's `match` and `sha256` and the
/// line's `sha256`. `Err` says why not. A line whose path is empty is not matched (7.6).
pub(crate) fn match_file(
    map: &LocalFiles,
    owner: &str,
    item: &FileItem,
    hashes: &mut Hashes,
) -> Result<Matched, Unmatched> {
    let same_file: Vec<&LocalEntry> = map.entries.iter().filter(|e| e.file == item.file).collect();
    let tier1: Vec<&LocalEntry> =
        same_file.iter().copied().filter(|e| e.object.as_ref().is_some_and(|o| o.iter().any(|x| x == owner))).collect();
    let free = |e: &&LocalEntry| e.object.is_none();
    let tier2: Vec<&LocalEntry> = match &item.sha256 {
        Some(s) => same_file.iter().copied().filter(free).filter(|e| e.sha256.as_deref() == Some(s.as_str())).collect(),
        None => Vec::new(),
    };
    let tier3: Vec<&LocalEntry> = same_file.iter().copied().filter(free).filter(|e| e.sha256.is_none()).collect();
    let (tier, chosen) = if !tier1.is_empty() {
        if tier1.len() > 1 {
            return Err(Unmatched::Wrong(format!(
                "{} file lines for {} name {owner}: which one is meant cannot be told",
                tier1.len(),
                item.file
            )));
        }
        (1, tier1[0])
    } else if !tier2.is_empty() {
        (2, tier2[0])
    } else if !tier3.is_empty() {
        if tier3.len() > 1 {
            return Err(Unmatched::Wrong(format!(
                "{} file lines for {} without object and sha256: which one is meant cannot be told",
                tier3.len(),
                item.file
            )));
        }
        (3, tier3[0])
    } else {
        let skipped: Vec<String> = same_file
            .iter()
            .filter(|e| e.object.is_none() && e.sha256.is_some())
            .map(|e| e.path.as_deref().map(shown).unwrap_or_else(|| "(no path yet)".into()))
            .collect();
        let mut m = format!(
            "{} has no file line in {} or the lists it includes: add {owner} to the object of a line, or add a line for it",
            item.file,
            shown(&map.file)
        );
        if !skipped.is_empty() {
            let _ =
                write!(m, "; lines left out because their sha256 is not the one {owner} gives: {}", skipped.join(", "));
        }
        return Err(Unmatched::NoLine(m));
    };
    let Some(p) = &chosen.path else {
        return Err(Unmatched::Empty(format!(
            "the file line of {} in {} has no path yet: fill in where the file is on this machine",
            item.file,
            shown(&chosen.list)
        )));
    };
    let wrong = |m: String| Unmatched::Wrong(m);
    if !p.is_file() {
        return Err(wrong(format!("{} is matched to {}, which is not a file here", item.file, shown(p))));
    }
    if item.sha256.is_some() || chosen.sha256.is_some() {
        let got = hashes.sha256(p).map_err(|e| wrong(format!("{}: {e}", shown(p))))?;
        for want in item.sha256.iter().chain(chosen.sha256.iter()) {
            if &got != want {
                return Err(wrong(format!("{} ({}) has the SHA-256 {got}, not {want}", item.file, shown(p))));
            }
        }
    }
    if !item.matches.is_empty() {
        let missing = missing_strings(p, &item.matches).map_err(|e| wrong(format!("{}: {e}", shown(p))))?;
        if !missing.is_empty() {
            return Err(wrong(format!(
                "{} ({}) does not hold {}",
                item.file,
                shown(p),
                missing.iter().map(|m| format!("'{m}'")).collect::<Vec<_>>().join(", ")
            )));
        }
    }
    Ok(Matched { file: item.file.clone(), path: p.clone(), tier })
}
