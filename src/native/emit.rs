//! Structured IR already has explicit evaluation order. C labels only
//! handle branches that may cross several nested loops.
use super::*;
use crate::ir::Context;
use crate::link::temporaries;
use crate::syntax::Host;
use ops::{constant, escape, expression};

#[derive(Default)]
enum Frame {
  #[default]
  Stack,
  Managed,
  Numeric {
    float_result: bool,
  },
}

#[derive(Default)]
struct Body<'code> {
  lines: String,
  depth: usize,
  loops: Vec<(usize, usize)>,
  // None protects an expression. Every outward transfer pops it, even
  // when there is no manager or cleanup hook to run.
  managers: Vec<Option<Context<'code>>>,
  hosted: bool,
  next: usize,
  frame: Frame,
}

impl<'code> Body<'code> {
  fn line(&mut self, line: impl std::fmt::Display) {
    writeln!(self.lines, "{:indent$}{line}", "", indent = self.depth * 2).unwrap();
  }

  fn leave_contexts(&mut self, keep: usize, python: &mut python::Conversions) {
    for i in (keep..self.managers.len()).rev() {
      match self.managers[i] {
        Some(Context::Python(..)) => self.line("py_leave_context();"),
        context => {
          self.line(if self.hosted {
            "py_pop_context();"
          } else {
            "pop_context();"
          });
          if let Some(Context::Goo(cleanup)) = context {
            self.instructions(cleanup, python);
          }
        }
      }
    }
  }

  fn protect(&mut self, context: Option<Context<'code>>) {
    let id = self.next;
    self.next += 1;
    if self.hosted {
      let enter = match context {
        Some(Context::Python(manager, binding)) => {
          let dst = binding.map_or_else(|| "NULL".to_owned(), |r| format!("&r[{r}]"));
          format!("py_enter_context(r[{manager}], {dst})")
        }
        _ => "py_enter_cleanup()".to_owned(),
      };
      self.line(format_args!("{{ GooContext *ctx{id} = {enter};"));
    } else {
      self.line(format_args!(
        "{{ GooContext local{id}, *ctx{id} = &local{id};"
      ));
      self.line(format_args!("  enter_cleanup(ctx{id});"));
    }
    self.line(format_args!("  if (setjmp(ctx{id}->failure) == 0) {{"));
    self.depth += 2;
    self.managers.push(context);
  }

  fn recover(&mut self, python: &mut python::Conversions) {
    self.leave_contexts(self.managers.len() - 1, python);
    self.managers.pop();
    self.depth -= 1;
    self.line("} else {");
  }

  fn end_protection(&mut self) {
    self.line("}");
    self.depth -= 1;
    self.line("}");
  }

  fn context(
    &mut self,
    body: &'code [Inst],
    context: Context<'code>,
    python: &mut python::Conversions,
  ) {
    self.protect(Some(context));
    self.instructions(body, python);
    self.recover(python);
    match context {
      Context::Python(..) => self.line("  py_context_error();"),
      Context::Goo(cleanup) if self.hosted => {
        self.line("  py_cleanup_error();");
        self.block(cleanup, python);
        self.line("  py_rethrow_cleanup();");
      }
      Context::Goo(cleanup) => {
        self.line("  W kind = pop_context();");
        self.block(cleanup, python);
        self.line("  fail(kind, exception_message(kind));");
      }
    }
    self.end_protection();
  }

  // Keep long integer literals in read-only data. Thousands of individual
  // bounds checks in one block make LLVM's optimizer needlessly expensive.
  fn literal_run(&mut self, code: &[Inst]) -> usize {
    let [Inst::Set(slot, Op::Int(_)), Inst::Push(list, value), ..] = code else {
      return 0;
    };
    if slot != value || list == slot {
      return 0;
    }
    let mut values = String::new();
    let mut count = 0;
    for pair in code.as_chunks::<2>().0 {
      let [Inst::Set(r, Op::Int(n)), Inst::Push(dst, src)] = pair else {
        break;
      };
      if r != slot || src != slot || dst != list {
        break;
      }
      write!(values, "{}u,", *n as u32).unwrap();
      count += 1;
    }
    if count < 8 {
      return 0;
    }
    self.line(format_args!("{{ static const W items[] = {{{values}}};"));
    self.line(format_args!(
      "  for (W i = 0; i < {count}; i++) push(r[{list}], items[i]);"
    ));
    self.line(format_args!("  r[{slot}] = items[{count} - 1]; }}"));
    count * 2
  }

