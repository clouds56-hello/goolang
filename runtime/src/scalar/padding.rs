//! Text widths count Unicode scalars. Allocation limits count UTF-8 bytes.

use super::{MAX_BYTES, Result, S, TOO_LARGE, TextMethod};

impl S {
  pub fn padded(self, method: TextMethod, width: i32, fill: Option<Self>) -> Result<Self> {
    use TextMethod::*;
    let (raw, units, text) = match &self {
      S::Str(s) => (s.as_bytes(), s.chars().count(), true),
      S::Bytes(b) => (b.as_slice(), b.len(), false),
      _ => return Err("padding requires str or bytes"),
    };
    let fill: &[u8] = match (method, &fill) {
      (ZFill, None) => b"0",
      (ZFill, _) => return Err("zfill takes no fill argument"),
      (LJust | RJust | Center, None) => b" ",
      (LJust | RJust | Center, Some(S::Str(s))) if text && s.chars().count() == 1 => s.as_bytes(),
      (LJust | RJust | Center, Some(S::Bytes(b))) if !text && b.len() == 1 => b,
      _ if !method.padding() => return Err("expected a padding method"),
      _ if text => return Err("fill must be one Unicode scalar"),
      _ => return Err("fill must be one byte"),
    };
    let width = width.max(0) as usize;
    let gap = width.saturating_sub(units);
    if raw.len() > MAX_BYTES || gap > (MAX_BYTES - raw.len()) / fill.len() {
      return Err(TOO_LARGE);
    }
    if gap == 0 {
      return Ok(self);
    }
    let left = match method {
      LJust => 0,
      RJust | ZFill => gap,
      // For an odd gap, place the extra unit on the left at odd widths.
      Center => gap / 2 + (gap & width & 1),
      _ => unreachable!(),
    };
    let prefix = usize::from(method == ZFill && matches!(raw.first(), Some(b'+' | b'-')));
    let mut data = Vec::with_capacity(raw.len() + gap * fill.len());
    data.extend_from_slice(&raw[..prefix]);
    repeat(&mut data, fill, left);
    data.extend_from_slice(&raw[prefix..]);
    repeat(&mut data, fill, gap - left);
    if text {
      Ok(S::Str(
        String::from_utf8(data).map_err(|_| super::errors::UTF8)?,
      ))
    } else {
      Ok(S::Bytes(data))
    }
  }
}

fn repeat(data: &mut Vec<u8>, fill: &[u8], n: usize) {
  if n == 0 {
    return;
  }
  if fill.len() == 1 {
    data.resize(data.len() + n, fill[0]);
    return;
  }
  let start = data.len();
  let end = start + n * fill.len();
  data.extend_from_slice(fill);
  while data.len() < end {
    let next = (end - data.len()).min(data.len() - start);
    data.extend_from_within(start..start + next);
  }
}
