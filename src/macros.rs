//! Expand parsed templates once the package has bound all its imports.
//! The checker and emitters see ordinary source expressions and functions.

use crate::{Diagnostic, Span, package::Scopes, parser::MAX_NESTING, syntax::*};
use std::collections::BTreeMap;

mod walk;

type Result<T> = std::result::Result<T, Diagnostic>;
// Each arm of the recursive syntax walk can propagate several errors.
// Keep those temporaries pointer-sized even in unoptimized builds.
type Walk = std::result::Result<(), Box<Diagnostic>>;
type Definitions = BTreeMap<String, (Span, MacroDefinition)>;
const MAX_ACTIVE: usize = 32;
const MAX_EXPANSIONS: usize = 4096;
const MAX_COST: usize = 4 * 1024 * 1024;
const EXPR_COST: usize = 16;

impl Module {
  // Template occurrences point at earlier contexts. A splice keeps
  // the context of the original argument or annotated function body.
  pub(crate) fn trace_macro(&self, mut error: Diagnostic) -> Diagnostic {
    let mut context = error.span.expansion;
    while context != 0 {
      let Some(site) = self.macro_sites.get(context as usize - 1) else {
        break;
      };
      error.expansions.push(site.clone());
      context = site.span.expansion;
    }
    error
  }
}

pub(crate) fn expand(module: &mut Module) -> Result<()> {
  expand_items(module).map_err(|error| module.trace_macro(*error))
}

fn expand_items(module: &mut Module) -> Walk {
  let mut definitions = Definitions::new();
  for item in module
    .items
    .extract_if(.., |item| matches!(item.kind, ItemKind::Macro(_)))
  {
    let ItemKind::Macro(def) = item.kind else {
      unreachable!()
    };
    let name = item.name;
    if let Some((first, _)) = definitions.get(&name.value) {
      return Err(duplicate(&name, *first).into());
    }
    definitions.insert(name.value, (name.span, def));
  }
  if !definitions.is_empty() {
    for item in &module.items {
      if item.implementation().is_none()
        && let Some((first, _)) = definitions.get(&item.name.value)
      {
        return Err(duplicate(&item.name, *first).into());
      }
    }
  }
  let mut engine = Engine {
    scopes: &module.scopes,
    definitions: &definitions,
    active: vec![],
    sites: &mut module.macro_sites,
    depth: 0,
    remaining: MAX_COST,
  };
  for item in &mut module.items {
    if !std::mem::take(&mut item.macro_calls) {
      continue;
    }
    let mut source = Expansion::new(&mut engine, 0, vec![], None);
    match &mut item.kind {
      ItemKind::Function {
        body,
        attributes,
        defaults,
        ..
      } => {
        for default in defaults {
          if let ParameterDefault::Expression(expr) = default {
            source.expr(expr, 0)?;
          }
        }
        source.size = Size::new(body.span);
        source.block(body, 0)?;
        let mut size = source.size;
        for mut call in attributes.drain(..).rev() {
          let span = body.span;
          let previous = std::mem::replace(
            body,
            Block {
              span,
              stmts: vec![],
              tail: None,
            },
          );
          let declaration = Declaration {
            name: item.name.value.rsplit("::").next().unwrap(),
            body: Some(Box::new(Expanded {
              node: span.at(ExprKind::Block(previous)),
              size,
            })),
          };
          let result = source.apply(&mut call, Some(declaration))?;
          size = result.size;
          *body = match result.node.value {
            ExprKind::Block(block) => block,
            _ => Block {
              span,
              stmts: vec![],
              tail: Some(Box::new(result.node)),
            },
          };
        }
      }
      ItemKind::Const(_, expr) => source.expr(expr, 0)?,
      _ => (),
    }
  }
  Ok(())
}

fn duplicate(name: &Ident, previous: Span) -> Diagnostic {
  name
    .span
    .error(format!("duplicate package name `{}`", name.value))
    .previous(previous)
}

// Account for source bytes and syntax nodes before copying any expanded
// argument. A doubling template can reach the limit in very few calls.
#[derive(Clone, Copy, Default)]
struct Size {
  cost: usize,
  height: usize,
}

impl Size {
  fn new(span: Span) -> Self {
    Self {
      cost: span.end - span.start,
      height: 0,
    }
  }

  fn include(&mut self, child: Self, depth: usize, span: Span) -> Result<()> {
    self.height = self.height.max(depth + child.height);
    self.cost += child.cost;
    if self.height > MAX_NESTING {
      return Err(span.error("macro expansion exceeds the expression nesting limit"));
    }
    Ok(())
  }
}

struct Expanded {
  node: Expr,
  size: Size,
}

struct Declaration<'a> {
  name: &'a str,
  body: Option<Box<Expanded>>,
}

