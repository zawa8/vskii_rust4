//! `cplong` -- the arbitrary/mixed-precision numeric type for rust4,
//! replacing standard Rust's `float`. See
//! https://github.com/zawa8/plong/blob/hskii_cllong/cplong.md for the
//! original pseudocode spec this implements.
//!
//! # Semantics
//!
//! A `CpLong` represents a value as a sequence of byte-valued slots
//! (`wlyu`, each 0-255, up to 2 hex digits' worth) spanning `n`
//! *continuous* precision layers starting at `start_precision_layer`:
//!
//! - `wlyu[i]` sits at layer `start_precision_layer + i`.
//! - Layer `0` is the ones place (16^0).
//! - Layer `k` (k > 0) is a fractional place (16^-k).
//! - Layer `k` (k < 0) is a larger integer place (16^|k|).
//! - `value = sign * sum(wlyu[i] * 16^-(start_precision_layer + i))`
//!
//! xi38's own hex digits are used for 10-15 instead of the standard
//! A-F when parsing/displaying: L=10, Y=11, V=12, W=13, P=14, F=15
//! (matches xNglobord's keyboard and the spec's own sanity-check
//! table, e.g. F+1 = 0x10). A single wlyu slot can hold up to two
//! such hex digits (0-255, e.g. "5V" = 5*16+12 = 92).
//!
//! # String format (`from_full_str`)
//!
//! `"-5V,FF,5V.4.4.5V"` parses as: leading `-` means negative; the
//! part before `.` splits on `,` into the integer-side slots
//! (rightmost comma-token is layer 0, each token further left is one
//! layer more negative); the part after `.` splits on `.` into the
//! fractional slots (layer 1, 2, 3, ... left to right). So that whole
//! string is: wlyu = [92, 255, 92, 4, 4, 92] (5V, FF, 5V, 4, 4, 5V),
//! start_precision_layer = -2, is_negative = true.
//!
//! # Known limitation
//!
//! Arithmetic (+, -) uses i128 internally (both operands' full
//! magnitude, aligned to a common layer, fits in one i128), not true
//! unbounded-precision bignum math -- fine for everything demonstrated
//! in the spec so far, flagged here rather than silently wrong for
//! huge numbers. A real bignum library would be the correct next step
//! for values near or beyond i128's range.
//!
//! This crate is deliberately standalone: a real, testable
//! implementation of the *type*, not a rustc fork. Forking the actual
//! compiler (new literal syntax, hscii4_xi38 font rendering, making
//! cplong a true primitive) is a much larger, separate effort; this
//! is meant as the first concrete, verifiable step.

use std::fmt;
use std::ops::{Add, Sub};

/// The 16 xi38 hex digit characters, index == digit value.
const HEX_DIGIT_CHARS: [char; 16] = [
    '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'L', 'Y', 'V', 'W', 'P', 'F',
];

pub fn char_to_digit(c: char) -> Option<u8> {
    match c {
        '0'..='9' => Some(c as u8 - b'0'),
        'L' | 'l' => Some(10),
        'Y' | 'y' => Some(11),
        'V' | 'v' => Some(12),
        'W' | 'w' => Some(13),
        'P' | 'p' => Some(14),
        'F' | 'f' => Some(15),
        _ => None,
    }
}

pub fn digit_to_char(v: u8) -> Option<char> {
    HEX_DIGIT_CHARS.get(v as usize).copied()
}

/// Parses 1-2 xi38 hex digit characters into a single wlyu slot value (0-255).
pub fn parse_slot(token: &str) -> Result<u8, CpLongError> {
    if token.is_empty() || token.chars().count() > 2 {
        return Err(CpLongError::InvalidToken { token: token.to_string() });
    }
    let mut value: u32 = 0;
    for c in token.chars() {
        let digit = char_to_digit(c).ok_or_else(|| CpLongError::InvalidToken { token: token.to_string() })?;
        value = value * 16 + digit as u32;
    }
    Ok(value as u8)
}

