//! Settings of variable fonts besides the weight.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, de::Error};

/// Values by the tag of the axis, such as `ROND`. Kept as 16.16 fixed point numbers like in fonts,
/// which makes them usable as a cache key.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Axes(BTreeMap<[u8; 4], i32>);

impl Axes {
    pub fn new(values: impl IntoIterator<Item = ([u8; 4], f32)>) -> Self {
        let fixed = |value: f32| (value * 65536.0).round() as i32;
        Self(
            values
                .into_iter()
                .map(|(tag, value)| (tag, fixed(value)))
                .collect(),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = ([u8; 4], f32)> + '_ {
        self.0
            .iter()
            .map(|(&tag, &value)| (tag, value as f32 / 65536.0))
    }

    /// These values on top of those of `base`.
    pub fn over(&self, base: &Self) -> Self {
        let mut axes = base.clone();
        axes.0.extend(&self.0);
        axes
    }
}

impl<'de> Deserialize<'de> for Axes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let values = BTreeMap::<String, f32>::deserialize(deserializer)?;
        let axes = values.into_iter().map(|(name, value)| {
            let tag = <[u8; 4]>::try_from(name.as_bytes())
                .ok()
                .filter(|_| name.bytes().all(|b| b.is_ascii_graphic()))
                .ok_or_else(|| {
                    D::Error::custom(format!(
                        "`{name}` is not a font axis; they have four letters, like `ROND`"
                    ))
                })?;
            if &tag == b"wght" {
                return Err(D::Error::custom("set `weight` instead of the axis `wght`"));
            }
            if !(-30_000.0..=30_000.0).contains(&value) {
                return Err(D::Error::custom(format!(
                    "the axis `{name}` is out of range"
                )));
            }
            Ok((tag, value))
        });
        Ok(Self::new(axes.collect::<Result<Vec<_>, _>>()?))
    }
}
