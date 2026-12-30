//! Walk the expanded source in syntax order. Checker evaluation order can
//! differ, e.g. when the right operand supplies a type for the left one.

use super::*;

impl<'a> Tree<'a> {
  pub(super) fn file(&mut self, span: Span) {
    self.files.entry(span.file).or_insert_with(|| {
      let path = &self.package.source(span.file).path;
      path
        .strip_prefix(&self.package.root)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
    });
  }

  pub(super) fn text(&self, span: Span) -> String {
    self
      .package
      .source(span.file)
      .text
      .get(span.start..span.end)
      .unwrap_or("")
      .to_owned()
  }

  pub(super) fn node(&mut self, kind: &'static str, span: Span, label: Option<String>) -> Node {
    self.file(span);
    Node {
      kind,
      span,
      expansion: (span.expansion != 0).then_some(span.expansion),
      label,
      ty: None,
      effects: Vec::new(),
      coerced_to: None,
      dispatch: None,
      target: None,
      alternatives: Vec::new(),
      children: vec![],
    }
  }

  // The tile checker validates the device syntax before the host checker
  // sees a launcher. Preserve those source nodes and their real spans here.
  pub(super) fn tile_kernel(&mut self, kernel: &'a crate::tilelang::Kernel, span: Span) -> Node {
    let mut node = self.node("TileKernel", span, None);
    for (key, item, facts) in kernel.sources() {
      self.tile = Some(facts);
      let ItemKind::Function { body, .. } = &item.kind else {
        unreachable!()
      };
      let mut variant = self.node("TileVariant", item.name.span, Some(key.into()));
      for (name, default) in &item.tile().unwrap().parameters {
        let label = match default {
          Some(n) => format!("{} = {n}", name.value),
          None => name.value.clone(),
        };
        let mut constant = self.node("TileConst", name.span, Some(label));
        constant.ty = Some("i32".into());
        variant.children.push(constant);
      }
      variant.children.push(self.block(body));
      node.children.push(variant);
    }
    self.tile = None;
    node
  }

  pub(super) fn block(&mut self, block: &Block) -> Node {
    let mut node = self.node("Block", block.span, None);
    node.ty = self.facts.blocks.get(&std::ptr::from_ref(block)).cloned();
    for stmt in &block.stmts {
      node.children.push(self.statement(stmt));
    }
    if let Some(tail) = &block.tail {
      node.children.push(self.expr(tail));
    }
    node
  }

  fn statement(&mut self, stmt: &Stmt) -> Node {
    use StmtKind as S;
    let (kind, label) = match &stmt.value {
      S::Let { pattern, .. } => ("Let", Some(self.text(pattern.span))),
      S::LetElse(pattern, ..) => ("LetElse", Some(self.text(pattern.span))),
      S::Assign(name, op, _) => ("Assign", Some(assignment(name.value.clone(), *op))),
      S::AssignAccess(lhs, op, _) => ("Assign", Some(assignment(self.text(lhs.span), *op))),
      S::While(..) => ("While", None),
      S::For(_, it, _) => ("For", Some(self.text(it.pattern.span))),
      S::With(_, name, _) => ("With", name.as_ref().map(|s| s.value.clone())),
      S::Return(_) => ("Return", None),
      S::Break(..) => ("Break", None),
      S::Continue(..) => ("Continue", None),
      S::Eval(_) => ("Eval", None),
    };
    let mut node = self.node(kind, stmt.span, label);
    let items = &mut node.children;
    match &stmt.value {
      S::Let { init, .. } => {
        let value = self.expr(init);
        node.ty = value.coerced_to.clone().or_else(|| value.ty.clone());
        items.push(value);
      }
      S::LetElse(_, init, body) => {
        items.push(self.expr(init));
        items.push(self.block(body));
      }
      S::With(manager, _, body) => {
        items.push(self.expr(manager));
        items.extend(self.context_hook(manager, "enter", "Enter"));
        items.push(self.block(body));
        items.extend(self.context_hook(manager, "exit", "Exit"));
      }
      S::While(_, tests, body) => {
        self.conditions(items, tests);
        items.push(self.block(body));
      }
      S::For(_, it, body) => {
        self.iteration(items, it);
        items.push(self.block(body));
      }
      S::AssignAccess(lhs, _, rhs) => {
        items.push(self.expr(lhs));
        items.push(self.expr(rhs));
      }
      S::Assign(_, _, value)
      | S::Eval(value)
      | S::Return(Some(value))
      | S::Break(_, Some(value)) => {
        items.push(self.expr(value));
      }
      S::Continue(..) | S::Return(None) | S::Break(_, None) => {}
    }
    node
  }

