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
    Struct(String),
    Enum(String),
    Union(Vec<Ty>),
    Function(Vec<Ty>, Box<Ty>),
    /// The index of a type parameter in the enclosing function's signature.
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
            Self::Tuple(ts) | Self::Union(ts) => ts.iter().any(Ty::has_param),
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
            Self::Struct(name) | Self::Enum(name) => f.write_str(name),
            Self::Union(members) => write!(f, "{}", format_types(members, " | ")),
            Self::Function(params, ret) => write!(f, "({}) => {ret}", format_types(params, ", ")),
            Self::Param(i) => write!(f, "T{i}"),
        }
    }
}
