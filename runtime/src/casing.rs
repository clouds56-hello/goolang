//! Locale-independent Unicode 16.0 mappings for both targets. The context
//! of a final sigma always comes from the original input.

use crate::MAX_SCALAR_BYTES;

pub struct Mapping {
  runs: &'static [(u32, u32, u32, i32)],
  pub expansions: &'static [(char, &'static str)],
}

include!(concat!(env!("OUT_DIR"), "/casing.rs"));

impl Mapping {
  #[cfg(not(target_arch = "wasm32"))]
  pub fn simple(&self) -> impl Iterator<Item = (char, char)> + '_ {
    self.runs.iter().flat_map(|&(start, end, step, delta)| {
      (start..=end).step_by(step as usize).map(move |n| {
        (
          char::from_u32(n).unwrap(),
          char::from_u32(n.wrapping_add_signed(delta)).unwrap(),
        )
      })
    })
  }

  fn append(&self, output: &mut String, ch: char) {
    let n = u32::from(ch);
    let index = self.runs.partition_point(|&(_, end, _, _)| end < n);
    if let Some(&(start, _, step, delta)) = self.runs.get(index)
      && n >= start
      && (n - start).is_multiple_of(step)
    {
      output.push(char::from_u32(n.wrapping_add_signed(delta)).unwrap());
    } else if let Ok(i) = self.expansions.binary_search_by_key(&ch, |&(c, _)| c) {
      output.push_str(self.expansions[i].1);
    } else {
      output.push(ch);
    }
  }
}

fn contains(ranges: &[(char, char)], ch: char) -> bool {
  let i = ranges.partition_point(|&(_, end)| end < ch);
  ranges.get(i).is_some_and(|&(start, _)| start <= ch)
}

fn next_cased(mut chars: impl Iterator<Item = char>) -> bool {
  chars
    .find(|&ch| !contains(IGNORABLE, ch))
    .is_some_and(|ch| contains(CASED, ch))
}

pub(crate) fn convert(mut text: String, upper: bool) -> Option<String> {
  if text.is_ascii() {
    if upper {
      text.make_ascii_uppercase();
    } else {
      text.make_ascii_lowercase();
    }
    return Some(text);
  }

  let mapping = if upper { &UPPER } else { &LOWER };
  let mut out = String::with_capacity(text.len().min(MAX_SCALAR_BYTES));
  for (i, ch) in text.char_indices() {
    if ch.is_ascii() {
      out.push(if upper {
        ch.to_ascii_uppercase()
      } else {
        ch.to_ascii_lowercase()
      });
    } else if !upper
      && ch == 'Σ'
      && next_cased(text[..i].chars().rev())
      && !next_cased(text[i + ch.len_utf8()..].chars())
    {
      out.push('ς');
    } else {
      mapping.append(&mut out, ch);
    }
    if out.len() > MAX_SCALAR_BYTES {
      return None;
    }
  }
  Some(out)
}
