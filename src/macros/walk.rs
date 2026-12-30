//! Walk templates and source in place. Substituted syntax has already
//! been visited, so it keeps the lexical context of its own occurrence.

use super::*;
use std::ops::Bound;

// Include the full expanded type, not just the length of the original
// capture token. Nested macros can repeat a captured type many times.
fn type_size(ty: &Type, depth: usize, size: &mut Size) {
  size.height = size.height.max(depth + 1);
  size.cost += EXPR_COST;
  let fields = match &ty.value {
    TypeKind::Const(_) | TypeKind::ImplicitPython | TypeKind::OmittedResult => return,
    TypeKind::Capture(_) => unreachable!("unexpanded macro type argument"),
    TypeKind::List(inner) => return type_size(inner, depth + 1, size),
    TypeKind::Named(name, fields) => {
      size.cost += name.len();
      fields
    }
    TypeKind::Tuple(fields) | TypeKind::Union(fields) => fields,
    TypeKind::Function(fields, output) => {
      type_size(output, depth + 1, size);
      fields
    }
  };
  for field in fields {
    type_size(field, depth + 1, size);
  }
}

impl Expansion<'_, '_> {
  pub(super) fn ident(&self, name: &mut Ident) {
    name.span.expansion = self.context;
  }

  fn label(&self, label: &mut Option<Ident>) {
    if let Some(name) = label {
      self.ident(name);
    }
  }

  fn ty(&mut self, ty: &mut Type) -> Walk {
    self.type_at(ty, 0)
  }

  fn type_at(&mut self, ty: &mut Type, depth: usize) -> Walk {
    if self.context == 0 {
      return Ok(());
    }
    ty.span.expansion = self.context;
    let fields = match &mut ty.value {
      TypeKind::Const(_) | TypeKind::ImplicitPython | TypeKind::OmittedResult => return Ok(()),
      TypeKind::Capture(slot) => {
        let captured = &self.type_args[*slot];
        let mut size = Size::default();
        type_size(captured, 0, &mut size);
        self.engine.charge(size.cost, ty.span)?;
        self.size.include(size, depth, ty.span)?;
        *ty = captured.clone();
        return Ok(());
      }
      TypeKind::List(inner) => return self.type_at(inner, depth + 1),
      TypeKind::Named(_, fields) | TypeKind::Tuple(fields) | TypeKind::Union(fields) => fields,
      TypeKind::Function(inputs, output) => {
        self.type_at(output, depth + 1)?;
        inputs
      }
    };
    for field in fields {
      self.type_at(field, depth + 1)?;
    }
    Ok(())
  }

  pub(super) fn types(&mut self, types: &mut [Type]) -> Walk {
    for ty in types {
      self.ty(ty)?;
    }
    Ok(())
  }

  fn path(&mut self, path: &mut TypePath) -> Walk {
    self.ident(&mut path.name);
    self.types(&mut path.args)
  }

  fn pattern(&mut self, pattern: &mut Pattern) -> Walk {
    use PatternKind as P;
    if self.context == 0 {
      return Ok(());
    }
    pattern.span.expansion = self.context;
    match &mut pattern.value {
      P::Bind(name, _) => self.ident(name),
      P::At(name, _, inner) => {
        self.ident(name);
        self.pattern(inner)?;
      }
      P::Typed(inner, ty) => {
        self.pattern(inner)?;
        self.ty(ty)?;
      }
      P::Tuple(parts) | P::Or(parts) => {
        for p in parts {
          self.pattern(p)?;
        }
      }
      P::Variant(path, variant, fields) => {
        self.path(path)?;
        self.ident(variant);
        for p in fields {
          self.pattern(p)?;
        }
      }
      P::Struct { path, fields, .. } => {
        self.path(path)?;
        for (field, p) in fields {
          self.ident(field);
          self.pattern(p)?;
        }
      }
      P::List(parts) | P::TupleRest(parts) => {
        if let Some(rest) = &mut parts.rest {
          rest.span.expansion = self.context;
          if let Some((name, _)) = &mut rest.binding {
            self.ident(name);
          }
        }
        for p in parts.prefix.iter_mut().chain(&mut parts.suffix) {
          self.pattern(p)?;
        }
      }
      P::Range(range) => {
        for bound in range.start.iter_mut().chain(&mut range.end) {
          self.pattern(bound)?;
        }
      }
      P::Int(_) | P::Literal(_) | P::Bool(_) | P::Str(_) => (),
    }
    Ok(())
  }