  fn block(&mut self, code: &'code [Inst], python: &mut python::Conversions) {
    self.depth += 1;
    self.instructions(code, python);
    self.depth -= 1;
  }

  fn instructions(&mut self, mut code: &'code [Inst], python: &mut python::Conversions) {
    let length = code.len();
    // An exceptional exit can observe a slot before its next write.
    // Keep all handles under a local handler or cleanup rooted.
    let mut release = if self.hosted && self.managers.is_empty() {
      temporaries::releases(code)
    } else {
      Default::default()
    };
    let mut called_python = false;
    while let Some((inst, rest)) = code.split_first() {
      if code.len() >= 16 {
        let n = self.literal_run(code);
        if n != 0 {
          code = &code[n..];
          continue;
        }
      }
      code = rest;
      let mut last = release
        .remove(&(length - rest.len() - 1))
        .unwrap_or_default();
      match inst {
        Inst::Set(dest, Op::Python(op)) => {
          called_python = true;
          let value = python.expression(op, &mut last);
          self.line(format_args!("r[{dest}] = {value};"));
        }
        Inst::Set(dest, op) => {
          let value = match self.frame {
            Frame::Numeric { .. } => numeric::expression(op).expect("validated scalar operation"),
            _ => python
              .dictionary_op(op)
              .unwrap_or_else(|| expression(op, self.hosted)),
          };
          self.line(format_args!("r[{dest}] = {value};"));
          if let Op::TakePayload(src) = op {
            self.line(format_args!("r[{src}] = 0;"));
          }
        }
        Inst::If(test, yes, no) => {
          // After a chain of Python calls the next arm may launch
          // more work while earlier results are already unreachable.
          if called_python {
            self.line("if (gc_poll_foreign()) py_release();");
            called_python = false;
          }
          self.line(format_args!("if (r[{test}]) {{"));
          self.block(yes, python);
          if !no.is_empty() {
            self.line("} else {");
            self.block(no, python);
          }
          self.line("}");
        }
        Inst::With(manager, binding, body) => {
          self.context(body, Context::Python(*manager, *binding), python);
        }
        Inst::Catch {
          filter,
          body,
          error,
          handler,
        } => {
          self.protect(None);
          self.instructions(body, python);
          self.recover(python);
          let catch = if self.hosted {
            "py_caught_error"
          } else {
            "pop_context"
          };
          self.line(format_args!("  r[{error}] = {catch}();"));
          let kinds = filter.exception_kinds();
          if !kinds.is_empty() && !kinds.contains(&goo_runtime::ExceptionKind::Exception) {
            let matches = kinds
              .iter()
              .map(|&kind| exceptions::matches(*error, kind, self.hosted))
              .collect::<Vec<_>>()
              .join(" || ");
            self.line(format_args!("  if (!({matches})) {{"));
            if self.hosted {
              self.line(format_args!(
                "    PyErr_SetRaisedException(Py_NewRef(py_get(r[{error}])));"
              ));
              self.line("    py_error();");
            } else {
              self.line(format_args!(
                "    fail(r[{error}], exception_message(r[{error}]));"
              ));
            }
            self.line("  }");
          }
          self.block(handler, python);
          self.end_protection();
        }
        Inst::Finally(body, cleanup) => self.context(body, Context::Goo(cleanup), python),
        Inst::Loop(body) => {
          let id = self.next;
          self.next += 1;
          self.loops.push((id, self.managers.len()));
          self.line(format_args!("again{id}: {{"));
          if self.hosted && matches!(self.frame, Frame::Managed) && temporaries::may_call(body) {
            self.line("  if (gc_poll_foreign()) py_release();");
          }
          self.block(body, python);
          self.line(format_args!("}} goto again{id};"));
          self.line(format_args!("end{id}: ;"));
          self.loops.pop();
        }
        Inst::Break | Inst::BreakTo(_) | Inst::Continue | Inst::ContinueTo(_) => {
          let skip = match inst {
            Inst::BreakTo(n) | Inst::ContinueTo(n) => *n,
            _ => 0,
          };
          let (id, depth) = self.loops[self.loops.len() - 1 - skip];
          self.leave_contexts(depth, python);
          let label = if matches!(inst, Inst::Break | Inst::BreakTo(_)) {
            "end"
          } else {
            "again"
          };
          self.line(format_args!("goto {label}{id};"));
        }
        Inst::Return(r) => {
          self.leave_contexts(0, python);
          match self.frame {
            Frame::Managed => self.line(format_args!(
              "{{ W result = r[{r}]; gc_leave(); return result; }}"
            )),
            Frame::Numeric { float_result: true } => {
              self.line(format_args!("return box_float(real(r[{r}]));"))
            }
            _ => self.line(format_args!("return r[{r}];")),
          }
        }
        Inst::Push(dst, value) => self.line(format_args!("push(r[{dst}], r[{value}]);")),
        Inst::PushByte(dst, value) => self.line(format_args!("push_byte(r[{dst}], r[{value}]);")),
        Inst::PushBuffer(dst, src, source) => {
          let view = *source == goo_runtime::TextSource::View;
          self.line(format_args!("push_buffer(r[{dst}], r[{src}], {view});"));
        }
        Inst::CheckIndex(i, n) => self.line(format_args!(
          "if (r[{i}] >= r[{n}]) fail(GOO_IndexError, \"index out of bounds\");"
        )),
        Inst::RequirePosition(i) => self.line(format_args!(
          "if ((int32_t)r[{i}] < 0) fail(GOO_ValueError, \"value not found\");"
        )),
        Inst::Write(r) => self.line(format_args!("write_text(r[{r}]);")),
        Inst::Trap(reason) => self.line(format_args!(
          "fail(GOO_AssertionError, {});",
          escape(reason.as_bytes())
        )),
      }
      for slot in last {
        self.line(format_args!("py_clear(&r[{slot}]);"));
      }
    }
  }
}

