//! Bytecode for the closed file bindings. Each helper owns its descriptor
//! until close, including on paths that propagate a Python exception.
use super::*;

const PATH: Reg = 0;
const OFFSET: Reg = 1;
const LIMIT: Reg = 2;
const CONTENTS: Reg = 1;
const APPEND: Reg = 2;
const FD: Reg = 3;
const STAT: Reg = 4;
const SIZE: Reg = 5;
const RESULT: Reg = 6;
const ERROR: Reg = 7;
const MAX_BYTES: i64 = goo_runtime::MAX_SCALAR_BYTES as i64;

impl Builder {
  pub(in crate::python) fn link_files(&mut self, program: &Program) -> Result<()> {
    let read = program.uses_host(Host::ReadFile);
    let write = program.uses_host(Host::WriteFile);
    if !read && !write {
      return Ok(());
    }
    for builtin in ["isinstance", "OSError", "min", "max"] {
      self.load_name(builtin);
      self.store_name(&format!("${builtin}"));
    }
    self.import_python("os");
    self.import_python("stat");
    for (kind, used) in [(Host::ReadFile, read), (Host::WriteFile, write)] {
      if used {
        let name = format!("${}", kind.name());
        let mut helper = Self::new(self.asm.version, &name, 3, 8, false);
        helper.file_operation(kind == Host::ReadFile);
        self.define(&name, helper.finish()?);
      }
    }
    Ok(())
  }

  fn os_call(&mut self, name: &str) {
    self.callable(|f| {
      f.global("$python.os", false);
      f.attr(name);
    });
  }

  fn close_file(&mut self) {
    self.os_call("close");
    self.load(FD);
    self.asm.op(Call, 1);
    self.asm.op(PopTop, 0);
  }

  fn file_status(&mut self, read: bool, code: i64) {
    if read {
      self.int(1);
      self.int(code);
      self.asm.op(BuildTuple, 2);
    } else {
      self.int(code);
    }
  }

  fn file_operation(&mut self, read: bool) {
    let invalid = self.asm.label();
    let error = self.asm.label();
    let cleanup = self.asm.label();
    let close = self.asm.label();
    self.load(PATH);
    self.asm.op(ToBool, 0);
    self.asm.jump(PopJumpIfFalse, invalid);
    self.callable(|f| {
      f.load(PATH);
      f.attr("__contains__");
    });
    self.text("\0");
    self.asm.op(Call, 1);
    self.asm.jump(PopJumpIfTrue, invalid);
    if read {
      for (reg, op, bound) in [
        (OFFSET, LT, 0),
        (OFFSET, GT, 9007199254740991),
        (LIMIT, LT, -1),
        (LIMIT, GT, MAX_BYTES),
      ] {
        self.load(reg);
        self.int(bound);
        self.asm.op(CompareOp, op);
        self.asm.jump(PopJumpIfTrue, invalid);
      }
    }
    self.asm.protect(Some(error), 0);
    self.os_call("open");
    self.load(PATH);
    self.global("$python.os", false);
    self.attr(if read { "O_RDONLY" } else { "O_WRONLY" });
    for flag in ["O_BINARY", "O_NONBLOCK"] {
      self.global("$getattr", true);
      self.global("$python.os", false);
      self.text(flag);
      self.int(0);
      self.asm.op(Call, 3);
      self.asm.op(BinaryOp, OR);
    }
    if !read {
      self.global("$python.os", false);
      self.attr("O_CREAT");
      self.asm.op(BinaryOp, OR);
      let replace = self.asm.label();
      self.load(APPEND);
      self.asm.jump(PopJumpIfFalse, replace);
      self.global("$python.os", false);
      self.attr("O_APPEND");
      self.asm.op(BinaryOp, OR);
      self.asm.mark(replace);
    }
    self.int(0o666);
    self.asm.op(Call, 3);
    self.asm.op(StoreFast, FD);

    self.asm.protect(Some(cleanup), 0);
    self.os_call("fstat");
    self.load(FD);
    self.asm.op(Call, 1);
    self.asm.op(StoreFast, STAT);
    for (check, skip, code) in [
      ("S_ISDIR", PopJumpIfFalse, 21),
      ("S_ISREG", PopJumpIfTrue, 95),
    ] {
      let next = self.asm.label();
      self.callable(|f| {
        f.global("$python.stat", false);
        f.attr(check);
      });
      self.load(STAT);
      self.attr("st_mode");
      self.asm.op(Call, 1);
      self.asm.jump(skip, next);
      self.file_status(read, code);
      self.asm.jump(JumpForward, close);
      self.asm.mark(next);
    }
    if read {
      self.file_read(close);
    } else {
      self.file_write();
    }

    self.asm.mark(close);
    self.asm.op(StoreFast, RESULT);
    self.asm.protect(Some(error), 0);
    self.close_file();
    self.load(RESULT);
    self.asm.op(ReturnValue, 0);
    self.asm.mark(cleanup);
    self.close_file();
    self.asm.op(Reraise, 1);
    self.asm.protect(None, 0);

    self.asm.mark(invalid);
    self.file_status(read, 22);
    self.asm.op(ReturnValue, 0);

    // The exception table provides lasti and the raised exception.
    // Preserve interrupts and unrelated exceptions from host overrides.
    self.asm.mark(error);
    self.asm.op(StoreFast, ERROR);
    self.global("$isinstance", true);
    self.load(ERROR);
    self.global("$OSError", false);
    self.asm.op(Call, 2);
    self.asm.op(ToBool, 0);
    let known = self.asm.label();
    self.asm.jump(PopJumpIfTrue, known);
    self.load(ERROR);
    self.asm.op(Reraise, 1);
    self.asm.mark(known);
    self.asm.op(PopTop, 0);
    if read {
      self.int(1);
    }
    self.load(ERROR);
    self.attr("errno");
    self.asm.op(Copy, 1);
    self.asm.op(ToBool, 0);
    let present = self.asm.label();
    self.asm.jump(PopJumpIfTrue, present);
    self.asm.op(PopTop, 0);
    self.int(5);
    self.asm.mark(present);
    if read {
      self.asm.op(BuildTuple, 2);
    }
    self.asm.op(ReturnValue, 0);
  }

