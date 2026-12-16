//! Compile once per case. Both external runtimes must agree with the oracle.

use goolang::{Package, python, wasm};
use std::{
    fs,
    process::{Command, Output},
};
use tempfile::tempdir;

fn run(source: &str) -> [Output; 2] {
    let pkg = Package::single(source);
    let program = pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
    let temp = tempdir().unwrap();
    let pyc = temp.path().join("run.pyc");
    let binary = temp.path().join("run.wasm");
    let bytes = wasm::emit(&program);
    wasmparser::Validator::new().validate_all(&bytes).unwrap();
    fs::write(&binary, bytes).unwrap();
    fs::write(&pyc, python::emit(&program).unwrap()).unwrap();
    [
        Command::new(python::interpreter())
            .args(["-I", "-S"])
            .arg(pyc)
            .output()
            .unwrap(),
        Command::new("bun")
            .args(["-e", include_str!("../src/wasm/run.js")])
            .arg(binary)
            .output()
            .unwrap(),
    ]
}

fn expect(src: &str, expected: &str) {
    for (name, output) in ["CPython", "Wasm"].into_iter().zip(run(src)) {
        assert!(
            output.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            expected,
            "{name}"
        );
    }
}

#[test]
fn tail_recursion_preserves_arguments_and_uses_bounded_stack() {
    expect(
        "
        fn even(n: i32) -> bool { n == 0 || odd(n - 1) }
        fn odd(n: i32) -> bool { n != 0 && even(n - 1) }
        fn rotate(a: i32, b: i32, n: i32) -> i32 {
            if n == 0 { return a; }
            rotate(b, a, n - 1)
        }
        fn total(n: i32, sum: i32) -> i32 {
            if n == 0 { sum } else { total(n - 1, sum + n) }
        }
        fn fact(n: i32) -> i32 { if n == 0 { 1 } else { n * fact(n - 1) } }
        fn main() {
            println(even(500000), odd(500001), odd(500000), even(500001));
            println(rotate(4, 7, 30001), total(5000, 0), fact(6));
        }
    ",
        "true true false false\n7 12502500 720\n",
    );
}

#[test]
fn evaluation_order_and_short_circuiting() {
    expect(
        r#"
        struct Pair { a: i32, b: i32 }
        fn note(x: i32) -> i32 { print(x); x }
        fn combine(a: i32, b: i32) -> i32 { 10 * a + b }
        fn main() {
            println(note(1) |> combine(note(2)));
            let p = Pair { b: note(3), a: note(4) };
            println(p.a, p.b);
            let mut x = 1;
            let y = (x, { x += 1; x });
            let f = (n: i32) => n + x;
            x += 1;
            println(y.0, y.1, f(4), x);
            assert(false || true);
            assert(!(false && 1 / 0 > 1));
            assert(true || 1 / 0 == 0);
            assert([1, 0].any(d => 1 / d == 1));
            assert(![1, 0].all(d => 1 / d == 0));
            let fs = [1,2,3].map(k => (p: i32) => p + k);
            println(fs[0](4), fs[2](4));
        }
    "#,
        "1212\n344 3\n1 2 6 3\n5 7\n",
    );
}

#[test]
fn loop_boundaries_and_nested_branches() {
    expect(
        "
        fn main() {
            let mut count = 0;
            for i in 2147483646..=2147483647 { count += 1; continue; }
            for i in 4..4 { count += 1000; }
            for i in 5..=4 { count += 1000; }
            for i in 0..5 {
                if i == 2 { continue; }
                let mut n = 0;
                while true {
                    n += 1;
                    if n == 2 { continue; }
                    if n > 3 { break; }
                    count += i;
                }
            }
            let empty: [i32] = [];
            println(count, empty.sum(), empty.all(i => false), empty.any(i => true));
        }
    ",
        "18 0 true false\n",
    );
}

#[test]
fn strings_cover_all_utf8_widths_and_embedded_zeroes() {
    expect(
        r#"
        fn main() {
            let s = "a\0é星\u{1f431}";
            println(s.len(), s[0], s[1], s[2], s[3], s[4]);
            let mut out = "";
            for c in s { out += c; }
            println(s == out, s != out + "!", "".len(), str(-2147483648) + "!");
            println("\\\n\t\"");
        }
    "#,
        "5 a \0 é 星 🐱\ntrue true 0 -2147483648!\n\\\n\t\"\n",
    );
}

#[test]
fn nested_data_and_dispatch() {
    expect(
        r#"
        enum Chain { End, More(i32, Chain) }
        fn sum_nodes(xs: Chain) -> i32 {
            match xs {
                Chain::End => 0,
                Chain::More(n, next) => n + sum_nodes(next),
            }
        }
        type Input = i32 | str;
        multi fn f(x: Input) -> i32 { if x is i32 { x + 100 } else { x.len() } }
        multi fn f(x: i32) -> i32 { x + 1 }
        fn main() {
            let xs = Chain::More(7, Chain::More(8, Chain::End));
            let value: Input = 4;
            println(sum_nodes(xs), f(value), f(4), f("hi"));
            let words: [Input] = [0, "ok", 7];
            let texts = words.map(x => match x {
                n: i32 if n == 0 => "zero",
                n: i32 => str(n),
                s: str => s,
            });
            println(texts[0], texts[1], texts[2]);
        }
    "#,
        "15 104 5 2\nzero ok 7\n",
    );
}

