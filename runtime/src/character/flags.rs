// Numeric levels are cumulative. A decimal character is also a digit
// and numeric. Some numeric characters are also letters.
pub const LETTER: u16 = 1;
pub const DECIMAL: u16 = 2;
pub const DIGIT: u16 = 4;
pub const NUMERIC: u16 = 8;
pub const PRINTABLE: u16 = 16;
pub const LOWERCASE: u16 = 32;
pub const UPPERCASE: u16 = 64;
pub const TITLECASE: u16 = 128;
pub const IDENT_START: u16 = 256;
pub const IDENT_CONTINUE: u16 = 512;
// Store flags below the 21-bit code point in one packed word.
#[cfg(any(not(target_arch = "wasm32"), feature = "unicode"))]
pub const FLAG_BITS: u32 = 10;

pub const CASED: u16 = LOWERCASE | UPPERCASE | TITLECASE;
