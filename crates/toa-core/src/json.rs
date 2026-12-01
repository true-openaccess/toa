//! Decode JSON from its tokens so ordinary objects cannot be mistaken for numbers.

use serde::de::{Error as _, MapAccess, Visitor};
use serde::Deserializer;
use serde_json::{value::RawValue, Error, Map, Number, Value};

// Match serde_json's default container depth check. Its RawValue scanner skips over
// nested values without applying that check, so carry the budget through decoding.
const JSON_DEPTH: u8 = 128;

/// The diagnostic prefix for a duplicate decoded JSON member.
pub const DUPLICATE_JSON_MEMBER: &str = "duplicate JSON member";

pub(crate) fn read(bytes: &[u8], unique_members: bool) -> Result<Value, Error> {
    decode(serde_json::from_slice(bytes)?, JSON_DEPTH, unique_members)
}

fn decode(raw: &RawValue, depth: u8, unique_members: bool) -> Result<Value, Error> {
    let text = raw.get();
    match text.as_bytes()[0] {
        token @ (b'{' | b'[') => {
            let depth = depth - 1;
            if depth == 0 {
                return Err(Error::custom("recursion limit exceeded"));
            }
            if token == b'{' {
                serde_json::Deserializer::from_str(text).deserialize_map(Object { depth, unique_members })
            } else {
                serde_json::from_str::<Vec<&RawValue>>(text)?
                    .into_iter()
                    .map(|v| decode(v, depth, unique_members))
                    .collect::<Result<Vec<_>, _>>()
                    .map(Value::Array)
            }
        }
        // RawValue has already checked the syntax of the number. Keep its spelling intact.
        b'-' | b'0'..=b'9' => Ok(Value::Number(Number::from_string_unchecked(text.to_owned()))),
        _ => serde_json::from_str(text),
    }
}

struct Object {
    depth: u8,
    unique_members: bool,
}

impl<'de> Visitor<'de> for Object {
    type Value = Value;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a JSON object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut members = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if self.unique_members && members.contains_key(&key) {
                return Err(A::Error::custom(format!("{DUPLICATE_JSON_MEMBER} {key:?}")));
            }
            let raw = map.next_value::<&RawValue>()?;
            let value = decode(raw, self.depth, self.unique_members).map_err(A::Error::custom)?;
            members.insert(key, value);
        }
        Ok(Value::Object(members))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_kind_and_number_spelling_survive_reading() {
        let bytes = br#" {"nested":[{"$serde_json::private::Number":"7"}, -0, 0.100e2]} "#;
        let value = read(bytes, true).unwrap();
        assert_eq!(value["nested"][0]["$serde_json::private::Number"], "7");
        assert_eq!(value["nested"][1].as_number().unwrap().as_str(), "-0");
        assert_eq!(value["nested"][2].as_number().unwrap().as_str(), "0.100e2");
    }
}
