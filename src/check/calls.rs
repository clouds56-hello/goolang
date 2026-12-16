use super::*;
use crate::{resolve::unique, types::format_types};

mod builtins;

/// Type parameters are checked once. Both backends use a uniform value
/// representation, so generic calls only need compile-time substitution.
type Substitution = BTreeMap<usize, Ty>;

fn substitute(ty: &Ty, bindings: &Substitution) -> Option<Ty> {
    Some(match ty {
        Ty::Param(i) => bindings.get(i)?.clone(),
        Ty::List(elem) => Ty::list(substitute(elem, bindings)?),
        Ty::Tuple(fields) => Ty::tuple(
            fields
                .iter()
                .map(|t| substitute(t, bindings))
                .collect::<Option<_>>()?,
        ),
        Ty::Function(args, ret) => Ty::function(
            args.iter()
                .map(|t| substitute(t, bindings))
                .collect::<Option<_>>()?,
            substitute(ret, bindings)?,
        ),
        ty => ty.clone(),
    })
}

fn infer(formal: &Ty, actual: &Ty, bindings: &mut Substitution) -> bool {
    match (formal, actual) {
        (Ty::Param(i), actual) => bindings.entry(*i).or_insert_with(|| actual.clone()) == actual,
        (Ty::List(formal), Ty::List(actual)) => infer(formal, actual, bindings),
        (Ty::Function(args, output), Ty::Function(values, result)) => {
            args.len() == values.len()
                && args.iter().zip(values).all(|(f, a)| infer(f, a, bindings))
                && infer(output, result, bindings)
        }
        (Ty::Tuple(fields), Ty::Tuple(values)) => {
            fields.len() == values.len()
                && fields
                    .iter()
                    .zip(values)
                    .all(|(f, a)| infer(f, a, bindings))
        }
        (f, a) => f == a,
    }
}

struct Candidate {
    id: usize,
    ranks: Vec<usize>,
    params: Vec<Ty>,
    result: Ty,
}

impl Candidate {
    fn better_than(&self, other: &Self) -> bool {
        self.ranks != other.ranks && self.ranks.iter().zip(&other.ranks).all(|(a, b)| a <= b)
    }
}

impl Builder<'_, '_> {
    pub(super) fn call(
        &mut self,
        callee: &Expr,
        args: &[Expr],
        mut prefix: Option<Value>,
        span: Span,
    ) -> Result<Value> {
        let name = match &callee.value {
            ExprKind::Var(name)
                if !self.vars.contains_key(&name.value)
                    && !self.env.constants.contains_key(&name.value) =>
            {
                Some(name)
            }
            ExprKind::Field(base, name)
                if prefix.is_none()
                    && (self.env.by_name.contains_key(&name.value)
                        || Self::builtin(&name.value)) =>
            {
                prefix = Some(self.expr(base, None)?);
                Some(name)
            }
            ExprKind::Variant(ty, variant) if prefix.is_none() => {
                return self.variant(ty, variant, args, span);
            }
            _ => None,
        };
        if let Some(name) = name {
            if let Some(ids) = self.env.by_name.get(&name.value) {
                return self.direct(name, ids, args, prefix, span);
            }
            if Self::builtin(&name.value) {
                return self.builtin_call(&name.value, args, prefix, span);
            }
            return Err(name
                .span
                .error(format!("unknown function `{}`", name.value)));
        }
        let f = self.expr(callee, None)?;
        let Ty::Function(params, ret) = &f.ty else {
            return Err(callee
                .span
                .error(format!("cannot call a value of type {}", f.ty)));
        };
        let argc = args.len() + usize::from(prefix.is_some());
        arity(span, argc, params.len())?;
        let mut regs = Vec::new();
        if let Some(v) = prefix {
            regs.push(self.coerce(v, Some(&params[0]), span)?.reg);
        }
        for arg in args {
            regs.push(self.expr(arg, Some(&params[regs.len()]))?.reg);
        }
        Ok(self.value((**ret).clone(), Op::Invoke(f.reg, regs)))
    }

