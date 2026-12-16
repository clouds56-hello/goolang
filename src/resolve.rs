//! Collect package names before resolving types, constants, or function bodies.
//! A sorted index also makes function IDs independent of source order.

mod constants;

use crate::{Diagnostic, Span, syntax::*, types::Ty};
pub use constants::Constant;
use std::collections::{BTreeMap, BTreeSet};

type Result<T> = std::result::Result<T, Diagnostic>;

#[derive(Debug)]
pub struct Signature<'a> {
    pub name: &'a Ident,
    pub public: bool,
    pub generics: &'a [Ident],
    pub params: Vec<Ty>,
    pub bindings: Vec<&'a Ident>,
    pub result: Ty,
    pub body: &'a Block,
}

#[derive(Debug)]
pub struct Environment<'a> {
    pub types: BTreeMap<String, Ty>,
    pub structs: BTreeMap<String, Vec<(String, Ty)>>,
    pub enums: BTreeMap<String, Vec<(String, Vec<Ty>)>>,
    pub constants: BTreeMap<String, Constant>,
    pub functions: Vec<Signature<'a>>,
    pub by_name: BTreeMap<String, Vec<usize>>,
    pub entry: Option<usize>,
}

pub(crate) fn unique<'a>(names: impl IntoIterator<Item = &'a Ident>, what: &str) -> Result<()> {
    let mut seen = BTreeSet::new();
    for name in names {
        if !seen.insert(&name.value) {
            return Err(name
                .span
                .error(format!("duplicate {what} `{}`", name.value)));
        }
    }
    Ok(())
}

fn resolve_type(ty: &Type, named: &mut impl FnMut(&str, Span) -> Result<Ty>) -> Result<Ty> {
    Ok(match &ty.value {
        TypeKind::Named(name, params) => {
            let mut template = named(name, ty.span)?;
            let slots = match &template {
                Ty::Struct(_, args) | Ty::Enum(_, args) if template.has_param() => args.len(),
                _ => 0,
            };
            if params.len() != slots {
                return Err(ty.span.error(format!(
                    "`{name}` expects {slots} type arguments, found {}",
                    params.len()
                )));
            }
            if slots > 0 {
                let args = params
                    .iter()
                    .map(|t| resolve_type(t, named))
                    .collect::<Result<Vec<_>>>()?;
                match &mut template {
                    Ty::Struct(_, ts) | Ty::Enum(_, ts) => *ts = args,
                    _ => unreachable!(),
                }
            }
            template
        }
        TypeKind::Tuple(fields) => Ty::tuple(
            fields
                .iter()
                .map(|t| resolve_type(t, named))
                .collect::<Result<_>>()?,
        ),
        TypeKind::List(elem) => Ty::list(resolve_type(elem, named)?),
        TypeKind::Function(args, ret) => Ty::function(
            args.iter()
                .map(|a| resolve_type(a, named))
                .collect::<Result<_>>()?,
            resolve_type(ret, named)?,
        ),
        TypeKind::Union(members) => {
            let mut all = BTreeSet::new();
            for member in members {
                let ty = resolve_type(member, named)?;
                if ty.has_param() {
                    return Err(member
                        .span
                        .error("a union member must have a concrete type"));
                }
                match ty {
                    Ty::Union(nested) => all.extend(nested),
                    t => {
                        all.insert(t);
                    }
                }
            }
            if all.len() == 1 {
                all.pop_first().unwrap()
            } else {
                Ty::Union(all.into_iter().collect())
            }
        }
    })
}

struct TypeNames<'a> {
    known: BTreeMap<String, Ty>,
    aliases: BTreeMap<&'a str, &'a Type>,
    stack: Vec<String>,
}

impl TypeNames<'_> {
    fn resolve(&mut self, name: &str, span: Span) -> Result<Ty> {
        if let Some(ty) = self.known.get(name) {
            return Ok(ty.clone());
        }
        let Some(&alias) = self.aliases.get(name) else {
            return Err(span.error(format!("unknown type `{name}`")));
        };
        if self.stack.iter().any(|s| s == name) {
            return Err(span.error(format!(
                "type alias cycle: {} -> {name}",
                self.stack.join(" -> ")
            )));
        }
        if self.stack.len() >= 128 {
            return Err(span.error("type alias chain is too deep"));
        }
        self.stack.push(name.to_owned());
        let ty = resolve_type(alias, &mut |n, s| self.resolve(n, s))?;
        self.stack.pop();
        self.known.insert(name.to_owned(), ty.clone());
        Ok(ty)
    }
}

