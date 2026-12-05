//! Compare mathematical JSON decimals with the exact integers and binary64 values read from YAML.

use std::cmp::Ordering;
use std::fmt;

use num_bigint::{BigInt, BigUint};

use crate::manifest::{Node, Value};
use serde_json::Value as Json;

/// A coefficient with no trailing zero and an unbounded power of ten. The exponent is never
/// expanded for comparisons, even when the field definition uses a very large exponent.
#[derive(Debug)]
pub(super) struct Number {
    negative: bool,
    digits: String,
    exponent: BigInt,
    spelling: String,
}

impl Number {
    pub(super) fn from_json(value: &Json) -> Option<Self> {
        let spelling = value.as_number()?.to_string();
        let unsigned = spelling.strip_prefix('-').unwrap_or(&spelling);
        let (coefficient, exponent) = unsigned.split_once(['e', 'E']).unwrap_or((unsigned, "0"));
        let (whole, fraction) = coefficient.split_once('.').unwrap_or((coefficient, ""));
        let exponent = exponent.parse::<BigInt>().ok()? - fraction.len();
        Some(Self::normalize(spelling.starts_with('-'), format!("{whole}{fraction}"), exponent, spelling))
    }

    pub(super) fn from_yaml(value: &Value) -> Option<Self> {
        match *value {
            Value::Int(x) => Some(Self::normalize(x < 0, x.unsigned_abs().to_string(), 0.into(), x.to_string())),
            Value::Float(x) if x.is_finite() => {
                let bits = x.to_bits();
                let exp = ((bits >> 52) & 0x7ff) as i32;
                let fraction = bits & ((1 << 52) - 1);
                let (significand, shift) =
                    if exp == 0 { (fraction, -1074) } else { ((1 << 52) | fraction, exp - 1075) };
                let coefficient = BigUint::from(significand);
                let (digits, exponent) = if shift >= 0 {
                    ((coefficient << shift.unsigned_abs()).to_string(), 0)
                } else {
                    ((coefficient * BigUint::from(5u8).pow(shift.unsigned_abs())).to_string(), shift)
                };
                Some(Self::normalize(bits >> 63 != 0, digits, exponent.into(), x.to_string()))
            }
            _ => None,
        }
    }

    fn normalize(negative: bool, digits: String, exponent: BigInt, spelling: String) -> Self {
        let without_leading = digits.trim_start_matches('0');
        let normalized = without_leading.trim_end_matches('0');
        if normalized.is_empty() {
            Self { negative: false, digits: String::new(), exponent: 0.into(), spelling }
        } else {
            Self {
                negative,
                digits: normalized.to_owned(),
                exponent: exponent + (without_leading.len() - normalized.len()),
                spelling,
            }
        }
    }

    pub(super) fn positive(&self) -> bool {
        !self.negative && !self.digits.is_empty()
    }

    pub(super) fn compare(&self, other: &Self) -> Ordering {
        match (self.negative, other.negative) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => self.magnitude(other),
            (true, true) => other.magnitude(self),
        }
    }

    fn magnitude(&self, other: &Self) -> Ordering {
        if self.digits.is_empty() || other.digits.is_empty() {
            return self.digits.len().cmp(&other.digits.len());
        }
        let order = &self.exponent + self.digits.len();
        let other_order = &other.exponent + other.digits.len();
        // Equal orders align the leading digits. With trailing zeroes stripped, lexical order
        // also handles the case where one coefficient ends before the other.
        order.cmp(&other_order).then_with(|| self.digits.cmp(&other.digits))
    }

    pub(super) fn is_multiple_of(&self, divisor: &Self) -> bool {
        if self.digits.is_empty() {
            return true;
        }
        let Some(shift) = (&self.exponent - &divisor.exponent).to_biguint() else {
            // The numerator's coefficient has no factor of ten to cancel a negative shift.
            return false;
        };
        let coefficient: BigUint = self.digits.parse().expect("decimal digits");
        let divisor: BigUint = divisor.digits.parse().expect("positive decimal digits");
        // Compute the remainder without constructing the potentially enormous power of ten.
        let power = BigUint::from(10u8).modpow(&shift, &divisor);
        (coefficient * power) % divisor == BigUint::default()
    }
}

impl fmt::Display for Number {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.spelling)
    }
}

/// Structural equality for const and enum, without first converting YAML numbers to JSON.
pub(super) fn equals(definition: &Json, node: &Node) -> bool {
    match (definition, &node.value) {
        (Json::Number(_), value) => {
            Number::from_json(definition).zip(Number::from_yaml(value)).is_some_and(|(a, b)| a.compare(&b).is_eq())
        }
        (Json::Null, Value::Null) => true,
        (Json::Bool(a), Value::Bool(b)) => a == b,
        (Json::String(a), Value::Str(b)) => a == b,
        (Json::Array(a), Value::Seq(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| equals(a, b)),
        (Json::Object(a), Value::Map(b)) => {
            a.len() == b.len() && b.iter().all(|(k, n)| a.get(&k.text).is_some_and(|v| equals(v, n)))
        }
        _ => false,
    }
}