struct Engine<'a> {
  scopes: &'a Scopes,
  definitions: &'a Definitions,
  active: Vec<&'a str>,
  sites: &'a mut Vec<Ident>,
  depth: usize,
  remaining: usize,
}

impl<'a> Engine<'a> {
  fn builtin_try(&self, name: &Ident) -> bool {
    self.scopes.operation(&name.value, name.span) == "try"
      && !self
        .scopes
        .ident(name)
        .is_some_and(|key| self.definitions.contains_key(key))
  }

  fn lookup(&self, name: &Ident, declaration: bool) -> Result<(&'a str, &'a MacroDefinition)> {
    let found = self
      .scopes
      .ident(name)
      .and_then(|key| self.definitions.get_key_value(key));
    let Some((key, (_, def))) = found else {
      let kind = if declaration { "attribute" } else { "macro" };
      let error = name.span.error(format!("unknown {kind} `{}`", name.value));
      return Err(self.scopes.suggest_import(error, &name.value, |key| {
        self
          .definitions
          .get(key)
          .is_some_and(|(_, def)| def.declaration == declaration)
      }));
    };
    if def.declaration != declaration {
      let n = &name.value;
      return Err(if declaration {
        name
          .span
          .error(format!("`{n}` is an expression macro"))
          .help(format!("Use `#{n}(...)` in an expression."))
      } else {
        name
          .span
          .error(format!("`{n}` is a declaration macro"))
          .help(format!("Write `#[{n}]` above a function."))
      });
    }
    if self.active.contains(&key.as_str()) {
      return Err(
        name
          .span
          .error(format!("recursive expansion of macro `{}`", name.value)),
      );
    }
    Ok((key, def))
  }

  fn charge(&mut self, cost: usize, span: Span) -> Result<()> {
    self.remaining = self.remaining.checked_sub(cost).ok_or_else(|| {
      span
        .error("macro expansion exceeds the package size limit")
        .help("Bind repeated arguments to local variables in the template.")
    })?;
    Ok(())
  }

  // Bound the traversal before descending. Checking the final expression
  // height on return is too late if several templates nest loop bodies.
  fn descend(&mut self, span: Span) -> Result<()> {
    if self.depth >= MAX_NESTING * 2 {
      return Err(span.error("macro expansion nesting limit exceeded"));
    }
    self.depth += 1;
    Ok(())
  }
}

// One frame for source code, or for a single instantiation of a template.
// Each argument has already expanded in its own lexical context.
struct Expansion<'e, 'a> {
  engine: &'e mut Engine<'a>,
  context: u32,
  args: Vec<Expanded>,
  type_args: Vec<Type>,
  declaration: Option<Declaration<'e>>,
  size: Size,
}

impl<'e, 'a> Expansion<'e, 'a> {
  fn new(
    engine: &'e mut Engine<'a>,
    context: u32,
    args: Vec<Expanded>,
    declaration: Option<Declaration<'e>>,
  ) -> Self {
    Self {
      engine,
      context,
      args,
      type_args: Vec::new(),
      declaration,
      size: Size::default(),
    }
  }

  fn argument(&mut self, mut node: Expr) -> Result<Expanded> {
    let outer = std::mem::replace(&mut self.size, Size::new(node.span));
    self.expr(&mut node, 0).map_err(|error| *error)?;
    let size = std::mem::replace(&mut self.size, outer);
    Ok(Expanded { node, size })
  }

  fn arguments(&mut self, call: &mut MacroCall, def: &MacroDefinition) -> Result<Vec<Expanded>> {
    let mut args = Vec::with_capacity(def.params.len());
    let name = &call.name;
    if call.positional.len() > def.params.len() {
      return Err(
        name
          .span
          .error(format!("too many arguments for macro `{}`", name.value)),
      );
    }
    for expr in call.positional.drain(..) {
      args.push(Some(self.argument(expr)?));
    }
    args.resize_with(def.params.len(), || None);
    for (mut label, expr) in call.named.drain(..) {
      self.ident(&mut label);
      let Some(slot) = def.params.iter().position(|p| p.value == label.value) else {
        return Err(
          label
            .span
            .error(format!("unknown macro argument `{}`", label.value)),
        );
      };
      if args[slot].is_some() {
        return Err(
          label
            .span
            .error(format!("duplicate macro argument `{}`", label.value)),
        );
      }
      args[slot] = Some(self.argument(expr)?);
    }
    args
      .into_iter()
      .zip(&def.params)
      .map(|(arg, param)| {
        arg.ok_or_else(|| {
          name.span.error(format!(
            "missing argument `{}` for macro `{}`",
            param.value, name.value
          ))
        })
      })
      .collect()
  }