pub fn resolve(module: &Module) -> Result<Environment<'_>> {
    let mut names = TypeNames {
        known: BTreeMap::from([
            ("i32".into(), Ty::I32),
            ("bool".into(), Ty::Bool),
            ("str".into(), Ty::Str),
            (
                "Option".into(),
                Ty::Enum("Option".into(), vec![Ty::Param(0)]),
            ),
            (
                "Result".into(),
                Ty::Enum("Result".into(), vec![Ty::Param(0), Ty::Param(1)]),
            ),
        ]),
        aliases: BTreeMap::new(),
        stack: vec![],
    };
    let mut groups: BTreeMap<&str, Vec<&Item>> = BTreeMap::new();
    for item in &module.items {
        let name = &item.name.value;
        let group = groups.entry(name).or_default();
        let multi = matches!(item.kind, ItemKind::Function { multi: true, .. });
        if names.known.contains_key(name)
            || group.first().is_some_and(|prev| {
                !multi || !matches!(prev.kind, ItemKind::Function { multi: true, .. })
            })
        {
            return Err(item.name.span.error(format!("duplicate package name `{name}`"))
                .help("Package names are shared across files. Overloads require `multi fn` on every definition."));
        }
        if name == "_" {
            return Err(item.name.span.error("a declaration needs a name"));
        }
        group.push(item);
        match &item.kind {
            ItemKind::Alias(ty) => {
                names.aliases.insert(name, ty);
            }
            ItemKind::Enum(params, _) => {
                names.known.insert(
                    name.clone(),
                    Ty::Enum(name.clone(), (0..params.len()).map(Ty::Param).collect()),
                );
            }
            ItemKind::Struct(params, _) => {
                names.known.insert(
                    name.clone(),
                    Ty::Struct(name.clone(), (0..params.len()).map(Ty::Param).collect()),
                );
            }
            _ => (),
        }
    }
    for (name, alias) in names.aliases.clone() {
        names.resolve(name, alias.span)?;
    }
    let mut env = Environment {
        types: names.known,
        structs: BTreeMap::new(),
        enums: BTreeMap::from([
            (
                "Option".into(),
                vec![("Some".into(), vec![Ty::Param(0)]), ("None".into(), vec![])],
            ),
            (
                "Result".into(),
                vec![
                    ("Ok".into(), vec![Ty::Param(0)]),
                    ("Err".into(), vec![Ty::Param(1)]),
                ],
            ),
        ]),
        constants: BTreeMap::new(),
        functions: vec![],
        by_name: BTreeMap::new(),
        entry: None,
    };
    let mut constants = BTreeMap::new();
    for (name, items) in groups {
        let mut signatures = vec![];
        for item in items {
            match &item.kind {
                ItemKind::Struct(params, fields) => {
                    env.check_generics(params)?;
                    unique(fields.iter().map(|(n, _)| n), "field")?;
                    let fields = fields
                        .iter()
                        .map(|(n, t)| Ok((n.value.clone(), env.ty(t, params)?)))
                        .collect::<Result<_>>()?;
                    env.structs.insert(name.into(), fields);
                }
                ItemKind::Enum(params, variants) => {
                    env.check_generics(params)?;
                    if variants.is_empty() {
                        return Err(item.name.span.error("an enum needs at least one variant"));
                    }
                    unique(variants.iter().map(|(n, _)| n), "variant")?;
                    let variants = variants
                        .iter()
                        .map(|(n, fields)| {
                            let fields = fields
                                .iter()
                                .map(|t| env.ty(t, params))
                                .collect::<Result<_>>()?;
                            Ok((n.value.clone(), fields))
                        })
                        .collect::<Result<_>>()?;
                    env.enums.insert(name.into(), variants);
                }
                ItemKind::Const(ty, expr) => {
                    constants.insert(name, (env.ty(ty, &[])?, expr));
                }
                ItemKind::Function {
                    multi,
                    generics,
                    params,
                    result,
                    body,
                } => {
                    if item.public
                        && (matches!(name, "_start" | "memory" | "goo_alloc" | "goo_reset")
                            || (name.starts_with("__") && name.ends_with("__")))
                    {
                        return Err(item
                            .name
                            .span
                            .error(format!("reserved host export name `{name}`")));
                    }
                    unique(params.iter().map(|(n, _)| n), "parameter")?;
                    env.check_generics(generics)?;
                    let signature = Signature {
                        name: &item.name,
                        public: item.public,
                        generics,
                        params: params
                            .iter()
                            .map(|(_, ty)| env.ty(ty, generics))
                            .collect::<Result<_>>()?,
                        bindings: params.iter().map(|(n, _)| n).collect(),
                        result: env.ty(result, generics)?,
                        body,
                    };
                    if *multi && item.public {
                        return Err(item
                            .name
                            .span
                            .error("an overloaded name cannot be exported")
                            .help("Expose a single public wrapper for each host signature."));
                    }
                    if name == "main" {
                        if *multi || !params.is_empty() || !generics.is_empty() {
                            return Err(item
                                .name
                                .span
                                .error("main must be a single function with no parameters"));
                        }
                        env.entry = Some(env.functions.len());
                    }
                    signatures.push(signature);
                }
                ItemKind::Alias(_) => (),
            }
        }
        signatures.sort_by(|a, b| a.params.cmp(&b.params));
        for pair in signatures.windows(2) {
            if pair[0].params == pair[1].params {
                return Err(pair[1]
                    .name
                    .span
                    .error(format!("duplicate overload of `{name}`")));
            }
        }
        if !signatures.is_empty() {
            let ids = (env.functions.len()..env.functions.len() + signatures.len()).collect();
            env.by_name.insert(name.to_owned(), ids);
            env.functions.extend(signatures);
        }
    }
    env.constants = constants::evaluate(constants)?;
    Ok(env)
}