  fn conditions(&mut self, tests: &mut [Condition], depth: usize) -> Walk {
    for test in tests {
      match test {
        Condition::Bool(expr) => self.expr(expr, depth)?,
        Condition::Let(pattern, expr) => {
          self.pattern(pattern)?;
          self.expr(expr, depth)?;
        }
      }
    }
    Ok(())
  }

  fn iteration(&mut self, iter: &mut Iteration, depth: usize) -> Walk {
    self.pattern(&mut iter.pattern)?;
    self.expr(&mut iter.iter, depth)?;
    if let Some((_, end)) = &mut iter.end {
      self.expr(end, depth)?;
    }
    Ok(())
  }

  fn bounds(&mut self, bounds: &mut SliceBounds, depth: usize) -> Walk {
    if let Some(start) = &mut bounds.start {
      self.expr(start, depth)?;
    }
    if let Bound::Included(end) | Bound::Excluded(end) = &mut bounds.end {
      self.expr(end, depth)?;
    }
    Ok(())
  }

  pub(super) fn block(&mut self, block: &mut Block, depth: usize) -> Walk {
    use StmtKind as S;
    block.span.expansion = self.context;
    self.engine.descend(block.span)?;
    for stmt in &mut block.stmts {
      stmt.span.expansion = self.context;
      match &mut stmt.value {
        S::Let { pattern, ty, init } => {
          self.pattern(pattern)?;
          if let Some(ty) = ty {
            self.ty(ty)?;
          }
          self.expr(init, depth)?;
        }
        S::LetElse(pattern, init, otherwise) => {
          self.pattern(pattern)?;
          self.expr(init, depth)?;
          self.block(otherwise, depth + 1)?;
        }
        S::Assign(name, _, rhs) => {
          self.ident(name);
          self.expr(rhs, depth)?;
        }
        S::AssignAccess(target, _, rhs) => {
          self.expr(target, depth)?;
          self.expr(rhs, depth)?;
        }
        S::While(label, cond, body) => {
          self.label(label);
          self.conditions(cond, depth)?;
          self.block(body, depth + 1)?;
        }
        S::For(label, iter, body) => {
          self.label(label);
          self.iteration(iter, depth)?;
          self.block(body, depth + 1)?;
        }
        S::With(manager, name, body) => {
          self.expr(manager, depth)?;
          if let Some(name) = name {
            self.ident(name);
          }
          self.block(body, depth + 1)?;
        }
        S::Continue(label) => self.label(label),
        S::Break(label, value) => {
          self.label(label);
          if let Some(expr) = value {
            self.expr(expr, depth)?;
          }
        }
        S::Return(Some(expr)) | S::Eval(expr) => self.expr(expr, depth)?,
        S::Return(None) => (),
      }
    }
    if let Some(tail) = &mut block.tail {
      self.expr(tail, depth)?;
    }
    self.engine.depth -= 1;
    Ok(())
  }

