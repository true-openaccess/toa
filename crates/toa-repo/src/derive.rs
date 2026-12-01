//! `toa draft`: copy a draft out of an object (7.1); the object stays as it is. An object, once
//! sealed, never changes and never becomes a draft again: to go on with it, copy a draft out.
//!
//! The object is verified from its files first (7.4). The draft gets the files of the object
//! directory but `history.json`, which sealing writes again from `base`; nothing beside the
//! object (notes, timestamp proofs, source list, removal record) is copied, as it is not in the
//! object directory. By default `base` becomes the object: the draft is its next generation (3.4,
//! 3.6). Only the characters of the value of a `base` written are replaced, or, without one, the
//! line `base: <object>` is added right after the line of `toa`, so that a draft not changed seals
//! back to the object (7.1). Every other byte stays. With `replace`, `base` stays the object's
//! own: the draft is to replace the object, not to follow it.
//!
//! With `names`, the places that name objects (but `base`) name the drafts given instead: a whole
//! tree copied to drafts in one directory, the drafts naming each other (7.1, informative). The
//! places of the type file are those its field definition marks (chapter 9).
//!
//! The draft is `<prefix>_draft-<tag>`: the tag given, else the short form of the title and the
//! first 8 hex digits of the hash (docs/toa-commands.md 3.2). Something of that name in the
//! directory stops it. It is written under a temporary name and renamed into place: it completes,
//! or leaves nothing.

use std::path::{Path, PathBuf};

use toa_core::problem::{has_errors, Problem};
use toa_core::{draft, manifest, name, source, tree};

/// How to derive.
#[derive(Debug, Clone, Default)]
pub struct Options {
    pub tag: Option<String>,
    /// The directory the draft is written into.
    pub into: PathBuf,
    pub dry_run: bool,
    /// `base` stays the object's own: the draft is to replace the object. Without it, `base`
    /// becomes the object: the draft is its next generation.
    pub replace: bool,
    /// Object name to draft name, put in at the places that name objects but `base` (only the
    /// characters of each value, as sealing does the other way round).
    pub names: std::collections::BTreeMap<String, String>,
}

/// What was (or would be) written.
#[derive(Debug, Clone)]
pub struct Derived {
    pub object: String,
    pub draft: String,
    pub path: PathBuf,
    /// The draft's `base`.
    pub base: Option<String>,
    pub files: usize,
}

/// Why nothing was written.
#[derive(Debug)]
pub enum DeriveError {
    /// A tag that is not one (2.4): a usage error.
    BadTag(String),
    /// The object does not verify, or the draft cannot be made: problems found.
    Problems(Vec<Problem>),
    /// Files could not be read or written.
    Io(String),
}

impl std::fmt::Display for DeriveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DeriveError::BadTag(t) => write!(f, "'{t}' is not a draft tag (2.4)"),
            DeriveError::Problems(ps) => {
                write!(f, "{}", ps.iter().map(|p| p.message.clone()).collect::<Vec<_>>().join("; "))
            }
            DeriveError::Io(m) => write!(f, "{m}"),
        }
    }
}

/// The short form of a title (docs/toa-commands.md 3.2): Latin letters in lower case and digits
/// are kept; every other run of characters becomes one hyphen; hyphens at both ends go. Longer
/// than 32 characters, it is cut at the last hyphen within 32, or at 32 when there is none.
/// Without a letter or digit, `from`.
pub fn short_title(title: &str) -> String {
    let mut s = String::new();
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        } else if !s.ends_with('-') {
            s.push('-');
        }
    }
    let s = s.trim_matches('-');
    if s.is_empty() {
        return "from".into();
    }
    if s.len() <= 32 {
        return s.to_string();
    }
    // a hyphen right after the first 32 characters ends a word there
    if s.as_bytes()[32] == b'-' {
        return s[..32].to_string();
    }
    let cut = &s[..32];
    match cut.rfind('-') {
        Some(i) if i > 0 => cut[..i].to_string(),
        _ => cut.to_string(),
    }
}

/// The tag a draft of this object gets when none is given: the short form of its title and the
/// first 8 hex digits of its hash.
pub fn default_tag(object: &str, title: &str) -> String {
    let h = name::split(object).map(|(_, h)| &h[..8]).unwrap_or("object");
    format!("{}-{h}", short_title(title))
}

