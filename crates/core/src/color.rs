// Rust 2021 | crates/core/src/color.rs | RGBA colour with hex (de)serialisation | all targets
use std::fmt;

use serde::{de, Deserialize, Deserializer, Serialize, Serializer};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorParseError(pub String);

impl fmt::Display for ColorParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "expected #RGB, #RRGGBB or #RRGGBBAA, got '{}'", self.0)
    }
}

impl std::error::Error for ColorParseError {}

impl Rgba {
    pub const WHITE: Rgba = Rgba::rgb(255, 255, 255);
    pub const BLACK: Rgba = Rgba::rgb(0, 0, 0);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    #[allow(clippy::self_named_constructors)]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Alpha in 0.0..=1.0.
    pub fn alpha(&self) -> f32 {
        f32::from(self.a) / 255.0
    }

    pub fn parse_hex(s: &str) -> Result<Rgba, ColorParseError> {
        let err = || ColorParseError(s.to_owned());
        let digits = s.strip_prefix('#').unwrap_or(s);
        if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(err());
        }
        let nibble = |i: usize| u8::from_str_radix(&digits[i..i + 1], 16).map_err(|_| err());
        let byte = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).map_err(|_| err());
        match digits.len() {
            3 => Ok(Rgba::rgb(nibble(0)? * 17, nibble(1)? * 17, nibble(2)? * 17)),
            6 => Ok(Rgba::rgb(byte(0)?, byte(2)?, byte(4)?)),
            8 => Ok(Rgba::rgba(byte(0)?, byte(2)?, byte(4)?, byte(6)?)),
            _ => Err(err()),
        }
    }

    /// `#RRGGBB` when opaque, otherwise `#RRGGBBAA`.
    pub fn to_hex(&self) -> String {
        if self.a == 255 {
            format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
        } else {
            format!("#{:02X}{:02X}{:02X}{:02X}", self.r, self.g, self.b, self.a)
        }
    }
}

impl fmt::Display for Rgba {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl Serialize for Rgba {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Rgba {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Rgba::parse_hex(&text).map_err(de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trips() {
        for text in ["#11111B", "#89B4FA80", "#FFFFFF", "#00000000"] {
            let c = Rgba::parse_hex(text).unwrap();
            assert_eq!(c.to_hex(), text);
        }
    }

    #[test]
    fn short_form_and_missing_hash_are_accepted() {
        assert_eq!(Rgba::parse_hex("#f80").unwrap(), Rgba::rgb(255, 136, 0));
        assert_eq!(Rgba::parse_hex("102030").unwrap(), Rgba::rgb(16, 32, 48));
    }

    #[test]
    fn malformed_input_is_rejected() {
        for text in [
            "", "#", "#12", "#12345", "#GG0000", "#+f0000", "#1234567", "é12345",
        ] {
            assert!(Rgba::parse_hex(text).is_err(), "{text:?} should fail");
        }
    }

    #[test]
    fn serde_uses_hex_strings() {
        let json = serde_json::to_string(&Rgba::rgba(1, 2, 3, 4)).unwrap();
        assert_eq!(json, "\"#01020304\"");
        let back: Rgba = serde_json::from_str(&json).unwrap();
        assert_eq!(back, Rgba::rgba(1, 2, 3, 4));
        assert!(serde_json::from_str::<Rgba>("\"nope\"").is_err());
    }
}
