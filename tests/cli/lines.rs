use super::{files::file_hosts, *};
use std::io::{Seek, SeekFrom, Write};

#[test]
fn token_preview_stops_before_later_errors() {
  file_hosts(
    include_str!("../../examples/token_prefix.goo"),
    &["mixed", "bad", "short", "missing"],
    |root| {
      let mut bytes = "abcd\r\n\r\néabcd\n海xyz\n".as_bytes().to_vec();
      bytes.push(0xff);
      fs::write(root.join("mixed"), bytes).unwrap();
      fs::write(root.join("bad"), b"part\r\n\xff").unwrap();
      fs::write(root.join("short"), b"A\rB\r\nC").unwrap();
    },
    concat!(
      "mixed Result::Ok([97, 98, 99, 100, 10, 10, 195, 169, 97, 98, 99, 100, 10, 230, 181, 183])\n",
      "bad Result::Err(IoError::InvalidUtf8)\n",
      "short Result::Ok([65, 10, 66, 10, 67, 10])\n",
      "missing Result::Err(IoError::NotFound)\n",
    ),
  );
}

#[test]
fn streaming_text_and_json_preserve_record_boundaries() {
  file_hosts(
    include_str!("../fixtures/lines.goo"),
    &[],
    |root| {
      let mut bytes = "\u{feff}波\0\r".as_bytes().to_vec();
      bytes.extend_from_slice(b"\xff\n");
      bytes.extend_from_slice("a\u{2028}b\n".as_bytes());
      bytes.extend_from_slice(b"\xe4\xb8");
      fs::write(root.join("bytes"), bytes).unwrap();
      let edge = "x".repeat(65535) + "\r\n" + &"y".repeat(65534) + "🌊\n\n" + &"z".repeat(131072);
      write(root, "edge", &edge);
      let mut docs = b"null\n\r\n[1, ]\r\xc0\n".to_vec();
      docs.extend_from_slice("\"line\\ninside\u{2028}text\"\n100".as_bytes());
      fs::write(root.join("docs"), docs).unwrap();
    },
    "",
  );
}

#[test]
fn streaming_line_limit_excludes_the_delimiter_and_stops_on_overflow() {
  file_hosts(
    r#"
    use std::fs::{read_lines, MAX_READ, IoError};

    fn main() {
      let sizes = read_lines("limits").map(row => row.map(text => text.len()));
      assert([n for n in sizes] == [
        Result::Ok(MAX_READ), Result::Ok(1), Result::Err(IoError::TooLarge),
      ]);
    }
    "#,
    &[],
    |root| {
      let mut file = fs::File::create(root.join("limits")).unwrap();
      let n = goo_runtime::MAX_SCALAR_BYTES as i64;
      file.seek(SeekFrom::Current(n)).unwrap();
      file.write_all(b"\r\nx\n").unwrap();
      file.seek(SeekFrom::Current(n + 1)).unwrap();
      file.write_all(b"\nmore\n").unwrap();
    },
    "",
  );
}

#[test]
fn streaming_lines_match_whole_text_newline_conversion() {
  let mut state = 161u32;
  let mut input = String::new();
  let pieces = [
    "a", "\n", "🌊", "\r", "z", "\r\n", "\0", "春", "ñ", "\u{2028}", "\t", " ",
  ];
  for _ in 0..48000 {
    state = state.wrapping_mul(1664525).wrapping_add(1013904223);
    input.push_str(pieces[(state as usize >> 16) % pieces.len()]);
  }
  assert!(input.len() > 65536);
  let expected = input.replace("\r\n", "\n").replace('\r', "\n");
  let mut bytes = 0;
  let mut lines = 0;
  let mut output = String::new();
  for line in expected.split_terminator('\n') {
    lines += 1;
    bytes += line.len();
    output.push_str(line);
    output.push('\n');
  }
  output.push_str(&format!("{lines} {bytes}\n"));
  file_hosts(
    r#"
    use std::fs::read_lines;

    fn main() {
      let mut lines = 0;
      let mut size = 0;
      for row in read_lines("input") {
        assert(row.is_ok());
        let line = row.unwrap_or("");
        lines += 1;
        size += line.encode().len();
        println(line);
      }
      println(lines, size);
    }
    "#,
    &[],
    |root| write(root, "input", &input),
    &output,
  );
}

#[test]
fn streaming_lines_rfc_guide() {
  let guide = include_str!("../../rfcs/0161-streaming-lines.md");
  let mut text = guide.split("```text\n").skip(1);
  let mut section = || text.next().unwrap().split_once("```").unwrap().0;
  let input = section();
  let expected = section();
  let source = guide
    .split_once("```rust\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  file_hosts(
    source,
    &["records"],
    |root| write(root, "records", input),
    expected,
  );
}

#[test]
fn jsonl_stats_rejects_invalid_rows_and_keeps_counting() {
  file_hosts(
    include_str!("../../examples/jsonl_stats.goo"),
    &["missing", "train.jsonl", "empty"],
    |root| {
      let mut input = "{\"text\":\"🌊\\n\"}\n[1,]\n{}\r{\"text\":0}\r\n"
        .as_bytes()
        .to_vec();
      input.extend_from_slice(b"\xff\n{\"text\":\"end\"}");
      fs::write(root.join("train.jsonl"), input).unwrap();
      write(root, "empty", "");
    },
    concat!(
      "missing\nIoError::NotFound\n",
      "train.jsonl\nline 2 JsonError::InvalidSyntax(3)\n",
      "line 3 expected a string field named text\n",
      "line 4 expected a string field named text\n",
      "line 5 JsonError::Io(IoError::InvalidUtf8)\n",
      "valid=2 rejected=4 text_bytes=8\n",
      "empty\nvalid=0 rejected=0 text_bytes=0\n",
    ),
  );
}

#[test]
fn streaming_lines_library_guide() {
  let source = include_str!("../../docs/standard_library.md")
    .split_once("## Streaming lines")
    .unwrap()
    .1
    .split_once("```rust\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  file_hosts(
    source,
    &[],
    |root| {
      write(root, "train.txt", "hi\r\n\nskip");
      write(root, "train.jsonl", "42\nbad\nnull");
    },
    concat!(
      "Result::Ok(\"hi\")\nResult::Ok(\"\")\n",
      "Result::Ok(Value::Integer(42))\nResult::Err(JsonError::InvalidSyntax(0))\n",
    ),
  );
}
