//! Recognize the two forms of a TypedDict declaration without
//! interpreting calls or looking up the contents of a dictionary.

use super::*;

fn total(keywords: &[ast::Keyword]) -> bool {
  match keywords {
    [] => true,
    [flag] => {
      flag.arg.as_ref().is_some_and(|a| a.as_str() == "total")
        && matches!(&flag.value, Expr::Constant(c) if matches!(c.value, Constant::Bool(_)))
    }
    _ => false,
  }
}

fn class_body(def: &ast::StmtClassDef) -> bool {
  !def.bases.is_empty()
    && def.type_params.is_empty()
    && total(&def.keywords)
    && def.body.iter().all(|stmt| match stmt {
      Stmt::AnnAssign(a) => a.simple && a.value.is_none(),
      Stmt::Pass(_) => true,
      Stmt::Expr(e) => matches!(e.value.as_ref(), Expr::Constant(c)
        if matches!(c.value, Constant::Str(_) | Constant::Ellipsis)),
      _ => false,
    })
}

impl Module {
  // Resolve the marker at its use. The module can rebind its name
  // later. Keep the real base declarations for inherited fields.
  pub(super) fn dict_body(&self, def: &mut ast::StmtClassDef) -> DictBody {
    let valid = class_body(def);
    let count = def.bases.len();
    def
      .bases
      .retain(|base| self.typing_name(base) != Some("TypedDict"));
    DictBody {
      root: count != def.bases.len(),
      valid,
    }
  }

  // Require an actual import. A local class named TypedDict, or an
  // unbound name in a quoted annotation, is insufficient evidence.
  pub(in crate::resolve::pyi) fn typing_name<'a>(&'a self, expr: &'a Expr) -> Option<&'a str> {
    let (module, name) = match expr {
      Expr::Name(n) => {
        let Definition::Import(path) = self.definitions.get(n.id.as_str())? else {
          return None;
        };
        path.rsplit_once('.')?
      }
      Expr::Attribute(a) => {
        let Expr::Name(n) = a.value.as_ref() else {
          return None;
        };
        let Definition::Import(path) = self.definitions.get(n.id.as_str())? else {
          return None;
        };
        (path.as_str(), a.attr.as_str())
      }
      _ => return None,
    };
    matches!(module, "typing" | "typing_extensions").then_some(name)
  }

  pub(super) fn functional_dict(&self, name: &str, call: &ast::ExprCall) -> Option<Definition> {
    let [Expr::Constant(label), Expr::Dict(fields)] = call.args.as_slice() else {
      return None;
    };
    if self.typing_name(&call.func) != Some("TypedDict")
      || !matches!(&label.value, Constant::Str(text) if text == name)
      || !total(&call.keywords)
    {
      return None;
    }
    let mut members = Members::new();
    for (key, value) in fields.keys.iter().zip(&fields.values) {
      let Expr::Constant(key) = key.as_ref()? else {
        return None;
      };
      let Constant::Str(key) = &key.value else {
        return None;
      };
      define_member(
        &mut members,
        key.clone(),
        Member::Attribute(Box::new(value.clone())),
      );
    }
    Some(Definition::Class {
      bases: Vec::new(),
      members,
      instance_writes: None,
      form: ClassForm::Custom,
      dict: DictBody {
        root: true,
        valid: true,
      },
    })
  }
}
