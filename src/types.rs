//! Static types used for name resolution, overload selection, and lowering.

use std::fmt::{self, Display};

#[derive(serde::Serialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Ty {
    Never,
    Unit,
    Bool,
    I32,
    Str,
    List(Box<Ty>),
    Tuple(Vec<Ty>),
    Struct(String, Vec<Ty>),
    Enum(String, Vec<Ty>),
    Union(Vec<Ty>),
    Function(Vec<Ty>, Box<Ty>),
    /// The index of a type parameter in the enclosing declaration.
    Param(usize),
}

impl Ty {
    pub(crate) fn tuple(fields: Vec<Ty>) -> Self {
        if fields.is_empty() {
            Self::Unit
        } else {
            Self::Tuple(fields)
        }
    }

    pub(crate) fn list(elem: Ty) -> Self {
        Self::List(Box::new(elem))
    }

    pub(crate) fn function(params: Vec<Ty>, result: Ty) -> Self {
        Self::Function(params, Box::new(result))
    }

    pub(crate) fn has_param(&self) -> bool {
        match self {
            Self::Param(_) => true,
            Self::Tuple(ts) | Self::Union(ts) | Self::Enum(_, ts) | Self::Struct(_, ts) => {
                ts.iter().any(Ty::has_param)
            }
            Self::List(t) => t.has_param(),
            Self::Function(ts, ret) => ts.iter().any(Ty::has_param) || ret.has_param(),
            _ => false,
        }
    }
}

pub(crate) fn format_types(types: &[Ty], sep: &str) -> String {
    types
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(sep)
}

impl Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Never => write!(f, "!"),
            Self::Unit => write!(f, "()"),
            Self::Bool => write!(f, "bool"),
            Self::I32 => write!(f, "i32"),
            Self::Str => write!(f, "str"),
            Self::List(elem) => write!(f, "[{elem}]"),
            Self::Tuple(fields) => write!(
                f,
                "({}{})",
                format_types(fields, ", "),
                if fields.len() == 1 { "," } else { "" }
            ),
            Self::Struct(name, args) | Self::Enum(name, args) => {
                if args.is_empty() {
                    f.write_str(name)
                } else {
                    write!(f, "{name}<{}>", format_types(args, ", "))
                }
            }
            Self::Union(members) => write!(f, "{}", format_types(members, " | ")),
            Self::Function(params, ret) => write!(f, "({}) => {ret}", format_types(params, ", ")),
            Self::Param(i) => write!(f, "T{i}"),
        }
    }
}

/// All generic values share the backend representation. Inference and
/// substitution therefore happen once, at compile time.
pub(crate) type Substitution = std::collections::BTreeMap<usize, Ty>;

pub(crate) fn substitute(ty: &Ty, bindings: &Substitution) -> Option<Ty> {
    let fields = |ts: &[Ty]| {
        ts.iter()
            .map(|t| substitute(t, bindings))
            .collect::<Option<Vec<Ty>>>()
    };
    Some(match ty {
        Ty::Param(i) => bindings.get(i)?.clone(),
        Ty::List(elem) => Ty::list(substitute(elem, bindings)?),
        Ty::Enum(name, args) => Ty::Enum(name.clone(), fields(args)?),
        Ty::Struct(name, args) => Ty::Struct(name.clone(), fields(args)?),
        Ty::Tuple(ts) => Ty::tuple(fields(ts)?),
        Ty::Function(args, ret) => Ty::function(fields(args)?, substitute(ret, bindings)?),
        ty => ty.clone(),
    })
}

pub(crate) fn infer(formal: &Ty, actual: &Ty, bindings: &mut Substitution) -> bool {
    fn fields(fs: &[Ty], values: &[Ty], bindings: &mut Substitution) -> bool {
        fs.len() == values.len() && fs.iter().zip(values).all(|(f, a)| infer(f, a, bindings))
    }
    match (formal, actual) {
        (Ty::Param(i), actual) => bindings.entry(*i).or_insert_with(|| actual.clone()) == actual,
        (Ty::List(formal), Ty::List(actual)) => infer(formal, actual, bindings),
        (Ty::Function(args, output), Ty::Function(values, result)) => {
            fields(args, values, bindings) && infer(output, result, bindings)
        }
        (Ty::Enum(n, args), Ty::Enum(m, values)) | (Ty::Struct(n, args), Ty::Struct(m, values)) => {
            n == m && fields(args, values, bindings)
        }
        (Ty::Tuple(ts), Ty::Tuple(values)) => fields(ts, values, bindings),
        (f, a) => f == a,
    }
}
