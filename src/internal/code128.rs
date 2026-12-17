//! Code 128 symbol encoder — `Feedstock/PDF/Spec/code128.yaml` merged
//! with `Feedstock/PDF/Spec/targets/rust/code128.yaml`. Strategy lock:
//! from_scratch, std-only.
//!
//! A character string in, element widths out:
//!
//! ```text
//! encode("1234567890")
//!   -> [2,1,1,2,3,2, 1,1,2,2,3,2, ... , 2,3,3,1,1,1,2]
//!      \__START C__/ \__pair 12__/       \___STOP____/
//! ```
//!
//! Each element is a width in MODULES, bar first, alternating bar and
//! space, never zero. With `n` data-and-switch symbols the list has
//! `6 * n + 19` entries and sums to `11 * n + 35` modules — the start
//! and check characters are six elements each and the stop is seven.
//! Those two formulas localise a wrong body: a bad count means the
//! emit loop, a bad sum with a right count means the table.
//!
//! Only code sets B and C are produced. Set B carries one character per
//! symbol; set C packs a pair of digits into one, the symbol's value
//! being the pair read as a number. Code set A, the function characters
//! and SHIFT are not emitted — see the anchor for what that costs,
//! which is control characters the canonical does accept.
//!
//! The patterns live in [`code128_data`](super::code128_data), which is
//! generated from the anchor rather than hand-copied.
//!
//! NOTHING IN THE LIB CALLS THIS YET, which is why the module carries a
//! blanket `dead_code` allow. The one canonical member that would —
//! `TextBoxField::add_barcode` — has to DRAW the symbol into a
//! widget's `/AP /N` appearance stream, and this crate deliberately
//! has no appearance generator for form fields: `acroform_io` writes
//! `/NeedAppearances true` and lets the viewer draw. A viewer cannot
//! draw a barcode from a text field's `/V`, since nothing in the PDF
//! field model says "render this as Code 128" — which is exactly why
//! the canonical draws it itself. So the encoder ships ahead of its
//! consumer, frozen by its own gate, and the drawing is a separate
//! decision. The gate driver at `tests/internal/code128_test.rs`
//! exercises every line of it.

#![allow(dead_code)]

use super::code128_data::{Pattern, SYMBOLS, START_B, START_C, STOP};

/// Symbol value of the set-C switch character — takes the encoder into
/// set C from set B.
const CODE_C: u8 = 99;
/// Symbol value of the set-B switch character — takes the encoder back
/// into set B from set C.
const CODE_B: u8 = 100;
/// Symbol value of the set-B start character.
const START_B_VALUE: u8 = 104;
/// Symbol value of the set-C start character.
const START_C_VALUE: u8 = 105;

/// Two or more LEADING digits start the symbol in code set C.
const START_IN_C_FROM: usize = 2;
/// FOUR or more consecutive digits are needed to switch INTO set C
/// mid-string — a switch costs a symbol of its own, so it does not pay
/// for itself below four. The two thresholds genuinely differ; one
/// value for both still produces a scannable barcode carrying the
/// right data, which is what makes the mistake hard to see.
const SWITCH_TO_C_FROM: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Error {
    /// A character outside ASCII 32..=127, which neither produced code
    /// set can carry. The canonical accepts code points below 32 by
    /// reaching for a function character this encoder does not emit, so
    /// rejecting them is a deliberate narrowing rather than a shared
    /// limit — the anchor records it as a declared divergence.
    UnsupportedCharacter(char),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::UnsupportedCharacter(c) => write!(
                f,
                "code128: U+{:04X} cannot be encoded in code set B or C",
                *c as u32
            ),
        }
    }
}

impl std::error::Error for Error {}

/// The symbol values `encode` emits: the start value, then the data and
/// switch symbols, then the check character. The stop is not a value
/// and is not included.
///
/// Exposed separately from [`encode`] so a failure says which rule
/// broke — the subset choice and the checksum are visible here, while
/// `encode` can only report a long mismatched element list.
pub(crate) fn symbol_values(data: &str) -> Result<Vec<u8>, Error> {
    let chars: Vec<char> = data.chars().collect();
    for &c in &chars {
        if !(' '..='\u{7f}').contains(&c) {
            return Err(Error::UnsupportedCharacter(c));
        }
    }

    // How many ASCII digits run from `i`.
    let digits_at = |i: usize| chars[i..].iter().take_while(|c| c.is_ascii_digit()).count();

    let mut in_c = digits_at(0) >= START_IN_C_FROM;
    let start = if in_c { START_C_VALUE } else { START_B_VALUE };

    let mut body: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if in_c {
            if digits_at(i) >= 2 {
                // The value IS the pair read as a number, and that is
                // what the checksum weights — not the two characters'
                // set-B values.
                let tens = chars[i] as u8 - b'0';
                let units = chars[i + 1] as u8 - b'0';
                body.push(tens * 10 + units);
                i += 2;
            } else {
                body.push(CODE_B);
                in_c = false;
            }
        } else if digits_at(i) >= SWITCH_TO_C_FROM {
            body.push(CODE_C);
            in_c = true;
        } else {
            body.push(chars[i] as u8 - b' ');
            i += 1;
        }
    }

    // Weighted sum modulo 103: the start value unweighted, then the
    // data and switch symbols weighted by their one-based position. The
    // check character itself and the stop take no part.
    let mut sum = start as u32;
    for (index, value) in body.iter().enumerate() {
        sum += (index as u32 + 1) * *value as u32;
    }
    let check = (sum % 103) as u8;

    let mut out = Vec::with_capacity(body.len() + 2);
    out.push(start);
    out.extend_from_slice(&body);
    out.push(check);
    Ok(out)
}

