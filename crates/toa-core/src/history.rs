//! `history.json` (3.4): written by sealing, in exactly one way.

use crate::name;

/// What `history.json` holds: the ancestors along `base`, most recent first.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct History {
    pub history: Vec<String>,
}

impl History {
    /// The generation of the object that has this history: its length plus one (3.4).
    pub fn generation(&self) -> u64 {
        self.history.len() as u64 + 1
    }
}

/// The generation of an object without `base`.
pub const FIRST: u64 = 1;

/// The bytes of `history.json`: what Python's `json.dumps({"history": names}, indent=2)` writes,
/// followed by one LF.
pub fn write(h: &History) -> Vec<u8> {
    let mut s = String::from("{\n  \"history\": [");
    if h.history.is_empty() {
        s.push(']');
    } else {
        for (i, n) in h.history.iter().enumerate() {
            s.push_str(if i == 0 { "\n    " } else { ",\n    " });
            // names hold only letters, digits, '_' and '-', which JSON writes as they are
            s.push_str(&serde_json::to_string(n).unwrap_or_default());
        }
        s.push_str("\n  ]");
    }
    s.push_str("\n}\n");
    s.into_bytes()
}

/// Read `history.json`: its content, when the file is written the one way and lists object names;
/// otherwise why not.
pub fn read(bytes: &[u8]) -> Result<History, String> {
    let v: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| format!("history.json is not JSON: {e}"))?;
    let obj = v.as_object().filter(|m| m.len() == 1).ok_or("history.json is an object with the one key history")?;
    let list = obj.get("history").and_then(|h| h.as_array()).ok_or("history is a list of object names")?;
    let mut names = Vec::new();
    for n in list {
        match n.as_str() {
            Some(s) if name::is_object_name(s) => names.push(s.to_string()),
            _ => return Err("history lists object names".into()),
        }
    }
    if names.is_empty() {
        return Err("history is empty: an object without base has no history.json at all".into());
    }
    let h = History { history: names };
    if write(&h) != bytes {
        return Err("history.json is not written the one way: two spaces of indentation, one name per line, \
                    ending with LF (3.4)"
            .into());
    }
    Ok(h)
}

/// The `history.json` a sealed object gets: its `base`, then that object's history (`None` for a
/// base without `history.json`, which is of the first generation).
pub fn of(base: &str, parent: Option<&History>) -> History {
    let mut history = vec![base.to_string()];
    history.extend(parent.map(|p| p.history.clone()).unwrap_or_default());
    History { history }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "ckt_cd15342bb4ed1cc1137937195f7cf3c3b8b03af5";
    const B: &str = "ckt_9d0c2a4e6f8b1d3f5a7c9e0b2d4f6a8c1e3b5d7f";

    #[test]
    fn written_one_way() {
        let h = of(A, Some(&History { history: vec![B.into()] }));
        let bytes = write(&h);
        assert_eq!(
            String::from_utf8(bytes.clone()).unwrap(),
            format!("{{\n  \"history\": [\n    \"{A}\",\n    \"{B}\"\n  ]\n}}\n")
        );
        assert_eq!(read(&bytes).unwrap(), h);
        assert_eq!(h.generation(), 3);
        assert_eq!(of(A, None).generation(), 2);
        assert!(read(b"{\"history\": [\"x\"]}\n").is_err());
        assert!(read(&bytes[..bytes.len() - 1]).is_err());
        let old = format!("{{\n  \"history\": [\n    \"{A}\"\n  ],\n  \"generation\": 2\n}}\n");
        assert!(read(old.as_bytes()).is_err(), "the 0.1 form with generation");
    }
}