impl Environment<'_> {
    fn check_generics(&self, generics: &[Ident]) -> Result<()> {
        unique(generics, "type parameter")?;
        for g in generics {
            if self.types.contains_key(&g.value) {
                return Err(g.span.error(format!(
                    "type parameter `{}` shadows a package type",
                    g.value
                )));
            }
        }
        Ok(())
    }

    pub fn ty(&self, ty: &Type, generics: &[Ident]) -> Result<Ty> {
        resolve_type(ty, &mut |name, span| {
            if let Some(i) = generics.iter().position(|g| g.value == name) {
                return Ok(Ty::Param(i));
            }
            self.types
                .get(name)
                .cloned()
                .ok_or_else(|| span.error(format!("unknown type `{name}`")))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Package, Source, parse};

    #[test]
    fn collect_forward_references_in_either_order() {
        let mut pkg = Package::single(
            "
            const a: Count = b + 2;
            type X = Count | bool;
            struct Entry { link: Link, data: X }
            multi fn f(x: Count) -> Count { x }
            fn main() { f(a); }
        ",
        );
        pkg.sources.push(Source {
            path: "types.goo".into(),
            text: "
            type Count = i32;
            const b: i32 = 20 * 2;
            enum Link { End, Next(Entry) }
            multi fn f(x: bool) -> bool { x }
        "
            .into(),
        });
        for _ in 0..2 {
            let module = pkg.parse().unwrap();
            let env = resolve(&module).unwrap();
            assert_eq!(env.constants["a"], Constant::Int(42));
            assert_eq!(env.types["X"], Ty::Union(vec![Ty::Bool, Ty::I32]));
            assert_eq!(env.by_name["f"], [0, 1]);
            assert_eq!(env.functions[0].params, [Ty::Bool]);
            assert_eq!(env.entry, Some(2));
            pkg.sources.reverse();
        }
    }

    #[test]
    fn reject_ambiguous_names_and_cycles() {
        for (src, expected) in [
            ("type A = B; type B = A;", "alias cycle"),
            ("const x: i32 = y; const y: i32 = x;", "constant cycle"),
            ("const x: i32 = 1 / 0;", "division by zero"),
            ("fn x() {} fn x() {}", "duplicate package"),
            (
                "multi fn x(i: i32) {} multi fn x(j: i32) {}",
                "duplicate overload",
            ),
            ("struct X { n: i32, n: bool }", "duplicate field"),
            ("fn main(x: i32) {}", "no parameters"),
            ("enum E { X(Y) }", "unknown type"),
            ("fn f(x: Unknown) {}", "unknown type"),
        ] {
            let err = resolve(&parse(src).unwrap()).unwrap_err();
            assert!(err.message.contains(expected), "{src}: {err}");
        }
    }

    #[test]
    fn constants_follow_runtime_integer_rules() {
        let module = parse(
            "
            const min: i32 = 2147483647 + 1;
            const rem: i32 = -2147483648 % -1;
            const q: i32 = -7 / 3;
            const skipped: bool = false && 1 / 0 == 1;
        ",
        )
        .unwrap();
        let env = resolve(&module).unwrap();
        assert_eq!(env.constants["min"], Constant::Int(i32::MIN));
        assert_eq!(env.constants["rem"], Constant::Int(0));
        assert_eq!(env.constants["q"], Constant::Int(-2));
        assert_eq!(env.constants["skipped"], Constant::Bool(false));
    }
}