  fn context_hook(
    &mut self,
    manager: &Expr,
    method: &'static str,
    kind: &'static str,
  ) -> Option<Node> {
    let hook = self.facts.hooks.get(&(manager, method))?;
    let mut node = self.node(kind, manager.span, hook.input.clone());
    node.ty = Some(hook.result.clone());
    node.dispatch = Some(hook.dispatch);
    node.target.clone_from(&hook.target);
    Some(node)
  }

  fn iteration(&mut self, items: &mut Vec<Node>, it: &Iteration) {
    items.push(self.expr(&it.iter));
    if let Some((_, end)) = &it.end {
      items.push(self.expr(end));
    }
  }

  fn conditions(&mut self, items: &mut Vec<Node>, conditions: &[Condition]) {
    for condition in conditions {
      let value = self.expr(condition.input());
      if let Condition::Let(pattern, input) = condition {
        let mut test = self.node(
          "Let",
          pattern.span.through(input.span),
          Some(self.text(pattern.span)),
        );
        test.children.push(value);
        items.push(test);
      } else {
        items.push(value);
      }
    }
  }

  pub(super) fn expr(&mut self, expr: &Expr) -> Node {
    use ExprKind as E;
    let (kind, label) = match &expr.value {
      E::Macro(_) | E::Capture(_) => unreachable!("checked syntax has no unexpanded expressions"),
      E::Bool(_) | E::Int(_) | E::Literal(_) | E::Str(_) => ("Literal", Some(self.text(expr.span))),
      E::TilePlan(name) => ("TilePlan", Some(name.clone())),
      E::Interpolate(_) => ("Interpolate", None),
      E::Var(name) if name.value == SAFE_RECEIVER => ("Receiver", None),
      E::Var(name) if self.tile.is_some() && name.value.starts_with("tile::") => {
        ("TileIntrinsic", Some(name.value.clone()))
      }
      E::Var(name) => ("Name", Some(name.value.clone())),
      E::Variant(path, name) => (
        if self.tile.is_some() && path.name.value == "tile" {
          "TileIntrinsic"
        } else {
          "Variant"
        },
        Some(format!("{}::{}", path.name.value, name.value)),
      ),
      E::Record(path, ..) => ("Record", Some(path.name.value.clone())),
      E::Specialize(_, types) => (
        "Specialize",
        Some(
          types
            .iter()
            .map(|t| self.text(t.span))
            .collect::<Vec<_>>()
            .join(", "),
        ),
      ),
      E::Ascribe(_, ty) => ("Ascribe", Some(self.text(ty.span))),
      E::Convert(_, ty) => ("Convert", Some(self.text(ty.span))),
      E::Tuple(..) => ("Tuple", None),
      E::List(..) => ("List", None),
      E::Comprehension(..) => ("Comprehension", None),
      E::Dict(..) => ("Dict", None),
      E::Set(..) => ("Set", None),
      E::Block(..) => ("Block", None),
      E::Loop(..) => ("Loop", None),
      E::If(..) => ("If", None),
      E::Match(..) => ("Match", None),
      E::Lambda(params, _) => (
        "Lambda",
        Some(
          params
            .iter()
            .map(|(p, _)| self.text(p.span))
            .collect::<Vec<_>>()
            .join(", "),
        ),
      ),
      E::Call(..) | E::NamedCall(..) => {
        let call = expr.value.call_site().unwrap();
        let builtin = call.callee.value.call_name().and_then(|c| {
          self
            .facts
            .builtins
            .get(&std::ptr::from_ref(c.name))
            .cloned()
        });
        ("Call", builtin)
      }
      E::Spread(..) => ("Spread", None),
      E::Starred(..) => ("Starred", None),
      E::Field(_, field) => ("Field", Some(field.value.clone())),
      E::Selector(base, name) => {
        let dot = if base.is_some() { "." } else { "" };
        let scope = if name.value.contains("::") { "" } else { "::" };
        ("Selector", Some(format!("{dot}{scope}{}", name.value)))
      }
      E::Index(..) => ("Index", None),
      E::Slice(..) => ("Slice", None),
      E::Axes(..) => ("Axes", None),
      E::Range(range) => (
        "Range",
        Some(if range.inclusive { "..=" } else { ".." }.into()),
      ),
      E::Unary(op, _) => ("Unary", Some(format!("{op:?}"))),
      E::Binary(op, ..) => ("Binary", Some(format!("{op:?}"))),
      E::Is(_, target, negated) => {
        let op = if *negated { "is not" } else { "is" };
        let label = match target {
          IsTarget::TypeOrName(ty) => format!("{op} {}", self.text(ty.span)),
          IsTarget::Bool(value) => format!("{op} {}", value.value),
          IsTarget::Computed(_) => op.into(),
        };
        ("Is", Some(label))
      }
      E::Try(..) => ("Propagate", Some("!".into())),
      E::Catch(_, filter) => (
        "Catch",
        Some(
          filter
            .as_ref()
            .map_or_else(|| "Exception".into(), |ty| self.text(ty.span)),
        ),
      ),
      E::Safe(..) => ("SafeAccess", Some("?.".into())),
    };
    let mut node = self.node(kind, expr.span, label);
    if let Some(info) = self.facts.expressions.get(&std::ptr::from_ref(expr)) {
      node.ty = Some(info.ty.clone());
      node.coerced_to.clone_from(&info.coerced_to);
      node.dispatch = info.dispatch;
      node.target.clone_from(&info.target);
      node.alternatives.clone_from(&info.alternatives);
    }
    if let Some(tile) = self.tile {
      tile.annotate(expr, &mut node);
    }
    self.children(&mut node.children, &expr.value);
    node
  }