  fn file_read(&mut self, close: Label) {
    self.global("$max", true);
    self.int(0);
    self.load(STAT);
    self.attr("st_size");
    self.load(OFFSET);
    self.asm.op(BinaryOp, SUB);
    self.asm.op(Call, 2);
    self.asm.op(StoreFast, SIZE);
    let ready = self.asm.label();
    self.load(LIMIT);
    self.int(0);
    self.asm.op(CompareOp, LT);
    self.asm.jump(PopJumpIfTrue, ready);
    self.global("$min", true);
    self.pair(SIZE, LIMIT);
    self.asm.op(Call, 2);
    self.asm.op(StoreFast, SIZE);
    self.asm.mark(ready);

    let fits = self.asm.label();
    self.load(SIZE);
    self.int(MAX_BYTES);
    self.asm.op(CompareOp, LE);
    self.asm.jump(PopJumpIfTrue, fits);
    self.file_status(true, 27);
    self.asm.jump(JumpForward, close);
    self.asm.mark(fits);
    let start = self.asm.label();
    self.load(SIZE);
    self.asm.op(ToBool, 0);
    self.asm.jump(PopJumpIfFalse, start);
    self.os_call("lseek");
    self.pair(FD, OFFSET);
    self.int(0);
    self.asm.op(Call, 3);
    self.asm.op(PopTop, 0);
    self.asm.mark(start);
    self.os_call("read");
    self.pair(FD, SIZE);
    self.asm.op(Call, 2);
    self.asm.op(StoreFast, RESULT);
    self.global("$len", true);
    self.load(RESULT);
    self.asm.op(Call, 1);
    self.load(SIZE);
    self.asm.op(CompareOp, EQ);
    let complete = self.asm.label();
    self.asm.jump(PopJumpIfTrue, complete);
    self.file_status(true, 5);
    self.asm.jump(JumpForward, close);
    self.asm.mark(complete);
    self.int(0);
    self.load(RESULT);
    self.asm.op(BuildTuple, 2);
  }

  fn file_write(&mut self) {
    let append = self.asm.label();
    self.load(APPEND);
    self.asm.jump(PopJumpIfTrue, append);
    self.os_call("ftruncate");
    self.load(FD);
    self.int(0);
    self.asm.op(Call, 2);
    self.asm.op(PopTop, 0);
    self.asm.mark(append);
    self.os_call("write");
    self.pair(FD, CONTENTS);
    self.asm.op(Call, 2);
    self.global("$len", true);
    self.load(CONTENTS);
    self.asm.op(Call, 1);
    self.asm.op(CompareOp, NE);
    self.int(5);
    self.asm.op(BinaryOp, MUL);
  }
}
