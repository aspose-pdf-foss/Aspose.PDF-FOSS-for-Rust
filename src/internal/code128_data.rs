// GENERATED — do not hand-edit. Regenerate with:
//   python3 ~/libfoundry/barcode-oracle/gen_data_rs.py \
//       src/internal/code128_data.rs
//
// Source: the `data_tables.symbols` block of
// `Feedstock/PDF/Spec/code128.yaml`, whose 106 patterns were derived
// from the canonical implementation's drawn output rather than
// transcribed from a secondary source — ISO/IEC 15417 is paywalled.
// See that anchor's provenance note.
//
// The generator refuses to emit unless every pattern is six element
// widths in 1..4 summing to eleven modules, the stop is seven summing
// to thirteen, and values 0..102 plus the two starts are all present.
// Hand-copying 105 rows is exactly the silent corruption B3 guards
// against, so this file is machine-written and that is the point.

// The table ships ahead of its consumer — see the note at the top of
// `code128.rs` — so nothing here is referenced from the lib yet.
#![allow(dead_code)]

/// One symbol character: six element widths in modules, bar first and
/// alternating, always summing to eleven.
pub(super) type Pattern = [u8; 6];

/// Patterns for symbol values 0..=102, indexed by value.
///
/// Values 0..=95 are the code-set-B characters (ASCII 32..=127); in
/// code set C a value of 0..=99 is the two-digit pair of the same
/// number. The rest are function characters the encoder never emits
/// deliberately — they are here because the CHECK CHARACTER can land
/// on any of them.
pub(super) const SYMBOLS: [Pattern; 103] = [
    [2, 1, 2, 2, 2, 2],  //   0 set B ' '
    [2, 2, 2, 1, 2, 2],  //   1 set B '!'
    [2, 2, 2, 2, 2, 1],  //   2 set B '''
    [1, 2, 1, 2, 2, 3],  //   3 set B '#'
    [1, 2, 1, 3, 2, 2],  //   4 set B '$'
    [1, 3, 1, 2, 2, 2],  //   5 set B '%'
    [1, 2, 2, 2, 1, 3],  //   6 set B '&'
    [1, 2, 2, 3, 1, 2],  //   7 set B apostrophe
    [1, 3, 2, 2, 1, 2],  //   8 set B '('
    [2, 2, 1, 2, 1, 3],  //   9 set B ')'
    [2, 2, 1, 3, 1, 2],  //  10 set B '*'
    [2, 3, 1, 2, 1, 2],  //  11 set B '+'
    [1, 1, 2, 2, 3, 2],  //  12 set B ','
    [1, 2, 2, 1, 3, 2],  //  13 set B '-'
    [1, 2, 2, 2, 3, 1],  //  14 set B '.'
    [1, 1, 3, 2, 2, 2],  //  15 set B '/'
    [1, 2, 3, 1, 2, 2],  //  16 set B '0'
    [1, 2, 3, 2, 2, 1],  //  17 set B '1'
    [2, 2, 3, 2, 1, 1],  //  18 set B '2'
    [2, 2, 1, 1, 3, 2],  //  19 set B '3'
    [2, 2, 1, 2, 3, 1],  //  20 set B '4'
    [2, 1, 3, 2, 1, 2],  //  21 set B '5'
    [2, 2, 3, 1, 1, 2],  //  22 set B '6'
    [3, 1, 2, 1, 3, 1],  //  23 set B '7'
    [3, 1, 1, 2, 2, 2],  //  24 set B '8'
    [3, 2, 1, 1, 2, 2],  //  25 set B '9'
    [3, 2, 1, 2, 2, 1],  //  26 set B ':'
    [3, 1, 2, 2, 1, 2],  //  27 set B ';'
    [3, 2, 2, 1, 1, 2],  //  28 set B '<'
    [3, 2, 2, 2, 1, 1],  //  29 set B '='
    [2, 1, 2, 1, 2, 3],  //  30 set B '>'
    [2, 1, 2, 3, 2, 1],  //  31 set B '?'
    [2, 3, 2, 1, 2, 1],  //  32 set B '@'
    [1, 1, 1, 3, 2, 3],  //  33 set B 'A'
    [1, 3, 1, 1, 2, 3],  //  34 set B 'B'
    [1, 3, 1, 3, 2, 1],  //  35 set B 'C'
    [1, 1, 2, 3, 1, 3],  //  36 set B 'D'
    [1, 3, 2, 1, 1, 3],  //  37 set B 'E'
    [1, 3, 2, 3, 1, 1],  //  38 set B 'F'
    [2, 1, 1, 3, 1, 3],  //  39 set B 'G'
    [2, 3, 1, 1, 1, 3],  //  40 set B 'H'
    [2, 3, 1, 3, 1, 1],  //  41 set B 'I'
    [1, 1, 2, 1, 3, 3],  //  42 set B 'J'
    [1, 1, 2, 3, 3, 1],  //  43 set B 'K'
    [1, 3, 2, 1, 3, 1],  //  44 set B 'L'
    [1, 1, 3, 1, 2, 3],  //  45 set B 'M'
    [1, 1, 3, 3, 2, 1],  //  46 set B 'N'
    [1, 3, 3, 1, 2, 1],  //  47 set B 'O'
    [3, 1, 3, 1, 2, 1],  //  48 set B 'P'
    [2, 1, 1, 3, 3, 1],  //  49 set B 'Q'
    [2, 3, 1, 1, 3, 1],  //  50 set B 'R'
    [2, 1, 3, 1, 1, 3],  //  51 set B 'S'
    [2, 1, 3, 3, 1, 1],  //  52 set B 'T'
    [2, 1, 3, 1, 3, 1],  //  53 set B 'U'
    [3, 1, 1, 1, 2, 3],  //  54 set B 'V'
    [3, 1, 1, 3, 2, 1],  //  55 set B 'W'
    [3, 3, 1, 1, 2, 1],  //  56 set B 'X'
    [3, 1, 2, 1, 1, 3],  //  57 set B 'Y'
    [3, 1, 2, 3, 1, 1],  //  58 set B 'Z'
    [3, 3, 2, 1, 1, 1],  //  59 set B '['
    [3, 1, 4, 1, 1, 1],  //  60 set B backslash
    [2, 2, 1, 4, 1, 1],  //  61 set B ']'
    [4, 3, 1, 1, 1, 1],  //  62 set B '^'
    [1, 1, 1, 2, 2, 4],  //  63 set B '_'
    [1, 1, 1, 4, 2, 2],  //  64 set B '`'
    [1, 2, 1, 1, 2, 4],  //  65 set B 'a'
    [1, 2, 1, 4, 2, 1],  //  66 set B 'b'
    [1, 4, 1, 1, 2, 2],  //  67 set B 'c'
    [1, 4, 1, 2, 2, 1],  //  68 set B 'd'
    [1, 1, 2, 2, 1, 4],  //  69 set B 'e'
    [1, 1, 2, 4, 1, 2],  //  70 set B 'f'
    [1, 2, 2, 1, 1, 4],  //  71 set B 'g'
    [1, 2, 2, 4, 1, 1],  //  72 set B 'h'
    [1, 4, 2, 1, 1, 2],  //  73 set B 'i'
    [1, 4, 2, 2, 1, 1],  //  74 set B 'j'
    [2, 4, 1, 2, 1, 1],  //  75 set B 'k'
    [2, 2, 1, 1, 1, 4],  //  76 set B 'l'
    [4, 1, 3, 1, 1, 1],  //  77 set B 'm'
    [2, 4, 1, 1, 1, 2],  //  78 set B 'n'
    [1, 3, 4, 1, 1, 1],  //  79 set B 'o'
    [1, 1, 1, 2, 4, 2],  //  80 set B 'p'
    [1, 2, 1, 1, 4, 2],  //  81 set B 'q'
    [1, 2, 1, 2, 4, 1],  //  82 set B 'r'
    [1, 1, 4, 2, 1, 2],  //  83 set B 's'
    [1, 2, 4, 1, 1, 2],  //  84 set B 't'
    [1, 2, 4, 2, 1, 1],  //  85 set B 'u'
    [4, 1, 1, 2, 1, 2],  //  86 set B 'v'
    [4, 2, 1, 1, 1, 2],  //  87 set B 'w'
    [4, 2, 1, 2, 1, 1],  //  88 set B 'x'
    [2, 1, 2, 1, 4, 1],  //  89 set B 'y'
    [2, 1, 4, 1, 2, 1],  //  90 set B 'z'
    [4, 1, 2, 1, 2, 1],  //  91 set B '{'
    [1, 1, 1, 1, 4, 3],  //  92 set B '|'
    [1, 1, 1, 3, 4, 1],  //  93 set B '}'
    [1, 3, 1, 1, 4, 1],  //  94 set B '~'
    [1, 1, 4, 1, 1, 3],  //  95 set B DEL
    [1, 1, 4, 3, 1, 1],  //  96 FNC3
    [4, 1, 1, 1, 1, 3],  //  97 FNC2
    [4, 1, 1, 3, 1, 1],  //  98 SHIFT
    [1, 1, 3, 1, 4, 1],  //  99 CODE_C
    [1, 1, 4, 1, 3, 1],  // 100 CODE_B
    [3, 1, 1, 1, 4, 1],  // 101 CODE_A
    [4, 1, 1, 1, 3, 1],  // 102 FNC1
];

/// The start character for code set B (symbol value 104).
pub(super) const START_B: Pattern = [2, 1, 1, 2, 1, 4];

/// The start character for code set C (symbol value 105).
pub(super) const START_C: Pattern = [2, 1, 1, 2, 3, 2];

/// The stop character — SEVEN elements and thirteen modules, the only
/// character in the symbology that is not six and eleven.
pub(super) const STOP: [u8; 7] = [2, 3, 3, 1, 1, 1, 2];

