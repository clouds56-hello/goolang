use crate::lexer::{Token, is_ident_start, lex};
use crate::package::Scopes;
use crate::syntax::*;
use crate::{Diagnostic, Span, Spanned};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;

mod attributes;
mod imports;
mod macros;
mod pyi;
mod python_class;

type Result<T> = std::result::Result<T, Diagnostic>;
type Arguments = (Vec<Expr>, Vec<(Ident, Expr)>);

/// Parse a single source. Package compilation parses each file independently.
pub fn parse(source: &str) -> Result<Module> {
  let module = parse_file(SourceTokens::new(source, 0)?, &Scopes::default())?;
  if module.items.iter().any(|item| item.tile().is_some()) {
    return crate::Package::single(source).parse();
  }
  finish(module)
}

pub(crate) fn finish(mut module: Module) -> Result<Module> {
  // Omitted types require a Python host, but introduce no lexical name or
  // runtime module import. Include private items and local dependencies.
  if module.items.iter().any(|item| match &item.kind {
    ItemKind::Function { params, .. } => params
      .iter()
      .any(|(_, ty)| matches!(ty.value, TypeKind::ImplicitPython)),
    _ => false,
  }) {
    module.scopes.python_imports.get_or_insert_default();
  }
  crate::macros::expand(&mut module)?;
  crate::tilelang::expand(&mut module).map_err(|e| module.trace_macro(e))?;
  Ok(module)
}

// Only type declarations can own members through a qualified type path.
// An ordinary import only shadows a file locally.
pub(crate) struct SourceTokens<'s> {
  source: &'s str,
  tokens: Vec<Spanned<Token<'s>>>,
  pub types: BTreeSet<String>,
  pub has_reexports: bool,
}

impl<'s> SourceTokens<'s> {
  pub fn new(source: &'s str, file: usize) -> Result<Self> {
    let tokens = lex(source, file)?;
    let mut types = BTreeSet::new();
    let mut has_reexports = false;
    for pair in tokens.windows(2) {
      match pair[0].value.text() {
        "type" | "enum" | "struct" | "interface" => {
          types.insert(pair[1].value.text().to_owned());
        }
        "pub" if pair[1].value.text() == "use" => has_reexports = true,
        _ => (),
      }
    }
    Ok(Self {
      source,
      tokens,
      types,
      has_reexports,
    })
  }
}

pub(crate) fn parse_file(input: SourceTokens<'_>, scopes: &Scopes) -> Result<Module> {
  let mut parser = Parser {
    source: input.source,
    tokens: input.tokens,
    scopes,
    path_heads: input
      .types
      .into_iter()
      .map(|name| (name, PathHead::Item))
      .collect(),
    block_heads: BTreeMap::new(),
    block_imports: Vec::new(),
    standard_path: None,
    angle_splits: None,
    pos: 0,
    depth: 0,
    height: 0,
    implementation: None,
    template: None,
    macro_calls: false,
  };
  parser.collect_imports();
  let mut module = Module::default();
  while !parser.eof() {
    if parser.starts_reexport() {
      parser.pos += 2;
      parser.imports(&mut module.imports, true)?;
    } else if parser.eat("use") {
      parser.imports(&mut module.imports, false)?;
    } else if parser.starts_python_class() {
      parser.python_class(&mut module)?;
    } else if parser.starts_pyi() {
      parser.pyi(&mut module)?;
    } else if parser.eat("impl") {
      parser.implementation(&mut module.items)?;
    } else {
      module.items.push(parser.item()?);
    }
  }
  // Blocks finish inside out. Resolve outer imports before their shadows.
  parser
    .block_imports
    .sort_unstable_by_key(|block| block.span.start);
  module.block_imports = parser.block_imports;
  module.standard_paths.extend(parser.standard_path);
  Ok(module)
}

struct Parser<'s> {
  source: &'s str,
  tokens: Vec<Spanned<Token<'s>>>,
  scopes: &'s Scopes,
  path_heads: BTreeMap<String, PathHead>,
  block_heads: BTreeMap<usize, BTreeMap<String, PathHead>>,
  block_imports: Vec<BlockImports>,
  standard_path: Option<Span>,
  // Track token splits during a tentative type parse.
  angle_splits: Option<Vec<(usize, Spanned<Token<'s>>)>>,
  pos: usize,
  depth: usize,
  // Deepest expression parsed in the current subtree. A chain parsed
  // iteratively can be much taller than the parser's own call stack.
  height: usize,
  implementation: Option<(Ident, Vec<Ident>)>,
  template: Option<Box<macros::Template>>,
  macro_calls: bool,
}

enum PathHead {
  Item,
  Module,
  Python,
}

impl PathHead {
  fn is_module(&self) -> bool {
    matches!(self, Self::Module | Self::Python)
  }
}

enum PathUse {
  Type,
  Record,
  Value,
  Function,
}

pub(crate) const MAX_NESTING: usize = 64;
const AND_BP: u8 = 3;
const RANGE_BP: u8 = 9;
const POWER_BP: u8 = 13;

// Direct iterations, subscripts and record updates own their top-level `..`.
// A nested parenthesized expression, block or argument has its own mode.
#[derive(Clone, Copy)]
struct ExprMode {
  free: bool,
  ranges: bool,
}

impl ExprMode {
  fn value(free: bool) -> Self {
    Self { free, ranges: true }
  }

  fn bound(free: bool) -> Self {
    Self {
      free,
      ranges: false,
    }
  }
}

const KEYWORDS: &[&str] = &[
  "pub", "multi", "fn", "const", "type", "enum", "struct", "let", "mut", "return", "if", "else",
  "match", "for", "in", "while", "break", "continue", "true", "false", "True", "False", "None",
  "is",
];

pub(crate) fn valid_identifier(name: &str) -> bool {
  let mut chars = name.chars();
  chars.next().is_some_and(is_ident_start)
    && chars.all(unicode_ident::is_xid_continue)
    && !KEYWORDS.contains(&name)
}