    fn direct(
        &mut self,
        name: &Ident,
        ids: &[usize],
        args: &[Expr],
        prefix: Option<Value>,
        span: Span,
    ) -> Result<Value> {
        let argc = args.len() + usize::from(prefix.is_some());
        let candidates = ids
            .iter()
            .copied()
            .filter(|&i| self.env.functions[i].params.len() == argc)
            .collect::<Vec<_>>();
        if candidates.is_empty() {
            if ids.len() == 1 {
                arity(span, argc, self.env.functions[ids[0]].params.len())?;
            }
            return Err(span.error(format!(
                "no overload of `{}` takes {argc} arguments",
                name.value
            )));
        }
        // With a unique arity, propagate contextual types into lambdas and list
        // literals. No candidate can influence checking of a competing call.
        let hint = (candidates.len() == 1).then(|| &self.env.functions[candidates[0]].params);
        let mut values = Vec::new();
        let mut bound = Substitution::new();
        if let Some(v) = prefix {
            if let Some(params) = hint {
                infer(&params[0], &v.ty, &mut bound);
            }
            values.push(v);
        }
        for arg in args {
            let formal = hint.map(|ts| &ts[values.len()]);
            let ty = formal.and_then(|t| substitute(t, &bound));
            let value = self.expr(arg, ty.as_ref())?;
            if let Some(t) = formal {
                infer(t, &value.ty, &mut bound);
            }
            values.push(value);
        }
        let actual: Vec<_> = values.iter().map(|v| v.ty.clone()).collect();
        let viable = candidates
            .iter()
            .filter_map(|&id| {
                let sig = &self.env.functions[id];
                let mut bound = Substitution::new();
                let mut ranks = vec![];
                for (param, a) in sig.params.iter().zip(&actual) {
                    if a == &Ty::Never {
                        ranks.push(0);
                    } else if param.has_param() && infer(param, a, &mut bound) {
                        ranks.push(usize::MAX);
                    } else if param == a {
                        ranks.push(0);
                    } else if let Ty::Union(members) = param
                        && members.contains(a)
                    {
                        ranks.push(members.len());
                    } else {
                        return None;
                    }
                }
                let result = substitute(&sig.result, &bound)?;
                let params = sig
                    .params
                    .iter()
                    .map(|p| substitute(p, &bound))
                    .collect::<Option<_>>()?;
                Some(Candidate {
                    id,
                    ranks,
                    params,
                    result,
                })
            })
            .collect::<Vec<_>>();
        let mut best = viable
            .iter()
            .filter(|c| !viable.iter().any(|other| other.better_than(c)));
        let Some(selected) = best.next() else {
            return Err(span.error(format!(
                "no matching overload of `{}` for ({})",
                name.value,
                format_types(&actual, ", ")
            )));
        };
        if best.next().is_some() {
            return Err(span.error(format!(
                "ambiguous call to `{}` for ({})",
                name.value,
                format_types(&actual, ", ")
            )));
        }
        let args = values
            .into_iter()
            .zip(&selected.params)
            .map(|(v, t)| Ok(self.coerce(v, Some(t), span)?.reg))
            .collect::<Result<_>>()?;
        Ok(self.value(selected.result.clone(), Op::Call(selected.id, args)))
    }

    pub(super) fn lambda(
        &mut self,
        params: &[(Ident, Option<Type>)],
        body: &Expr,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<Value> {
        let (hints, ret) = match expected {
            Some(Ty::Function(ts, ret)) => (Some(ts.as_slice()), Some(ret.as_ref().clone())),
            _ => (None, None),
        };
        self.lift(params, body, hints, ret, span)
    }

    fn lift(
        &mut self,
        params: &[(Ident, Option<Type>)],
        body: &Expr,
        hints: Option<&[Ty]>,
        ret: Option<Ty>,
        span: Span,
    ) -> Result<Value> {
        if let Some(types) = hints {
            arity(span, params.len(), types.len())?;
        }
        unique(
            params
                .iter()
                .map(|(name, _)| name)
                .filter(|n| n.value != "_"),
            "lambda parameter",
        )?;
        let mut types = Vec::new();
        for (i, (name, annotation)) in params.iter().enumerate() {
            let expected = hints.map(|ts| &ts[i]);
            let ty = if let Some(ty) = annotation {
                self.ty(ty)?
            } else if let Some(ty) = expected {
                ty.clone()
            } else {
                return Err(name
                    .span
                    .error(format!("cannot infer the type of `{}`", name.value))
                    .help("Use a typed lambda such as `(x: i32) => x + 1`."));
            };
            if let Some(expected) = expected
                && *expected != ty
            {
                return Err(name.span.error(format!("expected {expected}, found {ty}")));
            }
            types.push(ty);
        }
        let mut b = Builder::new(self.env, self.lifted, self.generics, ret.clone());
        for ((n, _), ty) in params.iter().zip(&types) {
            b.param(n, ty.clone());
        }
        let mut captures = vec![];
        for (name, binding) in &self.vars {
            if b.vars.contains_key(name) {
                continue;
            }
            captures.push(binding.value.reg);
            let value = b.value(
                binding.value.ty.clone(),
                Op::Field(0, captures.len() as u32),
            );
            b.vars.insert(
                name.clone(),
                Binding {
                    value,
                    mutable: false,
                },
            );
        }
        let value = b.expr(body, ret.as_ref())?;
        if value.ty != Ty::Never {
            b.emit(Inst::Return(value.reg));
        }
        let result = ret.unwrap_or(value.ty);
        let id = self.env.functions.len() + b.lifted.len();
        let ty = Ty::function(types.clone(), result.clone());
        b.lifted.push(Function {
            name: format!("lambda{id}"),
            span,
            public: false,
            params: types,
            result,
            locals: b.next,
            body: b.code,
        });
        Ok(self.value(ty, Op::Closure(id, captures)))
    }
}

fn arity(span: Span, got: usize, expected: usize) -> Result<()> {
    if got == expected {
        Ok(())
    } else {
        Err(span.error(format!("expected {expected} arguments, found {got}")))
    }
}
