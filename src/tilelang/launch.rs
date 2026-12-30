use super::*;

// The parser represents an unimported namespace as a type path and a
// file module as a qualified name. Tile intrinsics have one spelling.
pub(super) fn intrinsic(expr: &Expr) -> Option<(&str, CallSite<'_>)> {
  let call = expr.value.call_site()?;
  let name = match &call.callee.value {
    ExprKind::Variant(path, member) if path.name.value == "tile" && path.args.is_empty() => {
      &member.value
    }
    ExprKind::Var(name) => name.value.strip_prefix("tile::")?,
    _ => return None,
  };
  Some((name, call))
}

pub(super) fn plain(call: &CallSite<'_>) -> bool {
  call.types.is_empty() && call.named.is_empty()
}

// Both the last-axis row view and physical tensor grids use the same
// launch and return rules.
pub(super) struct Launch<'a> {
  pub constants: &'a Constants,
  pub setup: &'a [Stmt],
  pub grid: &'a [Expr],
  pub row: &'a Ident,
  pub body: &'a Block,
  pub tail: &'a Expr,
  pub threads: Option<u16>,
}

impl<'a> Launch<'a> {
  pub fn parse(body: &'a Block, options: Options, constants: &'a Constants) -> Result<Self> {
    let (statements, tail) = match (&body.tail, body.stmts.split_last()) {
      (Some(tail), _) => (&body.stmts[..], tail.as_ref()),
      (None, Some((last, rest))) if let StmtKind::Return(Some(value)) = &last.value => {
        (rest, value)
      }
      _ => return Err(body.span.error("return the newly allocated output tensor")),
    };
    let Some((launch, setup)) = statements.split_last() else {
      return Err(
        body
          .span
          .error("expected `with row = tile::kernel(m) { ... }`"),
      );
    };
    let StmtKind::With(expr, Some(row), block) = &launch.value else {
      return Err(
        launch
          .span
          .error("expected `with row = tile::kernel(m) { ... }` before the result"),
      );
    };
    let error = || {
      expr
        .span
        .error("expected `tile::kernel(m)` or `tile::kernel(m, threads: 128)`")
    };
    let Some(("kernel", call)) = intrinsic(expr) else {
      return Err(error());
    };
    if !call.types.is_empty() || !(1..=3).contains(&call.positional.len()) {
      return Err(
        expr
          .span
          .error("a tile launch takes one to three grid axes"),
      );
    }
    let threads = match call.named {
      [] => None,
      [(key, value)] if key.value == "threads" => {
        if options.framework.is_some_and(|f| f != Framework::Cuda) {
          return Err(key.span.error("only CUDA launches can specify `threads`"));
        }
        let count = match &value.value {
          ExprKind::Int(n) => u32::try_from(*n).ok(),
          ExprKind::Var(name) => constants.get(&name.value).copied(),
          _ => None,
        };
        if let Some(n @ (32 | 64 | 128 | 256 | 512 | 1024)) = count {
          Some(n as u16)
        } else {
          return Err(
            value
              .span
              .error("expected a power of two from 32 through 1024 for `threads`"),
          );
        }
      }
      _ => return Err(error()),
    };
    Ok(Self {
      constants,
      setup,
      grid: call.positional,
      row,
      body: block,
      tail,
      threads,
    })
  }

  pub fn tiled(&self) -> bool {
    if self.grid.len() > 1 || matches!(intrinsic(&self.grid[0]), Some(("ceildiv" | "reverse", _))) {
      return true;
    }
    // Only a single two-axis .shape binding denotes a flattened row
    // view. A physical grid may also have just one block per token.
    let mut shape = false;
    for stmt in self.setup {
      if let StmtKind::Let { pattern, init, .. } = &stmt.value
        && let PatternKind::Tuple(parts) = &pattern.value
      {
        if shape || parts.len() != 2 || matches!(intrinsic(init), Some(("shape", _))) {
          return true;
        }
        shape = true;
      }
    }
    false
  }
}