impl<'s> Parser<'s> {
  fn token(&self) -> &Token<'s> {
    &self.tokens[self.pos].value
  }
  fn text(&self) -> &'s str {
    self.token().text()
  }
  fn span(&self) -> Span {
    self.tokens[self.pos].span
  }
  fn since(&self, start: Span) -> Span {
    start.through(self.tokens[self.pos - 1].span)
  }
  fn eof(&self) -> bool {
    self.token() == &Token::End
  }
  fn eat(&mut self, s: &str) -> bool {
    if self.text() == s {
      self.pos += 1;
      true
    } else {
      false
    }
  }

  fn expect(&mut self, s: &str) -> Result<()> {
    if self.eat(s) {
      Ok(())
    } else {
      Err(self.span().error(format!("expected `{s}`")))
    }
  }

  fn ident(&mut self) -> Result<Ident> {
    if KEYWORDS.contains(&self.text()) {
      return Err(self.span().error("expected an identifier"));
    }
    self.word()
  }

  // A selector or named argument describes an existing API. It never
  // declares a name in Goo, so the Python spelling may be a keyword.
  fn word(&mut self) -> Result<Ident> {
    let name = self.text();
    if !name.starts_with(is_ident_start) {
      return Err(self.span().error("expected an identifier"));
    }
    let ident = self.span().at(name.to_owned());
    self.pos += 1;
    Ok(ident)
  }

  fn type_or_variant(&mut self) -> Result<Ident> {
    let span = self.span();
    if self.eat("None") {
      Ok(span.at("None".to_owned()))
    } else {
      self.ident()
    }
  }

  // A file alias names exactly one source. After alias::Type the
  // next segment selects a member even if alias/Type.goo also exists.
  fn module_prefix(&self, name: &Ident) -> bool {
    if let Some((head, _)) = name.value.split_once("::") {
      if head != "package" && self.path_heads.get(head).is_some_and(PathHead::is_module) {
        return false;
      }
    } else if let Some(head) = self.path_heads.get(&name.value) {
      return head.is_module();
    }
    self.scopes.has_module(&name.value, name.span)
  }

  // In dep::file::Type::<T>::member the specialization belongs to
  // the type, even if the file is missing its import. Look past the
  // type arguments without consuming them or splitting a >> token.
  fn specialized_owner(&self, record: bool) -> bool {
    let mut depth = 1usize;
    for pair in self.tokens[self.pos + 4..].windows(2) {
      match pair[0].value.text() {
        "<" => depth += 1,
        ">" => depth -= 1,
        ">>" if depth >= 2 => depth -= 2,
        ";" | "{" | "}" | ">>" => return false,
        _ => continue,
      }
      if depth == 0 {
        let after = pair[1].value.text();
        return after == "::" || (record && after == "{");
      }
    }
    false
  }

  // Leave the last component of Type::member for the member parser.
  // A longer path can name its owner even in a standalone parse with
  // no package loaded. Never consume the :: before type arguments.
  fn path_name(&mut self, kind: PathUse) -> Result<Ident> {
    let mut name = self.ident()?;
    while self.text() == "::" {
      let next = self.tokens[self.pos + 1].value.text();
      let singleton = next == "None" && self.module_prefix(&name);
      if !valid_identifier(next) && !singleton {
        // A module can expose the singleton None. Leave Type::None
        // to the variant parser. Other keywords require a Python owner.
        let python = matches!(self.path_heads.get(&name.value), Some(PathHead::Python));
        if !python || matches!(kind, PathUse::Type) || !KEYWORDS.contains(&next) {
          break;
        }
      }
      let after = self.tokens[self.pos + 2].value.text();
      let another = after == "::" && self.tokens[self.pos + 3].value.text() != "<";
      if !another
        && !matches!(kind, PathUse::Type | PathUse::Function)
        && !(after == "{" && matches!(kind, PathUse::Record))
        && !self.module_prefix(&name)
        && !(after == "::" && self.specialized_owner(matches!(kind, PathUse::Record)))
      {
        break;
      }
      self.pos += 1;
      let part = self.word()?;
      name.value.push_str("::");
      name.value.push_str(&part.value);
      name.span = name.span.through(part.span);
    }
    if self.standard_path.is_none()
      && !self.path_heads.contains_key("std")
      && Scopes::standard_source_path(&name.value)
    {
      self.standard_path = Some(name.span);
    }
    Ok(name)
  }

  fn nested<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
    if self.depth >= MAX_NESTING {
      return Err(self.span().error("nesting limit exceeded"));
    }
    self.depth += 1;
    let value = f(self);
    self.depth -= 1;
    value
  }

  fn comma_list<T>(
    &mut self,
    end: &str,
    mut parse: impl FnMut(&mut Self) -> Result<T>,
  ) -> Result<Vec<T>> {
    let mut result = Vec::new();
    while !self.eat(end) {
      result.push(parse(self)?);
      if self.eat(end) {
        break;
      }
      self.expect(",")?;
    }
    Ok(result)
  }

  fn reject_default(&self) -> Result<()> {
    if self.text() == "=" {
      return Err(
        self
          .span()
          .error("only declared function parameters can have defaults"),
      );
    }
    Ok(())
  }

  fn required_type(&mut self) -> Result<Type> {
    let ty = self.ty()?;
    self.reject_default()?;
    Ok(ty)
  }

  fn param(&mut self) -> Result<(Ident, Type)> {
    let name = self.ident()?;
    self.expect(":")?;
    Ok((name, self.ty()?))
  }

  // Only a name after `using` marks a callback. In particular,
  // `using: i32` and `using { n }: using` remain ordinary patterns.
  fn using_parameter(&mut self) -> Result<Option<(Ident, Type)>> {
    if self.text() != "using" {
      return Ok(None);
    }
    let next = self.tokens[self.pos + 1].value.text();
    if next == "mut" {
      return Err(
        self.tokens[self.pos + 1]
          .span
          .error("parameters are immutable"),
      );
    }
    if !valid_identifier(next) {
      return Ok(None);
    }
    self.pos += 1;
    let name = self.ident()?;
    if name.value == "_" {
      return Err(name.span.error("a `using` parameter needs a callback name"));
    }
    if name.value == "self" && self.text() != ":" {
      return Err(name.span.error("a receiver cannot be a `using` parameter"));
    }
    if self.text() != ":" {
      return Err(
        self
          .span()
          .error("expected `:` after the single callback name"),
      );
    }
    self.pos += 1;
    let ty = self.ty()?;
    if self.text() == "=" {
      return Err(
        self
          .span()
          .error("a `using` parameter cannot also have a default expression"),
      );
    }
    Ok(Some((name, ty)))
  }

  fn function_parameter(
    &mut self,
    owner: Option<&mut Implementation>,
    first: bool,
    python_method: bool,
  ) -> Result<(Pattern, Type)> {
    let next = self.tokens.get(self.pos + 1).map(|t| t.value.text());
    if matches!(self.text(), "&" | "mut") && next == Some("self") {
      return Err(self.span().error("write the receiver as `self`"));
    }
    // An exported Python method has an ordinary first input. Its bare
    // self follows the same inference rules as any other omitted type.
    let bare_self = self.text() == "self" && !matches!(next, Some(":" | "@"));
    if !bare_self || (python_method && first) {
      let pattern = self.parameter_pattern()?;
      if matches!(self.text(), "," | ")" | "=") && matches!(pattern.value, PatternKind::Bind(..)) {
        let ty = pattern.span.at(TypeKind::ImplicitPython);
        return Ok((pattern, ty));
      }
      self.expect(":")?;
      return Ok((pattern, self.ty()?));
    }
    let name = self.ident()?;
    let span = name.span;
    if !first && (owner.is_some() || python_method) {
      return Err(span.error("the receiver must be the first parameter"));
    }
    let Some(owner) = owner else {
      return Err(span.error("a receiver requires an impl block or a `#[python(method)]` export"));
    };
    if self.text() == "=" {
      return Err(span.error("a receiver cannot have a default"));
    }
    owner.receiver = true;
    let path = self.type_path(span.at("Self".to_owned()), vec![])?;
    let pattern = span.at(PatternKind::Bind(name, false));
    Ok((
      pattern,
      span.at(TypeKind::Named(path.name.value, path.args)),
    ))
  }

  fn angle_list<T>(&mut self, mut parse: impl FnMut(&mut Self) -> Result<T>) -> Result<Vec<T>> {
    if !self.eat("<") {
      return Ok(Vec::new());
    }
    let mut args = vec![parse(self)?];
    while self.eat(",") && !self.text().starts_with('>') {
      args.push(parse(self)?);
    }
    // In a type argument list a closing angle can be immediately
    // followed by another angle or by a binding's equals sign.
    if matches!(self.text(), ">>" | ">=") {
      if let Some(splits) = &mut self.angle_splits {
        splits.push((self.pos, self.tokens[self.pos].clone()));
      }
      let span = self.span();
      let rest = Span {
        start: span.start + 1,
        ..span
      }
      .at(Token::Text(&self.text()[1..]));
      self.tokens[self.pos] = Span {
        end: span.start + 1,
        ..span
      }
      .at(Token::Text(">"));
      self.tokens.insert(self.pos + 1, rest);
    }
    self.expect(">")?;
    Ok(args)
  }

  // Defaults belong to type declarations. An impl still lists all
  // parameters of its owner, and function arguments use inference.
  fn type_parameters(&mut self) -> Result<TypeParameters> {
    let mut defaults = Vec::new();
    let names = self.angle_list(|p| {
      let name = p.ident()?;
      if p.eat("=") {
        defaults.push(p.ty()?);
      } else if !defaults.is_empty() {
        return Err(
          name
            .span
            .error("a required type parameter cannot follow a default")
            .help("Move the required parameters first or give this parameter a default type."),
        );
      }
      Ok(name)
    })?;
    Ok(TypeParameters { names, defaults })
  }

  // In expression position `::<` is unambiguous even when the name
  // resolves to a declaration in a different file.
  fn explicit_arguments(
    &mut self,
    parse: impl FnMut(&mut Self) -> Result<Type>,
  ) -> Result<Vec<Type>> {
    if self.text() == "::" && self.tokens[self.pos + 1].value.text() == "<" {
      self.pos += 1;
      if self.tokens[self.pos + 1].value.text().starts_with('>') {
        return Err(self.span().error("expected at least one type argument"));
      }
      self.angle_list(parse)
    } else {
      Ok(Vec::new())
    }
  }

  fn type_arguments(&mut self) -> Result<Vec<Type>> {
    self.explicit_arguments(Self::ty)
  }

  fn specialization_arguments(&mut self) -> Result<Vec<Type>> {
    // Parse each slot separately so `::<_, 64>` and `::<64, _>` both
    // reach lexical resolution. Only a tile kernel consumes sizes.
    self.explicit_arguments(|p| match p.token() {
      Token::Int(_) | Token::Text("-") => Ok(p.span().at(TypeKind::Const(p.tile_size()?))),
      _ => p.ty(),
    })
  }

  fn parameter_name(&mut self) -> Result<Ident> {
    let name = self.ident()?;
    if self.text() == "=" {
      return Err(
        self
          .span()
          .error("type parameter defaults belong on a struct, enum or type alias")
          .help("List the parameter name here. Supply a type on the call or let Goo infer it."),
      );
    }
    Ok(name)
  }

  fn implementation(&mut self, items: &mut Vec<Item>) -> Result<()> {
    let params = self.angle_list(Self::parameter_name)?;
    let name = self.path_name(PathUse::Type)?;
    let args = self.angle_list(Self::parameter_name)?;
    if !args
      .iter()
      .map(|p| &p.value)
      .eq(params.iter().map(|p| &p.value))
    {
      return Err(
        name
          .span
          .error("impl target must list its type parameters in order")
          .help("Use `impl<T> Name<T>` for a type with one parameter."),
      );
    }
    self.expect("{")?;
    if self.text() == "}" {
      return Err(
        self
          .span()
          .error("an impl block needs at least one function"),
      );
    }
    self.implementation = Some((name, params));
    while !self.eat("}") {
      if self.eof() {
        return Err(self.span().error("expected `}` after associated functions"));
      }
      items.push(self.item()?);
    }
    self.implementation = None;
    Ok(())
  }

  // Expand Self while the enclosing implementation is still known.
  // Keep the use-site span for errors and package name lookup.
  fn type_path(&self, name: Ident, args: Vec<Type>) -> Result<TypePath> {
    if name.value == "Self"
      && let Some((owner, params)) = &self.implementation
    {
      if !args.is_empty() {
        return Err(
          name
            .span
            .error("`Self` already includes the impl type arguments"),
        );
      }
      let args = params
        .iter()
        .map(|p| name.span.at(TypeKind::Named(p.value.clone(), vec![])))
        .collect();
      return Ok(TypePath {
        name: name.span.at(owner.value.clone()),
        args,
      });
    }
    Ok(TypePath { name, args })
  }

  fn kernel_options(
    &mut self,
    tile: &mut Option<Box<crate::tilelang::Declaration>>,
  ) -> Result<KernelOptions> {
    let mut options = KernelOptions::default();
    if self.eat("(") {
      if self.eat("tile") {
        *tile = Some(Box::new(self.tile_options()?));
        return Ok(options);
      }
      if self.text() == ")" {
        return Err(self.span().error("expected a kernel option"));
      }
      for name in self.comma_list(")", Self::ident)? {
        match name.value.as_str() {
          "grad" if !options.grad => options.grad = true,
          "sum" if !options.sum => options.sum = true,
          "grad" | "sum" => {
            return Err(
              name
                .span
                .error(format!("duplicate kernel option `{}`", name.value)),
            );
          }
          _ => {
            return Err(
              name
                .span
                .error(format!("unknown kernel option `{}`", name.value)),
            );
          }
        }
      }
    }
    Ok(options)
  }

  fn interface(&mut self) -> Result<(Ident, ItemKind)> {
    let name = self.ident()?;
    let generics = self.type_parameters()?;
    self.expect("{")?;
    let mut methods = Vec::new();
    while !self.eat("}") {
      let start = self.span();
      let attributes::Attributes {
        test,
        kernel,
        tile: _,
        target,
        protocol,
        native_status,
        transparent,
        python_defaults,
        python_method,
        custom,
      } = self.attributes()?;
      if test
        || kernel.is_some()
        || target.is_some()
        || native_status.is_some()
        || transparent.is_some()
        || python_defaults.is_some()
        || python_method.is_some()
        || !custom.is_empty()
      {
        return Err(start.error("an interface method only accepts `#[protocol]`"));
      }
      self.expect("fn")?;
      let method = self.ident()?;
      self.expect("(")?;
      if !self.eat("self") || !matches!(self.text(), "," | ")") {
        return Err(
          self
            .span()
            .error("an interface method must begin with `self`"),
        );
      }
      let params = if self.eat(")") {
        Vec::new()
      } else {
        self.expect(",")?;
        self.comma_list(")", |p| {
          let param = p.param()?;
          p.reject_default()?;
          Ok(param)
        })?
      };
      let result = if self.eat("->") {
        self.ty()?
      } else {
        method.span.at(TypeKind::OmittedResult)
      };
      self.expect(";")?;
      methods.push(InterfaceMethod {
        name: method,
        protocol,
        params,
        result,
      });
    }
    Ok((name, ItemKind::Interface(generics, methods)))
  }

  fn native_symbol(&mut self) -> Result<(Ident, Ident)> {
    self.expect("::")?;
    let library = self.ident()?;
    self.expect("::")?;
    let symbol = self.word()?;
    if !symbol.value.is_ascii() {
      return Err(
        symbol
          .span
          .error("a native symbol requires an ASCII identifier"),
      );
    }
    Ok((library, symbol))
  }

  fn item(&mut self) -> Result<Item> {
    let attributes::Attributes {
      test,
      kernel,
      mut tile,
      target,
      protocol,
      native_status,
      transparent,
      python_defaults,
      python_method,
      custom,
    } = self.attributes()?;
    self.macro_calls |= !custom.is_empty();
    let public = self.eat("pub");
    let multi = self.eat("multi");
    if target.is_some()
      && (self.text() != "fn" || test || kernel.is_some() || multi || self.implementation.is_some())
    {
      return Err(
        self
          .span()
          .error("`#[target(...)]` requires an ordinary package function")
          .help("Select the target on a function called by the host or a test."),
      );
    }
    if let Some(span) = native_status
      && self.text() != "fn"
    {
      return Err(span.error("`#[native(status)]` requires a native function"));
    }
    if let Some(span) = transparent
      && self.text() != "enum"
    {
      return Err(span.error("`#[transparent]` requires an enum"));
    }
    let python = python_defaults
      .map(|span| (span, "defaults"))
      .or_else(|| python_method.map(|span| (span, "method")));
    if let Some((span, option)) = python
      && (!public
        || self.text() != "fn"
        || self.implementation.is_some()
        || test
        || kernel.is_some()
        || multi)
    {
      return Err(
        span
          .error(format!(
            "`#[python({option})]` requires an ordinary public function"
          ))
          .help("Use a package-level `pub fn` with a Goo body."),
      );
    }
    if let Some(attr) = custom.first()
      && self.text() != "fn"
    {
      return Err(
        attr
          .name
          .span
          .error("a declaration macro requires a function"),
      );
    }
    if let Some(role) = &protocol
      && (self.implementation.is_none() || self.text() != "fn")
    {
      return Err(
        role
          .span
          .error("`#[protocol]` requires a receiver method")
          .help("Put the attribute on a method taking `self` in an `impl` block."),
      );
    }
    if self.implementation.is_some() {
      if kernel.is_some() {
        return Err(
          self
            .span()
            .error("a kernel must be declared at package scope"),
        );
      }
      if test {
        return Err(
          self
            .span()
            .error("a test function must be declared at package scope"),
        );
      }
      if self.text() != "fn" {
        return Err(
          self
            .span()
            .error("an impl block contains function declarations"),
        );
      }
    }
    let (name, kind) = if self.eat("fn") {
      let mut name = self.ident()?;
      let mut bounds = Vec::new();
      let mut slot = self
        .implementation
        .as_ref()
        .map_or(0, |(_, params)| params.len());
      let mut generics = if let Some(tile) = &mut tile
        && self.text() == "<"
        && self.tokens[self.pos + 1].value.text() == "const"
      {
        tile.parameters = self.angle_list(Self::tile_parameter)?;
        Vec::new()
      } else {
        self.angle_list(|p| {
          let name = p.parameter_name()?;
          if p.eat(":") {
            bounds.push((slot, p.ty()?));
          }
          slot += 1;
          Ok(name)
        })?
      };
      let mut implementation = if let Some((owner, params)) = &self.implementation {
        if name.value == "_" {
          return Err(name.span.error("an associated function needs a name"));
        }
        name.value = format!("{}::{}", owner.value, name.value);
        generics.splice(..0, params.iter().cloned());
        if let Some(p) = generics.iter().find(|p| p.value == "Self") {
          return Err(
            p.span
              .error("a type parameter cannot shadow `Self` in an impl block"),
          );
        }
        Some(Implementation {
          target: owner.clone(),
          slots: params.len(),
          receiver: false,
          python_decorators: Vec::new(),
          protocol,
        })
      } else {
        None
      };
      self.expect("(")?;
      let first_block = self.block_imports.len();
      let mut defaults = Vec::new();
      let mut first = true;
      let params = self.comma_list(")", |p| {
        let is_first = std::mem::take(&mut first);
        if let Some((name, ty)) = p.using_parameter()? {
          defaults.push(ParameterDefault::Using(name.clone()));
          return Ok((name.span.at(PatternKind::Bind(name, false)), ty));
        }
        let (pattern, ty) =
          p.function_parameter(implementation.as_mut(), is_first, python_method.is_some())?;
        if p.eat("=") {
          defaults.push(ParameterDefault::Expression(p.expr()?));
        } else if matches!(defaults.last(), Some(ParameterDefault::Using(_))) {
          return Err(
            pattern
              .span
              .error("a required parameter cannot follow a `using` parameter")
              .help("Move required parameters before optional ones."),
          );
        } else if !defaults.is_empty() {
          return Err(
            pattern
              .span
              .error("a required parameter cannot follow a default parameter")
              .help("Move this parameter before the defaults or give it a default value."),
          );
        }
        Ok((pattern, ty))
      })?;
      let implicit = params
        .iter()
        .find(|(_, ty)| matches!(ty.value, TypeKind::ImplicitPython));
      let result = if self.eat("->") {
        self.ty()?
      } else if implicit.is_some() {
        name.span.at(TypeKind::ImplicitPython)
      } else {
        name.span.at(TypeKind::OmittedResult)
      };
      let mut requirements = Vec::new();
      if self.eat("where") {
        loop {
          requirements.push(self.ty()?);
          if !self.eat(",") || self.text() == "{" {
            break;
          }
        }
      }
      if let Some((parameter, _)) = implicit
        && (multi
          || kernel.is_some()
          || self.text() == "="
          || implementation
            .as_ref()
            .is_some_and(|i| i.protocol.is_some()))
      {
        return Err(
          parameter
            .span
            .error("this declaration requires explicit parameter types")
            .help("Omit a parameter type only on an ordinary Goo function or method with a body."),
        );
      }
      if target.is_some() && (!generics.is_empty() || self.text() == "=") {
        return Err(
          name
            .span
            .error("`#[target(...)]` requires a non-generic function with a Goo body"),
        );
      }
      let (binding, body) = if self.eat("=") {
        let attributed = test
          || kernel.is_some()
          || python.is_some()
          || !custom.is_empty()
          || implementation
            .as_ref()
            .is_some_and(|imp| imp.protocol.is_some());
        let mut target = self.ident()?;
        let (binding, span) = if target.value == "host" && self.eat("::") {
          if implementation.is_some()
            || multi
            || attributed
            || !generics.is_empty()
            || !defaults.is_empty()
          {
            return Err(name.span.error(
              "a host binding requires a plain function without attributes, generics or defaults",
            ));
          }
          let operation = self.ident()?;
          let host = Host::parse(&operation.value).ok_or_else(|| {
            operation
              .span
              .error(format!("unknown host operation `{}`", operation.value))
          })?;
          (FunctionBinding::Host(host), operation.span)
        } else if target.value == "native"
          && self.text() == "::"
          && self
            .tokens
            .get(self.pos + 2)
            .is_some_and(|t| t.value.text() == "::")
        {
          if implementation.is_some()
            || multi
            || attributed
            || !generics.is_empty()
            || !defaults.is_empty()
            || !requirements.is_empty()
          {
            return Err(name.span.error(
              "a native binding requires a plain function without attributes, generics or defaults",
            ));
          }
          let (library, symbol) = self.native_symbol()?;
          let span = target.span.through(symbol.span);
          (
            FunctionBinding::Native {
              library,
              symbol,
              checked: native_status.is_some(),
            },
            span,
          )
        } else {
          if attributed || !generics.is_empty() {
            return Err(
              name
                .span
                .error("a Python binding requires a non-generic function without attributes"),
            );
          }
          if self.eat("::") {
            let member = self.word()?;
            target.value.push_str("::");
            target.value.push_str(&member.value);
            target.span = target.span.through(member.span);
          }
          let span = target.span;
          (FunctionBinding::Python(target), span)
        };
        self.expect(";")?;
        (
          Some(binding),
          Block {
            span,
            stmts: vec![],
            tail: None,
          },
        )
      } else {
        (None, self.block()?)
      };
      if let Some(span) = native_status
        && !matches!(binding, Some(FunctionBinding::Native { .. }))
      {
        return Err(span.error("`#[native(status)]` requires a native function"));
      }
      self.check_block_names(first_block, &generics)?;
      (
        name,
        ItemKind::Function {
          implementation: implementation.map(Box::new),
          binding,
          attributes: custom,
          python_defaults: python_defaults.is_some(),
          python_method: python_method.is_some(),
          test,
          kernel,
          tile,
          target,
          multi,
          generics,
          bounds,
          requirements,
          params,
          defaults,
          result,
          body,
        },
      )
    } else if kernel.is_some() {
      return Err(self.span().error("`#[kernel]` requires a function"));
    } else if test {
      return Err(self.span().error("`#[test]` requires a function"));
    } else if multi {
      return Err(self.span().error("expected `fn` after `multi`"));
    } else if self.eat("macro") {
      self.macro_definition()?
    } else if self.text() == "@" {
      return Err(
        self
          .span()
          .error("expected an attribute or a declaration")
          .help("Apply a declaration macro with `#[name]` above a function."),
      );
    } else if self.eat("type") {
      let name = self.ident()?;
      let generics = self.type_parameters()?;
      self.expect("=")?;
      if self.text() == "native"
        && self
          .tokens
          .get(self.pos + 1)
          .is_some_and(|t| t.value.text() == "::")
        && self
          .tokens
          .get(self.pos + 3)
          .is_some_and(|t| t.value.text() == "::")
      {
        if !generics.names.is_empty() {
          return Err(name.span.error("a native type cannot have type parameters"));
        }
        self.pos += 1;
        let release = self.native_symbol()?;
        self.expect(";")?;
        (name, ItemKind::Struct(generics, vec![], Some(release)))
      } else {
        let ty = self.ty()?;
        self.expect(";")?;
        (name, ItemKind::Alias(generics, ty))
      }
    } else if self.eat("interface") {
      self.interface()?
    } else if self.eat("struct") {
      let name = self.ident()?;
      let generics = self.type_parameters()?;
      self.expect("{")?;
      let fields = self.comma_list("}", |p| {
        let field = p.param()?;
        p.reject_default()?;
        Ok(field)
      })?;
      (name, ItemKind::Struct(generics, fields, None))
    } else if self.eat("enum") {
      let name = self.ident()?;
      let generics = self.type_parameters()?;
      self.expect("{")?;
      let variants = self.comma_list("}", |p| {
        let variant = p.type_or_variant()?;
        let fields = if p.eat("(") {
          p.comma_list(")", Self::required_type)?
        } else {
          vec![]
        };
        Ok((variant, fields))
      })?;
      (
        name,
        ItemKind::Enum {
          params: generics,
          variants,
          transparent: transparent.is_some(),
        },
      )
    } else if self.eat("const") {
      let (name, ty) = self.param()?;
      self.expect("=")?;
      let expr = self.expr()?;
      self.expect(";")?;
      (name, ItemKind::Const(ty, expr))
    } else {
      return Err(self.span().error("expected a package declaration").help(
        "Use `fn`, `macro`, `const`, `type`, `struct`, `enum`, `interface`, `impl` or `use`. Put executable statements in a function.",
      ));
    };
    Ok(Item {
      public,
      name,
      kind,
      macro_calls: std::mem::take(&mut self.macro_calls),
    })
  }

  fn ty(&mut self) -> Result<Type> {
    self.ty_before_arm(false)
  }

  fn ty_before_arm(&mut self, arm: bool) -> Result<Type> {
    self.nested(|p| {
      let first = p.type_atom(arm, false)?;
      if p.text() != "|" {
        return Ok(first);
      }
      let start = first.span;
      let mut members = vec![first];
      while p.eat("|") {
        members.push(p.type_atom(arm, false)?);
      }
      Ok(p.since(start).at(TypeKind::Union(members)))
    })
  }

  // In `pair: (A, B) => ...` this arrow starts the body. A function
  // annotation such as `f: (A) => B => ...` needs another arm delimiter
  // or guard after the return type. Inspect tokens without consuming a
  // shift or comparison operator from the body as a closing type angle.
  fn return_type_before_arm(&self) -> bool {
    let mut depth = 0usize;
    for (i, t) in self.tokens[self.pos + 1..].iter().enumerate() {
      match t.value.text() {
        "=>" | "if" if depth == 0 => return i > 0,
        "(" | "[" | "<" => depth += 1,
        ")" | "]" | ">" if depth > 0 => depth -= 1,
        ">>" if depth >= 2 => depth -= 2,
        "," | "=>" if depth > 0 => (),
        "|" | "None" | "?" => (),
        word if word.starts_with(is_ident_start) && !KEYWORDS.contains(&word) => (),
        _ => return false,
      }
    }
    false
  }

  fn type_atom(&mut self, arm: bool, postfix: bool) -> Result<Type> {
    let mut ty = self.type_primary(arm, postfix)?;
    if self.text() == "?" && !(postfix && self.tokens[self.pos + 1].value.text() == ".") {
      let start = ty.span;
      let none = self.span().at(TypeKind::Tuple(Vec::new()));
      while self.eat("?") {}
      ty = self.since(start).at(TypeKind::Union(vec![ty, none]));
    }
    Ok(ty)
  }

  fn type_primary(&mut self, arm: bool, postfix: bool) -> Result<Type> {
    let start = self.span();
    let kind = if self.template.is_some() && self.eat("$") {
      self.macro_type_capture()?
    } else if self.eat("[") {
      let elem = self.ty()?;
      self.expect("]")?;
      TypeKind::List(Box::new(elem))
    } else if self.eat("(") {
      let mut params = self.comma_list(")", Self::required_type)?;
      if self.text() == "=>" && (!arm || self.return_type_before_arm()) {
        self.pos += 1;
        TypeKind::Function(params, Box::new(self.ty_before_arm(arm)?))
      } else if params.len() == 1 && self.tokens[self.pos - 2].value.text() != "," {
        return Ok(params.pop().unwrap());
      } else {
        TypeKind::Tuple(params)
      }
    } else {
      let name = if self.text() == "None" {
        self.type_or_variant()?
      } else {
        self.path_name(PathUse::Type)?
      };
      // A less-than sign after a postfix type can start a comparison.
      let args = if postfix && self.text() == "<" && self.span().start != name.span.end {
        Vec::new()
      } else if postfix && self.text() == "<" {
        self
          .try_type(|p| p.angle_list(Self::ty))
          .unwrap_or_default()
      } else {
        self.angle_list(Self::ty)?
      };
      let path = self.type_path(name, args)?;
      TypeKind::Named(path.name.value, path.args)
    };
    Ok(self.since(start).at(kind))
  }

  fn block(&mut self) -> Result<Block> {
    self.nested(|p| match p.braced(false)? {
      ExprKind::Block(block) => Ok(block),
      _ => unreachable!(),
    })
  }

  fn iteration(&mut self, free: bool) -> Result<Iteration> {
    let pattern = self.binding_pattern()?;
    let pattern = self.alternatives(pattern, |p| p.annotated_pattern(false))?;
    self.expect("in")?;
    let mode = ExprMode::bound(free);
    let iter = self.expr_bp(0, mode)?;
    let inclusive = self.eat("..=");
    let end = if inclusive || self.eat("..") {
      Some((inclusive, self.expr_bp(0, mode)?))
    } else {
      None
    };
    Ok(Iteration { pattern, iter, end })
  }

  fn comprehension(
    &mut self,
    output: Projection,
    mut iteration: Iteration,
    end: &str,
  ) -> Result<ExprKind> {
    let mut generators = Vec::new();
    loop {
      let mut guards = Vec::new();
      while self.eat("if") {
        guards.extend(self.conditions(true)?);
      }
      generators.push(Generator { iteration, guards });
      if !self.eat("for") {
        break;
      }
      self.grow(self.tokens[self.pos - 1].span)?;
      iteration = self.iteration(true)?;
    }
    if !self.eat(end) {
      return Err(self.span().error(format!(
        "expected `for`, `if` or `{end}` after comprehension clause"
      )));
    }
    Ok(ExprKind::Comprehension(Box::new(output), generators))
  }

  fn list_expression(&mut self) -> Result<ExprKind> {
    self.expect("[")?;
    if self.eat("]") {
      return Ok(ExprKind::List(vec![]));
    }
    let first = self.expr()?;
    if self.eat("for") {
      let iteration = self.iteration(true)?;
      return self.comprehension(Projection::List(first), iteration, "]");
    }
    let mut items = vec![first];
    if !self.eat("]") {
      self.expect(",")?;
      items.extend(self.comma_list("]", Self::expr)?);
    }
    Ok(ExprKind::List(items))
  }

  fn dict_expression(&mut self, expr: Expr) -> Result<ExprKind> {
    let value = self.expr()?;
    if self.eat("for") {
      let iteration = self.iteration(true)?;
      return self.comprehension(Projection::Dict(expr, value), iteration, "}");
    }
    let mut entries = vec![(expr, value)];
    if self.eat(",") {
      entries.extend(self.comma_list("}", |p| {
        let key = p.expr()?;
        p.expect(":")?;
        Ok((key, p.expr()?))
      })?);
    } else {
      self.expect("}")?;
    }
    Ok(ExprKind::Dict(entries))
  }

  fn let_binding(&mut self) -> Result<StmtKind> {
    let pattern = self.binding_pattern()?;
    let ungrouped = self.text() == "|";
    let pattern = self.alternatives(pattern, Self::binding_pattern)?;
    let ty = if self.eat(":") {
      Some(self.ty()?)
    } else {
      None
    };
    self.expect("=")?;
    let init = self.expr()?;
    let binding = if self.eat("else") {
      let pattern = match ty {
        // A conditional binding keeps the same type tests as a match
        // arm. An ungrouped colon applies to the final alternative.
        Some(ty) if ungrouped => Self::type_last_alternative(pattern, ty),
        Some(ty) => Self::type_pattern(pattern, ty),
        None => pattern,
      };
      StmtKind::LetElse(pattern, init, self.block()?)
    } else {
      StmtKind::Let { pattern, ty, init }
    };
    self.expect(";")?;
    Ok(binding)
  }

  // Keep the lexer tokens separate. Nested type arguments can end
  // with >> followed immediately by an initializer, == or =>.
  fn long_assignment(&self) -> bool {
    if !matches!(self.text(), "<<" | ">>" | "**") {
      return false;
    }
    let next = &self.tokens[self.pos + 1];
    next.span.start == self.span().end && next.value.text() == "="
  }

  fn take_assignment(&mut self) -> Option<Option<Binary>> {
    if self.eat("=") {
      return Some(None);
    }
    let text = self.text();
    let (symbol, width) = if self.long_assignment() {
      (text, 2)
    } else if matches!(text, "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=") {
      (&text[..1], 1)
    } else {
      return None;
    };
    let (_, op) = binary(symbol)?;
    self.pos += width;
    Some(Some(op))
  }

  fn assignment(&mut self, expr: Expr, op: Option<Binary>) -> Result<StmtKind> {
    let rhs = self.expr()?;
    self.expect(";")?;
    Ok(match expr.value {
      ExprKind::Var(name) => StmtKind::Assign(name, op, rhs),
      ExprKind::Slice(..) if op.is_some() => {
        return Err(expr.span.error("slice assignment only supports `=`"));
      }
      ExprKind::Index(..) | ExprKind::Field(..) | ExprKind::Slice(..) | ExprKind::Axes(..) => {
        StmtKind::AssignAccess(Box::new(expr), op, rhs)
      }
      _ => return Err(expr.span.error("assignment requires a variable")),
    })
  }

  // A compound expression can end a statement without a semicolon.
  // Read the iteration once and let a loop body resolve the ambiguity.
  fn set_or_for(
    &mut self,
    stmts: &mut Vec<Stmt>,
    first: Span,
    expr: Expr,
    compound: bool,
  ) -> Result<Option<ExprKind>> {
    let loop_start = self.span();
    self.pos += 1;
    let iteration = self.iteration(!compound)?;
    if compound && self.text() == "{" {
      let body = self.block()?;
      stmts.push(first.at(StmtKind::Eval(expr)));
      stmts.push(
        self
          .since(loop_start)
          .at(StmtKind::For(None, Box::new(iteration), body)),
      );
      return Ok(None);
    }
    self
      .comprehension(Projection::Set(expr), iteration, "}")
      .map(Some)
  }

  fn loop_label(&mut self) -> Result<Option<Ident>> {
    let Some(name) = self.text().strip_prefix('\'') else {
      return Ok(None);
    };
    if name == "_" || !valid_identifier(name) {
      return Err(
        self
          .span()
          .error("expected a loop label after the apostrophe"),
      );
    }
    let name = self.span().at(name.to_owned());
    self.pos += 1;
    Ok(Some(name))
  }

  fn label_declaration(&self) -> bool {
    self.text().starts_with('\'') && self.tokens[self.pos + 1].value.text() == ":"
  }

  fn iteration_statement_ahead(&self) -> bool {
    let offset = if self.label_declaration() { 2 } else { 0 };
    matches!(self.tokens[self.pos + offset].value.text(), "for" | "while")
  }

  fn context_ahead(&self) -> bool {
    if self.text() != "with" {
      return false;
    }
    let next = self.tokens[self.pos + 1].value.text();
    // Keep `with(x)`, `with::<T>(x)` and a path through a module or type
    // called `with` available as ordinary calls.
    valid_identifier(next)
      || matches!(next, "#" | "$")
      || next == "::"
        && valid_identifier(self.tokens[self.pos + 2].value.text())
        && !self.path_heads.contains_key("with")
        && !self.scopes.has_module("with", self.span())
      || next == "(" && self.after_parentheses(self.pos + 1) == Some("{")
  }

  fn context_statement(&mut self) -> Result<StmtKind> {
    let name = if valid_identifier(self.text()) && self.tokens[self.pos + 1].value.text() == "=" {
      let name = self.ident()?;
      self.pos += 1;
      Some(name)
    } else {
      None
    };
    if !valid_identifier(self.text()) && !matches!(self.text(), "#" | "$" | "(" | "::") {
      let after = self.tokens[self.pos - 1].value.text();
      return Err(
        self
          .span()
          .error(format!("expected a context manager after `{after}`")),
      );
    }
    let manager = self.expr_bp(0, ExprMode::bound(false))?;
    let comma = self.span();
    let body = if self.eat(",") {
      // A later manager is inside the previous binding and its cleanup.
      // Charge the same nesting depth as an explicit intervening block.
      self.nested(|p| {
        let start = p.span();
        let inner = p.context_statement()?;
        Ok(Block {
          span: p.since(comma),
          stmts: vec![p.since(start).at(inner)],
          tail: None,
        })
      })?
    } else {
      self.block()?
    };
    Ok(StmtKind::With(manager, name, body))
  }

  fn iteration_statement(&mut self) -> Result<StmtKind> {
    let label = self.loop_label()?;
    if label.is_some() {
      self.expect(":")?;
    }
    if self.eat("while") {
      Ok(StmtKind::While(
        label,
        self.conditions(false)?,
        self.block()?,
      ))
    } else {
      self.expect("for")?;
      Ok(StmtKind::For(
        label,
        Box::new(self.iteration(false)?),
        self.block()?,
      ))
    }
  }

  // The first expression and its following delimiter distinguish blocks,
  // collection literals and comprehensions without parsing them twice.
  fn braced_body(&mut self, mut allow_collection: bool) -> Result<ExprKind> {
    let start = self.span();
    self.expect("{")?;
    let mut stmts = Vec::new();
    let mut imports = Vec::new();
    let mut tail = None;
    while self.text() != "}" {
      if self.eof() {
        return Err(self.span().error("expected `}` to close the block"));
      }
      if self.starts_reexport() {
        return Err(
          self
            .span()
            .error("a public re-export requires file scope")
            .help("Move `pub use` to file scope or use a private `use` in this block."),
        );
      }
      if self.starts_import() {
        self.pos += 1;
        self.imports(&mut imports, false)?;
        allow_collection = false;
        continue;
      }
      let stmt_start = self.span();
      let stmt = if self.eat("let") {
        self.let_binding()?
      } else if self.context_ahead() {
        self.pos += 1;
        self.context_statement()?
      } else if self.iteration_statement_ahead() {
        self.iteration_statement()?
      } else if matches!(self.text(), "return" | "break") {
        let returning = self.text() == "return";
        self.pos += 1;
        // A colon starts a labeled loop expression in the operand.
        let label = if returning || self.label_declaration() {
          None
        } else {
          self.loop_label()?
        };
        let value = if matches!(self.text(), ";" | "}") {
          None
        } else {
          Some(self.expr()?)
        };
        self.terminator()?;
        if returning {
          StmtKind::Return(value)
        } else {
          StmtKind::Break(label, value)
        }
      } else if self.eat("continue") {
        let label = self.loop_label()?;
        if !matches!(self.text(), ";" | "}") {
          return Err(self.span().error("continue cannot carry a value"));
        }
        self.terminator()?;
        StmtKind::Continue(label)
      } else {
        let expr = self.expr()?;
        if allow_collection && stmts.is_empty() && self.eat(":") {
          return self.dict_expression(expr);
        }
        let compound = compound_statement(&expr);
        if allow_collection && stmts.is_empty() && self.text() == "for" {
          let first = self.since(stmt_start);
          if let Some(set) = self.set_or_for(&mut stmts, first, expr, compound)? {
            return Ok(set);
          }
          continue;
        }
        if allow_collection && stmts.is_empty() && self.eat(",") {
          let mut items = vec![expr];
          items.extend(self.comma_list("}", Self::expr)?);
          return Ok(ExprKind::Set(items));
        }
        if let Some(op) = self.take_assignment() {
          self.assignment(expr, op)?
        } else if self.text() == "}" {
          tail = Some(Box::new(expr));
          break;
        } else {
          if !self.eat(";") && !compound {
            return Err(self.span().error("expected `;` or the end of the block"));
          }
          StmtKind::Eval(expr)
        }
      };
      stmts.push(self.since(stmt_start).at(stmt));
    }
    self.expect("}")?;
    let span = self.since(start);
    if !imports.is_empty() {
      self.block_imports.push(BlockImports { span, imports });
    }
    Ok(ExprKind::Block(Block { span, stmts, tail }))
  }

  fn terminator(&mut self) -> Result<()> {
    if self.text() == "}" {
      Ok(())
    } else {
      self.expect(";")
    }
  }

  fn conditions(&mut self, free: bool) -> Result<Box<[Condition]>> {
    // Parentheses, calls and blocks reopen the full expression grammar.
    // At this level, stop just above && so a later let can start a test.
    let sibling = std::mem::take(&mut self.height);
    let start = self.span();
    let mut parts = Vec::new();
    let mut subject = start;
    loop {
      let pattern = if self.eat("let") {
        let pattern = self.pattern()?;
        self.expect("=")?;
        Some(Box::new(pattern))
      } else {
        None
      };
      if parts.is_empty() {
        subject = self.span();
      }
      let value = Box::new(self.expr_bp(AND_BP + 1, ExprMode::value(free))?);
      if !parts.is_empty() {
        self.grow(start)?;
      }
      parts.push((pattern, value));
      if !self.eat("&&") {
        break;
      }
    }

    // Keep the original precedence for ordinary expressions and
    // literal boolean tests.
    let simple = parts[0]
      .0
      .as_ref()
      .is_none_or(|p| matches!(p.value, PatternKind::Bool(_)));
    if simple && parts[1..].iter().all(|(p, _)| p.is_none()) {
      let mut inputs = parts.into_iter();
      let (head, mut lhs) = inputs.next().unwrap();
      for (_, rhs) in inputs {
        lhs = Box::new(
          subject
            .through(rhs.span)
            .at(ExprKind::Binary(Binary::And, lhs, rhs)),
        );
      }
      let value = Box::new(self.suffixes(*lhs, subject, 0, ExprMode::value(free))?);
      parts = vec![(head, value)];
    } else if self.text() == "||" {
      return Err(
        self
          .span()
          .error("conditional bindings join tests with `&&`")
          .help("Use parentheses around a disjunction inside a condition."),
      );
    }
    self.height = self.height.max(sibling);
    Ok(
      parts
        .into_iter()
        .map(|(pattern, input)| match pattern {
          Some(p) => Condition::Let(p, input),
          None => Condition::Bool(input),
        })
        .collect(),
    )
  }

  fn expr(&mut self) -> Result<Expr> {
    self.expr_bp(0, ExprMode::value(true))
  }

  fn call(&mut self, callee: Expr) -> Result<ExprKind> {
    let (positional, named) = self.arguments(true)?;
    if named.is_empty() {
      Ok(ExprKind::Call(Box::new(callee), positional))
    } else {
      Ok(ExprKind::NamedCall(Box::new(NamedCall {
        callee,
        positional,
        named,
      })))
    }
  }

  fn arguments(&mut self, allow_spread: bool) -> Result<Arguments> {
    let mut positional = Vec::new();
    let mut named = Vec::new();
    while !self.eat(")") {
      // A double colon belongs to a variant path or type specialization.
      let label = self.text().chars().next().is_some_and(is_ident_start);
      if label && self.tokens[self.pos + 1].value.text() == "=" {
        return Err(
          self.tokens[self.pos + 1]
            .span
            .error("use `:` for a named argument")
            .help("Use `=` to give a parameter a default in its declaration."),
        );
      }
      if matches!(self.text(), "*" | "**") {
        let start = self.span();
        let mapping = self.text() == "**";
        if !allow_spread {
          return Err(start.error("macro arguments cannot use Python expansion"));
        }
        if !mapping && !named.is_empty() {
          return Err(start.error("positional arguments must precede named arguments"));
        }
        self.pos += 1;
        if matches!(self.text(), ")" | ",") {
          return Err(start.error("expected an expression to expand"));
        }
        let value = self.expr()?;
        let arg = self.since(start).at(ExprKind::Starred(Box::new(value)));
        if mapping {
          // Keep the marker's exact span in place of a keyword label.
          named.push((start.at("**".to_owned()), arg));
        } else {
          positional.push(arg);
        }
      } else if label && self.tokens[self.pos + 1].value.text() == ":" {
        let name = self.word()?;
        self.expect(":")?;
        named.push((name, self.expr()?));
      } else {
        if !named.is_empty() {
          return Err(
            self
              .span()
              .error("positional arguments must precede named arguments")
              .help("Give this argument its parameter name or move it before the first label."),
          );
        }
        if self.text() == "..." {
          if !allow_spread {
            return Err(self.span().error("macro arguments cannot use tuple spread"));
          }
          self.spread_arguments(&mut positional)?;
        } else {
          positional.push(self.expr()?);
        }
      }
      if self.eat(")") {
        break;
      }
      self.expect(",")?;
    }
    Ok((positional, named))
  }

  fn spread_arguments(&mut self, args: &mut Vec<Expr>) -> Result<()> {
    let start = self.span();
    self.pos += 1;
    if matches!(self.text(), ")" | ",") {
      return Err(self.since(start).error("expected a tuple after `...`"));
    }
    let source = self.expr()?;
    match source.value {
      // Preserve contextual types, even for empty collections, lambdas
      // and byte literals. An empty pair of parentheses is unit.
      ExprKind::Tuple(items) if !items.is_empty() => args.extend(items),
      _ => args.push(self.since(start).at(ExprKind::Spread(Box::new(source)))),
    }
    Ok(())
  }

  fn subscript(&mut self, lhs: Expr) -> Result<ExprKind> {
    let first = self.axis()?;
    let base = Box::new(lhs);
    if !self.eat(",") {
      self.expect("]")?;
      return Ok(match first {
        Axis::Key(index) => ExprKind::Index(base, Box::new(index)),
        Axis::Slice(bounds) => ExprKind::Slice(base, bounds),
      });
    }
    let mut axes = vec![first];
    while self.text() != "]" {
      axes.push(self.axis()?);
      if !self.eat(",") {
        break;
      }
    }
    self.expect("]")?;
    Ok(ExprKind::Axes(base, axes))
  }

  fn axis(&mut self) -> Result<Axis> {
    let mode = ExprMode::bound(true);
    let start = if matches!(self.text(), ".." | "..=") {
      None
    } else {
      Some(Box::new(self.expr_bp(0, mode)?))
    };
    let inclusive = self.eat("..=");
    if !inclusive && !self.eat("..") {
      return Ok(Axis::Key(*start.unwrap()));
    }
    let end = if matches!(self.text(), "]" | ",") {
      if inclusive {
        return Err(
          self
            .span()
            .error("expected a last index after `..=`")
            .help("Supply the last index or use `..` to continue through the end."),
        );
      }
      Bound::Unbounded
    } else if inclusive {
      Bound::Included(Box::new(self.expr_bp(0, mode)?))
    } else {
      Bound::Excluded(Box::new(self.expr_bp(0, mode)?))
    };
    Ok(Axis::Slice(SliceBounds { start, end }))
  }

  fn selector(&mut self, base: Option<Expr>, start: Span) -> Result<ExprKind> {
    let name = if self.eat("::") {
      self.ident()?
    } else {
      self.path_name(PathUse::Function)?
    };
    let selector = ExprKind::Selector(base.map(Box::new), name);
    let span = self.since(start);
    let args = self.specialization_arguments()?;
    if self.text() != "(" {
      return Err(
        self
          .span()
          .error("expected `(` after a function selector")
          .help("Use `::f(value)` or `value.::f()` to call a function explicitly."),
      );
    }
    Ok(if args.is_empty() {
      selector
    } else {
      ExprKind::Specialize(Box::new(span.at(selector)), args)
    })
  }

  fn field(&mut self, lhs: Expr, start: Span) -> Result<ExprKind> {
    if self.text() == "#" {
      return self.macro_invocation(Some(lhs));
    }
    // A specialization such as `x.f::<T>()` still uses ordinary lookup.
    if self.text() == "::"
      || (valid_identifier(self.text())
        && self.tokens[self.pos + 1].value.text() == "::"
        && self.tokens[self.pos + 2].value.text() != "<")
    {
      return self.selector(Some(lhs), start);
    }
    let field = match self.token() {
      Token::Int(i) => {
        let field = self.span().at(i.to_string());
        self.pos += 1;
        field
      }
      _ => self.word()?,
    };
    if field.value == "as" && self.text() == "::" && self.tokens[self.pos + 1].value.text() == "<" {
      let args = self.type_arguments()?;
      let [ty] = args.try_into().map_err(|_: Vec<Type>| {
        field
          .span
          .error("`.as::<Type>()` requires one destination type")
      })?;
      self.expect("(")?;
      if !self.eat(")") {
        return Err(
          self
            .span()
            .error("`.as::<Type>()` takes no value arguments"),
        );
      }
      return Ok(ExprKind::Convert(Box::new(lhs), Box::new(ty)));
    }
    let access = ExprKind::Field(Box::new(lhs), field);
    let span = self.since(start);
    let args = self.specialization_arguments()?;
    Ok(if args.is_empty() {
      access
    } else {
      ExprKind::Specialize(Box::new(span.at(access)), args)
    })
  }

  // Before a block or a match arrow, don't parse the delimiter as the start
  // of a record literal or lambda. Parentheses reopen the full grammar.
  fn expr_bp(&mut self, min_bp: u8, mode: ExprMode) -> Result<Expr> {
    self.nested(|p| {
      let sibling = std::mem::take(&mut p.height);
      let start = p.span();
      let lhs = p.atom(mode.free)?;
      p.grow(start)?;
      let expr = p.suffixes(lhs, start, min_bp, mode)?;
      p.height = p.height.max(sibling);
      Ok(expr)
    })
  }

  fn suffixes(&mut self, mut lhs: Expr, start: Span, min_bp: u8, mode: ExprMode) -> Result<Expr> {
    loop {
      let kind = if self.eat("(") {
        self.call(lhs)?
      } else if self.text() == "!"
        && (!valid_identifier(self.tokens[self.pos + 1].value.text())
          || self.tokens[self.pos + 1].value.text() == "not"
            && self.tokens[self.pos + 2].value.text() == "in")
      {
        // A following identifier belongs to a format conversion, e.g.
        // `f"{item!r}"`. Propagate before that conversion with `item!!r`.
        self.pos += 1;
        let label = self.propagation_label(&lhs);
        ExprKind::Try(Box::new(lhs), label)
      } else if self.text() == "?" && self.tokens[self.pos + 1].value.text() == "." {
        let at = self.span();
        self.pos += 2;
        let base = at.at(ExprKind::Var(at.at(SAFE_RECEIVER.to_string())));
        let access = self.field(base, at)?;
        let mut expr = self.since(at).at(access);
        if self.eat("(") {
          let call = self.call(expr)?;
          expr = self.since(at).at(call);
          self.grow(at)?;
        }
        ExprKind::Safe(Box::new(lhs), Box::new(expr))
      } else if self.text() == "?" {
        return Err(self.span().error("use postfix `!` to propagate a failure"));
      } else if self.eat("[") {
        self.subscript(lhs)?
      } else if self.eat(".") {
        self.field(lhs, start)?
      } else if self.text() == "$" {
        // A single capture can start the next statement in a template.
        if self.template.is_some()
          && self.tokens[self.pos + 1].value.text() != "$"
          && self.tokens[self.pos - 1].value.text() == "}"
          && compound_statement(&lhs)
        {
          break;
        }
        self.pos += 1;
        if self.template.is_some() && !self.eat("$") {
          return Err(
            self
              .span()
              .error("escape a postfix dollar in a macro template with `$$`"),
          );
        }
        let ty = self.nested(|p| p.type_atom(false, true))?;
        ExprKind::Ascribe(Box::new(lhs), Box::new(ty))
      } else if mode.ranges && min_bp <= RANGE_BP && matches!(self.text(), ".." | "..=") {
        self.range_expr(lhs, mode)?
      } else if min_bp <= 7 && self.eat("is") {
        self.is_test(lhs)?
      } else {
        // Preserve a separate statement starting with a variable named
        // 'not' after a bare compound expression. Parentheses disambiguate.
        let negated = self.text() == "not"
          && self.tokens[self.pos + 1].value.text() == "in"
          && !(self.tokens[self.pos - 1].value.text() == "}" && compound_statement(&lhs));
        let Some((bp, op)) = binary(if negated { "in" } else { self.text() }) else {
          break;
        };
        if bp < min_bp || self.long_assignment() {
          break;
        }
        self.pos += 1 + usize::from(negated);
        let rhs = self.expr_bp(bp + u8::from(op != Binary::Pow), mode)?;
        let result = ExprKind::Binary(op, Box::new(lhs), Box::new(rhs));
        if negated {
          self.grow(start)?;
          ExprKind::Unary(Unary::Not, Box::new(self.since(start).at(result)))
        } else {
          result
        }
      };
      self.grow(start)?;
      lhs = self.since(start).at(kind);
    }
    Ok(lhs)
  }

  fn propagation_label(&self, operand: &Expr) -> Option<Box<str>> {
    if matches!(operand.value, ExprKind::Var(_)) {
      return None;
    }
    // Keep snippets small even for nested `!`. Avoid embedding comments,
    // multiline code or macro placeholders in runtime messages.
    let span = operand.span;
    let text = &self.source[span.start..span.end];
    if text.len() > MAX_PROPAGATION_LABEL_BYTES
      || matches!(text, "None" | "()")
      || text.contains(char::is_control)
      || text.contains("/*")
      || text.contains("//")
      || self.template.is_some() && text.contains('$')
    {
      return None;
    }
    Some(text.into())
  }

  fn is_test(&mut self, lhs: Expr) -> Result<ExprKind> {
    let literal = |token: &Token<'_>| {
      matches!(
        token,
        Token::Int(_) | Token::Literal(_) | Token::Str(_) | Token::FormatStart
      )
    };
    // A type or value called 'not' can still stand alone or start a
    // qualified path. Only consume it as negation before another target.
    let negated = self.text() == "not" && {
      let next = self.tokens[self.pos + 1].value.text();
      valid_identifier(next)
        || literal(&self.tokens[self.pos + 1].value)
        || matches!(
          next,
          "None" | "true" | "false" | "True" | "False" | "(" | "["
        )
    };
    self.pos += usize::from(negated);
    if literal(self.token()) {
      return Err(
        self
          .span()
          .error("expected a type, reference name or singleton after `is`")
          .help("Compare numbers, strings and bytes with `==` or `!=`."),
      );
    }
    let target = if matches!(self.text(), "true" | "false" | "True" | "False") {
      let value = self.span().at(matches!(self.text(), "true" | "True"));
      self.pos += 1;
      IsTarget::Bool(value)
    } else if self.text() == "(" {
      self.parenthesized_target()?
    } else if matches!(self.path_heads.get(self.text()), Some(PathHead::Python))
      && self.tokens[self.pos + 1].value.text() == "::"
      && KEYWORDS.contains(&self.tokens[self.pos + 2].value.text())
    {
      // Python members such as builtins::type can be Goo keywords.
      let name = self.path_name(PathUse::Value)?;
      IsTarget::TypeOrName(name.span.at(TypeKind::Named(name.value, vec![])))
    } else {
      IsTarget::TypeOrName(self.ty()?)
    };
    Ok(ExprKind::Is(Box::new(lhs), target, negated))
  }

  fn parenthesized_target(&mut self) -> Result<IsTarget> {
    // Prefer existing type syntax, including tuple and function types.
    if let Some(ty) = self.try_type(Self::ty) {
      return Ok(IsTarget::TypeOrName(ty));
    }
    let expr = self.parenthesized(self.span())?;
    Ok(IsTarget::Computed(Box::new(expr)))
  }

  // A type parse can split >> or >= in place. Undo just those edits
  // on a retry so the expression sees the original operators.
  fn try_type<T>(&mut self, parse: impl FnOnce(&mut Self) -> Result<T>) -> Option<T> {
    let start = self.pos;
    self.angle_splits = Some(Vec::new());
    let result = parse(self);
    let splits = self.angle_splits.take().unwrap();
    if let Ok(parsed) = result {
      return Some(parsed);
    }
    for (pos, token) in splits.into_iter().rev() {
      self.tokens.remove(pos + 1);
      self.tokens[pos] = token;
    }
    self.pos = start;
    None
  }

  fn range_expr(&mut self, start: Expr, mode: ExprMode) -> Result<ExprKind> {
    let separator = self.span();
    let inclusive = self.text() == "..=";
    self.pos += 1;
    if self.eof() || matches!(self.text(), ";" | "," | "]" | "}" | ")" | ".." | "..=") {
      return Err(
        self
          .span()
          .error("expected an upper bound for the range")
          .help("Give both bounds, as in `0..n` or `1..=n`."),
      );
    }
    let end = self.expr_bp(RANGE_BP + 1, mode)?;
    if matches!(self.text(), ".." | "..=") {
      return Err(
        self
          .span()
          .error("a range expression has only two bounds")
          .help("Use `range(start, stop, step)` to specify a step."),
      );
    }
    Ok(ExprKind::Range(Box::new(RangeExpr {
      start,
      end,
      inclusive,
      separator,
    })))
  }

  fn grow(&mut self, start: Span) -> Result<()> {
    self.height += 1;
    if self.height > MAX_NESTING {
      return Err(
        start
          .error("expression nesting limit exceeded")
          .help("Split the expression using a let binding."),
      );
    }
    Ok(())
  }

  fn record(&mut self, path: TypePath) -> Result<ExprKind> {
    let mut fields = Vec::new();
    let mut base = None;
    while !self.eat("}") {
      let start = self.span();
      if self.text() == "..=" {
        return Err(start.error("use `..base` to update a record"));
      }
      if self.eat("..") {
        if matches!(self.text(), "," | "}" | "..") || self.eof() {
          return Err(start.error("expected a base expression after `..` in a record update"));
        }
        base = Some(Box::new(self.expr_bp(0, ExprMode::bound(true))?));
        self.eat(",");
        if self.text() == ".." {
          return Err(
            self
              .span()
              .error("a record update can have only one base")
              .previous(start),
          );
        }
        if !self.eat("}") {
          return Err(
            self
              .span()
              .error("the `..base` expression must end the record update"),
          );
        }
        break;
      }
      let name = self.ident()?;
      let value = if self.eat(":") {
        self.expr()?
      } else {
        name.span.at(ExprKind::Var(name.clone()))
      };
      fields.push((name, value));
      if self.eat("}") {
        break;
      }
      self.expect(",")?;
    }
    Ok(ExprKind::Record(Box::new(path), fields, base))
  }

  // After the word loop, explicit fields and updates still introduce a
  // record. Two ambiguous forms are resolved with the package's types.
  fn loop_ahead(&self) -> bool {
    let ahead = |n: usize| self.tokens.get(self.pos + n).map(|t| t.value.text());
    ahead(1) == Some("{")
      && !matches!(ahead(2), Some(".." | "..="))
      && !(ahead(2).is_some_and(valid_identifier) && matches!(ahead(3), Some(":" | ",")))
  }

  fn atom(&mut self, free: bool) -> Result<Expr> {
    let start = self.span();
    let kind = match self.token().clone() {
      Token::Text("::") => self.selector(None, start)?,
      Token::Text("@") => {
        return Err(start.error("use `#name(...)` to invoke an expression macro"));
      }
      Token::Text("#") => self.macro_invocation(None)?,
      Token::Text("$") => self.macro_capture()?,
      Token::Int(n) => {
        self.pos += 1;
        ExprKind::Int(n)
      }
      Token::Str(s) => {
        self.pos += 1;
        ExprKind::Str(s)
      }
      Token::FormatStart => self.interpolation()?,
      Token::Literal(v) => {
        self.pos += 1;
        ExprKind::Literal(v)
      }
      Token::Text("None") => {
        self.pos += 1;
        ExprKind::Literal(goo_runtime::Scalar::None)
      }
      Token::Text("true" | "false" | "True" | "False") => {
        let value = matches!(self.text(), "true" | "True");
        self.pos += 1;
        ExprKind::Bool(value)
      }
      Token::Text(s @ ("-" | "!" | "~")) => {
        self.pos += 1;
        let op = match s {
          "-" => Unary::Neg,
          "!" => Unary::Not,
          _ => Unary::BitNot,
        };
        ExprKind::Unary(op, Box::new(self.expr_bp(POWER_BP, ExprMode::value(free))?))
      }
      Token::Text("(") if self.lambda_ahead(free) => self.lambda_expression()?,
      Token::Text("(") => return self.parenthesized(start),
      Token::Text("[") => self.list_expression()?,
      Token::Text("{") => self.nested(|p| p.braced(true))?,
      Token::Text("loop") if free && self.loop_ahead() => self.loop_expression()?,
      Token::Text(s) if s.starts_with('\'') => self.loop_expression()?,
      Token::Text("...") => {
        return Err(
          start
            .error("`...` is only allowed at the start of a positional argument")
            .help("Use `f(...pair)` to pass the fields of a tuple."),
        );
      }
      Token::Text(".." | "..=") => {
        return Err(start.error("expected a lower bound for the range").help(
          "Use `0..n` for a range starting at zero. Only slices and patterns can omit a bound.",
        ));
      }
      Token::Text("let") => {
        return Err(
          start
            .error("a conditional binding must start a test or follow `&&`")
            .help(
              "Use a conditional binding in an if, while or guard. Group disjunctions with parentheses.",
            ),
        );
      }
      Token::Text("if") => self.if_expression()?,
      Token::Text("match") => self.match_expression()?,
      Token::Text(word) if word.chars().next().is_some_and(is_ident_start) => {
        self.name_expression(start, free)?
      }
      _ => return Err(start.error("expected an expression")),
    };
    Ok(self.since(start).at(kind))
  }

  fn parenthesized(&mut self, start: Span) -> Result<Expr> {
    self.pos += 1;
    let mut fields = self.comma_list(")", Self::expr)?;
    if fields.len() == 1 && self.tokens[self.pos - 2].value.text() != "," {
      return Ok(fields.pop().unwrap());
    }
    Ok(self.since(start).at(ExprKind::Tuple(fields)))
  }

  fn loop_expression(&mut self) -> Result<ExprKind> {
    let head = if let Some(label) = self.loop_label()? {
      self.expect(":")?;
      if !self.eat("loop") {
        return Err(
          self
            .span()
            .error("a label must introduce a loop, while or for"),
        );
      }
      LoopHead::Label(label)
    } else {
      LoopHead::Word(self.ident()?)
    };
    Ok(ExprKind::Loop(head, self.block()?))
  }

  fn lambda_expression(&mut self) -> Result<ExprKind> {
    self.pos += 1;
    let params = self.comma_list(")", |p| {
      let pattern = p.parameter_pattern()?;
      let ty = if p.eat(":") { Some(p.ty()?) } else { None };
      p.reject_default()?;
      Ok((pattern, ty))
    })?;
    let body = if self.eat("->") {
      if self.text() == "{" {
        return Err(
          self
            .span()
            .error("expected a lambda result type after `->`")
            .help("Write a type here or replace `->` with `=>` to infer the result."),
        );
      }
      let result = self.ty()?;
      if self.text() != "{" {
        return Err(self.span().error("expected a block after the lambda result type")
          .help("Write `(x: i32) -> i32 { x + 1 }` or use `(x: i32) => x + 1` for an inferred result."));
      }
      LambdaBody::Block {
        result,
        body: self.block()?,
      }
    } else {
      self.expect("=>")?;
      LambdaBody::Expression(self.expr()?)
    };
    Ok(ExprKind::Lambda(params, Box::new(body)))
  }

  fn if_expression(&mut self) -> Result<ExprKind> {
    self.pos += 1;
    let cond = self.conditions(false)?;
    let yes = self.block()?;
    let no = if self.eat("else") {
      if !matches!(self.text(), "if" | "{") {
        return Err(self.span().error("expected `if` or a block after `else`"));
      }
      let sibling = std::mem::take(&mut self.height);
      let branch = self.nested(|p| p.atom(false))?;
      self.grow(branch.span)?;
      self.height = self.height.max(sibling);
      Some(Box::new(branch))
    } else {
      None
    };
    Ok(ExprKind::If(cond, yes, no))
  }

  fn match_expression(&mut self) -> Result<ExprKind> {
    self.pos += 1;
    let subject = self.expr_bp(0, ExprMode::value(false))?;
    self.expect("{")?;
    let arms = self.comma_list("}", |p| {
      let pattern = p.typed_pattern(true)?;
      let guard = if p.eat("if") {
        p.conditions(false)?
      } else {
        Box::default()
      };
      p.expect("=>")?;
      Ok(Arm {
        pattern,
        guard,
        body: p.expr()?,
      })
    })?;
    Ok(ExprKind::Match(Box::new(subject), arms))
  }

  fn name_expression(&mut self, start: Span, free: bool) -> Result<ExprKind> {
    let name = self.path_name(if free {
      PathUse::Record
    } else {
      PathUse::Value
    })?;
    let args = self.specialization_arguments()?;
    if args.is_empty() && self.text() == "->" && !name.value.contains("::") {
      return Err(
        name
          .span
          .error("a lambda with a declared result needs a parameter list")
          .help(format!(
            "Put parentheses around the input, as in `({}) -> T {{ ... }}`.",
            name.value
          )),
      );
    }
    Ok(if args.is_empty() && free && self.eat("=>") {
      if name.value.contains("::") {
        return Err(name.span.error("a lambda parameter must be a local name"));
      }
      let pattern = name.span.at(PatternKind::Bind(name, false));
      ExprKind::Lambda(
        vec![(pattern, None)],
        Box::new(LambdaBody::Expression(self.expr()?)),
      )
    } else if self.eat("::") {
      let path = self.type_path(name, args)?;
      if self.text() != "None" && KEYWORDS.contains(&self.text()) {
        return Err(self.span().error(format!("`{}` is a Goo keyword", self.text()))
          .help("To select a Python member here, import its owner from `python` in this file or block."));
      }
      let member = self.type_or_variant()?;
      let expr = ExprKind::Variant(Box::new(path), member);
      let span = self.since(start);
      let types = self.type_arguments()?;
      if types.is_empty() {
        expr
      } else {
        ExprKind::Specialize(Box::new(span.at(expr)), types)
      }
    } else if free && self.eat("{") {
      self.record(self.type_path(name, args)?)?
    } else if args.is_empty() {
      ExprKind::Var(name)
    } else {
      ExprKind::Specialize(Box::new(name.span.at(ExprKind::Var(name))), args)
    })
  }

  fn interpolation(&mut self) -> Result<ExprKind> {
    fn literal(span: Span, text: &str) -> FormatPart {
      FormatPart {
        value: span.at(ExprKind::Str(text.to_owned())),
        conversion: None,
        spec: None,
      }
    }

    self.pos += 1;
    let mut parts = Vec::new();
    while self.token() != &Token::FormatEnd {
      if let Token::Str(part) = self.token() {
        parts.push(literal(self.span(), part));
        self.pos += 1;
        continue;
      }
      let open = self.span();
      self.expect("{")?;
      if matches!(self.text(), "}" | "=") || matches!(self.token(), Token::FormatSpec(_)) {
        return Err(
          self
            .span()
            .error("expected an expression in an interpolation field")
            .help("Write `{{}}` to display a literal pair of braces."),
        );
      }
      let value = self.expr()?;
      let label = self.eat("=");
      if label {
        if !matches!(self.token(), Token::Text("!" | "}") | Token::FormatSpec(_)) {
          return Err(
            self
              .span()
              .error("expected `!`, `:` or `}` after an interpolation label")
              .help("Use `==` to compare values or end a field with `=` to show its expression."),
          );
        }
        // The expression's span omits surrounding whitespace and comments.
        // Slice the original file so escapes and nested braces stay literal.
        let span = Span {
          start: open.end,
          end: self.span().start,
          ..open
        };
        parts.push(literal(span, &self.source[span.start..span.end]));
      }
      let conversion = if !self.eat("!") {
        // Even an empty explicit format suppresses the implicit !r.
        (label && self.text() == "}").then_some(FieldConversion::Repr)
      } else if self.eat("r") {
        Some(FieldConversion::Repr)
      } else if self.eat("a") {
        Some(FieldConversion::Ascii)
      } else if self.eat("s") {
        Some(FieldConversion::Display)
      } else {
        return Err(
          self
            .span()
            .error("unsupported interpolation conversion")
            .help("Use `!s` for display, `!r` for a representation or `!a` for an ASCII representation."),
        );
      };
      if self.text() == "=" {
        return Err(
          self
            .span()
            .error("place `=` before the interpolation conversion")
            .help("Write `{value=!s}` to label a value using ordinary display."),
        );
      }
      let mut spec = None;
      if let Token::FormatSpec(text) = self.token() {
        if !text.is_empty() {
          let format = goo_runtime::FormatSpec::parse(text).map_err(|e| self.span().error(e))?;
          spec = Some(Box::new(self.span().at(format)));
        }
        self.pos += 1;
      }
      self.expect("}")?;
      parts.push(FormatPart {
        value,
        conversion,
        spec,
      });
    }
    self.pos += 1;
    Ok(ExprKind::Interpolate(parts))
  }

  // An arrow can introduce a match arm after a guard expression.
  // A result marker always introduces a lambda with its own block.
  fn lambda_ahead(&self, free: bool) -> bool {
    let next = self.after_parentheses(self.pos);
    next == Some("->") || free && next == Some("=>")
  }

  // Both a lambda and a parenthesized manager are distinguished by
  // the token after the matching ')'. Preserve ordinary with(x) calls.
  fn after_parentheses(&self, open: usize) -> Option<&str> {
    let mut depth = 0;
    for (i, token) in self.tokens.iter().enumerate().skip(open) {
      match token.value.text() {
        "(" => depth += 1,
        ")" => {
          depth -= 1;
          if depth == 0 {
            return Some(self.tokens[i + 1].value.text());
          }
        }
        _ => (),
      }
    }
    None
  }

  fn pattern(&mut self) -> Result<Pattern> {
    self.typed_pattern(false)
  }

  fn typed_pattern(&mut self, before_arm: bool) -> Result<Pattern> {
    let first = self.annotated_pattern(before_arm)?;
    self.alternatives(first, |p| p.annotated_pattern(before_arm))
  }

  // The parameter annotation describes the whole input. A type test
  // inside a single alternative must be grouped, as in `(_: A) | (_: B)`.
  fn parameter_pattern(&mut self) -> Result<Pattern> {
    let first = self.binding_pattern()?;
    self.alternatives(first, Self::binding_pattern)
  }

  fn alternatives(
    &mut self,
    first: Pattern,
    next: impl Fn(&mut Self) -> Result<Pattern>,
  ) -> Result<Pattern> {
    if self.text() != "|" {
      return Ok(first);
    }
    let start = first.span;
    let mut branches = vec![first];
    while self.eat("|") {
      branches.push(next(self)?);
    }
    Ok(self.since(start).at(PatternKind::Or(branches)))
  }

  fn annotated_pattern(&mut self, before_arm: bool) -> Result<Pattern> {
    let pat = self.binding_pattern()?;
    if self.eat(":") {
      let ty = self.ty_before_arm(before_arm)?;
      return Ok(Self::type_pattern(pat, ty));
    }
    Ok(pat)
  }

  fn type_last_alternative(pattern: Pattern, ty: Type) -> Pattern {
    let PatternKind::Or(mut choices) = pattern.value else {
      unreachable!()
    };
    let last = choices.pop().unwrap();
    let span = pattern.span.through(ty.span);
    choices.push(Self::type_pattern(last, ty));
    span.at(PatternKind::Or(choices))
  }

  fn type_pattern(pat: Pattern, ty: Type) -> Pattern {
    pat
      .span
      .through(ty.span)
      .at(PatternKind::Typed(Box::new(pat), ty))
  }

  fn binding_pattern(&mut self) -> Result<Pattern> {
    self.nested(|p| {
      if matches!(p.text(), ".." | "..=") {
        return p.range_pattern(None);
      }
      let left = p.pattern_atom()?;
      if matches!(p.text(), ".." | "..=") {
        return p.range_pattern(Some(left));
      }
      if !p.eat("@") {
        return Ok(left);
      }
      let PatternKind::Bind(name, mutable) = left.value else {
        return Err(left.span.error("expected a binding name before `@`"));
      };
      if name.value == "_" {
        return Err(
          name
            .span
            .error("expected a name before `@`, found `_`")
            .help("Remove `_ @` to match the pattern without keeping the whole value."),
        );
      }
      if matches!(
        p.text(),
        "=" | "=>" | "," | "}" | "]" | ")" | "|" | "&&" | "@" | ";"
      ) || p.eof()
      {
        return Err(p.span().error("expected a pattern after `@`"));
      }
      // Bind more tightly than type tests and alternatives. Parentheses
      // in the operand reopen the full pattern grammar.
      let right = p.binding_pattern()?;
      Ok(
        left
          .span
          .through(right.span)
          .at(PatternKind::At(name, mutable, Box::new(right))),
      )
    })
  }

  fn range_pattern(&mut self, lower: Option<Pattern>) -> Result<Pattern> {
    let start = lower.as_ref().map_or(self.span(), |part| part.span);
    if let Some(left) = &lower {
      Self::integer_bound(left)?;
    }
    let inclusive = self.text() == "..=";
    self.pos += 1;
    let end = if matches!(
      self.token(),
      Token::Text("-") | Token::Int(_) | Token::Literal(_)
    ) {
      let bound = self.pattern_atom()?;
      Self::integer_bound(&bound)?;
      Some(bound)
    } else if inclusive || lower.is_none() {
      let help = if inclusive {
        "Supply the inclusive upper bound, as in `0..=9`."
      } else {
        "Use `_` to match every value or supply at least one integer bound."
      };
      return Err(
        self
          .span()
          .error("expected an integer range bound")
          .help(help),
      );
    } else if matches!(
      self.text(),
      "if" | "in" | "=>" | "=" | ":" | "," | "|" | ")" | "]" | "}"
    ) || self.eof()
    {
      None
    } else {
      return Err(self.span().error("expected an integer range bound"));
    };
    if matches!(self.text(), ".." | "..=") {
      return Err(self.span().error("a range pattern has at most two bounds"));
    }
    Ok(
      self
        .since(start)
        .at(PatternKind::Range(Box::new(RangePattern {
          start: lower,
          end,
          inclusive,
        }))),
    )
  }

  fn integer_bound(pattern: &Pattern) -> Result<()> {
    match pattern.value {
      PatternKind::Int(_) | PatternKind::Literal(goo_runtime::Scalar::Int(_)) => Ok(()),
      _ => Err(
        pattern
          .span
          .error("range pattern bounds must be integer literals"),
      ),
    }
  }

  // Lists reserve an initial .. for their rest. In a tuple a numeric
  // bound still starts a range, including the grouped pattern (..3).
  fn starts_rest(&self, tuple: bool) -> bool {
    if self.text() != ".." {
      return false;
    }
    if !tuple {
      return true;
    }
    let next = self.tokens[self.pos + 1].value.text();
    matches!(next, "," | ")" | "mut" | "(" | "[" | "{") || valid_identifier(next)
  }

  fn pattern_rest(&mut self, end: &str) -> Result<PatternRest> {
    let span = self.span();
    self.pos += 1;
    let binding = if self.text() == "," || self.text() == end {
      None
    } else {
      let mutable = self.eat("mut");
      let name = self.ident().map_err(|_| {
        let error = self.span().error("expected a rest binding name after `..`");
        if end == ")" {
          error.help("Use `..fields` to bind the remaining fields or `..` to skip them.")
        } else {
          error.help("Use `..items` to bind the rest or `..` to discard it. Group a range element as `(..4)`.")
        }
      })?;
      if end == ")" && self.text() == ":" {
        return Err(
          self
            .span()
            .error("a tuple rest takes its type from the remaining fields")
            .help("Annotate the whole tuple after the closing `)`."),
        );
      }
      Some((name, mutable))
    };
    Ok(PatternRest { span, binding })
  }

  fn sequence_pattern(&mut self) -> Result<Pattern> {
    let start = self.span();
    let tuple = self.text() == "(";
    let end = if tuple { ")" } else { "]" };
    self.pos += 1;
    let mut parts = SequencePattern {
      prefix: Vec::new(),
      rest: None,
      suffix: Vec::new(),
    };
    while !self.eat(end) {
      if self.starts_rest(tuple) {
        if let Some(previous) = &parts.rest {
          let kind = if tuple { "tuple" } else { "list" };
          return Err(
            self
              .span()
              .error(format!("a {kind} pattern can have only one `..`"))
              .previous(previous.span),
          );
        }
        parts.rest = Some(self.pattern_rest(end)?);
      } else if tuple && self.text() == "mut" && self.tokens[self.pos + 1].value.text() == ".." {
        return Err(
          self
            .span()
            .error("put `mut` after the tuple rest marker")
            .help("Use `..mut fields` for a mutable binding."),
        );
      } else if parts.rest.is_some() {
        parts.suffix.push(self.pattern()?);
      } else {
        parts.prefix.push(self.pattern()?);
      }
      if self.eat(end) {
        break;
      }
      self.expect(",")?;
    }
    let kind = if !tuple {
      PatternKind::List(Box::new(parts))
    } else if parts.rest.is_some() {
      PatternKind::TupleRest(Box::new(parts))
    } else if parts.prefix.len() == 1 && self.tokens[self.pos - 2].value.text() != "," {
      return Ok(parts.prefix.pop().unwrap());
    } else {
      PatternKind::Tuple(parts.prefix)
    };
    Ok(self.since(start).at(kind))
  }

  fn pattern_atom(&mut self) -> Result<Pattern> {
    let start = self.span();
    let kind = match self.token().clone() {
      Token::Text("(" | "[") => return self.sequence_pattern(),
      Token::Text("mut") => {
        self.pos += 1;
        if matches!(self.text(), "(" | "[") {
          return Err(
            start
              .error("put `mut` before each mutable name")
              .help("Use a pattern such as `(mut x, y)`."),
          );
        }
        PatternKind::Bind(self.ident()?, true)
      }
      Token::Text("-") => {
        self.pos += 1;
        let kind = match self.token().clone() {
          Token::Int(n) => PatternKind::Int(-n),
          Token::Literal(v) if v.kind().numeric() => PatternKind::Literal(
            v.apply(goo_runtime::Operation::Neg, None)
              .map_err(|e| self.span().error(e))?,
          ),
          _ => return Err(self.span().error("expected a numeric literal")),
        };
        self.pos += 1;
        kind
      }
      Token::Int(n) => {
        self.pos += 1;
        PatternKind::Int(n)
      }
      Token::Str(s) => {
        self.pos += 1;
        PatternKind::Str(s)
      }
      Token::Literal(v) => {
        self.pos += 1;
        PatternKind::Literal(v)
      }
      Token::Text("None") => {
        self.pos += 1;
        PatternKind::Literal(goo_runtime::Scalar::None)
      }
      Token::Text(s @ ("true" | "false" | "True" | "False")) => {
        self.pos += 1;
        PatternKind::Bool(matches!(s, "true" | "True"))
      }
      _ => {
        let name = self.path_name(PathUse::Record)?;
        let short = (self.text() == "("
          && (name.value == "Some" || name.value.ends_with("::Some")))
          || name.value.ends_with("::None");
        if short || self.eat("::") {
          let (name, variant) = if short {
            (name.span.at("Option".to_owned()), name)
          } else {
            (name, self.type_or_variant()?)
          };
          let bindings = if self.eat("(") {
            self.comma_list(")", Self::pattern)?
          } else {
            Vec::new()
          };
          PatternKind::Variant(self.type_path(name, vec![])?, variant, bindings)
        } else if self.eat("{") {
          let mut fields = Vec::new();
          let mut rest = false;
          while !self.eat("}") {
            if self.eat("..") {
              rest = true;
              self.eat(",");
              if !self.eat("}") {
                return Err(self.span().error("`..` must end the struct pattern"));
              }
              break;
            }
            let mutable = self.eat("mut");
            let field = self.ident()?;
            let pattern = if self.eat(":") {
              if mutable {
                return Err(field.span.error("put `mut` before the new binding name"));
              }
              self.pattern()?
            } else {
              field.span.at(PatternKind::Bind(field.clone(), mutable))
            };
            fields.push((field, pattern));
            if self.eat("}") {
              break;
            }
            self.expect(",")?;
          }
          PatternKind::Struct {
            path: self.type_path(name, vec![])?,
            fields,
            rest,
          }
        } else if name.value.contains("::") {
          return Err(name.span.error("expected a struct or enum pattern"));
        } else {
          PatternKind::Bind(name, false)
        }
      }
    };
    Ok(self.since(start).at(kind))
  }
}