// Without a possible collection there is no need for a heap root frame.
// A local array also lets LLVM promote individual variables to registers.
fn needs_roots(code: &[Inst]) -> bool {
  code.iter().any(|inst| match inst {
    Inst::Set(_, op) => !matches!(
      op,
      Op::Int(_)
        | Op::Bool(_)
        | Op::Unit
        | Op::Copy(_)
        | Op::Unary(..)
        | Op::Binary(..)
        | Op::Length(_)
        | Op::Field(..)
        | Op::ResultTag(_)
        | Op::TakePayload(_)
        | Op::Index(..)
        | Op::TupleIndex(..)
        | Op::ByteIndex(..)
        | Op::StrLength(_)
        | Op::StrEqual(..)
        | Op::PrevCursor(..)
        | Op::StrOffset(..)
        | Op::SeekCursor { .. }
    ),
    Inst::If(_, yes, no) => needs_roots(yes) || needs_roots(no),
    Inst::Loop(body) => needs_roots(body),
    Inst::With(..) | Inst::Finally(..) | Inst::Catch { .. } => true,
    _ => false,
  })
}

fn function(
  out: &mut String,
  id: usize,
  f: &Function,
  python: &mut python::Conversions,
  hosted: bool,
) {
  let mut body = Body {
    hosted,
    frame: if numeric::eligible(f) {
      Frame::Numeric {
        float_result: f.result == Ty::Float,
      }
    } else if f.locals > 4096 || needs_roots(&f.body) {
      Frame::Managed
    } else {
      Frame::Stack
    },
    ..Body::default()
  };
  writeln!(out, "static W f{id}(W env, const W *args) {{").unwrap();
  match body.frame {
    Frame::Numeric { .. } => {
      writeln!(out, "  uint64_t r[{}] = {{0}};", f.locals).unwrap();
      for (i, ty) in f.params.iter().enumerate() {
        let value = if *ty == Ty::Float {
          format!("bits(unbox_float(args[{i}]))")
        } else {
          format!("args[{i}]")
        };
        writeln!(out, "  r[{}] = {value};", i + 1).unwrap();
      }
    }
    _ => {
      if matches!(body.frame, Frame::Managed) {
        writeln!(out, "  W *r = gc_enter({});", f.locals).unwrap();
      } else {
        writeln!(out, "  W r[{}] = {{0}};", f.locals).unwrap();
      }
      out.push_str("  r[0] = env;\n");
      if !f.params.is_empty() {
        writeln!(
          out,
          "  memcpy(r + 1, args, {} * sizeof(W));",
          f.params.len()
        )
        .unwrap();
      }
    }
  }
  body.block(&f.body, python);
  out.push_str(&body.lines);
  out.push_str("  trap(\"missing return\");\n}\n");
}

fn c_type(ty: &Ty) -> &'static str {
  match ty {
    Ty::I32 => "int32_t",
    Ty::Bool => "bool",
    Ty::Float => "double",
    _ => "W",
  }
}

// Reserve one escape prefix so qualified or Unicode names cannot collide
// with the spelling of any ordinary public declaration.
pub(crate) fn symbol(name: &str) -> String {
  if !name.starts_with("__goo_") && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
    return name.to_owned();
  }
  let mut escaped = String::from("__goo_");
  for byte in name.as_bytes() {
    write!(escaped, "{byte:02x}").unwrap();
  }
  escaped
}

