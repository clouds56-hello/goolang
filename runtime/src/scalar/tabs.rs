//! Tab stops count Unicode scalars in strings and octets in binary data.

use super::{MAX_BYTES, Result, S, TOO_LARGE};
use memchr::{memchr, memchr_iter, memrchr2};

impl S {
  pub fn expand_tabs(mut self, size: i32) -> Result<Self> {
    if size <= 0 {
      match &mut self {
        S::Str(s) => s.retain(|c| c != '\t'),
        S::Bytes(b) => b.retain(|&x| x != b'\t'),
        _ => return Err("expandtabs requires str or bytes"),
      }
      return if self.size() > MAX_BYTES {
        Err(TOO_LARGE)
      } else {
        Ok(self)
      };
    }

    let (raw, text) = match &self {
      S::Str(s) => (s.as_bytes(), Some(s.as_str())),
      S::Bytes(b) => (b.as_slice(), None),
      _ => return Err("expandtabs requires str or bytes"),
    };
    if raw.len() > MAX_BYTES {
      return Err(TOO_LARGE);
    }
    if memchr(b'\t', raw).is_none() {
      return Ok(self);
    }
    let tabs = || stops(raw, text, size as usize);
    let mut total = raw.len();
    for (_, spaces) in tabs() {
      if spaces - 1 > MAX_BYTES - total {
        return Err(TOO_LARGE);
      }
      total += spaces - 1;
    }

    let mut data = Vec::with_capacity(total);
    let mut start = 0;
    for (at, spaces) in tabs() {
      data.extend_from_slice(&raw[start..at]);
      data.resize(data.len() + spaces, b' ');
      start = at + 1;
    }
    data.extend_from_slice(&raw[start..]);
    if text.is_some() {
      Ok(S::Str(
        String::from_utf8(data).map_err(|_| super::errors::UTF8)?,
      ))
    } else {
      Ok(S::Bytes(data))
    }
  }
}

// Every tab ends on a stop, so only the suffix after the previous
// tab, CR or LF contributes to the next column offset.
fn stops<'a>(
  raw: &'a [u8],
  text: Option<&'a str>,
  size: usize,
) -> impl Iterator<Item = (usize, usize)> + 'a {
  let mut start = 0;
  memchr_iter(b'\t', raw).map(move |at| {
    if let Some(line) = memrchr2(b'\r', b'\n', &raw[start..at]) {
      start += line + 1;
    }
    let columns = text.map_or_else(|| at - start, |s| s[start..at].chars().count());
    start = at + 1;
    (at, size - columns % size)
  })
}