fn compound_statement(expr: &Expr) -> bool {
  matches!(
    expr.value,
    ExprKind::Block(_) | ExprKind::Loop(..) | ExprKind::If(..) | ExprKind::Match(..)
  )
}

fn binary(s: &str) -> Option<(u8, Binary)> {
  use Binary::*;
  Some(match s {
    "||" => (2, Or),
    "&&" => (AND_BP, And),
    "|" => (4, BitOr),
    "^" => (5, BitXor),
    "&" => (6, BitAnd),
    "==" => (7, Eq),
    "!=" => (7, Ne),
    "in" => (8, In),
    "<" => (8, Lt),
    "<=" => (8, Le),
    ">" => (8, Gt),
    ">=" => (8, Ge),
    "<<" => (10, Shl),
    ">>" => (10, Shr),
    "+" => (11, Add),
    "-" => (11, Sub),
    "*" => (12, Mul),
    "/" => (12, Div),
    "%" => (12, Rem),
    "**" => (POWER_BP, Pow),
    _ => return None,
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn excessive_nesting_reports_a_diagnostic() {
    let code = format!("fn f() {{ {}0{} }}", "(".repeat(1000), ")".repeat(1000));
    assert!(parse(&code).unwrap_err().message.contains("nesting"));
    let code = format!(
      "fn f() {{ let {}x{} = (); }}",
      "(".repeat(1000),
      ",)".repeat(1000)
    );
    assert!(parse(&code).unwrap_err().message.contains("nesting"));
    // No individual chain or parenthesis group reaches the limit here.
    let code = format!(
      "fn f() {{ {}0{} }}",
      "(".repeat(40),
      format!("){}", "+1".repeat(40)).repeat(40)
    );
    assert!(
      parse(&code)
        .unwrap_err()
        .message
        .contains("expression nesting")
    );
    let code = format!("fn f() {{ {}0{} }}", "f(λ: ".repeat(1000), ")".repeat(1000));
    assert!(parse(&code).unwrap_err().message.contains("nesting"));
    let siblings = format!("fn f() {{ {} }}", "let x = 2 + 3;".repeat(1024));
    assert!(parse(&siblings).is_ok());
  }

  #[test]
  fn parse_design_examples() {
    for rfc in [
      include_str!("../rfcs/0001-package-compilation.md"),
      include_str!("../rfcs/0002-language-core.md"),
      include_str!("../rfcs/0003-targets.md"),
      include_str!("../rfcs/0004-generic-data.md"),
    ] {
      for block in rfc.split("```rust\n").skip(1) {
        let source = block.split("```").next().unwrap();
        parse(source).unwrap_or_else(|err| panic!("{}", err.render("RFC", source)));
      }
    }
  }

  #[test]
  fn parse_composite_forms() {
    parse(
      r#"
      type Op = (i32, i32) => i32;
      enum Step { Keep(i32), Stop }
      struct Pair { left: i32, right: [Step] }
      fn id<T>(x: T) -> T { x }
      fn example(f: Op) {
        let mut total = 0;
        for i in 0..=4 {
          let left = f(i, 1);
          let p = Pair { left, right: [Step::Keep(i), Step::Stop] };
          total += match p.right[0] {
            Step::Keep(x) if x > 0 => x,
            _ => 0,
          };
        }
        while total > 0 { total -= 1; }
        let inc = (x: i32) => (x + 1, -x);
        if inc(3).0 != 4 { return; }
      }
    "#,
    )
    .unwrap();
  }

  #[test]
  fn call_labels_preserve_paths_and_source_spans() {
    let source = "const x: i32 = f::<i32>(Option::Some(3), λ: g::<i32>(1), 値: 2,);";
    let module = parse(source).unwrap();
    let ItemKind::Const(_, expr) = &module.items[0].kind else {
      panic!()
    };
    let ExprKind::NamedCall(call) = &expr.value else {
      panic!()
    };
    let slice = |s: Span| &source[s.start..s.end];
    assert_eq!(slice(call.callee.span), "f::<i32>");
    assert_eq!(call.positional.len(), 1);
    assert_eq!(slice(call.positional[0].span), "Option::Some(3)");
    assert_eq!(call.named.len(), 2);
    for ((label, expr), (name, value)) in call.named.iter().zip([("λ", "g::<i32>(1)"), ("値", "2")])
    {
      assert_eq!(label.value, name);
      assert_eq!(slice(label.span), name);
      assert_eq!(slice(expr.span), value);
    }
  }

  #[test]
  fn interpolation_labels_keep_the_original_spans_and_conversion() {
    let source = r#"const S: str = f"→{ /* x */ (月 + 1) =  }{月=:}{月=!a:>8}";"#;
    let module = parse(source).unwrap();
    let ItemKind::Const(_, expr) = &module.items[0].kind else {
      panic!()
    };
    let ExprKind::Interpolate(parts) = &expr.value else {
      panic!()
    };
    let slice = |s: Span| &source[s.start..s.end];
    assert_eq!(parts.len(), 7);
    for (index, expected) in [
      (0, "→"),
      (1, " /* x */ (月 + 1) =  "),
      (3, "月="),
      (5, "月="),
    ] {
      let label = &parts[index];
      assert_eq!(slice(label.value.span), expected);
      assert!(matches!(&label.value.value, ExprKind::Str(s) if s == expected));
      assert!(label.conversion.is_none() && label.spec.is_none());
    }
    assert_eq!(parts[2].conversion, Some(FieldConversion::Repr));
    assert!(parts[4].conversion.is_none() && parts[4].spec.is_none());
    assert_eq!(slice(parts[6].value.span), "月");
    assert_eq!(parts[6].conversion, Some(FieldConversion::Ascii));
    assert_eq!(slice(parts[6].spec.as_ref().unwrap().span), ":>8");
  }

  #[test]
  fn range_separators_belong_to_their_expression_before_a_comparison() {
    let source = "const x: bool = n in a << 1 ..= b + 2 && c in 2..4;";
    let module = parse(source).unwrap();
    let ItemKind::Const(_, expr) = &module.items[0].kind else {
      panic!()
    };
    let ExprKind::Binary(Binary::And, first, second) = &expr.value else {
      panic!()
    };
    let slice = |s: Span| &source[s.start..s.end];
    for (condition, start, separator, end) in
      [(first, "a << 1", "..=", "b + 2"), (second, "2", "..", "4")]
    {
      let ExprKind::Binary(Binary::In, _, values) = &condition.value else {
        panic!()
      };
      let ExprKind::Range(bounds) = &values.value else {
        panic!()
      };
      assert_eq!(slice(bounds.start.span), start);
      assert_eq!(slice(bounds.separator), separator);
      assert_eq!(slice(bounds.end.span), end);
      assert_eq!(bounds.inclusive, separator == "..=");
    }
  }

  #[test]
  fn precedence_and_associativity() {
    let module = parse("const x: i32 = 1 - 2 - 3 * 4 | 5;").unwrap();
    let ItemKind::Const(_, e) = &module.items[0].kind else {
      panic!()
    };
    let ExprKind::Binary(Binary::BitOr, sub, _) = &e.value else {
      panic!()
    };
    let ExprKind::Binary(Binary::Sub, left, right) = &sub.value else {
      panic!()
    };
    assert!(matches!(left.value, ExprKind::Binary(Binary::Sub, ..)));
    assert!(matches!(right.value, ExprKind::Binary(Binary::Mul, ..)));
  }

  #[test]
  fn errors_point_to_the_original_source() {
    let source = "fn main() {\n  let λ = ;\n}";
    assert!(
      parse(source)
        .unwrap_err()
        .render("hi.goo", source)
        .contains("hi.goo:2:11")
    );
    for bad in [
      "fn",
      "let a = 1;",
      "fn f() {",
      "fn f() { x + y = 3; }",
      "fn f() { if x { 1 } else 2 }",
      "pub multi type X = i32;",
    ] {
      assert!(parse(bad).is_err(), "accepted {bad}");
    }
  }
}