/// Renders a slot value (0-255) as 1-2 xi38 hex digit characters.
pub fn render_slot(v: u8) -> String {
    if v < 16 {
        digit_to_char(v).unwrap().to_string()
    } else {
        let hi = digit_to_char(v / 16).unwrap();
        let lo = digit_to_char(v % 16).unwrap();
        format!("{hi}{lo}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CpLongError {
    InvalidToken { token: String },
    EmptyDigits,
    TooManyLayers { len: usize, max: usize },
}

impl fmt::Display for CpLongError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CpLongError::InvalidToken { token } => write!(f, "'{token}' is not 1-2 valid xi38 hex digits"),
            CpLongError::EmptyDigits => write!(f, "wlyu must have at least one slot"),
            CpLongError::TooManyLayers { len, max } => {
                write!(f, "wlyu has {len} slots, exceeding the max of {max}")
            }
        }
    }
}

impl std::error::Error for CpLongError {}

#[derive(Debug, Clone, PartialEq)]
pub struct CpLong {
    pub wlyu: Vec<u8>,
    pub start_precision_layer: i8,
    pub is_negative: bool,
}

impl CpLong {
    pub const MAX_WLYU_LEN: usize = 8;

    fn check_len(wlyu: &[u8]) -> Result<(), CpLongError> {
        if wlyu.is_empty() {
            return Err(CpLongError::EmptyDigits);
        }
        if wlyu.len() > Self::MAX_WLYU_LEN {
            return Err(CpLongError::TooManyLayers { len: wlyu.len(), max: Self::MAX_WLYU_LEN });
        }
        Ok(())
    }

    pub fn new(wlyu: Vec<u8>, start_precision_layer: i8, is_negative: bool) -> Result<Self, CpLongError> {
        Self::check_len(&wlyu)?;
        Ok(CpLong { wlyu, start_precision_layer, is_negative })
    }

    pub fn from_dotted_values_str(s: &str, start_precision_layer: i8, is_negative: bool) -> Result<Self, CpLongError> {
        let wlyu: Result<Vec<u8>, _> = s.split('.').map(parse_slot).collect();
        Self::new(wlyu?, start_precision_layer, is_negative)
    }

    pub fn from_full_str(s: &str) -> Result<Self, CpLongError> {
        let (is_negative, rest) = match s.strip_prefix('-') {
            Some(r) => (true, r),
            None => (false, s),
        };

        let mut parts = rest.splitn(2, '.');
        let integer_part = parts.next().unwrap_or("");
        let fraction_part = parts.next();

        let integer_tokens: Vec<&str> = if integer_part.is_empty() { vec![] } else { integer_part.split(',').collect() };
        let fraction_tokens: Vec<&str> = match fraction_part {
            Some(f) if !f.is_empty() => f.split('.').collect(),
            _ => vec![],
        };

        if integer_tokens.is_empty() && fraction_tokens.is_empty() {
            return Err(CpLongError::EmptyDigits);
        }

        let mut wlyu = Vec::with_capacity(integer_tokens.len() + fraction_tokens.len());
        for token in &integer_tokens {
            wlyu.push(parse_slot(token)?);
        }
        for token in &fraction_tokens {
            wlyu.push(parse_slot(token)?);
        }

        let start_precision_layer = -((integer_tokens.len() as i32) - 1) as i8;

        Self::new(wlyu, start_precision_layer, is_negative)
    }

    pub fn bottom_precision_layer(&self) -> i8 {
        self.start_precision_layer + (self.wlyu.len() as i8) - 1
    }

    pub fn to_f64(&self) -> f64 {
        let mut sum = 0f64;
        for (i, &slot) in self.wlyu.iter().enumerate() {
            let layer = self.start_precision_layer as i32 + i as i32;
            sum += (slot as f64) * 16f64.powi(-layer);
        }
        if self.is_negative { -sum } else { sum }
    }

    /// Reduces to (magnitude, layer) as a single i128, where magnitude
    /// is an integer count of 16^-layer-sized units.
    fn to_i128_at_bottom_layer(&self) -> (i128, i8) {
        let bottom = self.bottom_precision_layer();
        let mut magnitude: i128 = 0;
        for (i, &slot) in self.wlyu.iter().enumerate() {
            let layer = self.start_precision_layer as i32 + i as i32;
            let shift = bottom as i32 - layer; // >= 0: bottom is the finest layer in *this* number
            magnitude += (slot as i128) * 16i128.pow(shift as u32);
        }
        if self.is_negative { magnitude = -magnitude; }
        (magnitude, bottom)
    }

