// Numeric levels are cumulative. A decimal character is also a digit
// and numeric. Some numeric characters are also letters.
pub const LETTER: u8 = 1;
pub const DECIMAL: u8 = 2;
pub const DIGIT: u8 = 4;
pub const NUMERIC: u8 = 8;
pub const PRINTABLE: u8 = 16;
pub const LOWERCASE: u8 = 32;
pub const UPPERCASE: u8 = 64;
pub const TITLECASE: u8 = 128;
pub const CASED: u8 = LOWERCASE | UPPERCASE | TITLECASE;