#[test]
fn bounds_arithmetic_and_assertion_traps() {
    for bad in [
        "1 / 0",
        "2 % 0",
        "-2147483648 / -1",
        "[1][-1]",
        "[1][1]",
        "\"é\"[1]",
        "assert(false)",
    ] {
        let src = format!("fn main() {{ {bad}; println(42); }}");
        for output in run(&src) {
            assert!(!output.status.success(), "{bad} should fail");
            assert!(output.stdout.is_empty(), "{bad} continued after failure");
        }
    }
}

#[test]
fn generated_signed_arithmetic_matches_a_rust_oracle() {
    use std::fmt::Write;
    let mut source = String::from(
        "
        fn sample(a: i32, b: i32) {
            println(a + b, a - b, a * b, -a, ~a, a / b, a % b, a & b,
                    a | b, a ^ b, a << b, a >> b, a < b, a >= b, a == b, a != b);
        }
        fn main() {
    ",
    );
    let mut seed = 0x2345abcdu32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as i32
    };
    let fixed = [
        i32::MIN,
        -2147483647,
        -100,
        -32,
        -7,
        -1,
        0,
        1,
        2,
        31,
        32,
        i32::MAX,
    ];
    let mut expected = String::new();
    for (a, b) in fixed
        .iter()
        .flat_map(|&x| fixed.iter().map(move |&y| (x, y)))
        .chain((0..256).map(|_| (next(), next())))
    {
        if b == 0 || (a == i32::MIN && b == -1) {
            continue;
        }
        writeln!(source, "sample({a}, {b});").unwrap();
        writeln!(
            expected,
            "{} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {}",
            a.wrapping_add(b),
            a.wrapping_sub(b),
            a.wrapping_mul(b),
            a.wrapping_neg(),
            !a,
            a / b,
            a % b,
            a & b,
            a | b,
            a ^ b,
            a.wrapping_shl(b as u32),
            a.wrapping_shr(b as u32),
            a < b,
            a >= b,
            a == b,
            a != b
        )
        .unwrap();
    }
    source.push('}');
    expect(&source, &expected);
}

#[test]
fn generic_data_and_typed_failures() {
    expect(
        r#"
        enum Tree<T> { Leaf(T), Branch(Tree<T>, Tree<T>) }
        fn first<T>(root: Tree<T>) -> T {
            match root {
                Tree::Leaf(item) => item,
                Tree::Branch(left, _) => first(left),
            }
        }
        fn find(xs: [str], i: i32) -> Option<str> {
            let word = xs.get(i)?;
            word.get(1)
        }
        fn show(x: Option<str>) -> str {
            match x { Option::Some(s) => s, Option::None => "-" }
        }
        fn reciprocal(n: i32) -> Result<i32, str> {
            if n == 0 { Result::Err("zero") } else { Result::Ok(100 / n) }
        }
        fn describe(n: i32) -> Result<str, str> {
            let x = reciprocal(n)?;
            print("ok ");
            Result::Ok(str(x))
        }
        fn main() {
            let tree = Tree::Branch(Tree::Leaf("left"), Tree::Leaf("right"));
            println(first(tree));
            let xs = ["猫🐟", "a"];
            println(show(find(xs, 0)), show(find(xs, 1)), show(find(xs, -1)), show(find(xs, 2)));
            for n in [0, 10] {
                match describe(n) {
                    Result::Ok(s) => println(s),
                    Result::Err(e) => println("error", e),
                }
            }
        }
    "#,
        "left\n🐟 - - -\nerror zero\nok 10\n",
    );
}

#[test]
fn deep_loops_work_beyond_the_python_static_block_limit() {
    let mut source = "fn main() { let mut sum = 0;".to_owned();
    source.push_str(&"while true { ".repeat(25));
    source.push_str("for i in 0..6 { if i == 2 { continue; } sum += i; }");
    source.push_str(&"sum += 1; break; }".repeat(25));
    source.push_str("println(sum); }");
    expect(&source, "38\n");
}

#[test]
fn scalar_cursors_advance_across_utf8_widths_and_continue() {
  expect(r#"
    fn main() {
      let s = "a🐈ß海";
      let mut result = "";
      for ch in s {
        if ch == "🐈" { continue; }
        result += ch;
      }
      println(result, s.map(ch => ch.len()).sum(), s.filter(ch => ch != "a")[2]);
    }
  "#, "aß海 4 海\n");
}