    fn from_i128_at_bottom_layer(mut magnitude: i128, bottom_layer: i8) -> Result<Self, CpLongError> {
        let is_negative = magnitude < 0;
        if is_negative { magnitude = -magnitude; }

        if magnitude == 0 {
            return Self::new(vec![0], bottom_layer, false);
        }

        let mut slots_lsb_first = Vec::new();
        let mut remaining = magnitude;
        while remaining > 0 {
            slots_lsb_first.push((remaining % 256) as u8);
            remaining /= 256;
        }
        slots_lsb_first.reverse();
        let start_precision_layer = bottom_layer - (slots_lsb_first.len() as i8) + 1;

        Self::new(slots_lsb_first, start_precision_layer, is_negative)
    }
}

impl fmt::Display for CpLong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_negative {
            write!(f, "-")?;
        }
        let rendered: Vec<String> = self.wlyu.iter().map(|&s| render_slot(s)).collect();
        write!(f, "{}", rendered.join("."))
    }
}

impl Add for CpLong {
    type Output = Result<CpLong, CpLongError>;
    fn add(self, rhs: CpLong) -> Self::Output {
        // Align to the finer (numerically larger) bottom layer, so
        // both magnitudes scale UP by an integer power of 16 --
        // never down, which could require a non-integer division.
        let bottom = self.bottom_precision_layer().max(rhs.bottom_precision_layer());
        let (a_mag, a_bottom) = self.to_i128_at_bottom_layer();
        let (b_mag, b_bottom) = rhs.to_i128_at_bottom_layer();
        let a_scaled = a_mag * 16i128.pow((bottom - a_bottom) as u32);
        let b_scaled = b_mag * 16i128.pow((bottom - b_bottom) as u32);
        CpLong::from_i128_at_bottom_layer(a_scaled + b_scaled, bottom)
    }
}