  pub(super) fn children(&mut self, expr: &mut ExprKind, depth: usize) -> Walk {
    use ExprKind as E;
    match expr {
      E::Var(name) => self.ident(name),
      E::Variant(path, variant) => {
        self.path(path)?;
        self.ident(variant);
      }
      E::Record(path, fields, base) => {
        self.path(path)?;
        for (field, expr) in fields {
          self.ident(field);
          self.expr(expr, depth)?;
        }
        if let Some(expr) = base {
          self.expr(expr, depth)?;
        }
      }
      E::Interpolate(parts) => {
        for part in parts {
          if let Some(spec) = &mut part.spec {
            spec.span.expansion = self.context;
          }
          self.expr(&mut part.value, depth)?;
        }
      }
      E::Ascribe(base, ty) | E::Convert(base, ty) => {
        self.expr(base, depth)?;
        self.ty(ty)?;
      }
      E::Specialize(base, types) => {
        self.expr(base, depth)?;
        self.types(types)?;
      }
      E::Tuple(items) | E::List(items) | E::Set(items) => {
        for expr in items {
          self.expr(expr, depth)?;
        }
      }
      E::Comprehension(output, generators) => {
        for generator in generators {
          self.iteration(&mut generator.iteration, depth)?;
          self.conditions(&mut generator.guards, depth)?;
        }
        match output.as_mut() {
          Projection::List(value) | Projection::Set(value) => self.expr(value, depth)?,
          Projection::Dict(key, value) => {
            self.expr(key, depth)?;
            self.expr(value, depth)?;
          }
        }
      }
      E::Dict(items) => {
        for (key, value) in items {
          self.expr(key, depth)?;
          self.expr(value, depth)?;
        }
      }
      E::Block(body) => self.block(body, depth)?,
      E::Loop(head, body) => {
        let (LoopHead::Word(name) | LoopHead::Label(name)) = head;
        self.ident(name);
        self.block(body, depth)?;
      }
      E::If(test, yes, no) => {
        self.conditions(test, depth)?;
        self.block(yes, depth)?;
        if let Some(other) = no {
          self.expr(other, depth)?;
        }
      }
      E::Match(subject, arms) => {
        self.expr(subject, depth)?;
        for arm in arms {
          self.pattern(&mut arm.pattern)?;
          self.conditions(&mut arm.guard, depth)?;
          self.expr(&mut arm.body, depth)?;
        }
      }
      E::Lambda(params, body) => {
        for (pattern, ty) in params {
          self.pattern(pattern)?;
          if let Some(ty) = ty {
            self.ty(ty)?;
          }
        }
        match body.as_mut() {
          LambdaBody::Expression(expr) => self.expr(expr, depth)?,
          LambdaBody::Block { result, body } => {
            self.ty(result)?;
            self.block(body, depth)?;
          }
        }
      }
      E::Call(callee, args) => {
        self.expr(callee, depth)?;
        for arg in args {
          self.expr(arg, depth)?;
        }
      }
      E::NamedCall(call) => {
        self.expr(&mut call.callee, depth)?;
        for arg in &mut call.positional {
          self.expr(arg, depth)?;
        }
        for (label, arg) in &mut call.named {
          self.ident(label);
          self.expr(arg, depth)?;
        }
      }
      E::Spread(e) | E::Starred(e) | E::Try(e, _) | E::Catch(e, _) | E::Unary(_, e) => {
        self.expr(e, depth)?
      }
      E::Field(base, name) => {
        self.expr(base, depth)?;
        self.ident(name);
      }
      E::Selector(base, name) => {
        if let Some(base) = base {
          self.expr(base, depth)?;
        }
        self.ident(name);
      }
      E::Index(a, b) | E::Binary(_, a, b) | E::Safe(a, b) => {
        self.expr(a, depth)?;
        self.expr(b, depth)?;
      }
      E::Slice(base, bounds) => {
        self.expr(base, depth)?;
        self.bounds(bounds, depth)?;
      }
      E::Axes(base, axes) => {
        self.expr(base, depth)?;
        for axis in axes {
          match axis {
            Axis::Key(expr) => self.expr(expr, depth)?,
            Axis::Slice(bounds) => self.bounds(bounds, depth)?,
          }
        }
      }
      E::Range(bounds) => {
        bounds.separator.expansion = self.context;
        self.expr(&mut bounds.start, depth)?;
        self.expr(&mut bounds.end, depth)?;
      }
      E::Is(base, target, _) => {
        self.expr(base, depth)?;
        match target {
          IsTarget::TypeOrName(ty) => self.ty(ty)?,
          IsTarget::Computed(right) => self.expr(right, depth)?,
          IsTarget::Bool(_) => (),
        }
      }
      E::Literal(_) | E::Int(_) | E::Bool(_) | E::Str(_) | E::TilePlan(_) => (),
      E::Macro(_) | E::Capture(_) => unreachable!("expanded before visiting children"),
    }
    Ok(())
  }
}
