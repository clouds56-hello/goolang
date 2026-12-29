//! Give a prelude operation a concrete parameter list before checking it.
//! There is no host function to look up and no receiver to bind.

use super::*;
use crate::resolve::BuiltinMember;

#[derive(Clone, Copy)]
pub(in crate::check) enum PreludeTarget<'a> {
  Function(&'a [Type]),
  Member(&'a TypePath, BuiltinMember<'a>),
}

impl PreludeTarget<'_> {
  pub(super) fn label(self, name: &Ident) -> String {
    match self {
      Self::Function(_) => name.value.clone(),
      Self::Member(path, _) => format!("{}::{}", path.name.value, name.value),
    }
  }

  // An alias can spell the same operation in another module. Give its
  // adapter one stable name, independent of which file referred to it.
  fn symbol(self, name: &Ident) -> String {
    use BuiltinMember::*;
    let owner = match self {
      Self::Function(_) => return format!("$prelude_{}_", name.value),
      Self::Member(_, builtin) => match builtin {
        PythonAttempt | PythonCallback | PythonNamedCallback => "PyObject",
        FloatFromHex => "float",
        BytesFromHex | ByteMap => "bytes",
        ArrayFromHex => "bytearray",
        IntFromBytes => "int",
        TextMap => "str",
        DictFromKeys(_) => "dict",
      },
    };
    format!("$member_{owner}_{}_", name.value)
  }
}

impl<'p> Builder<'p, '_> {
  pub(in crate::check) fn builtin_member(
    &self,
    path: &TypePath,
    member: &Ident,
    types: &[Type],
  ) -> Result<Option<BuiltinMember<'p>>> {
    let Some(op) = self.env.builtin_member(path, member) else {
      return Ok(None);
    };
    if !types.is_empty() || (!path.args.is_empty() && !matches!(op, BuiltinMember::DictFromKeys(_)))
    {
      return Err(
        member
          .span
          .error(format!("`{}` does not take type arguments", member.value)),
      );
    }
    Ok(Some(op))
  }

  pub(super) fn builtin_member_call(
    &mut self,
    path: &TypePath,
    builtin: BuiltinMember<'_>,
    args: &[Expr],
    hint: Hint<'_>,
    span: Span,
  ) -> Result<Value> {
    use BuiltinMember::*;
    match builtin {
      PythonAttempt => {
        arity(span, args.len(), 1)?;
        let expected = hint
          .known()
          .and_then(Ty::outcome)
          .filter(|out| out.error == Some(&Ty::PyObject))
          .map(|out| out.success.clone());
        // Evaluate the function expression before protecting its invocation.
        let (function, result) = self.callback(&args[0], &[], expected)?;
        self.try_python_operation(|b| Ok(b.value(result, Op::Invoke(function, vec![]))))
      }
      PythonCallback | PythonNamedCallback => {
        arity(span, args.len(), 1)?;
        self.python_callback(&args[0], matches!(builtin, PythonNamedCallback), &[])
      }
      DictFromKeys(template) => self.dict_from_keys(path, template, args, hint, span),
      IntFromBytes => self.read_integer(args, span),
      TextMap | ByteMap => self.make_translation(builtin, args, span),
      FloatFromHex | BytesFromHex | ArrayFromHex => {
        self.hex_parse(builtin.result_template(), args, span)
      }
    }
  }
}

pub(in crate::check) struct PreludeArguments {
  pub names: Vec<Ident>,
  pub args: Vec<Expr>,
}

impl PreludeArguments {
  pub fn new(span: Span, count: usize) -> Self {
    let names: Vec<_> = (0..count).map(|i| span.at(format!("$arg{i}"))).collect();
    let args = names
      .iter()
      .map(|id| span.at(ExprKind::Var(id.clone())))
      .collect();
    Self { names, args }
  }
}

impl Builder<'_, '_> {
  // Diagnose bad explicit types even when there is no callback
  // signature yet. An actual call validates them during lowering.
  pub(super) fn check_prelude_types(&self, name: &Ident, target: PreludeTarget<'_>) -> Result<()> {
    match target {
      PreludeTarget::Function(types) if !types.is_empty() => {
        self.collection_type(name, types, 0, name.span)?;
      }
      PreludeTarget::Member(path, BuiltinMember::DictFromKeys(template))
        if !path.args.is_empty() =>
      {
        let (template, slots) = self.env.expression_template(path, template)?;
        let bound = self.owner_bindings(path, &template, slots, None)?;
        data::constructed(path, &template, &bound, path.name.span)?;
      }
      _ => {}
    }
    Ok(())
  }

  pub(super) fn prelude_function(
    &mut self,
    name: &Ident,
    target: PreludeTarget<'_>,
    inputs: &[&Ty],
    expected: Option<&Ty>,
  ) -> Result<(Function, Vec<String>)> {
    let span = name.span;
    let params = PreludeArguments::new(span, inputs.len());
    let mut body = Builder::new(self.env, self.generated, self.generics, None);
    body.inherit_evidence(&self.vars);
    for (arg, ty) in params.names.iter().zip(inputs) {
      body.param(arg, (*ty).clone());
    }
    let hint = Hint::Value(expected);
    let args = &params.args;
    let value = match target {
      PreludeTarget::Function(types) => {
        let call = Call {
          name,
          prefix: None,
          types,
          args,
          labels: &[],
          span,
          member: None,
        };
        if types.is_empty() {
          let input = body.prelude(&call, hint)?;
          body.materialize(input)
        } else {
          body.typed_collection(&call, None, expected)?
        }
      }
      PreludeTarget::Member(path, builtin) => {
        body.builtin_member_call(path, builtin, args, hint, span)?
      }
    };
    if let Some(result) = expected
      && *result != value.ty
    {
      return Err(span.error(format!("expected {result}, found {}", value.ty)));
    }
    body.emit(Inst::Return(value.reg));
    let captures = body.finish_captures();
    Ok((
      Function {
        name: target.symbol(name),
        span,
        public: false,
        target: None,
        kernel: false,
        kernel_options: Default::default(),
        parameter_labels: vec![],
        python_defaults: Default::default(),
        python_method: false,
        python_error_formats: vec![],
        result_slots: vec![],
        hints: body.hints,
        params: inputs.iter().copied().cloned().collect(),
        result: value.ty,
        locals: body.next,
        body: body.code,
      },
      captures,
    ))
  }
}