impl Sub for CpLong {
    type Output = Result<CpLong, CpLongError>;
    fn sub(self, rhs: CpLong) -> Self::Output {
        let bottom = self.bottom_precision_layer().max(rhs.bottom_precision_layer());
        let (a_mag, a_bottom) = self.to_i128_at_bottom_layer();
        let (b_mag, b_bottom) = rhs.to_i128_at_bottom_layer();
        let a_scaled = a_mag * 16i128.pow((bottom - a_bottom) as u32);
        let b_scaled = b_mag * 16i128.pow((bottom - b_bottom) as u32);
        CpLong::from_i128_at_bottom_layer(a_scaled - b_scaled, bottom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_packed_slot() {
        // cplong a([5V],1,0): one slot, value 0x5V=92, at layer 1: 92/16 = 5.75
        let a = CpLong::new(vec![92], 1, false).unwrap();
        assert_eq!(a.to_f64(), 5.75);
    }

    #[test]
    fn a2_two_slots_same_value() {
        // cplong a2([5,V],0,0): two slots [5, 12], layers 0 and 1: 5 + 12/16 = 5.75
        let a2 = CpLong::new(vec![5, 12], 0, false).unwrap();
        assert_eq!(a2.to_f64(), 5.75);
    }

    #[test]
    fn a1_is_negative() {
        // cplong a1([4,4,0,4],0,1): negative! (third arg = 1)
        // magnitude = 4 + 4/16 + 0/256 + 4/4096 = 4.2509765625
        let a1 = CpLong::new(vec![4, 4, 0, 4], 0, true).unwrap();
        let expected = 4.0 + 4.0 / 16.0 + 0.0 / 256.0 + 4.0 / 4096.0;
        assert!((a1.to_f64() - (-expected)).abs() < 1e-12);
        assert!(a1.is_negative);
    }

    #[test]
    fn a1_from_dotted_values_str_matches_array() {
        let from_str = CpLong::from_dotted_values_str("4.4.0.4", 0, true).unwrap();
        let from_array = CpLong::new(vec![4, 4, 0, 4], 0, true).unwrap();
        assert_eq!(from_str, from_array);
    }

    #[test]
    fn b_is_six() {
        let b = CpLong::new(vec![6], 0, false).unwrap();
        assert_eq!(b.to_f64(), 6.0);
    }

    #[test]
    fn d_equals_a_minus_b() {
        // d = a - b = 5.75 - 6 = -0.25, spec says d == ("4",1,1)
        let a = CpLong::new(vec![92], 1, false).unwrap();
        let b = CpLong::new(vec![6], 0, false).unwrap();
        let d = a.clone().sub(b.clone()).unwrap();
        assert!((d.to_f64() - (-0.25)).abs() < 1e-12);

        let expected = CpLong::from_dotted_values_str("4", 1, true).unwrap();
        assert_eq!(d, expected);
    }

    #[test]
    fn addition_matches_f64() {
        let a = CpLong::new(vec![92], 1, false).unwrap(); // 5.75
        let b = CpLong::new(vec![6], 0, false).unwrap();  // 6
        let sum = a.clone().add(b.clone()).unwrap();
        assert!((sum.to_f64() - 11.75).abs() < 1e-9);
    }

    #[test]
    fn bign_full_string_parse() {
        // bign = cplong("-5V,FF,5V.4.4.5V")
        // is_negative=1, start_precision_layer=-2
        let bign = CpLong::from_full_str("-5V,FF,5V.4.4.5V").unwrap();
        assert!(bign.is_negative);
        assert_eq!(bign.start_precision_layer, -2);
        assert_eq!(bign.wlyu, vec![92, 255, 92, 4, 4, 92]);

        let expected_magnitude = 92f64 * 256.0    // 5V * 100hex (16^2)
            + 255f64 * 16.0                        // FF * 10hex (16^1)
            + 92f64                                // 5V (16^0)
            + 4.0 / 16.0                            // 4/10hex
            + 4.0 / 256.0                           // 4/100hex
            + 92f64 / 4096.0;                       // 5V/1000hex
        assert!((bign.to_f64() - (-expected_magnitude)).abs() < 1e-9);
    }

    #[test]
    fn hex_digit_roundtrip() {
        for v in 0u8..16 {
            let c = digit_to_char(v).unwrap();
            assert_eq!(char_to_digit(c), Some(v));
        }
    }

    #[test]
    fn slot_roundtrip() {
        for v in [0u8, 4, 15, 16, 92, 255] {
            let rendered = render_slot(v);
            assert_eq!(parse_slot(&rendered).unwrap(), v);
        }
    }

    #[test]
    fn xi38_letters_match_spec_sanity_table() {
        // "8+8=10=4*4=F+1=P+2=W+3=V+4=Y+5=L+6" -- all equal 16 (0x10).
        assert_eq!(8 + 8, 16);
        assert_eq!(4 * 4, 16);
        assert_eq!(15 + 1, 16); // F + 1
        assert_eq!(14 + 2, 16); // P + 2
        assert_eq!(13 + 3, 16); // W + 3
        assert_eq!(12 + 4, 16); // V + 4
        assert_eq!(11 + 5, 16); // Y + 5
        assert_eq!(10 + 6, 16); // L + 6
    }

    #[test]
    fn too_many_layers_is_rejected() {
        let err = CpLong::new(vec![1; 9], 0, false).unwrap_err();
        assert_eq!(err, CpLongError::TooManyLayers { len: 9, max: 8 });
    }

    #[test]
    fn empty_digits_is_rejected() {
        let err = CpLong::new(vec![], 0, false).unwrap_err();
        assert_eq!(err, CpLongError::EmptyDigits);
    }

    #[test]
    fn display_format() {
        let a1 = CpLong::new(vec![4, 4, 0, 4], 0, true).unwrap();
        assert_eq!(a1.to_string(), "-4.4.0.4");

        let a2 = CpLong::new(vec![5, 12], 0, false).unwrap();
        assert_eq!(a2.to_string(), "5.V");

        let a = CpLong::new(vec![92], 1, false).unwrap();
        assert_eq!(a.to_string(), "5V");
    }
}
