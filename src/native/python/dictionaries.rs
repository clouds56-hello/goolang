//! Hosted dictionaries use the same CPython classes as bytecode. A handle
//! carries the index of the pair of converters for its key and value.
//! This also lets an erased generic function read a shared dictionary.

use super::*;
use crate::ir::KeyOperation;
use crate::python::{Version, dictionaries};
use goo_runtime::{Access, Collection, Sequence, TextMethod, TextSource};

impl Conversions {
  pub(super) fn prepare_dictionaries(
    &mut self,
    out: &mut String,
    types: &BTreeSet<Ty>,
  ) -> Result<(), String> {
    if types.is_empty() {
      return Ok(());
    }
    for (id, ty) in types.iter().enumerate() {
      self.dictionaries.insert(ty.clone(), id);
    }
    for version in [Version::Py312, Version::Py313, Version::Py314] {
      let bytes = dictionaries::runtime(version, types)?;
      writeln!(out, "#if PY_MINOR_VERSION == {}", version.minor()).unwrap();
      writeln!(
        out,
        "static const char dictionary_code[] = {};",
        escape(&bytes)
      )
      .unwrap();
      out.push_str("#endif\n");
    }
    out.push_str(include_str!("dictionaries.c"));
    self.require_results();
    let mut table = String::from("static const DictionaryType dictionary_types[] = {\n");
    for (id, ty) in types.iter().enumerate() {
      let Ty::Dict(k, v) = ty else { unreachable!() };
      for (label, field) in [("key", k), ("value", v)] {
        let read = self.result_value(
          "item",
          field,
          &format!("expected {field} for dictionary {label}"),
        );
        let check_nan = if label == "key" && **field == Ty::Float {
          "if (PyFloat_CheckExact(item) && Py_IS_NAN(PyFloat_AS_DOUBLE(item))) { PyErr_SetString(PyExc_ValueError, \"NaN collection key\"); py_error(); } "
        } else {
          ""
        };
        writeln!(
          self.definitions,
          "static W dict_{label}_{id}(PyObject *item) {{ {check_nan}return {read}; }}"
        )
        .unwrap();
      }
      writeln!(
        table,
        "  {{ {}, {}, {}, dict_key_{id}, dict_value_{id} }},",
        escape(dictionaries::class_name(ty).as_bytes()),
        self.converter(k),
        self.converter(v),
      )
      .unwrap();
    }
    table.push_str("};\n");
    self.definitions.push_str(&table);
    Ok(())
  }

  pub(super) fn dictionary(&self, entries: u32, ty: &Ty) -> String {
    format!("shared_collect(r[{entries}], {})", self.dictionaries[ty])
  }

  pub(in crate::native) fn dictionary_op(&self, op: &Op) -> Option<String> {
    if self.dictionaries.is_empty() {
      return None;
    }
    let (source, access, key, code) = match op {
      Op::Length(a) => return Some(format!("shared_length(r[{a}])")),
      Op::Sequence(Sequence::TextMap, _) => {
        return Some(format!("pending_dictionary({})", ops::expression(op, true)));
      }
      Op::Entries(Collection::Dict, a) => return Some(format!("shared_entries(r[{a}])")),
      Op::Text(t, args) if t.method == TextMethod::Translate && t.source == TextSource::Str => {
        return Some(format!(
          "shared_translate({}u, r[{}], r[{}])",
          t.encode(),
          args[0],
          args[1]
        ));
      }
      Op::Keyed(table, access, a, b) if table.form == Collection::Dict => {
        (a, access, b, format!("{}u", table.encode(*access)))
      }
      Op::GenericKey(operation @ KeyOperation::Table(Collection::Dict, access), tag, a, b) => {
        let (base, stride) = operation.encoding();
        (a, access, b, format!("{base}u + r[{tag}] * {stride}u"))
      }
      _ => return None,
    };
    Some(match key {
      None => format!("pending_dictionary({})", ops::expression(op, true)),
      Some(key) => format!(
        "shared_lookup({code}, r[{source}], r[{key}], {})",
        *access == Access::Contains
      ),
    })
  }
}