/// Encode `data` as Code 128, returning element widths in modules.
///
/// Bar first, alternating bar and space, never zero. Quiet zones are
/// the caller's business. The empty string is valid: 19 elements, 35
/// modules.
pub(crate) fn encode(data: &str) -> Result<Vec<u8>, Error> {
    let values = symbol_values(data)?;
    let mut out: Vec<u8> = Vec::with_capacity(values.len() * 6 + 7);
    for (index, value) in values.iter().enumerate() {
        out.extend_from_slice(&pattern_of(*value, index == 0));
    }
    out.extend_from_slice(&STOP);
    Ok(out)
}

/// The six-element pattern for a symbol value. The two start characters
/// sit outside the indexed table, so the first symbol is looked up
/// separately.
fn pattern_of(value: u8, is_start: bool) -> Pattern {
    if is_start {
        return if value == START_C_VALUE { START_C } else { START_B };
    }
    SYMBOLS[value as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `n` data-and-switch symbols give `6n + 19` elements and
    /// `11n + 35` modules. Asserted on every case below, because the
    /// pair localises a wrong body.
    fn check_shape(data: &str) -> Vec<u8> {
        let values = symbol_values(data).expect("encodes");
        let elements = encode(data).expect("encodes");
        let n = values.len() - 2;
        assert_eq!(elements.len(), 6 * n + 19, "element count for {data:?}");
        assert_eq!(
            elements.iter().map(|e| *e as usize).sum::<usize>(),
            11 * n + 35,
            "module sum for {data:?}"
        );
        for group in elements[..elements.len() - 7].chunks(6) {
            assert_eq!(group.iter().map(|e| *e as usize).sum::<usize>(), 11, "{data:?}");
        }
        assert_eq!(&elements[elements.len() - 7..], &STOP, "stop for {data:?}");
        assert!(elements.iter().all(|e| (1..=4).contains(e)), "widths for {data:?}");
        elements
    }

    #[test]
    fn the_empty_string_is_start_check_stop() {
        let elements = check_shape("");
        assert_eq!(elements.len(), 19);
        assert_eq!(symbol_values("").unwrap(), vec![104, 1]);
    }

    #[test]
    fn every_shape_invariant_holds_across_the_input_families() {
        for data in [
            "", "1", "12", "123", "12345", "1234567890", "1234567890123456",
            "AB", "AB123", "AB1234", "12A", "1A", "12A345", "Hello, World!",
            "0A6B8C9", "A\u{7f}B", "}!", "~!", "}\"", "~#",
        ] {
            check_shape(data);
        }
    }

    #[test]
    fn two_leading_digits_start_in_set_c_but_one_does_not() {
        assert_eq!(symbol_values("12A").unwrap()[0], START_C_VALUE);
        assert_eq!(symbol_values("1A").unwrap()[0], START_B_VALUE);
    }

    #[test]
    fn four_digits_switch_into_set_c_mid_string_but_three_do_not() {
        // The adjacent pair that pins the second threshold.
        assert_eq!(symbol_values("AB1234").unwrap(), vec![104, 33, 34, CODE_C, 12, 34, 102]);
        assert_eq!(symbol_values("AB123").unwrap(), vec![104, 33, 34, 17, 18, 19, 11]);
    }

    #[test]
    fn leaving_set_c_needs_only_fewer_than_two_digits_left() {
        assert_eq!(symbol_values("12345").unwrap(), vec![105, 12, 34, CODE_B, 21, 54]);
    }

    #[test]
    fn a_set_c_symbol_value_is_the_digit_pair_as_a_number() {
        let values = symbol_values("1234567890").unwrap();
        assert_eq!(values, vec![105, 12, 34, 56, 78, 90, 85]);
        // The checksum weights the PAIR values 12, 34, 56, 78, 90 by
        // their one-based position — not the ten individual digits.
        let pairs: [u32; 5] = [12, 34, 56, 78, 90];
        let weighted: u32 =
            pairs.iter().enumerate().map(|(i, v)| (i as u32 + 1) * v).sum();
        assert_eq!(*values.last().unwrap() as u32, (105 + weighted) % 103);
    }

    #[test]
    fn the_check_character_can_be_a_function_value() {
        // "AB" checks to 102, which is not a code-set-B character. A
        // table covering only the 95 printable ones cannot look it up.
        let values = symbol_values("AB").unwrap();
        assert_eq!(values, vec![104, 33, 34, 102]);
        // And it must still resolve to a real pattern.
        let elements = encode("AB").unwrap();
        assert_eq!(elements.len(), 31);
    }

    #[test]
    fn ascii_127_is_an_ordinary_set_b_character() {
        assert_eq!(symbol_values("A\u{7f}B").unwrap(), vec![104, 33, 95, 34, 17]);
    }

    #[test]
    fn a_control_character_is_rejected() {
        // The canonical accepts this by reaching for a function
        // character; v1 does not emit one, so it refuses. Declared
        // divergence, not a shared limit.
        assert_eq!(
            symbol_values("A\u{1f}B"),
            Err(Error::UnsupportedCharacter('\u{1f}'))
        );
    }

    #[test]
    fn a_character_above_ascii_is_rejected() {
        assert_eq!(symbol_values("caf\u{e9}"), Err(Error::UnsupportedCharacter('é')));
        assert_eq!(encode("\u{1f600}"), Err(Error::UnsupportedCharacter('\u{1f600}')));
    }

    #[test]
    fn the_table_covers_every_value_the_encoder_can_reach() {
        // Every set-B character must resolve, and so must every value a
        // check character can land on.
        for value in 0u8..=102 {
            let p = SYMBOLS[value as usize];
            assert_eq!(p.iter().map(|e| *e as usize).sum::<usize>(), 11, "value {value}");
        }
    }
}
