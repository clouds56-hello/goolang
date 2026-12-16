//! Emit native CPython bytecode using the selected interpreter's AST compiler.
//! Only the typed program crosses the process boundary, via JSON on stdin.

use crate::ir::Program;
use std::ffi::OsString;
use std::io::Write;
use std::process::{Command, Stdio};

pub fn interpreter() -> OsString {
    std::env::var_os("GOO_PYTHON").unwrap_or_else(|| "python3".into())
}

/// Return an importable, standalone .pyc. No intermediate source is written.
pub fn emit(program: &Program) -> Result<Vec<u8>, String> {
    let python = interpreter();
    let mut child = Command::new(&python)
        .args(["-I", "-S", "-c", include_str!("python/emit.py")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            format!("cannot start {python:?}: {e}. Set GOO_PYTHON to a CPython executable.")
        })?;
    let mut input = child.stdin.take().unwrap();
    let payload = serde_json::to_vec(program).expect("program serialization");
    let sent = input.write_all(&payload);
    drop(input);
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "CPython bytecode generation failed\n{}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    sent.map_err(|e| format!("sending program to CPython: {e}"))?;
    Ok(output.stdout)
}