/// The tag a draft of the object in `dir` gets when none is given (docs/toa-commands.md 3.2): the
/// short name of its readable name (6.2), as the source list beside it gives it, as `toa-evd new`
/// takes a plan's; the short form of its title when it has none; and the first 8 hex digits of its
/// hash (Virtuoso line 20).
pub fn draft_tag(dir: &Path, object: &str, title: &str) -> String {
    let h = name::split(object).map(|(_, h)| &h[..8]).unwrap_or("object");
    // `new`, the tag `toa new` gives when none is asked for, says nothing of the object: the title
    // then
    let short = label_beside(dir, object)
        .as_deref()
        .and_then(short_of_label)
        .filter(|s| s != "new")
        .unwrap_or_else(|| short_title(title));
    format!("{short}-{h}")
}

/// The `label` the source list beside the object in `dir` gives it (5.1, 6.2).
pub fn label_beside(dir: &Path, object: &str) -> Option<String> {
    let list = dir.with_file_name(format!("{object}{}", source::SUFFIX));
    let b = crate::fs::read_plain(&list, source::MAX_SIDECAR_LIST as u64).ok()?;
    let r = source::read(&b, false, source::Kind::Other, source::MAX_SIDECAR_LIST, "");
    source::merged_objects(&r.lines).into_iter().find(|o| o.object == object)?.label
}

/// The short name in a readable name `<module>/<short name>.g<n>` (6.2, 15.6), made short as a
/// title is.
pub fn short_of_label(label: &str) -> Option<String> {
    let last = label.rsplit('/').next()?;
    let short = match last.rsplit_once(".g") {
        Some((s, g)) if !g.is_empty() && g.bytes().all(|b| b.is_ascii_digit()) => s,
        _ => last,
    };
    let s = short_title(short);
    (!s.is_empty() && s != "from").then_some(s)
}

