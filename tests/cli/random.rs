use super::files::file_hosts;
use std::fmt::Write;

// Use machine-word wrapping arithmetic independent of Goo's int operations.
fn draw(state: &mut u64) -> u64 {
  *state = state.wrapping_add(0x9e3779b97f4a7c15);
  let mut x = *state;
  x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
  x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
  x ^ (x >> 31)
}

#[test]
fn seeded_samples_match_fixed_width_words_and_positions() {
  let mut expected = String::new();
  let bounds = [1, 2, 3, 65537, 1073741825, 1234567890, i32::MAX as u64];
  for i in 0..512u64 {
    let mut state = i.wrapping_mul(0xf13fc535dbfbf1ab).wrapping_sub(256);
    let word = draw(&mut state);
    let bits = draw(&mut state) >> 11;
    let upper = bounds[i as usize % bounds.len()];
    let index = loop {
      let v = draw(&mut state) >> 33;
      if v < (1 << 31) / upper * upper {
        break v % upper;
      }
    };
    let accepted = state;
    let mut keyed: Vec<_> = (0..i % 41).map(|j| (draw(&mut state), j)).collect();
    keyed.sort_unstable();
    let order: Vec<_> = keyed.into_iter().map(|(_, j)| j).collect();
    writeln!(
      expected,
      "{word} {bits} {index} {accepted} {order:?} {state}"
    )
    .unwrap();
  }
  file_hosts(
    r#"
    use std::random::Random;

    fn main() {
      let bounds = [1, 2, 3, 65537, 1073741825, 1234567890, 2147483647];
      for i in 0..512 {
        let rng = Random::new(i * 0xf13fc535dbfbf1abn - 256);
        let (word, first) = rng.next_u64();
        let (fraction, second) = first.random();
        let bound = bounds[i % bounds.len()];
        let Option::Some((index, rest)) = second.randbelow(bound) else { assert(false); return; };
        let (order, after) = rest.shuffled([j for j in range(i % 41)]);
        assert(after.advance(-int(order.len())) == rest);
        assert(fraction >= 0.0 && fraction < 1.0);
        let bits = int(fraction * 9007199254740992.0);
        println(word, bits, index, rest.state, order, after.state);
      }
    }
    "#,
    &[],
    |_| {},
    &expected,
  );
}

#[test]
fn jumps_reduce_offsets_before_the_integer_limit() {
  file_hosts(
    r#"
    use std::env::arg;
    use std::random::Random;

    fn main() {
      let high = 1n << int(arg(0).unwrap_or("0"));
      let rng = Random::new(27);
      assert(Random::new(high) == Random::new(0));
      assert(rng.advance(high) == rng);
      assert(rng.advance(-high + 3) == rng.advance(3));
      let max = high + (high - 1);
      assert(Random { state: max }.advance(1) == Random::new(-1).advance(1));
    }
    "#,
    &[&(goo_runtime::MAX_SCALAR_BYTES * 8 - 1).to_string()],
    |_| {},
    "",
  );
}

#[test]
fn shuffled_shard_paths_have_a_reproducible_split() {
  let source = include_str!("../../examples/split_shards.goo");
  file_hosts(
    source,
    &["海", "d", "b", "a", "c\""],
    |_| {},
    "{\"seed\":42,\"train\":[\"海\",\"b\",\"c\\\"\",\"d\"],\"validation\":[\"a\"]}\n",
  );
  file_hosts(source, &["a", "a"], |_| {}, "Duplicate shard name\n");
}

#[test]
fn seeded_random_guide() {
  let guide = include_str!("../../rfcs/0163-seeded-random.md");
  let section = |fence| {
    guide
      .split_once(fence)
      .unwrap()
      .1
      .split_once("```")
      .unwrap()
      .0
  };
  file_hosts(section("```rust\n"), &[], |_| {}, section("```text\n"));
}
