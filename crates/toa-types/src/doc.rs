//! `doc`, the document (chapter 18): its text is the object's `README.md`. No type file, and no
//! other files (18.3). What `README.md` says is not checked. Both checks of 18.4 are checks of
//! content, which sealing lets pass with `-f` (3.5).

use toa_core::{tree, Problem};

use crate::{files_beyond, Object, DOC};

pub(crate) fn check(o: &Object, out: &mut Vec<Problem>) {
    // 18.4 item 1: only the files of 18.3
    files_beyond(DOC, o, &|_| false, &|_| false, "18.4", out);
    // 18.4 item 2
    if !o.has(tree::README) {
        out.push(Problem::content("E_DOC_README", "18.4", tree::README, "a document has its text in README.md"));
    }
}

#[cfg(test)]
mod tests {
    use crate::{check_type as type_check, Nothing, Object, DOC};
    use toa_core::manifest::parse;

    fn problems(files: &[&str]) -> Vec<(String, bool)> {
        let m = parse(b"toa: 1\ntype: doc\ntitle: x\n").unwrap();
        let fs: Vec<(String, Vec<u8>)> = files.iter().map(|f| (f.to_string(), Vec::new())).collect();
        let o = Object { manifest: &m, type_file: None, files: &fs };
        type_check(DOC, &o, &Nothing)
            .into_iter()
            .filter(|p| p.is_error())
            .map(|p| (p.code.to_string(), p.forceable))
            .collect()
    }

    #[test]
    fn a_document() {
        assert!(problems(&["toa.yaml", "README.md", "LICENSE"]).is_empty());
        // both checks of 18.4 are of content: -f lets them pass
        assert_eq!(problems(&["toa.yaml"]), [("E_DOC_README".into(), true)]);
        assert_eq!(problems(&["toa.yaml", "README.md", "figure.png"]), [("E_FILES_EXTRA".into(), true)]);
        assert_eq!(problems(&["toa.yaml", "README.md", "doc.yaml"]), [("E_FILES_EXTRA".into(), true)]);
    }
}