  fn children(&mut self, items: &mut Vec<Node>, kind: &ExprKind) {
    use ExprKind as E;
    match kind {
      E::Block(block) => *items = self.block(block).children,
      E::Loop(_, block) => items.push(self.block(block)),
      E::If(tests, yes, no) => {
        self.conditions(items, tests);
        items.push(self.block(yes));
        if let Some(no) = no {
          items.push(self.expr(no));
        }
      }
      E::Match(subject, arms) => {
        items.push(self.expr(subject));
        for arm in arms {
          let mut node = self.node(
            "Arm",
            arm.pattern.span.through(arm.body.span),
            Some(self.text(arm.pattern.span)),
          );
          self.conditions(&mut node.children, &arm.guard);
          node.children.push(self.expr(&arm.body));
          items.push(node);
        }
      }
      E::Lambda(_, body) => items.push(match body.as_ref() {
        LambdaBody::Expression(value) => self.expr(value),
        LambdaBody::Block { body, .. } => self.block(body),
      }),
      E::Comprehension(result, generators) => {
        match result.as_ref() {
          Projection::List(e) | Projection::Set(e) => items.push(self.expr(e)),
          Projection::Dict(k, v) => {
            items.push(self.expr(k));
            items.push(self.expr(v));
          }
        }
        for generator in generators {
          let it = &generator.iteration;
          let mut node = self.node(
            "For",
            it.pattern.span.through(it.iter.span),
            Some(self.text(it.pattern.span)),
          );
          self.iteration(&mut node.children, it);
          self.conditions(&mut node.children, &generator.guards);
          items.push(node);
        }
      }
      E::NamedCall(call) => {
        items.push(self.expr(&call.callee));
        items.extend(call.positional.iter().map(|e| self.expr(e)));
        self.fields(items, &call.named);
      }
      E::Record(_, fields, base) => {
        self.fields(items, fields);
        if let Some(base) = base {
          items.push(self.expr(base));
        }
      }
      _ => {
        kind.visit_operands(|e| {
          items.push(self.expr(e));
          true
        });
      }
    }
  }

  fn fields(&mut self, items: &mut Vec<Node>, fields: &[(Ident, Expr)]) {
    for (name, value) in fields {
      let mut node = self.node(
        "Argument",
        name.span.through(value.span),
        Some(name.value.clone()),
      );
      node.children.push(self.expr(value));
      items.push(node);
    }
  }
}

fn assignment(name: String, op: Option<Binary>) -> String {
  match op {
    None => name,
    Some(op) => format!("{name} ({op:?})"),
  }
}
