//! Lenient reading of what the page sends: missing and null fields get the
//! defaults of version 2, and numbers may come as strings and the other way
//! round.

use serde::{Deserialize, Deserializer};
use serde_json::Value;

fn text(value: Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
    .filter(|number| number.is_finite())
}

/// Null or anything else that is not text becomes "".
pub fn string<'de, D: Deserializer<'de>>(from: D) -> Result<String, D::Error> {
    Ok(text(Value::deserialize(from)?).unwrap_or_default())
}

/// As `string`, with "" for none.
pub fn opt_string<'de, D: Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    Ok(text(Value::deserialize(from)?).filter(|text| !text.is_empty()))
}

/// Whole number of 0 or more; everything else is 0.
pub fn u32<'de, D: Deserializer<'de>>(from: D) -> Result<u32, D::Error> {
    Ok(
        number(&Value::deserialize(from)?)
            .map_or(0, |n| n.round().clamp(0.0, u32::MAX.into()) as _),
    )
}

/// The level of "Auto"; everything unknown is the default.
pub fn effort<'de, D: Deserializer<'de>>(from: D) -> Result<crate::effort::Effort, D::Error> {
    let level = Value::deserialize(from)?;
    Ok(level
        .as_str()
        .and_then(crate::effort::Effort::parse)
        .unwrap_or_default())
}

/// The scale of a command; null or 0 is the usual 4.
pub fn scale<'de, D: Deserializer<'de>>(from: D) -> Result<u32, D::Error> {
    Ok(positive(from)?.unwrap_or(4))
}

/// The strength of face restoration; 0 is a choice, null is the default.
pub fn strength<'de, D: Deserializer<'de>>(from: D) -> Result<u32, D::Error> {
    Ok(number(&Value::deserialize(from)?)
        .map_or(super::FACE_STRENGTH, |n| n.round().clamp(0.0, 100.0) as u32))
}

/// A number above 0, or none.
pub fn positive<'de, D: Deserializer<'de>>(from: D) -> Result<Option<u32>, D::Error> {
    Ok(Some(u32(from)?).filter(|&n| n > 0))
}

pub fn f64<'de, D: Deserializer<'de>>(from: D) -> Result<f64, D::Error> {
    Ok(number(&Value::deserialize(from)?).unwrap_or(0.0))
}

pub fn opt_f64<'de, D: Deserializer<'de>>(from: D) -> Result<Option<f64>, D::Error> {
    Ok(number(&Value::deserialize(from)?))
}

/// Only `true` is true.
pub fn bool<'de, D: Deserializer<'de>>(from: D) -> Result<bool, D::Error> {
    Ok(Value::deserialize(from)? == Value::Bool(true))
}

/// Only `false` is false, for settings that are on unless switched off.
pub fn bool_on<'de, D: Deserializer<'de>>(from: D) -> Result<bool, D::Error> {
    Ok(Value::deserialize(from)? != Value::Bool(false))
}

/// A list, or nothing when it is missing or not a list.
pub fn strings<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<String>, D::Error> {
    Ok(match Value::deserialize(from)? {
        Value::Array(items) => items.into_iter().filter_map(text).collect(),
        _ => Vec::new(),
    })
}