fn export(out: &mut String, name: &str, params: &[Ty], result: &Ty, value: &str) {
  let ret = if *result == Ty::NoneType {
    "void"
  } else {
    c_type(result)
  };
  write!(out, "{ret} {name}(").unwrap();
  if params.is_empty() {
    out.push_str("void");
  }
  for (i, ty) in params.iter().enumerate() {
    if i > 0 {
      out.push_str(", ");
    }
    write!(out, "{} p{i}", c_type(ty)).unwrap();
  }
  out.push_str(") {\n");
  if !params.is_empty() {
    writeln!(out, "  W *args = gc_enter({});", params.len()).unwrap();
    // Root all managed host arguments before the first boxing allocation.
    for floats in [false, true] {
      for (i, ty) in params.iter().enumerate() {
        if (*ty == Ty::Float) == floats {
          let cast = if floats { "box_float" } else { "(W)" };
          writeln!(out, "  args[{i}] = {cast}(p{i});").unwrap();
        }
      }
    }
  }
  writeln!(out, "  W result = {value};").unwrap();
  if !params.is_empty() {
    out.push_str("  gc_leave();\n");
  }
  match result {
    Ty::NoneType => (),
    Ty::I32 | Ty::Bool | Ty::Exception(_) => out.push_str("  return result;\n"),
    Ty::Float => out.push_str("  return unbox_float(result);\n"),
    _ => out.push_str("  return gc_pin(result);\n"),
  }
  out.push_str("}\n");
}