/// Derive a draft from the object directory `from`. The places of its type file are found by the
/// field definitions `tools` gives.
pub fn derive(from: &Path, opts: &Options, tools: &crate::tools::Tools) -> Result<Derived, DeriveError> {
    let object = from.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
    let err = |code: &'static str, section: &'static str, m: String| {
        DeriveError::Problems(vec![Problem::error(code, section, object.clone(), m)])
    };
    if !name::is_object_name(&object) {
        return Err(err("E_DERIVE_NAME", "2.1", format!("{} is not an object directory", from.display())));
    }
    if let Some(t) = &opts.tag {
        if !name::is_tag(t) {
            return Err(DeriveError::BadTag(t.clone()));
        }
    }
    // 7.4: the object as its files say
    let v = crate::fs::verify_dir(from).map_err(|e| DeriveError::Io(format!("{}: {e}", from.display())))?;
    if has_errors(&v.problems) {
        return Err(DeriveError::Problems(v.problems));
    }
    let contents = crate::fs::read_dir(from).map_err(|e| DeriveError::Io(format!("{}: {e}", from.display())))?;
    let Some((_, bytes)) = contents.files.iter().find(|(p, _)| p == tree::MANIFEST) else {
        return Err(err("E_DERIVE_MANIFEST", "3.2", "the object has no toa.yaml".into()));
    };
    let root = manifest::parse(bytes).map_err(DeriveError::Problems)?;
    let prefix = name::prefix_of(&object).unwrap_or("");
    // the drafts of a tree named in place of their objects, but in base, and never where an object
    // must be named (a place marked sealed, or the manifest of a type whose manifest names objects
    // only: 7.1, chapter 9)
    let names_err = |ms: Vec<String>| err("E_DERIVE_NAME", "7.1", ms.join("; "));
    let sealed_manifest = !opts.names.is_empty() && tools.schema(prefix).is_ok_and(|d| d.sealed_manifest);
    let named: Vec<draft::Named> =
        toa_core::object::naming(&root).into_iter().filter(|n| n.path != "base" && !sealed_manifest).collect();
    let named_bytes = draft::replace_at(bytes, &named, &opts.names, tree::MANIFEST).map_err(names_err)?;
    let (bytes, root) = match named_bytes {
        Some(b) => {
            let r = manifest::parse(&b).map_err(DeriveError::Problems)?;
            (b, r)
        }
        None => (bytes.clone(), root),
    };
    let (manifest_bytes, base) = if opts.replace {
        (bytes.clone(), toa_core::object::base(&root))
    } else {
        (draft::base_as(&bytes, &root, &object).map_err(|m| err("E_DERIVE_BASE", "3.4", m))?, Some(object.clone()))
    };
    let title = root.get("title").and_then(manifest::Node::as_str).unwrap_or("").to_string();
    let tf = tree::type_file(prefix);
    let mut type_bytes: Option<Vec<u8>> = None;
    if !opts.names.is_empty() {
        if let Some((_, tb)) = contents.files.iter().find(|(p, _)| *p == tf) {
            let t = manifest::parse_as(tb, &tf).map_err(DeriveError::Problems)?;
            let def = tools.schema(prefix).map_err(|m| err("E_DERIVE_DEFINITION", "9", m))?;
            let places: Vec<toa_core::schema::Place> = def
                .marks(&t)
                .places
                .into_iter()
                .filter(|p| p.mark.name == toa_core::schema::NameMark::Object)
                .collect();
            let nt = draft::named_places(&places);
            type_bytes = draft::replace_at(tb, &nt, &opts.names, &tf).map_err(names_err)?;
        }
    }

    let tag = opts.tag.clone().unwrap_or_else(|| draft_tag(from, &object, &title));
    let draft_name = format!("{prefix}_draft-{tag}");
    if !name::is_draft_name(&draft_name) {
        return Err(DeriveError::BadTag(tag));
    }
    let target = opts.into.join(&draft_name);
    if std::fs::symlink_metadata(&target).is_ok() {
        return Err(err(
            "E_DERIVE_EXISTS",
            "2.4",
            format!("{} is there already; give another tag with --name", target.display()),
        ));
    }

    let files: Vec<(&String, &[u8])> = contents
        .files
        .iter()
        .filter(|(p, _)| p != tree::HISTORY)
        .map(|(p, b)| {
            let b = if p == tree::MANIFEST {
                manifest_bytes.as_slice()
            } else if *p == tf {
                type_bytes.as_deref().unwrap_or(b.as_slice())
            } else {
                b.as_slice()
            };
            (p, b)
        })
        .collect();
    let derived =
        Derived { object: object.clone(), draft: draft_name.clone(), path: target.clone(), base, files: files.len() };
    if opts.dry_run {
        return Ok(derived);
    }

    // written under a temporary name beside the place, then renamed: all or nothing
    let created = !opts.into.exists();
    if let Err(e) = std::fs::create_dir_all(&opts.into) {
        return Err(DeriveError::Io(format!("making {}: {e}", opts.into.display())));
    }
    let tmp = crate::tmp::name_in(&opts.into).map_err(|e| DeriveError::Io(e.to_string()))?;
    let write = || -> std::io::Result<()> {
        std::fs::create_dir(&tmp)?;
        for d in &contents.dirs {
            std::fs::create_dir_all(tmp.join(d))?;
        }
        for (rel, b) in &files {
            std::fs::write(tmp.join(rel.as_str()), b)?;
        }
        std::fs::rename(&tmp, &target)
    };
    let written = write();
    crate::tmp::done(&opts.into);
    if let Err(e) = written {
        let _ = std::fs::remove_dir_all(&tmp);
        if created {
            let _ = std::fs::remove_dir_all(&opts.into);
        }
        return Err(DeriveError::Io(format!("writing {}: {e}", target.display())));
    }
    Ok(derived)
}

#[cfg(test)]
mod tests {
    use super::short_title;

    #[test]
    fn short_titles() {
        assert_eq!(short_title("StrongARM latch, v2"), "strongarm-latch-v2");
        assert_eq!(short_title("  --A__b--  "), "a-b");
        assert_eq!(short_title("比较器"), "from");
        assert_eq!(short_title("比较器 comparator"), "comparator");
        let long = short_title("a dynamic comparator with a very long title indeed");
        assert_eq!(long, "a-dynamic-comparator-with-a-very");
        assert_eq!(short_title(&"x".repeat(40)), "x".repeat(32));
    }
}