  fn apply(
    &mut self,
    call: &mut MacroCall,
    declaration: Option<Declaration<'_>>,
  ) -> Result<Box<Expanded>> {
    self.ident(&mut call.name);
    let span = call.name.span;
    let (key, def) = self.engine.lookup(&call.name, declaration.is_some())?;
    if call.types.len() != def.type_params.len() {
      return Err(span.error(format!(
        "macro `{}` expects {} type argument{}, found {}",
        call.name.value,
        def.type_params.len(),
        if def.type_params.len() == 1 { "" } else { "s" },
        call.types.len()
      )));
    }
    self.types(&mut call.types).map_err(|e| *e)?;
    let args = self.arguments(call, def)?;
    if self.engine.active.len() >= MAX_ACTIVE || self.engine.sites.len() >= MAX_EXPANSIONS {
      return Err(span.error("macro expansion limit exceeded"));
    }
    let size = Size::new(def.body.span);
    self.engine.charge(size.cost, span)?;
    self
      .engine
      .sites
      .push(span.at(std::mem::take(&mut call.name.value)));
    self.engine.active.push(key);
    let context = self.engine.sites.len() as u32;
    let mut nested = Expansion::new(self.engine, context, args, declaration);
    nested.size = size;
    nested.type_args = std::mem::take(&mut call.types);
    let mut body = def.body.clone();
    let mut node = if body.stmts.is_empty()
      && let Some(tail) = body.tail.take()
    {
      tail
    } else {
      Box::new(body.span.at(ExprKind::Block(body)))
    };
    nested.expr(&mut node, 0).map_err(|error| *error)?;
    let size = nested.size;
    self.engine.active.pop();
    Ok(Box::new(Expanded { node: *node, size }))
  }

  fn capture(&mut self, capture: Capture, span: Span) -> Result<Box<Expanded>> {
    match capture {
      Capture::Argument(index) => {
        let arg = &self.args[index];
        self.engine.charge(arg.size.cost, span)?;
        Ok(Box::new(Expanded {
          node: arg.node.clone(),
          size: arg.size,
        }))
      }
      Capture::FunctionName => {
        let name = self.declaration.as_ref().unwrap().name;
        self.engine.charge(name.len(), span)?;
        Ok(Box::new(Expanded {
          node: span.at(ExprKind::Str(name.into())),
          size: Size {
            cost: name.len(),
            height: 1,
          },
        }))
      }
      Capture::FunctionBody => Ok(self.declaration.as_mut().unwrap().body.take().unwrap()),
    }
  }

  fn expr(&mut self, expr: &mut Expr, depth: usize) -> Walk {
    expr.span.expansion = self.context;
    self.engine.descend(expr.span)?;
    if let ExprKind::Macro(call) = &mut expr.value
      && self.engine.builtin_try(&call.name)
    {
      if !call.types.is_empty()
        || !call.named.is_empty()
        || !(1..=2).contains(&call.positional.len())
      {
        return Err(
          call
            .name
            .span
            .error("expected `#try(expression)` or `#try(expression, ExceptionType)`")
            .into(),
        );
      }
      let filter = if call.positional.len() == 2 {
        let mut arg = call.positional.pop().unwrap();
        self.expr(&mut arg, depth + 1)?;
        Some(Box::new(filter_type(arg)?))
      } else {
        None
      };
      expr.value = ExprKind::Catch(Box::new(call.positional.pop().unwrap()), filter);
    }
    let output = match &mut expr.value {
      ExprKind::Capture(capture) => Some(self.capture(*capture, expr.span)?),
      ExprKind::Macro(call) => Some(self.apply(call, None)?),
      _ => None,
    };
    if let Some(result) = output {
      self.size.include(result.size, depth, expr.span)?;
      *expr = result.node;
    } else {
      self.size.include(
        Size {
          cost: EXPR_COST,
          height: 1,
        },
        depth,
        expr.span,
      )?;
      if self.context != 0 {
        self.engine.charge(EXPR_COST, expr.span)?;
      }
      self.children(&mut expr.value, depth + 1)?;
    }
    self.engine.depth -= 1;
    Ok(())
  }
}

// Parse the filter after resolving the macro. A local template named
// try still has ordinary expression arguments, as do its splices.
fn filter_type(expr: Expr) -> Result<Type> {
  let ty = match expr.value {
    ExprKind::Var(name) => TypeKind::Named(name.value, vec![]),
    ExprKind::Variant(path, name) if path.args.is_empty() => {
      TypeKind::Named(format!("{}::{}", path.name.value, name.value), vec![])
    }
    ExprKind::Binary(Binary::BitOr, left, right) => {
      TypeKind::Union(vec![filter_type(*left)?, filter_type(*right)?])
    }
    _ => {
      return Err(
        expr
          .span
          .error("expected an exception type or a union of exception types"),
      );
    }
  };
  Ok(expr.span.at(ty))
}