pub(super) fn source(program: &Program, mode: Mode<'_>) -> Result<String, String> {
  fn has_contexts(code: &[Inst]) -> bool {
    code.iter().any(|inst| match inst {
      Inst::With(..) | Inst::Finally(..) | Inst::Catch { .. } => true,
      Inst::Loop(body) => has_contexts(body),
      Inst::If(_, yes, no) => has_contexts(yes) || has_contexts(no),
      _ => false,
    })
  }
  let python_source = program.python_imports.is_some();
  let classes = !program.python_classes.is_empty();
  let (program, callables) = if classes || matches!(mode, Mode::Extension { .. }) {
    crate::ir::callables::prepare(program)
  } else {
    (std::borrow::Cow::Borrowed(program), Default::default())
  };
  let program = program.as_ref();
  let hosted = program.python_imports.is_some() || matches!(mode, Mode::Extension { .. });
  let callbacks = program.python_callbacks();
  let contexts = program.functions.iter().any(|f| has_contexts(&f.body));
  // CPython's assertion macros embed __FILE__. Give the generated
  // translation unit a stable name independent of its temporary path.
  let mut out = String::from("#line 1 \"module.c\"\n");
  if contexts {
    out.push_str(if hosted {
      "#define GOO_CONTEXTS 1\n"
    } else {
      "#define GOO_PORTABLE_CONTEXTS 1\n"
    });
  }
  if classes || !callbacks.is_empty() {
    out.push_str("#define GOO_CALLBACKS 1\n");
  }
  let files = program.uses_host(Host::ReadFile) || program.uses_host(Host::WriteFile);
  if files {
    out.push_str("#define _POSIX_C_SOURCE 200809L\n#define _FILE_OFFSET_BITS 64\n");
  }
  exceptions::runtime(&mut out, hosted);
  if let Mode::Extension {
    version: Some(version),
    ..
  } = mode
  {
    // Use the same Python.h that will actually compile the module.
    let minor = version.minor();
    writeln!(
      out,
      "#if PY_MAJOR_VERSION != 3 || PY_MINOR_VERSION != {minor}
#error This wheel requires CPython 3.{minor} headers. Match --python-version to GOO_PYTHON_CONFIG.
#endif
#if defined(Py_DEBUG) || defined(Py_GIL_DISABLED)
#error This wheel requires a release CPython build with the GIL enabled.
#endif"
    )
    .unwrap();
  }
  let arguments = program.uses_host(Host::Argument);
  if arguments || program.uses_host(Host::Environment) {
    out.push_str(include_str!("process.c"));
  }
  if files {
    writeln!(
      out,
      "#define GOO_FILE_LIMIT {}",
      goo_runtime::MAX_SCALAR_BYTES
    )
    .unwrap();
    out.push_str(include_str!("files.c"));
  }
  let mut conversions = python::Conversions::default();
  let (start, finish) = if hosted {
    python::imports(
      &mut out,
      program
        .python_imports
        .as_ref()
        .unwrap_or(&Default::default()),
      &mut conversions,
      &crate::python::dictionaries::types(program, python_source),
    )?;
    let initialize = if classes {
      "py_start(argc, argv); py_imports(); define_classes(PyImport_AddModule(\"__main__\"));"
    } else {
      "py_start(argc, argv); py_imports();"
    };
    (initialize, "py_done()")
  } else {
    if program
      .native_calls()
      .iter()
      .any(|call| call.resources().next().is_some())
    {
      ("", "(goo_reset(), 0)")
    } else {
      ("", "0")
    }
  };
  if hosted && contexts {
    out.push_str(include_str!("contexts.c"));
  }
  if classes || !callbacks.is_empty() || matches!(mode, Mode::Extension { .. }) {
    out.push_str(include_str!("guard.c"));
    out.push_str(include_str!("keywords.c"));
  }
  if !callbacks.is_empty() {
    out.push_str(include_str!("callbacks.c"));
  }
  if classes || matches!(mode, Mode::Extension { .. }) {
    out.push_str(include_str!("extension.c"));
  }
  if let Mode::Extension { ptx, .. } = mode {
    if let Some(ptx) = ptx {
      writeln!(out, "static const char device_ptx[] = {};", escape(ptx)).unwrap();
      out.push_str(include_str!("kernels/cuda.c"));
    }
    if program.functions.iter().any(|f| f.public && f.kernel) {
      out.push_str(include_str!("kernels/tensors.c"));
      out.push_str(include_str!("kernels/buffers.c"));
    }
    if program
      .functions
      .iter()
      .any(|f| f.public && f.kernel_options.grad)
    {
      out.push_str(include_str!("kernels/autograd.c"));
    }
    kernels::generate(&mut out, program, false);
  } else if program.entry.is_none() && matches!(mode, Mode::Normal) {
    kernels::generate(&mut out, program, false);
  }
  bindings::definitions(&mut out, program);
  let definition_start = out.len();
  for id in 0..program.functions.len() {
    writeln!(out, "static W f{id}(W, const W *);").unwrap();
  }
  out.push_str(
    "static W invoke(W closure, W count, const W *args) {\n  switch (data(closure)[0]) {\n",
  );
  for (id, f) in program.functions.iter().enumerate() {
    writeln!(out, "    case {id}: require(count == {}, \"invalid closure arity\"); return f{id}(closure, args);", f.params.len()).unwrap();
  }
  out.push_str("    default: trap(\"invalid closure\");\n  }\n}\n");
  for id in callbacks {
    conversions.callback(&mut out, id, &program.functions[id]);
  }
  for (id, f) in program.functions.iter().enumerate() {
    function(&mut out, id, f, &mut conversions, hosted);
    if program.entry.is_none() && f.public && matches!(mode, Mode::Normal) {
      let args = if f.params.is_empty() { "NULL" } else { "args" };
      export(
        &mut out,
        &format!("goo_fn_{}", symbol(&f.name)),
        &f.params,
        &f.result,
        &format!("f{id}(0, {args})"),
      );
    }
  }
  let module = match mode {
    Mode::Extension { module, .. } => Some(module),
    _ => None,
  };
  if classes || module.is_some() {
    extension::generate(&mut out, &mut conversions, program, module, callables);
  }
  if matches!(mode, Mode::Tests) {
    out.push_str(
      "int main(int argc, char **argv) {\n  require(argc == 2, \"missing test name\");\n",
    );
    writeln!(out, "  {start}").unwrap();
    for (id, f) in program
      .functions
      .iter()
      .enumerate()
      .filter(|(_, f)| f.public)
    {
      writeln!(
        out,
        "  if (!strcmp(argv[1], {})) {{ f{id}(0, NULL); return {finish}; }}",
        escape(f.name.as_bytes())
      )
      .unwrap();
    }
    out.push_str("  trap(\"unknown test\");\n}\n");
  } else if let Some(id) = program.entry
    && module.is_none()
  {
    let inputs = if arguments {
      "process_argc = argc; process_argv = argv; "
    } else {
      ""
    };
    writeln!(
      out,
      "int main(int argc, char **argv) {{ {inputs}{start} f{id}(0, NULL); return {finish}; }}"
    )
    .unwrap();
  } else if module.is_none() {
    for (name, value) in &program.constants {
      export(
        &mut out,
        &format!("goo_const_{}", symbol(name)),
        &[],
        &value.kind().into(),
        &constant(value),
      );
    }
  }
  out.insert_str(definition_start, &conversions.definitions);
  Ok(out)
}
